#!/usr/bin/env python3
"""Real SessionSnapshot PTY regression harness; run ONLY in a Linux Space.

Requires pyte. No models, provider calls, live servers, or synthetic sessions.
Usage: python3 scripts/test-sections-ui.py BASELINE CANDIDATE SNAPSHOT.json
       [--output result.json] [--repeats 24] [--timeout 15]
Output contains screenshots as terminal text, raw timings, and limitations.
Private fixture and output must remain in local private scratch storage.
"""
import argparse
import codecs
import fcntl
import hashlib
import json
import math
import os
from pathlib import Path
import pty
import re
import select
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import time
import traceback

import pyte
from wcwidth import wcwidth


STATUS = ("Ready for review", "Needs input", "Working", "Task done",
          "Unknown", "Idle", "Project done")
SECTION_NAMES = ("UI First", "UI Second", "UI Empty", "UI Reloaded", "Other")
QUIET_FENCE_SECONDS = 0.010


class SafeScreen(pyte.Screen):
    """Render pyte's display without indexing an orphan empty wide-cell stub."""

    @property
    def display(self):
        def render(line):
            is_wide_char = False
            for x in range(self.columns):
                if is_wide_char:
                    is_wide_char = False
                    continue
                char = line[x].data or " "
                is_wide_char = wcwidth(char[0]) == 2
                yield char

        return ["".join(render(self.buffer[y])) for y in range(self.lines)]


def require(ok, message):
    if not ok:
        raise AssertionError(message)


def summary(samples):
    ordered = sorted(samples)
    return {"count": len(samples), "p50_ms": statistics.median(ordered),
            "p95_ms": ordered[math.ceil(.95 * len(ordered)) - 1],
            "max_ms": max(ordered), "samples_ms": samples}


def atomic_json(path, value):
    temporary = path.with_suffix(".new")
    temporary.write_text(json.dumps(value))
    temporary.chmod(0o600)
    temporary.replace(path)


class Terminal:
    def __init__(self, binary, fixture_bytes, labels, height, timeout, pinned=None, sections_config=None,
                 work_roots=None, parent_links=None):
        self.temp = tempfile.TemporaryDirectory(prefix="agentview-sections-ui-")
        self.home = Path(self.temp.name)
        self.labels = labels
        self.read_sequence = 0
        self.selection_bg = None
        self.config = self.home / "config/agentview"
        self.state = self.home / "state/agentview"
        self.config.mkdir(parents=True, mode=0o700)
        self.state.mkdir(parents=True, mode=0o700)
        if parent_links:
            (self.state / "opencode").mkdir()
            (self.state / "opencode/session-parents.jsonl").write_text(
                "".join(json.dumps(link) + "\n" for link in parent_links))
        self.sections = self.config / "sections.json"
        if sections_config is not None:
            atomic_json(self.sections, sections_config)
        if work_roots is not None:
            atomic_json(self.config / "work-roots.json", {"roots": work_roots})
        # Longest roots first prevent a parent cwd alias swallowing its child.
        atomic_json(self.config / "directory-groups.json", {"groups": [
            {"path": cwd, "label": label} for cwd, label in
            sorted(labels.items(), key=lambda pair: (-len(pair[0]), pair[0]))]})
        if pinned:
            atomic_json(self.state / "pinned-sessions.json", {"version": 1,
                        "sessions": [{"id": pinned, "pinned_at_ms": 1}]})
        fixture = self.home / "fixture.json"
        fixture.write_bytes(fixture_bytes)
        # A whitelist, not inherited credentials/config paths. In particular no
        # OPENCODE_*, API keys, bouncer, bridge, or host usage configuration.
        env = {key: os.environ[key] for key in ("PATH", "LANG", "LC_ALL", "TZ")
               if key in os.environ}
        env.update(HOME=str(self.home), XDG_CONFIG_HOME=str(self.home / "config"),
                   XDG_STATE_HOME=str(self.home / "state"),
                   XDG_DATA_HOME=str(self.home / "data"),
                   XDG_CACHE_HOME=str(self.home / "cache"),
                   XDG_RUNTIME_DIR=str(self.home / "runtime"),
                   TERM="xterm-256color", COLORTERM="truecolor")
        (self.home / "runtime").mkdir(mode=0o700)
        self.master, slave = pty.openpty()
        try:
            attrs = termios.tcgetattr(slave)
            attrs[0] &= ~(termios.IXON | termios.IXOFF)
            attrs[3] &= ~termios.ECHO
            termios.tcsetattr(slave, termios.TCSANOW, attrs)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", height, 160, 0, 0))
            self.process = subprocess.Popen(
                [str(binary), "--fixture", str(fixture), "--no-host-providers",
                 "--theme", "light"], cwd=self.home, env=env,
                stdin=slave, stdout=slave, stderr=slave, start_new_session=True)
        except BaseException:
            os.close(self.master)
            self.temp.cleanup()
            raise
        finally:
            os.close(slave)
        self.screen = SafeScreen(160, height)
        self.stream = pyte.Stream(self.screen)
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.timeout = timeout
        self.screenshots = {}

    def close(self):
        try:
            if self.process.poll() is None:
                os.killpg(self.process.pid, signal.SIGTERM)
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(self.process.pid, signal.SIGKILL)
                    self.process.wait(timeout=5)
        finally:
            os.close(self.master)
            self.temp.cleanup()

    def text(self):
        return "\n".join(line.rstrip() for line in self.screen.display)

    def selected(self):
        # With no overlay, the bottom panel is a three-row composer followed
        # by one footer row. Its own ❯ prompt is not a list selection.
        identities = []
        group = "unknown"
        for row, line in enumerate(self.screen.display[:-4]):
            content = line.strip()
            selected = content.startswith("❯ ")
            if selected:
                self.selection_bg = self.screen.buffer[row][0].bg
                content = content[2:].strip()
            heading = re.fullmatch(
                r"(" + "|".join(re.escape(label) for label in
                                  (*self.labels.values(), *STATUS, "Paused", "Scheduled")) +
                r")(?:\s+\d+)?", content)
            if heading:
                group = heading.group(1)
                if selected:
                    identities.append("group:" + group)
                continue
            # Show-more uses selected background rather than a ❯ prefix.
            if re.match(r"↓ Show \d+ more", content):
                if selected or (self.selection_bg is not None and
                                self.screen.buffer[row][0].bg == self.selection_bg):
                    identities.append("more:" + group)
                continue
            if not selected:
                continue
            if content.startswith("── "):
                identities.append("section:" + content)
                continue
            # Session rows begin with an indented live-state glyph, then a
            # padded name cell. Ignore status, preview, age, and animation.
            name = content.partition(" ")[2].lstrip()
            name = re.split(r" {2,}", name, maxsplit=1)[0]
            require(name, "Cannot identify selected session row: " + content)
            identities.append("session:" + group + ":" + name[:18])
        return identities

    def heading_rows(self, label):
        pattern = re.compile(r"^[ ❯]*" + re.escape(label) + r"(?:\s+\d+)?\s*$")
        return [i for i, line in enumerate(self.screen.display) if pattern.fullmatch(line)]

    def section(self, label):
        return any(line.strip().strip("─").strip() == label for line in self.screen.display)

    def wait(self, predicate, description):
        deadline = time.monotonic() + self.timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise AssertionError("Timeout: " + description + "\n" + self.text())
            # A heading can arrive before the rest of its terminal frame.
            # Once the predicate matches, drain until a full 10ms output-quiet
            # interval, then reevaluate before returning or sending more input.
            # select is the event wait; there are no artificial sleeps. The
            # overall deadline bounds even a continuously writing process.
            matched = bool(predicate())
            interval = QUIET_FENCE_SECONDS if matched else .1
            wait_for = min(interval, remaining)
            if select.select([self.master], [], [], wait_for)[0]:
                try:
                    data = os.read(self.master, 262144)
                except OSError as error:
                    raise AssertionError("PTY closed: " + str(error) + "\n" + self.text()) from error
                require(data, "PTY reached EOF\n" + self.text())
                self.stream.feed(self.decoder.decode(data))
                self.read_sequence += 1
            elif self.process.poll() is not None:
                raise AssertionError("Process exited: " + str(self.process.returncode) +
                                     "\n" + self.text())
            elif matched and wait_for == QUIET_FENCE_SECONDS and predicate():
                return

    def send(self, keys):
        os.write(self.master, keys)

    def screenshot(self, name):
        self.screenshots[name] = self.text()

    def directory(self, labels):
        return any(self.heading_rows(label) for label in labels.values())

    def status(self):
        return any(self.heading_rows(label) for label in STATUS)

    def ready(self):
        self.wait(lambda: (self.status() or self.directory(self.labels)) and self.selected(),
                  "initial real directory or status layout")
        if self.directory(self.labels):
            self.toggle(False, self.labels)
        self.wait(lambda: self.status() and self.selected(), "normalized status layout")

    def toggle(self, to_directory, labels):
        require(not (self.directory(labels) if to_directory else self.status()),
                "toggle target already rendered")
        require(self.status() if to_directory else self.directory(labels),
                "toggle source heading not rendered")
        previous_read = self.read_sequence
        start = time.perf_counter_ns()
        self.send(b"\x13")
        self.wait(lambda: self.read_sequence > previous_read and (
                  (self.directory(labels) and not self.status()) if to_directory
                  else (self.status() and not self.directory(labels))),
                  "changed directory/status heading after Ctrl+S")
        return (time.perf_counter_ns() - start) / 1e6


def paired_benchmark(baseline_binary, candidate_binary, fixture_bytes, labels, args, result):
    """Adjacent matched direction pairs, counterbalanced against load drift."""
    cwds = sorted({s["cwd"] for s in json.loads(fixture_bytes)["sessions"] if not scheduled(s)})
    require(len(cwds) >= 2, "Performance fixture needs two ordinary cwds")
    # Identical config on both binaries: baseline ignores the new sections file,
    # candidate exercises configured sorting, not merely its empty-config path.
    config = section_document(*cwds[:2])
    terminals = {}
    samples = {name: {"directory": [], "status": []} for name in ("baseline", "candidate")}
    pairs = []
    result["benchmark_pairs"] = pairs
    result["benchmark_method"] = "Adjacent same-direction pairs; reverse first app by direction and iteration"
    try:
        for name, binary in (("baseline", baseline_binary), ("candidate", candidate_binary)):
            result[name].update(dimensions=[160, 40], quiet_fence_ms=QUIET_FENCE_SECONDS * 1000,
                                timings_include_quiet_fence=True)
            terminals[name] = Terminal(binary, fixture_bytes, labels, 40, args.timeout,
                                       sections_config=config)
        for terminal in terminals.values():
            terminal.ready()
        # Warm both through both modes before collecting any measured sample.
        for direction, to_directory in (("directory", True), ("status", False)):
            for terminal in terminals.values():
                terminal.toggle(to_directory, labels)
                terminal.screenshot(direction)
        for iteration in range(args.repeats):
            for direction_index, (direction, to_directory) in enumerate(
                    (("directory", True), ("status", False))):
                order = (["baseline", "candidate"] if (iteration + direction_index) % 2 == 0
                         else ["candidate", "baseline"])
                pair = {"iteration": iteration, "direction": direction, "order": order}
                pairs.append(pair)
                # Only the named PTY gets input; its peer stays idle.
                for name in order:
                    elapsed = terminals[name].toggle(to_directory, labels)
                    samples[name][direction].append(elapsed)
                    pair[name + "_ms"] = elapsed
                pair["candidate_minus_baseline_ms"] = pair["candidate_ms"] - pair["baseline_ms"]
        result["paired_deltas"] = {direction: summary([
            pair["candidate_minus_baseline_ms"] for pair in pairs if pair["direction"] == direction])
            for direction in ("directory", "status")}
    finally:
        failed = sys.exc_info()[0] is not None
        cleanup_errors = []
        for name, terminal in terminals.items():
            result[name]["screenshots"] = terminal.screenshots
            if failed:
                result[name]["failure_screen"] = terminal.text()
            for direction, values in samples[name].items():
                if values:
                    result[name][direction] = summary(values)
            try:
                terminal.close()
            except Exception as error:
                cleanup_errors.append(name + ": " + str(error))
        if cleanup_errors:
            result["benchmark_cleanup_errors"] = cleanup_errors
            if not failed:
                raise RuntimeError("; ".join(cleanup_errors))


def section_document(first, second, renamed=False):
    return {"sections": [
        {"name": "UI Reloaded" if renamed else "UI First", "directories": [second]},
        {"name": "UI Empty", "directories": []},
        {"name": "UI Second", "directories": [first]}]}


def layout(binary, fixture_bytes, sessions, labels, height, args, result):
    ordinary = [s for s in sessions if not scheduled(s)]
    active_cwds = sorted({s["cwd"] for s in ordinary})
    require(len(active_cwds) >= 2, "Need two actual non-deferred directory groups")
    first, second = active_cwds[:2]
    terminal = Terminal(binary, fixture_bytes, labels, height, args.timeout)
    try:
        terminal.ready()
        terminal.toggle(True, labels)
        alphabetic = [label for _, label in sorted(labels.items())
                      if terminal.heading_rows(label)]
        require(len(alphabetic) >= 2, "Expected multiple visible directory groups")
        before = terminal.selected()
        require(len(before) == 1, "Expected one selected row")
        start = time.perf_counter_ns()
        atomic_json(terminal.sections, section_document(first, second))
        terminal.wait(lambda: terminal.section("UI First") and terminal.section("UI Second"),
                      "new sections.json path live reload")
        result["new_path_reload_ms"] = (time.perf_counter_ns() - start) / 1e6
        require(terminal.selected() == before, "Reload changed selected row")
        require(not terminal.section("UI Empty"), "Empty section must be absent")
        for label in ("UI First", "UI Second"):
            row, line = next((i, line) for i, line in enumerate(terminal.screen.display)
                             if line.strip().strip("─").strip() == label)
            left = len(line) - len(line.lstrip("─"))
            right = len(line) - len(line.rstrip("─"))
            require(abs(left - right) <= 1, "Section heading is not centered")
            require(terminal.screen.display[row + 1].strip(),
                    "Section heading must sit directly above its first folder")
        require(terminal.heading_rows(labels[second]) and terminal.heading_rows(labels[first]),
                "Configured directory headings not visible")
        require(terminal.heading_rows(labels[second])[0] < terminal.heading_rows(labels[first])[0],
                "JSON directory order not applied")
        if len(active_cwds) > 2:
            require(terminal.section("Other"), "Unlisted directories need Other")
        else:
            result["limitations"].append("Other section not exercised: only two ordinary cwds")
        terminal.screenshot("sections")
        # Walk actual selectable rows without opening sessions or Show-more.
        # A tall terminal fits the first 25 rows/group; hidden pages stay hidden.
        visited = []
        result["keyboard_visited_identities"] = visited
        result["keyboard_initial_identity"] = before
        for _ in range(len(sessions) + 3 * len(labels) + 10):
            selected = terminal.selected()
            require(len(selected) == 1, "Selection missing or duplicated")
            require(not any("── " + name + " ──" in selected[0] for name in SECTION_NAMES),
                    "Visual section heading became keyboard selectable")
            visited.append(selected[0])
            terminal.send(b"\x1b[B")
            terminal.wait(lambda: terminal.selected() != selected, "next selectable row")
            if terminal.selected() == before:
                break
        result["keyboard_rows_checked"] = len(visited)
        result["keyboard_final_identity"] = terminal.selected()
        require(len(visited) > 2, "Insufficient keyboard navigation coverage")
        require(terminal.selected() == before, "Navigation did not wrap to initial row")
        terminal.sections.write_text("{ malformed JSON")
        terminal.wait(lambda: "sections config:" in terminal.text(), "visible malformed JSON error")
        require(terminal.section("UI First") and terminal.section("UI Second"),
                "Malformed JSON discarded last valid layout")
        require(terminal.selected() == before, "Malformed config moved selection")
        terminal.screenshot("malformed_last_valid")
        atomic_json(terminal.sections, section_document(first, second, renamed=True))
        terminal.wait(lambda: terminal.section("UI Reloaded") and not terminal.section("UI First"),
                      "fixed JSON live reload")
        require(terminal.selected() == before, "Fixed config moved selection")
        terminal.screenshot("fixed")
        # Unique short title prefixes avoid exact-title/truncation assumptions.
        prefixes = [s.get("name", "")[:18] for s in sessions if len(s.get("name", "")) >= 18]
        checked = 0
        for prefix in set(prefixes):
            if sum(prefix in s.get("name", "") for s in sessions) != 1:
                continue
            occurrences = sum(prefix in line for line in terminal.screen.display)
            require(occurrences <= 1, "Duplicate visible session prefix: " + prefix)
            checked += occurrences
        result["unique_visible_title_prefixes_checked"] = checked
        if not checked:
            result["limitations"].append("No unique visible 18-character titles; duplicate checks cover directory headings only")
        for label in labels.values():
            require(len(terminal.heading_rows(label)) <= 1,
                    "Duplicated directory heading: " + label)
        terminal.sections.unlink()
        terminal.wait(lambda: not any(terminal.section(name) for name in SECTION_NAMES),
                      "deleted config restores section-free layout")
        actual = sorted(alphabetic, key=lambda label: terminal.heading_rows(label)[0])
        require(actual == alphabetic, "Deleted config did not restore alphabetic cwd order")
        require(terminal.selected() == before, "Deletion moved selection")
        terminal.screenshot("deleted_alphabetic")
        result["passed"] = True
    finally:
        result["screenshots"] = terminal.screenshots
        if sys.exc_info()[0]:
            result["failure_screen"] = terminal.text()
        terminal.close()


def scheduled(session):
    # A reminder wake alone is not a deferred/scheduled shelf session.
    return session.get("state") == "scheduled"


def shelves(binary, fixture_bytes, sessions, labels, height, args, result):
    candidates = [s for s in sessions if not scheduled(s)]
    counts = {cwd: sum(s["cwd"] == cwd for s in candidates) for cwd in labels}
    pinned = next((s for s in candidates if counts[s["cwd"]] > 1), None)
    if pinned is None:
        result["limitations"].append("Paused shelf skipped: need an ordinary cwd with two sessions")
        return
    terminal = Terminal(binary, fixture_bytes, labels, height, args.timeout, pinned["id"])
    try:
        terminal.ready()
        terminal.toggle(True, labels)
        terminal.wait(lambda: terminal.heading_rows("Paused"), "paused real-id shelf")
        directories = [row for label in labels.values() for row in terminal.heading_rows(label)]
        paused_row = terminal.heading_rows("Paused")[0]
        require(directories and max(directories) < paused_row, "Paused must follow directories")
        require(terminal.screen.display[paused_row - 1].strip() == "─" * 158,
                "Paused needs a full-width divider directly above")
        require(not terminal.screen.display[paused_row - 2].strip(),
                "Divider needs one blank row above")
        require(terminal.screen.display[paused_row - 3].strip(),
                "Old oversized gap remains above Paused")
        if any(scheduled(s) for s in sessions):
            terminal.wait(lambda: terminal.heading_rows("Scheduled"), "real deferred shelf")
            require(paused_row < terminal.heading_rows("Scheduled")[0],
                    "Expected directory groups, then Paused, then Scheduled")
            terminal.send(b"\x19")
            terminal.wait(lambda: any(terminal.heading_rows(s["cwd"])
                                      for s in sessions if scheduled(s)), "expanded Scheduled directory")
            # Require a unique real title prefix below Scheduled, when available.
            shelf_row = terminal.heading_rows("Scheduled")[0]
            prefixes = [s.get("name", "")[:18] for s in sessions if scheduled(s)
                        and len(s.get("name", "")) >= 18]
            if prefixes:
                terminal.wait(lambda: any(prefix in "\n".join(terminal.screen.display[shelf_row + 1:])
                                          for prefix in prefixes), "real scheduled title on expanded shelf")
            else:
                result["limitations"].append("No long deferred title prefix; checked expanded directory only")
        else:
            result["limitations"].append("Scheduled shelf skipped: fixture has no deferred state")
        terminal.screenshot("bottom_shelves")
        result["passed"] = True
    finally:
        result["screenshots"] = terminal.screenshots
        if sys.exc_info()[0]:
            result["failure_screen"] = terminal.text()
        terminal.close()


def scope_filtering(binary, fixture_bytes, sessions, labels, height, args, result):
    """Change only isolated local scope state, never fixture paths or providers."""
    ordinary = {s["cwd"] for s in sessions if not scheduled(s)}
    cwds = set(labels)
    # Exclude parents even when their child rows happen to be scheduled.
    leaves = [cwd for cwd in ordinary if not any(
        other != cwd and Path(cwd) in Path(other).parents for other in cwds)]
    require(leaves and len(ordinary) >= 2,
            "Scope test needs two ordinary cwds and a leaf work cwd")
    work = sorted(leaves, key=lambda cwd: (-len(Path(cwd).parts), cwd))[0]
    require(Path(work).is_dir(),
            "Scope test requires actual fixture work cwd to exist in Linux Space: " + work +
            "; prepare fixture directories before running (harness never creates them)")
    canonical_work = Path(work).resolve(strict=True)
    # Existing symlinks must not silently classify a second fixture cwd as work.
    for cwd in cwds - {work}:
        resolved = Path(cwd).resolve()
        require(resolved != canonical_work and canonical_work not in resolved.parents,
                "Fixture cwd resolves inside selected work root: " + cwd)
    personal = sorted(ordinary - {work})[0]
    config = {"sections": [{"name": "UI Mixed", "directories": [work, personal]}]}
    result.update(work_cwd=work, personal_cwd=personal,
                  expected_work_sessions=sum(s["cwd"] == work for s in sessions),
                  expected_personal_sessions=sum(s["cwd"] != work for s in sessions))
    terminal = Terminal(binary, fixture_bytes, labels, height, args.timeout,
                        sections_config=config, work_roots=[work])
    try:
        terminal.ready()
        terminal.toggle(True, labels)
        terminal.wait(lambda: terminal.section("UI Mixed") and
                      terminal.heading_rows(labels[work]) and
                      terminal.heading_rows(labels[personal]), "initial mixed work/personal section")
        original_config = terminal.sections.read_bytes()
        terminal.screenshot("scope_initial_all")
        # Only prefixes actually observed in the original real-data frame are
        # used as leakage witnesses. Hidden pages are not claimed as covered.
        witnesses = []
        initial = terminal.text()
        for session in sessions:
            title = session.get("name", "")
            prefix = title[:18]
            if len(prefix) == 18 and prefix in initial and sum(
                    prefix in s.get("name", "") for s in sessions) == 1:
                witnesses.append((session["cwd"], prefix))
        result["visible_title_witnesses"] = len(witnesses)
        if not witnesses:
            result["limitations"].append("No unique visible title witnesses; scope leakage checked by directory headings")
        result["scope_changes_ms"] = {}
        for name, work_only, personal_only in (
                ("personal", False, True), ("work", True, False),
                ("personal_again", False, True), ("all_restored", False, False)):
            expected = ordinary - {work} if personal_only else ({work} if work_only else ordinary)
            forbidden = {work} if personal_only else (cwds - {work} if work_only else set())
            scope_label = "Personal only" if personal_only else ("Work only" if work_only else None)

            def rendered_scope():
                visible = {cwd for cwd, label in labels.items() if terminal.heading_rows(label)}
                scope_shown = (scope_label in terminal.text() if scope_label else
                               not any(label in terminal.text() for label in ("Work only", "Personal only")))
                return (scope_shown and terminal.section("UI Mixed")
                        and visible == expected)

            start = time.perf_counter_ns()
            atomic_json(terminal.state / "work-view.json",
                        {"work_only": work_only, "personal_only": personal_only})
            terminal.wait(rendered_scope, "live " + name + " scope and exact visible directory set")
            result["scope_changes_ms"][name] = (time.perf_counter_ns() - start) / 1e6
            require(terminal.sections.read_bytes() == original_config,
                    "Scope change modified sections config")
            # The shared section must still own whichever mixed directory is
            # allowed, rather than privacy filtering replacing the section map.
            mixed_row = next(i for i, line in enumerate(terminal.screen.display)
                             if line.strip().strip("─").strip() == "UI Mixed")
            for cwd in {work, personal} & expected:
                require(mixed_row < terminal.heading_rows(labels[cwd])[0],
                        "Allowed mixed-section directory lost its heading")
            if work_only:
                require(not terminal.section("Other"), "Work scope leaked an unlisted directory")
            forbidden_prefixes = [prefix for cwd, prefix in witnesses if cwd in forbidden]
            terminal.wait(lambda: not any(prefix in terminal.text() for prefix in forbidden_prefixes),
                          "no forbidden real-session title leakage in " + name)
            require(rendered_scope(), "Scope layout changed during leakage check")
            terminal.screenshot("scope_" + name)
        result["passed"] = True
    finally:
        result["screenshots"] = terminal.screenshots
        if sys.exc_info()[0]:
            result["failure_screen"] = terminal.text()
        terminal.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline_bin", type=Path)
    parser.add_argument("candidate_bin", type=Path)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--repeats", type=int, default=24)
    parser.add_argument("--timeout", type=float, default=15)
    args = parser.parse_args()
    require(sys.platform.startswith("linux"), "Run in a Linux Space, never on the host Mac")
    require(args.repeats >= 20, "At least 20 samples per direction required")
    fixture_bytes = args.fixture.read_bytes()
    document = json.loads(fixture_bytes)
    sessions = document["sessions"]
    require(sessions and len({s["id"] for s in sessions}) == len(sessions),
            "Fixture must contain real sessions with unique ids")
    require(all(s.get("runtime", {}).get("kind") == "host" for s in sessions),
            "This harness requires normalized host-only sessions for exact cwd aliases")
    cwds = sorted({s["cwd"] for s in sessions})
    require(all(Path(cwd).is_absolute() for cwd in cwds), "Expected absolute fixture cwds")
    labels = {cwd: "Dir%04d" % i for i, cwd in enumerate(cwds)}
    # Fits all initial pages (25/session group), headings, shelves, and chrome.
    height = max(100, 40 + 4 * len(cwds) + len(sessions))
    require(height <= 60000, "Fixture exceeds PTY row limit")
    result = {"passed": False, "fixture_sha256": hashlib.sha256(fixture_bytes).hexdigest(),
              "sessions": len(sessions), "directory_labels": labels,
              "dimensions": [160, height], "benchmark_dimensions": [160, 40],
              "baseline": {}, "candidate": {},
              "layout": {"limitations": []}, "shelves": {"limitations": []},
              "scope_filtering": {"limitations": []},
              "limitations": [
                  "Initial 25-row pages only; no claim of full hidden-page recall",
                  "Unique visible title prefixes detect duplicates only where unambiguous",
                  "Parser display treats orphan empty wide-cell stubs as blanks; PTY bytes and cell data remain unchanged",
                  "Keyboard session identities use directory/group plus visible 18-character title prefix",
                  "Timing is input-to-rendered changed heading, not a whole-frame compositor fence",
                  "Matched performance uses identical section config and byte-identical real dataset on both binaries",
                  "Scope filtering requires selected deepest leaf fixture cwd to exist in Linux Space",
                  "No providers, live server, model, or usage account integration exercised"]}
    try:
        paired_benchmark(args.baseline_bin.resolve(), args.candidate_bin.resolve(),
                         fixture_bytes, labels, args, result)
        result["comparison"] = {direction: {
            key.removesuffix("_ms") + "_delta_ms": result["candidate"][direction][key] - result["baseline"][direction][key]
            for key in ("p50_ms", "p95_ms", "max_ms")} for direction in ("directory", "status")}
        layout(args.candidate_bin.resolve(), fixture_bytes, sessions, labels, height, args, result["layout"])
        shelves(args.candidate_bin.resolve(), fixture_bytes, sessions, labels, height, args, result["shelves"])
        scope_filtering(args.candidate_bin.resolve(), fixture_bytes, sessions, labels, height, args,
                        result["scope_filtering"])
        result["passed"] = True
    except Exception as error:
        result["error"] = str(error)
        result["traceback"] = traceback.format_exc()
    output = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    if args.output:
        # Explicit output only; never write screenshots beside an input fixture.
        fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w") as handle:
            handle.write(output)
    else:
        sys.stdout.write(output)
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())

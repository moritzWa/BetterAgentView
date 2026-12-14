#!/usr/bin/env python3
"""Linux Space only: matched real-row raw-PTY status replay, no provider I/O.

Usage: test-status-precedence.py BASELINE CANDIDATE SNAPSHOT OUTPUT [REPEATS]
The unchanged observed rows and controlled variants are recorded separately.
Private snapshots and rendered evidence must not be committed.
"""
import copy
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import signal
import struct
import sys
import termios
import time

spec = importlib.util.spec_from_file_location("sections", Path(__file__).with_name("test-sections-ui.py"))
h = importlib.util.module_from_spec(spec)
spec.loader.exec_module(h)


def replay(binary, fixture, links, parent_id, expected, repeats):
    parent = next(s for s in fixture["sessions"] if s["provider_session_id"] == parent_id)
    labels = {cwd: f"Status replay {index + 1}" for index, cwd in
              enumerate(sorted({s["cwd"] for s in fixture["sessions"]}))}
    initial, navigation, rss = [], [], []
    evidence = None
    for _ in range(repeats):
        start = time.perf_counter_ns()
        terminal = h.Terminal(Path(binary).resolve(), json.dumps(fixture).encode(), labels,
                              80, 15, parent_links=links)
        try:
            terminal.wait(lambda: parent["name"][:20] in terminal.text(), "real parent row")
            if terminal.status():
                terminal.toggle(True, labels)
            terminal.wait(lambda: parent["name"][:20] in terminal.text(), "directory parent row")
            initial.append((time.perf_counter_ns() - start) / 1e6)
            row = next(line for line in terminal.screen.display if parent["name"][:20] in line)
            if expected:
                h.require(expected in row, f"expected {expected}: {row}")
            before = terminal.selected()
            start = time.perf_counter_ns()
            terminal.send(b"\x1b[B")
            terminal.wait(lambda: terminal.selected() != before, "one arrow changes selection")
            navigation.append((time.perf_counter_ns() - start) / 1e6)
            h.require(len(terminal.screen.display) == 80, "constant terminal geometry")
            chosen = terminal.selected()
            for height in (81, 80):
                sequence = terminal.read_sequence
                terminal.screen.resize(lines=height, columns=160)
                fcntl.ioctl(terminal.master, termios.TIOCSWINSZ, struct.pack("HHHH", height, 160, 0, 0))
                os.killpg(terminal.process.pid, signal.SIGWINCH)
                terminal.wait(lambda: terminal.read_sequence > sequence and terminal.selected() == chosen,
                              "resize preserves selected row")
                h.require(len(terminal.screen.display) == height, "expected resize geometry")
            status = Path(f"/proc/{terminal.process.pid}/status").read_text()
            rss.append(int(next(line.split()[1] for line in status.splitlines() if line.startswith("VmHWM:"))))
            evidence = terminal.text()
        finally:
            terminal.close()
    return dict(initial=h.summary(initial), navigation=h.summary(navigation),
                max_rss_kib=max(rss), geometry_cursor_checks=2 * repeats, rendered=evidence)


def compare(baseline, candidate, fixture, links, parent_id, expected, repeats):
    builds = dict(baseline=(baseline, None), candidate=(candidate, expected))
    samples = {name: [] for name in builds}
    # Adjacent matched samples reduce drift from unrelated host load. Alternate
    # which build runs first rather than measuring long single-build blocks.
    for iteration in range(repeats):
        for name in (("baseline", "candidate") if iteration % 2 == 0 else ("candidate", "baseline")):
            binary, label = builds[name]
            samples[name].append(replay(binary, fixture, links, parent_id, label, 1))
    return {name: dict(
        initial=h.summary([value for sample in data for value in sample["initial"]["samples_ms"]]),
        navigation=h.summary([value for sample in data for value in sample["navigation"]["samples_ms"]]),
        max_rss_kib=max(sample["max_rss_kib"] for sample in data),
        geometry_cursor_checks=sum(sample["geometry_cursor_checks"] for sample in data),
        rendered=data[-1]["rendered"],
    ) for name, data in samples.items()}


def main():
    baseline, candidate, source, output = sys.argv[1:5]
    repeats = int(sys.argv[5]) if len(sys.argv) > 5 else 12
    observed = json.loads(Path(source).read_text())
    h.require(len(observed["sessions"]) >= 3, "need at least three real rows")
    parent_id = sys.argv[6] if len(sys.argv) > 6 else next(
        s["provider_session_id"] for s in observed["sessions"]
        if s.get("raw_state") == "turn interrupted")
    others = [s["provider_session_id"] for s in observed["sessions"] if s["provider_session_id"] != parent_id]
    results = {"real_rows": len(observed["sessions"]), "repeats": repeats,
               "limitations": "Real observed normalized rows; controlled state variants explicitly named. Provider I/O, classifier models and search migration disabled. No shared app install/restart.",
               "cases": {}}
    for case in ("observed", "controlled-live-child", "controlled-failed-child",
                 "controlled-old-failure", "controlled-hard-question", "controlled-failure-live-sibling",
                 "controlled-active-parent", "captured-job-error-parent", "controlled-approval-with-live-child"):
        if len(sys.argv) > 8 and case not in sys.argv[8:]:
            continue
        fixture = copy.deepcopy(observed)
        rows = {s["provider_session_id"]: s for s in fixture["sessions"]}
        case_parent_id = sys.argv[7] if case == "captured-job-error-parent" and len(sys.argv) > 7 else parent_id
        parent, child, sibling = rows[case_parent_id], rows[others[0]], rows[others[1]]
        links = []
        expected = "Died"
        if case != "observed":
            parent.update(state="needs_input", raw_state="turn interrupted", updated_at=1000)
            child.update(state="working", raw_state="server busy", updated_at=2000)
            links = [dict(child=child["provider_session_id"], parent=parent_id)]
            expected = "Waiting"
            if case in ("controlled-failed-child", "controlled-old-failure", "controlled-failure-live-sibling"):
                parent.update(state="task_done", raw_state="managed_server")
                child.update(state="needs_input", raw_state="turn failed")
                expected = "Child failed"
            if case == "controlled-old-failure":
                parent["updated_at"] = 3000
                expected = "Task done"
            if case == "controlled-hard-question":
                parent["raw_state"] = "permission requested"
                expected = "Needs input"
            if case == "controlled-approval-with-live-child":
                parent.update(state="needs_input", raw_state="asked in last message",
                              summary="I need your approval to deploy.")
                expected = "Needs input"
            if case == "controlled-active-parent":
                parent.update(state="working", raw_state="server busy")
                child.update(state="needs_input", raw_state="turn failed")
                expected = "Working"
            if case == "captured-job-error-parent":
                # The production SQL/Job.Info pipeline is covered by the Rust
                # missing-terminal-publication regression. Replay its resulting
                # native-parent state without inventing a visible child row.
                parent.update(state="needs_input", raw_state="child turn failed", summary="Still under review")
                links = []
                expected = "Child failed"
            if case == "controlled-failure-live-sibling":
                sibling.update(state="working", raw_state="server busy")
                links.append(dict(child=sibling["provider_session_id"], parent=parent_id))
                expected = "Waiting"
        results["cases"][case] = compare(baseline, candidate, fixture, links, case_parent_id, expected, repeats)
    Path(output).write_text(json.dumps(results, indent=2))
    print(json.dumps({name: {build: {k: v for k, v in data.items() if k != "rendered"}
                              for build, data in builds.items()}
                      for name, builds in results["cases"].items()}, indent=2))


if __name__ == "__main__":
    main()

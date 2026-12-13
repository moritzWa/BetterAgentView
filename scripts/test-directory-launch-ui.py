#!/usr/bin/env python3
"""Real-snapshot directory launch regression. Run only in a Linux Space.

Usage: test-directory-launch-ui.py BASELINE CANDIDATE SNAPSHOT OUTPUT
Uses isolated config and raw PTYs; never submits a model prompt.
"""
import importlib.util
import json
from pathlib import Path
import sys
import time

spec = importlib.util.spec_from_file_location(
    "sections", Path(__file__).with_name("test-sections-ui.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def run(binary, fixture, labels, scope):
    print("running", binary, scope, flush=True)
    roots = list(labels) if scope == "work" else ["/work-only"]
    terminal = ui.Terminal(Path(binary), fixture, labels, 240, 15, work_roots=roots)
    samples, checks = [], []
    try:
        terminal.ready()
        terminal.toggle(True, labels)
        ui.atomic_json(terminal.state / "work-view.json", {
            "work_only": scope == "work", "personal_only": scope == "personal"})
        if scope != "all":
            terminal.wait(lambda: ("Work only" if scope == "work" else "Personal only")
                          in terminal.text(), "scope applied")
        for repeat in range(12):
            name = ("calendar", "personal-crm")[repeat % 2]
            target = "group:" + name
            for _ in range(200):
                if terminal.selected() == [target]:
                    break
                before = terminal.read_sequence
                terminal.send(b"\x1b[B")
                terminal.wait(lambda: terminal.read_sequence > before, "navigation frame")
            ui.require(terminal.selected() == [target], "target directory selected")
            start = time.perf_counter_ns()
            terminal.send(b"t")
            terminal.wait(lambda: "harness" in terminal.text(), "new-session header")
            samples.append((time.perf_counter_ns() - start) / 1e6)
            header = next(line.strip() for line in terminal.screen.display
                          if "harness" in line)
            checks.append({"selected": name, "header": header,
                           "correct": header.startswith(name + " ")})
            print(scope, repeat, header, flush=True)
            if repeat < 2:
                terminal.screenshot(scope + "-" + name)
            terminal.send(b"\x1b")
            terminal.wait(lambda: "harness" not in terminal.text(), "draft closed")
        return {"latency": ui.summary(samples), "checks": checks,
                "screenshots": terminal.screenshots}
    finally:
        terminal.close()


def main():
    baseline, candidate, snapshot, output = sys.argv[1:]
    fixture = Path(snapshot).read_bytes()
    sessions = json.loads(fixture)["sessions"]
    labels = {s["cwd"]: Path(s["cwd"]).name for s in sessions}
    for cwd in labels:
        Path(cwd).mkdir(parents=True, exist_ok=True)
    result = {"sessions": len(sessions), "model_calls": 0,
              "fixture_sha256": ui.hashlib.sha256(fixture).hexdigest(),
              "harness_sha256": ui.hashlib.sha256(Path(__file__).read_bytes()).hexdigest()}
    for build, binary in [("baseline", baseline), ("candidate", candidate)]:
        result[build] = {"sha256": ui.hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
                         "scopes": {scope: run(binary, fixture, labels, scope)
                                    for scope in ("all", "work", "personal")}}
    Path(output).write_text(json.dumps(result, indent=2))
    for build in ("baseline", "candidate"):
        for scope, data in result[build]["scopes"].items():
            print(build, scope, sum(c["correct"] for c in data["checks"]),
                  "/", len(data["checks"]), data["latency"])
    ui.require(all(c["correct"] for data in result["candidate"]["scopes"].values()
                   for c in data["checks"]), "candidate directory mismatch")
    ui.require(any(not c["correct"] for scope in ("work", "personal")
                   for c in result["baseline"]["scopes"][scope]["checks"]),
               "baseline must reproduce the scoped-directory bug")


if __name__ == "__main__":
    main()

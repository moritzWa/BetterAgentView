#!/usr/bin/env python3
"""Measure the incremental discovery SQL on a full real session-metadata export.

Run in a Linux Space after builds finish. This is NOT a provider/server or
full-discovery benchmark: it isolates the added query and checks its plan.
No transcripts, production mutation or fabricated subset is needed.
"""
import json
import math
from pathlib import Path
import re
import sqlite3
import statistics
import sys
import time


def stats(samples):
    ordered = sorted(samples)
    return dict(count=len(ordered), p50_ms=statistics.median(ordered),
                p95_ms=ordered[math.ceil(len(ordered) * .95) - 1], max_ms=max(ordered))


def main():
    metadata, output = sys.argv[1:3]
    rows = json.loads(Path(metadata).read_text())
    db = sqlite3.connect(":memory:")
    fields = ("id", "parent_id", "title", "time_busy", "time_idle", "time_archived", "idle_outcome", "metadata")
    db.execute("CREATE TABLE session_v2(id TEXT PRIMARY KEY,parent_id TEXT,title TEXT,time_busy INTEGER,time_idle INTEGER,time_archived INTEGER,idle_outcome TEXT,metadata TEXT)")
    db.execute("CREATE INDEX session_v2_parent_idx ON session_v2(parent_id)")
    db.executemany("INSERT INTO session_v2 VALUES(?,?,?,?,?,?,?,?)",
                   [tuple(row.get(key) for key in fields) for row in rows])
    roots = [row["id"] for row in rows if row["parent_id"] is None]
    source = Path(__file__).resolve().parents[1] / "src/adapters/opencode_db.rs"
    implementation = source.read_text().split("fn failed_subagent_parents_in(", 1)[1]
    query = re.search(r'"(WITH RECURSIVE tree.*?)",', implementation, re.S).group(1)
    jobs = json.loads(Path(sys.argv[3]).read_text()) if len(sys.argv) > 3 else []
    latest = {}
    for job in jobs:
        child = job.get("childSessionID")
        generation = (job["time"]["started"], job["time"].get("completed", 0))
        if child and generation > latest.get(child, ((-1, -1), None))[0]:
            latest[child] = (generation, job)
    errors = {child: dict(parent=job["sessionID"], started=job["time"]["started"],
                          completed=job["time"]["completed"])
              for child, (_, job) in latest.items()
              if job["status"] == "error" and job["time"].get("completed", -1) >= job["time"]["started"]}
    params = {"1": json.dumps(roots), "2": json.dumps(errors)}
    plan = [list(row) for row in db.execute("EXPLAIN QUERY PLAN " + query, params)]
    assert any("session_v2_parent_idx" in str(row) for row in plan), plan
    baseline = "SELECT id FROM session_v2 WHERE id IN (SELECT value FROM json_each(?1))"
    timings = {"baseline_root_lookup": [], "candidate_lookup_plus_failures": [], "new_failure_query": []}
    failures = []
    # Matched, alternating passes on the same full metadata and warm cache.
    for iteration in range(210):
        for candidate in ((False, True) if iteration % 2 else (True, False)):
            start = time.perf_counter_ns()
            list(db.execute(baseline, params))
            if candidate:
                query_start = time.perf_counter_ns()
                failures = list(db.execute(query, params))
                query_ms = (time.perf_counter_ns() - query_start) / 1e6
            elapsed = (time.perf_counter_ns() - start) / 1e6
            if iteration >= 10:
                timings["candidate_lookup_plus_failures" if candidate else "baseline_root_lookup"].append(elapsed)
                if candidate:
                    timings["new_failure_query"].append(query_ms)
    result = dict(real_sessions=len(rows), all_roots=len(roots), real_jobs=len(jobs), job_errors=len(errors), failure_roots=len(failures),
                  queries_per_refresh={"baseline": 1, "candidate": 2},
                  plan=plan, timings={key: stats(value) for key, value in timings.items()},
                  limitations="Warm in-memory full real session metadata. Isolates one added query, not full provider discovery or server contention.")
    Path(output).write_text(json.dumps(result, indent=2))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()

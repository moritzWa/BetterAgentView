# Scoped directory launch regression

Baseline: origin/main 1ad7c08f3a362452e997fc8b88da6f2ab8c95cb7.
Candidate app.rs SHA256: 91963ef86173c17f85a3c7b3bd81ac9db8ab6ac4c45894cd0ad2b0a55af25013.

The scoped launch path read only selected sessions, not directory headers.
Selecting a header therefore fell back to the first in-scope snapshot session.
The candidate resolves the selected header before falling back, and uses the
project root in directory view, including grouped worktrees.

## Real-data PTY run

Ran scripts/test-directory-launch-ui.py in an isolated Linux Cua Space,
with 67 real discovered sessions, identical 160 x 240 PTYs, debug builds,
and 12 alternating directory selections per scope and build.
No session subset was removed. Directory display aliases use their basenames.
Isolated HOME/XDG paths; no live providers, model requests, or session launches.
Empty guest directories reproduce the real cwd paths for scope classification.
For the work-scope test only, all fixture folders are classified as work;
for personal scope, none are. Production work roots are not changed.

The measured interval is typing the first prompt character to a fully rendered
composer header plus the harness's 10 ms output-quiet fence. It is not a server
launch/transcript benchmark. Index migration is not involved in this path.

| Build / scope | Correct header | p50 ms | p95 / max ms |
| --- | ---: | ---: | ---: |
| Baseline / All | 12/12 | 42.64 | 53.40 |
| Baseline / Work | 1/12 | 41.52 | 48.59 |
| Baseline / Personal | 0/12 | 41.38 | 49.40 |
| Candidate / All | 12/12 | 41.26 | 48.03 |
| Candidate / Work | 12/12 | 41.65 | 49.69 |
| Candidate / Personal | 12/12 | 41.50 | 49.04 |

No material latency regression. Unit coverage also asserts the emitted Launch
cwd for All, Work and Personal scopes with a grouped worktree.
Library suite: 1,368 passed, 21 ignored.

## Reproducibility hashes (SHA256)

- Snapshot: 1f69ed71957c84a6c8a87fdb81aff3161f49fab7229ff8069870c92929abdb36
- Harness: a3e628a868f12f9c415cd794787707fd4002c6b0151a3bf4c4a5d18caca98f60
- Shared PTY helper: cfe005903838a617115d15a8fdf054fa9a27ac4b50f0932f6c3d3fab65a22549
- Baseline binary: 84dcd96aed94dd7116acb070096c32f0463d5391414265a46197bf66dba90b59
- Candidate binary: 0db96303afcaea46bdeaab282b3257e2e809caa028e8b797c28be2fa3c76681c

Private raw results and rendered terminal captures are retained outside git in
the owner's Documents/_scratch/2026-12-13-directory-selection/results.json.

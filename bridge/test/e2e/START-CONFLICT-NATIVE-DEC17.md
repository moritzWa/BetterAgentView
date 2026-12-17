# Start-conflict native verification, December 17, 2026

## Result and scope

Both baseline and candidate passed the isolated native workflow. The baseline
**reproduced unsafe recovery guidance**: after OpenCode had created the original
session, changed arguments with the original operation ID returned `not_sent`,
omitted its receipt and suggested a new ID. The candidate returned `uncertain`,
the original public receipt and its real session ID, without task text, and
warned against automatically submitting a new operation.

Final local runs made **34 genuine native MCP tool calls per version**. Five new
requests created five different native sessions, each with exactly one matching
user prompt. Requests one and five had identical raw directory and text, but
different IDs. All four forms resolved to the receiver's canonical Understand
directory: `code/understand`, `Code/understand`, `~/Code/understand`,
`understand`.

Exact retries before/after admission created no duplicate session or prompt.
Changed text was rejected both while queued and after admission; changed
directory spelling/title was also rejected, preserving the original receipt.
A traversal request named `start_session` as the failed action and created no
session. A separately sent marker, including an exact retry and two delivery
passes, appeared once in receiver history.

Real components: Linux native OpenCode services and SQLite histories; separate
MCP runner and receiver with independent HOME/config/ports; full HTTPS Worker
application; native Rust connector start/sync/send paths. Fixture components:
deterministic local OpenAI-compatible model, PGlite PostgreSQL, in-memory
Durable Object gate, self-signed loopback TLS, and a stage-only native credential
lookup reading an explicit fixture JSON file. That lookup checks endpoint,
device and epoch, accepts only `startqa_` devices, and is restored after building.
No paid model, host Keychain, desktop, production owner grant or owner session
was used or mutated. The native fork binary reports
`v0.0.0-restart-handoff-202612140446`.

## Performance

Full HTTPS measurements use the same workload and fixture sizes, 40 warm
samples/path/version after one warm pass. Sequential run order showed shared
host-load drift: unchanged status/catalog paths shifted too. The first matched
run had baseline/candidate new-request p95 16.06/9.86 ms; reversing order yielded
14.88/20.40 ms. These are not evidence of either a production speedup or a
causal regression.

The acceptance comparison alternates baseline/candidate order per input in one
process and shares the database/gate. It replays a receipt whose session ID was
verified in the real receiver history. Each sample constructs a fresh Request,
runs full `application.fetch` authentication/MCP/SQL/error formatting and consumes
the JSON response. Ten warm iterations precede **200 samples/path/version**.
Network/TLS, model and native execution are excluded from this paired comparison;
those components are covered by the separate native workflow above.

Milliseconds, p50 / p95 / max:

| Path | Baseline | Candidate |
| --- | ---: | ---: |
| New request | 2.432 / 6.017 / 11.669 | 2.433 / 5.705 / 10.823 |
| Exact retry | 2.288 / 3.859 / 7.376 | 2.238 / 4.083 / 8.516 |
| Conflict | 2.231 / 3.631 / 8.758 | 2.296 / 4.237 / 13.900 |
| Status | 1.976 / 3.220 / 8.949 | 1.950 / 3.382 / 10.848 |

No material median regression: the changed conflict path added 0.065 ms at
p50 and 0.605 ms at p95 in this final-guidance run. An earlier independent paired run had
baseline/candidate conflict p50 3.887/3.902 ms and p95 6.619/7.470 ms.
These are local measurements, not production latency guarantees.

After the final one-string guidance correction permitting a fresh ID following
a confirmed original failure without a created session, only delivery.mjs was
synced. Candidate native correctness and the paired benchmark were rerun:
34 native MCP calls, five distinct starts, one exact prompt per session, correct
queued/admitted conflict receipts, safe traversal rejection and send deduplication
all passed. The table and delivery.mjs hash below identify that final run.

## Full metadata replay

A fresh read-only transaction exported every row's ID, directory and update/archive
timestamps: **7,240 V2 + 1,036 legacy rows**, **6,977 merged unarchived rows**,
**496 distinct historical paths**. No titles or conversation content were read.
A read-only filesystem manifest found 49 existing historical paths. The Linux
replay recreated only manifest-observed directories/symlinks; missing historical
worktrees remained missing.

The unchanged native resolver/catalog passed full recall: **41/41 allowed
canonical projects**, exact session counts and recency, `partial=false`, and all
41 home-relative forms. The 169-input workload includes all allowed projects'
absolute, tilde, basename and casing forms, no-match/excluded inputs and one
explicitly supplemental ambiguity fixture. Catalog construction, 30 samples:
p50/p95/max **8.23/12.99/13.57 ms**. These are Linux replay costs, not macOS
filesystem measurements or a full-history server benchmark. Native resolver
source was unchanged between baseline and candidate.

## Reproduce

Use an approved reachable Linux Space **headlessly**, with a unique owned
`/tmp/startqa-<suffix>` directory. Never reuse another session's stage, ports or
desktop. These runs used `local:profile-proof-pb9z`, ports 32741/32742 for receiver,
32751/32752 for runner and 32744 for the loopback Worker.

1. Stage `src`, `Cargo.toml`, `Cargo.lock`, `docs`, `scripts` and `bridge`,
   excluding node_modules/targets/git state. Put the tested Linux native binary
   at `$STARTQA_STAGE/native-opencode`. The original existing artifact was
   `~/Documents/AgentView-OpenCode/restart-handoff/artifacts/opencode-linux-arm64-v4`.
   Run `npm ci --ignore-scripts --no-audit --no-fund` in staged `bridge`.
2. Copy staged `bridge` to `$STARTQA_STAGE/baseline/bridge`; overlay
   `private/{starts.mjs,delivery.mjs,mcp.mjs,mcp.mts}` from baseline
   `47d6f7b7ad50adc29fb10e6e7594d677a7751a4e`.
3. Generate `key.pem`/`cert.pem` in the stage with a self-signed certificate
   containing `subjectAltName=IP:127.0.0.1`. Build the fixture through the HOST
   heavy-job queue:

   ```sh
   python3 ~/.claude/scripts/heavy-job.py --wait -- \
     cua sandbox exec --timeout 0 SPACE -- \
     'STARTQA_STAGE=STAGE python3 STAGE/bridge/test/e2e/start-conflict-build.py'
   ```

4. Run each local variant, then the paired benchmark through the same queue:

   ```sh
   STARTQA_STAGE=STAGE STARTQA_VARIANT=baseline node STAGE/bridge/test/e2e/start-conflict-local.mjs
   STARTQA_STAGE=STAGE STARTQA_VARIANT=candidate node STAGE/bridge/test/e2e/start-conflict-local.mjs
   STARTQA_STAGE=STAGE node STAGE/bridge/test/e2e/start-conflict-bench.mjs
   ```

   Replace STAGE/SPACE with the owned paths/name. Local wrapper credentials live
   only in the stage. Unique run names permit safe reruns. Each run deletes its
   receiver sessions, syncs tombstones and stops both owned native services;
   evidence is stage-local under `evidence/`.
5. Metadata export: `start-conflict-metadata.py HISTORY_DB PREFIX` reads the
   source in SQLite read-only mode. Replay with existing `directory-bench.rs`,
   changing its sentinel to the owned metadata file and supplying an identical
   copy of unchanged `start.rs` as `start-baseline.rs`. Its paired identity
   checks verify unchanged resolver answers, not a new resolver optimization.

## Deployed smoke

Run only after a deployment/version notice. From the host worktree, after
recreating an owned stage with the reproduction steps above:

```sh
BAV_STARTQA_DEPLOY_APPROVED=1 STARTQA_TEST_SPACE=local:profile-proof-pb9z \
STARTQA_STAGE=/tmp/startqa-0I0R node bridge/test/e2e/start-conflict-remote.mjs
```

The wrapper creates a short-lived synthetic-source pair/grant, runs the native
remote HTTPS MCP workflow, then revokes credentials, removes fixture-source rows
and verifies the owner's primary source is unchanged. The receiver remains
separate from the runner. No owner history is replayed into cloud fixtures.
The native build and installed-bridge release gate remain separate checks.

**PASS** against Worker `94e57cd7-8f8c-4bfe-b0fe-0e8d4968d9fc`, deployed from
origin/main `e8d8b2c` after PR #142 (Make MCP session-start conflict recovery safe
and retryable). Parent deployment evidence: official deploy passed 296 tests and
the installed-bridge release gate passed in 38 seconds. This native smoke is
separate evidence, not a replacement for that gate.

The final native OpenCode runner performed **34 actual remote HTTPS MCP calls**
with a short-lived isolated-source grant. Five requests created five distinct
native receiver sessions, covering all four directory forms and an exact raw
directory/text repeat with a new ID. Every task appeared exactly once. Exact
retries and changed-payload conflicts created no duplicate; queued/admitted
conflicts exposed the original public receipt, including the admitted native
session ID, without task text. The real send marker appeared once after retry
and two delivery passes. Traversal was safely rejected with the correct action.
The consistent runner-history backup passed SQLite integrity and contained 34
native tool parts. The model remained deterministic/local; cloud transport,
Worker, database and native receiver history were real.

The first remote attempt also completed all 34 native calls successfully, then
an optional Python urllib direct-performance request returned HTTP 403. That
was not a native MCP tool failure. The deployed harness now skips that local-only
microbenchmark, and the full 34-call native workflow was rerun successfully.
No production latency benchmark is claimed; the accepted comparison remains
the paired local benchmark above.

Both attempts deleted every receiver session through the native API, synced
tombstones, stopped their services and removed the guest credential file.
Both grants were revoked and fixture-source rows deleted. An independent
read-only check found zero rows for each source in all nine checked tables:
av_staged_deletes, av_messages, av_baselines, av_receipts, av_sessions, av_outbox,
av_starts, av_credentials and av_pairings. The wrapper compared the owner's
primary source before and after each attempt and confirmed it was unchanged.
No production owner session was mutated.

## Exact SHA-256 evidence

Baseline commit: `47d6f7b7ad50adc29fb10e6e7594d677a7751a4e`.
Hashes identify the exact tested files/binaries, not merely a branch label.

| Artifact | SHA-256 |
| --- | --- |
| Baseline starts.mjs | `59d942b419f45cc338aff2a56bd39dd906a0fb59e70db024e8ccbf1b8376ca54` |
| Baseline delivery.mjs | `6926c57f419848a62dd3c3ea9ecd38569e5e696ad9ee057cfceb51e249ce22b7` |
| Baseline mcp.mjs | `c7cc6d2ed47e467192385378007417599520b5d66602d5a2b0132c917904c04d` |
| Candidate starts.mjs | `d77cfacf5172bb4a582e20782d9ceb924977f5de6e19cdaea8621abbe9dc08cd` |
| Candidate delivery.mjs | `f01e4f81d52d00e71a1fd372574f03b7ba159145c27319fb99941d9be4207a60` |
| Candidate mcp.mts | `393dd97c16d55a078b1bbb6af3552c379921cd5daf726a5f2df4d3785eed0349` |
| Candidate contract.mts | `8c09be36dc95956745917223bb1c595d8491ebbfe3c1d1065fe52f94353faf07` |
| Candidate generated mcp.mjs | `a4d763ebc1bea7a1d9d54068a3191abfe7f745b17e21bada42798f6276cc30cd` |
| Unchanged native start.rs | `8851a13bd46e1a8dff3faef89e385cd6c1cf61920543c9ac657757d3ddc3db93` |
| Native OpenCode | `b3fa3297267face4644101b085d82f3710cd7e5a1539a1b94b8ab5b0e1afc1d8` |
| Fixture bav | `292d60cf8fd7c678329105c215a245102518c6d888cd8fb6047628d68b2c9141` |
| Fixture start probe | `a497deaa1b4d1e6f08873d75395f6feeb812c0e41ab3900169486f082f30d327` |
| start-conflict-build.py | `ee7014fec5b30a07b278ef09baee005a18f4a0a0296be1f10584fa28c191f7b1` |
| start-conflict-local.mjs | `152b0ebac0623cb003b825ac924eddeb0e4f2fc8778a6a1ed3c6a56972ca7e73` |
| Native harness, local runs | `c3a448b7e6aff20688d79e57063363904f7b5205c3255b7752c4a2ad626a0c5e` |
| start-conflict-native.py, final deployed run | `b021a3b61b5374d462e41dfda7e4c177a5b67a9cb167afcda97d82b38968403e` |
| start-conflict-remote.mjs | `e3e73344cce9fbe1f402e14adffb0ada16fc4d4b5ab77d882c5e5d52d71b18ea` |
| start-conflict-bench.mjs | `398c7d7dec4eee850e0cc235eddcf9bc593642e161d9ae6783c03efa4497f729` |
| start-conflict-metadata.py | `f31520b36b8a8fe44c9b30a99516fceee71a9f260b6618221c5a4e1625ade29d` |
| Private metadata export | `616fce9c1ea4c938dee78be7d807e2088b32959ded048dbea9608a242835ec53` |
| Private filesystem manifest | `cfe23f4dec622c2eb3dbcb68d4bb983b02a6b446722e37426e949651e1504a95` |
| Final deployed runner history | `ff93df46f70c11d43a5aebb542968e3c3751d053c86c9b7cba8dba6a96eb50be` |
| Final deployed tool results | `9be165d22642ce8cdc30b39a1b0aa8c7f27b7fc3fb9755d9f00940789f46da00` |
| Final deployed summary | `afbe762e9c18b731907b2572bc479604a440130e185e193c047a9c97bb05291f` |

Cleanup verified: every local/deployed receiver has zero session rows and all
owned native services exited. The entire owned guest stage, compiled binaries,
build outputs, histories, credentials, metadata, raw evidence and staging tarballs
were deleted. Host credential folders, staging tarballs, baseline copies and
metadata exports are absent. Only this summary and reproducible repository
harness remain. The existing shared Space, browser and other sessions' files
and processes were not changed or stopped.

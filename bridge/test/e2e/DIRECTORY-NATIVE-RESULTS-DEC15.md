# Native directory regression, December 15, 2026

## Environment and scope

Own headless Linux arm64 QEMU Space, Ubuntu 24.04, Node 24.21, PostgreSQL
16.16, Rust 1.98.1 and native OpenCode 2.4.1. The local native/replay checks
used no paid model, owner credential, shared server, installed bridge or
deployment. The separate deployed smoke is recorded below. The local model and Durable
Object storage were deterministic local fixtures. SQL transactions, native
OpenCode history, connector publication, claims and admission were real.

The initial own gVisor Space could not install dependencies because its shared
container-engine disk was full. Guest `df` concealed that limit. The independent
QEMU disk allowed testing without deleting or restarting anyone else's resources.

The initial candidate production files matched `aacf1ba`. The final rerun
includes the later Windows path-policy and alias-separator corrections plus
the complete-frame PTY wait fix. Only the Space copy of the Keychain lookup
was replaced with a loopback-only fixture token reader.

## Latest-source validation

The final staged source archive SHA-256 was
`656b4a12da1283d5d12f9c644889ff3c31c02bb64b4a0a20898f10e3d7d0c510`.
Native directory regression passed again in **5.125 s**, with the same 13
successful starts, 11 native failures, two traversal rejections and all three
off-list catalog checks described below.

The exact latest `tests/real_tty.rs` test
`a_fresh_launch_guides_setup_before_showing_an_empty_dashboard` passed **five
consecutive times** using the real native Linux PTY. Each run used:

```sh
CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 cargo test --locked --test real_tty \
  a_fresh_launch_guides_setup_before_showing_an_empty_dashboard -- --exact --nocapture
```

This exercises real terminal rendering and full-body arrival, not a mocked
screen. It is Linux coverage of the shared race fix, not a macOS/Windows test.

The final paired metadata benchmark used the **unchanged baseline**, export,
manifest and 157-input workload. All existing-form answers matched. Catalog
recall/count/recency remained exact for all **38 projects**, `partial=false`,
and all 38 home-relative forms resolved. Eight measured warm passes:

| Input | Samples per version | Baseline p50 / p95 / max, ms | Final candidate |
| --- | ---: | ---: | ---: |
| Absolute | 304 | 5.475 / 6.879 / 9.312 | 5.472 / 6.852 / 10.747 |
| Tilde | 304 | 5.480 / 6.961 / 8.926 | 5.501 / 6.729 / 10.353 |
| Basename | 304 | 5.473 / 6.791 / 9.235 | 5.478 / 6.809 / 8.721 |
| Casing | 304 | 5.538 / 6.769 / 10.035 | 5.529 / 6.866 / 9.316 |
| No match | 16 | 6.780 / 7.416 / 7.416 | 6.751 / 7.434 / 7.434 |
| Supplemental ambiguity | 8 | 5.572 / 5.826 / 5.826 | 5.489 / 5.802 / 5.802 |

Final new-only catalog construction: **3.541 / 3.662 / 3.758 ms**
(`p50 / p95 / max`, 30 samples). The paired comparison still shows no material
existing-path regression. Lower absolute timings than the earlier run reflect
different host contention, not a claimed cross-run optimization.

| Final artifact | SHA-256 |
| --- | --- |
| Local-fixture bav | `7e59452a2feb8d7de95200f3c5c3de8742b8d46334e50ae8bc7fe17eb5266cb2` |
| Local start-probe | `d15635370c9750f5b48cd796a043b42df24878c6157f40c04772b7793d9a4de6` |
| Paired benchmark binary | `b315ec058d7f85868bd43760441838061729fe3fa8073e2de55be0b1a3bf8aa1` |
| Candidate resolver | `cfb2070494cc885bacc698793bf76fc6058a0be31894afa8ab3cf4de74af2e58` |
| Candidate metadata source | `b3a446f71ed4e055c31002ef32de062aeeb73996ddf5e52e94a932bf6b5949a2` |
| Latest real-PTY test source | `acab025048168fd710cd565403810cebbe7d06c650c7bd87f4b7a1c06cf99b69` |
| Prepared remote-fixture bav | `c7d9df07f717bbd19492099c2a9aea972008f53ea970ad60418f980bef5bd092` |
| Prepared remote start-probe | `b509d7384ae221407208915f49ddb222dd3e353e9487383b5181774cb8aa27d7` |

Remote fixture binaries assert the deployed endpoint and exact isolated fixture
source identity before reading the short-lived fixture credential. They were
rebuilt from this same final source, but deployed calls remain a separate check.

## Mixed Durable Object version followup

The Worker-only missing-route fallback was staged into the same isolated VM.
`node --test test/directories.test.mjs test/latency.test.mjs` passed **18/18**
tests in **2.978 s**, including actual frozen previous Durable Object code and
`timedGate`, plain-text 404 handling, restricted 401/404 fallback, and propagation
of other errors and failed fallback reads. Tested file SHA-256 values:

- `gate.mjs`: `3c7231086f5a7700e58556a8b6a1b6a1419d0d590ecbcebd75c4858f781f5534`
- `directories.test.mjs`: `9b5b84e8c52c1b7c71e235a20b28db7ce8fe9b9f3a22e066dcf9c874d73f9e28`

The complete 7,946-row metadata replay was run before and after real new/old
Durable Object method calls. All 157 native answers matched; 38/38 canonical
projects retained exact counts and recency, `partial=false`, and all 38 relative
forms resolved. The previous object returned 401 for the new route, then 200
for `/runtime-read`; its 1,000-row legacy snapshot was explicitly partial.
Fallback performed no writes and left the full cached catalog unchanged. The
new object subsequently returned all 38 entries using its two-key read. A
truncated catalog remained partial; an old-connector write cleared the stale
catalog and returned to partial legacy discovery.

Process-local Durable Object fixture timings, 30 alternating samples:

| Path | p50 / p95 / max, ms |
| --- | ---: |
| New object metadata read | 0.093 / 0.175 / 0.358 |
| Previous object compatibility fallback | 1.637 / 2.320 / 3.911 |

These are not production network timings or proof of the initial rollout
error's cause. The replay and full answers remain private task artifacts.

## Earlier native MCP pipeline

Run the instructions in `DIRECTORY-START.md`, copying the current
`directory-start-native.py` and `start-probe.rs` into the disposable checkout.
Build with `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked
--bin bav --bin start-probe`. Then, in the Space:

```sh
export BAV=/tmp/bav/target/debug/bav
export BAV_START_PROBE=/tmp/bav/target/debug/start-probe
export BAV_DIRECTORY_TEST=1
export OUTBOUND_QUEUE_TEST_DATABASE_URL=postgres://cua:ephemeral@127.0.0.1/outbound_queue_e2e
node bridge/test/e2e/outbound-queue-local.mjs
```

Two consecutive runs passed, taking **7.999 s and 8.376 s**. Each checked:

- Thirteen successful canonical starts, including home-relative forms, tilde,
  absolute, casing, spoken aliases and hidden/paused/scheduled-only projects.
- Every successful start retried through MCP and the native connector, with
  exactly one native session and one matching user prompt.
- Eleven native failures with no session creation: ambiguous names and
  case-only paths, missing projects, secrets, symlink escape, a symlink into a
  secret directory and a regular file. Two traversal inputs rejected in cloud.
- Actual hidden and paused registries plus an actual deferred wake in isolated
  XDG state. Ordinary visible inventory omitted all three; expanded inventory
  included paused/scheduled but not hidden.
- All three off-list project catalogs returned canonical paths, aliases, exact
  session counts and latest-use timestamps, `partial=false`, and no previews.

An initial fixture failure was caused by registry files created without mode
0600. The harness now sets umask 0077. No production change was needed.

## Earlier rollback

The same candidate native connector was run against the frozen `dd40bd6` Worker
code and local PostgreSQL. The prior Worker rejected the first catalog-bearing
snapshot, then accepted the catalog-stripped retry with **eight owner-view
sessions retained**. Visible inventory remained available and the hidden row
remained hidden. The check passed in **9.928 s**.

The prior Worker retains its historical `partial=false` discovery semantics;
rollback cannot add the new partial-legacy warning to old code. New Worker with
an old snapshot is the separate unit regression that returns `partial=true`.

For this direction, stage the baseline Worker under `/tmp/baseline`, reuse the
candidate fixture runner and Python harness, and set
`BAV_DIRECTORY_ROLLBACK_TEST=1`. Do not alter the baseline production modules.

## Earlier full metadata performance replay

All **6,910 V2 and 1,036 legacy metadata rows** came from one consistent read-only
export. No messages were exported. A read-only filesystem manifest preserved
which historical directories still existed and their canonical aliases. Only
those existing directories were recreated under an isolated Linux replay home.
Missing worktrees stayed missing; security exclusions remained enforced.

The merged inventory contained **6,691 unarchived session rows** and **38 allowed
canonical projects**. The new catalog matched all 38 paths, counts and recency
values exactly, with `partial=false`. All 38 home-relative forms also resolved.
The filesystem was a Linux replay, not a measurement of the owner's macOS disk.

`directory-bench.rs` is copied to `src/bin/directory-bench.rs`. Supply the frozen
baseline module as `src/bridge/start-baseline.rs` from `dd40bd6`, alongside the
candidate module and generated contract. Build with the same debug settings:

```sh
cp bridge/test/e2e/directory-bench.rs src/bin/directory-bench.rs
CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked --bin directory-bench
target/debug/directory-bench /tmp/native-session-metadata.json \
  /home/cua/directory-replay paired /tmp/directory-filesystem-manifest.json
```

The 157-input workload includes every allowed project's absolute, tilde,
basename and mis-cased form, no-match/excluded inputs, and one explicitly
supplemental two-directory ambiguity fixture. The ambiguity fixture is not
counted as real metadata or catalog recall. Every timed call rereads the full
paired session metadata before resolving. Both implementations run in one
process with alternating order for each input, after one warm pass, then eight
measured passes. Two complete runs were performed. Existing-form answers must
match exactly; the harness asserts this rather than assuming equivalence.

Combined timings in milliseconds, `p50 / p95 / max`:

| Input | Samples per version | Baseline | Candidate |
| --- | ---: | ---: | ---: |
| Absolute | 608 | 8.513 / 12.004 / 17.073 | 8.460 / 12.121 / 20.283 |
| Tilde | 608 | 8.483 / 11.776 / 18.441 | 8.503 / 11.654 / 21.486 |
| Basename | 608 | 8.516 / 11.953 / 21.594 | 8.461 / 11.508 / 16.716 |
| Casing | 608 | 8.543 / 11.704 / 20.303 | 8.553 / 11.942 / 20.281 |
| No match | 32 | 10.172 / 11.866 / 12.445 | 10.199 / 11.434 / 12.542 |
| Supplemental ambiguity | 16 | 8.648 / 10.985 / 10.985 | 8.603 / 9.700 / 9.700 |

New-only catalog construction, 30 samples per run:

| Run | p50 | p95 | Max |
| --- | ---: | ---: | ---: |
| 1 | 5.585 | 6.723 | 7.195 |
| 2 | 5.253 | 5.541 | 5.580 |

The paired runs show no material steady-state regression on existing forms.
Absolute and casing p95 rose 0.117 ms and 0.238 ms; other p95 values fell.
Separate earlier sequential ABBA runs drifted with host contention and had
tails up to 209 ms; those raw results were retained, not treated as a clean
before/after comparison. Warm replay is not a cold filesystem or full dashboard
refresh benchmark.

## Earlier SHA-256 evidence

| Artifact | SHA-256 |
| --- | --- |
| Native OpenCode | `6495e0563da9966f8c2a2ff564c8561158c5751b65a1dde421b1dcfd43af3b6b` |
| Candidate bav, local fixture lookup | `78f7fde7afbd2649d75a19012415170dcc4e43408c7011b7a2e4d604d190b20a` |
| Candidate start-probe | `185b601011a24b2ff9a40f3f316c7cc8e229c0a08c3acf87574005df18bff348` |
| Native regression harness | `67e1872c713de493fd401863c10ab317903825004e88897454fc14cb7f8bccfc` |
| Paired benchmark harness | `50b3d224225986a5c310742a83bc33794d819a0de6aff1c7c4765d0aaea2efac` |
| Paired benchmark binary | `4adc43a313345fc377470454a69e2029f4f8240f1c78ec82b10aeb9339f875b0` |
| Candidate resolver | `72eb2d714417148fc65905f8e445d49fb0cc9ab9d547e910197b4746e54a75d3` |
| Baseline resolver | `8e7e94ac5880a144b91c8aabb5248f26d5bc604f24537e49a52fa184a8589e7e` |
| Private metadata export | `c707b8d099ba001298407c31a67bb35396b3f89a6bfe3e3396d23cffada869cd` |
| Private filesystem manifest | `10dac9d94f6e5fc38413c1cc3c194775bdf378f77b83fb921bb65655ed387a0d` |

Raw data, manifest, full benchmark answers and native logs remain private in
the task's scratch artifacts, not this repository. The local evidence above
does not establish installed bridge, macOS Keychain or ChatGPT behavior.

## Final deployed OpenCode MCP smoke

Worker `8a1cf7b4-b89e-4e48-99bc-365719157037`, deployed from `48babfe`, passed
the isolated real-client smoke. A native OpenCode 2.4.1 runner connected to its
remote HTTPS MCP endpoint using a short-lived fixture-source grant. Its native
receiver ran separately, with a different port, config, state and history DB.
The model was deterministic and local; no paid provider or production-owner
grant was used. The final run made **35 actual remote tool calls in 35 separate
runner sessions** and verified:

- Session lookup, history read, canonical Understand catalog and a genuinely
  hidden-only project's catalog, both complete without session previews.
- Send and duplicate receipt, accepted delivery, and exactly one matching
  prompt in the separate receiver's native history after two delivery passes.
- Nine start forms: `code/understand`, `Code/understand`, `understand`,
  `~/Code/understand`, canonical absolute path, tilde and absolute casing
  variants, `Understand`, and the spoken `agent view` alias. Each start was
  submitted twice and processed twice, producing one canonical native session
  and exactly one matching prompt.
- Traversal rejection returned structured `write_action=start_session`,
  `error=invalid_directory` and `delivery_state=not_sent`.

Two earlier full attempts reached the successful start checks but exposed
fixture-only bugs in the final assertion and cleanup: the extractor discarded
`tool.error` when content was empty, then over-unwrapped a structured error and
lost its sibling action; DELETE 204 was initially parsed as JSON. These harness
bugs were corrected without changing production code. The third full run
passed, and logs from all three attempts were retained.

All receiver sessions from every attempt were deleted through the native API
and their tombstones synced; the receiver DB had **zero session rows** after
cleanup. Both native services exited. The guest credential file was removed.
The parent revoked the fixture grant, removed cloud fixture rows, and verified
the primary source was unchanged. Only the owned test VM was stopped and
deleted after host archive validation; no shared service was restarted.

The private archive contains the final results, all three logs, exact smoke
script and a consistent runner-history backup with 105 genuine native tool
parts across the three attempts. SQLite integrity and the final 35-call receipt
were checked after copying it to the host. SHA-256:

- Final smoke script: `c5b34fe816886d7ad40f1f411a792a84d5fc2a96aa603c7b9f65b16a784ec742`
- Private evidence archive: `803bc3ff4e14aceea3729b0b7e1468e11d67cbface11dfe4aecac321457c785b`

This verifies OpenCode remote-MCP delivery, not ChatGPT's spoken output or
macOS Keychain. Installed-bridge release gates remain separate deployment
evidence and were not bypassed by this fixture.

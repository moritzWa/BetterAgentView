# One exact-ff4 baseline versus MATCH + native exact LIKE verification

## Result

Focused correctness passed: prefix/limit fixtures, all sixteen timed ordered-ID/full-metadata/snippet cases, and all eight untimed full ordered payload oracles. The candidate lowers fresh measured totals in this one pair, but it is not sufficient for final acceptance or production adoption. The arithmetic provider sum is NOT worker wall time: the actual worker reads providers concurrently. This diagnostic alone cannot decide the native worker gate. Warm OpenCode lead regresses. No full matrix was triggered; actual-worker proof follows.

**Totals include SQL stepping, native verification, prefix selection, copying/lowercasing and actual ranking.** Full row JSON/SHA hashing no longer contaminates the timed path. Ordered IDs are recorded cheaply during the call; IDs/map signatures are computed after its timer. Full ordered payload oracle re-reads run only AFTER all sixteen timed calls, never as a warmup to a fresh sample.

| Query / provider | Fresh total ms, ff4 / native | Repeat total ms, ff4 / native | Fresh provider CPU ms, ff4 / native |
|---|---:|---:|---:|
| lead / Codex | 89.38 / 68.85 | 46.59 / 38.20 | 90 / 70 |
| lead / OpenCode | 129.61 / 92.91 | 13.95 / 16.91 | 130 / 80 |
| archiv lic / Codex | 77.52 / 71.42 | 51.22 / 46.21 | 70 / 60 |
| archiv lic / OpenCode | 31.72 / 30.55 | 28.12 / 20.91 | 30 / 30 |

One sample per cell; no p95, stable speedup or causal cache claim. Connection-fresh is not host/page-cache cold. Variant order alternates across query/provider pairs.

## Precisely one candidate strategy

Baseline uses immutable exact ff4d9082365476dcf3f1ed3d0f8983ecc15afee5 query/ranking semantics, with diagnostic clocks. Candidate replaces the known v2 Filter::Like arm with individually quoted three-byte ASCII grams ANDed in MATCH, then reads id/root/full d.text/created_ms through one documents payload join. It does not access the FTS external-content text column for SQL LIKE or substr. There is no SQL LIMIT on this superset.

Each returned row is checked against EVERY original precomputed %term% pattern using native sqlite3_strlike(pattern, borrowed sqlite3_column_text pointer, escape=0). rusqlite ValueRef::Text directly borrows sqlite3_column_text plus sqlite3_column_bytes; its native NUL terminator remains valid for this check before the row advances. Backslash remains literal. Full text, including content past 20k, is checked before prefix extraction and before the original per-predicate 3000 qualified-row cap. Rejected rows never consume that cap. Accepted rows consume it before global dedup. Row ordering remains descending; cancellation is checked during reject loops too.

This diagnostic conservatively permits MATCH only for ASCII-alphanumeric terms of at least three bytes. Non-ASCII/unsafe terms and Scan arms fall back to the unchanged baseline SQL. No custom Unicode matcher or MATCH-equivalence assumption. Selected real queries lead and archiv lic use the candidate path.

Prefix ranking uses the prior SQLite-exact SKIP_UTF8/NUL helper, adding one implementation detail: text <=20,000 bytes can return a validated borrowed slice cut at NUL without counting characters; if full validation fails, the previous byte-walking fallback preserves ignored invalid tails. This is part of the ONE candidate, not a third raw-only arm.

## Work moved, not disappeared

| Query / provider | Fresh SQL-step ms, ff4 / native | Fresh native verify ms | Native posting / qualified / rejected rows | VM steps, ff4 / native |
|---|---:|---:|---:|---:|
| lead / Codex | 72.74 / 38.34 | 11.72 | 4340 / 3000 / 1340 | 50,376 / 43,409 |
| lead / OpenCode | 119.65 / 82.22 | 2.76 | 5167 / 3000 / 2167 | 50,684 / 46,512 |
| archiv lic / Codex | 48.51 / 31.39 | 8.99 | 3087 / 3000 / 87 | 54,366 / 30,879 |
| archiv lic / OpenCode | 20.47 / 14.68 | 3.69 | 3051 / 3000 / 51 | 51,222 / 27,468 |

FULLSCAN_STEP=0 and SORT=0 throughout. Native verification costs 2.76 to 11.72 ms here; it must not be omitted from latency claims. Candidate consumes more returned text bytes due to its superset:

| Query / provider | Native returned full-text bytes | Identical qualified prefix bytes |
|---|---:|---:|
| lead / Codex | 39,483,750 | 28,869,558 |
| lead / OpenCode | 7,819,230 | 4,393,487 |
| archiv lic / Codex | 16,951,612 | 15,765,566 |
| archiv lic / OpenCode | 6,567,156 | 5,893,361 |

SQL column byte counts are not physical read bytes or all bytes decoded by the engine. Actual cache/IO/phase counters remain in raw evidence. Candidate removes a cursor/materialization route but pays extra posting and verification work, especially on lead. This explains why a smaller SQL-step number alone is not acceptance.

## Correctness receipts

- SQLite-oracle UTF-8/emoji/ASCII/NUL/20k boundary, malformed-prefix and invalid-tail prefix cases pass.
- In-memory default-trigram/detail-none fixture has 3007 documents. Its newest false-positive contains lea and ead but not lead. The native path reads 3001 postings to accept the same newest 3000 as baseline. A NUL-containing LEAD row matches natively; a lead only AFTER 20k still qualifies and consumes its position in the 3000 cap despite no lead in the displayed prefix.
- Unsafe/non-ASCII/NUL-containing term fixtures fall back unchanged.
- All four baseline/native fresh/repeat ID order and ranked metadata/snippet hashes match per real query/provider group.
- Eight later oracle scans confirm ordered complete CachedRow payloads, including prefix text/lowercase/metadata, match across baseline and native. Those expensive hashes are untimed.

## Scope, missing guards, and decision

Only the known frozen full Codex/OpenCode v2 indices were used, read-only. No schema rebuild, data reduction, RAM result cache, migration, refresh, production write or deployment. This is actual-method scan attribution without worker fast prefixes, eligible inventory, idle timer, UI or a migration scenario. It cannot establish a first meaningful APP answer or complete worker latency. Compare only the matched table here, not the old hash-heavy raw-prefix helper totals.

Known default tokenizer configuration was established by the existing fixture/manifests, not a new runtime schema gate. Production would still require explicit schema/tokenizer verification, blanket original-needle/pattern NUL fallback, preservation of SQLITE_LIMIT_LIKE_PATTERN_LENGTH errors, safe Unicode/unknown-config fallback, broad query-pattern parity and cancellation/continuation testing. The diagnostic allows no non-ASCII grams and uses only tiny patterns, so those unimplemented production guards do not affect these two measured queries; they are not silently claimed covered.

CPU is measured at provider boundaries, includes all ranking/verifying work and observer overhead, and visibly advances in 10 ms increments despite advertised finer resolution. No exact SQLite CPU claim. schedstat unavailable, fault/switch deltas zero and read_bytes zero remain unusable as proof of no paging or I/O.

The runtime owner has the result. No further variant or schema job started. No native worker acceptance decision is inferred from these provider sums. The final matrix remains withheld pending actual-worker proof. Pre-EOF Down/Up ID stability and meaningful history-only late-hit timing remain deferred in FINAL_MATRIX_TODO.md; no acceptance bar changed.

## Artifacts and cleanup

Binary SHA256 b91ab62563821de7aeb66ae658d0abf40588fbc67e252bd8f291b6eb5a2ef8e8. Source hashes matched after upload. Cumulative diagnostic-only patch, helper, phase support, build/runner/analyzer and raw source/build manifests are saved alongside results/matchverify-ff4.json and analysis. Only one focused fixture test and one ignored paired test ran; no full Rust suite. Both build and run used the heavy queue plus bounded memory/deadline watchdog. Earlier binaries and full indices are retained; Space remains alive. No own test or watchdog process remains.

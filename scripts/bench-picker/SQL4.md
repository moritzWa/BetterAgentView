# Focused v2 SQL probe: LIKE vs verified AND-trigrams

**Do not switch to AND-trigrams for these filters on this evidence.** Dominant lead and archiv lic queries are slower with MATCH. Small full-fetch wins for Codex error/the are not a general win. Exact newest-first IDs match in every comparison.

Queued read-only probe in local:bench-picker2, 2026-12-04. Full existing OpenCode/Codex v2 indices; no copies, mutations, cache drops, refresh, app run or full harness. Python SQLite 3.45.1, query_only=1, cache_size=-131072, limit 3000. One warm-up per variant, then 12 warm samples per variant/projection, alternating execution order. Same reusable connection per provider. These are SQL/Python timings, not Rust rank_row or end-to-end picker results.

Current route is the exact candidate_queries LIKE shape from measured a2519de. Alternative uses MATCH with every distinct overlapping trigram individually quoted and joined by AND, plus one instr(lower(d.text),term)>0 per literal term **before LIMIT**. archiv lic terms are archiv and lic. Both order by f.rowid DESC. SQL, bound parameters, EXPLAIN plans, all 12 samples and exact row IDs are in results/sql4.json.

## Full projection: fetch milliseconds (p50 / p95 / max)

The projection is d.id, d.root, substr(d.text,1,20000), COALESCE(d.created_ms,0), as in the worker. Fetch includes SQLite execution, row retrieval and Python sqlite materialization. Subsequent lowercase/tuple construction is measured separately.

| provider / filter | rows | LIKE | verified AND-grams | LIKE construction p50 | text chars |
|---|---|---|---|---|---|
| opencode / lead | 3000 | 10.78 / 12.64 / 14.42 | 12.69 / 13.07 / 13.19 | 4.27 ms | 4338863 |
| opencode / archiv lic | 3000 | 15.12 / 15.54 / 15.64 | 17.72 / 18.62 / 19.04 | 8.60 ms | 5856731 |
| opencode / error | 3000 | 9.17 / 9.87 / 10.10 | 9.12 / 10.10 / 10.64 | 3.94 ms | 4249539 |
| opencode / the | 3000 | 7.04 / 7.43 / 7.45 | 7.19 / 7.57 / 7.65 | 4.24 ms | 4202394 |
| codex / lead | 3000 | 69.19 / 79.44 / 82.09 | 76.13 / 103.88 / 131.25 | 82.46 ms | 28671819 |
| codex / archiv lic | 3000 | 41.16 / 42.36 / 42.60 | 50.82 / 51.65 / 51.75 | 29.01 ms | 15662961 |
| codex / error | 855 | 26.88 / 32.64 / 32.84 | 25.60 / 26.16 / 26.21 | 18.66 ms | 8905784 |
| codex / the | 3000 | 20.45 / 22.22 / 22.58 | 19.41 / 20.81 / 20.82 | 19.05 ms | 10293022 |

## ID-only projection: fetch milliseconds (p50 / p95 / max)

This retains the same join, filters, verification and ordering but returns only d.id. It is an indicator of selection cost, not a subtraction-based exact decomposition of the full query.

| provider / filter | LIKE | verified AND-grams |
|---|---|---|
| opencode / lead | 7.27 / 10.69 / 11.33 | 9.37 / 11.87 / 14.35 |
| opencode / archiv lic | 10.82 / 12.81 / 14.79 | 14.38 / 15.35 / 15.98 |
| opencode / error | 5.31 / 5.77 / 5.96 | 5.49 / 5.68 / 5.84 |
| opencode / the | 3.80 / 3.91 / 3.97 | 4.23 / 4.38 / 4.50 |
| codex / lead | 36.89 / 37.44 / 37.57 | 54.77 / 58.24 / 61.05 |
| codex / archiv lic | 22.64 / 23.08 / 23.18 | 35.80 / 36.20 / 36.21 |
| codex / error | 16.06 / 16.83 / 17.07 | 17.91 / 20.56 / 22.23 |
| codex / the | 7.47 / 8.17 / 8.18 | 10.14 / 10.63 / 10.68 |

## Findings

- Exact ordered ID arrays match for all 8 provider/filter pairs, for both projections, on all repeats. The ID-only and full projection IDs also match. Codex error has 855 rows; the other seven cases hit 3000. IDs are stored, not just compared by count or checksum.
- Both routes already traverse FTS newest-first without an external sort: LIKE uses virtual-table index 192:L0 (192:L0L0 for archiv/lic); MATCH uses 192:M1. Every plan joins documents by INTEGER PRIMARY KEY.
- OpenCode lead full-fetch median: 10.78 -> 12.69 ms; archiv lic: 15.12 -> 17.72 ms. Codex lead: 69.19 -> 76.13 ms (p95 79.44 -> 103.88); archiv lic: 41.16 -> 50.82 ms. Explicit verification does not remove the expensive document fetch and adds work on these dominant filters.
- Codex error/the have small full-fetch median wins (26.88 -> 25.60 and 20.45 -> 19.41 ms), despite worse ID-only selection. These do not justify a blanket query substitution.
- Codex lead returns a particularly large payload. The separately measured Python lowercase plus tuple construction median is about 82 ms, comparable to or larger than SQL/full materialization. This is **not** the Rust to_ascii_lowercase cost: Python lower is Unicode-aware, and there is no Rust ranking in this probe. It is evidence to profile row text volume/construction in Rust, not a transferable Rust timing or a proposal to reduce recall.
- No app/full-harness speed claim follows from this microbenchmark. Source selection eligibility and candidate-inventory application remain separate FIX4 issues.

Peak probe RSS: 155.6 MiB. The bounded memory watchdog terminated with its parent; raw watchdog samples are in results/mem-sql4.csv. Space remains running and available; no new index files were created.

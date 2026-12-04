# Projection probe: d.text prefix vs f.text prefix

**Try f.text prefix in the next Rust candidate, but do not infer acceptance-bar success.** It saves about 12.5 ms (18%) on Codex lead and 4.1 ms (19%) on Codex the in this probe. It is nearly neutral or slightly slower on OpenCode. Codex archiv lic improves at the median but has a worse sampled tail.

Read-only queued probe on local:bench-picker2, 2026-12-04. Full existing v2 OpenCode/Codex data, SQLite 3.45.1, query_only=1, 128 MiB SQLite cache, same current LIKE candidate filters, same d metadata join, newest-first ORDER BY f.rowid DESC LIMIT3000. One warm-up and 12 rotating-order warm repeats per variant. No cache drops, source/index changes, copies, app run, Rust rebuild or full harness. The old Rust diagnostic rebuild was skipped as requested.

Variants change only the text projection:
- d_substr: substr(d.text,1,20000), current query.
- f_substr: substr(f.text,1,20000), FTS external-content column.
- d_full: d.text, diagnosis only. It is not proposed as a production truncation change.

## Fetch milliseconds (p50 / p95 / max)

Includes SQLite stepping and Python sqlite row materialization. Separate construction is Python Unicode lower plus tuple allocation, not Rust to_ascii_lowercase or rank_row.

| provider / filter | d_substr | f_substr | d_full |
|---|---|---|---|
| opencode / lead | 11.66 / 12.50 / 12.54 | 12.13 / 12.73 / 12.85 | 10.29 / 11.93 / 13.29 |
| opencode / archiv lic | 16.93 / 17.47 / 17.48 | 16.61 / 17.10 / 17.21 | 15.30 / 16.04 / 16.34 |
| opencode / error | 10.03 / 10.66 / 10.83 | 10.48 / 11.30 / 11.36 | 8.97 / 9.65 / 9.78 |
| opencode / the | 8.19 / 11.49 / 15.13 | 8.18 / 9.24 / 9.27 | 6.47 / 9.49 / 12.15 |
| codex / lead | 70.21 / 72.14 / 72.73 | 57.74 / 59.89 / 60.10 | 60.30 / 61.33 / 61.83 |
| codex / archiv lic | 43.18 / 46.98 / 47.76 | 41.03 / 56.97 / 60.78 | 36.35 / 38.11 / 38.46 |
| codex / error | 28.08 / 72.56 / 121.53 | 25.92 / 90.70 / 106.54 | 24.70 / 94.49 / 111.25 |
| codex / the | 21.46 / 23.29 / 23.82 | 17.39 / 19.08 / 19.34 | 16.23 / 17.65 / 17.70 |

## Payload and construction

| provider / filter | prefix chars | full chars | full max row chars | prefix construction p50 ms | full construction p50 ms | full rows containing NUL |
|---|---|---|---|---|---|---|
| opencode / lead | 4338863 | 4340276 | 7432 | 4.31 | 4.36 | 2 |
| opencode / archiv lic | 5856731 | 6330081 | 133196 | 8.34 | 9.42 | 3 |
| opencode / error | 4249539 | 4249539 | 9447 | 4.25 | 4.19 | 0 |
| opencode / the | 4202394 | 4202394 | 19880 | 4.66 | 4.61 | 0 |
| codex / lead | 28671819 | 28787941 | 27103 | 59.30 | 59.30 | 0 |
| codex / archiv lic | 15662961 | 15854152 | 24850 | 29.38 | 29.53 | 0 |
| codex / error | 8905784 | 9020731 | 119562 | 18.80 | 19.17 | 0 |
| codex / the | 10293022 | 10596938 | 119562 | 19.07 | 19.70 | 0 |

## Correctness and limits

- All eight provider/filter cases return identical exact ordered row IDs for all variants and every repeat. Codex error has 855 rows; other cases have 3000. Exact IDs, SQL, parameters, plans and raw samples are saved in results/projection4.json.
- d_substr and f_substr return exactly the same prefix text and metadata, not merely the same IDs. Their returned strings contain no embedded NUL. Full-text prefixes, when normalized to SQLite substring semantics, also match.
- The first attempt stopped at an overly strict Python full-text-prefix assertion. SQLite substr stops at embedded NUL, while Python slicing does not. Two OpenCode lead rows and three archiv lic rows contain NUL in the full projection. The corrected comparator stops at NUL before slicing; this explains the assertion without changing a query or any data. No timings from the aborted attempt are used.
- d_full is not a drop-in semantic equivalent. It includes text beyond 20,000 characters and text after embedded NUL. Some returned rows exceed 119,000 characters. Full-text timings are diagnostic only.
- Codex error has noisy high tails across all variants (max 106–122 ms). Codex archiv lic f_substr p95 worsens despite its lower median. Do not select a retrieval plan from the median alone or extrapolate a guaranteed UI win.
- Prefix lower/construction volume is unchanged by using f.text. The large Codex text payload still needs actual Rust profiling. Python construction cost is not interchangeable with Rust cost.
- Peak probe RSS: 156.3 MiB. Watchdog samples: results/mem-projection4.csv. The watchdog stopped with its parent. Space remains running and available for the implementation agent's candidate. No old diagnostic build occurred.

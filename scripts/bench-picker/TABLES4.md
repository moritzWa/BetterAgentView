## Per-pass measurements

| source/pass | isolated meaningful p50/p95/max ms | typing meaningful p50/p95/max ms | missing typing keys | burst complete p50/p95/max ms |
|---|---|---|---|---|
| main4-cold | 44.0 / 106.9 / 266.0 (n=70) | 36.0 / 93.2 / 703.0 (n=48) | 22/70 | 172.0 / 659.6 / 697.0 (n=5) |
| main4-warm1 | 43.5 / 103.0 / 252.0 (n=70) | 31.5 / 89.1 / 92.0 (n=50) | 20/70 | 171.0 / 666.2 / 702.0 (n=5) |
| main4-warm2 | 43.5 / 104.4 / 257.0 (n=70) | 32.0 / 85.5 / 94.0 (n=51) | 19/70 | 183.0 / 669.0 / 710.0 (n=5) |
| fix4-cold | 7.0 / 42.6 / 71.0 (n=70) | 7.0 / 48.5 / 73.0 (n=66) | 4/70 | 109.0 / 160.6 / 173.0 (n=5) |
| fix4-warm1 | 7.0 / 43.7 / 73.0 (n=70) | 6.0 / 23.2 / 71.0 (n=65) | 5/70 | 103.0 / 156.4 / 169.0 (n=5) |
| fix4-warm2 | 8.0 / 43.5 / 67.0 (n=70) | 6.0 / 21.4 / 67.0 (n=67) | 3/70 | 98.0 / 143.8 / 155.0 (n=5) |
| fix4-latest-cold | 7.5 / 43.1 / 73.0 (n=70) | 6.0 / 61.7 / 74.0 (n=67) | 3/70 | 99.0 / 139.6 / 148.0 (n=5) |
| fix4-latest-warm1 | 7.0 / 48.2 / 69.0 (n=70) | 6.0 / 61.7 / 72.0 (n=67) | 3/70 | 94.0 / 141.2 / 149.0 (n=5) |
| fix4-latest-warm2 | 7.0 / 45.0 / 80.0 (n=70) | 6.0 / 58.8 / 75.0 (n=67) | 3/70 | 99.0 / 141.2 / 149.0 (n=5) |

## Combined warm measurements

### main4

| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |
|---|---|---|---|---|---|
| isolated | 43.5 / 108.0 / 257.0 (n=140) | 43.5 / 108.0 / 257.0 (n=140) | 43.5 / 108.0 / 257.0 (n=140) | 0/140 | 0 / 0 / 0 |
| typing | 32.0 / 88.0 / 94.0 (n=101) | 32.0 / 88.0 / 94.0 (n=101) | 32.0 / 88.0 / 94.0 (n=101) | 39/140 | 0 / 0 / 0 |
| burst | 177.0 / 706.4 / 710.0 (n=10) | 177.0 / 706.4 / 710.0 (n=10) | 177.0 / 706.4 / 710.0 (n=10) | 0/10 | 0 / 0 / 0 |
| burst-backspace | 137.5 / 694.9 / 734.0 (n=10) | 137.5 / 694.9 / 734.0 (n=10) | 137.5 / 694.9 / 734.0 (n=10) | 0/10 | 0 / 0 / 0 |

### fix4

| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |
|---|---|---|---|---|---|
| isolated | 1.0 / 3.0 / 7.0 (n=140) | 7.0 / 44.1 / 73.0 (n=140) | 56.0 / 188.1 / 216.0 (n=140) | 0/140 | 102 / 2 / 32 |
| typing | 1.0 / 4.0 / 7.0 (n=140) | 6.0 / 22.9 / 71.0 (n=132) | 3.0 / 96.6 / 107.0 (n=85) | 8/140 | 86 / 0 / 32 |
| burst | 2.0 / 4.6 / 5.0 (n=10) | 14.0 / 28.1 / 29.0 (n=10) | 98.5 / 162.7 / 169.0 (n=10) | 0/10 | 14 / 0 / 8 |
| burst-backspace | 2.0 / 2.0 / 2.0 (n=10) | 2.0 / 2.0 / 2.0 (n=10) | 2.0 / 2.0 / 2.0 (n=10) | 0/10 | 0 / 0 / 0 |

### fix4-latest

| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |
|---|---|---|---|---|---|
| isolated | 1.0 / 2.1 / 5.0 (n=140) | 7.0 / 46.2 / 80.0 (n=140) | 59.5 / 192.0 / 250.0 (n=140) | 0/140 | 102 / 2 / 32 |
| typing | 1.0 / 4.1 / 7.0 (n=140) | 6.0 / 62.3 / 75.0 (n=134) | 3.0 / 100.2 / 118.0 (n=86) | 6/140 | 84 / 0 / 30 |
| burst | 2.0 / 5.6 / 6.0 (n=10) | 12.0 / 30.2 / 32.0 (n=10) | 96.5 / 149.0 / 149.0 (n=10) | 0/10 | 14 / 0 / 8 |
| burst-backspace | 2.0 / 3.0 / 3.0 (n=10) | 2.0 / 3.0 / 3.0 (n=10) | 2.0 / 3.0 / 3.0 (n=10) | 0/10 | 0 / 0 / 0 |

## Actual migration on a2519de

Actual rebuild began 60.048 s after launch. All three providers finished at +277.512 s.

| phase/mode | meaningful p50/p95/max ms | complete p50/p95/max ms | missing |
|---|---|---|---|
| pre:pre-or-mid-isolated | 6.5 / 36.2 / 52.0 (n=70) | 73.5 / 172.0 / 253.0 (n=68) | 0/70 |
| pre:pre-or-mid-typing | 7.0 / 31.5 / 56.0 (n=70) | 2.0 / 92.4 / 104.0 (n=43) | 0/70 |
| pre:migration-typing | 7.0 / 31.2 / 53.0 (n=218) | 3.0 / 98.1 / 116.0 (n=140) | 0/218 |
| mid:migration-typing | 7.0 / 32.0 / 59.0 (n=1182) | 2.0 / 96.0 / 120.0 (n=670) | 0/1182 |
| post:migration-typing | 6.0 / 58.4 / 73.0 (n=67) | 3.0 / 102.7 / 105.0 (n=44) | 3/70 |
| post:post-isolated | 8.0 / 43.0 / 69.0 (n=70) | 58.0 / 195.1 / 204.0 (n=70) | 0/70 |
| post:post-typing | 7.0 / 62.0 / 73.0 (n=42) | 6.5 / 97.0 / 102.0 (n=24) | 4/46 |

The original migration run timed out in its post-swap tail because the observer did not follow perf-log rotation. The rebuild itself finished. Both log segments are preserved and analyzed. No app timeout is claimed. Separate post-migration cold and warm runs used the repaired observer.

## Geometry, memory and empty partials

| pass | popup heights | app RSS MB | harness RSS MB | UI busy max ms | blank partial episodes / false No sessions match episodes |
|---|---|---|---|---|---|
| main4-cold | 23,13,21,11,9,16,17,18,22 | 59.7 | 31.6 | 1924.8 | 0 / 0 |
| main4-warm1 | 23,13,21,17,11,9,18 | 54.6 | 32.9 | 1113.2 | 0 / 0 |
| main4-warm2 | 23,13,21,17,11,9,10,22,18 | 58.4 | 33.6 | 1061.4 | 0 / 0 |
| fix4-cold | 23 | 404.6 | 35.9 | 38.7 | 10 / 0 |
| fix4-warm1 | 23 | 417.1 | 34.9 | 48.2 | 10 / 0 |
| fix4-warm2 | 23 | 407.5 | 33.9 | 43.3 | 12 / 0 |
| fix4-latest-cold | 23 | 416.9 | 36.8 | 45.6 | 10 / 0 |
| fix4-latest-warm1 | 23 | 409.5 | 37.9 | 40.6 | 8 / 0 |
| fix4-latest-warm2 | 23 | 415.4 | 37.3 | 43.9 | 10 / 0 |
| fix4-latest-migration | 23 | 654.1 | 56.2 | 78.9 | 9 / 0 |

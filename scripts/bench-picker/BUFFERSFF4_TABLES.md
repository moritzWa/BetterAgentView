# BUFFERSFF4 detailed focused tables

Old6ff54a7 versus exactff4d908. NoAPP/UI/migrationmatrix inthisphase.

## First-ever versus new needle on seeded retained readers

Milliseconds p50/p95/max, RSS MiB. Eachqueryhasoneclocks-off andoneclocks-on sample; tinycountsarenotstablep95evidence.

| source / phase / query | first eligible | complete | current RSS MB |
|---|---|---|---|
| old/fresh:lead | 3.53 / 4.52 / 4.63 (n=2) | 282.82 / 369.33 / 378.95 (n=2) | 221.40 / 238.35 / 240.23 (n=2) |
| old/fresh:archiv lic | 7.46 / 7.69 / 7.72 (n=2) | 149.89 / 169.68 / 171.87 (n=2) | 259.08 / 270.36 / 271.61 (n=2) |
| old/warm_newneedle:lead | 1.92 / 2.69 / 2.78 (n=2) | 201.63 / 242.55 / 247.10 (n=2) | 433.12 / 495.49 / 502.43 (n=2) |
| old/warm_newneedle:archiv lic | 8.24 / 9.38 / 9.50 (n=2) | 200.72 / 209.82 / 210.83 (n=2) | 421.85 / 427.03 / 427.61 (n=2) |
| new/fresh:lead | 13.89 / 23.26 / 24.31 (n=2) | 435.99 / 614.25 / 634.06 (n=2) | 149.51 / 157.91 / 158.84 (n=2) |
| new/fresh:archiv lic | 10.27 / 12.55 / 12.80 (n=2) | 364.48 / 501.65 / 516.89 (n=2) | 183.91 / 191.02 / 191.81 (n=2) |
| new/warm_newneedle:lead | 1.43 / 1.55 / 1.56 (n=2) | 111.87 / 112.87 / 112.98 (n=2) | 276.24 / 289.46 / 290.93 (n=2) |
| new/warm_newneedle:archiv lic | 4.98 / 5.79 / 5.88 (n=2) | 129.21 / 158.81 / 162.10 (n=2) | 282.83 / 286.98 / 287.44 (n=2) |

## Individual actual-method deep phase samples

Snapshot/read-only/mmap path isproductioncode, withconditionalcfgtest-onlyInstantclocks. Offsamplehasnoper-rowclocks. SQLitecountersaredb_statusnotVFS/syscalls. Retainedrowsarenotvisiteddepth.

| source / phase / query / provider | total | SQLite step | text copy | ASCII lower | rank | retained / visited | mmap bytes | cache hit/miss |
|---|---|---|---|---|---|---|---|---|---|
| old/fresh:lead/claude | 0.184 | 0.000 | 0.000 | 0.000 | 0.019 | 9/9 | 268435456 | 1/0 |
| old/fresh:lead/history | 34.700 | 30.845 | 0.599 | 0.298 | 2.279 | 3000/3000 | 268435456 | 18870/3525 |
| old/fresh:lead/codex | 149.573 | 104.704 | 16.174 | 14.517 | 12.655 | 3000/3000 | 268435456 | 1/0 |
| old/fresh:archiv lic/claude | 0.112 | 0.000 | 0.000 | 0.000 | 0.000 | 0/0 | 268435456 | 1/0 |
| old/fresh:archiv lic/history | 43.612 | 31.248 | 0.861 | 0.391 | 10.134 | 3000/3000 | 268435456 | 13895/2907 |
| old/fresh:archiv lic/codex | 90.322 | 59.903 | 1.956 | 0.962 | 26.676 | 3000/3000 | 268435456 | 1/0 |
| old/warm_newneedle:lead/claude | 0.091 | 0.000 | 0.000 | 0.000 | 0.023 | 9/9 | 268435456 | 1/0 |
| old/warm_newneedle:lead/history | 57.181 | 51.521 | 1.226 | 0.860 | 2.705 | 3000/3000 | 268435456 | 19914/2481 |
| old/warm_newneedle:lead/codex | 210.688 | 113.798 | 42.415 | 38.160 | 13.786 | 3000/3000 | 268435456 | 1/0 |
| old/warm_newneedle:archiv lic/claude | 0.076 | 0.000 | 0.000 | 0.000 | 0.000 | 0/0 | 268435456 | 1/0 |
| old/warm_newneedle:archiv lic/history | 72.697 | 58.594 | 1.063 | 0.519 | 11.276 | 3000/3000 | 268435456 | 13908/2894 |
| old/warm_newneedle:archiv lic/codex | 153.871 | 72.899 | 21.117 | 25.542 | 31.939 | 3000/3000 | 268435456 | 1/0 |
| new/fresh:lead/claude | 0.133 | 0.000 | 0.000 | 0.000 | 0.039 | 9/9 | 268435456 | 1/0 |
| new/fresh:lead/history | 490.447 | 473.581 | 0.205 | 0.664 | 7.209 | 300/3000 | 268435456 | 18870/3525 |
| new/fresh:lead/codex | 554.519 | 527.766 | 0.805 | 2.134 | 17.068 | 75/3000 | 268435456 | 1/0 |
| new/fresh:archiv lic/claude | 0.038 | 0.000 | 0.000 | 0.000 | 0.000 | 0/0 | 268435456 | 1/0 |
| new/fresh:archiv lic/history | 107.108 | 91.191 | 0.176 | 0.588 | 13.033 | 300/3000 | 268435456 | 13895/2907 |
| new/fresh:archiv lic/codex | 173.979 | 134.993 | 0.347 | 1.081 | 33.075 | 75/3000 | 268435456 | 1/0 |
| new/warm_newneedle:lead/claude | 0.126 | 0.000 | 0.000 | 0.000 | 0.019 | 9/9 | 268435456 | 1/0 |
| new/warm_newneedle:lead/history | 57.091 | 51.858 | 0.074 | 0.351 | 3.703 | 300/3000 | 268435456 | 19914/2481 |
| new/warm_newneedle:lead/codex | 73.247 | 56.141 | 0.497 | 1.477 | 11.778 | 75/3000 | 268435456 | 1/0 |
| new/warm_newneedle:archiv lic/claude | 0.042 | 0.000 | 0.000 | 0.000 | 0.000 | 0/0 | 268435456 | 1/0 |
| new/warm_newneedle:archiv lic/history | 38.773 | 26.979 | 0.082 | 0.380 | 10.190 | 300/3000 | 268435456 | 13908/2894 |
| new/warm_newneedle:archiv lic/codex | 59.342 | 30.148 | 0.226 | 0.737 | 26.219 | 75/3000 | 268435456 | 1/0 |

## Matched actual rapid/typed input CPU and correctness

CPUgetrusageincludestestcollector+signatureoverhead; notpureworkerCPU. 28queries/sequence,2sequences/spacing,nomodel/UI. Per-sequencems/RSSMiB.

| source / spacing ms | keys | accepted complete / wrong | CPU user | CPU system | wall | RSS MB |
|---|---|---|---|---|---|---|
| old/0 | 56 | 2/0 | 135.00 / 139.50 / 140.00 (n=2) | 40.00 / 49.00 / 50.00 (n=2) | 136.66 / 136.73 / 136.74 (n=2) | 1002.62 / 1019.05 / 1020.88 (n=2) |
| old/1 | 56 | 2/0 | 195.00 / 208.50 / 210.00 (n=2) | 40.00 / 49.00 / 50.00 (n=2) | 166.52 / 169.67 / 170.02 (n=2) | 996.05 / 1006.57 / 1007.74 (n=2) |
| old/60 | 56 | 29/0 | 1705.00 / 1709.50 / 1710.00 (n=2) | 150.00 / 159.00 / 160.00 (n=2) | 1731.14 / 1735.54 / 1736.03 (n=2) | 1330.26 / 1332.96 / 1333.26 (n=2) |
| old/90 | 56 | 39/0 | 2520.00 / 2628.00 / 2640.00 (n=2) | 245.00 / 276.50 / 280.00 (n=2) | 2563.33 / 2575.26 / 2576.58 (n=2) | 1357.46 / 1358.23 / 1358.31 (n=2) |
| old/120 | 56 | 49/0 | 3340.00 / 3376.00 / 3380.00 (n=2) | 260.00 / 269.00 / 270.00 (n=2) | 3365.19 / 3366.29 / 3366.41 (n=2) | 1388.31 / 1408.63 / 1410.89 (n=2) |
| new/0 | 56 | 2/0 | 125.00 / 156.50 / 160.00 (n=2) | 45.00 / 58.50 / 60.00 (n=2) | 134.44 / 135.63 / 135.76 (n=2) | 828.09 / 860.30 / 863.88 (n=2) |
| new/1 | 56 | 2/0 | 200.00 / 245.00 / 250.00 (n=2) | 45.00 / 49.50 / 50.00 (n=2) | 164.86 / 172.69 / 173.56 (n=2) | 828.71 / 853.29 / 856.02 (n=2) |
| new/60 | 56 | 29/0 | 1715.00 / 1728.50 / 1730.00 (n=2) | 140.00 / 158.00 / 160.00 (n=2) | 1737.81 / 1744.67 / 1745.44 (n=2) | 1124.74 / 1175.24 / 1180.85 (n=2) |
| new/90 | 56 | 45/0 | 2410.00 / 2410.00 / 2410.00 (n=2) | 170.00 / 206.00 / 210.00 (n=2) | 2534.93 / 2536.12 / 2536.26 (n=2) | 1190.79 / 1195.62 / 1196.15 (n=2) |
| new/120 | 56 | 54/0 | 2990.00 / 2999.00 / 3000.00 (n=2) | 240.00 / 249.00 / 250.00 (n=2) | 3342.71 / 3343.00 / 3343.04 (n=2) | 1202.01 / 1203.94 / 1204.16 (n=2) |

## Exact80-request projected chain

| source | first eligible ms | complete ms | nonempty/noeligible receipts | all final maps pass |
|---|---|---|---|---|
| old | 3.44 / 8.33 / 8.78 (n=80) | 56.62 / 118.53 / 220.70 (n=80) | 0 | True |
| new | 1.49 / 5.91 / 6.28 (n=80) | 53.17 / 117.48 / 157.82 (n=80) | 0 | True |

All80cross-head final signatures identical: True

## Full recall and scan-vs-owned correctness

576crosshead fullsets/ranks/recency/snippets/fullorder/top10+orderedcandidateIDs equal: True
old: all fullfetch-vs-scan orderedcandidateIDs/fullmetadata/snippets and all576statuses pass: True; realcancellationrootcases 15, allpass True; worker/currentqueryprovidererrorrecovery pass True.
new: all fullfetch-vs-scan orderedcandidateIDs/fullmetadata/snippets and all576statuses pass: True; realcancellationrootcases 15, allpass True; worker/currentqueryprovidererrorrecovery pass True.

Unchangedpreexistingschemadivergence, notnewregression:

~~~json
[
  {
    "provider": "codex",
    "query": "eNvIrOnMeNt",
    "different_fields": [
      "count",
      "full_metadata_snippet_signature",
      "id_set_signature",
      "full_order_signature",
      "top10"
    ]
  }
]
~~~

# PROFILE79 detailed tables

## Direct deep fetch phase medians (milliseconds)

All rows here are instrumented, warm calls on reused connections. See separate native controls below.

| source/provider/query/mode | total | prepare+bind | SQLite step | text String get/copy | ASCII lowercase | visit/rank+stop | meta get | residual/timer | cache hits/misses |
|---|---|---|---|---|---|---|---|---|---|
| old/codex/lead/solo | 87.862 | 0.001 | 69.636 | 3.973 | 2.010 | 11.280 | 0.477 | 0.371 | 19046/0 |
| old/opencode/lead/solo | 13.170 | 0.002 | 9.339 | 0.536 | 0.370 | 2.215 | 0.361 | 0.353 | 29723/0 |
| old/codex/lead/concurrent | 95.210 | 0.001 | 77.609 | 3.808 | 1.796 | 10.977 | 0.441 | 0.344 | 19046/0 |
| old/opencode/lead/concurrent | 22.346 | 0.001 | 18.380 | 0.649 | 0.421 | 2.188 | 0.363 | 0.291 | 29723/0 |
| old/codex/archiv lic/solo | 80.677 | 0.001 | 50.189 | 2.207 | 1.164 | 26.090 | 0.386 | 0.358 | 15330/0 |
| old/opencode/archiv lic/solo | 25.445 | 0.002 | 13.789 | 0.749 | 0.477 | 9.880 | 0.285 | 0.239 | 21520/0 |
| old/codex/archiv lic/concurrent | 89.742 | 0.002 | 59.341 | 2.155 | 1.070 | 26.508 | 0.380 | 0.322 | 15330/0 |
| old/opencode/archiv lic/concurrent | 39.212 | 0.001 | 27.060 | 0.913 | 0.565 | 10.067 | 0.398 | 0.303 | 21520/0 |
| old/codex/error/solo | 29.191 | 0.001 | 24.797 | 1.080 | 0.600 | 2.465 | 0.158 | 0.108 | 4602/0 |
| old/opencode/error/solo | 10.481 | 0.002 | 7.433 | 0.621 | 0.397 | 1.366 | 0.358 | 0.304 | 21116/0 |
| old/codex/error/concurrent | 33.082 | 0.001 | 28.973 | 0.990 | 0.515 | 2.365 | 0.140 | 0.091 | 4602/0 |
| old/opencode/error/concurrent | 15.674 | 0.001 | 12.520 | 0.667 | 0.396 | 1.349 | 0.338 | 0.261 | 21116/0 |
| old/codex/the/solo | 21.940 | 0.001 | 17.743 | 1.721 | 0.818 | 0.983 | 0.385 | 0.326 | 15011/0 |
| old/opencode/the/solo | 8.296 | 0.001 | 5.597 | 0.426 | 0.309 | 1.400 | 0.286 | 0.270 | 21041/0 |
| old/codex/the/concurrent | 24.661 | 0.001 | 20.787 | 1.609 | 0.709 | 0.904 | 0.309 | 0.262 | 15011/0 |
| old/opencode/the/concurrent | 12.496 | 0.001 | 9.557 | 0.516 | 0.414 | 1.342 | 0.368 | 0.285 | 21041/0 |
| new/codex/lead/solo | 75.320 | 0.001 | 58.067 | 3.615 | 1.842 | 11.176 | 0.437 | 0.333 | 19046/0 |
| new/opencode/lead/solo | 13.299 | 0.002 | 9.549 | 0.529 | 0.351 | 2.219 | 0.332 | 0.329 | 29723/0 |
| new/codex/lead/concurrent | 83.651 | 0.001 | 66.480 | 3.566 | 1.727 | 11.014 | 0.434 | 0.334 | 19046/0 |
| new/opencode/lead/concurrent | 23.283 | 0.001 | 19.333 | 0.662 | 0.427 | 2.199 | 0.371 | 0.296 | 29723/0 |
| new/codex/archiv lic/solo | 74.810 | 0.001 | 44.536 | 2.078 | 1.141 | 26.110 | 0.382 | 0.340 | 15330/0 |
| new/opencode/archiv lic/solo | 25.183 | 0.002 | 13.472 | 0.732 | 0.483 | 9.915 | 0.277 | 0.230 | 21670/0 |
| new/codex/archiv lic/concurrent | 83.676 | 0.002 | 53.666 | 1.977 | 0.991 | 26.328 | 0.374 | 0.302 | 15330/0 |
| new/opencode/archiv lic/concurrent | 41.426 | 0.001 | 29.172 | 0.915 | 0.548 | 10.068 | 0.386 | 0.294 | 21670/0 |
| new/codex/error/solo | 29.099 | 0.001 | 24.672 | 1.059 | 0.593 | 2.521 | 0.162 | 0.100 | 4602/0 |
| new/opencode/error/solo | 10.799 | 0.002 | 7.737 | 0.610 | 0.387 | 1.372 | 0.346 | 0.294 | 21117/0 |
| new/codex/error/concurrent | 31.934 | 0.001 | 27.783 | 0.962 | 0.504 | 2.370 | 0.133 | 0.088 | 4602/0 |
| new/opencode/error/concurrent | 15.796 | 0.002 | 12.722 | 0.661 | 0.382 | 1.366 | 0.328 | 0.257 | 21117/0 |
| new/codex/the/solo | 16.945 | 0.001 | 12.945 | 1.619 | 0.744 | 0.950 | 0.386 | 0.312 | 15011/0 |
| new/opencode/the/solo | 8.334 | 0.002 | 5.696 | 0.416 | 0.297 | 1.376 | 0.259 | 0.242 | 21044/0 |
| new/codex/the/concurrent | 22.388 | 0.002 | 18.464 | 1.633 | 0.717 | 0.938 | 0.309 | 0.262 | 15011/0 |
| new/opencode/the/concurrent | 14.488 | 0.001 | 11.505 | 0.536 | 0.432 | 1.369 | 0.386 | 0.293 | 21044/0 |

## Native control versus instrumented replica, deep fetch

First means first query on a fresh SQLite connection, not a cold OS cache. n=4 first and n=12 warm per row. Rows show median milliseconds.

| source/provider/query/mode/cache | native original fetch_rows | timed replica |
|---|---|---|
| old/codex/lead/solo/first_connection_query | 91.274 | 95.084 |
| old/opencode/lead/solo/first_connection_query | 23.229 | 23.150 |
| old/codex/lead/solo/warm_same_connection | 84.960 | 87.862 |
| old/opencode/lead/solo/warm_same_connection | 12.669 | 13.170 |
| old/codex/lead/concurrent/first_connection_query | 185.301 | 142.558 |
| old/codex/lead/concurrent/warm_same_connection | 94.758 | 95.210 |
| old/opencode/lead/concurrent/first_connection_query | 33.139 | 33.035 |
| old/opencode/lead/concurrent/warm_same_connection | 22.423 | 22.346 |
| old/codex/archiv lic/solo/first_connection_query | 79.035 | 79.220 |
| old/opencode/archiv lic/solo/first_connection_query | 31.983 | 32.535 |
| old/codex/archiv lic/solo/warm_same_connection | 80.087 | 80.677 |
| old/opencode/archiv lic/solo/warm_same_connection | 25.131 | 25.445 |
| old/codex/archiv lic/concurrent/first_connection_query | 88.337 | 86.025 |
| old/codex/archiv lic/concurrent/warm_same_connection | 91.375 | 89.742 |
| old/opencode/archiv lic/concurrent/first_connection_query | 39.158 | 42.893 |
| old/opencode/archiv lic/concurrent/warm_same_connection | 40.360 | 39.212 |
| old/codex/error/solo/first_connection_query | 30.703 | 30.692 |
| old/opencode/error/solo/first_connection_query | 16.826 | 16.465 |
| old/codex/error/solo/warm_same_connection | 29.471 | 29.191 |
| old/opencode/error/solo/warm_same_connection | 10.198 | 10.481 |
| old/codex/error/concurrent/first_connection_query | 34.435 | 34.518 |
| old/codex/error/concurrent/warm_same_connection | 33.798 | 33.082 |
| old/opencode/error/concurrent/first_connection_query | 21.252 | 21.232 |
| old/opencode/error/concurrent/warm_same_connection | 15.999 | 15.674 |
| old/codex/the/solo/first_connection_query | 22.713 | 22.819 |
| old/opencode/the/solo/first_connection_query | 11.622 | 11.784 |
| old/codex/the/solo/warm_same_connection | 20.937 | 21.940 |
| old/opencode/the/solo/warm_same_connection | 8.197 | 8.296 |
| old/codex/the/concurrent/first_connection_query | 29.261 | 29.208 |
| old/codex/the/concurrent/warm_same_connection | 23.478 | 24.661 |
| old/opencode/the/concurrent/first_connection_query | 17.716 | 18.070 |
| old/opencode/the/concurrent/warm_same_connection | 11.860 | 12.496 |
| new/codex/lead/solo/first_connection_query | 78.932 | 85.426 |
| new/opencode/lead/solo/first_connection_query | 22.441 | 25.708 |
| new/codex/lead/solo/warm_same_connection | 72.839 | 75.320 |
| new/opencode/lead/solo/warm_same_connection | 12.598 | 13.299 |
| new/codex/lead/concurrent/first_connection_query | 117.048 | 91.108 |
| new/codex/lead/concurrent/warm_same_connection | 84.129 | 83.651 |
| new/opencode/lead/concurrent/first_connection_query | 36.927 | 30.669 |
| new/opencode/lead/concurrent/warm_same_connection | 23.384 | 23.283 |
| new/codex/archiv lic/solo/first_connection_query | 73.645 | 73.981 |
| new/opencode/archiv lic/solo/first_connection_query | 30.796 | 31.492 |
| new/codex/archiv lic/solo/warm_same_connection | 73.111 | 74.810 |
| new/opencode/archiv lic/solo/warm_same_connection | 24.611 | 25.183 |
| new/codex/archiv lic/concurrent/first_connection_query | 81.351 | 80.406 |
| new/codex/archiv lic/concurrent/warm_same_connection | 83.491 | 83.676 |
| new/opencode/archiv lic/concurrent/first_connection_query | 42.500 | 42.450 |
| new/opencode/archiv lic/concurrent/warm_same_connection | 39.709 | 41.426 |
| new/codex/error/solo/first_connection_query | 28.585 | 29.130 |
| new/opencode/error/solo/first_connection_query | 16.338 | 16.494 |
| new/codex/error/solo/warm_same_connection | 27.912 | 29.099 |
| new/opencode/error/solo/warm_same_connection | 10.377 | 10.799 |
| new/codex/error/concurrent/first_connection_query | 30.318 | 32.938 |
| new/codex/error/concurrent/warm_same_connection | 32.384 | 31.934 |
| new/opencode/error/concurrent/first_connection_query | 21.506 | 21.451 |
| new/opencode/error/concurrent/warm_same_connection | 15.668 | 15.796 |
| new/codex/the/solo/first_connection_query | 18.496 | 19.688 |
| new/opencode/the/solo/first_connection_query | 11.792 | 12.284 |
| new/codex/the/solo/warm_same_connection | 16.359 | 16.945 |
| new/opencode/the/solo/warm_same_connection | 8.187 | 8.334 |
| new/codex/the/concurrent/first_connection_query | 27.653 | 26.438 |
| new/codex/the/concurrent/warm_same_connection | 20.573 | 22.388 |
| new/opencode/the/concurrent/first_connection_query | 19.427 | 20.136 |
| new/opencode/the/concurrent/warm_same_connection | 13.619 | 14.488 |

## Uninstrumented fast/deep group wall distributions

Solo read wall includes sequential providers; concurrent is min start to max finish after synchronized start. No connection-open/signature work is included. n=4 first /12warm. p50/p95/max milliseconds.

| source/query/phase/mode/cache | read group wall |
|---|---|
| old/lead/fast/solo/first | 7.06 / 7.21 / 7.22 |
| old/lead/fast/solo/warm | 5.89 / 6.12 / 6.15 |
| old/lead/fast/concurrent/first | 7.52 / 13.22 / 13.98 |
| old/lead/fast/concurrent/warm | 5.31 / 7.25 / 7.67 |
| old/lead/deep/solo/first | 114.59 / 117.91 / 118.40 |
| old/lead/deep/solo/warm | 98.55 / 101.42 / 102.08 |
| old/lead/deep/concurrent/first | 185.31 / 335.75 / 347.34 |
| old/lead/deep/concurrent/warm | 94.76 / 103.61 / 103.95 |
| old/archiv lic/fast/solo/first | 5.87 / 6.01 / 6.01 |
| old/archiv lic/fast/solo/warm | 4.84 / 5.31 / 5.44 |
| old/archiv lic/fast/concurrent/first | 4.96 / 5.10 / 5.11 |
| old/archiv lic/fast/concurrent/warm | 4.65 / 4.90 / 4.96 |
| old/archiv lic/deep/solo/first | 111.17 / 113.32 / 113.65 |
| old/archiv lic/deep/solo/warm | 106.38 / 112.97 / 115.43 |
| old/archiv lic/deep/concurrent/first | 88.34 / 163.71 / 176.31 |
| old/archiv lic/deep/concurrent/warm | 91.38 / 94.82 / 95.16 |
| old/error/fast/solo/first | 5.00 / 5.14 / 5.15 |
| old/error/fast/solo/warm | 4.01 / 4.33 / 4.42 |
| old/error/fast/concurrent/first | 4.35 / 4.65 / 4.68 |
| old/error/fast/concurrent/warm | 3.72 / 4.09 / 4.16 |
| old/error/deep/solo/first | 48.60 / 52.54 / 53.10 |
| old/error/deep/solo/warm | 40.11 / 43.72 / 44.68 |
| old/error/deep/concurrent/first | 34.44 / 34.63 / 34.63 |
| old/error/deep/concurrent/warm | 33.83 / 36.75 / 37.40 |
| old/the/fast/solo/first | 1.92 / 1.95 / 1.95 |
| old/the/fast/solo/warm | 1.20 / 1.28 / 1.30 |
| old/the/fast/concurrent/first | 1.61 / 1.65 / 1.66 |
| old/the/fast/concurrent/warm | 1.06 / 1.14 / 1.17 |
| old/the/deep/solo/first | 35.01 / 36.34 / 36.57 |
| old/the/deep/solo/warm | 30.16 / 31.25 / 31.63 |
| old/the/deep/concurrent/first | 29.27 / 30.61 / 30.78 |
| old/the/deep/concurrent/warm | 23.48 / 25.47 / 26.05 |
| new/lead/fast/solo/first | 7.43 / 8.07 / 8.17 |
| new/lead/fast/solo/warm | 5.89 / 6.58 / 6.64 |
| new/lead/fast/concurrent/first | 7.81 / 14.27 / 15.05 |
| new/lead/fast/concurrent/warm | 5.04 / 6.44 / 6.85 |
| new/lead/deep/solo/first | 101.79 / 104.08 / 104.46 |
| new/lead/deep/solo/warm | 86.59 / 93.08 / 93.98 |
| new/lead/deep/concurrent/first | 117.05 / 297.40 / 324.66 |
| new/lead/deep/concurrent/warm | 84.13 / 96.53 / 103.35 |
| new/archiv lic/fast/solo/first | 7.69 / 7.98 / 7.99 |
| new/archiv lic/fast/solo/warm | 6.17 / 6.78 / 7.21 |
| new/archiv lic/fast/concurrent/first | 4.50 / 4.68 / 4.69 |
| new/archiv lic/fast/concurrent/warm | 4.67 / 5.18 / 5.29 |
| new/archiv lic/deep/solo/first | 104.96 / 105.83 / 105.88 |
| new/archiv lic/deep/solo/warm | 98.36 / 105.39 / 105.50 |
| new/archiv lic/deep/concurrent/first | 81.36 / 121.25 / 128.00 |
| new/archiv lic/deep/concurrent/warm | 83.49 / 91.36 / 91.42 |
| new/error/fast/solo/first | 6.37 / 6.50 / 6.52 |
| new/error/fast/solo/warm | 5.04 / 6.01 / 6.14 |
| new/error/fast/concurrent/first | 4.06 / 4.21 / 4.23 |
| new/error/fast/concurrent/warm | 4.01 / 4.35 / 4.38 |
| new/error/deep/solo/first | 45.34 / 45.85 / 45.88 |
| new/error/deep/solo/warm | 38.66 / 41.89 / 43.28 |
| new/error/deep/concurrent/first | 30.32 / 32.15 / 32.39 |
| new/error/deep/concurrent/warm | 32.41 / 35.44 / 37.48 |
| new/the/fast/solo/first | 2.58 / 2.62 / 2.62 |
| new/the/fast/solo/warm | 1.50 / 1.71 / 1.83 |
| new/the/fast/concurrent/first | 2.06 / 2.22 / 2.25 |
| new/the/fast/concurrent/warm | 1.20 / 1.43 / 1.43 |
| new/the/deep/solo/first | 30.76 / 31.89 / 32.02 |
| new/the/deep/solo/warm | 25.38 / 27.90 / 27.92 |
| new/the/deep/concurrent/first | 27.65 / 32.54 / 33.06 |
| new/the/deep/concurrent/warm | 20.57 / 24.51 / 26.73 |

## First connection versus repeated query mmap sweep

Actual mmap readback:0,268435456,1073741824,2147418112. Requested2GiB is clamped to2147418112. cache_size=-131072 throughout. n=3first/n=9warm. p50/p95/max milliseconds.

| source/provider/query/requested mmap MiB/cache | native fetch | cache hits/misses median |
|---|---|---|
| old/codex/lead/0/first_connection_query | 105.44 / 315.79 / 339.16 | 15083/3971 |
| old/codex/lead/0/warm_same_connection | 82.24 / 90.61 / 91.69 | 19046/0 |
| old/codex/archiv lic/0/first_connection_query | 78.33 / 86.59 / 87.51 | 12412/2926 |
| old/codex/archiv lic/0/warm_same_connection | 76.97 / 78.40 / 78.44 | 15330/0 |
| old/codex/error/0/first_connection_query | 30.17 / 34.99 / 35.52 | 3611/999 |
| old/codex/error/0/warm_same_connection | 29.00 / 30.49 / 30.53 | 4602/0 |
| old/codex/the/0/first_connection_query | 23.09 / 25.95 / 26.27 | 13430/1589 |
| old/codex/the/0/warm_same_connection | 20.64 / 21.98 / 22.25 | 15011/0 |
| old/opencode/lead/0/first_connection_query | 22.02 / 29.99 / 30.88 | 25879/3854 |
| old/opencode/lead/0/warm_same_connection | 13.34 / 14.04 / 14.28 | 29723/0 |
| old/opencode/archiv lic/0/first_connection_query | 33.04 / 40.61 / 41.45 | 18420/3110 |
| old/opencode/archiv lic/0/warm_same_connection | 25.89 / 31.24 / 33.47 | 21520/0 |
| old/opencode/error/0/first_connection_query | 20.13 / 25.20 / 25.77 | 18537/2589 |
| old/opencode/error/0/warm_same_connection | 10.32 / 11.30 / 11.39 | 21116/0 |
| old/opencode/the/0/first_connection_query | 12.19 / 12.22 / 12.23 | 19260/1791 |
| old/opencode/the/0/warm_same_connection | 8.42 / 9.43 / 9.76 | 21041/0 |
| old/codex/lead/256/first_connection_query | 87.66 / 89.56 / 89.77 | 3/0 |
| old/codex/lead/256/warm_same_connection | 46.20 / 48.37 / 48.84 | 1/0 |
| old/codex/archiv lic/256/first_connection_query | 78.40 / 78.82 / 78.86 | 3/0 |
| old/codex/archiv lic/256/warm_same_connection | 50.88 / 52.49 / 52.95 | 1/0 |
| old/codex/error/256/first_connection_query | 31.12 / 32.49 / 32.65 | 3/0 |
| old/codex/error/256/warm_same_connection | 17.89 / 20.59 / 21.31 | 1/0 |
| old/codex/the/256/first_connection_query | 24.36 / 25.13 / 25.22 | 3/0 |
| old/codex/the/256/warm_same_connection | 10.97 / 11.55 / 11.76 | 1/0 |
| old/opencode/lead/256/first_connection_query | 22.52 / 34.82 / 36.18 | 20712/3853 |
| old/opencode/lead/256/warm_same_connection | 13.67 / 15.47 / 15.62 | 24555/0 |
| old/opencode/archiv lic/256/first_connection_query | 33.37 / 33.68 / 33.72 | 15369/3109 |
| old/opencode/archiv lic/256/warm_same_connection | 27.97 / 31.84 / 32.89 | 18468/0 |
| old/opencode/error/256/first_connection_query | 19.03 / 23.53 / 24.03 | 15525/2588 |
| old/opencode/error/256/warm_same_connection | 11.36 / 12.16 / 12.19 | 18103/0 |
| old/opencode/the/256/first_connection_query | 12.55 / 13.34 / 13.43 | 16260/1790 |
| old/opencode/the/256/warm_same_connection | 8.70 / 9.39 / 9.69 | 18040/0 |
| old/codex/lead/1024/first_connection_query | 93.49 / 97.47 / 97.91 | 3/0 |
| old/codex/lead/1024/warm_same_connection | 46.81 / 48.49 / 48.59 | 1/0 |
| old/codex/archiv lic/1024/first_connection_query | 79.06 / 79.39 / 79.42 | 3/0 |
| old/codex/archiv lic/1024/warm_same_connection | 50.03 / 52.30 / 52.66 | 1/0 |
| old/codex/error/1024/first_connection_query | 30.21 / 30.61 / 30.66 | 3/0 |
| old/codex/error/1024/warm_same_connection | 17.98 / 19.25 / 19.39 | 1/0 |
| old/codex/the/1024/first_connection_query | 24.26 / 24.29 / 24.29 | 3/0 |
| old/codex/the/1024/warm_same_connection | 10.59 / 12.12 / 12.32 | 1/0 |
| old/opencode/lead/1024/first_connection_query | 33.66 / 34.74 / 34.87 | 19/10 |
| old/opencode/lead/1024/warm_same_connection | 11.92 / 12.82 / 12.90 | 25/0 |
| old/opencode/archiv lic/1024/first_connection_query | 46.10 / 47.75 / 47.94 | 138/52 |
| old/opencode/archiv lic/1024/warm_same_connection | 23.69 / 26.28 / 26.73 | 186/0 |
| old/opencode/error/1024/first_connection_query | 25.28 / 26.15 / 26.24 | 23/13 |
| old/opencode/error/1024/warm_same_connection | 10.24 / 12.15 / 12.40 | 32/0 |
| old/opencode/the/1024/first_connection_query | 16.99 / 17.31 / 17.35 | 9/8 |
| old/opencode/the/1024/warm_same_connection | 6.99 / 7.98 / 8.03 | 13/0 |
| old/codex/lead/2048/first_connection_query | 89.63 / 97.50 / 98.37 | 3/0 |
| old/codex/lead/2048/warm_same_connection | 46.74 / 49.88 / 50.13 | 1/0 |
| old/codex/archiv lic/2048/first_connection_query | 82.43 / 126.53 / 131.43 | 3/0 |
| old/codex/archiv lic/2048/warm_same_connection | 51.11 / 53.37 / 53.88 | 1/0 |
| old/codex/error/2048/first_connection_query | 30.33 / 30.95 / 31.02 | 3/0 |
| old/codex/error/2048/warm_same_connection | 17.59 / 23.00 / 25.20 | 1/0 |
| old/codex/the/2048/first_connection_query | 24.77 / 25.63 / 25.73 | 3/0 |
| old/codex/the/2048/warm_same_connection | 11.03 / 11.55 / 11.57 | 1/0 |
| old/opencode/lead/2048/first_connection_query | 33.14 / 33.92 / 34.00 | 3/0 |
| old/opencode/lead/2048/warm_same_connection | 12.24 / 13.12 / 13.32 | 1/0 |
| old/opencode/archiv lic/2048/first_connection_query | 45.83 / 46.10 / 46.14 | 3/0 |
| old/opencode/archiv lic/2048/warm_same_connection | 23.31 / 26.09 / 26.54 | 1/0 |
| old/opencode/error/2048/first_connection_query | 25.98 / 32.51 / 33.24 | 3/0 |
| old/opencode/error/2048/warm_same_connection | 10.30 / 15.07 / 17.34 | 1/0 |
| old/opencode/the/2048/first_connection_query | 16.81 / 22.26 / 22.86 | 3/0 |
| old/opencode/the/2048/warm_same_connection | 7.51 / 8.27 / 8.48 | 1/0 |
| new/codex/lead/0/first_connection_query | 87.70 / 275.93 / 296.85 | 15083/3971 |
| new/codex/lead/0/warm_same_connection | 73.60 / 80.90 / 81.00 | 19046/0 |
| new/codex/archiv lic/0/first_connection_query | 76.29 / 85.25 / 86.25 | 12412/2926 |
| new/codex/archiv lic/0/warm_same_connection | 71.29 / 76.90 / 79.78 | 15330/0 |
| new/codex/error/0/first_connection_query | 30.03 / 30.57 / 30.63 | 3611/999 |
| new/codex/error/0/warm_same_connection | 28.22 / 32.52 / 33.42 | 4602/0 |
| new/codex/the/0/first_connection_query | 18.72 / 18.88 / 18.89 | 13430/1589 |
| new/codex/the/0/warm_same_connection | 16.61 / 17.63 / 17.75 | 15011/0 |
| new/opencode/lead/0/first_connection_query | 22.09 / 23.21 / 23.33 | 25879/3854 |
| new/opencode/lead/0/warm_same_connection | 13.54 / 16.52 / 16.62 | 29723/0 |
| new/opencode/archiv lic/0/first_connection_query | 32.67 / 32.84 / 32.86 | 18420/3260 |
| new/opencode/archiv lic/0/warm_same_connection | 26.45 / 27.40 / 27.67 | 21670/0 |
| new/opencode/error/0/first_connection_query | 16.77 / 17.29 / 17.35 | 18537/2590 |
| new/opencode/error/0/warm_same_connection | 10.51 / 12.60 / 13.27 | 21117/0 |
| new/opencode/the/0/first_connection_query | 12.27 / 12.56 / 12.59 | 19260/1794 |
| new/opencode/the/0/warm_same_connection | 8.77 / 9.94 / 10.47 | 21044/0 |
| new/codex/lead/256/first_connection_query | 88.99 / 94.47 / 95.08 | 3/0 |
| new/codex/lead/256/warm_same_connection | 47.63 / 49.45 / 49.53 | 1/0 |
| new/codex/archiv lic/256/first_connection_query | 81.37 / 84.27 / 84.59 | 3/0 |
| new/codex/archiv lic/256/warm_same_connection | 51.37 / 53.51 / 53.68 | 1/0 |
| new/codex/error/256/first_connection_query | 31.44 / 34.90 / 35.29 | 3/0 |
| new/codex/error/256/warm_same_connection | 18.06 / 19.88 / 19.97 | 1/0 |
| new/codex/the/256/first_connection_query | 23.45 / 23.67 / 23.70 | 3/0 |
| new/codex/the/256/warm_same_connection | 11.00 / 12.02 / 12.14 | 1/0 |
| new/opencode/lead/256/first_connection_query | 21.82 / 22.24 / 22.29 | 20712/3853 |
| new/opencode/lead/256/warm_same_connection | 13.36 / 14.14 / 14.46 | 24555/0 |
| new/opencode/archiv lic/256/first_connection_query | 32.61 / 32.91 / 32.94 | 15369/3259 |
| new/opencode/archiv lic/256/warm_same_connection | 26.10 / 27.53 / 27.60 | 18618/0 |
| new/opencode/error/256/first_connection_query | 16.23 / 16.69 / 16.74 | 15525/2589 |
| new/opencode/error/256/warm_same_connection | 10.55 / 11.15 / 11.37 | 18104/0 |
| new/opencode/the/256/first_connection_query | 12.30 / 12.48 / 12.50 | 16260/1793 |
| new/opencode/the/256/warm_same_connection | 8.49 / 9.03 / 9.20 | 18043/0 |
| new/codex/lead/1024/first_connection_query | 88.15 / 93.62 / 94.23 | 3/0 |
| new/codex/lead/1024/warm_same_connection | 47.84 / 51.37 / 51.39 | 1/0 |
| new/codex/archiv lic/1024/first_connection_query | 79.09 / 82.42 / 82.79 | 3/0 |
| new/codex/archiv lic/1024/warm_same_connection | 51.65 / 54.67 / 55.11 | 1/0 |
| new/codex/error/1024/first_connection_query | 30.85 / 65.77 / 69.65 | 3/0 |
| new/codex/error/1024/warm_same_connection | 18.49 / 20.41 / 20.93 | 1/0 |
| new/codex/the/1024/first_connection_query | 22.95 / 23.35 / 23.40 | 3/0 |
| new/codex/the/1024/warm_same_connection | 11.05 / 11.61 / 11.74 | 1/0 |
| new/opencode/lead/1024/first_connection_query | 33.88 / 35.31 / 35.47 | 19/10 |
| new/opencode/lead/1024/warm_same_connection | 11.77 / 13.63 / 13.84 | 25/0 |
| new/opencode/archiv lic/1024/first_connection_query | 46.09 / 111.92 / 119.24 | 138/52 |
| new/opencode/archiv lic/1024/warm_same_connection | 23.92 / 26.01 / 26.04 | 186/0 |
| new/opencode/error/1024/first_connection_query | 25.11 / 26.22 / 26.35 | 23/13 |
| new/opencode/error/1024/warm_same_connection | 10.07 / 11.16 / 11.20 | 32/0 |
| new/opencode/the/1024/first_connection_query | 17.93 / 18.06 / 18.07 | 9/8 |
| new/opencode/the/1024/warm_same_connection | 7.36 / 7.94 / 7.94 | 13/0 |
| new/codex/lead/2048/first_connection_query | 97.59 / 103.11 / 103.73 | 3/0 |
| new/codex/lead/2048/warm_same_connection | 47.89 / 49.38 / 49.63 | 1/0 |
| new/codex/archiv lic/2048/first_connection_query | 78.56 / 82.90 / 83.38 | 3/0 |
| new/codex/archiv lic/2048/warm_same_connection | 51.31 / 53.81 / 53.81 | 1/0 |
| new/codex/error/2048/first_connection_query | 30.79 / 31.19 / 31.24 | 3/0 |
| new/codex/error/2048/warm_same_connection | 17.95 / 20.24 / 20.86 | 1/0 |
| new/codex/the/2048/first_connection_query | 22.26 / 23.64 / 23.80 | 3/0 |
| new/codex/the/2048/warm_same_connection | 11.07 / 11.94 / 12.13 | 1/0 |
| new/opencode/lead/2048/first_connection_query | 32.84 / 32.91 / 32.91 | 3/0 |
| new/opencode/lead/2048/warm_same_connection | 12.48 / 13.52 / 13.78 | 1/0 |
| new/opencode/archiv lic/2048/first_connection_query | 48.00 / 50.64 / 50.94 | 3/0 |
| new/opencode/archiv lic/2048/warm_same_connection | 24.09 / 27.04 / 27.42 | 1/0 |
| new/opencode/error/2048/first_connection_query | 24.70 / 25.24 / 25.30 | 3/0 |
| new/opencode/error/2048/warm_same_connection | 10.13 / 11.37 / 11.58 | 1/0 |
| new/opencode/the/2048/first_connection_query | 16.73 / 22.99 / 23.69 | 3/0 |
| new/opencode/the/2048/warm_same_connection | 7.61 / 8.48 / 8.91 | 1/0 |

## Candidate persistent reader: new needle versus repeats

One reader per provider/config/trial, seed session query not timed; four new needles first requested on that reader, followed by three repeat cycles. No worker row caches or memo. n=3 new /9 repeat per row; p50/p95/max milliseconds.

| provider/query/requested mmap MiB/phase | native fetch | cache hits/misses median |
|---|---|---|
| codex / lead / 0 / new_needle_existing_connection | 98.15 / 191.18 / 201.52 | 18443/603 |
| codex / archiv lic / 0 / new_needle_existing_connection | 78.95 / 80.82 / 81.03 | 14236/1094 |
| codex / error / 0 / new_needle_existing_connection | 28.48 / 29.47 / 29.58 | 4525/77 |
| codex / the / 0 / new_needle_existing_connection | 18.10 / 18.98 / 19.08 | 14326/685 |
| codex / lead / 0 / repeat_same_connection | 80.45 / 98.29 / 103.91 | 19046/0 |
| codex / archiv lic / 0 / repeat_same_connection | 73.58 / 75.80 / 76.20 | 15330/0 |
| codex / error / 0 / repeat_same_connection | 30.62 / 32.32 / 32.85 | 4602/0 |
| codex / the / 0 / repeat_same_connection | 18.28 / 19.95 / 20.05 | 15011/0 |
| opencode / lead / 0 / new_needle_existing_connection | 20.45 / 20.55 / 20.56 | 28225/1498 |
| opencode / archiv lic / 0 / new_needle_existing_connection | 33.90 / 34.73 / 34.83 | 18694/2976 |
| opencode / error / 0 / new_needle_existing_connection | 15.94 / 16.56 / 16.63 | 19120/1997 |
| opencode / the / 0 / new_needle_existing_connection | 11.78 / 12.87 / 12.99 | 20151/893 |
| opencode / lead / 0 / repeat_same_connection | 14.07 / 15.84 / 16.00 | 29723/0 |
| opencode / archiv lic / 0 / repeat_same_connection | 25.78 / 29.16 / 30.07 | 21670/0 |
| opencode / error / 0 / repeat_same_connection | 11.39 / 13.03 / 13.36 | 21117/0 |
| opencode / the / 0 / repeat_same_connection | 9.14 / 12.46 / 12.61 | 21044/0 |
| codex / lead / 256 / new_needle_existing_connection | 50.63 / 50.81 / 50.83 | 1/0 |
| codex / archiv lic / 256 / new_needle_existing_connection | 53.62 / 55.49 / 55.70 | 1/0 |
| codex / error / 256 / new_needle_existing_connection | 18.75 / 21.18 / 21.45 | 1/0 |
| codex / the / 256 / new_needle_existing_connection | 10.50 / 15.07 / 15.58 | 1/0 |
| codex / lead / 256 / repeat_same_connection | 46.44 / 50.09 / 51.06 | 1/0 |
| codex / archiv lic / 256 / repeat_same_connection | 50.90 / 52.68 / 53.00 | 1/0 |
| codex / error / 256 / repeat_same_connection | 17.63 / 18.46 / 18.65 | 1/0 |
| codex / the / 256 / repeat_same_connection | 10.73 / 12.21 / 12.40 | 1/0 |
| opencode / lead / 256 / new_needle_existing_connection | 20.34 / 20.97 / 21.03 | 23057/1498 |
| opencode / archiv lic / 256 / new_needle_existing_connection | 35.20 / 35.68 / 35.73 | 15642/2976 |
| opencode / error / 256 / new_needle_existing_connection | 15.44 / 16.79 / 16.94 | 16107/1997 |
| opencode / the / 256 / new_needle_existing_connection | 11.62 / 13.99 / 14.25 | 17150/893 |
| opencode / lead / 256 / repeat_same_connection | 14.14 / 16.07 / 16.12 | 24555/0 |
| opencode / archiv lic / 256 / repeat_same_connection | 26.93 / 28.26 / 28.34 | 18618/0 |
| opencode / error / 256 / repeat_same_connection | 11.84 / 12.78 / 13.08 | 18104/0 |
| opencode / the / 256 / repeat_same_connection | 9.57 / 10.79 / 11.04 | 18043/0 |
| codex / lead / 1024 / new_needle_existing_connection | 48.96 / 49.33 / 49.37 | 1/0 |
| codex / archiv lic / 1024 / new_needle_existing_connection | 54.99 / 55.71 / 55.79 | 1/0 |
| codex / error / 1024 / new_needle_existing_connection | 19.60 / 20.51 / 20.62 | 1/0 |
| codex / the / 1024 / new_needle_existing_connection | 10.93 / 13.75 / 14.06 | 1/0 |
| codex / lead / 1024 / repeat_same_connection | 47.69 / 53.13 / 54.18 | 1/0 |
| codex / archiv lic / 1024 / repeat_same_connection | 51.26 / 52.99 / 53.39 | 1/0 |
| codex / error / 1024 / repeat_same_connection | 17.94 / 19.01 / 19.31 | 1/0 |
| codex / the / 1024 / repeat_same_connection | 11.17 / 17.84 / 21.79 | 1/0 |
| opencode / lead / 1024 / new_needle_existing_connection | 14.15 / 19.75 / 20.38 | 18/7 |
| opencode / archiv lic / 1024 / new_needle_existing_connection | 46.10 / 49.25 / 49.60 | 137/49 |
| opencode / error / 1024 / new_needle_existing_connection | 14.34 / 22.47 / 23.37 | 22/10 |
| opencode / the / 1024 / new_needle_existing_connection | 8.39 / 8.61 / 8.63 | 8/5 |
| opencode / lead / 1024 / repeat_same_connection | 12.06 / 13.34 / 13.48 | 25/0 |
| opencode / archiv lic / 1024 / repeat_same_connection | 23.91 / 29.55 / 31.23 | 186/0 |
| opencode / error / 1024 / repeat_same_connection | 10.39 / 11.33 / 11.58 | 32/0 |
| opencode / the / 1024 / repeat_same_connection | 7.73 / 8.10 / 8.16 | 13/0 |
| codex / lead / 2048 / new_needle_existing_connection | 48.96 / 50.55 / 50.73 | 1/0 |
| codex / archiv lic / 2048 / new_needle_existing_connection | 53.86 / 54.07 / 54.10 | 1/0 |
| codex / error / 2048 / new_needle_existing_connection | 19.63 / 19.90 / 19.92 | 1/0 |
| codex / the / 2048 / new_needle_existing_connection | 11.76 / 12.17 / 12.22 | 1/0 |
| codex / lead / 2048 / repeat_same_connection | 48.23 / 50.40 / 51.05 | 1/0 |
| codex / archiv lic / 2048 / repeat_same_connection | 51.61 / 56.68 / 58.88 | 1/0 |
| codex / error / 2048 / repeat_same_connection | 17.92 / 18.63 / 19.01 | 1/0 |
| codex / the / 2048 / repeat_same_connection | 10.79 / 12.23 / 12.31 | 1/0 |
| opencode / lead / 2048 / new_needle_existing_connection | 14.66 / 18.75 / 19.21 | 1/0 |
| opencode / archiv lic / 2048 / new_needle_existing_connection | 45.73 / 48.68 / 49.00 | 1/0 |
| opencode / error / 2048 / new_needle_existing_connection | 14.46 / 20.28 / 20.92 | 1/0 |
| opencode / the / 2048 / new_needle_existing_connection | 8.10 / 8.62 / 8.68 | 1/0 |
| opencode / lead / 2048 / repeat_same_connection | 12.01 / 15.39 / 17.07 | 1/0 |
| opencode / archiv lic / 2048 / repeat_same_connection | 24.75 / 28.37 / 29.58 | 1/0 |
| opencode / error / 2048 / repeat_same_connection | 10.41 / 12.18 / 12.56 | 1/0 |
| opencode / the / 2048 / repeat_same_connection | 7.38 / 8.10 / 8.18 | 1/0 |

# RESUME041 detailed timelines and phase tables

All milliseconds. Exact041 runtime plus cfg(test)-only conditional instrumentation.

## Four fresh workers, one new lead query each

| trial | trace | first meaningful | final collector | original79 full snippet signature |
|---|---|---|---|---|
| 0 | False | 3.549 | 290.669 | True |
| 1 | True | 2.303 | 250.968 | True |
| 2 | True | 1.967 | 169.585 | True |
| 3 | False | 1.998 | 135.215 | True |

## Same-sample full timeline, trial1

Input.request is the shared monotonic origin. Post-final priming events are shown, not charged to the already-sent answer.

| ms after input | event | details |
|---|---|---|
| -0.516 | test.start | {"needle":"lead","trial":1} |
| 0.000 | input.request | {"generation":2,"needle":"lead"} |
| 0.103 | worker.receive | {"generation":2,"needle":"lead"} |
| 0.104 | worker.selected | {"generation":2,"needle":"lead"} |
| 0.537 | reader.open | {"cache_size":-131072,"mmap_size":268435456,"path":"claude-history-search-v2-88ccc742ba945d29.db","v2":true} |
| 0.826 | reader.open | {"cache_size":-131072,"mmap_size":268435456,"path":"codex-history-search-v2-e40aabef3a78e99e.db","v2":true} |
| 1.120 | reader.open | {"cache_size":-131072,"mmap_size":268435456,"path":"history-search-v2-49ae3dbe0efe6393.db","v2":true} |
| 1.241 | provider.start | {"deep":false,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 1.259 | fetch.start | {"limit":300,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_input_rows":null} |
| 1.267 | provider.start | {"deep":false,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 1.271 | fetch.start | {"limit":300,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":null} |
| 1.303 | provider.start | {"deep":false,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 1.311 | fetch.start | {"limit":300,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":null} |
| 1.312 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":300,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":0,"snapshot_generation":1} |
| 1.321 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":300,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows_used":0,"snapshot_generation":1} |
| 1.367 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":300,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":0,"snapshot_generation":1} |
| 1.723 | provider.first_eligible | {"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","seen":1} |
| 1.987 | provider.first_eligible | {"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","seen":1} |
| 2.029 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.759964,"limit":300,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":9} |
| 2.103 | provider.end | {"deep":false,"elapsed_ms":0.846464,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 2.112 | fast.partial_send | {"generation":2,"matches":1,"needle":"lead"} |
| 2.303 | collector.receive | {"accepted":true,"complete":false,"eligible":1,"generation":2,"needle":"lead"} |
| 5.411 | fetch.end | {"cache_hits":1867,"cache_misses":328,"elapsed_ms":4.165366000000001,"limit":300,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","rows":300} |
| 5.442 | provider.end | {"deep":false,"elapsed_ms":4.212574,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 5.454 | fast.partial_send | {"generation":2,"matches":5,"needle":"lead"} |
| 5.460 | collector.receive | {"accepted":true,"complete":false,"eligible":1,"generation":2,"needle":"lead"} |
| 9.543 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":8.236398000000001,"limit":300,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","rows":75} |
| 9.588 | provider.end | {"deep":false,"elapsed_ms":8.290481,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 9.607 | fast.partial_send | {"generation":2,"matches":72,"needle":"lead"} |
| 9.613 | providers.joined | {"deep":false,"generation":2,"needle":"lead"} |
| 9.636 | fast.final_send | {"complete":false,"generation":2,"needle":"lead"} |
| 9.639 | deep.wait | {"generation":2,"needle":"lead","remaining_ms":25.360757} |
| 11.057 | collector.receive | {"accepted":true,"complete":false,"eligible":68,"generation":2,"needle":"lead"} |
| 11.063 | collector.receive | {"accepted":true,"complete":false,"eligible":68,"generation":2,"needle":"lead"} |
| 35.224 | deep.dispatch | {"generation":2,"needle":"lead"} |
| 35.447 | provider.start | {"deep":true,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 35.456 | deep.prefix_selected | {"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows":300} |
| 35.467 | fetch.start | {"limit":3000,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_input_rows":300} |
| 35.485 | provider.start | {"deep":true,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 35.490 | deep.prefix_selected | {"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows":9} |
| 35.500 | fetch.start | {"limit":3000,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":9} |
| 35.514 | provider.start | {"deep":true,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 35.518 | deep.prefix_selected | {"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows":75} |
| 35.521 | fetch.snapshot_prefix | {"cursor_counts":[[300,19079196,false]],"limit":3000,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows_used":300,"snapshot_generation":1} |
| 35.522 | fetch.start | {"limit":3000,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":75} |
| 35.524 | fetch.snapshot_prefix | {"cursor_counts":[[9,6,true]],"limit":3000,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":9,"snapshot_generation":1} |
| 35.542 | fetch.snapshot_prefix | {"cursor_counts":[[75,54083,false]],"limit":3000,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":75,"snapshot_generation":1} |
| 35.552 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.058417,"limit":3000,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":9} |
| 35.573 | provider.end | {"deep":true,"elapsed_ms":0.09258400000000001,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 202.415 | fetch.end | {"cache_hits":18870,"cache_misses":3525,"elapsed_ms":166.95030799999998,"limit":3000,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","rows":3000} |
| 202.520 | provider.end | {"deep":true,"elapsed_ms":167.08668400000002,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 249.957 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":214.43068000000002,"limit":3000,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","rows":3000} |
| 250.045 | provider.end | {"deep":true,"elapsed_ms":214.533265,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 250.060 | providers.joined | {"deep":true,"generation":2,"needle":"lead"} |
| 250.637 | deep.final_send | {"generation":2,"matches":2510,"needle":"lead"} |
| 250.638 | post_final.priming_start | {"generation":2,"needle":"lead"} |
| 250.656 | fetch.start | {"limit":1,"needle":"lea","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":null} |
| 250.721 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"lea","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":0,"snapshot_generation":1} |
| 250.791 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.137376,"limit":1,"needle":"lea","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":1} |
| 250.799 | fetch.start | {"limit":1,"needle":"ead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":null} |
| 250.812 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"ead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":0,"snapshot_generation":1} |
| 250.835 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.036792000000000005,"limit":1,"needle":"ead","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":1} |
| 250.844 | fetch.start | {"limit":1,"needle":"lea","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":null} |
| 250.856 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"lea","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":0,"snapshot_generation":1} |
| 250.965 | collector.receive | {"accepted":true,"complete":true,"eligible":2493,"generation":2,"needle":"lead"} |

### SAME-sample deep fetch phase timers

Fetch elapsed ends just before the return expression; provider/end includes transaction and temporary cleanup. SQLite step includes SQLite internals, any page handling and scheduling time. It is not a VFS/syscall count.

| provider | fetch elapsed | step | text copy | ASCII lower | rank/replay | prepare | snapshot begin/token | hits/misses |
|---|---|---|---|---|---|---|---|---|
| claude | 0.058 | 0.000 | 0.000 | 0.000 | 0.019 | 0.000 | 0.0018/0.0148 | 1/0 |
| history | 166.950 | 133.127 | 14.476 | 14.908 | 2.959 | 0.026 | 0.0032/0.0396 | 18870/3525 |
| codex | 214.431 | 163.115 | 19.917 | 16.014 | 13.723 | 0.055 | 0.0013/0.0130 | 1/0 |

## Same-sample full timeline, trial2

Input.request is the shared monotonic origin. Post-final priming events are shown, not charged to the already-sent answer.

| ms after input | event | details |
|---|---|---|
| -0.482 | test.start | {"needle":"lead","trial":2} |
| 0.000 | input.request | {"generation":2,"needle":"lead"} |
| 0.037 | worker.receive | {"generation":2,"needle":"lead"} |
| 0.038 | worker.selected | {"generation":2,"needle":"lead"} |
| 0.489 | reader.open | {"cache_size":-131072,"mmap_size":268435456,"path":"claude-history-search-v2-88ccc742ba945d29.db","v2":true} |
| 0.792 | reader.open | {"cache_size":-131072,"mmap_size":268435456,"path":"codex-history-search-v2-e40aabef3a78e99e.db","v2":true} |
| 1.051 | reader.open | {"cache_size":-131072,"mmap_size":268435456,"path":"history-search-v2-49ae3dbe0efe6393.db","v2":true} |
| 1.155 | provider.start | {"deep":false,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 1.163 | fetch.start | {"limit":300,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_input_rows":null} |
| 1.184 | provider.start | {"deep":false,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 1.197 | fetch.start | {"limit":300,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":null} |
| 1.233 | provider.start | {"deep":false,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 1.237 | fetch.start | {"limit":300,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":null} |
| 1.239 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":300,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows_used":0,"snapshot_generation":1} |
| 1.298 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":300,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":0,"snapshot_generation":1} |
| 1.625 | provider.first_eligible | {"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","seen":1} |
| 1.867 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.680505,"limit":300,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":9} |
| 1.890 | provider.end | {"deep":false,"elapsed_ms":0.710256,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 1.897 | fast.partial_send | {"generation":2,"matches":1,"needle":"lead"} |
| 1.968 | collector.receive | {"accepted":true,"complete":false,"eligible":1,"generation":2,"needle":"lead"} |
| 2.007 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":300,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":0,"snapshot_generation":1} |
| 2.381 | provider.first_eligible | {"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","seen":1} |
| 4.424 | fetch.end | {"cache_hits":1867,"cache_misses":328,"elapsed_ms":3.2666090000000003,"limit":300,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","rows":300} |
| 4.443 | provider.end | {"deep":false,"elapsed_ms":3.291984,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 4.453 | fast.partial_send | {"generation":2,"matches":5,"needle":"lead"} |
| 4.467 | collector.receive | {"accepted":true,"complete":false,"eligible":1,"generation":2,"needle":"lead"} |
| 8.610 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":7.374892,"limit":300,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","rows":75} |
| 8.637 | provider.end | {"deep":false,"elapsed_ms":7.414225,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 8.657 | fast.partial_send | {"generation":2,"matches":72,"needle":"lead"} |
| 8.662 | providers.joined | {"deep":false,"generation":2,"needle":"lead"} |
| 8.679 | fast.final_send | {"complete":false,"generation":2,"needle":"lead"} |
| 8.687 | deep.wait | {"generation":2,"needle":"lead","remaining_ms":26.313264999999998} |
| 9.813 | collector.receive | {"accepted":true,"complete":false,"eligible":68,"generation":2,"needle":"lead"} |
| 9.819 | collector.receive | {"accepted":true,"complete":false,"eligible":68,"generation":2,"needle":"lead"} |
| 35.207 | deep.dispatch | {"generation":2,"needle":"lead"} |
| 35.424 | provider.start | {"deep":true,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 35.434 | deep.prefix_selected | {"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows":300} |
| 35.437 | provider.start | {"deep":true,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 35.437 | provider.start | {"deep":true,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 35.440 | fetch.start | {"limit":3000,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_input_rows":300} |
| 35.443 | deep.prefix_selected | {"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows":9} |
| 35.445 | deep.prefix_selected | {"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows":75} |
| 35.448 | fetch.start | {"limit":3000,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":9} |
| 35.461 | fetch.start | {"limit":3000,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":75} |
| 35.473 | fetch.snapshot_prefix | {"cursor_counts":[[9,6,true]],"limit":3000,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":9,"snapshot_generation":1} |
| 35.474 | fetch.snapshot_prefix | {"cursor_counts":[[300,19079196,false]],"limit":3000,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows_used":300,"snapshot_generation":1} |
| 35.480 | fetch.snapshot_prefix | {"cursor_counts":[[75,54083,false]],"limit":3000,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":75,"snapshot_generation":1} |
| 35.836 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.390795,"limit":3000,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":9} |
| 35.881 | provider.end | {"deep":true,"elapsed_ms":0.45400300000000005,"generation":2,"needle":"lead","path":"claude-history-search-v2-88ccc742ba945d29.db"} |
| 73.934 | fetch.end | {"cache_hits":18870,"cache_misses":3525,"elapsed_ms":38.492761,"limit":3000,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db","rows":3000} |
| 74.068 | provider.end | {"deep":true,"elapsed_ms":38.649763,"generation":2,"needle":"lead","path":"history-search-v2-49ae3dbe0efe6393.db"} |
| 167.341 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":131.88803800000002,"limit":3000,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db","rows":3000} |
| 167.423 | provider.end | {"deep":true,"elapsed_ms":131.996915,"generation":2,"needle":"lead","path":"codex-history-search-v2-e40aabef3a78e99e.db"} |
| 167.439 | providers.joined | {"deep":true,"generation":2,"needle":"lead"} |
| 168.609 | deep.final_send | {"generation":2,"matches":2510,"needle":"lead"} |
| 168.611 | post_final.priming_start | {"generation":2,"needle":"lead"} |
| 168.625 | fetch.start | {"limit":1,"needle":"lea","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":null} |
| 168.678 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"lea","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":0,"snapshot_generation":1} |
| 168.804 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.179626,"limit":1,"needle":"lea","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":1} |
| 168.826 | fetch.start | {"limit":1,"needle":"ead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_input_rows":null} |
| 168.844 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"ead","path":"claude-history-search-v2-88ccc742ba945d29.db","prefix_rows_used":0,"snapshot_generation":1} |
| 168.888 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.063417,"limit":1,"needle":"ead","path":"claude-history-search-v2-88ccc742ba945d29.db","rows":1} |
| 168.901 | fetch.start | {"limit":1,"needle":"lea","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":null} |
| 168.915 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"lea","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":0,"snapshot_generation":1} |
| 169.030 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.131001,"limit":1,"needle":"lea","path":"codex-history-search-v2-e40aabef3a78e99e.db","rows":1} |
| 169.036 | fetch.start | {"limit":1,"needle":"ead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_input_rows":null} |
| 169.047 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"ead","path":"codex-history-search-v2-e40aabef3a78e99e.db","prefix_rows_used":0,"snapshot_generation":1} |
| 169.088 | fetch.end | {"cache_hits":1,"cache_misses":0,"elapsed_ms":0.053125,"limit":1,"needle":"ead","path":"codex-history-search-v2-e40aabef3a78e99e.db","rows":1} |
| 169.098 | fetch.start | {"limit":1,"needle":"lea","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_input_rows":null} |
| 169.111 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"lea","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows_used":0,"snapshot_generation":1} |
| 169.180 | fetch.end | {"cache_hits":19,"cache_misses":0,"elapsed_ms":0.08370899999999999,"limit":1,"needle":"lea","path":"history-search-v2-49ae3dbe0efe6393.db","rows":1} |
| 169.188 | fetch.start | {"limit":1,"needle":"ead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_input_rows":null} |
| 169.200 | fetch.snapshot_prefix | {"cursor_counts":[[0,null,false]],"limit":1,"needle":"ead","path":"history-search-v2-49ae3dbe0efe6393.db","prefix_rows_used":0,"snapshot_generation":1} |
| 169.236 | fetch.end | {"cache_hits":19,"cache_misses":0,"elapsed_ms":0.050792,"limit":1,"needle":"ead","path":"history-search-v2-49ae3dbe0efe6393.db","rows":1} |
| 169.582 | collector.receive | {"accepted":true,"complete":true,"eligible":2493,"generation":2,"needle":"lead"} |

### SAME-sample deep fetch phase timers

Fetch elapsed ends just before the return expression; provider/end includes transaction and temporary cleanup. SQLite step includes SQLite internals, any page handling and scheduling time. It is not a VFS/syscall count.

| provider | fetch elapsed | step | text copy | ASCII lower | rank/replay | prepare | snapshot begin/token | hits/misses |
|---|---|---|---|---|---|---|---|---|
| claude | 0.391 | 0.000 | 0.000 | 0.000 | 0.017 | 0.000 | 0.0013/0.0187 | 1/0 |
| history | 38.493 | 34.450 | 0.721 | 0.461 | 2.212 | 0.023 | 0.0025/0.0230 | 18870/3525 |
| codex | 131.888 | 89.987 | 15.058 | 14.393 | 11.466 | 0.097 | 0.0005/0.0140 | 1/0 |

## Targeted native full versus fast+resume controls

Each provider/style/mode/query group opens a fresh SQLite reader, then uses that same reader for first and two repeat calls. Resumed fast75/300 and deep3000 share one reader. Full groups have no preceding fast read. No35ms idle interval in these direct calls. All first calls retain warm OS caches.

| query/mode/style/provider | first fast | first deep | repeat1 deep | repeat2 deep | mmap | full orderedrow/snippet signature |
|---|---|---|---|---|---|---|
| lead / solo / full / claude | 0.000 | 0.321 | 0.157 | 0.122 | 268435456 | identical |
| lead / solo / full / codex | 0.000 | 220.108 | 52.923 | 44.679 | 268435456 | identical |
| lead / solo / full / opencode | 0.000 | 24.012 | 13.189 | 13.523 | 268435456 | identical |
| lead / solo / resumed / claude | 0.276 | 0.031 | 0.027 | 0.025 | 268435456 | identical |
| lead / solo / resumed / codex | 5.481 | 78.164 | 45.203 | 42.183 | 268435456 | identical |
| lead / solo / resumed / opencode | 2.243 | 19.937 | 11.433 | 11.297 | 268435456 | identical |
| lead / concurrent / full / claude | 0.000 | 1.692 | 1.329 | 1.375 | 268435456 | identical |
| lead / concurrent / full / codex | 0.000 | 258.078 | 60.050 | 54.518 | 268435456 | identical |
| lead / concurrent / full / opencode | 0.000 | 199.883 | 24.552 | 22.976 | 268435456 | identical |
| lead / concurrent / resumed / claude | 0.645 | 0.039 | 0.126 | 0.049 | 268435456 | identical |
| lead / concurrent / resumed / codex | 14.278 | 236.744 | 56.187 | 54.057 | 268435456 | identical |
| lead / concurrent / resumed / opencode | 3.338 | 65.212 | 20.021 | 18.794 | 268435456 | identical |
| archiv lic / solo / full / claude | 0.000 | 0.160 | 0.053 | 0.047 | 268435456 | identical |
| archiv lic / solo / full / codex | 0.000 | 78.905 | 50.855 | 49.585 | 268435456 | identical |
| archiv lic / solo / full / opencode | 0.000 | 33.597 | 25.725 | 25.777 | 268435456 | identical |
| archiv lic / solo / resumed / claude | 0.141 | 0.022 | 0.023 | 0.020 | 268435456 | identical |
| archiv lic / solo / resumed / codex | 3.638 | 74.287 | 49.873 | 47.064 | 268435456 | identical |
| archiv lic / solo / resumed / opencode | 3.577 | 29.588 | 23.052 | 24.144 | 268435456 | identical |
| archiv lic / concurrent / full / claude | 0.000 | 0.493 | 0.885 | 0.737 | 268435456 | identical |
| archiv lic / concurrent / full / codex | 0.000 | 95.366 | 65.878 | 62.653 | 268435456 | identical |
| archiv lic / concurrent / full / opencode | 0.000 | 61.139 | 40.836 | 38.738 | 268435456 | identical |
| archiv lic / concurrent / resumed / claude | 0.457 | 0.029 | 0.071 | 0.129 | 268435456 | identical |
| archiv lic / concurrent / resumed / codex | 4.663 | 82.846 | 61.599 | 63.392 | 268435456 | identical |
| archiv lic / concurrent / resumed / opencode | 5.455 | 41.763 | 35.590 | 34.675 | 268435456 | identical |

## First/repeat direct phase details

Stage clocks are from the actual fetch_rows_resuming method, not a replica. Signature/plan work runs only after the timed reads and a provider barrier.

| query/mode/style/provider/pass | elapsed | step | text copy | ASCII lower | rank | cache hits/misses |
|---|---|---|---|---|---|---|
| lead / solo / full / claude / 0 | 0.311 | 0.142 | 0.004 | 0.002 | 0.019 | 1/0 |
| lead / solo / full / claude / 1 | 0.151 | 0.094 | 0.003 | 0.002 | 0.010 | 1/0 |
| lead / solo / full / claude / 2 | 0.117 | 0.074 | 0.003 | 0.002 | 0.007 | 1/0 |
| lead / solo / full / codex / 0 | 220.066 | 137.564 | 34.463 | 32.235 | 13.533 | 1/0 |
| lead / solo / full / codex / 1 | 52.856 | 32.708 | 4.855 | 3.563 | 10.685 | 1/0 |
| lead / solo / full / codex / 2 | 44.624 | 28.179 | 3.258 | 1.562 | 10.643 | 1/0 |
| lead / solo / full / opencode / 0 | 23.988 | 20.430 | 0.519 | 0.292 | 2.083 | 20710/3853 |
| lead / solo / full / opencode / 1 | 13.167 | 9.440 | 0.534 | 0.352 | 2.045 | 24555/0 |
| lead / solo / full / opencode / 2 | 13.474 | 9.647 | 0.538 | 0.365 | 2.073 | 24555/0 |
| lead / solo / resumed / claude / 0 | 0.027 | 0.000 | 0.000 | 0.000 | 0.009 | 1/0 |
| lead / solo / resumed / claude / 1 | 0.023 | 0.000 | 0.000 | 0.000 | 0.006 | 1/0 |
| lead / solo / resumed / claude / 2 | 0.021 | 0.000 | 0.000 | 0.000 | 0.006 | 1/0 |
| lead / solo / resumed / codex / 0 | 78.115 | 61.877 | 3.131 | 1.560 | 10.821 | 1/0 |
| lead / solo / resumed / codex / 1 | 45.117 | 28.808 | 3.111 | 1.581 | 10.761 | 1/0 |
| lead / solo / resumed / codex / 2 | 42.151 | 26.142 | 3.050 | 1.482 | 10.632 | 1/0 |
| lead / solo / resumed / opencode / 0 | 19.912 | 16.680 | 0.469 | 0.252 | 2.018 | 18870/3525 |
| lead / solo / resumed / opencode / 1 | 11.414 | 8.107 | 0.472 | 0.316 | 1.993 | 22395/0 |
| lead / solo / resumed / opencode / 2 | 11.281 | 7.976 | 0.473 | 0.310 | 2.012 | 22395/0 |
| lead / concurrent / full / claude / 0 | 1.682 | 1.445 | 0.057 | 0.025 | 0.020 | 1/0 |
| lead / concurrent / full / claude / 1 | 1.318 | 0.668 | 0.024 | 0.003 | 0.019 | 1/0 |
| lead / concurrent / full / claude / 2 | 1.360 | 0.768 | 0.005 | 0.003 | 0.019 | 1/0 |
| lead / concurrent / full / codex / 0 | 258.030 | 186.734 | 28.220 | 27.779 | 13.496 | 1/0 |
| lead / concurrent / full / codex / 1 | 59.990 | 40.827 | 4.317 | 2.751 | 10.814 | 1/0 |
| lead / concurrent / full / codex / 2 | 54.447 | 37.371 | 3.314 | 1.581 | 10.852 | 1/0 |
| lead / concurrent / full / opencode / 0 | 199.846 | 166.769 | 13.645 | 14.370 | 2.926 | 20710/3853 |
| lead / concurrent / full / opencode / 1 | 24.526 | 19.931 | 0.674 | 0.436 | 2.185 | 24555/0 |
| lead / concurrent / full / opencode / 2 | 22.954 | 18.529 | 0.631 | 0.422 | 2.123 | 24555/0 |
| lead / concurrent / resumed / claude / 0 | 0.034 | 0.000 | 0.000 | 0.000 | 0.015 | 1/0 |
| lead / concurrent / resumed / claude / 1 | 0.108 | 0.000 | 0.000 | 0.000 | 0.018 | 1/0 |
| lead / concurrent / resumed / claude / 2 | 0.041 | 0.000 | 0.000 | 0.000 | 0.017 | 1/0 |
| lead / concurrent / resumed / codex / 0 | 236.688 | 141.283 | 34.654 | 37.311 | 19.338 | 1/0 |
| lead / concurrent / resumed / codex / 1 | 56.128 | 36.623 | 4.699 | 3.237 | 10.721 | 1/0 |
| lead / concurrent / resumed / codex / 2 | 53.974 | 36.680 | 3.386 | 1.702 | 11.268 | 1/0 |
| lead / concurrent / resumed / opencode / 0 | 65.167 | 61.199 | 0.647 | 0.333 | 2.294 | 18870/3525 |
| lead / concurrent / resumed / opencode / 1 | 19.986 | 16.287 | 0.586 | 0.368 | 2.125 | 22395/0 |
| lead / concurrent / resumed / opencode / 2 | 18.773 | 15.157 | 0.558 | 0.375 | 2.078 | 22395/0 |
| archiv lic / solo / full / claude / 0 | 0.153 | 0.052 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / solo / full / claude / 1 | 0.048 | 0.019 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / solo / full / claude / 2 | 0.043 | 0.017 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / solo / full / codex / 0 | 78.862 | 49.784 | 1.877 | 0.898 | 25.595 | 1/0 |
| archiv lic / solo / full / codex / 1 | 50.785 | 22.138 | 1.749 | 0.847 | 25.167 | 1/0 |
| archiv lic / solo / full / codex / 2 | 49.513 | 20.407 | 1.767 | 0.834 | 25.610 | 1/0 |
| archiv lic / solo / full / opencode / 0 | 33.574 | 22.115 | 0.732 | 0.366 | 9.678 | 15367/3259 |
| archiv lic / solo / full / opencode / 1 | 25.706 | 13.873 | 0.746 | 0.452 | 9.720 | 18618/0 |
| archiv lic / solo / full / opencode / 2 | 25.753 | 14.061 | 0.742 | 0.451 | 9.590 | 18618/0 |
| archiv lic / solo / resumed / claude / 0 | 0.017 | 0.000 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / solo / resumed / claude / 1 | 0.019 | 0.000 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / solo / resumed / claude / 2 | 0.016 | 0.000 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / solo / resumed / codex / 0 | 74.239 | 45.861 | 1.649 | 0.810 | 25.265 | 1/0 |
| archiv lic / solo / resumed / codex / 1 | 49.810 | 21.377 | 1.618 | 0.789 | 25.366 | 1/0 |
| archiv lic / solo / resumed / codex / 2 | 47.000 | 18.965 | 1.584 | 0.766 | 24.928 | 1/0 |
| archiv lic / solo / resumed / opencode / 0 | 29.567 | 18.415 | 0.659 | 0.325 | 9.596 | 13895/2907 |
| archiv lic / solo / resumed / opencode / 1 | 23.032 | 11.875 | 0.667 | 0.389 | 9.542 | 16802/0 |
| archiv lic / solo / resumed / opencode / 2 | 24.096 | 12.603 | 0.701 | 0.424 | 9.650 | 16802/0 |
| archiv lic / concurrent / full / claude / 0 | 0.485 | 0.268 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / concurrent / full / claude / 1 | 0.874 | 0.183 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / concurrent / full / claude / 2 | 0.720 | 0.157 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / concurrent / full / codex / 0 | 95.329 | 65.148 | 2.011 | 0.991 | 26.239 | 1/0 |
| archiv lic / concurrent / full / codex / 1 | 65.819 | 35.794 | 1.944 | 1.043 | 25.712 | 1/0 |
| archiv lic / concurrent / full / codex / 2 | 62.588 | 32.494 | 1.898 | 0.896 | 26.110 | 1/0 |
| archiv lic / concurrent / full / opencode / 0 | 61.100 | 45.533 | 2.047 | 1.613 | 10.673 | 15367/3259 |
| archiv lic / concurrent / full / opencode / 1 | 40.812 | 28.074 | 0.879 | 0.528 | 9.937 | 18618/0 |
| archiv lic / concurrent / full / opencode / 2 | 38.720 | 26.025 | 0.893 | 0.525 | 10.069 | 18618/0 |
| archiv lic / concurrent / resumed / claude / 0 | 0.023 | 0.000 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / concurrent / resumed / claude / 1 | 0.055 | 0.000 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / concurrent / resumed / claude / 2 | 0.097 | 0.000 | 0.000 | 0.000 | 0.000 | 1/0 |
| archiv lic / concurrent / resumed / codex / 0 | 82.819 | 53.692 | 1.789 | 0.942 | 25.733 | 1/0 |
| archiv lic / concurrent / resumed / codex / 1 | 61.546 | 32.603 | 1.750 | 0.868 | 25.690 | 1/0 |
| archiv lic / concurrent / resumed / codex / 2 | 63.306 | 33.762 | 1.805 | 0.900 | 26.095 | 1/0 |
| archiv lic / concurrent / resumed / opencode / 0 | 41.738 | 29.867 | 0.838 | 0.419 | 9.945 | 13895/2907 |
| archiv lic / concurrent / resumed / opencode / 1 | 35.568 | 23.804 | 0.785 | 0.469 | 9.888 | 16802/0 |
| archiv lic / concurrent / resumed / opencode / 2 | 34.616 | 22.620 | 0.853 | 0.507 | 9.940 | 16802/0 |

## EXPLAIN QUERY PLAN, FTS idxStr and exact SQL

Plans were captured outside timed reads. Exhausted prefix alternatives are omitted because no resumed SQL executes for them.


### lead, claude

full:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1
                         ORDER BY f.rowid DESC
                         LIMIT ?2
~~~

[Text("%lead%"), Integer(3000)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0']
[15, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

resumed:

Conditional CROSS JOIN evaluated: False. No observed join reversal, so the planned conditional experiment was not run.

### lead, codex

full:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1
                         ORDER BY f.rowid DESC
                         LIMIT ?2
~~~

[Text("%lead%"), Integer(3000)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0']
[15, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

resumed:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1
                         AND f.rowid < ?3 ORDER BY f.rowid DESC
                         LIMIT ?2
~~~

[Text("%lead%"), Integer(2925), Integer(54083)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0<']
[18, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

Conditional CROSS JOIN evaluated: False. No observed join reversal, so the planned conditional experiment was not run.

### lead, opencode

full:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1
                         ORDER BY f.rowid DESC
                         LIMIT ?2
~~~

[Text("%lead%"), Integer(3000)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0']
[15, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

resumed:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1
                         AND f.rowid < ?3 ORDER BY f.rowid DESC
                         LIMIT ?2
~~~

[Text("%lead%"), Integer(2700), Integer(19079196)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0<']
[18, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

Conditional CROSS JOIN evaluated: False. No observed join reversal, so the planned conditional experiment was not run.

### archiv lic, claude

full:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1 AND f.text LIKE ?2
                         ORDER BY f.rowid DESC
                         LIMIT ?3
~~~

[Text("%archiv%"), Text("%lic%"), Integer(3000)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0L0']
[19, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

resumed:

Conditional CROSS JOIN evaluated: False. No observed join reversal, so the planned conditional experiment was not run.

### archiv lic, codex

full:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1 AND f.text LIKE ?2
                         ORDER BY f.rowid DESC
                         LIMIT ?3
~~~

[Text("%archiv%"), Text("%lic%"), Integer(3000)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0L0']
[19, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

resumed:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1 AND f.text LIKE ?2
                         AND f.rowid < ?4 ORDER BY f.rowid DESC
                         LIMIT ?3
~~~

[Text("%archiv%"), Text("%lic%"), Integer(2925), Integer(55353)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0L0<']
[22, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

Conditional CROSS JOIN evaluated: False. No observed join reversal, so the planned conditional experiment was not run.

### archiv lic, opencode

full:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1 AND f.text LIKE ?2
                         ORDER BY f.rowid DESC
                         LIMIT ?3
~~~

[Text("%archiv%"), Text("%lic%"), Integer(3000)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0L0']
[19, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

resumed:

~~~sql
SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE f.text LIKE ?1 AND f.text LIKE ?2
                         AND f.rowid < ?4 ORDER BY f.rowid DESC
                         LIMIT ?3
~~~

[Text("%archiv%"), Text("%lic%"), Integer(2700), Integer(19047230)]

~~~text
[7, 0, 0, 'SCAN f VIRTUAL TABLE INDEX 192:L0L0<']
[22, 0, 0, 'SEARCH d USING INTEGER PRIMARY KEY (rowid=?)']
~~~

Conditional CROSS JOIN evaluated: False. No observed join reversal, so the planned conditional experiment was not run.

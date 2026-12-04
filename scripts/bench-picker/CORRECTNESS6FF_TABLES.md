# CORRECTNESS6FF detailed results

Exact6ff54a7e14534e10472e6e9978827b7a828c50f7, realfullindices.

## Real-index transaction cancellation regression

Progresscallbackevery1SQLiteoperation, cancelafterfirstrealrow, flagkeptthroughrollback. NoDBmutation.

| provider/trial | realrows beforecancel | cancelledNone | autocommit | nextquery orderedrows | nextquery metadata/snippets | nextquery hits |
|---|---|---|---|---|---|---|
| claude/0 | 1 | True | True | True | True | 0 |
| claude/1 | 1 | True | True | True | True | 0 |
| claude/2 | 1 | True | True | True | True | 0 |
| claude/3 | 1 | True | True | True | True | 0 |
| claude/4 | 1 | True | True | True | True | 0 |
| codex/0 | 1 | True | True | True | True | 2092 |
| codex/1 | 1 | True | True | True | True | 2092 |
| codex/2 | 1 | True | True | True | True | 2092 |
| codex/3 | 1 | True | True | True | True | 2092 |
| codex/4 | 1 | True | True | True | True | 2092 |
| opencode/0 | 1 | True | True | True | True | 112 |
| opencode/1 | 1 | True | True | True | True | 112 |
| opencode/2 | 1 | True | True | True | True | 112 |
| opencode/3 | 1 | True | True | True | True | 112 |
| opencode/4 | 1 | True | True | True | True | 112 |

## Fresh-worker whole-query timing

No earlierquery/prime ineachworker. Smalln2/query. Fullsignatureequalsimmutable79.

| query/trial | first eligible ms | complete ms | error | original79 signature |
|---|---|---|---|---|
| lead/0 | 3.045 | 316.978 | None | True |
| archiv lic/0 | 8.344 | 137.471 | None | True |
| lead/1 | 4.086 | 171.284 | None | True |
| archiv lic/1 | 6.058 | 119.811 | None | True |

## Native rapidprefix/backspace/switch

Each acceptedcomplete receipt, not justlastquery, iscomparedwithindependent3000-rowtruth includingmetadata/snippets. Legitimateemptyedgequeriesremainempty; nofalseemptycompleteaccepted.

| spacing ms | keys | accepted complete | wrong complete | unexpected accepted error | stale rejected | invalid sequences |
|---|---|---|---|---|---|---|
| 0 | 56 | 2 | 0 | 0 | 0 | 0 |
| 1 | 56 | 2 | 0 | 0 | 3 | 0 |
| 60 | 56 | 25 | 0 | 0 | 0 | 0 |
| 90 | 56 | 42 | 0 | 0 | 0 | 0 |
| 120 | 56 | 48 | 0 | 0 | 1 | 0 |

## Deliberate provider failure and recovery

~~~json
[
  {
    "complete": false,
    "error": "History search failed: unable to open database file: /tmp/.tmptRRuFU/index.db: Error code 14: Unable to open the database file",
    "matches": 0,
    "needle": "lead"
  }
]
~~~

Explicit error received: True. Current valid query recovered on sameworker: True.

## Deliberately poisoned retained REAL readonly reader reopen

~~~json
[
  {
    "lead_count": 1,
    "path": "/home/cua/.local/state/agentview/claude-history-search-v2-88ccc742ba945d29.db",
    "reopened_usable": true,
    "was_unusable": true
  },
  {
    "lead_count": 67,
    "path": "/home/cua/.local/state/agentview/codex-history-search-v2-e40aabef3a78e99e.db",
    "reopened_usable": true,
    "was_unusable": true
  },
  {
    "lead_count": 4,
    "path": "/home/cua/.local/state/agentview/history-search-v2-49ae3dbe0efe6393.db",
    "reopened_usable": true,
    "was_unusable": true
  }
]
~~~

## 576 schema/provider/query cross-head signatures

All pass versus original79: True. Exactsets/counts/rank/recency/snippet/fullorder/top10. All queries done, no droppedtimeout.

Within-head legacy/v2 divergence (preexisting, identicalold79):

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
    ],
    "statuses": [
      "done",
      "done"
    ]
  }
]
~~~

## Targeted actualAPP PTY receipt latency

Milliseconds p50/p95/max. Calibration occursaftertimedvisits; everykeyintervalendsatnextkey, so lateranswers cannotrescuemissedkeys. Currentgeneration+answeredneedle required. Shortprefixunder3charsreportedseparately.

| mode | keys | first meaningful | complete | skipped | false complete empty | current incomplete empty | row replacements | selected replacements |
|---|---|---|---|---|---|---|---|---|
| first-new-app:search-only | 2 | 22.00 / 22.90 / 23.00 (n=2) | 339.50 / 425.45 / 435.00 (n=2) | 0 | 0 | 0 | 2 | 1 |
| typing-60:search-only | 13 | 7.00 / 12.00 / 15.00 (n=13) | 93.00 / 233.80 / 260.00 (n=5) | 0 | 0 | 0 | 14 | 6 |
| typing-90:search-only | 13 | 8.00 / 12.80 / 14.00 (n=13) | 72.00 / 152.60 / 167.00 (n=7) | 0 | 0 | 0 | 16 | 5 |
| typing-120:search-only | 13 | 9.00 / 13.40 / 14.00 (n=13) | 77.00 / 182.20 / 221.00 (n=9) | 0 | 0 | 0 | 18 | 7 |
| rapid-switch:search-only | 20 | none / none / none (n=0) | none / none / none (n=0) | 20 | 0 | 0 | 0 | 0 |
| rapid-backspace:search-only | 20 | 5.50 / 16.00 / 16.00 (n=8) | 10.50 / 16.00 / 16.00 (n=4) | 12 | 0 | 0 | 7 | 7 |
| navigation:search-only | 3 | 8.00 / 13.40 / 14.00 (n=3) | 146.00 / 147.80 / 148.00 (n=3) | 0 | 0 | 0 | 4 | 3 |
| stale-seed:search-only | 1 | 13.00 / 13.00 / 13.00 (n=1) | 150.00 / 150.00 / 150.00 (n=1) | 0 | 0 | 0 | 1 | 1 |
| stale-enter:search-only | 2 | 10.00 / 10.00 / 10.00 (n=1) | 10.00 / 10.00 / 10.00 (n=1) | 1 | 0 | 0 | 0 | 0 |

## Navigation and fenced Enter checks

~~~json
[
  {
    "query": "arch",
    "initial": {
      "answered": "arch",
      "complete": false,
      "current": true,
      "current_generation": 390,
      "filter": "arch",
      "generation": 390,
      "notice": null,
      "page": [
        "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
        "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
        "opencode:host:ses_dc8c66ad6ffeAQ5lXvY55oNl4t",
        "opencode:host:ses_dcaeca0f8ffe3r67odoDxGIliK",
        "opencode:host:ses_dcd9d27bcffeh47TNkUSuPEZ07",
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_e1a324629ffeVAQ4W1WEC9k7bI",
        "opencode:host:ses_ddb0645a9ffeA7yNjsrJA6kdBS",
        "opencode:host:ses_dd7f85304ffeBh008Xuft4X89v"
      ],
      "page_start": 0,
      "pending": true,
      "selected": "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
      "stored_answered": "arch",
      "top": [
        "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
        "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
        "opencode:host:ses_dc8c66ad6ffeAQ5lXvY55oNl4t",
        "opencode:host:ses_dcaeca0f8ffe3r67odoDxGIliK",
        "opencode:host:ses_dcd9d27bcffeh47TNkUSuPEZ07",
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_e1a324629ffeVAQ4W1WEC9k7bI",
        "opencode:host:ses_ddb0645a9ffeA7yNjsrJA6kdBS",
        "opencode:host:ses_dd7f85304ffeBh008Xuft4X89v"
      ],
      "t_ms": 1796383944619
    },
    "after": {
      "answered": "arch",
      "complete": true,
      "current": true,
      "current_generation": 390,
      "filter": "arch",
      "generation": 390,
      "notice": null,
      "page": [
        "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
        "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
        "opencode:host:ses_dc8c66ad6ffeAQ5lXvY55oNl4t",
        "opencode:host:ses_dcaeca0f8ffe3r67odoDxGIliK",
        "opencode:host:ses_dcd9d27bcffeh47TNkUSuPEZ07",
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_e1a324629ffeVAQ4W1WEC9k7bI",
        "opencode:host:ses_ddb0645a9ffeA7yNjsrJA6kdBS",
        "opencode:host:ses_dd7f85304ffeBh008Xuft4X89v"
      ],
      "page_start": 0,
      "pending": false,
      "selected": "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
      "stored_answered": "arch",
      "top": [
        "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
        "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
        "opencode:host:ses_dc8c66ad6ffeAQ5lXvY55oNl4t",
        "opencode:host:ses_dcaeca0f8ffe3r67odoDxGIliK",
        "opencode:host:ses_dcd9d27bcffeh47TNkUSuPEZ07",
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_e1a324629ffeVAQ4W1WEC9k7bI",
        "opencode:host:ses_ddb0645a9ffeA7yNjsrJA6kdBS",
        "opencode:host:ses_dd7f85304ffeBh008Xuft4X89v"
      ],
      "t_ms": 1796383944696
    },
    "intended": "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
    "selected_stable": true,
    "enter_correct": true,
    "receipts": [
      {
        "fenced": true,
        "state": {
          "answered": "arch",
          "complete": true,
          "current": true,
          "current_generation": 390,
          "filter": "arch",
          "generation": 390,
          "notice": null,
          "page": [
            "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
            "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
            "opencode:host:ses_dc8c66ad6ffeAQ5lXvY55oNl4t",
            "opencode:host:ses_dcaeca0f8ffe3r67odoDxGIliK",
            "opencode:host:ses_dcd9d27bcffeh47TNkUSuPEZ07",
            "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
            "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
            "opencode:host:ses_e1a324629ffeVAQ4W1WEC9k7bI",
            "opencode:host:ses_ddb0645a9ffeA7yNjsrJA6kdBS",
            "opencode:host:ses_dd7f85304ffeBh008Xuft4X89v"
          ],
          "page_start": 0,
          "pending": false,
          "selected": "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
          "stored_answered": "arch",
          "top": [
            "opencode:host:ses_dc1e8a0e9ffeUEQW6LGNv8NyWc",
            "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
            "opencode:host:ses_dc8c66ad6ffeAQ5lXvY55oNl4t",
            "opencode:host:ses_dcaeca0f8ffe3r67odoDxGIliK",
            "opencode:host:ses_dcd9d27bcffeh47TNkUSuPEZ07",
            "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
            "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
            "opencode:host:ses_e1a324629ffeVAQ4W1WEC9k7bI",
            "opencode:host:ses_ddb0645a9ffeA7yNjsrJA6kdBS",
            "opencode:host:ses_dd7f85304ffeBh008Xuft4X89v"
          ]
        },
        "target": "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H"
      }
    ]
  },
  {
    "query": "lead",
    "initial": {
      "answered": "lead",
      "complete": false,
      "current": true,
      "current_generation": 394,
      "filter": "lead",
      "generation": 394,
      "notice": null,
      "page": [
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
        "opencode:host:ses_e2d969719ffewqblBmP3QAf3hG",
        "opencode:host:ses_e3349be2bffe1fDp7x3WOqlDMB",
        "opencode:host:ses_e3e376af1ffedG8Y28PVc6NN63",
        "opencode:host:ses_e3e1ce2c9ffeer7nRV9EnnMq3b",
        "opencode:host:ses_e3df1c8dcffeEGzh4s2oxXaCGF",
        "opencode:host:ses_e6ce67551ffe1f69NmD8QZRRMC",
        "opencode:host:ses_e6848cb0affeE1ZhWZ5q529dbC"
      ],
      "page_start": 0,
      "pending": true,
      "selected": "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
      "stored_answered": "lead",
      "top": [
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
        "opencode:host:ses_e2d969719ffewqblBmP3QAf3hG",
        "opencode:host:ses_e3349be2bffe1fDp7x3WOqlDMB",
        "opencode:host:ses_e3e376af1ffedG8Y28PVc6NN63",
        "opencode:host:ses_e3e1ce2c9ffeer7nRV9EnnMq3b",
        "opencode:host:ses_e3df1c8dcffeEGzh4s2oxXaCGF",
        "opencode:host:ses_e6ce67551ffe1f69NmD8QZRRMC",
        "opencode:host:ses_e6848cb0affeE1ZhWZ5q529dbC"
      ],
      "t_ms": 1796383944867
    },
    "after": {
      "answered": "lead",
      "complete": true,
      "current": true,
      "current_generation": 394,
      "filter": "lead",
      "generation": 394,
      "notice": null,
      "page": [
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
        "opencode:host:ses_e2d969719ffewqblBmP3QAf3hG",
        "opencode:host:ses_e3349be2bffe1fDp7x3WOqlDMB",
        "opencode:host:ses_e3e376af1ffedG8Y28PVc6NN63",
        "opencode:host:ses_e3e1ce2c9ffeer7nRV9EnnMq3b",
        "opencode:host:ses_e3df1c8dcffeEGzh4s2oxXaCGF",
        "opencode:host:ses_e6ce67551ffe1f69NmD8QZRRMC",
        "opencode:host:ses_e6848cb0affeE1ZhWZ5q529dbC"
      ],
      "page_start": 0,
      "pending": false,
      "selected": "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
      "stored_answered": "lead",
      "top": [
        "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
        "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
        "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
        "opencode:host:ses_e2d969719ffewqblBmP3QAf3hG",
        "opencode:host:ses_e3349be2bffe1fDp7x3WOqlDMB",
        "opencode:host:ses_e3e376af1ffedG8Y28PVc6NN63",
        "opencode:host:ses_e3e1ce2c9ffeer7nRV9EnnMq3b",
        "opencode:host:ses_e3df1c8dcffeEGzh4s2oxXaCGF",
        "opencode:host:ses_e6ce67551ffe1f69NmD8QZRRMC",
        "opencode:host:ses_e6848cb0affeE1ZhWZ5q529dbC"
      ],
      "t_ms": 1796383945008
    },
    "intended": "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
    "selected_stable": true,
    "enter_correct": true,
    "receipts": [
      {
        "fenced": true,
        "state": {
          "answered": "lead",
          "complete": true,
          "current": true,
          "current_generation": 394,
          "filter": "lead",
          "generation": 394,
          "notice": null,
          "page": [
            "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
            "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
            "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
            "opencode:host:ses_e2d969719ffewqblBmP3QAf3hG",
            "opencode:host:ses_e3349be2bffe1fDp7x3WOqlDMB",
            "opencode:host:ses_e3e376af1ffedG8Y28PVc6NN63",
            "opencode:host:ses_e3e1ce2c9ffeer7nRV9EnnMq3b",
            "opencode:host:ses_e3df1c8dcffeEGzh4s2oxXaCGF",
            "opencode:host:ses_e6ce67551ffe1f69NmD8QZRRMC",
            "opencode:host:ses_e6848cb0affeE1ZhWZ5q529dbC"
          ],
          "page_start": 0,
          "pending": false,
          "selected": "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
          "stored_answered": "lead",
          "top": [
            "opencode:host:ses_e033279f3ffecLZM7VFyGHLPJy",
            "opencode:host:ses_dd77290a0ffeTOi8e4ZO8q2RAe",
            "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO",
            "opencode:host:ses_e2d969719ffewqblBmP3QAf3hG",
            "opencode:host:ses_e3349be2bffe1fDp7x3WOqlDMB",
            "opencode:host:ses_e3e376af1ffedG8Y28PVc6NN63",
            "opencode:host:ses_e3e1ce2c9ffeer7nRV9EnnMq3b",
            "opencode:host:ses_e3df1c8dcffeEGzh4s2oxXaCGF",
            "opencode:host:ses_e6ce67551ffe1f69NmD8QZRRMC",
            "opencode:host:ses_e6848cb0affeE1ZhWZ5q529dbC"
          ]
        },
        "target": "opencode:host:ses_dd71f9bdeffe09g9tGydxbqjtO"
      }
    ]
  },
  {
    "query": "archiv lic",
    "initial": {
      "answered": "archiv lic",
      "complete": false,
      "current": true,
      "current_generation": 404,
      "filter": "archiv lic",
      "generation": 404,
      "notice": null,
      "page": [
        "codex:host:01a23fc4-9afb-7f52-bb82-b30591746933",
        "codex:host:01a23fc1-c2ac-7453-b45d-5346b974594d",
        "codex:host:01a23fd4-6547-72a1-b8f9-e934f178a68a",
        "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
        "codex:host:01a23fc2-baa5-7783-a48d-eb214f8a64f5",
        "codex:host:01a23fcf-e93b-71c1-bdc8-35adf99d1432",
        "codex:host:01a23fcc-17f4-76a2-b6ec-803ffe27cc14",
        "codex:host:01a23fcc-d90d-7141-9157-6dc6938eb320",
        "codex:host:01a23fcd-be7c-74c0-b812-ec275177a75e",
        "codex:host:01a23fca-f58b-7dd0-85d0-2222f137db93"
      ],
      "page_start": 0,
      "pending": true,
      "selected": "codex:host:01a23fd4-6547-72a1-b8f9-e934f178a68a",
      "stored_answered": "archiv lic",
      "top": [
        "codex:host:01a23fc4-9afb-7f52-bb82-b30591746933",
        "codex:host:01a23fc1-c2ac-7453-b45d-5346b974594d",
        "codex:host:01a23fd4-6547-72a1-b8f9-e934f178a68a",
        "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
        "codex:host:01a23fc2-baa5-7783-a48d-eb214f8a64f5",
        "codex:host:01a23fcf-e93b-71c1-bdc8-35adf99d1432",
        "codex:host:01a23fcc-17f4-76a2-b6ec-803ffe27cc14",
        "codex:host:01a23fcc-d90d-7141-9157-6dc6938eb320",
        "codex:host:01a23fcd-be7c-74c0-b812-ec275177a75e",
        "codex:host:01a23fca-f58b-7dd0-85d0-2222f137db93"
      ],
      "t_ms": 1796383945183
    },
    "after": {
      "answered": "archiv lic",
      "complete": true,
      "current": true,
      "current_generation": 404,
      "filter": "archiv lic",
      "generation": 404,
      "notice": null,
      "page": [
        "codex:host:01a23fd4-6547-72a1-b8f9-e934f178a68a",
        "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
        "codex:host:01a21ffc-1a44-7c52-863f-baf7e944e93a",
        "codex:host:01a21ed1-171f-7f20-9cdf-cfbfd5867f3a",
        "codex:host:01a21e22-8f25-7602-a8da-af972a620af4",
        "codex:host:01a220a9-78ff-7140-a277-3e1cde6d4fc9",
        "codex:host:01a23f6f-45f3-7142-a16d-e0f066c7a544",
        "codex:host:01a23fae-1e0b-72d1-94ba-5000ae9fa45c",
        "codex:host:01a21f23-0687-74d3-ace5-34dfce746b97",
        "codex:host:01a23f73-2de4-7272-ae78-2affa042beaf"
      ],
      "page_start": 1790,
      "pending": false,
      "selected": "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
      "stored_answered": "archiv lic",
      "top": [
        "opencode:host:ses_dc1040babffeMgRiZ9669GH6Vi",
        "opencode:host:ses_dcc513d4dffeKfwPfiwiJXxyjN",
        "opencode:host:ses_dc227899dffeTr8V4rRU8Mh7sB",
        "opencode:host:ses_dd20096e1ffesBaorHz2VqAFi9",
        "opencode:host:ses_e0a8c1830ffezqtNQ0mySI1TYG",
        "opencode:host:ses_dc3d07077ffes0uiT7PX2p8aeb",
        "opencode:host:ses_dc359065effe6iBoa3OZGDb7Oq",
        "opencode:host:ses_dc3b62c62ffen9LiuVWTGKjz3n",
        "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
        "opencode:host:ses_dd22a0b1effeldJGCrhunedXiA"
      ],
      "t_ms": 1796383945315
    },
    "intended": "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
    "selected_stable": true,
    "enter_correct": true,
    "receipts": [
      {
        "fenced": true,
        "state": {
          "answered": "archiv lic",
          "complete": true,
          "current": true,
          "current_generation": 404,
          "filter": "archiv lic",
          "generation": 404,
          "notice": null,
          "page": [
            "codex:host:01a23fd4-6547-72a1-b8f9-e934f178a68a",
            "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
            "codex:host:01a21ffc-1a44-7c52-863f-baf7e944e93a",
            "codex:host:01a21ed1-171f-7f20-9cdf-cfbfd5867f3a",
            "codex:host:01a21e22-8f25-7602-a8da-af972a620af4",
            "codex:host:01a220a9-78ff-7140-a277-3e1cde6d4fc9",
            "codex:host:01a23f6f-45f3-7142-a16d-e0f066c7a544",
            "codex:host:01a23fae-1e0b-72d1-94ba-5000ae9fa45c",
            "codex:host:01a21f23-0687-74d3-ace5-34dfce746b97",
            "codex:host:01a23f73-2de4-7272-ae78-2affa042beaf"
          ],
          "page_start": 1790,
          "pending": false,
          "selected": "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17",
          "stored_answered": "archiv lic",
          "top": [
            "opencode:host:ses_dc1040babffeMgRiZ9669GH6Vi",
            "opencode:host:ses_dcc513d4dffeKfwPfiwiJXxyjN",
            "opencode:host:ses_dc227899dffeTr8V4rRU8Mh7sB",
            "opencode:host:ses_dd20096e1ffesBaorHz2VqAFi9",
            "opencode:host:ses_e0a8c1830ffezqtNQ0mySI1TYG",
            "opencode:host:ses_dc3d07077ffes0uiT7PX2p8aeb",
            "opencode:host:ses_dc359065effe6iBoa3OZGDb7Oq",
            "opencode:host:ses_dc3b62c62ffen9LiuVWTGKjz3n",
            "opencode:host:ses_de194d2d2ffejKxrKP7eglqn1H",
            "opencode:host:ses_dd22a0b1effeldJGCrhunedXiA"
          ]
        },
        "target": "codex:host:01a23fd1-08be-7da2-bffd-602be7ee0c17"
      }
    ]
  },
  {
    "stale_enter_refused": true,
    "receipts": []
  }
]
~~~

## Actual notices and UI geometry

Failure: None
Actual History search failed notices in structured frames: []
Provider/error log events: []
Popup heights: {'23': 373}
UI busy milliseconds: {'n': 6, 'p50': 10.0, 'p95': 30.199999999999996, 'max': 36.9}
Draw milliseconds: {'n': 398, 'p50': 0.39, 'p95': 1.0644999999999993, 'max': 2.62}
App/harness peak RSS MB: 595.5625/37.484375

Actualopened provider index file descriptors:

~~~text
/home/cua/.local/state/agentview/claude-history-search-v2-88ccc742ba945d29.db
/home/cua/.local/state/agentview/claude-history-search-v2-88ccc742ba945d29.db-shm
/home/cua/.local/state/agentview/claude-history-search-v2-88ccc742ba945d29.db-wal
/home/cua/.local/state/agentview/codex-history-search-v2-e40aabef3a78e99e.db
/home/cua/.local/state/agentview/codex-history-search-v2-e40aabef3a78e99e.db-shm
/home/cua/.local/state/agentview/codex-history-search-v2-e40aabef3a78e99e.db-wal
/home/cua/.local/state/agentview/history-search-v2-49ae3dbe0efe6393.db
/home/cua/.local/state/agentview/history-search-v2-49ae3dbe0efe6393.db-shm
/home/cua/.local/state/agentview/history-search-v2-49ae3dbe0efe6393.db-wal
~~~

# Borrow-only attempt: recursive observer panic (preserved)

The matched190/ef6 observer built successfully, but all8 scheduled cases terminated in an instrumentation panic before publishing their first compact frame. They are NOT production failures or valid latency/recall samples. No query latency is claimed for inputs subsequently echoed into the dead PTY.

Cause confirmed by source and preserved stderr: hidden_rows_per_page calls hidden_filter_searches_text, which calls picker_needle and mutably borrows the search RefCell. The observer had an immutable search borrow. This recursive mutator was missed by the direct-call static audit, despite the cache builders being removed.

Original binaries remain unchanged: base9f9eab36924e5253e54a6f59af81584be07d2f68f3aeaabe691cfc719003f84d;candidatef70f504d5106c1002e142a96bec82419e7f32fa2fb19065564a0c0a58b5a899c. Both production sources remain exact190/ef6. Full index/registry receipt unchanged. Raw timeout records, panic stderr, production perf logs, exit-time panic dumps and compiler failure from the earlier guard typo are preserved under results/app-arcro*,stderr-app-arcro*,perf-app-arcro*,compilefailed-app-arcro*. No favorable-only rerun or deletion.

Correction is in separate app-arcpure source/binary namespaces. Both recursive page calls are removed. The observer uses the exact production constants formula with the already-drawn cached needle. Proof geometry is computed only after cache validation; absent/stale cache is unknown, never complete. Other observer App calls were recursively audited as read-only. UI owner verified the actual final helper bytes SHA256dddbb156dfd2e6fa6f8854c7d1905bb187b46db520af9c532dbe96fcf0a5ce97 and cleared only the parent's corrected SHORT8 scope, not runtime acceptance.

The corrected runner also detects a closed PTY before inventing query timing, tries normal-exit dump on case failure when possible, and preserves stderr/perf/dump evidence even on panic. No production fix, SQL, installation, merge, expanded queries or full matrix was introduced. All old failures remain distinct from the next valid matched proof.

# Intrusive UI observer: invalid for production attribution

This one-build/two-launch exact190 diagnostic violated the operation-boundary-only requirement. It is preserved as an instrumentation failure, NOT a production acceptance regression or evidence that the original64.6ms interval is a PTY bottleneck.

## Measured failure

Opening popup terminal.draw took150.737/137.979ms and150/140ms quantized threadCPU. The adapter intercepted9596primitivewrites/13205bytes on EACH first popup draw, taking two clock/rusage stamps per primitive. These thousands of diagnostic syscalls contaminate both write and draw timings. No fraction of the production draw cost can be recovered from this build without a control.

The buffered boundary records were then serialized with serde_json::to_writer directly to an unbuffered File after EVERY busy envelope. The emission itself reached10.651ms in launch0 and366.575ms/340msCPU in launch1. Even though outside the busy timer, this blocked subsequent input processing. The observer was not low overhead.

First proper-history observer frames238.240/570.874ms and EOF409.240/709.874ms remain in the raw files. They are INVALID for production acceptance comparison. No production regression is claimed. All draw jank and emission outliers are retained, not discarded.

Measured popup-open1.182/.860ms, seed-clone.508/.469ms, ui::render max.445/.474ms, existing JSON observer max.176/.147ms and perf-write.586/.073ms also belong to this intrusive build. They do not identify the old64.6ms cause.

## Provenance and preservation

Source190af1f20dd0326439e01b175e9dcec51e42ff3e plus observer-only patch, binary838e16e04804b9b8be7a0521c3a1a18f26718872e9acdeeb5947805eae5fdcce. NativeAArch64/Rust1.98.1/releaseopt3/debugassertionsfalse. ExactlytwofreshunheldarchivlicAPPlaunches/fullindices, no matrix/SQL/suite/install/merge.6indexsize+mtime receipts unchanged, geometry23rows, no literal No matching capture. Complete frame2204indexed/15315candidates both launches; no new fullmap parity proof.

CLOCK_THREAD_CPUTIME_ID reports1ns but observed positive boundaryCPUstep10ms. Sub10ms CPU is unknown, NOT zero. Summing rounded primitiveCPU timings is invalid. RUSAGE_THREADswitch counters stayed0; that is not evidence of no descheduling.

All source/harness hashes, build logs, raw JSONL, APP frames/screens, external250ms samples, analysis and failure status preserved under results/app-uiops*. Own APP/job/watchdog ended. The remaining codexstubpid3295 had elapsed35335seconds and predates this job; untouched.

## Corrective scope

Moritz authorized one corrected build/two fresh launches. It restores native Stdout, deletes primitive hooks and per-frame diagnostic serialization, stores capped fixed-size Copy records in a preallocated vector, and serializes exactly once through BufWriter after measurement and normal dashboard exit. No source fix or acceptance claim authorized. Old failure remains invalid, not reclassified as a successful diagnostic.

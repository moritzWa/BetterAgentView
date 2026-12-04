# Read-only observer build: storage failure and owned-stage recovery

The UI owner cleared the actual helper bytes (SHA256dddbb156dfd2e6fa6f8854c7d1905bb187b46db520af9c532dbe96fcf0a5ce97). The first pure-observer build reached archive output, then failed with ENOSPC. No APP case started.

The first resource check was wrong. gVisor statvfs/df reports about8EiB free, so the waiter admitted another build that also failed with ENOSPC. Both terminal failures and frozen-data receipts are preserved separately. Host free space was82GiB according to the cleanup owner. Neither figure establishes usable guest storage or the cause of its limit.

Recovery touched only owned duplicate source-stage TAR files. I copied or matched all43 archives to durable host backups under ~/.local/state/agentview-picker-stage-archives. Every backup passed SHA256 and byte-size checks before any guest removal. I then unlinked only the exact verified guest .tar allow-list. The archive byte total was1346037760 (1.254GiB). No directory was recursively deleted.

All extracted source/harness files, raw results, current binaries, search indices and the Space itself remain in place. Every removed archive's bytes still exist in its verified host backup. A dedicated64MiB scratch write plus flush/fsync succeeded after cleanup; the probe file was removed in a finally block. This is an actual write check, not the synthetic statvfs figure. It does not claim a measured2GiB free balance.

A single bounded native waiter watches the verified recovery receipt and resumes the same queued matched190/ef6 builds and authorized SHORT8 automatically. It has a120-minute recovery deadline and a bounded downstream job. No model polling, duplicate watcher, new production variant, SQL or full matrix was added. The failed statvfs waiter already exited and is not still armed.

The documented resize_space tool supports local QEMU VMs only and refuses containers. I did not invoke it or stop/restart this data-holding gVisor Space.

Receipts: results/arcpure-owned-archive-backups.json, arcpure-owned-space-recovery.json, arcpure-owned-recovery-output.txt, arcpure-disk-wait.json. Earlier failures: compilefailed-app-arcpure-build-base.log and diskretryfailed-app-arcpure-build-base.log. Source and observer hashes remain unchanged throughout recovery.

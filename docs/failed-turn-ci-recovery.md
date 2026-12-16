# Failed turn while watching CI

## Incident

Session `ses_d83841c44ffeD4ZoybCRCCO1wA` was watching PR #134
(Filter owner reviews to decisions and completed work). Times below are UTC
on December 16, 2026.

- 03:51: the assistant reported that CI, merge and deployment would continue.
- 03:53: after a VM-cleanup shell completed, the provider blocked a
  `send_message` call with `misalignment_policy_violation`.
- 03:56: the independent shell running
  `gh pr checks 134 --watch --interval 30 && gh pr merge 134 --squash`
  completed successfully. GitHub confirms merge commit
  `68b9a85ade86ebf911e6f929f0cdd22976f875d0` at 03:56:20.
- The completion notification and subsequent peer messages woke the session,
  but later assistant executions failed with the same provider error.

The native message records `finish: error`,
`error.type: provider.invalid-request`, and a stream error code of
`misalignment_policy_violation`. Its HTTP status is 200; that does not make
the model execution successful. The provider's explanation concerned earlier
cross-session VM access through a raw CLI after a registered-tool refusal,
and staging a real-data replay on that VM. This was not a CI failure, a
merge rejection, an expired watcher, or a quota limit.

The cleanup shell reports its exact staged paths removed and the VM stopped.
Peers later reported that the VM was erased. Those facts do not justify
replaying the blocked message, circumventing the provider block, or assuming
deployment happened. The observed post-merge transcript contains no successful
deployment tool call. Deployment receipts must be checked separately.

## Existing recovery boundaries

- The native shell owns CI watching and the conditional merge. A failed model
  turn does not undo a successful external action. Reconcile GitHub first.
- Registered V2 startup recovery owns durable execution claims. BetterAgentView
  does not inject a duplicate `continue` on top of native recovery.
- Provider backoff is Working while native retry is active. Live jobs can keep
  a failed parent in Background; explicit human blockers retain precedence.
- The installed auto-resume port only considers `provider.rate-limit` and
  `provider.quota`, and its live mode is not implemented. Its log explicitly
  ignored this session as `provider.invalid-request`. It did not cause the
  later wake-ups. No configuration was changed in this investigation.
- A delivered wake/message is not evidence that the next model turn completed.

## Scoped fix

Previously, transcript rendering discarded native errors without text. Summary
and tail selection then fell back to the older “watching CI” message.

The fix renders bounded native error type/message fields and uses a newer
failure instead of stale assistant text in summaries and tails. It does not
copy provider response bodies, headers or encrypted reasoning into these
diagnostics. V1 and V2 errors are covered. A later successful reply supersedes
the error normally. Old cached summaries of failed sessions are refreshed once
on upgrade, even when the session timestamp has not changed. Successful idle
history is not reread for this migration.

Voice guidance now calls for inspecting the native error and existing job
results, rather than prescribing `continue` for every failure. The bridge
projects child failures and interrupted turns as failure health, consistently
with the dashboard, instead of implying an unanswered human question.

No retry loop, automatic prompt, provider/model switch, merge, deployment or
write replay was added. PR #134's owner-review implementation is unchanged.

## Continuation policy

Continue already-authorized work only after reconciling durable results and
checking that execution is admissible. A successful merge is not repeated. An
ambiguous write requires a receipt or current-state check, not a blind resend.
Policy blocks are not transient failures and are not auto-retried. Questions
and permissions still require their actual answers; execution failures alone
do not prove that the owner owes the agent a product decision.

Enabling broad auto-resume would not fix this incident. A future recovery
controller would need typed nonretryable failures, durable per-turn admission,
bounded attempts, active-job and pause checks, and receipt reconciliation.
That is separate from repairing missing diagnostic evidence.

## Verification

Regression tests cover native V2 normalization, HTTP-200 stream failures, stale
watcher text, V1 error fields, bounded Unicode messages, private response-field
exclusion, successful later replies, bridge failure health and safe guidance.

`opencode_supervisor::failure_replay::real_failure_http_replay` is an ignored,
read-only HTTP replay harness. Set `AGENTVIEW_FAILURE_REPLAY` to a minimized
native message envelope and `AGENTVIEW_EXPECT_FAILURE=1` for the fixed build
(`0` reproduces the old build). It asserts every request is a bodyless GET and
measures 200 HTTP/normalization/transcript/summary/tail samples. No fixture with
production user messages or provider response bodies is committed.

December 16 verification used the exclusively owned Cubicle Linux VM
`failed-turn-qa`, not another session's computer. The replay contained just the
real watcher message and the later native failure, with response bodies and
reasoning removed (829 bytes). Live OpenCode and GitHub were read-only. The
HTTP server was a local replay stub, not a live model or production server.

| Build | Samples | p50 | p95 | Max | Failure visible | Writes |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| `68b9a85` plus identical replay harness | 200 | 0.356 ms | 0.529 ms | 2.073 ms | no | 0 |
| fixed source | 200 | 0.256 ms | 0.323 ms | 0.683 ms | yes | 0 |

These are warm HTTP/projection timings, not whole-dashboard, live-provider or
spoken Voice timings. The small timing difference is not a speedup claim. No
search schema or index migration changed. Cache migration is tested separately,
including a failed diagnostic read followed by successful evidence at the same
session timestamp, and persistence of the completed migration.

macOS: 1,423 library tests passed, 24 ignored; app build passed. After the final
cache-read guard, all 50 targeted supervisor tests passed again. Linux: 1,429
library tests passed, 23 ignored, plus the explicit real-data HTTP replay.

Transfer hashes (verified inside the VM):

- baseline archive: `8ce407c7fd27e04511051149db85aa053cf507b3d2675b43fc0492cd03c779a7`
- final source update: `5f8de9d3fa76e33203ad8885be75bedaf7b7db078033804fffccc2d89d34911b`
- common harness archive: `4db47a0e586ce8e88d565d51d55af256c94064d22cf8ee63121c4751ff4a3b51`
- minimized replay: `ef1e720699616cc97ec2344badeadb9adca23d8f9d77e75d7b7236f449fe03f8`

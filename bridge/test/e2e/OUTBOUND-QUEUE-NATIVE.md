# Outbound queue: real connector and OpenCode

Follows [HIDDEN-SEND.md](HIDDEN-SEND.md): same disposable arm64 Ubuntu Cua Space, same PostgreSQL and loopback TLS setup, same Space-only Keychain substitution (never commit it). The last step differs:

~~~sh
export BAV=/tmp/bav/target/debug/bav
cd /tmp/bav/bridge && node test/e2e/outbound-queue-local.mjs
~~~

The script retracts one queued message and edits another through the Worker MCP tools. The real connector then delivers to a real OpenCode server. It checks that native history holds exactly one input with the replacement text and none for the retracted or original text. A message accepted by OpenCode refuses cancel and edit. A message the connector already leased also refuses both, and the real connector still delivers it once its lease expires. The run takes about two minutes because of that lease timeout. A last step sends an instruction that starts a slow multi-step turn (`vm_environment.py`, trigger text `QA-SLOW`) and a correction while that turn runs. It requires the correction to enter the running turn and be visible to the agent before its first reply. With `"delivery":"queue"` in the connector it fails. It does not cover macOS Keychain, the deployed Worker, or ChatGPT.

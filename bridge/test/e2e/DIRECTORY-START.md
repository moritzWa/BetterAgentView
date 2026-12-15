# Native directory start regression

Use a disposable Linux Space with the loopback PostgreSQL, TLS, native OpenCode
and Space-only Keychain substitution from [HIDDEN-SEND.md](HIDDEN-SEND.md).
Never use an owner credential or production source for these mutations.

In that throwaway checkout only, copy `bridge/test/e2e/start-probe.rs` to
`src/bin/start-probe.rs`. Build `bav` and `start-probe`. The probe exercises the
actual connector entry point without running its idle loop.

Run the shared isolated Worker fixture with these environment variables:

```sh
export BAV=/tmp/bav/target/debug/bav
export BAV_START_PROBE=/tmp/bav/target/debug/start-probe
export BAV_DIRECTORY_TEST=1
export OUTBOUND_QUEUE_TEST_DATABASE_URL=postgres://cua:ephemeral@127.0.0.1/outbound_queue_e2e
node bridge/test/e2e/outbound-queue-local.mjs
```

The test calls the real MCP handlers, queues each start twice, runs the actual
native connector, and verifies the canonical directory and exactly one prompt
in real OpenCode history. It covers tilde plus casing, absolute-path casing,
spoken names, space/hyphen aliases, exact case preference, ambiguous basenames,
case-only directory collisions, nonexistent directories, traversal and secrets.
It also checks discovery returns Understand without session previews. Home-relative
`code/understand` and `Code/understand` are anchored to the owner's home, not
the process CWD. The requested bare name, tilde path and exact absolute path
must reach the same canonical native directory.

The deployed cloud-only shape regression is part of `tool-contracts.mjs`. Run
`DIRECTORY_BASELINE=1 node bridge/test/e2e/tool-contracts.mjs` against the old
Worker to reproduce relative-path rejection. Without that flag the same
isolated-source fixture requires all five forms to save and tests the new
off-list project catalog. It cancels starts before admission, never selects the
owner's primary source, and removes its temporary grants and rows. This proves
cloud acceptance only; the native fixture above proves canonical creation and
exact-once prompts.

Deploy the Worker before the connector. On Worker rollback the new connector
retries without the catalog, preserving owner review; against an even older
Worker it can also drop owner review. Old connectors on the new Worker report
partial snapshot-only discovery, rather than promising hidden-project coverage.

The model and Durable Object storage are deterministic local fixtures. Native
OpenCode, connector checks, journals, grants and SQL queue transactions are real.
This does not test ChatGPT's spoken output or macOS Keychain.

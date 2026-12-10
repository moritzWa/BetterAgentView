# Hidden-session remote send

Run this in a **new disposable arm64 Ubuntu Cua Space**, with a copy of the candidate source at `/tmp/bav`. Do not run setup in a developer checkout. Everything, including PostgreSQL, OpenCode, its model, and the Worker, runs inside that Space. No cloud account, paid provider, pairing, or owner data is needed.

1. In the Space, install dependencies and create an empty loopback database and a short-lived TLS certificate:

~~~sh
set -eu
umask 077
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y postgresql python3-pyte openssl build-essential
sudo pg_ctlcluster 16 main start || pg_isready
a=$(id -un)
sudo -u postgres createuser -s "$a"
sudo -u postgres psql -c "ALTER ROLE \"$a\" WITH PASSWORD 'ephemeral'"
createdb outbound_queue_e2e
export OUTBOUND_QUEUE_TEST_DATABASE_URL="postgres://$a:ephemeral@127.0.0.1/outbound_queue_e2e"
openssl req -x509 -nodes -newkey rsa:2048 -keyout /tmp/key.pem -out /tmp/cert.pem   -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 -days 1
mkdir -p /tmp/native
(cd /tmp/native && npm pack --silent @opencode/cli-linux-arm64@2.4.1 | xargs tar xzf)
(cd /tmp/bav/bridge && npm ci --ignore-scripts --no-audit)
touch /tmp/bav-hidden-e2e-disposable-space
~~~

2. The shipping connector reads credentials only through macOS Keychain. In the throwaway Space checkout, substitute just that lookup with the fixture writer's token. The replacement asserts the loopback endpoint. The send, admission, journal, ACK, and visibility code stay unchanged. **Never commit this substitution.**

~~~sh
cd /tmp/bav
python3 - <<'PY'
from pathlib import Path
p = Path('src/bridge/mod.rs')
s = p.read_text()
a = s.index('    crate::usage::read_bridge_credential(')
b = s.index(chr(10) + '}', a)
p.write_text(s[:a] + '''    assert_eq!(config.endpoint, "https://127.0.0.1:31844");
    Ok(std::fs::read_to_string("/tmp/qa-connector.token")?)''' + s[b:])
PY
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked --bin bav
export BAV=/tmp/bav/target/debug/bav
node bridge/test/e2e/hidden-send-local.mjs
~~~

The test creates two real OpenCode sessions and uses the deterministic HTTP model in `vm_environment.py`. It checks the same live 160×38 terminal before hide, after hide, and after native admission. The control row must remain visible. It resolves the hidden session by its exact title, sends through the Worker MCP endpoint, then retries the same operation. A pass requires the original message ID, no second lease and exactly one user input in native SQLite. The Worker uses real PostgreSQL and a process-local Durable Object store. This test does not cover macOS Keychain or the deployed Worker.

For a negative control, build the same credential substitution against the previous native source and use that binary with the candidate Worker. With the old connector the input can be accepted while the target remains hidden. Delete the disposable Space after testing.

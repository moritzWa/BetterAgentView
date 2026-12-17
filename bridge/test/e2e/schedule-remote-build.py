"""Build the remote fixture only in the owned Linux scheduling Space.

Run under heavy-job; native source is restored in finally. This never mutates
the host checkout or embeds a credential into the executable.
"""
import hashlib, os, pathlib, shutil, subprocess, sys

root = pathlib.Path("/tmp/bav")
assert sys.platform == "linux"
assert pathlib.Path("/tmp/bav-hidden-e2e-disposable-space").is_file()
source = root / "src/bridge/mod.rs"
original = source.read_text()
begin = original.index("    crate::usage::read_bridge_credential(")
end = original.index("\n}", begin)
replacement = """    let value: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string("/tmp/schedule-remote-credentials.json")?)?;
    anyhow::ensure!(config.endpoint == "https://agentvoice-private.moritzw.workers.dev");
    anyhow::ensure!(value["endpoint"].as_str() == Some(config.endpoint.as_str()));
    anyhow::ensure!(config.device_id.starts_with("schedule_e2e_"));
    anyhow::ensure!(value["device_id"].as_str() == Some(config.device_id.as_str()));
    anyhow::ensure!(value["database_epoch"].as_str() == Some(config.database_epoch.as_str()));
    anyhow::ensure!(value["primary_source"]["device_id"].as_str() != Some(config.device_id.as_str()));
    Ok(value["writer_token"].as_str().context("fixture credential missing")?.to_owned())"""
try:
    source.write_text(original[:begin] + replacement + original[end:])
    subprocess.run(["cargo", "build", "--locked", "--bin", "bav"], cwd=root,
        env={**os.environ, "CARGO_BUILD_JOBS": "2", "CARGO_PROFILE_DEV_DEBUG": "0"}, check=True)
    shutil.copyfile(root / "target/debug/bav", "/tmp/bav-remote-fixture")
    pathlib.Path("/tmp/bav-remote-fixture").chmod(0o700)
    print("REMOTE_FIXTURE_SHA256", hashlib.sha256(pathlib.Path("/tmp/bav-remote-fixture").read_bytes()).hexdigest())
finally:
    source.write_text(original)
    print("RESTORED_NATIVE_SOURCE_SHA256", hashlib.sha256(source.read_bytes()).hexdigest())
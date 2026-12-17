"""Linux-only fixture build. Never run against a host checkout.
Uses credentials from a stage-owned JSON file, never embedded in binaries.
"""
import os,pathlib,subprocess,sys
root=pathlib.Path(os.environ['STARTQA_STAGE']).resolve()
assert sys.platform=='linux' and root.name.startswith('startqa-')
source=root/'src/bridge/mod.rs'
original=source.read_text()
begin=original.index('    crate::usage::read_bridge_credential(',original.index('fn token('))
end=original.index('\n}',begin)
replacement='''    let value: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::env::var("STARTQA_CREDENTIALS")?)?)?;
    anyhow::ensure!(config.endpoint == value["endpoint"].as_str().unwrap());
    anyhow::ensure!(config.device_id == value["device_id"].as_str().unwrap());
    anyhow::ensure!(config.database_epoch == value["database_epoch"].as_str().unwrap());
    anyhow::ensure!(config.device_id.starts_with("startqa_"));
    Ok(value["writer_token"].as_str().context("fixture credential missing")?.to_owned())'''
probe=root/'src/bin/startqa-probe.rs'
assert not probe.exists()
probe.write_text('''fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir=std::path::Path::new(&args[2]);
    assert!(std::env::var("STARTQA_STAGE").unwrap().contains("startqa-"));
    match args[1].as_str() {
        "start" => { agentview::bridge::start_once(dir).unwrap(); },
        _ => panic!("unknown probe"),
    }
}
''')
try:
    source.write_text(original[:begin]+replacement+original[end:])
    subprocess.run(['cargo','build','--locked','--bin','bav','--bin','startqa-probe'],cwd=root,
        env={**os.environ,'CARGO_BUILD_JOBS':'2','CARGO_PROFILE_DEV_DEBUG':'0'},check=True)
finally:
    source.write_text(original)
    probe.unlink()

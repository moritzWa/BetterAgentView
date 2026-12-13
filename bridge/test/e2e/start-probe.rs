// Copy to src/bin/start-probe.rs in the disposable Space checkout only.
fn main() {
    assert!(std::path::Path::new("/tmp/bav-hidden-e2e-disposable-space").exists());
    let directory = std::env::args().nth(1).expect("bridge fixture directory");
    agentview::bridge::start_once(std::path::Path::new(&directory)).unwrap();
}

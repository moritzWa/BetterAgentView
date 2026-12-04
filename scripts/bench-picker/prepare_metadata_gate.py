"""Own observer only: hold fresh provider worker, never input or cached worker."""
import pathlib
for root,candidate in [(pathlib.Path('/Users/m/Code/agentview-app-metadata-base'),False),(pathlib.Path('/Users/m/Code/agentview-app-metadata'),True)]:
 p=root/'src/terminal.rs';s=p.read_text();needle='            let (sessions, errors) = fresh();' if candidate else '                        let (sessions, mut errors) = control.restorable_sessions();'
 assert s.count(needle)==1
 gate='''
            if let Some(gate) = std::env::var_os("AGENTVIEW_BENCH_FRESH_GATE") {
                let gate = std::path::PathBuf::from(gate);
                let began = Instant::now();
                let _ = std::fs::write(gate.with_extension("entered"), b"entered");
                crate::perf!("bench-fresh-gate", "entered");
                while !gate.with_extension("release").exists() && began.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                crate::perf!("bench-fresh-gate", "released timeout={} held={:?}", !gate.with_extension("release").exists(), began.elapsed());
            }
'''
 s=s.replace(needle,gate+'\n'+needle,1)
 if not candidate:
  s=s.replace(gate,'            crate::perf!("picker-inventory-fresh-start", "baseline");\n'+gate,1)
  s=s.replace(needle,needle+'\n                        crate::perf!("picker-inventory-fresh-done", "baseline rows={} errors={}", sessions.len(), errors.len());',1)
 p.write_text(s)
 print(root,'fresh-only gate inserted')

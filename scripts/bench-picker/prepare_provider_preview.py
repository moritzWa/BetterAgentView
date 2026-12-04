"""Create local scratch overlays from exact ef6/9d6 and the proven pure harness."""
import pathlib
import subprocess

D = pathlib.Path(__file__).parent
ROOT = D.parents[1]
BASE = 'ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7'
CANDIDATE = '9d6d43f312fc00506992f6ed21633c66195ec9a6'
FILES = ['app.rs','terminal.rs','adapters/opencode.rs','lib.rs','main.rs','bench_arc.rs','history_index.rs','picker_search.rs']
PREVIEW_GATE = r'''
// Benchmark-only, enabled only for one held case. Gate the verifying visitor
// after it has sent its preview, not the coordinator which publishes it.
fn bench_hold_provider_preview(index: &HistoryIndex, needle: &str, answer: &IndexAnswer) -> Option<std::path::PathBuf> {
    if needle != "archiv lic" || !index.path().file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("codex-")) {
        return None;
    }
    let gate = std::path::PathBuf::from(std::env::var_os("AGENTVIEW_BENCH_PROVIDER_PREVIEW_GATE")?);
    if gate.with_extension("entered").exists() { return None; }
    let (id, _) = answer.matches.iter().next()?;
    let _ = BENCH_HELD_PREVIEW.set(id.clone());
    Some(gate)
}
pub(crate) static BENCH_HELD_PREVIEW: std::sync::OnceLock<String> = std::sync::OnceLock::new();
fn bench_wait_preview(gate: &std::path::Path, stale: &dyn Fn() -> bool) {
    let start = Instant::now();
    let id = BENCH_HELD_PREVIEW.get().expect("preview ID was captured");
    std::fs::write(gate.with_extension("entered"), id).expect("held preview receipt");
    while !gate.with_extension("release").exists() && !stale() && start.elapsed()<Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(2));
    }
    let released = gate.with_extension("release").exists();
    std::fs::write(gate.with_extension("left"), if released {"released"} else {"cancelled or timed out"}).unwrap();
}
'''


def exact(commit, file):
    return subprocess.check_output(['git','show',f'{commit}:src/{file}'], cwd=ROOT).decode()


def once(s, old, new):
    assert s.count(old)==1, old
    return s.replace(old,new,1)


def main():
    pure = pathlib.Path('/Users/m/Code/agentview-app-arcpure-candidate')
    assert subprocess.check_output(['git','rev-parse','HEAD'],cwd=pure,text=True).strip()==BASE
    for arm, commit in [('base',BASE),('candidate',CANDIDATE)]:
        dest = pathlib.Path('/Users/m/Code/agentview-app-preview-'+arm)
        subprocess.check_call(['git','worktree','add','--detach',str(dest),commit],cwd=ROOT)
        for name in FILES:
            if name in ('history_index.rs','picker_search.rs'):
                s = exact(commit,name)
            else:
                s = (pure/'src'/name).read_text()
            if name=='history_index.rs':
                sig = '    pub fn refresh(&self, cancelled: Arc<AtomicBool>) -> Result<bool> {'
                s = once(s,sig,sig+'\n        if std::env::var_os("AGENTVIEW_BENCH_NO_REFRESH").is_some(){return Ok(false);}')
            if name=='picker_search.rs':
                if arm=='candidate':
                    sig = '                    let mut preview = |answer| {\n                        let _ = tx.send((position, ProviderEvent::Preview(answer)));\n                    };'
                    s = once(s,sig,'''                    let mut preview = |answer| {
                        let gate = bench_hold_provider_preview(index, &request.needle, &answer);
                        let _ = tx.send((position, ProviderEvent::Preview(answer)));
                        if let Some(gate) = gate { bench_wait_preview(&gate, &stale); }
                    };''')+PREVIEW_GATE
                else:
                    s += '\npub(crate) static BENCH_HELD_PREVIEW: std::sync::OnceLock<String> = std::sync::OnceLock::new();\n'
            if name=='app.rs':
                s = once(s,'let flags=u64::from(current)', '''let held_preview_present=crate::picker_search::BENCH_HELD_PREVIEW.get().is_some_and(|id|same.is_some_and(|(_,m)|m.contains_key(id)) && choices.is_some_and(|c|self.catalog_positions.get(id).is_some_and(|(open,n)|c.order.contains(&(if *open{*n}else{self.open_candidates.len()+*n})))));
        let flags=(u64::from(held_preview_present)<<13)|u64::from(current)''')
                s = once(s, 'match kind {1=>self.bench_first_current_history_position(),', '''match kind {1=>self.bench_first_current_history_position(),5=>crate::picker_search::BENCH_HELD_PREVIEW.get().and_then(|id|{let cache=self.choices_cache.borrow();let c=cache.as_ref().filter(|c|self.bench_arc_cache_valid(c) && c.key.needle==self.hidden_filter)?;c.order.iter().position(|&p|p<self.open_candidates.len()+self.hidden_candidates.len()&&self.candidate_at(p).id==*id)}),''')
            (dest/'src'/name).write_text(s)


if __name__=='__main__': main()

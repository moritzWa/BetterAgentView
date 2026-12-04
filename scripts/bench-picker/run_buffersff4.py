import os,subprocess,json,pathlib
R=pathlib.Path('/home/cua/bench/results')
def run(variant,test,suffix,ignore=False):
 label='buffersff4-'+variant+suffix;env=dict(os.environ,BUFFERS_LABEL=label,FOCUS041_PROJECTED='1',AGENTVIEW_PERF_LOG='/home/cua/bench/perf-'+label+'.log');args=['/home/cua/bin-buffersff4/'+variant+'-tests',test,'--nocapture','--test-threads=1']+(['--ignored'] if ignore else []);print('BEGIN',label,test,flush=True)
 p=subprocess.run(args,env=env,text=True,capture_output=True,timeout=600);(R/(label+'-'+test+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
for variant in ['old','new']:run(variant,'buffersff4_real_worker','',True)
for variant in ['new','old']:run(variant,'buffersff4_projected','-projected',True)
for variant in ['old','new']:run(variant,'buffersff4_real_interrupt_rollback','',True)
for variant in ['old','new']:run(variant,'buffersff4_recall','',True)
for test in ['interrupted_fetch_releases_read_snapshot_before_the_next_request','interrupt_registry_stays_bounded_across_cancel_discard_and_replacement','deep_stream_reuses_buffers_and_preserves_all_rows_and_snippets','bounded_streaming_prefix_keeps_exact_resume_token_and_generation_safety']:run('new',test,'-regression-'+test)

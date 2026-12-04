import os,subprocess,json,pathlib
R=pathlib.Path('/home/cua/bench/results');binary='/home/cua/bin-correctness6ff/agentview-tests'
def test(name,label,ignored=False):
 env=dict(os.environ,CORRECTNESS6FF_LABEL='correctness6ff',AGENTVIEW_PERF_LOG='/home/cua/bench/perf-'+label+'.log')
 args=[binary,name,'--nocapture','--test-threads=1']+(['--ignored'] if ignored else [])
 print('BEGIN',label,flush=True);p=subprocess.run(args,env=env,text=True,capture_output=True,timeout=480);(R/(label+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
for repeat in range(5):test('interrupted_fetch_releases_read_snapshot_before_the_next_request','correctness6ff-rollback-unit-'+str(repeat))
for name in ['an_unfinished_read_transaction_is_reopened_before_the_next_provider_request','provider_query_start_interrupt_propagates_instead_of_completing_empty','failed_provider_open_is_retried_then_reported_without_false_completion','provider_failure_keeps_previous_rows_and_displays_the_error']:
 test(name,'correctness6ff-'+name)
for name,label in [('correctness6ff_real_interrupt_rollback','correctness6ff-real-interrupt'),('correctness6ff_real_worker','correctness6ff-worker'),('correctness6ff_recall','correctness6ff-recall')]:test(name,label,True)
print('BEGIN actualAPP PTY targeted stream/navigation',flush=True)
p=subprocess.run(['python3','/home/cua/bench-picker4/correctness6ff_pty.py','--binary','/home/cua/bin-correctness6ff/agentview'],text=True,capture_output=True,timeout=360);(R/'correctness6ff-pty.log').write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
raise SystemExit(p.returncode)

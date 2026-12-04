import subprocess,os,pathlib,time,selectors,json
R=pathlib.Path('/home/cua/bench/results');procs={};logs={};receipts=[]
def launch(v):
 env=dict(os.environ,STEPCPU_LABEL=v,AGENTVIEW_PERF_LOG=str(R/('perf-stepcpu-'+v+'.log')));p=subprocess.Popen(['/home/cua/bin-stepcpu/'+v+'-tests','stepcpu_real_lead','--ignored','--nocapture','--test-threads=1'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,bufsize=0,env=env);procs[v]=p;logs[v]=[]
def step(v,phase):
 if v not in procs:launch(v)
 p=procs[v];p.stdin.write((phase+'\n').encode());p.stdin.flush();deadline=time.monotonic()+45;s=selectors.DefaultSelector();s.register(p.stdout,selectors.EVENT_READ)
 while time.monotonic()<deadline:
  if not s.select(min(1,max(0,deadline-time.monotonic()))):
   if p.poll() is not None:raise RuntimeError((v,'exited',p.returncode))
   continue
  line=os.read(p.stdout.fileno(),65536).decode(errors='replace')
  if not line:raise RuntimeError((v,'EOF',p.poll()))
  logs[v].append(line);(R/('stepcpu-'+v+'.log')).write_text(''.join(logs[v]));print(v,line.rstrip(),flush=True)
  if 'STEPCPU_READY '+phase in line:receipts.append(dict(variant=v,phase=phase,done_wall=time.time()));return
 raise TimeoutError((v,phase))
try:
 for phase in ['fresh-trace','repeat-trace','repeat-off']:
  for v in ['old','new']:step(v,phase)
 for v,p in procs.items():
  tail=p.communicate(timeout=15)[0];logs[v].append(tail.decode(errors='replace'));(R/('stepcpu-'+v+'.log')).write_text(''.join(logs[v]));assert p.returncode==0,(v,p.returncode,tail)
 (R/'stepcpu-run-order.json').write_text(json.dumps(receipts,indent=2))
finally:
 for p in procs.values():
  if p.poll() is None:p.kill();p.wait()

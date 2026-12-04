import pathlib,subprocess,tarfile,json,hashlib
h=pathlib.Path('/home/cua/app-prio-stage/harness');R=pathlib.Path('/home/cua/bench/results')
def frozen():
 out={str(p):dict(size=p.stat().st_size,mtime_ns=p.stat().st_mtime_ns)for p in pathlib.Path('/home/cua/.local/state/agentview').glob('*history-search*.db')};p=pathlib.Path('/home/cua/.local/state/agentview/hidden-sessions.json');out[str(p)]=dict(size=p.stat().st_size,mtime_ns=p.stat().st_mtime_ns,sha256=hashlib.sha256(p.read_bytes()).hexdigest());return out
receipt=dict(before=frozen(),scope='exact ef6/ef6 priority four only, native terminal, no primitive I/O observer, same full indices')
try:
 for arm in ['base','global']:subprocess.check_call(['python3',str(h/'build_app_prio.py'),arm],timeout=420)
 subprocess.check_call(['python3',str(h/'app_prio.py')],timeout=300)
finally:
 receipt['after']=frozen();receipt['unchanged']=receipt['before']==receipt['after'];(R/'app-prio-frozen-receipt.json').write_text(json.dumps(receipt,indent=2))
 with tarfile.open('/home/cua/app-prio-evidence.tar','w')as t:
  for pattern in ['app-prio*','perf-app-prio*','stderr-app-prio*']:
   for p in sorted(R.glob(pattern)):
    if p.is_file():t.add(p,arcname=p.name)
 assert receipt['unchanged'],'frozen data changed'

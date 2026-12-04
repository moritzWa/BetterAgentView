"""Back up exact owned source-stage TARs, verify both ends, reclaim only those copies.
Never touches a DB, binary, extracted source, raw result, Space or other owner's path.
"""
import pathlib,json,hashlib,shutil,subprocess,time
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');inventory=json.load(open(tmp/'arcpure-owned-archive-inventory.json'));backup=pathlib.Path.home()/'.local/state/agentview-picker-stage-archives';backup.mkdir(parents=True,exist_ok=True)
for row in inventory['files']:
 p=pathlib.PurePosixPath(row['path']);assert str(p).startswith('/home/cua/app-')and p.suffix=='.tar';dest=backup/pathlib.Path(*p.parts[3:]);dest.parent.mkdir(parents=True,exist_ok=True)
 if dest.exists():assert hashlib.sha256(dest.read_bytes()).hexdigest()==row['sha256']
 else:
  cached=tmp/p.name
  if cached.exists()and hashlib.sha256(cached.read_bytes()).hexdigest()==row['sha256']:shutil.copy2(cached,dest)
  else:subprocess.check_call(['cua','sandbox','cp','bench-picker2:'+str(p),str(dest)],timeout=90)
 assert dest.stat().st_size==row['bytes']and hashlib.sha256(dest.read_bytes()).hexdigest()==row['sha256'];row['verified_host_backup']=str(dest)
receipt=dict(verified_owned_archives_backed_up=True,files=inventory['files'],freed_guest_bytes=0,real_write_probe_ok=False,backup_root=str(backup));(D/'results/arcpure-owned-archive-backups.json').write_text(json.dumps(receipt,indent=2))
# Pass an exact allow-list, never a recursive delete or glob deletion.
code='''import pathlib,json,hashlib,os
rows=json.loads(PAYLOAD)
freed=0
for r in rows:
 p=pathlib.Path(r['path']);assert str(p).startswith('/home/cua/app-')and p.suffix=='.tar'
 assert p.stat().st_size==r['bytes']and hashlib.sha256(p.read_bytes()).hexdigest()==r['sha256']
 p.unlink();freed+=r['bytes']
probe=pathlib.Path('/home/cua/.arcpure-owned-disk-health-probe')
try:
 with probe.open('xb')as f:
  block=os.urandom(1024*1024)
  for _ in range(64):f.write(block)
  f.flush();os.fsync(f.fileno())
 ok=probe.stat().st_size==64*1024**2
finally:probe.unlink(missing_ok=True)
print(json.dumps(dict(freed_guest_bytes=freed,real_write_probe_ok=ok)))
'''.replace('PAYLOAD',repr(json.dumps(inventory['files'])))
p=subprocess.run(['cua','sandbox','exec','bench-picker2','--','python3 - <<\'PY\'\n'+code+'\nPY'],capture_output=True,text=True,timeout=120);(D/'results/arcpure-owned-recovery-output.txt').write_text(p.stdout+p.stderr)
if p.returncode:raise RuntimeError('Owned recovery/probe failed, backups remain: '+p.stdout+p.stderr)
result=json.loads(p.stdout.strip().splitlines()[-1]);receipt.update(result,finished_ms=time.time_ns()/1e6);assert receipt['freed_guest_bytes']>=1024**3 and receipt['real_write_probe_ok'];(D/'results/arcpure-owned-space-recovery.json').write_text(json.dumps(receipt,indent=2));print(json.dumps({k:v for k,v in receipt.items()if k!='files'},indent=2))

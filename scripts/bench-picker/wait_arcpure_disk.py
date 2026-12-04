"""One finite resource waiter, then the already authorized matched job. No progress wakeups."""
import pathlib,subprocess,time,json,sys
D=pathlib.Path(__file__).parent;deadline=time.monotonic()+7200;receipt=dict(status='waiting-space-disk',minimum_free_bytes=2*1024**3,started_ms=time.time_ns()/1e6)
p=D/'results/arcpure-disk-wait.json';p.write_text(json.dumps(receipt,indent=2))
while time.monotonic()<deadline:
 r=subprocess.run(['cua','sandbox','exec','bench-picker2','--',"python3 -c 'import os;v=os.statvfs(\"/home/cua\");print(v.f_bavail*v.f_frsize)'"],capture_output=True,text=True,timeout=40)
 if r.returncode:raise RuntimeError('Space disk health check failed: '+r.stdout+r.stderr)
 free=int(r.stdout.strip().splitlines()[-1])
 if free>=receipt['minimum_free_bytes']:
  receipt.update(status='resumed',free_bytes=free,resumed_ms=time.time_ns()/1e6);p.write_text(json.dumps(receipt,indent=2))
  cmd=['python3',str(pathlib.Path.home()/'.claude/scripts/heavy-job.py'),'--wait','--','cua','sandbox','exec','--timeout','0','bench-picker2','--','python3 ~/bench-picker4/guarded4.py app-arcpure-resource-resumed-job python3 /home/cua/app-arcpure-stage/harness/job_app_arcpure.py']
  result=subprocess.run(cmd,timeout=2400);receipt.update(status='done'if result.returncode==0 else'failed',exit_code=result.returncode,ended_ms=time.time_ns()/1e6);p.write_text(json.dumps(receipt,indent=2));sys.exit(result.returncode)
 time.sleep(60)
receipt.update(status='timeout',ended_ms=time.time_ns()/1e6);p.write_text(json.dumps(receipt,indent=2));raise TimeoutError('Space disk stayed below2GiB for120minutes; no APP launched by waiter')

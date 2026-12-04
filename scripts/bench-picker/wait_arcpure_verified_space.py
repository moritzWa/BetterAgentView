"""One bounded waiter for verified owned-artifact cleanup, then the authorized job.
Guest statvfs is unusable (8EiB). Never admit from that synthetic counter.
"""
import pathlib,time,json,subprocess,sys
D=pathlib.Path(__file__).parent;p=D/'results/arcpure-owned-space-recovery.json';deadline=time.monotonic()+7200
while time.monotonic()<deadline:
 try:v=json.load(open(p))
 except(FileNotFoundError,json.JSONDecodeError):v={}
 if v.get('verified_owned_archives_backed_up')and v.get('freed_guest_bytes',0)>=1024**3 and v.get('real_write_probe_ok'):
  cmd=['python3',str(pathlib.Path.home()/'.claude/scripts/heavy-job.py'),'--wait','--','cua','sandbox','exec','--timeout','0','bench-picker2','--','python3 ~/bench-picker4/guarded4.py app-arcpure-verified-recovery-job python3 /home/cua/app-arcpure-stage/harness/job_app_arcpure.py']
  r=subprocess.run(cmd,timeout=2400);sys.exit(r.returncode)
 time.sleep(30)
raise TimeoutError('No verified1GiB owned-archive reclamation + successful actual write probe within120minutes; no APP started by this waiter')

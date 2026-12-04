import subprocess
for arm in ['baseline','integrated']:
 command=f'python3 ~/bench-picker4/guarded4.py app-bulk-build-{arm} python3 /home/cua/app-bulk-stage/app-bulk-harness/build_app_bulk.py {arm}'
 p=subprocess.run(['cua','sandbox','exec','--timeout','0','bench-picker2','--',command],timeout=390)
 if p.returncode:raise SystemExit(p.returncode)

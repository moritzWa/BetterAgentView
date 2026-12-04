import subprocess
for arm in ['baseline','integrated']:
 command=f'python3 ~/bench-picker4/guarded4.py app-late-build-{arm} python3 /home/cua/app-late-stage/app-late-harness/build_app_late.py {arm}'
 p=subprocess.run(['cua','sandbox','exec','--timeout','0','bench-picker2','--',command],timeout=390)
 if p.returncode:raise SystemExit(p.returncode)

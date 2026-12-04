import subprocess
for arm in ['baseline','integrated']:
 command=f'python3 ~/bench-picker4/guarded4.py app-adopt-build-{arm} python3 /home/cua/app-adopt-stage/app-adopt-harness/build_app_adopt.py {arm}'
 p=subprocess.run(['cua','sandbox','exec','--timeout','0','bench-picker2','--',command],timeout=390)
 if p.returncode:raise SystemExit(p.returncode)

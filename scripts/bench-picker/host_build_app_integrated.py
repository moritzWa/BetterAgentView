import subprocess
for arm in ['baseline','integrated']:
 command=f'python3 ~/bench-picker4/guarded4.py app-integrated-build-{arm} python3 /home/cua/app-integrated-stage/app-integrated-harness/build_app_integrated.py {arm}'
 p=subprocess.run(['cua','sandbox','exec','--timeout','0','bench-picker2','--',command],timeout=390)
 if p.returncode:raise SystemExit(p.returncode)

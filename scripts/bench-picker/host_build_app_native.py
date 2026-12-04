import subprocess
for arm in ['fa8','native35','native0']:
 command=f'python3 ~/bench-picker4/guarded4.py app-native-build-{arm} python3 /home/cua/app-native-stage/app-native-harness/build_app_native.py {arm}'
 p=subprocess.run(['cua','sandbox','exec','--timeout','0','bench-picker2','--',command],timeout=390)
 if p.returncode:raise SystemExit(p.returncode)

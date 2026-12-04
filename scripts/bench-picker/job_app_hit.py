import pathlib,subprocess
h=pathlib.Path('/home/cua/app-hit-stage/app-hit-harness')
for arm in ['baseline','integrated']:subprocess.check_call(['python3',str(h/'build_app_hit.py'),arm])
subprocess.check_call(['python3',str(h/'queryplan_hit.py')])
subprocess.check_call(['python3',str(h/'app_hit.py')])

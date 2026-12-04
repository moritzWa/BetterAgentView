import subprocess,pathlib
h=pathlib.Path('/home/cua/app-threadcpu-stage/harness')
subprocess.check_call(['python3',str(h/'build_app_threadcpu.py')])
subprocess.check_call(['python3',str(h/'app_threadcpu.py')])

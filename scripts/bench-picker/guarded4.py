#!/usr/bin/env python3
"""Bound app+PTY job and its independent memory watchdog. Forward all nonzero exits."""
import os,sys,subprocess,time,signal
label=sys.argv[1];command=sys.argv[2:]
watch=subprocess.Popen(['sh',os.path.expanduser('~/bench-picker4/watch-mem.sh'),label,'13500','1800'])
job=subprocess.Popen(command,start_new_session=True)
try:
 deadline=time.monotonic()+1780
 while job.poll() is None:
  if watch.poll() is not None:
   os.killpg(job.pid,signal.SIGTERM);raise RuntimeError('memory watchdog exited '+str(watch.returncode))
  if time.monotonic()>deadline:
   os.killpg(job.pid,signal.SIGTERM);raise TimeoutError('bounded benchmark deadline')
  time.sleep(.5)
 sys.exit(job.returncode)
finally:
 if job.poll() is None:
  os.killpg(job.pid,signal.SIGTERM)
  try:job.wait(timeout=5)
  except subprocess.TimeoutExpired:os.killpg(job.pid,signal.SIGKILL);job.wait()
 watch.terminate();watch.wait(timeout=5)

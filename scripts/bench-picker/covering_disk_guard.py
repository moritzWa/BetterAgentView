import os,sys,subprocess,time,signal,pathlib,csv
home=pathlib.Path.home();base=home/'.cua/runtimes/linux';env=dict(os.environ,COLIMA_HOME=str(base/'vm'),PATH=str(base/'colima-0.10.3-lima-2.2.0/lima/bin')+':'+os.environ['PATH']);df=[str(base/'colima-0.10.3-lima-2.2.0/bin/colima'),'ssh','--profile','cua','--','df','-B1','/var/lib/containerd']
def free():
 p=subprocess.run(df,env=env,text=True,capture_output=True,timeout=15);assert p.returncode==0,p.stderr;return int(p.stdout.splitlines()[-1].split()[3])
required=2935699264;reserve=1073741824;initial=free();assert initial>=required,('notadmitted',initial,required)
R=pathlib.Path(__file__).parent/'results';p=subprocess.Popen(sys.argv[1:],start_new_session=True);deadline=time.monotonic()+1200
with open(R/'covering-disk.csv','w',buffering=1) as f:
 w=csv.writer(f);w.writerow(['time','free_bytes']);w.writerow([time.time(),initial]);last=initial
 try:
  while p.poll() is None:
   if time.monotonic()>deadline:raise TimeoutError('bounded covering job deadline')
   last=free();w.writerow([time.time(),last])
   if last<reserve:raise RuntimeError(('reserveendangered',last))
   time.sleep(2)
  last=free();w.writerow([time.time(),last]);sys.exit(p.returncode)
 except BaseException:
  if p.poll() is None:
   subprocess.run(['cua','sandbox','exec','bench-picker2','--','touch /home/cua/bench/covering-abort'],timeout=20)
   try:p.wait(timeout=60)
   except subprocess.TimeoutExpired:os.killpg(p.pid,signal.SIGTERM);p.wait(timeout=10)
  raise

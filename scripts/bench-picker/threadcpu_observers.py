import pathlib,threading,time,os
class Contention(threading.Thread):
 def __init__(self,pid=None):super().__init__(daemon=True);self.pid=pid;self.done=False;self.rows=[]
 def run(self):
  while not self.done:
   began=time.monotonic_ns();row=dict(t_ms=time.time_ns()/1e6,processes=[],threads=[])
   for name,path in [('cpu','/proc/stat'),('load','/proc/loadavg'),('pressure','/proc/pressure/cpu'),('throttle','/sys/fs/cgroup/cpu.stat')]:
    try:row[name]=pathlib.Path(path).read_text()
    except OSError as e:row[name+'_unavailable']=str(e)
   for p in pathlib.Path('/proc').glob('[0-9]*'):
    try:
     stat=(p/'stat').read_text();cmd=(p/'cmdline').read_bytes().replace(b'\0',b' ').decode(errors='replace')[:400];row['processes'].append(dict(pid=int(p.name),stat=stat,cmd=cmd))
    except OSError:pass
   if self.pid:
    for p in pathlib.Path(f'/proc/{self.pid}/task').glob('[0-9]*'):
     t=dict(tid=int(p.name))
     for name in ['stat','schedstat','wchan','stack']:
      try:t[name]=(p/name).read_text()[:3000]
      except OSError as e:t[name+'_unavailable']=str(e)
     row['threads'].append(t)
   row['observer_wall_ns']=time.monotonic_ns()-began;self.rows.append(row);time.sleep(.25)

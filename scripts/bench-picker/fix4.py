#!/usr/bin/env python3
"""Full-data PTY bench. All key timestamps precede writes; explicit per-visit end boundaries.
App frames prove query/generation; PTY observations prove echo, geometry and false empty states.
"""
import argparse,json,time,os,random,hashlib
from types import SimpleNamespace
import bench
from measure_next import frames
class Run:
 def __init__(self,binary,label):
  self.label=label;self.keys=[];self.truth={};self.screens=[];self.last=None
  self.term,self.perf,_,wall=bench.launch(SimpleNamespace(binary=binary,label=label,cols=160,rows=50,tmux=False))
  self.wall=wall;self.sampler=bench.Sampler(os.path.expanduser('~/.local/state/agentview'),interval=1);self.sampler.start()
  self.fs=[];self.offset=0;self.log_inode=None
  bench.wait_for(self.term,'describe a task',120);self.term.send('C-g');bench.wait_for(self.term,'find session',30)
  self.observe()
 def observe(self):
  inode=os.stat(self.perf).st_ino
  paths=[]
  if self.log_inode is not None and inode!=self.log_inode:
   paths.append((self.perf+'.1',self.offset));self.offset=0
  paths.append((self.perf,self.offset))
  for path,offset in paths:
   with open(path) as f:
    f.seek(offset)
    for l in f:
     if ' picker-draw ' in l and ' {' in l:
      st=json.loads(l[l.index(' {')+1:]);st['t_ms']=int(l.split()[0]);self.fs.append(st)
    if path==self.perf:self.offset=f.tell()
  self.log_inode=inode
  p=bench.popup(self.term.screen())
  if p and p!=self.last:
   self.screens.append(dict(t_ms=time.time_ns()/1e6,rows=p[0],text=p[1]));self.last=p
  return self.fs[-1] if self.fs else None
 def idle(self,seconds):
  end=time.monotonic()+seconds
  while time.monotonic()<end:self.observe();time.sleep(.001)
 def send(self,key,state,kind,mode,query):
  now=time.time_ns()/1e6
  if self.keys:self.keys[-1]['end_ms']=now
  r=dict(t_ms=now,state=state,kind=kind,mode=mode,query=query)
  self.keys.append(r);self.term.send(key,literal=kind!='backspace');return r
 def complete(self,r,limit=90):
  end=time.monotonic()+limit
  while time.monotonic()<end:
   f=self.observe()
   if f and f['t_ms']>=int(r['t_ms']) and f['filter']==r['state'] and f.get('complete'):
    self.idle(.03);self.truth[r['state']]=self.fs[-1]['top'];return
   time.sleep(.001)
  raise TimeoutError('No completed current-query frame '+repr(r))
 def isolated(self,queries,mode='isolated'):
  for q in queries:
   for kind,key,state in bench.steps_for(q):
    r=self.send(key,state,kind,mode,q);self.complete(r)
 def slow(self,queries,mode='typing'):
  rng=random.Random(7)
  for q in queries:
   for kind,key,state in bench.steps_for(q):
    self.send(key,state,kind,mode,q);self.idle(rng.uniform(.060,.120))
   self.complete(self.keys[-1]);self.idle(.1)
 def burst(self,queries):
  for q in queries:
   r=self.send(q,q,'paste','burst',q);self.complete(r)
   now=time.time_ns()/1e6
   if self.keys:self.keys[-1]['end_ms']=now
   r=dict(t_ms=now,state='',kind='backspace',mode='burst-backspace',query=q);self.keys.append(r)
   self.term.send(*['BSpace']*len(q));self.complete(r)
 def finish(self,extra):
  self.idle(.1)
  if self.keys:self.keys[-1]['end_ms']=time.time_ns()/1e6
  self.sampler.stop=True;self.term.close()
  out=dict(label=self.label,launch_wall_ms=self.wall,keys=self.keys,truth=self.truth,screens=self.screens,samples=self.sampler.rows,perf=bench.perf_summary(self.perf),**extra)
  os.makedirs(os.path.expanduser('~/bench/results'),exist_ok=True)
  json.dump(out,open(os.path.expanduser('~/bench/results/'+self.label+'.json'),'w'),indent=1)
  import shutil
  shutil.copy(self.perf,os.path.expanduser('~/bench/results/perf-'+self.label+'.log'))
  if os.path.exists(self.perf+'.1'):shutil.copy(self.perf+'.1',os.path.expanduser('~/bench/results/perf-'+self.label+'.log.1'))
if __name__=='__main__':
 p=argparse.ArgumentParser();p.add_argument('--binary',required=True);p.add_argument('--label',required=True);p.add_argument('--mode',default='full');a=p.parse_args()
 run=Run(a.binary,a.label)
 try:
  if a.mode=='full':
   run.isolated(bench.QUERIES,'calibration');run.isolated(bench.QUERIES);run.slow(bench.QUERIES);run.burst(bench.QUERIES)
  elif a.mode=='firstkey':
   for kind,key,state in bench.steps_for('archivlicht')[:6]:
    r=run.send(key,state,kind,'cold-firstkey','archivlicht');run.complete(r)
  elif a.mode=='migration':
   # Observe before the real 60-second startup delay and during the batched rebuild.
   run.isolated(bench.QUERIES,'pre-or-mid-isolated');run.slow(bench.QUERIES,'pre-or-mid-typing')
   deadline=time.monotonic()+900;rounds=0
   while time.monotonic()<deadline:
    run.idle(6.0) # activity lease deliberately expires so actual batches can run
    run.slow(bench.QUERIES,'migration-typing');rounds+=1
    summary=bench.perf_summary(run.perf)
    if len(summary['migrated'])>=3:break
   if len(bench.perf_summary(run.perf)['migrated'])<3:raise TimeoutError('actual migration did not finish within 15 minutes')
   run.isolated(bench.QUERIES,'post-isolated');run.slow(bench.QUERIES,'post-typing');run.burst(bench.QUERIES)
  run.finish(dict(mode=a.mode,binary=a.binary,binary_sha256=hashlib.sha256(open(a.binary,'rb').read()).hexdigest()))
 except BaseException as error:
  try: run.finish(dict(mode=a.mode,binary=a.binary,failure=repr(error)))
  finally: run.sampler.stop=True;run.term.close()
  raise

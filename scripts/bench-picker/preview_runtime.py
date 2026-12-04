import os,time,json,pathlib,mmap,struct,shutil,ctypes,ctypes.util
_ATOMIC=ctypes.CDLL(ctypes.util.find_library("atomic"));_LOAD=getattr(_ATOMIC,"__atomic_load_8");_LOAD.argtypes=[ctypes.c_void_p,ctypes.c_int];_LOAD.restype=ctypes.c_uint64;_STORE=getattr(_ATOMIC,"__atomic_store_8");_STORE.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_int];_STORE.restype=None
from types import SimpleNamespace
import bench
from app_native import ProcessSamples
from metadata_observers import SpaceObserver
HEAD=8192;STEP=4320;MEM=HEAD+4096*STEP
class Run:
 def __init__(self,binary,label):
  self.label=label;self.keys=[];self.truth={};self.screens=[];self.last=None;self.fs=[];self.i=0;self.cmdseq=0;self.exports=[];self.diag=[];self.measurement_end=None;self.shutting_down=False;self.started=False
  self.mempath=pathlib.Path('/dev/shm')/(label+'.mem');assert not self.mempath.exists();self.file=self.mempath.open('w+b');self.file.truncate(MEM);self.mem=mmap.mmap(self.file.fileno(),MEM);self.addr=ctypes.addressof(ctypes.c_char.from_buffer(self.mem))
  R=pathlib.Path('/home/cua/bench/results');self.out=R/(label+'-dump.json');self.summary=R/(label+'-dump-summary.json');assert not self.out.exists()
  os.environ['AGENTVIEW_BENCH_ARC_MEM']=str(self.mempath);os.environ['AGENTVIEW_BENCH_ARC_OUT']=str(self.out);os.environ['AGENTVIEW_BENCH_ARC_SUMMARY']=str(self.summary)
  bench.PtyTerm.KEYS['PageDown']=b'\x1b[6~'
  self.term,self.perf,_,self.wall=bench.launch(SimpleNamespace(binary=binary,label=label,cols=160,rows=50,tmux=False));self.sampler=SimpleNamespace(stop=False,rows=[])
  self.process=ProcessSamples(self.term.pid);self.process.start();self.space=SpaceObserver();self.space.start()
  try:bench.wait_for(self.term,'describe a task',120);self.popup_key_ms=time.time_ns()/1e6;self.term.send('C-g');bench.wait_for(self.term,'find session',30);self.observe();self.started=True
  except BaseException:self.abort();raise
 def u64(self,o):return _LOAD(self.addr+o,2)
 def observe(self):
  if self.started and not self.shutting_down and not self.term.reader.is_alive():raise RuntimeError('APP PTY closed before normal shutdown; retain stderr and exit-time dump')
  n=self.u64(0);assert n<=4096,'frame overflow'
  while self.i<n:
   o=HEAD+self.i*STEP;v=struct.unpack_from('<12Q',self.mem,o);t,gen,flags,candidates,indexed,selection,page_start,page_len,count,idlen,qlen,nlen=v;assert idlen<=4096 and qlen<=64 and nlen<=64
   selected=self.mem[o+96:o+96+idlen].decode();q=self.mem[o+4192:o+4192+qlen].decode();needle=self.mem[o+4256:o+4256+nlen].decode()
   self.fs.append(dict(t_ms=t/1000,filter=q,display_needle=needle,current=bool(flags&1),initial_loading=bool(flags&2),search_complete=bool(flags&4),complete=bool(flags&8),label_top_ids=bool(flags&32),history_top_ids=bool(flags&64),priority_drained=bool(flags&128),label_cache_known=bool(flags&2048),choices_cache_known=bool(flags&4096),pending=bool(flags&256),held_preview_present=bool(flags&8192),late_history_match=bool(flags&512),late_label_match=bool(flags&1024),indexed_count=indexed,candidates=candidates,selection=selection,page_start=page_start,page_len=page_len,choice_count=count,selected=selected,top=count>0,generation=gen,answered=q if flags&1 else None));self.i+=1
  p=bench.popup(self.term.screen())
  if p and p!=self.last:self.screens.append(dict(t_ms=time.time_ns()/1e6,rows=p[0],text=p[1],screen=self.term.screen()));self.last=p
  return self.fs[-1]if self.fs else None
 def idle(self,seconds):
  end=time.monotonic()+seconds
  while time.monotonic()<end:self.observe();time.sleep(.001)
 def send(self,key,state,kind,mode,query):
  if not self.term.reader.is_alive():raise RuntimeError('APP PTY closed before input; no query latency claim')
  now=time.time_ns()/1e6
  if self.keys:self.keys[-1]['end_ms']=min(self.keys[-1].get('end_ms',now),now)
  r=dict(t_ms=now,state=state,kind=kind,mode=mode,query=query);self.keys.append(r);self.term.send(key,literal=kind!='backspace');return r
 def complete(self,key,limit=15):
  return self.wait(lambda f:f['t_ms']>=key['t_ms']and f['filter']==key['state']and f['complete'],limit)
 def wait(self,predicate,seconds=15):
  end=time.monotonic()+seconds
  while time.monotonic()<end:
   f=self.observe()
   if f and predicate(f):return dict(f)
   time.sleep(.001)
  raise TimeoutError('bounded actualAPP state expectation')
 def command(self,kind,seconds=1):
  self.cmdseq+=1;req=self.cmdseq*256+kind;_STORE(self.addr+8,req,3);end=time.monotonic()+seconds
  while time.monotonic()<end:
   self.observe()
   if self.u64(16)==req:
    pos=self.u64(24);n=self.u64(64);assert n<=4096;return dict(position=None if pos==2**64-1 else pos,id=self.mem[128:128+n].decode())
   time.sleep(.001)
  raise TimeoutError('one-shot compact diagnostic command')
 def exported(self):
  begin=time.time_ns()/1e6
  if self.keys:self.keys[-1]['end_ms']=min(self.keys[-1].get('end_ms',begin),begin)
  n=self.u64(48);self.command(3);assert self.u64(48)==n+1
  row=dict(begin_ms=begin,end_ms=time.time_ns()/1e6,data=None);self.exports.append(row);return row
 def finish(self,extra):
  self.idle(.1);self.measurement_end=time.time_ns()/1e6
  if self.keys:self.keys[-1]['end_ms']=min(self.keys[-1].get('end_ms',self.measurement_end),self.measurement_end)
  self.shutting_down=True
  end=time.monotonic()+5;sent=0;next_key=time.monotonic();status=None
  while time.monotonic()<end:
   pid,status_=os.waitpid(self.term.pid,os.WNOHANG)
   if pid:status=status_;break
   if sent<8 and time.monotonic()>=next_key:self.term.send('Escape');sent+=1;next_key=time.monotonic()+.15
   self.observe();time.sleep(.01)
  if status is None:self.term.close();raise TimeoutError('normal exit/dump deadline')
  assert status==0,('APP exit',status)
  self.observe();dump=json.load(open(self.out));summary=json.load(open(self.summary));assert summary['start']['wall_ns']/1e6>=self.measurement_end;assert dump['lost']==0,'observer capacity exhausted'
  assert len(dump['exports'])==len(self.exports)
  for r,e in zip(self.exports,dump['exports']):r['data']=e
  self.process.done=True;self.process.join(timeout=2);self.space.done=True;self.space.join(timeout=2);self.term.alive=False;os.close(self.term.fd);self.term.reader.join(timeout=2)
  self.mem.close();self.file.close();self.mempath.unlink()
  out=dict(label=self.label,launch_wall_ms=self.wall,popup_key_ms=self.popup_key_ms,measurement_end_ms=self.measurement_end,keys=self.keys,frames=self.fs,screens=self.screens,process_samples=self.process.rows,space_cpu_load_samples=self.space.rows,exit_status=status,exit_escape_count=sent,boundaries=dump['boundaries'],proofs=dump['proofs'],exports=self.exports,dump_summary=summary,diagnostic_intervals=self.diag,**extra)
  pathlib.Path('/home/cua/bench/results',self.label+'.json').write_text(json.dumps(out,indent=1))
  for p in [self.perf,self.perf+'.1']:
   if pathlib.Path(p).exists():shutil.copy2(p,pathlib.Path('/home/cua/bench/results')/('perf-'+self.label+'.log'+('.1'if p.endswith('.1')else'')))
  return out
 def abort(self):
  self.shutting_down=True
  self.process.done=True;self.process.join(timeout=2);self.space.done=True;self.space.join(timeout=2);self.term.close();self.term.reader.join(timeout=2)
  try:self.mem.close();self.file.close();self.mempath.unlink(missing_ok=True)
  except Exception:pass

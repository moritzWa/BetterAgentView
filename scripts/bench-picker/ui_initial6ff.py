import time,hashlib,argparse
from fix4 import Run
p=argparse.ArgumentParser();p.add_argument('--binary',required=True);a=p.parse_args();r=Run(a.binary,'ui-initial6ff')
try:
 k=r.send('lead','lead','paste','one-initial-query','lead');deadline=time.monotonic()+10
 while time.monotonic()<deadline:
  f=r.observe()
  if f and f.get('candidates')==15315 and f.get('answered')=='lead' and f.get('complete'):break
  time.sleep(.001)
 else:raise TimeoutError('fullinventory/currentcompletedlead notobserved')
 r.idle(.04);r.finish(dict(binary=a.binary,binary_sha256=hashlib.sha256(open(a.binary,'rb').read()).hexdigest(),mode='single-initial-inventory-attribution',final_frame=f))
except BaseException as e:
 try:r.finish(dict(binary=a.binary,failure=repr(e)))
 finally:r.sampler.stop=True;r.term.close()
 raise

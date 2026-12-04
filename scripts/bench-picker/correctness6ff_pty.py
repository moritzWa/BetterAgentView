#!/usr/bin/env python3
import argparse,json,time,os,hashlib
from fix4 import Run
from navigation_next import action_rows
p=argparse.ArgumentParser();p.add_argument('--binary',required=True);a=p.parse_args()
r=Run(a.binary,'correctness6ff-pty');checks=[]
def clear(mode):
 f=r.observe();q=f['filter'] if f else ''
 if q:
  now=time.time_ns()/1e6
  if r.keys:r.keys[-1]['end_ms']=now
  k=dict(t_ms=now,state='',kind='backspace',mode=mode,query=q);r.keys.append(k);r.term.send(*['BSpace']*len(q));r.complete(k,15)
def paste(q,mode):
 clear(mode+'-clear');k=r.send(q,q,'paste',mode,q);r.complete(k,15);return k
try:
 # No calibration or query sweep precedes these actual app measurements.
 paste('lead','first-new-app');paste('archiv lic','first-new-app')
 for spacing in [.060,.090,.120]:
  for q in ['lead','archiv lic','error']:
   clear('typing-clear');state=''
   for ch in q:
    state+=ch;r.send(ch,state,'type','typing-'+str(int(spacing*1000)),q);r.idle(spacing)
   r.complete(r.keys[-1],15)
 edges=['very-long-identifier-name-with-parts','lead%','snake_case','lead"',"'lead'",'über','Σession','错误测试','lead','archiv lic']
 for round_ in range(2):
  for q in edges:
   clear('rapid-clear');r.send(q,q,'paste','rapid-switch',q);r.idle(.003)
   # Real backspaces while the previous generation may still be in SQLite.
   if len(q)>3:
    r.send('BSpace',q[:-1],'backspace','rapid-backspace',q);r.idle(.003)
  r.complete(r.keys[-1],15)
 for q in ['arch','lead','archiv lic']:
  clear('nav-clear');k=r.send(q,q,'paste','navigation',q);deadline=time.monotonic()+10
  while time.monotonic()<deadline:
   f=r.observe()
   if f and f.get('answered')==q and f.get('top'):break
   time.sleep(.001)
  initial=r.observe();r.term.send('Down');r.idle(.006);r.term.send('Up');r.idle(.006);r.term.send('Down');r.idle(.006);intended=r.observe()['selected'];r.complete(k,15);after=r.observe()
  before=len(action_rows(r.perf));r.term.send('Enter');r.idle(.08);receipts=action_rows(r.perf)[before:]
  checks.append(dict(query=q,initial=initial,after=after,intended=intended,selected_stable=after['selected']==intended,enter_correct=len(receipts)==1 and receipts[0].get('fenced') is True and receipts[0]['target']==intended,receipts=receipts))
 # Stale-query Enter must not act on the prior selected ID.
 clear('stale-clear');k=r.send('lead','lead','paste','stale-seed','lead');r.complete(k,15);r.term.send('Down');r.idle(.01);before=len(action_rows(r.perf));r.send('BSpace','lea','backspace','stale-enter','lead');r.send('zzq','leazzq','paste','stale-enter','leazzq');r.term.send('Enter');r.idle(.03);new=action_rows(r.perf)[before:];checks.append(dict(stale_enter_refused=not new,receipts=new));r.complete(r.keys[-1],15)
 # SAME-app settled top-ID calibration after all timed visits, never rescuing an earlier skipped key.
 unique=list(dict.fromkeys(k['state'] for k in r.keys));
 for q in unique:
  if q:paste(q,'calibration')
 r.finish(dict(mode='targeted-correctness-steady-v2',binary=a.binary,binary_sha256=hashlib.sha256(open(a.binary,'rb').read()).hexdigest(),checks=checks,disabled_refresh=True,actions_fenced=True))
 assert all(c.get('selected_stable',True) and c.get('enter_correct',True) and c.get('stale_enter_refused',True) for c in checks),checks
except BaseException as e:
 try:r.finish(dict(mode='targeted-correctness-steady-v2',binary=a.binary,failure=repr(e),checks=checks))
 finally:r.sampler.stop=True;r.term.close()
 raise

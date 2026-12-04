#!/usr/bin/env python3
import argparse,json,time,os
from fix4 import Run
from navigation_next import action_rows
QUERIES=['arch','archivlicht','archiv licht','lead','error','the','kepler','opencode agentview','err']
p=argparse.ArgumentParser();p.add_argument('--binary',required=True);a=p.parse_args()
r=Run(a.binary,'correctness6ff-navigation-pages');checks=[]
try:
 for q in QUERIES:
  k=r.send(q,q,'paste','navigate',q);deadline=time.monotonic()+5
  while time.monotonic()<deadline:
   f=r.observe()
   if f and f.get('answered')==q and f['top']:break
   time.sleep(.001)
  initial=r.observe()
  r.term.send('Down');r.idle(.006)
  r.term.send('Up');r.idle(.006)
  r.term.send(*['Down']*14);r.idle(.015)
  chosen=r.observe();intended=chosen['selected']
  r.complete(k);after=r.observe()
  before=len(action_rows(r.perf));r.term.send('Enter');r.idle(.07)
  receipts=action_rows(r.perf)[before:]
  checks.append(dict(query=q,initial=initial,chosen=chosen,after=after,intended=intended,
    selected_stable=after['selected']==intended,
    enter_correct=len(receipts)==1 and receipts[0]['fenced'] and receipts[0]['target']==intended,receipts=receipts))
  # The app-level bench fence leaves the picker intact and performs NO ranking/open/unhide write.
  r.term.send(*['BSpace']*len(q));r.idle(.1)
 r.finish(dict(mode='navigation',binary=a.binary,checks=checks))
 json.dump(checks,open(os.path.expanduser('~/bench/results/correctness6ff-navigation-pages-checks.json'),'w'),indent=1)
 print(json.dumps([dict(query=c['query'],selected_stable=c['selected_stable'],enter_correct=c['enter_correct'],initial_complete=c['initial']['complete']) for c in checks],indent=1))
 if not all(c['selected_stable'] and c['enter_correct'] for c in checks):raise SystemExit(1)
except BaseException:r.sampler.stop=True;r.term.close();raise

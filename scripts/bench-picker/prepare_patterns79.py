#!/usr/bin/env python3
"""PREPARED ONLY. Generate a bounded deterministic real-data pattern manifest for the NEXT candidate.
No validation runs here. Read-only LIMITed catalog/document sampling; retain originals+seed for replay.
"""
import argparse,json,random,re,sqlite3,hashlib
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('--out',required=True);p.add_argument('--seed',type=int,default=790633);p.add_argument('--count',type=int,default=96);a=p.parse_args()
assert 10<=a.count<=128
root=Path('/home/cua/.local/state/agentview')
paths=[('claude',root/'claude-history-search-v2-88ccc742ba945d29.db'),('codex',root/'codex-history-search-v2-e40aabef3a78e99e.db'),('opencode',root/'history-search-v2-49ae3dbe0efe6393.db')]
rng=random.Random(a.seed);samples=[]
for provider,path in paths:
 db=sqlite3.connect('file:'+str(path)+'?mode=ro',uri=True);db.execute('PRAGMA query_only=1')
 for id_,text in db.execute('select id,substr(text,1,2000) from documents order by id desc limit 256'):
  samples.append(dict(provider=provider,origin='document',id=id_,text=text))
 if db.execute("select 1 from sqlite_master where name='file_catalog'").fetchone():
  for i,(text,) in enumerate(db.execute("select coalesce(name,'')||' '||coalesce(cwd,'') from file_catalog order by updated_ms desc limit 256")):samples.append(dict(provider=provider,origin='catalog',id=i,text=text))
 db.close()
required=['archiv lic','archivlicht','archiv licht','lead','error','the','kepler','opencode agentview','err','arch']
patterns=[dict(query=q,family='required',source=None) for q in required];seen=set(required)
families=['prefix3plus','compound_join','compound_split','multiword','literal_percent','literal_underscore','mixed_ascii_case']
for attempt in range(20000):
 if len(patterns)>=a.count:break
 sample=rng.choice(samples);words=re.findall(r'[A-Za-z]{3,32}',sample['text'])
 if not words:continue
 family=families[(len(patterns)-10)%len(families)];word=rng.choice(words);q=None
 if family=='prefix3plus':q=word[:rng.randint(3,min(len(word),12))].lower()
 elif family in ['compound_join','multiword'] and len(words)>1:
  i=rng.randrange(len(words)-1);q=('' if family=='compound_join' else ' ').join(w.lower()[:12] for w in words[i:i+2])
 elif family=='compound_split' and len(word)>=8:
  cut=rng.randint(4,len(word)-4);q=word[:cut].lower()+' '+word[cut:].lower()
 elif family in ['literal_percent','literal_underscore'] and len(word)>=6:
  sep='%' if family=='literal_percent' else '_';q=word[:3].lower()+sep+word[-3:].lower()
 elif family=='mixed_ascii_case':q=''.join(c.upper() if i%2 else c.lower() for i,c in enumerate(word[:12]))
 if not q or len(q)>64 or q in seen:continue
 assert any(len(run)>=3 for run in re.split(r'[%_\s]+',q))
 seen.add(q);patterns.append(dict(query=q,family=family,source={k:sample[k] for k in ['provider','origin','id']}))
assert len(patterns)==a.count
out=dict(seed=a.seed,patterns=patterns,provider_validation_order=['claude','codex','opencode'],required_exact_cases=30,read_only_sampling=True,max_patterns=128,sample_per_table_limit=256,note='Prepared next-candidate recall manifest. Validate legacy and v2 original/candidate full sets, rank/recency, order and top10. Preserve per-query depth3000. Wildcard chars are literal query content, not interpolated SQL. Never trade recall for timings; fail/record timeouts rather than dropping them.')
out['queries_sha256']=hashlib.sha256(json.dumps([x['query'] for x in patterns],ensure_ascii=False,separators=(',',':')).encode()).hexdigest()
Path(a.out).write_text(json.dumps(out,indent=1))
print(json.dumps({k:v for k,v in out.items() if k!='patterns'},indent=1))

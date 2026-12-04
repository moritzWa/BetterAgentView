import json,collections,os,sys
from bench import pct
D=os.path.join(os.path.dirname(__file__),'results')
def stats(v):
 v=[x for x in v if x is not None]
 return dict(n=len(v),p50=pct(v,50),p95=pct(v,95),max=max(v) if v else None)
out={}
for variant in ['old','new']:
 r=json.load(open(D+'/focus79-'+variant+'.json'));g=collections.defaultdict(list)
 for x in r['records']:
  g[x['phase']].append(x);g[x['phase']+':'+x['query']].append(x)
 out[variant]=dict(groups={name:dict(first=stats([x['first_meaningful_eligible_ms'] for x in xs]),complete=stats([x['complete_ms'] for x in xs]),missing=sum(x['first_meaningful_eligible_ms'] is None for x in xs),keys=len(xs)) for name,xs in g.items()},correctness=r['correctness'],eligible_count=r['eligible_count'])
json.dump(out,open(D+'/focus79-analysis.json','w'),indent=1)
for variant,r in out.items():
 print(variant,'inventory',r['eligible_count'],'correct',all(x['missing']==0 and x['extra']==0 and x['rank_or_recency_diff']==0 and x['top10_equal'] and x['all_receipts_match_expected'] for x in r['correctness']))
 for name,s in r['groups'].items():print(name,s)

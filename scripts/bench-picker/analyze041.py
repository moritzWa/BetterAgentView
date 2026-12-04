import json,collections,os
from bench import pct
D=os.path.join(os.path.dirname(__file__),'results')
def load(n):return json.load(open(D+'/'+n+'.json'))
def stats(v):
 v=[x for x in v if x is not None]
 return dict(n=len(v),p50=pct(v,50) if v else None,p95=pct(v,95) if v else None,max=max(v) if v else None)
def groups(records):
 g=collections.defaultdict(list)
 for r in records:g[r['phase']].append(r);g[r['phase']+':'+r['query']].append(r)
 return {k:dict(first=stats([r['first_meaningful_eligible_ms'] for r in rs]),complete=stats([r['complete_ms'] for r in rs]),missing_meaningful=sum(r['first_meaningful_eligible_ms'] is None for r in rs),ineligible_nonempty_receipts=sum(t['matches']>0 and t['eligible_matches']==0 for r in rs for t in r['receipt_trace'])) for k,rs in g.items()}
out={};workers={};recalls={}
for v in ['old','new']:
 w=load('focus041-'+v);p=load('focus041-'+v+'-projected');t=load('focus041-'+v+'-typing');r=load('focus041-'+v+'-recall');workers[v]=(w,p,t);recalls[v]=r
 correctness=[x for source in [w,p] for x in source['correctness']]
 tg={}
 for spacing in [60,90,120,0]:
  rs=[r for r in t['records'] if r['spacing_ms']==spacing];keys=[k for r in rs for k in r['inputs']];receipts=[x for r in rs for x in r['receipts']]
  tg[spacing]=dict(first=stats([k['first_meaningful_ms'] for k in keys]),keys=len(keys),skipped=sum(k['first_meaningful_ms'] is None for k in keys),final_after_last_key=stats([r['final_after_last_key_ms'] for r in rs]),request_call=stats([k['input']['request_call_ms'] for k in keys]),cpu_user=stats([r['cpu_user_ms'] for r in rs]),cpu_system=stats([r['cpu_system_ms'] for r in rs]),wall=stats([r['wall_ms'] for r in rs]),stale_receipts_rejected=sum(not x['accepted'] for x in receipts),stale_receipts_accepted=sum(x['accepted'] and (x['generation']!=x['latest_generation'] or x['needle']!=x['requested']) for x in receipts),nonempty_no_eligible=sum(x['accepted'] and x['matches']>0 and x['eligible']==0 for x in receipts))
 out[v]=dict(worker=groups(w['records']),projected=groups(p['records']),worker_correct=all(x['missing']==0 and x['extra']==0 and x['rank_or_recency_diff']==0 and x['top10_equal'] and x['all_receipts_match_expected'] for x in correctness),typing=tg,typing_truth=t['all_final_snippet_signatures_match_own_deep_truth'])
keys=['count','full_metadata_snippet_signature','id_set_signature','full_order_signature','top10']
index=lambda r:{(x['provider'],x['schema'],x['query']):x for x in r['records']}
a,b=index(recalls['old']),index(recalls['new']);comparisons=[]
for k in sorted(set(a)|set(b)):
 x,y=a.get(k),b.get(k);diff=[key for key in keys if x is None or y is None or x[key]!=y[key]]
 comparisons.append(dict(provider=k[0],schema=k[1],query=k[2],different_fields=diff,old_status=x and x['status'],new_status=y and y['status']))
schema=[]
for v,ix in [('old',a),('new',b)]:
 for (provider,s,q),x in ix.items():
  if s!='v2':continue
  y=ix[(provider,'legacy',q)];schema.append(dict(source=v,provider=provider,query=q,different_fields=[key for key in keys if x[key]!=y[key]],v2_status=x['status'],legacy_status=y['status']))
worker_cross=[]
for source_no,name in [(0,'worker'),(1,'projected')]:
 for x,y in zip(workers['old'][source_no]['records'],workers['new'][source_no]['records']):
  worker_cross.append(dict(kind=name,trial=x['trial'],query=x['query'],same_schedule=(x['phase'],x['query'])==(y['phase'],y['query']),same_full_metadata_snippet_signature=x['final_signature']==y['final_signature']))
out['recall_cross']=comparisons;out['legacy_v2']=schema;out['worker_cross']=worker_cross
out['typing_cross_truth_equal']=workers['old'][2]['deep_truth_signature']==workers['new'][2]['deep_truth_signature']
out['cross_head_recall_all_pass']=len(comparisons)==576 and all(not x['different_fields'] and x['old_status']==x['new_status']=='done' for x in comparisons)
out['legacy_v2_all_pass']=all(not x['different_fields'] and x['v2_status']==x['legacy_status']=='done' for x in schema)
out['recall_all_pass']=len(comparisons)==576 and all(not x['different_fields'] and x['old_status']==x['new_status']=='done' for x in comparisons) and all(not x['different_fields'] and x['v2_status']==x['legacy_status']=='done' for x in schema)
out['worker_all_pass']=all(x['same_schedule'] and x['same_full_metadata_snippet_signature'] for x in worker_cross) and out['old']['worker_correct'] and out['new']['worker_correct']
json.dump(out,open(D+'/focus041-analysis.json','w'),indent=1)
for v in ['old','new']:
 print(v,'worker_correct',out[v]['worker_correct'],'typing_truth',out[v]['typing_truth'])
 for name in ['first_time','repeat','backspace']:print(name,out[v]['worker'][name])
 for spacing,s in out[v]['typing'].items():print('typing',spacing,s)
print('recall_all_pass',out['recall_all_pass'],'worker_all_pass',out['worker_all_pass'],'typing_cross_truth_equal',out['typing_cross_truth_equal'])
for k in ['recall_cross','legacy_v2']:
 bad=[r for r in out[k] if r['different_fields']];print(k,'n',len(out[k]),'diff',len(bad));print(bad[:10])

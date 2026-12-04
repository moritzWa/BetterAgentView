import os,json,collections
from bench import pct
D=os.path.join(os.path.dirname(__file__),'results')
def load(n):return json.load(open(D+'/'+n+'.json'))
def stats(v):
 v=[x for x in v if x is not None];return dict(n=len(v),p50=pct(v,50),p95=pct(v,95),max=max(v) if v else None)
fields=['count','full_metadata_snippet_signature','id_set_signature','full_order_signature','top10','ordered_candidate_ids_signature'];out={};ix={};proj={}
for variant in ['old','new']:
 label='buffersff4-'+variant;w=load(label+'-worker');r=load(label+'-recall');p=load(label+'-projected');i=load(label+'-real-interrupt');ix[variant]={(x['provider'],x['schema'],x['query']):x for x in r['records']};proj[variant]=p
 groups={}
 for kind,key in [('fresh','first_new_queries'),('warm_newneedle','warm_new_needles')]:
  for q in ['lead','archiv lic']:
   rs=[x for x in w[key] if x['query']==q];groups[kind+':'+q]=dict(first=stats([x['first_eligible_ms'] for x in rs]),complete=stats([x['complete_ms'] for x in rs]),rss_mb=stats([x['rss_kb']/1024 for x in rs]),samples=rs)
 typed={}
 for spacing in [0,1,60,90,120]:
  rs=[x for x in w['stress'] if x['spacing_ms']==spacing];receipts=[x for r_ in rs for x in r_['receipts']];typed[spacing]=dict(sequences=len(rs),keys=sum(len(x['keys']) for x in rs),cpu_user_ms=stats([x['cpu_user_ms'] for x in rs]),cpu_system_ms=stats([x['cpu_system_ms'] for x in rs]),wall_ms=stats([x['wall_ms'] for x in rs]),rss_mb=stats([x['rss_kb']/1024 for x in rs]),accepted_complete=sum(x['accepted'] and x['complete'] for x in receipts),wrong_complete=sum(x['accepted'] and x['complete'] and not x['complete_correct'] for x in receipts),unexpected_errors=[x for x in receipts if x['accepted'] and x['error']],invalid_sequences=sum(x['invalid'] for x in rs))
 out[variant]=dict(groups=groups,typed=typed,worker_all_pass=w['all_pass'],root_interrupt_all_pass=i['all_pass'],root_interrupt_cases=len(i['records']),stream_recall_all_pass=all(x['stream_status']=='done' and x['stream_full_ids_equal'] and x['stream_full_metadata_snippets_equal'] and x['status']=='done' for x in r['records']),projected_all_pass=all(x['missing']==x['extra']==x['rank_or_recency_diff']==0 and x['top10_equal'] and x['all_receipts_match_expected'] for x in p['correctness']),projected_first=stats([x['first_meaningful_eligible_ms'] for x in p['records']]),projected_complete=stats([x['complete_ms'] for x in p['records']]),projected_nonempty_ineligible=sum(t['matches']>0 and t['eligible_matches']==0 for x in p['records'] for t in x['receipt_trace']))
comparisons=[]
for key in sorted(set(ix['old'])|set(ix['new'])):
 a,b=ix['old'].get(key),ix['new'].get(key);comparisons.append(dict(provider=key[0],schema=key[1],query=key[2],different_fields=[f for f in fields if a is None or b is None or a[f]!=b[f]],old_status=a and a['status'],new_status=b and b['status']))
out['cross_head']=comparisons;out['cross_head_all_pass']=len(comparisons)==576 and all(not x['different_fields'] and x['old_status']==x['new_status']=='done' for x in comparisons)
schemas=[]
for key,x in ix['new'].items():
 provider,s,q=key
 if s=='v2':
  y=ix['new'][(provider,'legacy',q)];schemas.append(dict(provider=provider,query=q,different_fields=[f for f in fields[:-1] if x[f]!=y[f]]))
out['preexisting_schema_differences']=[x for x in schemas if x['different_fields']];out['projected_cross_all_pass']=len(proj['old']['records'])==len(proj['new']['records'])==80 and all((a['trial'],a['query'],a['final_signature'])==(b['trial'],b['query'],b['final_signature']) for a,b in zip(proj['old']['records'],proj['new']['records']))
json.dump(out,open(D+'/buffersff4-analysis.json','w'),indent=1)
for v in ['old','new']:
 print(v,'worker',out[v]['worker_all_pass'],'root',out[v]['root_interrupt_all_pass'],'stream96',out[v]['stream_recall_all_pass'],'projected',out[v]['projected_all_pass'])
 for k,r in out[v]['groups'].items():print(k,'first',r['first'],'complete',r['complete'],'rssMB',r['rss_mb'])
 for k,r in out[v]['typed'].items():print('typed',k,r)
 for kind,key in [('fresh','first_new_queries'),('warm_newneedle','warm_new_needles')]:
  for r in load('buffersff4-'+v+'-worker')[key]:
   if r.get('trace'):
    print('PHASES',v,kind,r['query'],[p for p in r['phases'] if p['query']==r['query'] and p['limit']==3000])
print('cross576',out['cross_head_all_pass'],'projectedcross80',out['projected_cross_all_pass'],'preexisting',out['preexisting_schema_differences'])

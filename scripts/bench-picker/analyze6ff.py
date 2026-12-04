import json,collections,os,re
from bench import pct
from measure6ff import frames,measure,completed_truth
D=os.path.join(os.path.dirname(__file__),'results')
def load(n):return json.load(open(D+'/'+n+'.json'))
def stats(v):
 v=[x for x in v if x is not None]
 return dict(n=len(v),p50=pct(v,50),p95=pct(v,95),max=max(v) if v else None)
old=load('focus041-old-recall');new=load('correctness6ff-recall');index=lambda r:{(x['provider'],x['schema'],x['query']):x for x in r['records']};a,b=index(old),index(new);fields=['count','full_metadata_snippet_signature','id_set_signature','full_order_signature','top10'];cross=[];schemas=[]
for k in sorted(set(a)|set(b)):
 x,y=a.get(k),b.get(k);cross.append(dict(provider=k[0],schema=k[1],query=k[2],different_fields=[f for f in fields if x is None or y is None or x[f]!=y[f]],old_status=x and x['status'],new_status=y and y['status']))
for (provider,s,q),x in b.items():
 if s=='v2':
  y=b[(provider,'legacy',q)];schemas.append(dict(provider=provider,query=q,different_fields=[f for f in fields if x[f]!=y[f]],statuses=[x['status'],y['status']]))
w=load('correctness6ff-worker');intr=load('correctness6ff-real-interrupt');native_groups={}
for spacing in [0,1,60,90,120]:
 rs=[r for r in w['stress'] if r['spacing_ms']==spacing];receipts=[x for r in rs for x in r['receipts']];keys=[k for r in rs for k in r['keys']]
 native_groups[spacing]=dict(sequences=len(rs),keys=len(keys),accepted_complete=sum(x['accepted'] and x['complete'] for x in receipts),incorrect_complete=sum(x['accepted'] and x['complete'] and not x['complete_correct'] for x in receipts),accepted_errors=[x for x in receipts if x['accepted'] and x['error']],stale_rejected=sum(not x['accepted'] for x in receipts),invalid_sequences=sum(r['invalid'] for r in rs))
out=dict(candidate='6ff54a7e14534e10472e6e9978827b7a828c50f7',cross_head=cross,cross_head_all_pass=len(cross)==576 and all(not x['different_fields'] and x['old_status']==x['new_status']=='done' for x in cross),legacy_v2=schemas,preexisting_schema_differences=[x for x in schemas if x['different_fields']],actual_interrupt_all_pass=intr['all_pass'],actual_interrupt_cases=len(intr['records']),worker_all_pass=w['all_pass'],native_stress=native_groups,worker_first=w['first_new_queries'],worker_explicit_error_received=w['explicit_error_received'],worker_recovered_after_error=w['currentquery_recovered_after_error'])
r=load('correctness6ff-pty');log=D+'/perf-correctness6ff-pty.log';draws=frames(log);out['pty_failure']=r.get('failure');out['pty_checks']=r.get('checks',[]);out['pty_notices']=sorted({x['notice'] for x in draws if x.get('notice') and x['notice'].startswith('History search failed')});out['pty_error_events']=[]
for path in [log+'.1',log]:
 if os.path.exists(path):out['pty_error_events'] += [l.strip() for l in open(path,errors='replace') if ' bench-search-error ' in l or (' provider failed for ' in l)]
if not r.get('failure'):
 truth=completed_truth(draws);rows=measure(r['keys'],draws,truth)
 for row,key in zip(rows,r['keys']):
  row.update(key);q=row['state'];fs=[f for f in draws if int(row['t_ms'])<=f['t_ms']<int(row['end_ms']) and f['filter']==q]
  row['false_complete_empty']=bool(truth[q]) and any(f.get('current') and f.get('complete') and not f['top'] for f in fs)
  row['incomplete_empty_current']=bool(truth[q]) and any(f.get('current') and f.get('answered')==q and not f.get('complete') and not f['top'] for f in fs)
 groups=collections.defaultdict(list)
 for row in rows:
  groups[row['mode']].append(row)
  if len(row['state'].strip())>=3:groups[row['mode']+':search-only'].append(row)
 out['pty_groups']={k:dict(keys=len(rs),first_meaningful=stats([x['meaningful_ms'] for x in rs]),complete=stats([x['final_ms'] for x in rs]),skipped=sum(x['skipped'] for x in rs),false_complete_empty=sum(x['false_complete_empty'] for x in rs),incomplete_empty_current=sum(x['incomplete_empty_current'] for x in rs),replacements=sum(x['replacements'] for x in rs),selected_replacements=sum(x['selected_replacements'] for x in rs)) for k,rs in groups.items()}
 out['pty_rows']=rows;out['popup_heights']=dict(collections.Counter(s['rows'] for s in r['screens']));out['ui_busy_ms']=(r['perf']['busy_ms'] if isinstance(r['perf']['busy_ms'],dict) else stats(r['perf']['busy_ms']));out['draw_ms']=(r['perf']['draw'] if isinstance(r['perf']['draw'],dict) else stats(r['perf']['draw']));out['app_rss_mb']=max([x.get('rss_kb',0) for x in r['samples']],default=0)/1024;out['harness_rss_mb']=max([x.get('harness_rss_kb',0) for x in r['samples']],default=0)/1024;out['provider_db_fds']=sorted({p for x in r['samples'] for p in x.get('db_fds',[])})
json.dump(out,open(D+'/correctness6ff-analysis.json','w'),indent=1)
print('native_all',out['actual_interrupt_all_pass'],out['worker_all_pass'],'cross576',out['cross_head_all_pass'],'preexisting',out['preexisting_schema_differences']);print('nativefirst',out['worker_first']);print('nativestress',out['native_stress']);print('ptyfailure',out['pty_failure'],'notices',out['pty_notices'],'errors',out['pty_error_events']);print('checks',[{k:v for k,v in c.items() if k in ['query','selected_stable','enter_correct','stale_enter_refused']} for c in out['pty_checks']])
for k,v in out.get('pty_groups',{}).items():
 if 'search-only' in k and not k.startswith('calibration'):print(k,v)
print('heights',out.get('popup_heights'),'ui_busy',out.get('ui_busy_ms'),'draw',out.get('draw_ms'),'fds',out.get('provider_db_fds'))

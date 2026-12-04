import json,os
D=os.path.join(os.path.dirname(__file__),'results');a=json.load(open(D+'/focus041-analysis.json'))
def tri(v):
 return ' / '.join('none' if v[k] is None else f'{v[k]:.2f}' for k in ['p50','p95','max'])+' (n='+str(v['n'])+')'
lines=['# FOCUS041 detailed tables','','Milliseconds, p50 / p95 / max. New is exact041df3995ed89bbef5ec4d1f75558f0c7328112c; old79b170c.','', '## Isolated worker receipts','','| phase / query | old first eligible | new first eligible | old complete | new complete |','|---|---|---|---|---|']
for k in a['old']['worker']:
 x,y=a['old']['worker'][k],a['new']['worker'][k];lines.append('| '+k+' | '+tri(x['first'])+' | '+tri(y['first'])+' | '+tri(x['complete'])+' | '+tri(y['complete'])+' |')
lines+=['','## Exact projected-empty chain','','| query | old first eligible | new first eligible | old complete | new complete |','|---|---|---|---|---|']
for k in a['old']['projected']:
 x,y=a['old']['projected'][k],a['new']['projected'][k];lines.append('| '+k+' | '+tri(x['first'])+' | '+tri(y['first'])+' | '+tri(x['complete'])+' | '+tri(y['complete'])+' |')
lines+=['','## Matched typing and cancellation','','Spacing0 is a burst and expected to coalesce. Other rows use18 inputs/sequence and3fresh workers,54inputs/spacing. CPU is process getrusage (includes collector/receipt JSON overhead), excludes final signatures, truth and teardown.','', '| source / spacing ms | first eligible | skipped / keys | final after last key | request call | CPU user | CPU system | wall | stale rejected / accepted |','|---|---|---|---|---|---|---|---|---|']
for v in ['old','new']:
 for k,r in a[v]['typing'].items():lines.append('| '+v+'/'+k+' | '+tri(r['first'])+' | '+str(r['skipped'])+'/'+str(r['keys'])+' | '+tri(r['final_after_last_key'])+' | '+tri(r['request_call'])+' | '+tri(r['cpu_user'])+' | '+tri(r['cpu_system'])+' | '+tri(r['wall'])+' | '+str(r['stale_receipts_rejected'])+'/'+str(r['stale_receipts_accepted'])+' |')
lines+=['','## Correctness comparison summary','',f"Cross-head worker final signatures (including snippets): {a['worker_all_pass']}; {len(a['worker_cross'])} requests compared.",f"Cross-head provider/schema/query signatures: {a['cross_head_recall_all_pass']}; {len(a['recall_cross'])} cases. Within-head legacy/v2 all-pass: {a['legacy_v2_all_pass']}; {len(a['legacy_v2'])} comparisons. The preexisting Codex environment divergence occurs once per source.",f"Typing final full metadata/snippet signatures match own truth: old{a['old']['typing_truth']},new{a['new']['typing_truth']}. Cross-head truth equal: {a['typing_cross_truth_equal']}.",'','Detailed failures and every comparison are retained in focus041-analysis.json, not omitted.']
open(os.path.join(os.path.dirname(__file__),'FOCUS041_TABLES.md'),'w').write('\n'.join(lines)+'\n')

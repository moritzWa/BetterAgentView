import json,os
D=os.path.join(os.path.dirname(__file__),'results');a=json.load(open(D+'/buffersff4-analysis.json'))
def tri(x):return ' / '.join('none' if x[k] is None else f'{x[k]:.2f}' for k in ['p50','p95','max'])+' (n='+str(x['n'])+')'
lines=['# BUFFERSFF4 detailed focused tables','','Old6ff54a7 versus exactff4d908. NoAPP/UI/migrationmatrix inthisphase.','', '## First-ever versus new needle on seeded retained readers','','Milliseconds p50/p95/max, RSS MiB. Eachqueryhasoneclocks-off andoneclocks-on sample; tinycountsarenotstablep95evidence.','', '| source / phase / query | first eligible | complete | current RSS MB |','|---|---|---|---|']
for v in ['old','new']:
 for k,r in a[v]['groups'].items():lines.append('| '+v+'/'+k+' | '+tri(r['first'])+' | '+tri(r['complete'])+' | '+tri(r['rss_mb'])+' |')
lines+=['','## Individual actual-method deep phase samples','','Snapshot/read-only/mmap path isproductioncode, withconditionalcfgtest-onlyInstantclocks. Offsamplehasnoper-rowclocks. SQLitecountersaredb_statusnotVFS/syscalls. Retainedrowsarenotvisiteddepth.','', '| source / phase / query / provider | total | SQLite step | text copy | ASCII lower | rank | retained / visited | mmap bytes | cache hit/miss |','|---|---|---|---|---|---|---|---|---|---|']
for v in ['old','new']:
 for k,r in a[v]['groups'].items():
  for sample in r['samples']:
   if not sample.get('trace'):continue
   for p in sample['phases']:
    if p['query']!=sample['query'] or p['limit']!=3000:continue
    name=os.path.basename(p['path']).split('-')[0]
    lines.append('| '+v+'/'+k+'/'+name+f" | {p['total_ms']:.3f} | {p['sqlite_step_ms']:.3f} | {p['text_copy_ms']:.3f} | {p['ascii_lower_ms']:.3f} | {p['rank_ms']:.3f} | {p['retained_rows']}/{p['visited_rows']} | {p['mmap_actual']} | {p['cache_hits']}/{p['cache_misses']} |")
lines+=['','## Matched actual rapid/typed input CPU and correctness','','CPUgetrusageincludestestcollector+signatureoverhead; notpureworkerCPU. 28queries/sequence,2sequences/spacing,nomodel/UI. Per-sequencems/RSSMiB.','', '| source / spacing ms | keys | accepted complete / wrong | CPU user | CPU system | wall | RSS MB |','|---|---|---|---|---|---|---|']
for v in ['old','new']:
 for k,r in a[v]['typed'].items():lines.append('| '+v+'/'+k+f" | {r['keys']} | {r['accepted_complete']}/{r['wrong_complete']} | "+tri(r['cpu_user_ms'])+' | '+tri(r['cpu_system_ms'])+' | '+tri(r['wall_ms'])+' | '+tri(r['rss_mb'])+' |')
lines+=['','## Exact80-request projected chain','','| source | first eligible ms | complete ms | nonempty/noeligible receipts | all final maps pass |','|---|---|---|---|---|']
for v in ['old','new']:
 r=a[v];lines.append('| '+v+' | '+tri(r['projected_first'])+' | '+tri(r['projected_complete'])+f" | {r['projected_nonempty_ineligible']} | {r['projected_all_pass']} |")
lines+=['',f"All80cross-head final signatures identical: {a['projected_cross_all_pass']}",'','## Full recall and scan-vs-owned correctness','',f"576crosshead fullsets/ranks/recency/snippets/fullorder/top10+orderedcandidateIDs equal: {a['cross_head_all_pass']}"]
for v in ['old','new']:lines+=[f"{v}: all fullfetch-vs-scan orderedcandidateIDs/fullmetadata/snippets and all576statuses pass: {a[v]['stream_recall_all_pass']}; realcancellationrootcases {a[v]['root_interrupt_cases']}, allpass {a[v]['root_interrupt_all_pass']}; worker/currentqueryprovidererrorrecovery pass {a[v]['worker_all_pass']}."]
lines+=['','Unchangedpreexistingschemadivergence, notnewregression:','', '~~~json',json.dumps(a['preexisting_schema_differences'],indent=2),'~~~']
open(os.path.join(os.path.dirname(__file__),'BUFFERSFF4_TABLES.md'),'w').write('\n'.join(lines)+'\n')

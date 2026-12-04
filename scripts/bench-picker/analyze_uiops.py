import pathlib,json,collections
D=pathlib.Path(__file__).parent/'results';allruns=[]
def metric(r):
 a,b=r['start'],r['end'];return dict(name=r['name'],start_ms=a['wall_ns']/1e6,end_ms=b['wall_ns']/1e6,wall_ms=(b['wall_ns']-a['wall_ns'])/1e6,cpu_ms=(b['cpu_ns']-a['cpu_ns'])/1e6,user_ms=(b['user_us']-a['user_us'])/1e3,sys_ms=(b['sys_us']-a['sys_us'])/1e3,nv=b['nv']-a['nv'],ni=b['ni']-a['ni'],bytes=r['bytes'],calls=r['calls'])
for run in json.load(open(D/'app-uiops-run-order.json')):
 label=run['label'];raw=json.load(open(D/(label+'.json')));key=raw['keys'][0]['t_ms']if raw.get('keys')else None;rows=[metric(json.loads(l))for l in (D/(label+'.jsonl')).read_text().splitlines()];envelopes=[r for r in rows if r['name']=='busy-envelope'];fs=raw.get('frames',[])
 for r in rows:r['relative_input_ms']=None if key is None else r['start_ms']-key
 for e in envelopes:
  e['operations']=[r for r in rows if r['name']not in ['busy-envelope','diagnostic-emission']and e['start_ms']<=r['start_ms']and r['end_ms']<=e['end_ms']]
  # IO end stamp represents accumulated durations, not an end-of-last-write timeline.
  e['top_operations']=sorted(e['operations'],key=lambda r:r['wall_ms'],reverse=True)[:12]
 first=next((f for f in fs if key and f['t_ms']>=int(key)and f.get('current')and f.get('filter')=='archiv lic'and f.get('display_needle')=='archiv lic'and any(m.get('history_match')and m.get('name')and m.get('cwd')and m.get('snippet')for m in f.get('top_metadata',[]))),None)
 cpus=[r['cpu_ms']for r in rows if r['cpu_ms']>0];em=[r for r in rows if r['name']=='diagnostic-emission']
 allruns.append(dict(label=label,failure=run['failure'],input_ms=key,first_proper_history_ms=first['t_ms']-key if first else None,first_proper_frame=first,initial_envelopes=[e for e in envelopes if key and e['start_ms']<=key+300 and e['end_ms']>=key-150],all_envelopes=envelopes,all_boundaries=rows,minimum_positive_boundary_cpu_ms=min(cpus)if cpus else None,diagnostic_emission=em,popup_rows=sorted(set(s['rows']for s in raw.get('screens',[]))),false_empty_screens=[s for s in raw.get('screens',[])if 'No matching'in s['text']]))
(D/'app-uiops-analysis.json').write_text(json.dumps(allruns,indent=2))
for r in allruns:
 print(r['label'],'failure',r['failure'],'history',r['first_proper_history_ms'],'cpuquantum',r['minimum_positive_boundary_cpu_ms'],'emissionmax',max((x['wall_ms']for x in r['diagnostic_emission']),default=None),'geometry',r['popup_rows'],'falseempty',len(r['false_empty_screens']))
 for e in r['initial_envelopes']:
  print('ENVELOPE',round(e['relative_input_ms'],3),'wall/cpu',e['wall_ms'],e['cpu_ms'],'switches',e['nv'],e['ni'])
  for o in e['top_operations'][:8]:print(' ',o['name'],'at',round(o['relative_input_ms'],3),'wall/cpu',o['wall_ms'],o['cpu_ms'],'calls/bytes',o['calls'],o['bytes'])

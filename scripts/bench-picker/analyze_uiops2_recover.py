import pathlib,json,collections
D=pathlib.Path(__file__).parent/'results';results=[]
for run in json.load(open(D/'app-uiops2exit-run-order.json')):
 label=run['label'];raw=json.load(open(D/(label+'.json')));key=raw.get('input_ms');p=D/(label+'-boundaries.json');rows=json.load(open(p))if p.exists()else[]
 def metric(r):
  a,b=r['start'],r['end'];return dict(name=r['name'],start_ms=a['wall_ns']/1e6,end_ms=b['wall_ns']/1e6,wall_ms=(b['wall_ns']-a['wall_ns'])/1e6,cpu_ms=(b['cpu_ns']-a['cpu_ns'])/1e6,relative_input_ms=a['wall_ns']/1e6-key if key else None,flags=r['flags'],indexed=r['indexed'],candidates=r['candidates'])
 rr=[metric(r)for r in rows];envelopes=[r for r in rr if r['name']=='busy-envelope'];frames=[r for r in rr if r['name']=='frame-state'];ready=[r for r in frames if r['flags']&15==15 and r['indexed']>0];final=[r for r in ready if r['flags']&32 and not r['flags']&16]
 for e in envelopes:e['operations']=[r for r in rr if r['name']not in ['busy-envelope','frame-state']and e['start_ms']<=r['start_ms']and r['end_ms']<=e['end_ms']]
 positive=[r['cpu_ms']for r in rr if r['cpu_ms']>0];out=dict(label=label,failure=raw.get('failure'),input_ms=key,measurement_end_ms=raw.get('measurement_end_ms'),first_current_indexed_frame=ready[0]if ready else None,first_complete_frame=final[0]if final else None,maximum_busy_ms=max((e['wall_ms']for e in envelopes),default=None),minimum_positive_cpu_ms=min(positive)if positive else None,boundary_records=len(rr),all_boundaries=rr,all_envelopes=envelopes,frame_states=frames,dump=raw.get('dump_receipt'),exit_time_dump_pass=raw.get('exit_time_dump_pass'),geometry=sorted(set(s['rows']for s in raw.get('screens',[]))),false_empty=[s for s in raw.get('screens',[])if 'No matching'in s['text']]);results.append(out)
 print(label,'failure',out['failure'],'records',len(rr),'dump',out['dump'],'geometry',out['geometry'],'falseempty',len(out['false_empty']))
 print('CURRENT',out['first_current_indexed_frame'],'FINAL',out['first_complete_frame'],'CPUquantum',out['minimum_positive_cpu_ms'])
 for e in envelopes:
  if e['wall_ms']>=8 or (key and e['start_ms']<=key<=e['end_ms']):
   print('ENVELOPE at',round(e['relative_input_ms'],3),'wall/CPU',round(e['wall_ms'],3),e['cpu_ms'])
   for op in sorted(e['operations'],key=lambda o:o['wall_ms'],reverse=True)[:10]:print(' ',op['name'],'at',round(op['relative_input_ms'],3),'wall/CPU',round(op['wall_ms'],4),op['cpu_ms'])
(D/'app-uiops2exit-analysis.json').write_text(json.dumps(results,indent=2))

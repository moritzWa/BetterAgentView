import pathlib,json,re,collections
from measure6ff import frames
D=pathlib.Path(__file__).parent/'results';out=[]
for item in json.load(open(D/'app-hit-run-order.json')):
 label=item['label'];raw=json.load(open(D/(label+'.json')));fs=frames(str(D/('perf-'+label+'.log')));start=raw['keys'][0]['t_ms'];q=raw['query'];events=[];counts=[];priority=[]
 for p in [D/('perf-'+label+'.log.1'),D/('perf-'+label+'.log')]:
  if not p.exists():continue
  for line in p.read_text().splitlines():
   t=int(line.split()[0])
   if ' bench-inventory-gate 'in line or ' picker-inventory-'in line:events.append(dict(t_ms=t,relative_input_ms=t-start,raw=line))
   if ' picker-hit-metadata 'in line:
    m=re.search(r'hits=(\d+) probes=(\d+) hydrated=(\d+)',line)
    counts.append(dict(t_ms=t,relative_input_ms=t-start,counts=list(map(int,m.groups()))if m else None,raw=line))
   if ' picker-priority-metadata 'in line:priority.append(dict(t_ms=t,relative_input_ms=t-start,raw=line))
 proper=[]
 for f in fs:
  if f['t_ms']<int(start)or f['filter']!=q or f.get('display_needle')!=q or not f.get('current'):continue
  rows=[r for r in f.get('top_metadata',[])if r.get('history_match')and r.get('has_restorable')and r.get('name')and r.get('cwd')and r.get('snippet')]
  if rows:proper.append(dict(frame=f,proper=rows,latency_ms=f['t_ms']-start))
 def find(token):return next((e for e in events if token in e['raw']),None)
 entry=find('global entered');release=find('global released');fresh_done=find(' picker-inventory-fresh-done ')
 held_fast=[r for r in proper if entry and release and entry['t_ms']<=r['frame']['t_ms']<release['t_ms'] and r['frame'].get('initial_loading')and not r['frame'].get('search_complete')]
 between=[f for f in fs if entry and release and entry['t_ms']<=f['t_ms']<release['t_ms']]
 forbidden=[e for e in events if entry and release and entry['t_ms']<e['t_ms']<release['t_ms']and any(s in e['raw']for s in ['picker-inventory-prepare','picker-inventory-provisional','picker-inventory-cached-ready','picker-inventory-late-catalog'])]
 eof=next((f for f in fs if f['t_ms']>=start and f['filter']==q and not f.get('initial_loading')),None)
 pin=next((c.get('pin')for c in raw.get('checks',[])if c.get('pin')),None);after=[f for f in raw.get('loading_frames',[])if pin and f['t_ms']>=pin['at_ms']]
 out.append(dict(label=label,identity=item['identity'],failure=item['failure'],proper_current_frames=proper,first_proper_ms=proper[0]['latency_ms']if proper else None,held_fast_proper_frames=held_fast,gate_events=raw.get('gate_events'),held_FAST_render_proof=raw.get('held_FAST_render_proof'),runtime_gate_events=events,metadata_query_counts=counts,priority_phase_events=priority,global_work_while_global_gate_held=forbidden,false_complete_global_held=[f for f in between if f.get('complete')or not f.get('initial_loading')],EOF_after_fresh_done=bool(eof and fresh_done and eof['t_ms']>=fresh_done['t_ms']),authority_pin=dict(pin=pin,drift=[f for f in after if f['selected']!=pin['id']],crossed_EOF=bool(pin and pin['still_loading']and eof and pin['at_ms']<eof['t_ms']))))
(D/'app-hit-proof.json').write_text(json.dumps(out,indent=2))

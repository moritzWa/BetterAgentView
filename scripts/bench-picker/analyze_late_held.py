"""Read-only causal held-fresh proof and low-overhead load attribution."""
import pathlib,json,re
from measure6ff import frames
D=pathlib.Path(__file__).parent/'results';out=[]
for item in json.load(open(D/'app-late-run-order.json')):
 label=item['label'];raw=json.load(open(D/(label+'.json')));query=raw['query'];start=raw['keys'][0]['t_ms'];fs=frames(str(D/('perf-'+label+'.log')));events=[]
 for p in [D/('perf-'+label+'.log.1'),D/('perf-'+label+'.log')]:
  if not p.exists():continue
  for l in p.read_text().splitlines():
   if any(' '+s+' 'in l for s in ['picker-inventory-list-start','picker-inventory-cached-ready','picker-inventory-late-catalog','bench-fresh-gate','picker-inventory-fresh-start','picker-inventory-fresh-done','picker-inventory-list','picker-inventory-seed','picker-inventory-provisional','picker-inventory-adopt','picker-inventory-received','picker-inventory-reject']):
    events.append(dict(t_ms=int(l.split()[0]),raw=l))
 def event(token):return next((e for e in events if token in e['raw']),None)
 entered=event('bench-fresh-gate entered');release=event('bench-fresh-gate released');done=event(' picker-inventory-fresh-done ')
 held=[f for f in fs if entered and release and entered['t_ms']<=f['t_ms']<release['t_ms'] and f['filter']==query]
 fast_history=[f for f in held if f.get('current') and f.get('display_needle')==query and f.get('history_top_ids') and not f.get('search_complete')]
 history=[f for f in held if f.get('display_needle')==query and f.get('history_top_ids')]
 current=[f for f in held if f.get('display_needle')==query and f.get('top') and (f.get('history_top_ids')or f.get('label_top_ids'))]
 falsecomplete=[f for f in held if f.get('complete')or not f.get('initial_loading')]
 eof=next((f for f in fs if f['t_ms']>=start and f['filter']==query and not f.get('initial_loading')),None)
 pin=next((c.get('pin')for c in raw.get('checks',[])if c.get('pin')),None)
 pin_frames=[f for f in raw.get('loading_frames',[])if pin and f['t_ms']>=pin['at_ms']]
 authority_pin=dict(pin=pin,frames_until_complete=len(pin_frames),drift=[f for f in pin_frames if f.get('selected')!=pin['id']],crossed_authoritative_EOF=bool(pin and pin.get('still_loading')and eof and pin['at_ms']<eof['t_ms']),note='Independent ID/authority-transition receipt; old growth>=128 predicate retained unchanged, not silently relabeled.')
 samples=raw.get('space_cpu_load_samples',[]);stats=[];last=None
 for row in samples:
  cpu=row.get('cpu','').splitlines();nums=list(map(int,cpu[0].split()[1:]))if cpu else []
  x=dict(t_ms=row['t_ms'],load=row.get('load'),observer_read_ms=row.get('observer_read_ns',0)/1e6,throttle=row.get('cpu_stat'),resolved_throttle=row.get('resolved_cpu.stat'),availability={k:v for k,v in row.items()if k.endswith('_unavailable')})
  if last and nums:
   d=[a-b for a,b in zip(nums,last)];total=sum(d);idle=sum(d[3:5]);x['cpu_busy_fraction_delta']=1-idle/total if total else None
  if nums:last=nums
  stats.append(x)
 out.append(dict(label=label,identity=item['identity'],gate_entered=entered,gate_released=release,fresh_done=done,gate_observer=raw.get('fresh_gate_observer'),held_frame_count=len(held),held_current_answer_count=len(current),held_fast_history_count=len(fast_history),first_held_fast_history=fast_history[0]if fast_history else None,held_history_frame_count=len(history),first_held_history=history[0]if history else None,first_held_current=current[0]if current else None,false_complete_while_held=falsecomplete,first_EOF=eof,EOF_after_fresh_done=bool(eof and done and eof['t_ms']>=done['t_ms']),phase_events=events,space_samples=stats,authority_selection=authority_pin,scope='250ms read-only observer begins before APP launch. /proc and cgroup availability explicit; no external-discovery causal claim without event overlap. All phase events retained, including preinput.'))
(D/'app-late-held.json').write_text(json.dumps(out,indent=2))

"""Read-only phase attribution for the exact matched APP proof. No runtime work."""
import json,pathlib,re
D=pathlib.Path(__file__).parent/'results'
order=json.load(open(D/'app-hit-run-order.json'));out=[]
for item in order:
 label=item['label'];raw=json.load(open(D/(label+'.json')));start=raw['keys'][0]['t_ms'];events=[]
 for p in [D/('perf-'+label+'.log.1'),D/('perf-'+label+'.log')]:
  if not p.exists():continue
  for line in p.read_text().splitlines():
   if not any((' '+s+' ') in line for s in ['picker-inventory-list-start','picker-inventory-cached-ready','picker-inventory-late-catalog','bench-inventory-gate','picker-hit-metadata','picker-priority-metadata','bench-fresh-gate','picker-inventory-provisional','picker-inventory-fresh-start','picker-inventory-fresh-done','picker-inventory-list','picker-inventory-seed','picker-inventory-prepare','picker-inventory-received','picker-inventory-adopt','picker-inventory-reject','picker-search','picker-warm']):continue
   try:t=int(line.split()[0])
   except ValueError:continue
   if t>start+2500:continue
   m=re.search(r'took=([0-9.]+)(ns|µs|ms|s)',line);cost=None
   if m:cost=float(m[1])*{'ns':.000001,'µs':.001,'ms':1,'s':1000}[m[2]]
   events.append(dict(at_ms=t,relative_input_ms=t-start,cost_ms=cost,raw=line))
 out.append(dict(label=label,identity=item['identity'],events=events,scope='Includes seed/open before input. Worker prepare is not UI cost. Adopt and seed are UI costs. All events retained, no inference from provider sums.'))
(D/'app-hit-phases.json').write_text(json.dumps(out,indent=2))

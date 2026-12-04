import pathlib,json,collections,math
D=pathlib.Path(__file__).parent/'results';runs=[]
for item in json.load(open(D/'app-threadcpu-run-order.json')):
 label=item['label'];raw=json.load(open(D/(label+'.json')));events=[];probes=[];bytes_=[];busy=[]
 for p in [D/('perf-'+label+'.log.1'),D/('perf-'+label+'.log')]:
  if not p.exists():continue
  for l in p.read_text().splitlines():
   if ' bench-threadcpu 'in l:x=json.loads(l[l.index(' {')+1:]);events.append(dict(t_ms=int(l.split()[0]),**x))
   if ' bench-cpu-probe 'in l:probes.append(json.loads(l[l.index(' {')+1:]))
   if ' bench-label-bytes 'in l:bytes_.append(l)
   if ' bench-busy 'in l:busy.append(l)
 processes=collections.defaultdict(lambda:dict(deltas=[],cmd='',states=set(),nice=set()));threads=collections.defaultdict(lambda:dict(deltas=[],states=set(),nice=set()));previous={};pt={}
 for row in raw['contention_samples']:
  for p in row['processes']:
   try:
    fs=p['stat'].rsplit(')',1)[1].split();ticks=int(fs[11])+int(fs[12]);s=processes[p['pid']];s['cmd']=p['cmd'];s['states'].add(fs[0]);s['nice'].add(int(fs[16]));old=previous.get(p['pid']);previous[p['pid']]=(row['t_ms'],ticks)
    if old:s['deltas'].append(dict(from_ms=old[0],to_ms=row['t_ms'],cpu_ticks=ticks-old[1]))
   except(IndexError,ValueError):pass
  for p in row['threads']:
   if 'stat'not in p:continue
   fs=p['stat'].rsplit(')',1)[1].split();ticks=int(fs[11])+int(fs[12]);s=threads[p['tid']];s['states'].add(fs[0]);s['nice'].add(int(fs[16]));old=pt.get(p['tid']);pt[p['tid']]=(row['t_ms'],ticks)
   if old:s['deltas'].append(dict(from_ms=old[0],to_ms=row['t_ms'],cpu_ticks=ticks-old[1]))
 def pack(items):return {str(k):{**v,'states':sorted(v['states']),'nice':sorted(v['nice']),'total_observed_cpu_ticks':sum(d['cpu_ticks']for d in v['deltas'])}for k,v in items.items()}
 full=[e for e in events if e['phase']=='prepare.total'and e['rows']==15315]
 runs.append(dict(label=label,identity=item['identity'],failure=item['failure'],clock_probes=probes,phase_events=events,full_prepare=full,UI_cpu_intervals_ge16=[e for e in events if e['phase']=='UI.busy_interval'and e['wall_ms']>=16],original_busy_receipts=busy,labelbytes_receipts=bytes_,process_contention=pack(processes),thread_contention=pack(threads),observer_samples=len(raw['contention_samples']),observer_max_wall_ms=max(s['observer_wall_ns']for s in raw['contention_samples'])/1e6,checks=raw['checks'],exports=raw['exports'],known_limits='CPU counters quantized10ms despite reported1ns. No perf/gdb or /proc stack/schedstat available. No highresolution stack sampling claim. Two fresh launches only; no heldfreshgate/no baselinevariant.'))
(D/'app-threadcpu-analysis.json').write_text(json.dumps(dict(runs=runs,build=json.load(open(D/'app-threadcpu-build.json')),aggregate_full_prepare_wall_ms=sum(e['wall_ms']for r in runs for e in r['full_prepare']),aggregate_full_prepare_cpu_ms=sum(e['thread_cpu_ms']for r in runs for e in r['full_prepare']),note='Nested phaseCPU must not be added to totalCPU. Quantization may make CPU>wall in short spans; zeroCPU is not proof of idle.'),indent=2))
for r in runs:
 print(r['label'],'failure',r['failure'],'fullprepare',[(round(e['wall_ms'],3),e['thread_cpu_ms'])for e in r['full_prepare']],'UI>=16',len(r['UI_cpu_intervals_ge16']))
 print('PROCESSCPU',sorted([(p['total_observed_cpu_ticks'],pid,p['cmd'])for pid,p in r['process_contention'].items()],reverse=True)[:6])
 print('THREADCPU',sorted([(p['total_observed_cpu_ticks'],tid,p['nice'],p['states'])for tid,p in r['thread_contention'].items()],reverse=True)[:8])

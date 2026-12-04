"""Strict current-query APP answer analysis. Does not execute APP or invent missing truth."""
import pathlib,json,math,re,collections
from measure6ff import frames,ascii_lower
D=pathlib.Path(__file__).parent/'results';order=json.load(open(D/'app-integrated-run-order.json'));runs=[];maps=collections.defaultdict(list)
def stat(xs):
 xs=sorted(x for x in xs if x is not None);return dict(n=len(xs),p50=xs[math.ceil(.5*len(xs))-1]if xs else None,p95=xs[math.ceil(.95*len(xs))-1]if xs else None,max=max(xs)if xs else None)
for item in order:
 label=item['label'];r=json.load(open(D/(label+'.json')));fs=frames(str(D/('perf-'+label+'.log')));keys=r.get('keys',[]);measure=[]
 for i,k in enumerate(keys):
  q=ascii_lower(k['state']);begin=k['t_ms'];end=k.get('end_ms',keys[i+1]['t_ms']if i+1<len(keys)else begin+30000);local=[f for f in fs if int(begin)<=f['t_ms']<end and ascii_lower(f['filter'])==q];display=[f for f in local if f.get('display_needle')==q]
  def latency(rows):return max(0,rows[0]['t_ms']-begin)if rows else None
  labels=[f for f in display if f.get('label_top_ids')];history=[f for f in display if f.get('history_top_ids')];good=[f for f in display if f.get('label_top_ids')or f.get('history_top_ids')];current=[f for f in display if f.get('current')and f.get('answered')==q and f['top']];final=[f for f in display if f.get('complete')and(f.get('answered')==q or len(q.strip())<3)];late=[f for f in display if f.get('late_history_match')and f.get('late_label_match')is False and f.get('late_position')is not None];rendered=[f for f in late if f.get('late_on_page')];eof=[f for f in local if not f.get('initial_loading')]
  measure.append(dict(**k,echo_ms=latency(local),first_label_ms=latency(labels),first_history_top_ms=latency(history),first_meaningful_ms=latency(good),generation_current_worker_ms=latency(current),complete_ms=latency(final),inventory_eof_ms=latency(eof),late_history_available_ms=latency(late),late_history_rendered_ms=latency(rendered),coalesced_or_no_meaningful=not bool(good),empty_frames=[f['t_ms']for f in local if not f['top']],top_changes=sum(a['top']!=b['top']for a,b in zip(local,local[1:]))))
 busy=[];providers=set()
 for path in [D/('perf-'+label+'.log.1'),D/('perf-'+label+'.log')]:
  if not path.exists():continue
  for line in path.read_text().splitlines():
   if ' picker-provider 'in line:
    for name,token in [('claude','claude-history-search-v2-'),('codex','codex-history-search-v2-'),('opencode','history-search-v2-49ae3dbe0efe6393')]:
     if token in line:providers.add(name)
   if ' bench-busy 'not in line:continue
   m=re.search(r'ms=([0-9.]+)',line)
   if not m:continue
   ms=float(m.group(1));end=int(line.split()[0]);overlap=any(x['begin_ms']<=end and x['end_ms']>=end-ms for x in r.get('exports',[]));busy.append(dict(end_ms=end,duration_ms=ms,diagnostic_export_overlap=overlap,raw=line))
 for x in r.get('exports',[]):
  if x['data'].get('map'):maps[x['data']['map']['query']].append(dict(label=label,**x['data']))
 rss=[];hwm=[]
 for x in r.get('process_samples',[]):
  for key,out in [('VmRSS',rss),('VmHWM',hwm)]:
   if x.get(key):out.append(int(x[key].split()[0]))
 runs.append(dict(label=label,identity=r.get('identity'),failure=r.get('failure'),provider_coverage={p:p in providers for p in ['claude','codex','opencode']},checks=r.get('checks'),keys=measure,typing={str(ms):dict(first=stat([x['first_meaningful_ms']for x in measure if x['mode']==f'typing-{ms}ms']),final=stat([x['complete_ms']for x in measure if x['mode']==f'typing-{ms}ms']),coalesced=sum(x['coalesced_or_no_meaningful']for x in measure if x['mode']==f'typing-{ms}ms'))for ms in [60,90,120]},popup_rows=dict(collections.Counter(s['rows']for s in r.get('screens',[]))),ui_intervals_ge16=[b for b in busy if b['duration_ms']>=16],observed_max_busy_ms=max((b['duration_ms']for b in busy),default=0),max_sampled_RSS_kB=max(rss)if rss else None,max_observed_VmHWM_kB=max(hwm)if hwm else None))
parity={q:dict(export_count=len(v),expected_export_count=16,complete_export_coverage=len(v)==16,all_metadata_snippet_maps_equal=len({x['map']['signature']for x in v})==1,all_choice_orders_equal=len({x['choice_order_sha256']for x in v})==1,records=v)for q,v in maps.items()};(D/'app-integrated-analysis.json').write_text(json.dumps(dict(runs=runs,expected_APP_cases=8,all_APP_cases_present=len(runs)==8,all_expected_query_exports_present=set(parity)=={'lead','archiv lic'}and all(p['complete_export_coverage']for p in parity.values()),full_parity=parity,note='RawPTY; first label/history/generationcurrent/fullEOF separated. All >=16ms intervals retained; diagnostic export overlaps attributed, not hidden. Fresh-reader notcachecold. n2 isolated samples do not establish robustp95.'),indent=2))

#!/usr/bin/env python3
import json,sys,os,collections,glob,re
from measure_next import frames,measure,completed_truth
from bench import pct,dur_ms

def stats(v):
 v=[max(0,x) for x in v if x is not None]
 return dict(n=len(v),p50=pct(v,50),p95=pct(v,95),max=max(v) if v else None)
def analyze(path):
 r=json.load(open(path));ds=frames(os.path.join(os.path.dirname(path),'perf-'+r['label']+'.log'))
 truth=completed_truth(ds)
 # Calibration is explicit-complete, not an empty fast-stage guess.
 rows=measure(r['keys'],ds,truth)
 for row,key in zip(rows,r['keys']):row.update(key)
 screens=r['screens']
 for row in rows:
  obs=[s for s in screens if row['t_ms']<=s['t_ms']<row['end_ms'] and (row['state'] in s['text'].split('\n')[1] if row['state'] else 'type a name' in s['text'])]
  row['pty_echo_ms']=min([s['t_ms']-row['t_ms'] for s in obs],default=None)
  row['false_empty']=bool(truth[row['state']]) and any('No sessions match' in s['text'] for s in obs)
  row['empty_partial_flash']=bool(truth[row['state']]) and any(not f['top'] and not f.get('complete') and f.get('answered')==row['state'] for f in ds if int(row['t_ms'])<=f['t_ms']<int(row['end_ms']) and f['filter']==row['state'])
 # Actual rebuild start/finish from phase logs, not a later visit to the same query.
 phases=r['perf'].get('phases',[]);migrated=r['perf'].get('migrated',[])
 starts=[m['t_ms']-dur_ms(re.search(r'in (\S+):',m['text']).group(1)) for m in migrated]
 start=min(starts,default=None);end=max([p['t_ms'] for p in migrated],default=None)
 for row in rows:
  row['migration_phase']='pre' if start is None or row['t_ms']<start else 'post' if end and row['t_ms']>=end else 'mid'
 out=dict(label=r['label'],groups={},migration_start_ms=start,migration_finish_ms=end,
          migration_wall_s=(end-r['launch_wall_ms'])/1000 if end else None)
 groups=collections.defaultdict(list)
 for row in rows:
  groups[row['mode']].append(row)
  if len(row['state'].strip())>=3:groups[row['mode']+':search-only'].append(row)
  if r['mode']=='migration':groups[row['migration_phase']+':'+row['mode']].append(row)
 for name,rs in groups.items():
  out['groups'][name]=dict(keys=len(rs),echo=stats([x['echo_ms'] for x in rs]),pty_echo=stats([x['pty_echo_ms'] for x in rs]),
   meaningful=stats([x['meaningful_ms'] for x in rs]),complete=stats([x['final_ms'] for x in rs]),
   skipped=sum(x['skipped'] for x in rs),replacements=sum(x['replacements'] for x in rs),reorders=sum(x['reorders'] for x in rs),
   selected_replacements=sum(x['selected_replacements'] for x in rs),false_empty=sum(x['false_empty'] for x in rs),empty_partial_flashes=sum(x['empty_partial_flash'] for x in rs))
 out['heights']=dict(collections.Counter(s['rows'] for s in screens))
 out['ui_busy']=r['perf']['busy_ms'];out['draw']=r['perf']['draw']
 out['app_rss_mb']=max([s.get('rss_kb',0) for s in r['samples']],default=0)/1024
 out['harness_rss_mb']=max([s.get('harness_rss_kb',0) for s in r['samples']],default=0)/1024
 out['opened_provider_indices']=sorted({p for s in r['samples'] for p in s.get('db_fds',[])})
 out['rows']=rows
 return out
if __name__=='__main__':
 for p in sys.argv[1:]:
  out=analyze(p);json.dump(out,open(p.replace('.json','-analysis.json'),'w'),indent=1)
  print(json.dumps({k:v for k,v in out.items() if k!='rows'},indent=1))

#!/usr/bin/env python3
import json,os,collections,glob
from analyze4 import analyze,stats
D=os.path.join(os.path.dirname(__file__),'results')
def load(label):
 path=os.path.join(D,label+'.json');r=analyze(path);json.dump(r,open(path.replace('.json','-analysis.json'),'w'),indent=1);return r
def triple(s):return f"{s['p50']:.1f} / {s['p95']:.1f} / {s['max']:.1f} (n={s['n']})" if s['n'] else 'none'
labels=['main4-'+p for p in ['cold','warm1','warm2']]+['fix4-'+p for p in ['cold','warm1','warm2']]+['fix4-latest-'+p for p in ['cold','warm1','warm2']]
runs={l:load(l) for l in labels}
lines=['## Per-pass measurements','', '| source/pass | isolated meaningful p50/p95/max ms | typing meaningful p50/p95/max ms | missing typing keys | burst complete p50/p95/max ms |','|---|---|---|---|---|']
for l,r in runs.items():
 g=r['groups'];lines.append(f"| {l} | {triple(g['isolated']['meaningful'])} | {triple(g['typing']['meaningful'])} | {g['typing']['skipped']}/{g['typing']['keys']} | {triple(g['burst']['complete'])} |")
lines+=['','## Combined warm measurements','']
for source in ['main4','fix4','fix4-latest']:
 rs=[row for pass_ in ['warm1','warm2'] for row in runs[source+'-'+pass_]['rows']]
 lines+=['### '+source,'','| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |','|---|---|---|---|---|---|']
 for mode in ['isolated','typing','burst','burst-backspace']:
  rows=[r for r in rs if r['mode']==mode]
  lines.append('| '+mode+' | '+' | '.join(triple(stats([r[f] for r in rows])) for f in ['echo_ms','meaningful_ms','final_ms'])+f" | {sum(r['skipped'] for r in rows)}/{len(rows)} | {sum(r['replacements'] for r in rows)} / {sum(r['reorders'] for r in rows)} / {sum(r['selected_replacements'] for r in rows)} |")
 lines.append('')
lines+=['## Actual migration on a2519de','']
m=load('fix4-latest-migration');raw=json.load(open(os.path.join(D,'fix4-latest-migration.json')))
lines += [f"Actual rebuild began {(m['migration_start_ms']-raw['launch_wall_ms'])/1000:.3f} s after launch. All three providers finished at +{m['migration_wall_s']:.3f} s.",'','| phase/mode | meaningful p50/p95/max ms | complete p50/p95/max ms | missing |','|---|---|---|---|']
for g,s in m['groups'].items():
 if g.startswith(('pre:','mid:','post:')):lines.append(f"| {g} | {triple(s['meaningful'])} | {triple(s['complete'])} | {s['skipped']}/{s['keys']} |")
lines+=['','The original migration run timed out in its post-swap tail because the observer did not follow perf-log rotation. The rebuild itself finished. Both log segments are preserved and analyzed. No app timeout is claimed. Separate post-migration cold and warm runs used the repaired observer.','']
lines+=['## Geometry, memory and empty partials','', '| pass | popup heights | app RSS MB | harness RSS MB | UI busy max ms | blank partial episodes / false No sessions match episodes |','|---|---|---|---|---|---|']
for l,r in list(runs.items())+[('fix4-latest-migration',m)]:
 groups=[g for name,g in r['groups'].items() if ':' not in name]
 lines.append(f"| {l} | {','.join(map(str,r['heights']))} | {r['app_rss_mb']:.1f} | {r['harness_rss_mb']:.1f} | {r['ui_busy']['max']} | {sum(g['empty_partial_flashes'] for g in groups)} / {sum(g['false_empty'] for g in groups)} |")
open(os.path.join(os.path.dirname(__file__),'TABLES4.md'),'w').write('\n'.join(lines)+'\n')

import json,pathlib,hashlib
from app_hit_native import run_one
R=pathlib.Path('/home/cua/bench/results');build=json.load(open(R/'app-hit-build.json'));targets=json.load(open(R/'app-native-targets.json'));records=[]
commits=dict(baseline='3390175fa947f30ec7e936fa922e48e462970f0c',integrated='190af1f20dd0326439e01b175e9dcec51e42ff3e')
for mode,order,queries in [('held',['baseline','integrated'],['lead','archiv lic']),('unheld',['integrated','baseline'],['archiv lic','lead'])]:
 for arm in order:
  b=build[arm];assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256']
  for q in queries:
   label=f'app-hit-{mode}-{arm}-{q.replace(" ","_")}';r=run_one(b['binary'],label,q,targets[q],dict(mode=mode,arm=arm,commit=commits[arm],**b));records.append(r);(R/'app-hit-run-order.json').write_text(json.dumps(records,indent=2))
if any(r['failure']for r in records):raise SystemExit('APP exception; all raw retained')

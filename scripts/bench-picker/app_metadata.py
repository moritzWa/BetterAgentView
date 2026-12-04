"""Two-arm exact baseline native0 vs integrated APP. Prepared until immutable integrated commit arrives."""
import argparse,json,pathlib,hashlib
from app_metadata_native import run_one
p=argparse.ArgumentParser();p.add_argument('--manifest',required=True);a=p.parse_args();m=json.load(open(a.manifest));arms=m['arms'];assert set(arms)=={'baseline','integrated'}
for arm,v in arms.items():
 assert len(v['commit'])==40 and all(c in '0123456789abcdef'for c in v['commit']);assert hashlib.sha256(pathlib.Path(v['binary']).read_bytes()).hexdigest()==v['sha256']
targets=json.load(open(m['targets']));records=[]
for repeat,order in enumerate([['baseline','integrated'],['integrated','baseline']]):
 for arm in order:
  for q in (['lead','archiv lic']if repeat==0 else ['archiv lic','lead']):
   label=f'app-metadata-{arm}-r{repeat}-{q.replace(" ","_")}';record=run_one(arms[arm]['binary'],label,q,targets[q],dict(arm=arm,repeat=repeat,**arms[arm]));records.append(record);pathlib.Path('/home/cua/bench/results/app-metadata-run-order.json').write_text(json.dumps(records,indent=2))
# Baseline's known inability to pin archiv lic before EOF is preserved, not an expected candidate failure.
if any(r['failure']or(not r['checks_pass']and r['identity']['arm']=='integrated')for r in records):raise SystemExit('APP exception or integrated checks failed; all raw retained')

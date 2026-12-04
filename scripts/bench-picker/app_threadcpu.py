import json,pathlib,hashlib
from app_threadcpu_native import run_one
R=pathlib.Path('/home/cua/bench/results');b=json.load(open(R/'app-threadcpu-build.json'));targets=json.load(open(R/'app-native-targets.json'));records=[]
assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256']
for q in ['lead','archiv lic']:
 label='app-threadcpu-'+q.replace(' ','_');records.append(run_one(b['binary'],label,q,targets[q],dict(commit='3390175fa947f30ec7e936fa922e48e462970f0c',diagnostic='boundarythreadCPU',**b)));(R/'app-threadcpu-run-order.json').write_text(json.dumps(records,indent=2))
if any(r['failure']for r in records):raise SystemExit('diagnostic APP exception; all raw retained')

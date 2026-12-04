import pathlib,tarfile,subprocess,json,hashlib
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');configs=[('baseline','3390175fa947f30ec7e936fa922e48e462970f0c','/Users/m/Code/agentview-app-hit-base'),('integrated','190af1f20dd0326439e01b175e9dcec51e42ff3e','/Users/m/Code/agentview-app-hit')];manifest={}
with tarfile.open(tmp/'app-hit-stage.tar','w')as t:
 for arm,commit,where in configs:
  root=pathlib.Path(where);arc=tmp/('app-hit-'+arm+'.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name);(D/('app-hit-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--','src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs'],cwd=root))
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:t.add(root/f,arcname='app-hit-'+arm+'/'+f)
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/picker_search.rs']:manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in ['build_app_hit.py','app_hit.py','app_hit_native.py','hit_gate_observer.py','metadata_observers.py','app_native.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','analyze_app_hit.py','job_app_hit.py','queryplan_hit.py']:t.add(D/f,arcname='app-hit-harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-hit-sources.json').write_text(json.dumps(manifest,indent=2))

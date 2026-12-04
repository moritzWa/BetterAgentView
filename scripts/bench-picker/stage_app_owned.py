import pathlib,tarfile,subprocess,json,hashlib
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');configs=[('baseline','c357e5dcb1a67f6c7d9b95af2c12e6c83e9f5522','/Users/m/Code/agentview-app-adopt'),('integrated','8efa3ba0a4fd8abb5773cedc7eae03f84d90d77a','/Users/m/Code/agentview-app-owned')];manifest={}
with tarfile.open(tmp/'app-owned-stage.tar','w')as t:
 for arm,commit,where in configs:
  root=pathlib.Path(where);arc=tmp/('app-owned-'+arm+'.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name);(D/('app-owned-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--','src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs'],cwd=root))
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:t.add(root/f,arcname='app-owned-'+arm+'/'+f)
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/picker_search.rs']:manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in ['build_app_owned.py','app_owned.py','app_native.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','analyze_app_owned.py','setup_run_app_owned.py']:t.add(D/f,arcname='app-owned-harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-owned-sources.json').write_text(json.dumps(manifest,indent=2))

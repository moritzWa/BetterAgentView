import pathlib,tarfile,subprocess,json,hashlib
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');configs=[('baseline','8efa3ba0a4fd8abb5773cedc7eae03f84d90d77a','/Users/m/Code/agentview-app-metadata-base'),('integrated','35326bb3ac455e280170b1f87c79647b46160b1a','/Users/m/Code/agentview-app-late')];manifest={}
with tarfile.open(tmp/'app-late-stage.tar','w')as t:
 for arm,commit,where in configs:
  root=pathlib.Path(where);arc=tmp/('app-late-'+arm+'.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name);(D/('app-late-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--','src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs'],cwd=root))
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:t.add(root/f,arcname='app-late-'+arm+'/'+f)
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/picker_search.rs']:manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in ['build_app_late.py','app_late.py','app_metadata_native.py','metadata_observers.py','app_native.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','analyze_app_late.py','setup_run_app_late.py']:t.add(D/f,arcname='app-late-harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-late-sources.json').write_text(json.dumps(manifest,indent=2))

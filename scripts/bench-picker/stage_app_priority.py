import pathlib,tarfile,subprocess,json,hashlib
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');configs=[('baseline','ab08c27b9ee21506a5e1b834172c77483fad880f','/Users/m/Code/agentview-app-integrated'),('integrated','1e6d57306c86f2690e3e1e7df736d85ceb10cf4f','/Users/m/Code/agentview-app-priority')];manifest={}
with tarfile.open(tmp/'app-priority-stage.tar','w')as t:
 for arm,commit,where in configs:
  root=pathlib.Path(where);arc=tmp/('app-priority-'+arm+'.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name);(D/('app-priority-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--','src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs'],cwd=root))
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:t.add(root/f,arcname='app-priority-'+arm+'/'+f)
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/picker_search.rs']:manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in ['build_app_priority.py','app_priority.py','app_native.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','analyze_app_priority.py','setup_run_app_priority.py']:t.add(D/f,arcname='app-priority-harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-priority-sources.json').write_text(json.dumps(manifest,indent=2))

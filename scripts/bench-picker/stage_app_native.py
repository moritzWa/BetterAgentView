import pathlib,tarfile,subprocess,json,hashlib
D=pathlib.Path(__file__).parent;manifest={};temp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');configs=[('fa8','fa8d3ae1834d530f566d274ad064da246a98acac','/Users/m/Code/agentview-app-native-fa8'),('native35','d156897a86b22bf7ad34d14b8fb7307277a622d0','/Users/m/Code/agentview-app-native35'),('native0','c1d5f9468d46d999d0dc043174921953a8c921b1','/Users/m/Code/agentview-app-native0')]
with tarfile.open(temp/'app-native-stage.tar','w')as t:
 for arm,commit,where in configs:
  root=pathlib.Path(where);archive=temp/('app-native-'+arm+'.tar');subprocess.check_call(['git','archive',commit,'-o',str(archive)],cwd=root);t.add(archive,arcname='app-native-'+arm+'.tar');(D/('app-native-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--','src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs'],cwd=root))
  for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:t.add(root/f,arcname='app-native-'+arm+'/'+f);manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in ['build_app_native.py','app_native.py','pick_app_native_targets.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py']:t.add(D/f,arcname='app-native-harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-native-sources.json').write_text(json.dumps(manifest,indent=2))

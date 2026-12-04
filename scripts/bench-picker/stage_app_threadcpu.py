import pathlib,subprocess,tarfile,json,hashlib
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');root=pathlib.Path('/Users/m/Code/agentview-app-threadcpu');arc=tmp/'app-threadcpu-source.tar';subprocess.check_call(['git','archive','3390175fa947f30ec7e936fa922e48e462970f0c','-o',str(arc)],cwd=root);files=['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/lib.rs','src/bench_thread_cpu.rs'];scripts=['build_app_threadcpu.py','app_threadcpu.py','app_threadcpu_native.py','threadcpu_observers.py','app_native.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py'];m={}
with tarfile.open(tmp/'app-threadcpu-stage.tar','w')as t:
 t.add(arc,arcname=arc.name)
 for f in files:t.add(root/f,arcname='source/'+f);m['source/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in scripts:t.add(D/f,arcname='harness/'+f);m['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-threadcpu-sources.json').write_text(json.dumps(m,indent=2));(D/'app-threadcpu-hooks.patch').write_bytes(subprocess.check_output(['git','diff','--']+files,cwd=root))

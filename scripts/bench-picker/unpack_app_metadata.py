import pathlib,subprocess,shutil,hashlib
home=pathlib.Path('/home/cua');stage=home/'app-metadata-stage';stage.mkdir(exist_ok=True);subprocess.check_call(['tar','-xf',str(home/'app-metadata-stage.tar'),'-C',str(stage)])
for arm in ['baseline','integrated']:
 root=home/('app-metadata-'+arm);root.mkdir(exist_ok=True);subprocess.check_call(['tar','-xf',str(stage/('app-metadata-'+arm+'.tar')),'-C',str(root)])
 for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:shutil.copy2(stage/('app-metadata-'+arm)/f,root/f);print(arm,f,hashlib.sha256((root/f).read_bytes()).hexdigest())

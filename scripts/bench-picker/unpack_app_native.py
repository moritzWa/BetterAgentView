import pathlib,subprocess,shutil,hashlib
home=pathlib.Path('/home/cua');stage=home/'app-native-stage';stage.mkdir(exist_ok=True);subprocess.check_call(['tar','-xf',str(home/'app-native-stage.tar'),'-C',str(stage)])
for arm in ['fa8','native35','native0']:
 root=home/('app-native-'+arm);root.mkdir(exist_ok=True);subprocess.check_call(['tar','-xf',str(stage/('app-native-'+arm+'.tar')),'-C',str(root)])
 for f in ['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs']:shutil.copy2(stage/('app-native-'+arm)/f,root/f);print(arm,f,hashlib.sha256((root/f).read_bytes()).hexdigest())

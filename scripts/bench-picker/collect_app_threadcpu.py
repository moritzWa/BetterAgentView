import pathlib,tarfile
R=pathlib.Path('/home/cua/bench/results');files=list(R.glob('app-threadcpu*'))+list(R.glob('perf-app-threadcpu*'))
with tarfile.open('/home/cua/app-threadcpu-evidence.tar','w')as t:
 for p in files:
  if p.is_file():t.add(p,arcname=p.name)
print(len(files))

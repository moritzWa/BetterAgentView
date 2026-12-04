import pathlib,tarfile
r=pathlib.Path('/home/cua/bench/results');files=list(r.glob('app-adopt*'))+list(r.glob('perf-app-adopt*'))
with tarfile.open('/home/cua/app-adopt-evidence.tar','w')as t:
 for p in files:
  if p.is_file():t.add(p,arcname=p.name)
print(len(files))

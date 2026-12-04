import pathlib,tarfile
r=pathlib.Path('/home/cua/bench/results');files=list(r.glob('app-owned*'))+list(r.glob('perf-app-owned*'))
with tarfile.open('/home/cua/app-owned-evidence.tar','w')as t:
 for p in files:
  if p.is_file():t.add(p,arcname=p.name)
print(len(files))

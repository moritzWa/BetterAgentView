import pathlib,tarfile
r=pathlib.Path('/home/cua/bench/results');files=list(r.glob('app-bulk*'))+list(r.glob('perf-app-bulk*'))
with tarfile.open('/home/cua/app-bulk-evidence.tar','w')as t:
 for p in files:
  if p.is_file():t.add(p,arcname=p.name)
print(len(files))

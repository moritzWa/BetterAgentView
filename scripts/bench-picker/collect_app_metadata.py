import pathlib,tarfile
r=pathlib.Path('/home/cua/bench/results');files=list(r.glob('app-metadata*'))+list(r.glob('perf-app-metadata*'))
with tarfile.open('/home/cua/app-metadata-evidence.tar','w')as t:
 for p in files:
  if p.is_file():t.add(p,arcname=p.name)
print(len(files))

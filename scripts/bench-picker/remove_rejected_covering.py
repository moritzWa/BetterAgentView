import pathlib,json,os,time
paths=[('/home/cua/covering-payload/claude-history-search-v2-88ccc742ba945d29.db.lz4.db',180224),('/home/cua/covering-payload/codex-history-search-v2-e40aabef3a78e99e.db.lz4.db',111796224),('/home/cua/covering-payload/history-search-v2-49ae3dbe0efe6393.db.lz4.db',577101824)]
for name,size in paths:
 p=pathlib.Path(name);assert p.is_file() and not p.is_symlink();assert p.stat().st_size==size,(name,p.stat().st_size,size)
rows=[]
for name,size in paths:
 p=pathlib.Path(name);p.unlink();assert not p.exists();rows.append(dict(path=name,removed_logical_bytes=size))
out=dict(published_proof=['1ace13b','5c39786'],user_explicit_retention_decision=True,removed=rows,total_removed_logical_bytes=sum(x['removed_logical_bytes']for x in rows),other_cleanup=False,time=time.time());pathlib.Path('/home/cua/bench/results/covering-retention-cleanup.json').write_text(json.dumps(out,indent=2));print(json.dumps(out,indent=2))

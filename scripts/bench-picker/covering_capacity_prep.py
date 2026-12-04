import pathlib,sqlite3,json
root=pathlib.Path('/home/cua/.local/state/agentview');rows=[]
for p in root.glob('*v2*.db'):
 db=sqlite3.connect('file:'+str(p)+'?mode=ro',uri=True);db.execute('pragma query_only=1');hi=db.execute('select max(id) from documents').fetchone()[0];pages=db.execute('pragma page_count').fetchone()[0];size=db.execute('pragma page_size').fetchone()[0];rows.append(dict(path=str(p),file_bytes=p.stat().st_size,logical_bytes=pages*size,max_id=hi))
# Conservative envelope: FULL raw corpus <= existing index bytes; 2x index plus96B/max-id for codec/record/index/page overhead. Reserve another1GiB separately. No scratch built.
out=dict(indices=rows,conservative_cache_upper_bytes=2*sum(r['logical_bytes'] for r in rows)+96*sum(r['max_id'] or 0 for r in rows),reserve_bytes=1073741824,guest_statvfs_unusable=True)
pathlib.Path('/home/cua/bench/results/covering-capacity-prep.json').write_text(json.dumps(out,indent=2));print(out)

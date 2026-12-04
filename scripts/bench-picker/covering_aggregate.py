import pathlib,sqlite3,time,json,os
root=pathlib.Path('/home/cua/.local/state/agentview');rows=[]
for p in sorted(root.glob('*v2*.db')):
 db=sqlite3.connect('file:'+str(p)+'?mode=ro',uri=True);db.execute('pragma query_only=1');start=time.monotonic();db.set_progress_handler(lambda:time.monotonic()-start>120,10000)
 n,text,roots,largest=db.execute('SELECT COUNT(*),COALESCE(SUM(length(CAST(text AS BLOB))),0),COALESCE(SUM(length(CAST(root AS BLOB))),0),COALESCE(MAX(length(CAST(text AS BLOB))),0) FROM documents').fetchone();row=dict(path=str(p),count=n,text_bytes=text,root_bytes=roots,max_text_bytes=largest,wall_sec=time.monotonic()-start);rows.append(row);print(row,flush=True);db.close()
# Per-row LZ4 bound <=sumN+sumN/255+16*count, with rounding conservatively per row.
N=sum(r['text_bytes'] for r in rows);count=sum(r['count'] for r in rows);roots=sum(r['root_bytes'] for r in rows);compressed=N+N//255+17*count;required=2*(compressed+roots+96*count)+1073741824
out=dict(rows=rows,actual_count=count,total_text_bytes=N,total_root_bytes=roots,lz4_worst_bytes=compressed,required_bytes_with_1GiB_reserve=required,note='Requested 2x(codec bound + rootbytes +96B/actualrow) +1GiB. No compression or scratch build performed.')
p=pathlib.Path('/home/cua/bench/results/covering-aggregate.json');p.with_suffix('.json.tmp').write_text(json.dumps(out,indent=2));os.replace(p.with_suffix('.json.tmp'),p);print(out,flush=True)

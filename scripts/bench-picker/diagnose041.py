import sqlite3,json,hashlib,time
from pathlib import Path
root=Path('/home/cua/.local/state/agentview');q='environment';forms=[q]+[q[:i]+' '+q[i:] for i in range(4,len(q)-3)];fts=' OR '.join('"'+f+'"' for f in forms)
out={'query':'eNvIrOnMeNt','forms':forms,'fts_query':fts,'note':'Read-only candidate row-ID comparison only, no independent Rust rank recreation; limits3000 preserved.'};sets={}
for schema,file in [('legacy','codex-history-search-e40aabef3a78e99e.db'),('v2','codex-history-search-v2-e40aabef3a78e99e.db')]:
 db=sqlite3.connect('file:'+str(root/file)+'?mode=ro',uri=True);db.execute('pragma query_only=1');deadline=time.monotonic()+10;db.set_progress_handler(lambda:time.monotonic()>deadline,10000)
 groups=[]
 if schema=='legacy':
  rows=list(db.execute('select rowid from messages_fts where messages_fts match ? order by rowid desc limit 3000',(fts,)));groups.append({'filter':fts,'ids':[r[0] for r in rows]})
 else:
  for form in forms:
   conditions=' and '.join('text like ?' for _ in form.split());rows=list(db.execute('select rowid from messages_fts where '+conditions+' order by rowid desc limit 3000',tuple('%'+s+'%' for s in form.split())));groups.append({'filter':form,'ids':[r[0] for r in rows]})
 ids=set(i for g in groups for i in g['ids']);sets[schema]=ids;out[schema]={'count':len(ids),'filters':[{'filter':g['filter'],'rows':len(g['ids']),'min_rowid':min(g['ids']) if g['ids'] else None,'max_rowid':max(g['ids']) if g['ids'] else None} for g in groups]}
 db.close()
out['only_legacy']=sorted(sets['legacy']-sets['v2']);out['only_v2']=sorted(sets['v2']-sets['legacy'])
db=sqlite3.connect('file:'+str(root/'codex-history-search-v2-e40aabef3a78e99e.db')+'?mode=ro',uri=True)
out['v2_extra_rows']=[dict(rowid=id_,root=r[0],created_ms=r[1],text_sha256=hashlib.sha256(r[2].encode()).hexdigest()) for id_ in out['only_v2'] for r in db.execute('select root,created_ms,substr(text,1,20000) from documents where id=?',(id_,))]
Path('/home/cua/bench/results/focus041-legacy-diagnosis.json').write_text(json.dumps(out,indent=1));print(json.dumps({k:v for k,v in out.items() if k not in ['v2_extra_rows']},indent=1))

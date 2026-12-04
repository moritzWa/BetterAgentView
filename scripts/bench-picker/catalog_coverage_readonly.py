"""Single authorized read-only catalog coverage check. No search variant/mutation."""
import sqlite3,pathlib,json,time
paths=[('claude','claude-history-search-v2-88ccc742ba945d29.db',True),('codex','codex-history-search-v2-e40aabef3a78e99e.db',True),('opencode','history-search-v2-49ae3dbe0efe6393.db',False)];rows=[]
for provider,name,is_file in paths:
 p=pathlib.Path('/home/cua/.local/state/agentview')/name;before=p.stat();c=sqlite3.connect(p.as_uri()+'?mode=ro',uri=True);c.execute('PRAGMA query_only=ON');r=dict(provider=provider,path=str(p),is_file_index_from_runtime_constructor=is_file,size=before.st_size,mtime_ns=before.st_mtime_ns,schemas={},counts={},meta={})
 tables={x[0]for x in c.execute("SELECT name FROM sqlite_master WHERE type='table'")}
 for t in ['sessions','documents','file_catalog','meta']:
  if t not in tables:r['counts'][t]=None;continue
  r['schemas'][t]=[list(x)for x in c.execute('PRAGMA table_info('+t+')')];r['counts'][t]=c.execute('SELECT count(*) FROM '+t).fetchone()[0]
 if 'meta'in tables:r['meta']={str(k):v for k,v in c.execute('SELECT key,value FROM meta')}
 r['is_ready_refreshed_key']='refreshed'in r['meta'];r['catalog_generation_eligible']=is_file and r['is_ready_refreshed_key']
 if 'file_catalog'in tables:r['catalog_aggregates']=dict(zip(['rows','distinct_ids','nonempty_name','nonempty_cwd','sum_name_chars','sum_cwd_chars'],c.execute("SELECT count(*),count(DISTINCT id),sum(length(coalesce(name,''))>0),sum(length(coalesce(cwd,''))>0),sum(length(coalesce(name,''))),sum(length(coalesce(cwd,''))) FROM file_catalog").fetchone()))
 c.close();after=p.stat();r['source_size_mtime_unchanged']=before.st_size==after.st_size and before.st_mtime_ns==after.st_mtime_ns;rows.append(r)
result=dict(scope='single readonly coverage check; no document text returned, refresh/backfill/mutation forbidden',at_ms=time.time_ns()/1e6,indices=rows);p=pathlib.Path('/home/cua/bench/results/app-metadata-catalog-coverage.json');p.write_text(json.dumps(result,indent=2));print(json.dumps(result,indent=2))

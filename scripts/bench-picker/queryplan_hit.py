import pathlib,sqlite3,json
sql='SELECT c.name,c.cwd,c.updated_ms FROM documents d CROSS JOIN file_catalog c ON c.source=d.source WHERE d.id=?1 AND d.root=?2 AND c.id=?3'
out=[]
for name in ['claude-history-search-v2-88ccc742ba945d29.db','codex-history-search-v2-e40aabef3a78e99e.db']:
 p=pathlib.Path('/home/cua/.local/state/agentview')/name;c=sqlite3.connect(p.as_uri()+'?mode=ro',uri=True);c.execute('PRAGMA query_only=ON');plan=[list(r)for r in c.execute('EXPLAIN QUERY PLAN '+sql,(0,'',''))];out.append(dict(path=str(p),sql=sql,plan=plan,NO_SCAN=all('SCAN 'not in r[3]for r in plan),read_only=True));c.close()
pathlib.Path('/home/cua/bench/results/app-hit-query-plan.json').write_text(json.dumps(out,indent=2));assert all(x['NO_SCAN']for x in out)

import json,sqlite3,pathlib
root=pathlib.Path('/home/cua/.local/state/agentview');hidden=json.load(open(root/'hidden-sessions.json'))
print('hiddenkind',type(hidden).__name__)
ids={x['id'] for x in (hidden['sessions'] if isinstance(hidden,dict) else hidden)}
p=root/'codex-history-search-v2-e40aabef3a78e99e.db';db=sqlite3.connect('file:'+str(p)+'?mode=ro',uri=True);db.execute('pragma query_only=1');cols=[r[1] for r in db.execute('pragma table_info(file_catalog)')];print(cols)
rows=list(db.execute("select id,name from file_catalog where lower(name) like '%lead%' order by id desc limit 50"));print(rows[:5]);chosen=next((dict(id=id_,name=name) for id_,name in rows if id_ not in ids and 'codex:host:'+id_ not in ids),None)
assert chosen;chosen['full_id']='codex:host:'+chosen['id'];chosen['hidden_ids']=len(ids);chosen['catalog_lead_names_sampled']=len(rows);pathlib.Path('/home/cua/bench/results/fa8-late-target.json').write_text(json.dumps(chosen,indent=2));print('chosen',chosen)

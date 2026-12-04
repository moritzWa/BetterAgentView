"""RO target metadata prep, run only in the serialized approved APP slot, before all counterbalanced arms.
This warms shared caches; no cold-storage claim. No index mutation. Candidate proof is checked again in APP.
"""
import pathlib,sqlite3,json,re
root=pathlib.Path('/home/cua/.local/state/agentview');hidden={r['id']for r in json.load(open(root/'hidden-sessions.json'))['sessions']};path=root/'codex-history-search-v2-e40aabef3a78e99e.db';db=sqlite3.connect('file:'+str(path)+'?mode=ro',uri=True);db.execute('pragma query_only=1');catalog={r[0]:dict(id=r[0],name=r[1],cwd=r[2])for r in db.execute('select id,name,cwd from file_catalog')};out={}
fold=lambda s:s.translate(str.maketrans('ABCDEFGHIJKLMNOPQRSTUVWXYZ','abcdefghijklmnopqrstuvwxyz'))
for q in ['lead','archiv lic']:
 terms=q.split();where=' AND '.join('f.text LIKE ?'for _ in terms);sql='SELECT d.id,d.root,substr(f.text,1,20000) FROM messages_fts f JOIN documents d ON d.id=f.rowid WHERE '+where+' ORDER BY f.rowid DESC LIMIT 3000'
 for rowid,session,text in db.execute(sql,['%'+t+'%'for t in terms]):
  full=session if session.startswith('codex:')else'codex:host:'+session;bare=full.split(':')[-1];c=catalog.get(bare)
  if not c or full in hidden:continue
  prefix=fold(text);phrase=q in prefix;compound=''.join(q.split())in prefix
  words=re.findall(r'[^\W_]+',prefix);separate=all(any(w.startswith(t)for w in words)for t in terms)
  if not(phrase or compound or separate):continue
  label='\0'.join([c['name'],'Codex',full,c['cwd']])
  if q in fold(label):continue
  out[q]=dict(query=q,full_id=full,provider='Codex',catalog=c,source_rowid=rowid,metadata_label_contains_query=False,source_prefix_contains_exact_query=phrase,source_prefix_contains_compound=compound,source_prefix_word_starts_all_tokens=separate,absent_hidden=True,source_index=str(path));break
 assert q in out,('no true history-only late catalog target',q)
p=pathlib.Path('/home/cua/bench/results/app-native-targets.json');p.write_text(json.dumps(out,indent=2));print(json.dumps(out,indent=2))

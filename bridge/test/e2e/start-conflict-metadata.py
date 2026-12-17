"""Read-only full native session directory metadata export, never transcripts.
Usage: python3 this.py /actual/history-v1.db /owned/stage-prefix
The output contains ids/paths/timestamps only. Keep it private, not in git/cloud.
"""
import json,os,pathlib,sqlite3,sys
source=pathlib.Path(sys.argv[1]).resolve();prefix=pathlib.Path(sys.argv[2])
db=sqlite3.connect('file:'+str(source)+'?mode=ro',uri=True)
db.execute('BEGIN')
out={}
for table in ['session_v2','session']:
 if db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",(table,)).fetchone():
  columns=['id','directory','time_updated','time_archived']
  rows=db.execute('SELECT '+','.join(columns)+' FROM '+table).fetchall()
  out[table]=[dict(zip(columns,row)) for row in rows]
 else:out[table]=[]
db.rollback();db.close()
paths={row['directory'] for rows in out.values() for row in rows if row['directory']}
manifest={}
for path in sorted(paths):
 p=pathlib.Path(path).expanduser()
 manifest[path]=str(p.resolve()) if p.is_dir() else None
os.umask(0o077)
pathlib.Path(str(prefix)+'-metadata.json').write_text(json.dumps(out))
pathlib.Path(str(prefix)+'-filesystem.json').write_text(json.dumps(manifest))
print(json.dumps(dict(rows={k:len(v) for k,v in out.items()},unique_paths=len(paths),existing_paths=sum(v is not None for v in manifest.values()),scope='every session row, directory and timestamps only; no title or message content')))

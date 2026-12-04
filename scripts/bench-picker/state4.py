import sqlite3,glob,os,json
out={"indices":[],"processes":[]}
for p in sorted(glob.glob('/home/cua/.local/state/agentview/*history-search*.db')):
 db=sqlite3.connect('file:'+p+'?mode=ro',uri=True)
 d=dict(path=p,bytes=os.stat(p).st_size,sessions=db.execute('select count(*) from sessions').fetchone()[0],documents=db.execute('select count(*) from documents').fetchone()[0])
 if '-v2-' in p:
  d['meta']=db.execute('select * from meta').fetchall();d['triggers']=db.execute("select name from sqlite_master where type='trigger'").fetchall()
 out['indices'].append(d);db.close()
for p in glob.glob('/proc/[0-9]*/cmdline'):
 try:
  args=open(p,'rb').read().decode().split(chr(0))
  if any(os.path.basename(arg) in ['agentview','watch-mem.sh','guarded4.py','fix4.py','navigation4.py','navigation_next.py'] for arg in args):out['processes'].append(dict(proc=p,args=args))
 except OSError:pass
print(json.dumps(out,indent=1))

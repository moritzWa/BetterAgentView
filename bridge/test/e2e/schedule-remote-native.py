"""Disposable deterministic remote-MCP OpenCode client, separate receiver. No owner grant."""
import os,json,time,sys,subprocess as sp,signal,sqlite3,re,threading,base64,urllib.request,uuid
from pathlib import Path
from contextlib import ExitStack
sys.path.insert(0,'/tmp/bav/bridge/test/e2e')
NATIVE='/tmp/native/package/bin/opencode'
BASE=Path('/home/cua/schedule-remote-smoke')
CREDS=Path('/tmp/schedule-remote-credentials.json')
STEP=Path('/tmp/schedule-remote-next-step.json')
RESULT=Path('/tmp/schedule-remote-step-result.json')
os.umask(0o077)

if len(sys.argv)>1 and sys.argv[1]=='runner':
    import vm_environment as v
    class RemoteModel(v.Model):
        def do_POST(self):
            body=json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))))
            if not body.get('stream'):
                payload={'id':'fixture','object':'chat.completion','model':'echo','choices':[{'index':0,'message':{'role':'assistant','content':'Fixture title'},'finish_reason':'stop'}]}
                encoded=json.dumps(payload).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(encoded)));self.end_headers();self.wfile.write(encoded);return
            plan=json.loads(STEP.read_text())
            tools=body.get('tools',[]);messages=body.get('messages',[])
            names=[t.get('function',{}).get('name','') for t in tools]
            for name in ('snooze_session','set_session_reminder','cancel_session_reminder','unsnooze_session','list_session_reminders','schedule_operation_status','hide_session','unhide_session'):
                assert any(n.endswith('_'+name) for n in names),('tool not exposed to native runner',name)
            tool_messages=[m for m in messages if m.get('role')=='tool']
            function=None
            if not tool_messages:
                function=next((t['function']['name'] for t in tools if t.get('function',{}).get('name','').endswith('_'+plan['tool'])),None)
                assert function,('MCP tool not exposed',plan['tool'],[t.get('function',{}).get('name') for t in tools])
                delta={'role':'assistant','tool_calls':[{'index':0,'id':'call_remote_fixture','type':'function','function':{'name':function,'arguments':json.dumps(plan['args'])}}]}
                finish='tool_calls'
            else:
                RESULT.write_text(json.dumps(tool_messages[-1]['content']))
                delta={'role':'assistant','content':'REMOTE_STEP_DONE'};finish='stop'
            if not body.get('stream'):
                payload={'id':'fixture','object':'chat.completion','model':'echo','choices':[{'index':0,'message':{'role':'assistant','content':'Fixture title'},'finish_reason':'stop'}]}
                encoded=json.dumps(payload).encode();ctype='application/json'
            else:
                chunks=[{'id':'fixture','object':'chat.completion.chunk','model':'echo','choices':[{'index':0,'delta':delta,'finish_reason':None}]},{'id':'fixture','object':'chat.completion.chunk','model':'echo','choices':[{'index':0,'delta':{},'finish_reason':finish}]}]
                encoded=(''.join('data: '+json.dumps(c)+'\n\n' for c in chunks)+'data: [DONE]\n\n').encode();ctype='text/event-stream'
            self.send_response(200);self.send_header('Content-Type',ctype);self.send_header('Content-Length',str(len(encoded)));self.end_headers();self.wfile.write(encoded)
    v.Model=RemoteModel;v.serve();raise SystemExit()

assert CREDS.stat().st_mode & 0o777==0o600
credentials=json.loads(CREDS.read_text())
assert credentials['endpoint']=='https://agentvoice-private.moritzw.workers.dev'
assert credentials['device_id']!='main'
assert credentials['device_id']!=credentials['primary_source']['device_id']
assert credentials['expires_at']>int(time.time()*1000)
assert str(BASE)=='/home/cua/schedule-remote-smoke'
BASE.mkdir(mode=0o700,exist_ok=True)
required_tools={'snooze_session','set_session_reminder','cancel_session_reminder','unsnooze_session','list_session_reminders','schedule_operation_status','hide_session','unhide_session'}
tool_request=urllib.request.Request(credentials['endpoint']+'/mcp',data=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/list',params={})).encode(),headers={'Authorization':'Bearer '+credentials['reader_token'],'Content-Type':'application/json','Accept':'application/json, text/event-stream','User-Agent':'BetterAgentView-Schedule-E2E/1'})
with urllib.request.urlopen(tool_request,timeout=35) as response:advertised=json.load(response)['result']['tools']
assert required_tools.issubset({t['name'] for t in advertised})
(BASE/'advertised-tools.json').write_text(json.dumps([t['name'] for t in advertised],indent=2))
print('PASS tools/list advertises all six scheduling tools plus hide/unhide',flush=True)
receiver=BASE/'receiver';runner=BASE/'runner'
def env(root,port):
    excluded=('OPENCODE_','XDG_','AGENTVIEW_','AGENTVOICE_')
    out={k:v for k,v in os.environ.items() if not k.startswith(excluded)}
    return {**out,'AGENTVOICE_FIXTURE_ROOT':str(root),'AGENTVOICE_FIXTURE_PORT':str(port),'AGENTVOICE_MODEL_PORT':str(port+1),'AGENTVOICE_TEST_NATIVE_OPENCODE':NATIVE,'HOME':str(root),'BRIDGE_TEST_API_KEY':'fixture-no-real-key','MCP_TEST_TOKEN':credentials['reader_token']}

def api(port,path,body=None,method=None):
    headers={'Authorization':'Basic '+base64.b64encode(b'opencode:disposable-agentvoice-loopback-only').decode()}
    if body is not None:headers['Content-Type']='application/json'
    req=urllib.request.Request('http://127.0.0.1:'+str(port)+path,data=None if body is None else json.dumps(body).encode(),headers=headers,method=method)
    with urllib.request.urlopen(req,timeout=45) as response:
        raw=response.read()
        return json.loads(raw) if raw else {}

def wait(fn,label,timeout=75):
    deadline=time.monotonic()+timeout;last=None
    while time.monotonic()<deadline:
        try:
            last=fn()
            if last:return last
        except (urllib.error.URLError,ConnectionError):pass
        time.sleep(.1)
    raise AssertionError((label,last))

def create(port,title,path):
    return api(port,'/api/session',dict(title=title,location=dict(directory=str(path)),model=dict(providerID='fixture',id='echo')))['data']['id']

def messages(port,sid):return api(port,'/api/session/'+sid+'/message')['data']
def done(port,sid):return any('REMOTE_STEP_DONE' in json.dumps(m.get('content')) for m in messages(port,sid) if m['type']=='assistant')
def extract(value):
    if isinstance(value,str):
        try:return extract(json.loads(value))
        except json.JSONDecodeError:return value
    if isinstance(value,list):
        if len(value)==1:return extract(value[0])
        return value
    if isinstance(value,dict):
        if 'write_action' in value:return value
        if 'error' in value:return extract(value['error'].get('message',value['error']) if isinstance(value['error'],dict) else value['error'])
        if 'content' in value:return extract(value['content'])
        if value.get('type')=='text' and 'text' in value:return extract(value['text'])
    return value
results=[]
def remote(tool,args):
    RESULT.unlink(missing_ok=True)
    STEP.write_text(json.dumps(dict(tool=tool,args=args)))
    sid=create(31751,'Remote MCP '+tool,runner/'work')
    api(31751,'/api/session/'+sid+'/prompt',dict(text='Call the assigned deterministic remote MCP tool once, then acknowledge.',delivery='queue',resume=True))
    wait(lambda:done(31751,sid),tool)
    assert RESULT.exists(),tool
    raw=json.loads(RESULT.read_text());value=extract(raw)
    results.append(dict(tool=tool,args=args,result=value,runner_session_id=sid))
    (BASE/'results.json').write_text(json.dumps(results,indent=2))
    print('REMOTE_TOOL_PASS',tool,flush=True)
    return value

created=[]
with ExitStack() as cleanup:
    for root,port,command in [(receiver,31741,['python3','/tmp/bav/bridge/test/e2e/vm_environment.py','serve']),(runner,31751,['python3',__file__,'runner'])]:
        root.mkdir(mode=0o700,exist_ok=True)
        proc=sp.Popen(command,env=env(root,port),stdout=open(root/'environment.log','w'),stderr=sp.STDOUT)
        cleanup.callback(lambda proc=proc:(proc.terminate(),proc.wait(timeout=15)))
        wait(lambda port=port:api(port,'/api/info'),'server '+str(port))
    existing_db=receiver/'data/opencode/history-v1.db'
    created.extend(row[0] for row in sqlite3.connect(existing_db).execute('SELECT id FROM session_v2'))
    cfg=runner/'config/opencode.json';config=json.loads(cfg.read_text())
    config['permissions']=[dict(action='*',resource='*',effect='allow')]
    config['mcp']={'servers':{'bav-isolated':{'type':'remote','url':credentials['endpoint']+'/mcp','oauth':False,'headers':{'Authorization':'Bearer {env:MCP_TEST_TOKEN}','User-Agent':'BetterAgentView-Schedule-E2E/1'},'codemode':False}}}
    cfg.write_text(json.dumps(config))
    # Fresh sessions resolve the changed config; the server watches it.
    project=Path('/home/cua/Code/understand');project.mkdir(parents=True,exist_ok=True)
    hidden=Path('/home/cua/Code/remote-hidden-only');hidden.mkdir(parents=True,exist_ok=True)
    sid=create(31741,'Remote directory receiver fixture',project);created.append(sid)
    hs=create(31741,'Remote hidden directory fixture',hidden);created.append(hs)
    alias_project=Path('/home/cua/Code/agent-view');alias_project.mkdir(parents=True,exist_ok=True)
    created.append(create(31741,'Remote spoken-alias project fixture',alias_project))
    registry=receiver/'state/agentview';registry.mkdir(mode=0o700,exist_ok=True)
    hidden_ids=[row[0] for row in sqlite3.connect(existing_db).execute('SELECT id FROM session_v2 WHERE directory=?',(str(hidden),))]
    (registry/'hidden-sessions.json').write_text(json.dumps(dict(version=1,sessions=[dict(id='opencode:host:'+h,hidden_at_ms=int(time.time()*1000)) for h in hidden_ids])))
    api(31741,'/api/session/'+sid+'/prompt',dict(text='Remote smoke receiver initial fixture turn',delivery='queue',resume=True))
    wait(lambda:any(m['type']=='assistant' and m.get('content') for m in messages(31741,sid)),'seed reply')
    bridge=receiver/'bridge';bridge.mkdir(mode=0o700,exist_ok=True)
    db=receiver/'data/opencode/history-v1.db'
    (bridge/'config.json').write_text(json.dumps(dict(version=1,endpoint=credentials['endpoint'],device_id=credentials['device_id'],database_epoch=credentials['database_epoch'],database=str(db),opencode_bin=str(receiver/'opencode'),keychain_service='fixture-only',inode=db.stat().st_ino)))
    native_env={**env(receiver,31741),'XDG_STATE_HOME':str(receiver/'state'),'XDG_DATA_HOME':str(receiver/'data'),'XDG_CACHE_HOME':str(receiver/'cache'),'XDG_CONFIG_HOME':str(receiver/'config-home'),'OPENCODE_DB':str(db),'AGENTVIEW_OPENCODE_API':'v2','AGENTVIEW_OPENCODE_SERVICE_FILE':str(receiver/'service.json')}
    def bridge_call(command):return sp.check_output(['/tmp/bav-remote-fixture','--opencode-bin',str(receiver/'opencode'),'bridge','--state-dir',str(bridge),command],env=native_env,text=True,timeout=90)
    def sync():
        (bridge/'runtime-checked.json').unlink(missing_ok=True)
        return bridge_call('sync-once')
    scripts=receiver/'.claude/scripts';scripts.mkdir(parents=True,exist_ok=True)
    import shutil,datetime as dt
    for name in ('wake-later.py','opencode-message.py'):shutil.copyfile('/tmp/'+name,scripts/name)
    (receiver/'message-server.json').write_text(json.dumps(dict(username='opencode',password='disposable-agentvoice-loopback-only',port=31741,api='v2')))
    native_env['AGENTVIEW_OPENCODE_SERVER_RECORD']=str(receiver/'message-server.json')
    sync()
    try:
        full=remote('session_brief',dict(query='Remote directory receiver fixture'))['session']['id']
        assert full=='opencode:host:'+sid
        assert sid in json.dumps(remote('list_sessions',dict(query='Remote directory receiver fixture')))
        connection=sqlite3.connect(db)
        suffix=uuid.uuid4().hex
        def reminders():
            out=remote('list_session_reminders',dict(session_id=full,include_history=True,limit=30))
            assert out['snapshot'] and out['snapshot']['available'],out
            assert not out.get('next_cursor'),out
            return out['snapshot']['reminders']
        def change(tool,operation,**kwargs):
            params=dict(operation_id=operation+'_'+suffix,session_id=full,**kwargs)
            value=remote(tool,params);assert value['status']=='queued',value
            assert 'true' in bridge_call('deliver-once')
            state=remote('schedule_operation_status',dict(operation_id=params['operation_id']));assert state['status']=='applied',state
            assert remote(tool,params)['status']=='applied'
            assert 'false' in bridge_call('deliver-once')
            sync()
        assert reminders()==[]
        initial_ids={m['id'] for m in messages(31741,sid)}
        bad=remote('snooze_session',dict(operation_id='remote_bad_'+suffix,session_id=full,due_at='2099-12-01T10:00:00',text='Must reject timezone-less timestamp'))
        assert 'invalid_schedule_request' in json.dumps(bad),bad
        change('set_session_reminder','remote_create',duration_seconds=3600,text='Visible reminder')
        first=reminders()[0];assert not first['deferred']
        change('set_session_reminder','remote_update',reminder_id=first['reminder_id'],due_at=(dt.datetime.now(dt.timezone(dt.timedelta(hours=1)))+dt.timedelta(hours=2)).isoformat(),text='Updated reminder')
        assert reminders()[0]['text']=='Updated reminder'
        change('cancel_session_reminder','remote_cancel',reminder_id=first['reminder_id'])
        assert reminders()[0]['status']=='cancelled'
        api(31741,'/api/session/'+sid+'/prompt',dict(text='QA-SLOW remote scheduling does not interrupt native work',delivery='queue',resume=True))
        change('snooze_session','remote_snooze',duration_seconds=3600,text='Temporary snooze')
        wait(lambda:any('SLOW_DONE' in json.dumps(m.get('content')) for m in messages(31741,sid)),'native work completes while snoozed')
        print('PASS native slow tool/model work finished during remote snooze',flush=True)
        snooze=next(r for r in reminders() if r['status']=='pending');assert snooze['deferred']
        change('unsnooze_session','remote_keep')
        assert not next(r for r in reminders() if r['status']=='pending')['deferred']
        change('cancel_session_reminder','remote_cancel_snooze',reminder_id=snooze['reminder_id'])
        marker='REMOTE_SCHEDULE_NATIVE_WAKE_'+suffix
        change('snooze_session','remote_due',duration_seconds=15,text=marker)
        due=next(r for r in reminders() if r['status']=='pending')
        wait(lambda:dt.datetime.now(dt.timezone.utc)>=dt.datetime.fromisoformat(due['due_at']),'real wall-clock due',30)
        for _ in range(2):
            completed=sp.run(['python3',str(scripts/'wake-later.py'),'run'],env=native_env,capture_output=True,text=True,timeout=70)
            assert completed.returncode==0,(completed.stdout,completed.stderr)
        count=lambda:connection.execute("SELECT count(*) FROM session_message WHERE session_id=? AND type='user' AND json_extract(data,'$.text')=?",(sid,marker)).fetchone()[0]
        wait(lambda:count()==1,'exactly one native wake')
        sync()
        assert next(r for r in reminders() if r['reminder_id']==due['reminder_id'])['status']=='delivered'
        final_messages=messages(31741,sid)
        assert initial_ids.issubset({m['id'] for m in final_messages}),'native history removed'
        assert connection.execute("SELECT count(*) FROM session_message WHERE session_id=? AND type='user'",(sid,)).fetchone()[0]==3,'scheduling inserted an unexpected user input'
        print('PASS receiver native history preserved; exactly seed, explicit slow-work prompt and one wake input',flush=True)
        runner_db=sqlite3.connect(runner/'data/opencode/history-v1.db')
        records=runner_db.execute("SELECT message_id,data FROM session_part WHERE type='tool'").fetchall()
        assert len(records)==len(results),(len(records),len(results))
        for tool in ('list_session_reminders','snooze_session','set_session_reminder','cancel_session_reminder','unsnooze_session','schedule_operation_status'):
            assert any(tool in data for _,data in records),tool
        backup=sqlite3.connect(BASE/'runner-evidence.db');runner_db.backup(backup);backup.close();runner_db.close()
        print('PASS remote native MCP tool records',len(records),'separate receiver native wake marker inputs',count(),flush=True)
        connection.close()
    finally:
        for session in created:api(31741,'/api/session/'+session,None,'DELETE')
        sync()
        (BASE/'results.json').write_text(json.dumps(results,indent=2))
        print('CLEANUP own receiver sessions deleted+synced; native runner/receiver stop via ExitStack; parent must revoke scoped fixture credentials',flush=True)

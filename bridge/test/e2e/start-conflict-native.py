"""Real native remote-MCP runner and independent receiver, synthetic local model.
STARTQA_STAGE and STARTQA_CREDENTIALS are required; no production-owner grant.
Run from the isolated Linux stage only. Services always exit through ExitStack.
"""
import os,json,time,sys,subprocess as sp,sqlite3,base64,urllib.request,ssl,uuid,hashlib
from pathlib import Path
from contextlib import ExitStack
STAGE=Path(os.environ['STARTQA_STAGE']).resolve()
assert sys.platform=='linux' and STAGE.name.startswith('startqa-')
CREDS=Path(os.environ['STARTQA_CREDENTIALS'])
assert CREDS.stat().st_mode & 0o777==0o600
credentials=json.loads(CREDS.read_text())
assert credentials.get('primary_source',{}).get('device_id')!=credentials['device_id']
assert credentials['device_id'].startswith('startqa_')
assert credentials['expires_at']>int(time.time()*1000)
VARIANT=os.environ.get('STARTQA_VARIANT','candidate')
BASE=STAGE/os.environ.setdefault('STARTQA_RUN_NAME','run-'+VARIANT+'-'+uuid.uuid4().hex[:8])
TRUST=STAGE/'cert.pem' if credentials['endpoint'].startswith('https://127.') else Path('/etc/ssl/certs/ca-certificates.crt')
NATIVE=STAGE/'native-opencode'
STEP=BASE/'next-step.json';RESULT=BASE/'step-result.json'
sys.path.insert(0,str(STAGE/'bridge/test/e2e'))
os.umask(0o077)
if len(sys.argv)>1 and sys.argv[1]=='runner':
 import vm_environment as v
 class RemoteModel(v.Model):
  def do_POST(self):
   body=json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))))
   if not body.get('stream'):
    payload={'id':'fixture','object':'chat.completion','model':'echo','choices':[{'index':0,'message':{'role':'assistant','content':'Fixture title'},'finish_reason':'stop'}]}
    encoded=json.dumps(payload).encode();ctype='application/json'
   else:
    plan=json.loads(STEP.read_text());tools=body.get('tools',[]);messages=body.get('messages',[])
    tool_messages=[m for m in messages if m.get('role')=='tool']
    if not tool_messages:
     function=next((t['function']['name'] for t in tools if t.get('function',{}).get('name','').endswith('_'+plan['tool'])),None)
     assert function,('MCP tool not exposed',plan['tool'],[t.get('function',{}).get('name') for t in tools])
     delta={'role':'assistant','tool_calls':[{'index':0,'id':'call_startqa','type':'function','function':{'name':function,'arguments':json.dumps(plan['args'])}}]};finish='tool_calls'
    else:
     RESULT.write_text(json.dumps(tool_messages[-1]['content']))
     delta={'role':'assistant','content':'REMOTE_STEP_DONE'};finish='stop'
    chunks=[{'id':'fixture','object':'chat.completion.chunk','model':'echo','choices':[{'index':0,'delta':delta,'finish_reason':None}]},{'id':'fixture','object':'chat.completion.chunk','model':'echo','choices':[{'index':0,'delta':{},'finish_reason':finish}]}]
    encoded=(''.join('data: '+json.dumps(c)+'\n\n' for c in chunks)+'data: [DONE]\n\n').encode();ctype='text/event-stream'
   self.send_response(200);self.send_header('Content-Type',ctype);self.send_header('Content-Length',str(len(encoded)));self.end_headers();self.wfile.write(encoded)
 v.Model=RemoteModel;v.serve();raise SystemExit()

BASE.mkdir(mode=0o700)
receiver=BASE/'receiver';runner=BASE/'runner'
def env(root,port):
 excluded=('OPENCODE_','XDG_','AGENTVIEW_','AGENTVOICE_')
 out={k:v for k,v in os.environ.items() if not k.startswith(excluded)}
 return {**out,'AGENTVOICE_FIXTURE_ROOT':str(root),'AGENTVOICE_FIXTURE_PORT':str(port),'AGENTVOICE_MODEL_PORT':str(port+1),'AGENTVOICE_TEST_NATIVE_OPENCODE':str(NATIVE),'HOME':str(root),'BRIDGE_TEST_API_KEY':'fixture-no-real-key','MCP_TEST_TOKEN':credentials['reader_token'],'NODE_EXTRA_CA_CERTS':str(TRUST),'SSL_CERT_FILE':str(TRUST)}
def api(port,path,body=None,method=None):
 headers={'Authorization':'Basic '+base64.b64encode(b'opencode:disposable-agentvoice-loopback-only').decode()}
 if body is not None:headers['Content-Type']='application/json'
 req=urllib.request.Request('http://127.0.0.1:'+str(port)+path,data=None if body is None else json.dumps(body).encode(),headers=headers,method=method)
 with urllib.request.urlopen(req,timeout=45) as response:
  raw=response.read();return json.loads(raw) if raw else {}
def wait(fn,label,timeout=75):
 deadline=time.monotonic()+timeout;last=None
 while time.monotonic()<deadline:
  try:
   last=fn()
   if last:return last
  except (urllib.error.URLError,ConnectionError):pass
  time.sleep(.05)
 raise AssertionError((label,last))
def create(port,title,path):
 return api(port,'/api/session',dict(title=title,location=dict(directory=str(path)),model=dict(providerID='fixture',id='echo')))['data']['id']
def messages(port,sid):return api(port,'/api/session/'+sid+'/message')['data']
def done(port,sid):return any('REMOTE_STEP_DONE' in json.dumps(m.get('content')) for m in messages(port,sid) if m['type']=='assistant')
def extract(value):
 if isinstance(value,str):
  try:return extract(json.loads(value))
  except json.JSONDecodeError:return value
 if isinstance(value,list):return extract(value[0]) if len(value)==1 else value
 if isinstance(value,dict):
  if 'write_action' in value:return value
  if 'error' in value:return extract(value['error'].get('message',value['error']) if isinstance(value['error'],dict) else value['error'])
  if 'content' in value:return extract(value['content'])
  if value.get('type')=='text' and 'text' in value:return extract(value['text'])
 return value
results=[];timings=[]
def remote(tool,args):
 RESULT.unlink(missing_ok=True);STEP.write_text(json.dumps(dict(tool=tool,args=args)))
 sid=create(32751,'Start QA '+tool,runner/'work')
 begin=time.monotonic()
 api(32751,'/api/session/'+sid+'/prompt',dict(text='Call the assigned deterministic remote MCP tool once, then acknowledge.',delivery='queue',resume=True))
 wait(lambda:done(32751,sid),tool)
 assert RESULT.exists(),tool
 value=extract(json.loads(RESULT.read_text()))
 results.append(dict(tool=tool,args=args,result=value,runner_session_id=sid,elapsed_ms=(time.monotonic()-begin)*1000))
 (BASE/'results.json').write_text(json.dumps(results,indent=2))
 return value
def direct(tool,args):
 context=ssl.create_default_context(cafile=str(TRUST)) if credentials['endpoint'].startswith('https://127.') else None
 req=urllib.request.Request(credentials['endpoint']+'/mcp',data=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=tool,arguments=args))).encode(),headers={'Authorization':'Bearer '+credentials['reader_token'],'Content-Type':'application/json','Accept':'application/json, text/event-stream'})
 with urllib.request.urlopen(req,context=context,timeout=35) as response:
  out=json.load(response)
 return extract(out['result'])
with ExitStack() as cleanup:
 for root,port,command in [(receiver,32741,['python3',str(STAGE/'bridge/test/e2e/vm_environment.py'),'serve']),(runner,32751,['python3',__file__,'runner'])]:
  root.mkdir(mode=0o700)
  proc=sp.Popen(command,env=env(root,port),stdout=open(root/'environment.log','w'),stderr=sp.STDOUT)
  cleanup.callback(lambda proc=proc:(proc.terminate(),proc.wait(timeout=15)))
  wait(lambda port=port:api(port,'/api/info'),'server '+str(port))
 cfg=runner/'config/opencode.json';config=json.loads(cfg.read_text())
 config['permissions']=[dict(action='*',resource='*',effect='allow')]
 config['mcp']={'servers':{'bav-isolated':{'type':'remote','url':credentials['endpoint']+'/mcp','oauth':False,'headers':{'Authorization':'Bearer {env:MCP_TEST_TOKEN}'},'codemode':False}}}
 cfg.write_text(json.dumps(config))
 project=receiver/'Code/understand';project.mkdir(parents=True)
 seed=create(32741,'Start QA receiver',project)
 api(32741,'/api/session/'+seed+'/prompt',dict(text='Start QA seed',delivery='queue',resume=True))
 wait(lambda:any(m['type']=='assistant' and m.get('content') for m in messages(32741,seed)),'seed reply')
 bridge=receiver/'bridge';bridge.mkdir(mode=0o700)
 db=receiver/'data/opencode/history-v1.db'
 (bridge/'config.json').write_text(json.dumps(dict(version=1,endpoint=credentials['endpoint'],device_id=credentials['device_id'],database_epoch=credentials['database_epoch'],database=str(db),opencode_bin=str(receiver/'opencode'),keychain_service='fixture-only',inode=db.stat().st_ino)))
 native_env={**env(receiver,32741),'XDG_STATE_HOME':str(receiver/'state'),'XDG_DATA_HOME':str(receiver/'data'),'XDG_CACHE_HOME':str(receiver/'cache'),'XDG_CONFIG_HOME':str(receiver/'config-home'),'OPENCODE_DB':str(db),'AGENTVIEW_OPENCODE_API':'v2','AGENTVIEW_OPENCODE_SERVICE_FILE':str(receiver/'service.json'),'CURL_CA_BUNDLE':str(TRUST)}
 def bridge_call(command):
  return sp.check_output([str(STAGE/'target/debug/bav'),'--opencode-bin',str(receiver/'opencode'),'bridge','--state-dir',str(bridge),command],env=native_env,text=True,timeout=90)
 def start():
  return sp.check_output([str(STAGE/'target/debug/startqa-probe'),'start',str(bridge)],env=native_env,text=True,timeout=90)
 def sync():
  (bridge/'runtime-checked.json').unlink(missing_ok=True)
  return bridge_call('sync-once')
 connection=sqlite3.connect(db)
 try:
  sync()
  listed=remote('list_sessions',dict(query='Start QA receiver'))
  assert seed in json.dumps(listed),listed
  assert remote('list_frequent_directories',dict(query='understand'))['directories'][0]['path']==str(project)
  history=remote('read_session',dict(session_id='opencode:host:'+seed))
  marker='STARTQA_REMOTE_SEND_'+uuid.uuid4().hex
  send_args=dict(operation_id='send_'+uuid.uuid4().hex,session_id='opencode:host:'+seed,text=marker,base_cursor=int(history['cursor']),context=history['context'],confirmed=True)
  assert remote('send_session_message',send_args)['enqueued']
  assert remote('send_session_message',send_args)['enqueued']
  bridge_call('deliver-once');bridge_call('deliver-once')
  wait(lambda:connection.execute("SELECT count(*) FROM session_message WHERE session_id=? AND type='user' AND json_extract(data,'$.text')=?",(seed,marker)).fetchone()[0]==1,'one real native remote send')
  assert remote('message_status',dict(operation_id=send_args['operation_id']))['status']=='accepted'
  forms=['code/understand','Code/understand','~/Code/understand','understand','code/understand']
  suffix=uuid.uuid4().hex
  accepted=[]
  for i,directory in enumerate(forms):
   args=dict(operation_id='startqa_'+suffix+'_'+str(i),directory=directory,text='Identical start QA task')
   before=connection.execute('SELECT count(*) FROM session_v2').fetchone()[0]
   assert remote('start_session',args)['enqueued']
   assert remote('start_session',args)['enqueued']
   if i==0:
    early=remote('start_session',{**args,'text':'Different task with reused ID'})
    assert early['error']=='operation_id_conflict',early
    if VARIANT!='baseline':
     assert early['delivery_state']=='uncertain' and early['existing_start']['session_id'] is None,early
     assert early['existing_start']['status']=='queued',early
   begin=time.monotonic();start();start()
   status=remote('start_status',dict(operation_id=args['operation_id']))
   assert status['status']=='started',status
   sid=status['session_id'];accepted.append(sid)
   wait(lambda:connection.execute("SELECT count(*) FROM session_message WHERE session_id=? AND type='user' AND json_extract(data,'$.text')=?",(sid,args['text'])).fetchone()[0]==1,'exact task in real native history')
   assert connection.execute('SELECT directory FROM session_v2 WHERE id=?',(sid,)).fetchone()[0]==str(project)
   assert connection.execute('SELECT count(*) FROM session_v2').fetchone()[0]==before+1
   assert remote('start_session',args)['enqueued']
   start()
   conflict=remote('start_session',{**args,'text':'Different task with reused ID'})
   assert conflict['error']=='operation_id_conflict',conflict
   if VARIANT=='baseline':
    assert conflict['delivery_state']=='not_sent' and 'existing_start' not in conflict,conflict
   else:
    assert conflict['delivery_state']=='uncertain',conflict
    receipt=conflict['existing_start']
    assert receipt['status']=='started' and receipt['session_id']==sid,conflict
    assert receipt['directory']==directory and 'text' not in receipt,conflict
    assert 'Do not automatically' in conflict['next_step'],conflict
   start()
   assert connection.execute('SELECT count(*) FROM session_v2').fetchone()[0]==before+1
   timings.append(dict(path=directory,native_start_and_verification_ms=(time.monotonic()-begin)*1000))
   print('PASS',VARIANT,directory,'unique ID separate session, retries one prompt, conflict original receipt',flush=True)
   if i==0:
    changed=remote('start_session',{**args,'directory':'~/Code/understand','title':'Changed title'})
    assert changed['error']=='operation_id_conflict',changed
    if VARIANT!='baseline':assert changed['existing_start']['session_id']==sid,changed
  assert len(set(accepted))==len(forms)
  bad=remote('start_session',dict(operation_id='bad_'+suffix,directory='Code/../etc',text='Must reject traversal'))
  assert bad['write_action']=='start_session' and bad['delivery_state']=='not_sent',bad
  assert bad['error']=='invalid_directory',bad
  # Matched steady-state HTTPS request timings after native completion. Existing
  # receipt state is real, not synthetic; deterministic runner overhead excluded.
  samples={name:[] for name in ['new_request','exact_retry','conflict','status','directory_catalog']}
  args=dict(operation_id='startqa_'+suffix+'_0',directory=forms[0],text='Identical start QA task')
  cases=[('exact_retry','start_session',args),('conflict','start_session',{**args,'text':'different'}),('status','start_status',dict(operation_id=args['operation_id'])),('directory_catalog','list_frequent_directories',dict(query='understand'))]
  for iteration in range(0 if VARIANT=="deployed" else 41):
   bench_args=dict(operation_id='bench_'+suffix+'_'+str(iteration),directory='understand',text='Synthetic new request performance probe')
   begin=time.perf_counter();assert direct('start_session',bench_args)['enqueued'];elapsed=(time.perf_counter()-begin)*1000
   if iteration:samples['new_request'].append(elapsed)
   assert direct('cancel_start',dict(operation_id=bench_args['operation_id'],confirmed=True))['status']=='cancelled'
   for name,tool,params in cases if iteration%2==0 else reversed(cases):
    begin=time.perf_counter();direct(tool,params);elapsed=(time.perf_counter()-begin)*1000
    if iteration:samples[name].append(elapsed)
  parts=sqlite3.connect(runner/'data/opencode/history-v1.db')
  tool_count=parts.execute("SELECT count(*) FROM session_part WHERE type='tool'").fetchone()[0]
  assert tool_count==len(results),(tool_count,len(results))
  summary=dict(variant=VARIANT,native_tool_calls=tool_count,created_sessions=accepted,distinct_identical_tasks=True,exact_retry_prompt_count=1,latency_ms={name:dict(n=len(xs),p50=sorted(xs)[(len(xs)-1)//2],p95=sorted(xs)[int(len(xs)*.95)-1],max=max(xs)) for name,xs in samples.items() if xs},raw_timings_ms=samples,native_timings=timings,native_sha256=hashlib.sha256(NATIVE.read_bytes()).hexdigest())
  (STAGE/'evidence'/('summary-'+VARIANT+'.json')).write_text(json.dumps(summary,indent=2))
  (STAGE/'evidence'/('results-'+VARIANT+'.json')).write_text(json.dumps(results,indent=2))
  backup=sqlite3.connect(STAGE/'evidence'/('runner-'+VARIANT+'.db'));parts.backup(backup);backup.close();parts.close()
  print(json.dumps(summary),flush=True)
 finally:
  for (sid,) in connection.execute('SELECT id FROM session_v2').fetchall():api(32741,'/api/session/'+sid,None,'DELETE')
  sync()
  assert connection.execute('SELECT count(*) FROM session_v2').fetchone()[0]==0
  connection.close()
  print('CLEANUP receiver native sessions deleted, tombstones synced, own services stop',flush=True)

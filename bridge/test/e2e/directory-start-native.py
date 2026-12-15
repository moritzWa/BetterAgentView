"""Disposable Linux Space only. Reuses the loopback Worker fixture.
Real connector + real OpenCode; deterministic local model, no paid credentials.
BAV_START_PROBE is a fixture-only binary calling bridge::start_once.
"""
import os, json, sqlite3, ssl, subprocess as sp, tempfile, time, urllib.request
from pathlib import Path
from contextlib import ExitStack

assert Path('/tmp/bav-hidden-e2e-disposable-space').is_file()
os.umask(0o077)
P = Path(tempfile.mkdtemp(dir='/home/cua', prefix='directoryqa'))
bridge = P / 'bridge'
bridge.mkdir(mode=0o700)
(P/'state/agentview').mkdir(parents=True,mode=0o700)
store = P / 'data/opencode/history-v1.db'
os.environ.update(AGENTVOICE_FIXTURE_ROOT=str(P),
    AGENTVOICE_TEST_NATIVE_OPENCODE='/tmp/native/package/bin/opencode',
    AGENTVIEW_OPENCODE_API='v2', AGENTVIEW_OPENCODE_SERVICE_FILE=str(P/'service.json'),
    XDG_STATE_HOME=str(P/'state'), XDG_DATA_HOME=str(P/'data'),
    XDG_CACHE_HOME=str(P/'cache'), XDG_CONFIG_HOME=str(P/'config-home'),
    OPENCODE_DB=str(store), CURL_CA_BUNDLE='/tmp/cert.pem')
import vm_environment as v

origin = 'https://127.0.0.1:31844'
tls = ssl.create_default_context(cafile='/tmp/cert.pem')
reader = Path('/tmp/qa-reader.token').read_text()

def rpc(name, args):
    request = urllib.request.Request(origin+'/mcp', data=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=args))).encode(),
        headers={'Authorization':'Bearer '+reader,'Content-Type':'application/json','Accept':'application/json, text/event-stream'})
    out = json.load(urllib.request.urlopen(request,context=tls,timeout=30))['result']
    assert not out.get('isError'), out
    return json.loads(out['content'][0]['text'])

def wait(fn):
    end = time.monotonic()+30
    while time.monotonic()<end:
        try:
            result=fn()
            if result: return result
        except (ConnectionError, urllib.error.URLError): pass
        time.sleep(.1)
    raise AssertionError('native observation timed out')

def cli(*args):
    return sp.check_output([os.environ['BAV'],'--opencode-bin',str(P/'opencode'),*args],text=True,timeout=60)

with ExitStack() as cleanup:
    proc=sp.Popen(['python3',str(Path(__file__).with_name('vm_environment.py')),'serve'])
    cleanup.callback(lambda: (proc.terminate(),proc.wait(timeout=10)))
    wait(lambda: v.api('/api/info'))
    projects=['Code/understand','Code/agent-view','one/shared','two/shared','Code/Case','Code/case']
    seed_ids = {}
    for project in projects:
        path=Path.home()/project
        path.mkdir(parents=True,exist_ok=True)
        seed_ids[project] = v.api('/api/session',dict(title='Directory fixture',location=dict(directory=str(path)),model=dict(providerID='fixture',id='echo')))['data']['id']
    off_list = {}
    now = int(time.time()*1000)
    for kind in ['hidden', 'paused', 'scheduled']:
        project = 'Code/catalog-' + kind
        path = Path.home()/project
        path.mkdir(parents=True, exist_ok=True)
        sid = v.api('/api/session',dict(title='Catalog '+kind+' only',location=dict(directory=str(path)),model=dict(providerID='fixture',id='echo')))['data']['id']
        off_list[kind] = (sid, path)
        v.api('/api/session/'+sid+'/prompt',dict(text='Catalog fixture private preview '+kind,delivery='queue',resume=True))
        wait(lambda: any(m['type']=='assistant' and m.get('content') for m in v.api('/api/session/'+sid+'/message')['data']))
    registry = P/'state/agentview'
    (registry/'hidden-sessions.json').write_text(json.dumps(dict(version=1,sessions=[dict(id='opencode:host:'+off_list['hidden'][0],hidden_at_ms=now)])))
    (registry/'pinned-sessions.json').write_text(json.dumps(dict(version=1,sessions=[dict(id='opencode:host:'+off_list['paused'][0],pinned_at_ms=now)])))
    hold = registry/'holds/opencode'/off_list['scheduled'][0]
    hold.mkdir(parents=True,mode=0o700)
    (hold/'fixture-wake.json').write_text(json.dumps(dict(pid=os.getpid(),reason='wake-later fixture',expires_ms=now+3600_000,wake=dict(label='fixture future',text='Deterministic pending wake',due_ms=now+1800_000,deferred_at_ms=now+60_000))))
    (bridge/'config.json').write_text(json.dumps(dict(version=1,endpoint=origin,device_id='main',database_epoch='fixture',database=str(store),opencode_bin=str(P/'opencode'),keychain_service='agentview-bridge-'+32*'a',inode=store.stat().st_ino)))
    cli('bridge','--state-dir',str(bridge),'sync-once')
    if os.environ.get('BAV_DIRECTORY_ROLLBACK_TEST')=='1':
        legacy = rpc('list_frequent_directories',dict(query='Understand'))
        # The prior Worker predates the explicit partial-legacy semantics. Its
        # successful visible-only answer still says partial=false. The new
        # Worker/old-snapshot direction is a separate contract regression.
        assert legacy['partial'] is False and legacy['directories'][0]['path']==str(Path.home()/'Code/understand'),legacy
        visible = rpc('list_visible_sessions',dict(inventory=True))
        assert seed_ids['Code/understand'] in json.dumps(visible),visible
        assert off_list['hidden'][0] not in json.dumps(visible),visible
        assert visible.get('snapshot_state')!='unavailable',visible
        print('PASS new native connector -> prior Worker: sync accepted via catalog-strip fallback, owner view retained; prior Worker retains historical partial=false semantics',flush=True)
        raise SystemExit(0)
    directory_list=rpc('list_frequent_directories',dict(query='Understand'))
    assert directory_list['directories'][0]['path']==str(Path.home()/'Code/understand'), directory_list
    assert 'sessions' not in directory_list
    db=sqlite3.connect(store)
    visible = rpc('list_visible_sessions',dict(inventory=True))
    assert seed_ids['Code/understand'] in json.dumps(visible), visible
    for kind,(sid,path) in off_list.items():
        assert sid not in json.dumps(visible), (kind,visible)
        found = rpc('list_frequent_directories',dict(query='catalog-'+kind))
        assert found['partial'] is False and len(found['directories'])==1, found
        row = found['directories'][0]
        assert row['path']==str(path.resolve()), row
        assert {'catalog-'+kind,'catalog '+kind,'Code/catalog-'+kind,'~/Code/catalog-'+kind}.issubset(row['aliases']), row
        count,updated = db.execute('SELECT count(*),max(time_updated) FROM session_v2 WHERE directory=? AND time_archived IS NULL',(str(path),)).fetchone()
        assert row['session_count']==count==1 and row['last_used_at']==updated, (row,count,updated)
        assert not any(k in row for k in ['sessions','title','messages','recent_messages','preview']), row
        assert 'private preview' not in json.dumps(found), found
        print('PASS off-list catalog:',kind,row,flush=True)
    expanded = json.dumps(rpc('list_visible_sessions',dict(inventory=True,include_scheduled_and_paused=True)))
    assert off_list['paused'][0] in expanded and off_list['scheduled'][0] in expanded, expanded
    assert off_list['hidden'][0] not in expanded, expanded
    outside = Path(tempfile.mkdtemp(prefix='directory-outside-'))
    cleanup.callback(lambda: outside.rmdir())
    escape = Path.home()/'Code/directory-symlink-escape'
    escape.symlink_to(outside, target_is_directory=True)
    cleanup.callback(escape.unlink)
    secret_link = Path.home()/'Code/directory-secret-link'
    (Path.home()/'.ssh').mkdir(exist_ok=True)
    secret_link.symlink_to(Path.home()/'.ssh', target_is_directory=True)
    cleanup.callback(secret_link.unlink)
    invalid = Path.home()/'Code/directory-not-a-folder'
    invalid.write_text('fixture file, not directory')
    cleanup.callback(invalid.unlink)
    starts=[('code/understand','Code/understand'),('Code/understand','Code/understand'),('understand','Code/understand'),('~/Code/understand','Code/understand'),(str(Path.home()/'Code/understand'),'Code/understand'),('~/Code/Understand','Code/understand'),(str(Path.home()/'Code/UNDERSTAND'),'Code/understand'),('Understand','Code/understand'),('agent view','Code/agent-view'),('~/Code/Case','Code/Case')]
    starts.extend(('catalog-'+kind,'Code/catalog-'+kind) for kind in off_list)
    failures=[('shared','ambiguous_directory'),('code/CASE','ambiguous_directory'),('Code/CASE','ambiguous_directory'),('~/Code/CASE','ambiguous_directory'),('code/nonexistent','not_a_directory'),('~/Code/nonexistent','not_a_directory'),('nonexistent','not_a_directory'),('Code/../etc','cloud'),('~/../etc','cloud'),('~/.ssh','not_allowed'),('Code/directory-symlink-escape','not_allowed'),('Code/directory-secret-link','not_allowed'),('Code/directory-not-a-folder','not_a_directory')]
    (Path.home()/'.ssh').mkdir(exist_ok=True)
    for i,(directory,expected) in enumerate(starts+failures):
        args=dict(operation_id=f'directory_probe_{i}',directory=directory,text=f'Directory marker {i}')
        before=db.execute('SELECT count(*) FROM session_v2').fetchone()[0]
        if expected=='cloud':
            # The shape validator rejects traversal before the native queue.
            try: rpc('start_session',args)
            except AssertionError: pass
            else: raise AssertionError('traversal accepted')
            continue
        assert rpc('start_session',args)['enqueued']
        assert rpc('start_session',args)['enqueued']
        sp.run([os.environ['BAV_START_PROBE'],str(bridge)],check=True,timeout=60)
        status=rpc('start_status',dict(operation_id=args['operation_id']))
        if i<len(starts):
            assert status['status']=='started', status
            sid=status['session_id']
            actual=db.execute('SELECT directory FROM session_v2 WHERE id=?',(sid,)).fetchone()[0]
            assert actual==str(Path.home()/expected),(actual,expected)
            wait(lambda: db.execute("SELECT count(*) FROM session_message WHERE session_id=? AND type='user' AND json_extract(data,'$.text')=?",(sid,args['text'])).fetchone()[0]==1)
            assert db.execute('SELECT count(*) FROM session_v2').fetchone()[0]==before+1
            assert rpc('start_session',args)['enqueued']
            sp.run([os.environ['BAV_START_PROBE'],str(bridge)],check=True,timeout=60)
            assert db.execute('SELECT count(*) FROM session_v2').fetchone()[0]==before+1
        else:
            assert status['status']=='failed' and status['reason']==expected and status['session_id'] is None,status
            assert db.execute('SELECT count(*) FROM session_v2').fetchone()[0]==before
        print('PASS directory:',directory,expected,flush=True)
    print('PASS MCP -> connector -> native creation, canonical paths, exact-once prompts, ambiguity and security',flush=True)

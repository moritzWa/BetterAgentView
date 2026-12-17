"""Read-only remote MCP smoke. Never run before the parent deploy notification.

Host: python3 bridge/test/e2e/review-read-remote-native.py --deployed-version UUID
      --space local:getapp-dec15-lonf
Requires node dependencies and neonctl on host; native OpenCode in owned stage.
Production provisioning uses the established tool-contracts.mjs pattern only.
No messages/start/schedule MCP tools, owner consent, schema changes or '*' grants.
"""
import argparse
import base64
import json
import os
import re
from pathlib import Path
import signal
import sqlite3
import subprocess as sp
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from contextlib import ExitStack

STAGE = Path('/home/cua/mcp-review-remote')
ENDPOINT = 'https://agentvoice-private.moritzw.workers.dev'
PORTS = (31861, 31871)
os.umask(0o077)


def http(url, body=None, token=None, method=None):
    headers = {'User-Agent': 'BetterAgentView-Read-Smoke/1'}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    if body is not None:
        headers['Content-Type'] = 'application/json'
    req = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(), headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=40) as response:
            raw = response.read()
            return json.loads(raw) if raw else {}
    except urllib.error.HTTPError as error:
        try:
            code = json.loads(error.read()).get('error')
        except (ValueError, AttributeError):
            code = None
        safe = code if isinstance(code, str) and re.fullmatch(r'[a-z_]{1,80}', code) else 'non_json_or_unrecognized_error'
        raise RuntimeError(f'Fixture HTTP {error.code}; code={safe}; route={urllib.parse.urlsplit(url).path}') from None


def api(port, path, body=None, method=None):
    headers = {'Authorization': 'Basic ' + base64.b64encode(b'opencode:disposable-agentvoice-loopback-only').decode()}
    if body is not None:
        headers['Content-Type'] = 'application/json'
    req = urllib.request.Request(f'http://127.0.0.1:{port}' + path, data=None if body is None else json.dumps(body).encode(), headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=40) as response:
        raw = response.read()
        return json.loads(raw) if raw else {}


def wait(fn, label, seconds=80):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            value = fn()
            if value:
                return value
        except (urllib.error.URLError, ConnectionError):
            pass
        time.sleep(.1)
    raise AssertionError('Timed out: ' + label)


def unwrap(value):
    if isinstance(value, str):
        try:
            return unwrap(json.loads(value))
        except json.JSONDecodeError:
            return value
    if isinstance(value, list) and len(value) == 1:
        return unwrap(value[0])
    if isinstance(value, dict):
        if 'error' in value or 'state' in value or 'snapshot_state' in value:
            return value
        if value.get('type') == 'text':
            return unwrap(value['text'])
        if 'content' in value:
            return unwrap(value['content'])
    return value


def model_server():
    sys.path.insert(0, str(STAGE))
    import vm_environment as v

    class Model(v.Model):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers.get('Content-Length', 0))))
            plan = json.loads((STAGE / 'step.json').read_text()) if body.get('stream') else None
            tool_results = [m for m in body.get('messages', []) if m.get('role') == 'tool']
            finish = 'stop'
            delta = {'role': 'assistant', 'content': 'REMOTE_READ_STEP_DONE'}
            if plan and not tool_results:
                assert plan['tool'] in ('next_visible_session', 'list_visible_sessions')
                name = next(t['function']['name'] for t in body.get('tools', []) if t.get('function', {}).get('name', '').endswith('_' + plan['tool']))
                if plan.get('deny'):
                    # Initialization/tools discovery already succeeded. Revoke only
                    # our fixture reader before its actual native tools/call.
                    token = os.environ['MCP_TEST_TOKEN']
                    req = urllib.request.Request(ENDPOINT + '/revoke', data=urllib.parse.urlencode({'token': token}).encode(), headers={'User-Agent': 'BetterAgentView-Read-Smoke/1'}, method='POST')
                    with urllib.request.urlopen(req, timeout=30) as response:
                        assert response.status == 200
                delta = {'role': 'assistant', 'tool_calls': [{'index': 0, 'id': 'call_read_fixture', 'type': 'function', 'function': {'name': name, 'arguments': json.dumps(plan['args'])}}]}
                finish = 'tool_calls'
            if not body.get('stream'):
                output = {'id': 'fixture', 'object': 'chat.completion', 'model': 'echo', 'choices': [{'index': 0, 'message': delta, 'finish_reason': finish}]}
                data = json.dumps(output).encode()
                ctype = 'application/json'
            else:
                chunks = [{'id': 'fixture', 'object': 'chat.completion.chunk', 'model': 'echo', 'choices': [{'index': 0, 'delta': delta, 'finish_reason': None}]}, {'id': 'fixture', 'object': 'chat.completion.chunk', 'model': 'echo', 'choices': [{'index': 0, 'delta': {}, 'finish_reason': finish}]}]
                data = (''.join('data: ' + json.dumps(c) + '\n\n' for c in chunks) + 'data: [DONE]\n\n').encode()
                ctype = 'text/event-stream'
            self.send_response(200)
            self.send_header('Content-Type', ctype)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    v.Model = Model
    v.serve()


def vm_run():
    credentials_path = STAGE / 'credentials.json'
    assert credentials_path.stat().st_mode & 0o777 == 0o600
    creds = json.loads(credentials_path.read_text())
    assert creds['endpoint'] == ENDPOINT
    assert creds['device_id'].startswith('review_native_')
    assert creds['device_id'] != creds['primary_source']['device_id']
    assert creds['expires_at'] > time.time() * 1000
    receiver, runner = STAGE / 'receiver', STAGE / 'runner'
    native = STAGE / 'native/package/bin/opencode'
    assert native.is_file(), 'Prepare native OpenCode first'
    assert not receiver.exists() and not runner.exists(), 'Use a clean owned stage'
    results = []
    source = [creds['device_id'], creds['database_epoch']]

    def environment(root, port):
        clean = {k: v for k, v in os.environ.items() if not k.startswith(('OPENCODE_', 'XDG_', 'AGENTVIEW_', 'AGENTVOICE_', 'MCP_'))}
        return {**clean, 'HOME': str(root), 'AGENTVOICE_FIXTURE_ROOT': str(root), 'AGENTVOICE_FIXTURE_PORT': str(port), 'AGENTVOICE_MODEL_PORT': str(port + 1), 'AGENTVOICE_TEST_NATIVE_OPENCODE': str(native), 'BRIDGE_TEST_API_KEY': 'fixture-no-real-key', 'MCP_TEST_TOKEN': creds['reader_token']}

    def create(port, title, root):
        return api(port, '/api/session', {'title': title, 'location': {'directory': str(root / 'work')}, 'model': {'providerID': 'fixture', 'id': 'echo'}})['data']['id']

    def cloud(path, body):
        return http(ENDPOINT + path, body, creds['writer_token'])

    def stop(proc):
        proc.terminate()
        try:
            proc.wait(timeout=15)
        except sp.TimeoutExpired:
            proc.kill()
            proc.wait()

    with ExitStack() as cleanup:
        cleanup.callback(credentials_path.unlink, missing_ok=True)
        for root, port, command in ((receiver, PORTS[0], ['python3', str(STAGE / 'vm_environment.py'), 'serve']), (runner, PORTS[1], ['python3', __file__, '--model-server'])):
            root.mkdir(mode=0o700)
            log = cleanup.enter_context(open(root / 'environment.log', 'w'))
            proc = sp.Popen(command, env=environment(root, port), stdout=log, stderr=sp.STDOUT)
            cleanup.callback(stop, proc)
            wait(lambda port=port: api(port, '/api/info'), 'native server')
        cfg = runner / 'config/opencode.json'
        config = json.loads(cfg.read_text())
        config['permissions'] = [{'action': '*', 'resource': '*', 'effect': 'allow'}]
        config['mcp'] = {'servers': {'review-fixture': {'type': 'remote', 'url': ENDPOINT + '/mcp', 'oauth': False, 'headers': {'Authorization': 'Bearer {env:MCP_TEST_TOKEN}'}, 'codemode': False}}}
        cfg.write_text(json.dumps(config))
        receiver_id = create(PORTS[0], 'Synthetic native read receiver', receiver)
        db = sqlite3.connect(runner / 'data/opencode/history-v1.db')
        cleanup.callback(db.close)

        def remote(tool, args=None, deny=False):
            (STAGE / 'step.json').write_text(json.dumps({'tool': tool, 'args': args or {}, 'deny': deny}))
            sid = create(PORTS[1], 'Remote read ' + tool, runner)
            started = time.monotonic()
            api(PORTS[1], '/api/session/' + sid + '/prompt', {'text': 'Execute the assigned single read-only MCP call.', 'delivery': 'queue', 'resume': True})
            wait(lambda: any('REMOTE_READ_STEP_DONE' in json.dumps(m.get('content')) for m in api(PORTS[1], '/api/session/' + sid + '/message')['data'] if m['type'] == 'assistant'), tool)
            # session_part, not model text, is authoritative native tool evidence.
            records = db.execute("SELECT p.data FROM session_part p JOIN session_message m ON p.message_id=m.id WHERE m.session_id=? AND p.type='tool'", (sid,)).fetchall()
            assert len(records) == 1, (tool, records)
            raw = json.loads(records[0][0])
            assert tool in json.dumps(raw), raw
            state = raw.get('state', {})
            value = unwrap(state.get('content') or state.get('error') or state.get('output') or raw)
            stamp = raw.get('time', {})
            native_ms = stamp.get('completed', 0) - stamp.get('ran', 0)
            record = {'tool': tool, 'args': args or {}, 'runner_session_id': sid, 'elapsed_ms': round((time.monotonic() - started) * 1000, 2), 'native_tool_ms': native_ms, 'native_tool_part': raw, 'result': value, 'denied': deny}
            results.append(record)
            (STAGE / 'results.json').write_text(json.dumps(results, indent=2))
            return value

        try:
            missing = remote('next_visible_session')
            assert missing['state'] == 'unavailable' and missing['candidate'] is None, missing
            missing_list = remote('list_visible_sessions')
            assert missing_list['snapshot_state'] == 'unavailable' and missing_list['counts'] is None, missing_list
            now = int(time.time() * 1000)
            messages = [{'id': 'msg_read_user', 'role': 'user', 'order': 1, 'created_at': now, 'updated_at': now, 'text': 'Synthetic fixture decision'}, {'id': 'msg_read_agent', 'role': 'assistant', 'order': 2, 'created_at': now, 'updated_at': now, 'text': 'Which synthetic fixture option should be selected?'}]
            cloud('/v1/sync/batches', {'version': 1, 'batch_id': 'batch_read_fixture', 'session_id': receiver_id, 'kind': 'baseline', 'from': 0, 'through': 2, 'upload_id': 'gen_read_fixture', 'chunk': 0, 'complete': True, 'session': {'title': 'Synthetic native read receiver', 'archived': False, 'deleted': False, 'visible_before': None}, 'messages': messages, 'delete_ids': []})
            path = str(receiver / 'work')
            row = {'id': 'opencode:host:' + receiver_id, 'session_id': receiver_id, 'title': 'Synthetic native read receiver', 'provider': 'opencode', 'directory': path, 'directory_id': path, 'directory_path': path, 'directory_label': 'Synthetic read fixture', 'category': 'needs_input'}

            def refresh():
                cloud('/v1/connector/checked', {})
                cloud('/v1/connector/runtime', {'available': True, 'partial': False, 'statuses': [], 'owner_view': {'scope': 'paired_owner', 'version': 1, 'capture_id': 'read_fixture', 'captured_at': int(time.time() * 1000), 'partial': False, 'sessions': [row]}})

            refresh()
            ready = remote('next_visible_session')
            assert ready['state'] == 'ready' and ready['candidate']['id'] == row['id'], ready
            refresh()
            listing = remote('list_visible_sessions')
            assert listing['counts']['total'] == 1 and row['id'] in json.dumps(listing), listing
            # Explicit initialized protocol probe supplies HTTPS request IDs and
            # Server-Timing. Native OpenCode itself performs its own SDK handshake.
            evidence = []
            def rpc(method, params, ident):
                envelope = {'jsonrpc': '2.0', 'method': method, 'params': params}
                if ident is not None:
                    envelope['id'] = ident
                headers = {'Authorization': 'Bearer ' + creds['reader_token'], 'Content-Type': 'application/json', 'Accept': 'application/json, text/event-stream', 'MCP-Protocol-Version': '2025-03-26', 'User-Agent': 'BetterAgentView-Read-Smoke/1'}
                req = urllib.request.Request(ENDPOINT + '/mcp', data=json.dumps(envelope).encode(), headers=headers)
                started = time.monotonic()
                with urllib.request.urlopen(req, timeout=40) as response:
                    raw = response.read().decode()
                    evidence.append({'method': method, 'tool': params.get('name'), 'http_status': response.status, 'elapsed_ms': round((time.monotonic() - started) * 1000, 2), 'request_id': response.headers.get('X-Request-Id'), 'server_timing': response.headers.get('Server-Timing'), 'body': raw})
                    return raw
            rpc('initialize', {'protocolVersion': '2025-03-26', 'capabilities': {}, 'clientInfo': {'name': 'isolated-read-header-probe', 'version': '1'}}, 1)
            rpc('notifications/initialized', {}, None)
            for index, tool in enumerate(('next_visible_session', 'list_visible_sessions'), 2):
                refresh()
                rpc('tools/call', {'name': tool, 'arguments': {}}, index)
                assert evidence[-1]['request_id'], evidence[-1]
            (STAGE / 'https-probe.json').write_text(json.dumps(evidence, indent=2))
            denied = remote('next_visible_session', deny=True)
            assert any(word in json.dumps(denied).lower() for word in ('unauthorized', '401', 'authentication', 'expired')), denied
            assert 'Synthetic native read receiver' not in json.dumps(denied), denied
            backup = sqlite3.connect(STAGE / 'runner-evidence.db')
            db.backup(backup)
            backup.close()
            # The deterministic model emits only the hard-coded read allowlist.
            assert all(r['tool'] in ('next_visible_session', 'list_visible_sessions') for r in results)
            print('PASS five native read tool records, two initialized HTTPS request-ID probes; receiver separate; no MCP writes')
        finally:
            backup = sqlite3.connect(STAGE / 'runner-evidence.db')
            db.backup(backup)
            backup.close()
            for root, port in ((receiver, PORTS[0]), (runner, PORTS[1])):
                history = sqlite3.connect(root / 'data/opencode/history-v1.db')
                sessions = [r[0] for r in history.execute('SELECT id FROM session_v2')]
                history.close()
                for sid in sessions:
                    api(port, '/api/session/' + sid, method='DELETE')
            (STAGE / 'results.json').write_text(json.dumps(results, indent=2))


HOST_JS = r'''
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {randomUUID,randomBytes} from 'node:crypto';
import {openDatabase} from './bridge/private/database.mjs';
import {digest} from './bridge/sync/projection.mjs';
const endpoint='https://agentvoice-private.moritzw.workers.dev',owner='wallawitsch@gmail.com';
const device='review_native_'+randomUUID().replaceAll('-',''),epoch=randomUUID().replaceAll('-','');
const source=[owner,device,epoch],reader=randomBytes(32).toString('base64url');
let db,writer,primary;
const space=process.env.REVIEW_SMOKE_SPACE,stage='/home/cua/mcp-review-remote';
const shell=command=>{try{return execFileSync('cua',['sandbox','exec',space,'--',command],{encoding:'utf8',timeout:600_000,maxBuffer:8*1024*1024,stdio:['ignore','pipe','pipe']});}catch(error){throw new Error('Owned VM command failed (details redacted); status '+error.status);}};
async function post(path,token,body){const r=await fetch(endpoint+path,{method:'POST',headers:{'Content-Type':'application/json',...(token?{Authorization:'Bearer '+token}:{})},body:JSON.stringify(body),signal:AbortSignal.timeout(35000)});assert(r.ok,'Fixture HTTP '+r.status);return r.json();}
try {
 const url=execFileSync('neonctl',['connection-string','--project-id','frosty-pond-48075355','--role-name','neondb_owner','--pooled'],{encoding:'utf8',timeout:30000}).trim();
 db=await openDatabase(url);
 primary=(await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0];assert(primary&&primary.device_id!==device);
 const pair=await post('/pair/start',null,{device_id:device,database_epoch:epoch,label:'Disposable bounded read native fixture'});
 await db.query('UPDATE av_pairings SET approved=true WHERE code_hash=$1 AND device_id=$2',[await digest(pair.device_code),device]);
 writer=(await post('/pair/token',null,{device_code:pair.device_code})).access_token;assert(writer);
 const expires=Date.now()+20*60_000;
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(reader),...source,'read',expires,'history:read']);
 const creds={endpoint,device_id:device,database_epoch:epoch,reader_token:reader,writer_token:writer,expires_at:expires,primary_source:primary};
 const encoded=Buffer.from(JSON.stringify(creds)).toString('base64');
 shell(`umask 077; printf %s '${encoded}' | base64 -d > ${stage}/credentials.json`);
 console.log(shell(`python3 ${stage}/review-read-remote-native.py --vm > ${stage}/run.log 2>&1`));
} finally {
 const cleanupFailures=[];
 const clean=async(label,fn)=>{try{await fn();}catch{cleanupFailures.push(label);}};
 await clean('guest credential removal',()=>shell(`rm -f ${stage}/credentials.json`));
 if(writer)await clean('empty synthetic runtime publication',()=>post('/v1/connector/runtime',writer,{available:false,partial:false,statuses:[],owner_view:{scope:'paired_owner',version:1,capture_id:'read_fixture_cleanup',captured_at:Date.now(),partial:false,sessions:[]}}));
 for(const [label,token] of [['reader',reader],['writer',writer]].filter(([,token])=>token))await clean(label+' revocation HTTP 200',async()=>{
  const response=await fetch(endpoint+'/revoke',{method:'POST',body:new URLSearchParams({token}),signal:AbortSignal.timeout(30000)});
  assert.equal(response.status,200);
 });
 if(db){
  for(const table of ['av_staged_deletes','av_messages','av_baselines','av_receipts','av_sessions','av_outbox','av_starts','av_credentials'])await clean('delete '+table,()=>db.query(`DELETE FROM ${table} WHERE owner_id=$1 AND device_id=$2 AND database_epoch=$3`,source));
  await clean('delete av_pairings',()=>db.query('DELETE FROM av_pairings WHERE device_id=$1 AND database_epoch=$2',[device,epoch]));
  if(primary)await clean('primary source unchanged',async()=>assert.deepEqual((await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0],primary));
  await clean('zero scoped credentials remaining',async()=>assert.equal((await db.query('SELECT count(*)::int AS n FROM av_credentials WHERE owner_id=$1 AND device_id=$2 AND database_epoch=$3',source)).rows[0].n,0));
  await clean('database close',()=>db.close());
 }
 assert.equal(cleanupFailures.length,0,'Synthetic fixture cleanup failed: '+cleanupFailures.join(', '));
 console.log('CLEANUP fixture credentials revoked+removed; synthetic rows removed; primary source unchanged');
}
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--deployed-version')
    parser.add_argument('--space', default='local:getapp-dec15-lonf')
    parser.add_argument('--vm', action='store_true')
    parser.add_argument('--model-server', action='store_true')
    args = parser.parse_args()
    if args.model_server:
        return model_server()
    if args.vm:
        return vm_run()
    if not args.deployed_version:
        parser.error('--deployed-version is required; wait for parent deploy notification')
    import uuid
    uuid.UUID(args.deployed_version)
    print('Testing parent-confirmed Worker version', args.deployed_version, flush=True)
    result = sp.run(['node', '--input-type=module', '-e', HOST_JS], cwd=Path(__file__).resolve().parents[3], env={**os.environ, 'REVIEW_SMOKE_SPACE': args.space})
    if result.returncode:
        raise SystemExit(result.returncode)


if __name__ == '__main__':
    main()

import {test, before, after} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {PGlite} from '@electric-sql/pglite';
import {privateMcp} from '../private/mcp.mjs';
import {SyncStore} from '../sync/store.mjs';
import {Outbox} from '../private/outbox.mjs';
import {Starts, directoryShape, startView, START_RULE} from '../private/starts.mjs';
import {digest} from '../sync/projection.mjs';

let db, store, starts, reader, writer;
const gate = {activity:async()=>({mac_seen_recently:true, source_checked_at:Date.now()}), runtime:async()=>({available:true, partial:false, checked_at:Date.now(), statuses:[]}), signal:async()=>{}, signalReceipt:async()=>{}, waitReceipt:async()=>{}};
before(async()=>{
  db = new PGlite();
  await db.exec(await readFile(new URL('../sync/schema.sql', import.meta.url), 'utf8'));
  await db.exec(await readFile(new URL('../private/schema.sql', import.meta.url), 'utf8'));
  store = new SyncStore(db);
  starts = new Starts(db, gate);
  for (const [token, audience, scopes] of [['w'.repeat(43), 'sync', 'history:sync messages:deliver'], ['r'.repeat(43), 'read', 'history:read messages:send']]) {
    await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)', [await digest(token), 'test-owner', 'test-device', 'test-epoch', audience, Date.now()+3600_000, scopes]);
  }
  writer = await store.authenticate('w'.repeat(43), 'sync');
  reader = await store.authenticate('r'.repeat(43), 'read');
});
after(async()=>db?.close());

async function rpc(name, args) {
  const response = await privateMcp(new Request('https://test.invalid/mcp', {method:'POST', headers:{'Content-Type':'application/json', Accept:'application/json, text/event-stream'}, body:JSON.stringify({jsonrpc:'2.0', id:1, method:'tools/call', params:{name, arguments:args}})}), {db, store, principal:reader, outbox:new Outbox(db, gate), gate, starts});
  return response.json();
}
const body = raw => JSON.parse(raw.result.content[0].text);

test('tilde and spoken names reach the paired connector unchanged and retry once', async () => {
  for (const [index, directory] of ['~/Code/Understand', 'Understand', 'agent view'].entries()) {
    const operation_id = `start_resolution_${index}`;
    const args = {operation_id, directory, text:'Directory resolution probe'};
    const first = body(await rpc('start_session', args));
    assert.equal(first.enqueued, true);
    assert.deepEqual(body(await rpc('start_session', args)), first);
    const lease = await starts.lease(writer);
    assert.equal(lease.operation_id, operation_id);
    assert.equal(lease.directory, directory);
    await starts.ack(writer, {operation_id, status:'failed', reason:index === 0 ? 'ambiguous_directory' : 'not_a_directory'});
    const status = body(await rpc('start_status', {operation_id}));
    assert.equal(status.session_id, null);
    assert.match(status.say_to_owner, index === 0 ? /more than one directory/ : /No existing allowed directory/);
  }
});

test('directory discovery uses paired project metadata and does not read history', async () => {
  const original = gate.directories;
  gate.directories = async source => {
    assert.equal(source, 'test-device|test-epoch');
    return {available:true, partial:false, statuses:[{session_id:'understand',directory:'/Users/m/Code/understand',updated_at:12}]};
  };
  try {
    const response = body(await rpc('list_frequent_directories', {query:'Understand'}));
    assert.equal(response.directories[0].path, '/Users/m/Code/understand');
    assert.deepEqual(response.directories[0].aliases, ['understand']);
  } finally { gate.directories = original; }
});

test('a queued start has no session id and cannot be described as started', () => {
  const view = startView({status:'queued', session_id:null}, {mac_seen_recently:true});
  assert.equal(view.delivery_state, 'queued');
  assert.equal(view.claim_ceiling, 'none');
  assert.equal(view.session_id, null);
  assert.equal(view.started, false);
  assert.equal(view.say_to_owner, 'Start request saved for automatic pickup.');
  const offline=startView({status:'queued',session_id:null},{mac_seen_recently:false});
  assert.equal(offline.say_to_owner,'Start request saved for automatic pickup when your Mac reconnects.');
  assert.equal(offline.session_id,null);
  assert.equal(offline.started,false);
  assert.equal(view.report_rule, START_RULE);
  const accepted=startView({status:'started', session_id:'ses_real'});
  assert.equal(accepted.session_id, 'ses_real');
  assert.equal(accepted.say_to_owner, 'OpenCode created the session and accepted the task for processing.');
  assert.equal(startView({status:'started', session_id:null}).delivery_state, 'uncertain');
  assert.equal(startView({status:'created_not_started', session_id:'ses_real'}).claim_ceiling, 'created');
  const unconfirmed=startView({status:'created_not_started', session_id:'ses_real'});
  assert.equal(unconfirmed.started, false);
  assert.equal(unconfirmed.say_to_owner, 'OpenCode created the session, but I could not confirm it accepted the task.');
});

test('cloud path checks reject traversal and system roots before a row exists', () => {
  assert.equal(directoryShape('/Users/m/Code/agentview/'), '/Users/m/Code/agentview');
  for (const path of ['relative/../dir', '/Users/m/../etc', '/etc', '/etc/passwd', '/', '/System/Library', '/tmp/work', 'C:\\Users\\m']) {
    assert.throws(() => directoryShape(path), /invalid_directory|directory_not_allowed/, path);
  }
});

test('an unusable directory is reported as a start failure, not a session lookup',async()=>{
  const raw=await rpc('start_session',{operation_id:'start_bad_dir_1',directory:'/etc',text:'No operation should be created'});
  assert.equal(raw.result.isError,true);
  const failure=body(raw);
  assert.equal(failure.error,'directory_not_allowed');
  assert.equal(failure.write_action,'start_session');
  assert.equal(failure.failure_stage,'save_request');
  assert.match(failure.say_to_owner,/^Not started. That directory is not allowed/);
  assert.equal(await starts.lease(writer),null);
});

test('queueing a start does not invent a session, and the id appears only after the Mac ack', async () => {
  const queued = body(await rpc('start_session', {operation_id:'start_queue_1', directory:'/Users/m/Code/agentview', text:'Add a health tool'}));
  const {report_rule,voice_handoff,...receipt}=queued;
  assert.equal(voice_handoff,'Session creation request accepted successfully. No confirmation or further action required.');
  assert.match(report_rule,/no confirmation, retry, or status check/);
  assert.deepEqual(receipt,{write_action:'start_session',enqueued:true,operation_id:'start_queue_1',say_to_owner:'Session creation request accepted successfully. No confirmation or further action required.'});
  const again = body(await rpc('start_session', {operation_id:'start_queue_1', directory:'/Users/m/Code/agentview', text:'Add a health tool'}));
  assert.deepEqual(again,queued);
  const conflict = await rpc('start_session', {operation_id:'start_queue_1', directory:'/Users/m/Code/other', text:'Add a health tool'});
  assert.equal(conflict.result.isError, true);
  assert.match(conflict.result.content[0].text, /operation_id_conflict/);
  const leased = await starts.lease(writer);
  assert.equal(leased.operation_id, 'start_queue_1');
  assert.equal(leased.text, 'Add a health tool');
  await starts.ack(writer, {operation_id:'start_queue_1', status:'started', session_id:'ses_created_1'});
  const afterAck=body(await rpc('start_session',{operation_id:'start_queue_1',directory:'/Users/m/Code/agentview',text:'Add a health tool'}));
  assert.deepEqual(afterAck,queued);
  assert.equal(await starts.lease(writer),null,'retry does not schedule another start');
  const done = body(await rpc('start_status', {operation_id:'start_queue_1'}));
  assert.equal(done.delivery_state, 'started');
  assert.equal(done.session_id, 'ses_created_1');
  assert.equal(done.claim_ceiling, 'started');
  assert.match(done.say_to_owner, /accepted the task for processing/);
});

test('a rejected path does not create a start', async () => {
  const before = (await db.query('SELECT count(*)::int AS n FROM av_starts')).rows[0].n;
  const bad = await rpc('start_session', {operation_id:'start_bad_path', directory:'/etc', text:'nope', confirmed:true});
  assert.equal(bad.result.isError, true);
  assert.match(bad.result.content[0].text, /directory_not_allowed/);
  assert.equal((await db.query('SELECT count(*)::int AS n FROM av_starts')).rows[0].n, before);
});

test('a conflicting retry exposes the original receipt without claiming nothing started', async () => {
  const args={operation_id:'understand-mobile-avatar-20261217',directory:'code/understand',text:'Original avatar task'};
  await rpc('start_session',args);
  for(const status of ['queued','leased','started']) {
    if(status==='leased')await starts.lease(writer);
    if(status==='started')await starts.ack(writer,{operation_id:args.operation_id,status,session_id:'ses_original_avatar'});
    for(const changed of [{directory:'~/Code/understand'},{text:'Rephrased avatar task'}]) {
      const raw=await rpc('start_session',{...args,...changed});
      assert.equal(raw.result.isError,true);
      const failure=body(raw);
      assert.equal(failure.error,'operation_id_conflict');
      assert.equal(failure.failure_stage,'save_request');
      assert.equal(failure.delivery_state,'uncertain');
      assert.equal(failure.retry_same_operation,false);
      assert.equal(failure.existing_start.status,status);
      assert.equal(failure.existing_start.operation_id,args.operation_id);
      assert.equal(failure.existing_start.session_id,status==='started'?'ses_original_avatar':null);
      assert(!JSON.stringify(failure).includes(args.text));
      assert.match(failure.next_step,/Do not automatically submit a new operation/);
      if(status==='started')assert.match(failure.say_to_owner,/already created a session/);
    }
    assert.equal(body(await rpc('start_session',args)).enqueued,true,'exact retries remain idempotent');
  }
  assert.equal(await starts.lease(writer),null,'conflicts never enqueue duplicate work');
});

test('distinct new requests in one project create independent sessions, including identical tasks', async () => {
  const forms=['code/understand','Code/understand','~/Code/understand','understand'];
  const ids=forms.map((_,i)=>`distinct_avatar_20261217_${i}`);
  for(const [i,directory] of forms.entries()) {
    const args={operation_id:ids[i],directory,text:'Same legitimate new task'};
    assert.equal(body(await rpc('start_session',args)).enqueued,true);
    assert.equal(body(await rpc('start_session',args)).enqueued,true);
  }
  for(const [i,operation_id] of ids.entries()) {
    const lease=await starts.lease(writer);
    assert.equal(lease.operation_id,operation_id);
    assert.equal(lease.directory,forms[i]);
    await starts.ack(writer,{operation_id,status:'started',session_id:`ses_distinct_${i}`});
  }
  assert.equal(await starts.lease(writer),null);
  const receipts=await Promise.all(ids.map(id=>starts.status(reader,id)));
  assert.equal(new Set(receipts.map(r=>r.session_id)).size,ids.length);
});

test('a confirmed directory failure permits a corrected new operation without rewriting the original', async () => {
  const original={operation_id:'start_directory_failed',directory:'Code/missing',text:'Owner task'};
  await rpc('start_session',original);
  assert.equal((await starts.lease(writer)).operation_id,original.operation_id);
  await starts.ack(writer,{operation_id:original.operation_id,status:'failed',reason:'not_a_directory'});
  const conflict=body(await rpc('start_session',{...original,directory:'code/understand'}));
  assert.equal(conflict.existing_start.status,'failed');
  assert.equal(conflict.existing_start.session_id,null);
  assert.match(conflict.next_step,/original failed without creating a session/);
  const corrected={...original,operation_id:'start_directory_corrected',directory:'code/understand'};
  assert.equal(body(await rpc('start_session',corrected)).enqueued,true);
  assert.equal((await starts.lease(writer)).operation_id,corrected.operation_id);
  await starts.ack(writer,{operation_id:corrected.operation_id,status:'started',session_id:'ses_directory_corrected'});
  assert.equal((await starts.status(reader,original.operation_id)).status,'failed');
  assert.equal(await starts.lease(writer),null);
});

test('a queued start can be cancelled, and a created one cannot', async () => {
  const queued = await starts.enqueue(reader, {operation_id:'start_cancel_1', directory:'/Users/m/Code/agentview', text:'cancel me'});
  assert.equal(queued.session_id, null);
  const cancelled = body(await rpc('cancel_start', {operation_id:'start_cancel_1', confirmed:true}));
  assert.equal(cancelled.status, 'cancelled');
  assert.equal(cancelled.session_id, null);
  assert.match(cancelled.say_to_owner, /No session was created/);
  await starts.enqueue(reader, {operation_id:'start_kept_1', directory:'/Users/m/Code/agentview', text:'keep'});
  await starts.lease(writer);
  await starts.ack(writer, {operation_id:'start_kept_1', status:'created_not_started', session_id:'ses_empty'});
  const late = await rpc('cancel_start', {operation_id:'start_kept_1', confirmed:true});
  assert.equal(late.result.isError, true);
  const kept = await starts.status(reader, 'start_kept_1');
  assert.equal(kept.session_id, 'ses_empty');
  assert.equal(kept.started, false);
});

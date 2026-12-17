import { test,before,after } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { PGlite } from '@electric-sql/pglite';
import { generateKeyPair,SignJWT } from 'jose';
import { OwnerAuth,OWNER,challenge,verifyGoogleIdToken } from '../private/auth.mjs';
import { WakeGate,gateClient } from '../private/gate.mjs';
import { application } from '../private/worker.mjs';
import { Outbox,reviewActions } from '../private/outbox.mjs';
import { readContext } from '../private/context.mjs';
import { SyncStore } from '../sync/store.mjs';
import { digest } from '../sync/projection.mjs';
import { ownerCapture } from './fixtures/owner-view.mjs';

let db,auth,gate,env,namespace,gateStorage;
const writerToken='s'.repeat(43),readerToken='r'.repeat(43);
const state={title:'Synthetic penguin project',archived:false,deleted:false,visible_before:null};
function storage() {
  const map=new Map();
  const s={writes:0,get:async k=>Array.isArray(k)?new Map(k.filter(x=>map.has(x)).map(x=>[x,structuredClone(map.get(x))])):structuredClone(map.get(k)),put:async(k,v)=>{if(typeof k==='object')for(const [a,b] of Object.entries(k)){map.set(a,structuredClone(b));s.writes++;}else{map.set(k,structuredClone(v));s.writes++;}},delete:async k=>map.delete(k),transaction:async fn=>fn(s)};
  return s;
}
before(async()=>{
  db=new PGlite();
  await db.exec(await readFile(new URL('../sync/schema.sql',import.meta.url),'utf8'));
  await db.exec(await readFile(new URL('../private/schema.sql',import.meta.url),'utf8'));
  gateStorage=storage();
  const object=new WakeGate({storage:gateStorage});
  namespace={idFromName:x=>x,get:()=>({fetch:(url,init)=>object.fetch(new Request(url,init))})};
  gate=gateClient(namespace,OWNER);
  env={ISSUER:'https://bridge.invalid',GOOGLE_CLIENT_ID:'test-google-client',GOOGLE_CLIENT_SECRET:'synthetic-secret',GATE:namespace,DATABASE_URL:'synthetic'};
  auth=new OwnerAuth(db,env,{gate,googleFetch:async()=>Response.json({id_token:'fixture'}),verify:async()=> 'google-owner-sub'});
  await db.query('INSERT INTO av_owner_source VALUES ($1,$2,$3)',[OWNER,'device123','epoch123']);
  for(const [token,audience,scopes] of [[writerToken,'sync','history:sync messages:deliver'],[readerToken,'read','history:read messages:send']])await db.query('INSERT INTO av_credentials (token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES ($1,$2,$3,$4,$5,$6,$7)',[await digest(token),OWNER,'device123','epoch123',audience,Date.now()+3600_000,scopes]);
  await gate.enroll({token_hash:await digest(writerToken),owner_id:OWNER,device_id:'device123',database_epoch:'epoch123',expires_at:Date.now()+3600_000});
  const store=new SyncStore(db),writer=await store.authenticate(writerToken,'sync');
  await store.apply(writer,{version:1,batch_id:'baseline',session_id:'ses_fixture',kind:'baseline',from:0,through:10,upload_id:'initial',chunk:0,complete:true,session:state,messages:[{id:'msg_one',role:'user',order:1,created_at:1,updated_at:1,text:'Penguin canary visible text'},{id:'msg_two',role:'assistant',order:2,created_at:2,updated_at:2,text:'An assistant response'}],delete_ids:[]});
});
after(async()=>db?.close());
const req=(path,options={})=>new Request(`https://bridge.invalid${path}`,options);

const app=application({database:async()=>({query:(...args)=>db.query(...args),transaction:fn=>db.transaction(fn),close:async()=>{}})});
async function rpc(name,args,token=readerToken) {
 const response=await app.fetch(req('/mcp',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})}),env);
 assert.equal(response.status,200); const value=(await response.json()).result;
 return value.isError?{error:value.content[0].text}:JSON.parse(value.content[0].text);
}
const session_id='opencode:host:ses_fixture';
test('schedule operations use scoped durable queue, preserve duration retries, and protect old connectors',async()=>{
 const args={session_id,operation_id:'schedule_duration_1',duration_seconds:3600,text:'Read synthetic status'};
 const first=await rpc('snooze_session',args);assert.equal(first.status,'queued');assert.equal(first.action,'schedule');assert.equal(first.reminder_id,'wl_mcp_'+await digest(args.operation_id));
 assert.deepEqual(await rpc('snooze_session',args),first);
 assert.equal((await rpc('snooze_session',{...args,text:'Changed'})).error,'operation_id_conflict');
 const store=new SyncStore(db),writer=await store.authenticate(writerToken,'sync'),outbox=new Outbox(db,gate);
 assert.equal(await outbox.lease(writer,true,false),null);
 const lease=await outbox.lease(writer,true,true);
 assert.equal(lease.action,'schedule');assert.equal(lease.schedule.kind,'snooze');assert.equal(lease.session_id,session_id);
 assert.equal(lease.schedule.duration_seconds,undefined);
 assert(Math.abs(Date.parse(lease.schedule.due_at)-Date.now()-3600000)<10000);
 await outbox.ack(writer,{operation_id:lease.operation_id,message_id:lease.message_id,status:'accepted'});
 assert.equal((await rpc('schedule_operation_status',{operation_id:args.operation_id})).status,'applied');
 assert.equal((await rpc('schedule_operation_status',{operation_id:args.operation_id})).reminder_id,first.reminder_id);
 assert.match((await rpc('schedule_operation_status',{operation_id:args.operation_id})).say_to_owner,/not mean.*fired/);
 const raw=(await db.query('SELECT count(*) AS n FROM av_messages WHERE session_id=$1',['ses_fixture'])).rows[0];
 assert.equal(Number(raw.n),2,'schedule did not become a transcript message');
});
test('time validation, exact IDs, existence, operation conflicts and grant checks fail closed',async()=>{
 const base={operation_id:'schedule_invalid_1',session_id,text:'Read status',due_at:'2099-11-04T10:00:00-05:00'};
 for(const patch of [{session_id:'ses_fixture'},{session_id:'opencode:remote:ses_fixture'},{due_at:'2099-11-04 10:00'},{due_at:'2099-02-30T10:00:00Z'},{due_at:'2001-01-01T00:00:00Z'},{duration_seconds:1},{text:'   '}]) {
  const result=await rpc('snooze_session',{...base,...patch});assert(result.error,JSON.stringify(patch));
 }
 assert.equal((await rpc('snooze_session',{...base,session_id:'opencode:host:ses_missing'})).error,'session_not_found');
 const token='n'.repeat(43);
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(token),OWNER,'device123','epoch123','read',Date.now()+60000,'history:read']);
 assert.equal((await rpc('snooze_session',base,token)).error,'write_permission_required');
});
test('reminder snapshots distinguish unavailable, stale, pending and history with exact target filtering',async()=>{
 const missing=await rpc('list_session_reminders',{});assert.equal(missing.snapshot_state,'unavailable');
 const reminders={available:true,partial:false,captured_at:Date.now()-60000,reminders:[
 {reminder_id:'wl_one',session_id,due_at:'2099-01-01T00:00:00+00:00',text:'Synthetic',status:'pending',deferred:true,deferred_at_ms:1},
 {reminder_id:'wl_two',session_id,due_at:'2000-01-01T00:00:00Z',text:'Synthetic delivered',status:'delivered',deferred:false},
 {reminder_id:'wl_other',session_id:'opencode:host:ses_other',due_at:'2099-01-01T00:00:00Z',text:'Other',status:'pending',deferred:false}]};
 await gate.setReminders(await digest(writerToken),{capture_id:'fixture_list',captured_at:reminders.captured_at,page:0,complete:true,reminders:reminders.reminders});
 const listed=await rpc('list_session_reminders',{session_id});assert.equal(listed.snapshot_state,'stale');assert.equal(listed.snapshot.reminders.length,1);
 assert.equal((await rpc('list_session_reminders',{session_id,include_history:true})).snapshot.reminders.length,2);
 for(const [tool,params,kind] of [['set_session_reminder',{duration_seconds:60,text:'New'},'reminder'],['cancel_session_reminder',{reminder_id:'wl_one'},'cancel'],['unsnooze_session',{},'keep']]){
  const operation_id='schedule_'+kind+'_test';assert.equal((await rpc(tool,{session_id,operation_id,...params})).status,'queued');
  const row=(await db.query('SELECT text FROM av_outbox WHERE operation_id=$1',[operation_id])).rows[0];assert.equal(JSON.parse(row.text).kind,kind);
 }
});

test('reminder metadata is byte-bounded independently of runtime publication, and contention retains the last snooze summary',async()=>{
 const original=gateStorage.put;
 gateStorage.put=async(k,v)=>{
  for(const value of typeof k==='object'?Object.values(k):[v])assert(new TextEncoder().encode(JSON.stringify(value)).length<128000,'one DO value must not exceed its limit');
  return original(k,v);
 };
 try {
  const rows=Array.from({length:1000},(_,i)=>({reminder_id:'wl_'+i,session_id:'opencode:host:ses_'+i,due_at:'2099-01-01T00:00:00Z',text:'x'.repeat(10000),status:'pending',deferred:true,deferred_at_ms:1}));
  const captured_at=Date.now(),snapshot={available:true,partial:false,statuses:[],reminders:{captured_at,available:true,partial:false,reminders:rows}};
  await gate.setRuntime(await digest(writerToken),snapshot);
  let r=(await gate.runtime('device123|epoch123')).reminders;
  assert.equal(r.reminders.length,1000);assert.equal(r.reminders[0].text,'');
  await gate.setRuntime(await digest(writerToken),{...snapshot,reminders:{captured_at:captured_at+1,available:false,partial:false,reminders:[]}});
  r=(await gate.runtime('device123|epoch123')).reminders;
  assert.equal(r.captured_at,captured_at);assert.equal(r.reminders.length,1000);
  await gate.setRuntime(await digest(writerToken),{...snapshot,reminders:{captured_at:captured_at+2,available:true,partial:false,reminders:[]}});
  assert.equal((await gate.runtime('device123|epoch123')).reminders.reminders.length,0);
 } finally {gateStorage.put=original;}
});
test('reminder page upload authenticates before storing, rejects oversized pages, and preserves source isolation',async()=>{
 const page={capture_id:'http_fixture',captured_at:Date.now(),page:0,complete:true,reminders:[{reminder_id:'wl_fixture',session_id,due_at:'2099-01-01T00:00:00Z',text:'Fixture',status:'pending',deferred:false}]};
 const post=async(token,value)=>app.fetch(req('/v1/connector/reminders',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json'},body:JSON.stringify(value)}),env);
 assert.equal((await post(readerToken,page)).status,401);
 assert.equal((await post(writerToken,page)).status,200);
 const big={...page,capture_id:'oversized',reminders:Array.from({length:10},(_,i)=>({...page.reminders[0],reminder_id:'wl_big_'+i,text:'x'.repeat(10000)}))};
 assert.equal((await post(writerToken,big)).status,413);
 assert.equal((await gate.reminders('different|source',{})).snapshot_state,'unavailable');
 const listed=await rpc('list_session_reminders',{session_id});
 assert.equal(listed.snapshot.reminders[0].reminder_id,'wl_fixture');
});

test('named/history lookup returns the canonical exact action ID for scheduling without client reconstruction',async()=>{
 const brief=await rpc('session_brief',{session_id:'ses_fixture'});
 assert.equal(brief.found,true);assert.equal(brief.session.id,session_id);assert.equal(brief.session.session_id,'ses_fixture');
});

test('offline creation reserves an exact reminder ID that can be cancelled without guessing or native listing',async()=>{
 const created=await rpc('set_session_reminder',{operation_id:'offline_reserved_create',session_id,duration_seconds:600,text:'Read the fixture later'});
 assert.equal(created.status,'queued');assert.match(created.reminder_id,/^wl_mcp_[a-f0-9]{64}$/);
 const cancelled=await rpc('cancel_session_reminder',{operation_id:'offline_reserved_cancel',session_id,reminder_id:created.reminder_id});
 assert.equal(cancelled.status,'queued');assert.equal(cancelled.reminder_id,created.reminder_id);
 const row=(await db.query('SELECT text FROM av_outbox WHERE operation_id=$1',['offline_reserved_cancel'])).rows[0];
 assert.equal(JSON.parse(row.text).reminder_id,created.reminder_id);
});

test('a fresh owner capture cannot retire applied snooze protection before reminder metadata is observed',async()=>{
 const store=new SyncStore(db),principal=await store.authenticate(readerToken,'read'),writer=await store.authenticate(writerToken,'sync'),now=Date.now();
 await store.apply(writer,{version:1,batch_id:'capture_race',session_id:'ses_capture_race',kind:'baseline',from:0,through:1,upload_id:'capture_race',chunk:0,complete:true,session:state,messages:[],delete_ids:[]});
 const id='opencode:host:ses_capture_race',operation_id='capture_race_snooze';
 await new Outbox(db,gate).setSchedule(principal,{operation_id,session_id:id,kind:'snooze',duration_seconds:3600,text:'Fixture status'});
 // Simulate the native ACK only for this isolated projection fixture.
 await db.query("UPDATE av_outbox SET state='accepted',receipt=$2 WHERE operation_id=$1",[operation_id,JSON.stringify({acknowledged_at:now})]);
 const rows=[{id,session_id:'ses_capture_race'}],owner={captured_at:now+1000,partial:false};
 const old=(await reviewActions(db,principal,rows,owner,now,0)).get(id);
 assert.equal(old.schedule.status,'applied');
 const observed=await reviewActions(db,principal,rows,owner,now,now+1000);
 assert.equal(observed.get(id)?.schedule,undefined);
});

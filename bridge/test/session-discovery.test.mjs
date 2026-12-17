import {test,before,after} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {PGlite} from '@electric-sql/pglite';
import {privateMcp} from '../private/mcp.mjs';
import {SyncStore} from '../sync/store.mjs';
import {Outbox} from '../private/outbox.mjs';
import {digest} from '../sync/projection.mjs';
import {observedOwner} from './fixtures/owner-view.mjs';

// The Voice incident: a Paused session ("Draft dating texts and schedule dates") was found by
// search_history and list_visible_sessions(include_scheduled_and_paused) but not by
// list_sessions(query), which said counts_complete=true over a "406 session" inventory.
const PAUSED='ses_ef3c232b8ffex0xXvduE2CuPCn',HIDDEN='ses_hidden_match_planner',LIVE_DATING='ses_live_dating_coach';
let db,store,outbox,reader,writer,runtime;
const gate={activity:async()=>({source_checked_at:Date.now(),mac_seen_recently:true}),runtime:async()=>runtime,signal:async()=>{},signalReceipt:async()=>{},waitReceipt:async()=>{}};
const message=(order,text)=>({id:'msg_'+order,role:order===1?'user':'assistant',order,created_at:order,updated_at:order,text});
async function seed(id,title,messages,session={}){await store.apply(writer,{version:1,batch_id:id,session_id:id,kind:'baseline',from:0,through:100,upload_id:id,chunk:0,complete:true,session:{title,archived:false,deleted:false,visible_before:null,...session},messages,delete_ids:[]});}
async function rpc(name,args){
 const response=await privateMcp(new Request('https://test.invalid/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})}),{db,store,principal:reader,outbox,gate});
 const body=await response.json();assert(!body.result?.isError,body.result?.content?.[0]?.text);return JSON.parse(body.result.content[0].text);
}
const row=(id,title,category,directory='/Users/m')=>({id:'opencode:host:'+id,session_id:id,title,provider:'OpenCode',directory,directory_id:'cwd:'+directory,directory_path:directory,directory_label:directory,category,group_key:'state:'+category,listed:true});
before(async()=>{
 db=new PGlite();await db.exec(await readFile(new URL('../sync/schema.sql',import.meta.url),'utf8'));await db.exec(await readFile(new URL('../private/schema.sql',import.meta.url),'utf8'));
 store=new SyncStore(db);outbox=new Outbox(db,gate);
 for(const [token,audience,scopes] of [['w'.repeat(43),'sync','history:sync messages:deliver'],['r'.repeat(43),'read','history:read messages:send']])await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(token),'test-owner','test-device','test-epoch',audience,Date.now()+3600_000,scopes]);
 writer=await store.authenticate('w'.repeat(43),'sync');reader=await store.authenticate('r'.repeat(43),'read');
 const now=Date.now();
 await db.query(`INSERT INTO av_sessions(owner_id,device_id,database_epoch,session_id,generation,cursor,state,synced_at)
  SELECT 'test-owner','test-device','test-epoch','live-'||n,'g',1,jsonb_build_object('title','Live fixture '||n,'archived',false,'deleted',false,'visible_before',null),now() FROM generate_series(1,38) n`);
 await seed(PAUSED,'Draft dating texts and schedule dates',[message(1,'Draft the texts for Alexis and find a date.'),message(2,'Here are drafts for Alexis.')]);
 await seed(HIDDEN,'Hidden match planner',[message(1,'Plan the match schedule.'),message(2,'Planned.')]);
 await seed('ses_archived_dating','Archived dating notes',[message(1,'old')],{archived:true});
 await seed('ses_deleted_dating','Deleted dating notes',[],{deleted:true});
 await seed(LIVE_DATING,'Dating coach live',[message(1,'Coach me.'),message(2,'Sure.')]);
 runtime={available:true,partial:false,checked_at:now,
  statuses:[...Array.from({length:38},(_,i)=>({session_id:'live-'+(i+1),status:'done',reason:null,updated_at:now-i,attention_assessed:true,last_user_ms:now-i,top_level:true,directory:'/work'})),
   {session_id:LIVE_DATING,status:'done',reason:null,updated_at:now,attention_assessed:true,last_user_ms:now,top_level:true,directory:'/work',can_message:true}],
  ...observedOwner({captured_at:now,sessions:[row(PAUSED,'Draft dating texts and schedule dates','paused'),row('live-1','Live fixture 1','idle','/work')]})};
});
after(async()=>db?.close());
const ids=r=>r.sessions.map(s=>s.session_id);

test('default review views still leave Paused out, and say how many are out',async()=>{
 const visible=await rpc('list_visible_sessions',{});
 assert(!JSON.stringify(visible).includes(PAUSED));
 const recent=await rpc('list_sessions',{});
 assert(!ids(recent).includes(PAUSED));
 assert.equal(recent.counts.total,39);
 assert.equal(recent.off_list.paused,1);
 assert.equal(recent.off_list.rows_included,false);
 assert(recent.counts_scope.includes('only live sessions'));
});

test('list_sessions(query="dating", view="all") finds the Paused session by title',async()=>{
 const found=await rpc('list_sessions',{query:'dating',view:'all',limit:30});
 const paused=found.sessions.find(s=>s.session_id===PAUSED);
 assert(paused,'the Paused session must be found by its title');
 assert.equal(paused.title,'Draft dating texts and schedule dates');
 assert.equal(paused.listing,'paused');
 assert.equal(paused.status,'unknown');
 assert.equal(paused.can_message,true);
 assert(ids(found).includes(LIVE_DATING));
 assert(ids(found).indexOf(LIVE_DATING)<ids(found).indexOf(PAUSED),'live rows come before off-list rows');
 assert(!ids(found).some(id=>id.includes('archived')||id.includes('deleted')));
 assert.equal(found.counts.total,39,'off-list rows never enter the live counts');
 assert.equal(found.off_list.rows_included,true);
});

test('hidden or older sessions are found by a name query, with or without view="all"',async()=>{
 for(const view of ['all','recent']) {
  const found=await rpc('list_sessions',{query:'match',view,limit:30});
  const hidden=found.sessions.find(s=>s.session_id===HIDDEN);
  assert(hidden,'view='+view);
  assert.equal(hidden.listing,'history_only');
 }
});

test('search_history, the visible list with Paused included, and list_sessions agree on the same session',async()=>{
 const searched=await rpc('search_history',{query:'Alexis',limit:5});
 assert(searched.matches.some(m=>m.session_id===PAUSED));
 const withPaused=await rpc('list_visible_sessions',{include_scheduled_and_paused:true});
 const rows=withPaused.directories.flatMap(d=>d.sessions);
 assert.equal(rows.find(s=>s.id==='opencode:host:'+PAUSED)?.status,'paused');
 const listed=await rpc('list_sessions',{query:'dating',view:'all',limit:30});
 assert(ids(listed).includes(PAUSED));
});

test('session_brief by name finds a Paused session and marks it as outside the live inventory',async()=>{
 const brief=await rpc('session_brief',{query:'dating texts'});
 assert.equal(brief.found,true);
 assert.equal(brief.session.session_id,PAUSED);
 assert.equal(brief.session.listing,'paused');
 assert.equal(brief.send_params.session_id,PAUSED);
 assert.equal(brief.data_age.caveat,null);
 assert(brief.transcript.some(m=>m.text.includes('Alexis')));
});

test('session_brief resolves hidden history without treating it as live',async()=>{
 const hidden=await rpc('session_brief',{query:'match planner'});
 assert.equal(hidden.found,true);assert.equal(hidden.session.session_id,HIDDEN);assert.equal(hidden.session.listing,'history_only');
 const dating=await rpc('session_brief',{query:'dating'});
 assert.equal(dating.found,false);assert.equal(dating.ambiguous,true);
 assert(dating.candidates.every(c=>c.listing!=='history_only'));
 assert(dating.candidates.some(c=>c.session_id===PAUSED&&c.listing==='paused'));
 const none=await rpc('session_brief',{query:'no such session anywhere'});
 assert.equal(none.found,false);
});

test('a listed name resolves before history catches up, for fresh and stale snapshots',async()=>{
 const original=runtime;
 try {
  for(const mirrored of [false,true])for(const stale of [false,true]) {
   const id='ses_rename_'+mirrored+'_'+stale,title='Renamed review '+id;
   if(mirrored)await seed(id,'Previous title',[message(1,'Review the options.'),message(2,'Choose one. Nothing sent.')]);
   const now=Date.now();
   runtime={available:true,partial:false,checked_at:now,statuses:[{session_id:id,status:'needs_you',directory:'/fixtures/renames',top_level:true}],
    ...observedOwner({captured_at:now-(stale?900000:0),sessions:[row(id,title,'needs_input','/fixtures/renames')]})};
   const list=await rpc('list_visible_sessions',{inventory:true});
   const listed=list.directories.flatMap(d=>d.sessions).find(s=>s.id==='opencode:host:'+id);
   assert.equal(listed?.title,title);
   for(const args of [{query:listed.title},{session_id:listed.id},{session_id:id}]) {
    const brief=await rpc('session_brief',args);
    assert.equal(brief.found,true,JSON.stringify({mirrored,stale,args}));
    assert.equal(brief.session.session_id,id);assert.equal(brief.session.title,title);
    assert.equal(brief.history_state,mirrored?'available':'unavailable');
    assert.equal(brief.transcript.length,mirrored?2:0);
    assert.equal(brief.session.directory,'/fixtures/renames');
   }
  }
 } finally {runtime=original;}
});

test('tool descriptions tell the model a missing visible row is not proof of absence',async()=>{
 const response=await privateMcp(new Request('https://test.invalid/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/list'})}),{db,store,principal:reader,outbox,gate});
 const list=(await response.json()).result.tools,by=n=>list.find(t=>t.name===n).description;
 assert.match(by('list_visible_sessions'),/named session.*session_brief/i);
 assert(by('list_sessions').includes('Paused'));
 assert(by('session_brief').includes('Paused'));
});

test('hidden title and both exact IDs resolve to one guarded, retry-safe send',async()=>{
 const list=await rpc('list_sessions',{query:HIDDEN});
 assert.deepEqual(ids(list),[HIDDEN]);assert.equal(list.sessions[0].can_message,true);
 const named=await rpc('session_brief',{query:'Hidden match planner'});
 for(const session_id of [HIDDEN,'opencode:host:'+HIDDEN]){
  const exact=await rpc('session_brief',{session_id});
  assert.equal(exact.session.status,'unknown');assert.equal(exact.session.can_message,true);
  assert.deepEqual(exact.send_params,named.send_params);
 }
 const args={...named.send_params,operation_id:'hidden_send_retry',text:'Continue the original plan.'};
 const first=await rpc('send_session_message',args),again=await rpc('send_session_message',args);
 assert.equal(first.session_id,HIDDEN);assert.equal(again.message_id,first.message_id);
 assert.equal((await db.query('SELECT session_id FROM av_outbox WHERE operation_id=$1',[args.operation_id])).rows.length,1);
});

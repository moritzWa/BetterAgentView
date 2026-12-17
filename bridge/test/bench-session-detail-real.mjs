// Offline replay only. Capture production data separately, read-only, before running.
// From bridge/: node test/bench-session-detail-real.mjs CAPTURE.json BASELINE_BRIDGE
// Capture: {snapshot: DashboardSnapshot (one target row), session: av_sessions row,
//           messages: av_messages rows}. Never prints captured titles, IDs or text.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {PGlite} from '@electric-sql/pglite';
import {privateMcp} from '../private/mcp.mjs';
import {ReadTrace} from '../private/read-trace.mjs';
import {observedOwner} from './fixtures/owner-view.mjs';

const check=(condition,label)=>assert(Boolean(condition),label);
if(process.argv.length!==4)throw new Error('Usage: node test/bench-session-detail-real.mjs CAPTURE.json BASELINE_BRIDGE');
const capture=JSON.parse(await readFile(process.argv[2],'utf8'));
const {privateMcp:baseline}=await import(pathToFileURL(resolve(process.argv[3],'private/mcp.mjs')).href);
check(capture.snapshot?.sessions?.length===1,'capture must contain exactly one dashboard row');
const row=capture.snapshot.sessions[0],session=capture.session;
check(session&&session.session_id===row.session_id,'capture session must match dashboard row');
check(row.id==='opencode:host:'+session.session_id,'capture must use a full paired OpenCode dashboard ID');
check(Array.isArray(capture.messages)&&capture.messages.length>0,'capture must contain real message rows');
const state=typeof session.state==='string'?JSON.parse(session.state):session.state;
check(state?.title===row.title,'original dashboard and mirror titles must agree');
check(!state.archived&&!state.deleted&&session.cursor!=null,'capture must be readable active mirrored history');
check(capture.messages.every(m=>m.session_id===session.session_id),'messages must belong to the captured target');
check(capture.messages.some(m=>m.generation===session.generation&&m.text?.trim()&&(state.visible_before==null||Number(m.message_order)<Number(state.visible_before))),'capture must contain visible active-generation text');
const principal={token_hash:'detail-replay',owner_id:'detail-replay-owner',device_id:'detail-replay-device',database_epoch:'detail-replay-epoch',audience:'read',scopes:'history:read'};
const deferred=[];
const fixed=async(request,deps)=>{
 const envelope=await request.clone().json(),trace=new ReadTrace(envelope.params.name);
 await trace.bind(deps.principal,envelope.params.arguments);
 const response=await privateMcp(request,{...deps,readTrace:trace});
 deferred.push(trace.outcome(response.clone()));
 return response;
};
const handlers={baseline,fixed},db=new PGlite();
const expectRenameFailure=process.env.EXPECT_RENAME_FAILURE==='1';
const rounds=100,warmup=10;
let runtime,macSeen;
const gate={activity:async()=>({source_checked_at:Date.now(),mac_seen_recently:macSeen}),runtime:async()=>runtime};
const deps={db,principal,gate};
const correctness=[];
const renamedTitle='Controlled dashboard rename qzxv981734';
check(!JSON.stringify(state).toLowerCase().includes(renamedTitle.toLowerCase()),'controlled name must not exist in mirror');
function configure({available=true,stale=false,renamed=false,snapshot=true}={}) {
 const now=Date.now();macSeen=available;
 runtime={available,partial:false,checked_at:available?now:0,statuses:available?[{session_id:session.session_id,status:'done',top_level:true,directory:row.directory,updated_at:now,attention_assessed:true}]:[]};
 if(snapshot)Object.assign(runtime,observedOwner({...capture.snapshot,captured_at:now-(stale?900_000:0),partial:false,sessions:[{...row,title:renamed?renamedTitle:row.title}]}));
}
async function rpc(handler,name,args={}) {
 check(['list_visible_sessions','session_brief','read_session'].includes(name),'only read tools are allowed');
 const response=await handler(new Request('https://detail-replay.invalid/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})}),deps);
 check(response.status===200,'RPC HTTP status must be 200');
 const body=await response.json();check(body.result&&!body.error,'RPC must return a tool result');
 const text=body.result.content?.[0]?.text;
 let value;try{value=JSON.parse(text);}catch{value=text;}
 return {error:Boolean(body.result.isError),value,text};
}
function briefOK(result,label,title) {
 check(!result.error&&result.value?.found===true,label+': brief found');
 check(result.value.session?.session_id===session.session_id,label+': exact target');
 check(result.value.history_state==='available'&&result.value.transcript?.length>0,label+': mirrored history');
 if(title!==undefined)check(result.value.session.title===title,label+': dashboard title');
}
function readOK(result,label) {
 check(!result.error&&result.value?.messages?.length>0,label+': read history');
 const originals=new Map(capture.messages.filter(m=>m.generation===session.generation).map(m=>[m.message_id,m]));
 check(result.value.messages.every(m=>{const original=originals.get(m.message_id);return original&&m.role===original.role&&original.text.startsWith(m.text);}),label+': captured message identity and text');
 check(Number(result.value.cursor)===Number(session.cursor),label+': mirrored cursor');
}
async function listed(handler,title,label) {
 const result=await rpc(handler,'list_visible_sessions',{inventory:true,include_scheduled_and_paused:true});
 check(!result.error,label+': list success');
 const target=result.value?.directories?.flatMap(d=>d.sessions).find(s=>s.id===row.id);
 check(target?.title===title,label+': listed exact full ID and title');
 return target;
}
const stats=values=>{const sorted=[...values].sort((a,b)=>a-b);return {n:sorted.length,...Object.fromEntries([['p50',.5],['p95',.95],['max',1]].map(([key,p])=>[key,+sorted[Math.ceil(sorted.length*p)-1].toFixed(2)]))};};
// The implementation can emit snapshot diagnostics. Keep replay output metadata-only.
const originalInfo=console.info;console.info=()=>{};
try {
 for(const path of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(path,import.meta.url),'utf8'));
 const scope=[principal.owner_id,principal.device_id,principal.database_epoch];
 await db.query('INSERT INTO av_owner_source(owner_id,device_id,database_epoch) VALUES($1,$2,$3)',scope);
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,scopes,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7)',[principal.token_hash,...scope,'read',principal.scopes,Date.now()+3600_000]);
 await db.query('INSERT INTO av_sessions(owner_id,device_id,database_epoch,session_id,generation,cursor,state,synced_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8)',[...scope,session.session_id,session.generation,session.cursor,JSON.stringify(state),session.synced_at??null]);
 for(const m of capture.messages)await db.query('INSERT INTO av_messages(owner_id,device_id,database_epoch,session_id,generation,message_id,message_order,role,text,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)',[...scope,session.session_id,m.generation,m.message_id,m.message_order,m.role,m.text,m.created_at,m.updated_at]);

 // Original real title: both implementations must complete list -> detail.
 for(const available of [true,false])for(const stale of [false,true])for(const [label,handler] of Object.entries(handlers)) {
  configure({available,stale});const target=await listed(handler,row.title,label+' original');
  for(const id of [target.id,session.session_id]) {
   briefOK(await rpc(handler,'session_brief',{session_id:id}),label+' original ID');
   readOK(await rpc(handler,'read_session',{session_id:id}),label+' original read');
  }
  briefOK(await rpc(handler,'session_brief',{query:target.title}),label+' original name');
  correctness.push({case:'original',implementation:label,runtime_available:available,stale,passed:true});
 }
 // Mirror title stays unchanged throughout. Rename only the dashboard capture.
 for(const available of [true,false])for(const stale of [false,true]) {
  configure({available,stale,renamed:true});
  for(const [label,handler] of Object.entries(handlers)) {
   const target=await listed(handler,renamedTitle,label+' renamed');
   for(const id of [target.id,session.session_id]) {
    briefOK(await rpc(handler,'session_brief',{session_id:id}),label+' renamed ID',label==='fixed'?renamedTitle:undefined);
    readOK(await rpc(handler,'read_session',{session_id:id}),label+' renamed read');
   }
   const named=await rpc(handler,'session_brief',{query:target.title});
   if(label==='fixed'||!expectRenameFailure)briefOK(named,label+' renamed name',renamedTitle);
   else if(!stale&&available)check(!named.error&&named.value?.found===false,'older baseline must reproduce fresh renamed-name lookup failure');
   correctness.push({case:'dashboard_rename',implementation:label,runtime_available:available,stale,name_found:!named.error&&named.value?.found===true,passed:true});
  }
 }
 configure({available:false,snapshot:false});
 for(const [label,handler] of Object.entries(handlers)) {
  for(const id of [row.id,session.session_id]) {
   briefOK(await rpc(handler,'session_brief',{session_id:id}),label+' offline mirrored ID');
   readOK(await rpc(handler,'read_session',{session_id:id}),label+' offline mirrored read');
  }
  // read_session has an explicit not-found error contract, unlike brief's found:false.
  const wrong=await rpc(handler,'read_session',{session_id:'opencode:host:ses_detail_replay_missing'});
  check(wrong.error&&wrong.text?.includes('session_not_found'),label+': wrong ID isError session_not_found');
  correctness.push({case:'no_snapshot_offline_mirrored_history_and_wrong_id',implementation:label,passed:true});
 }

 // Same fixture, same calls, alternating implementation order to reduce warm-cache bias.
 const latency={};
 for(const scenario of ['original_fresh','renamed_fresh','renamed_stale']) {
  const renamed=scenario!=='original_fresh',title=renamed?renamedTitle:row.title;
  latency[scenario]={baseline:{},fixed:{}};
  const calls=[['list','list_visible_sessions',{inventory:true,include_scheduled_and_paused:true}],['brief_id','session_brief',{session_id:row.id}],['brief_name','session_brief',{query:title}],['read_session','read_session',{session_id:row.id}]];
  for(let round=-warmup;round<rounds;round++) {
   configure({renamed,stale:scenario==='renamed_stale'});
   const order=round%2?Object.entries(handlers):Object.entries(handlers).reverse();
   for(const [metric,name,args] of calls)for(const [label,handler] of order) {
    const start=performance.now(),result=await rpc(handler,name,args),elapsed=performance.now()-start;
    check(!result.error,'timed read must not be an RPC error');
    if(name==='session_brief'&&(label==='fixed'||!renamed))briefOK(result,'timed brief');
    if(name==='read_session')readOK(result,'timed read');
    if(round>=0)(latency[scenario][label][metric]??=[]).push(elapsed);
   }
  }
  for(const paths of Object.values(latency[scenario]))for(const [metric,values] of Object.entries(paths))paths[metric]=stats(values);
 }
 const outbox=await db.query('SELECT count(*) AS n FROM av_outbox');
 check(Number(outbox.rows[0].n)===0,'no outbound writes');
 const traces=await Promise.all(deferred);check(traces.every(t=>t.wire_bytes>0&&t.wire_sha256?.length===64),'all deferred envelopes fingerprinted');
 console.log(JSON.stringify({correctness,rounds,warmup,latency_ms:latency,trace_count:traces.length,rows:1,messages:capture.messages.length,limitations:'Offline local PGlite replay of captured history and dashboard. Fixed includes source binding, MCP metadata and deferred wire fingerprints. Synthetic gate status/timestamps; no network, durable log storage, native runtime, model or production writes. EXPECT_RENAME_FAILURE=1 supports the older pre-title-fix baseline only.'},null,2));
} finally {console.info=originalInfo;await db.close();}

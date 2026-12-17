// Read-only captured dashboard + real message replay. No production credentials.
// node test/bench-owner-review-real.mjs /path/to/capture.json /path/to/baseline/bridge
// Capture shape: {snapshot: DashboardSnapshot, turns: {session_id: {user?, assistant?}}}
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {PGlite} from '@electric-sql/pglite';
import {privateMcp} from '../private/mcp.mjs';
import {observedOwner} from './fixtures/owner-view.mjs';

const capture=JSON.parse(await readFile(process.argv[2],'utf8'));
// Diagnostic snapshot logs are not part of transport latency. Both versions use
// the same quiet observer, fixtures and alternating call order.
console.info=()=>{};
const {privateMcp:before}=await import(pathToFileURL(resolve(process.argv[3],'private/mcp.mjs')));
const principal={token_hash:'isolated-replay',owner_id:'replay',device_id:'replay',database_epoch:'replay',scopes:'history:read messages:send'};
const runtime={available:false,partial:false,checked_at:0,statuses:[],...observedOwner(capture.snapshot)};
const gate={activity:async()=>({mac_seen_recently:false}),runtime:async()=>runtime};
const db=new PGlite();
const deps={db,principal,gate};
const stats=xs=>{const s=xs.toSorted((a,b)=>a-b);return Object.fromEntries([['p50',.5],['p95',.95],['max',1]].map(([k,p])=>[k,+s[Math.ceil(s.length*p)-1].toFixed(2)]));};
async function rpc(handler,name,args={}){
 const response=await handler(new Request('https://replay.invalid/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})}),deps);
 assert.equal(response.status,200);const body=await response.json();assert(!body.result.isError,body.result.content[0].text);return JSON.parse(body.result.content[0].text);
}
try {
 for(const path of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(path,import.meta.url),'utf8'));
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,scopes,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7)',[principal.token_hash,principal.owner_id,principal.device_id,principal.database_epoch,'read',principal.scopes,Date.now()+3600_000]);
 for(const row of capture.snapshot.sessions){
  const s=row.session_id;
  await db.query('INSERT INTO av_sessions(owner_id,device_id,database_epoch,session_id,generation,cursor,state) VALUES($1,$2,$3,$4,$5,100,$6)',[principal.owner_id,principal.device_id,principal.database_epoch,s,'g',JSON.stringify({title:row.title,archived:false,deleted:false,visible_before:null})]);
  for(const [role,m] of Object.entries(capture.turns[s]??{}))await db.query('INSERT INTO av_messages(owner_id,device_id,database_epoch,session_id,generation,message_id,message_order,role,text,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10)',[principal.owner_id,principal.device_id,principal.database_epoch,s,'g',m.id,m.order,role,m.text,m.created_at]);
 }
 const rounds=Number(process.env.BENCH_ROUNDS??200);assert(Number.isInteger(rounds)&&rounds>0);
 const samples={before:{next:[],list:[]},after:{next:[],list:[]}},expanded=[];
 for(let i=-16;i<rounds;i++)for(const [label,handler] of i%2?[['before',before],['after',privateMcp]]:[['after',privateMcp],['before',before]])for(const [path,name] of [['next','next_visible_session'],['list','list_visible_sessions']]){
  const start=performance.now();await rpc(handler,name);if(i>=0)samples[label][path].push(performance.now()-start);
 }
 const reviewed_ids=[],reviewed_keys=[];
 while(true){
  const next=await rpc(privateMcp,'next_visible_session',{reviewed_keys});
  if(next.state==='exhausted'){assert.equal(next.candidate,null);break;}
  assert.equal(next.state,'ready');const c=next.candidate;
  assert(['needs_input','task_done','project_done','ready_for_review'].includes(c.status));
  assert(capture.snapshot.sessions.some(s=>s.id===c.id));assert(!reviewed_ids.includes(c.id));
  reviewed_ids.push(c.id);reviewed_keys.push(c.review_key);
  assert(reviewed_ids.length<=capture.snapshot.sessions.length);
 }
 const list=await rpc(privateMcp,'list_visible_sessions');
 assert.deepEqual(new Set(list.directories.flatMap(d=>d.sessions.map(s=>s.id))),new Set(reviewed_ids));
 const beforeList=await rpc(before,'list_visible_sessions');
 const baselineIds=beforeList.directories.flatMap(d=>d.sessions.map(s=>s.id));
 for(const id of capture.expected_deferred??[])assert(!reviewed_ids.includes(id),'routine progress was surfaced: '+id);
 assert.equal((await rpc(privateMcp,'list_visible_sessions',{reviewed_keys})).counts.total,0);
 for(let i=-16;i<rounds;i++){const start=performance.now();await rpc(privateMcp,'next_visible_session',{include_other_sessions:true});if(i>=0)expanded.push(performance.now()-start);}
 const all=[];
 while(true){
  const next=await rpc(privateMcp,'next_visible_session',{reviewed_ids:all,include_other_sessions:true});
  if(next.state==='exhausted')break;assert.equal(next.state,'ready');assert(!all.includes(next.candidate.id));all.push(next.candidate.id);
  assert(all.length<=capture.snapshot.sessions.length);
 }
 assert.deepEqual(new Set(all),new Set(capture.snapshot.sessions.filter(s=>s.id==='opencode:host:'+s.session_id).map(s=>s.id)));
 console.log(JSON.stringify({rows:capture.snapshot.sessions.length,messages:Object.values(capture.turns).reduce((n,v)=>n+Object.keys(v).length,0),reviewed:reviewed_ids.length,expanded:all.length,exhausted:true,reported_false_positives_before:(capture.expected_deferred??[]).filter(id=>baselineIds.includes(id)).length,reported_false_positives_after:0,samples:rounds,latency_ms:Object.fromEntries(Object.entries(samples).map(([label,paths])=>[label,Object.fromEntries(Object.entries(paths).map(([p,x])=>[p,stats(x)]))])),expanded_latency_ms:stats(expanded),limitations:'Real captured dashboard and latest messages. Local PGlite, no network/model latency, no native runtime or production outbox holds.'},null,2));
} finally {await db.close();}

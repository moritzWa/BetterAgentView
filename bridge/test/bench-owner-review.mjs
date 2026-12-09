// Model-free, isolated MCP benchmark. Run: node test/bench-owner-review.mjs
// Alternates matched routes for eight candidates. Includes MCP serialization, parsing,
// real PostgreSQL queries in PGlite and local tool execution. No network or model latency.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {PGlite} from '@electric-sql/pglite';
import {privateMcp} from '../private/mcp.mjs';
import {SyncStore} from '../sync/store.mjs';
import {Outbox} from '../private/outbox.mjs';
import {observedOwner} from './fixtures/owner-view.mjs';

const count=96,turns=32,rounds=40;
const principal={token_hash:'synthetic',audience:'read',owner_id:'bench',device_id:'bench',database_epoch:'epoch',scopes:'history:read messages:send'};
const rows=Array.from({length:count},(_,i)=>{
 const session_id='review-'+String(i).padStart(3,'0'),directory='/projects/'+i%12;
 const category=['needs_input','task_done','idle','working','paused','scheduled'][i%6];
 return {id:'opencode:host:'+session_id,session_id,title:'Project '+i,directory,directory_path:directory,directory_label:directory,directory_id:'cwd:'+directory,category,provider:'OpenCode'};
});
const gate={activity:async()=>({source_checked_at:Date.now(),mac_seen_recently:true,history_fresh:true}),runtime:async()=>({available:true,partial:false,checked_at:Date.now(),statuses:[],...observedOwner({captured_at:Date.now(),sessions:rows})})};
const db=new PGlite(),store=new SyncStore(db),outbox=new Outbox(db,gate);
async function rpc(name,args){
 const request=new Request('https://bench.invalid/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})});
 const response=await privateMcp(request,{db,store,principal,outbox,gate}),text=await response.text(),body=JSON.parse(text);assert.equal(response.status,200);assert(body.result&&!body.result.isError,body.result?.content[0]?.text);
 return {value:JSON.parse(body.result.content[0].text),bytes:Buffer.byteLength(text)};
}
const stats=xs=>{const s=[...xs].sort((a,b)=>a-b);return Object.fromEntries([['p50',.5],['p95',.95],['max',1]].map(([k,p])=>[k,+s[Math.ceil(s.length*p)-1].toFixed(2)]));};
try {
 for(const path of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(path,import.meta.url),'utf8'));
 await db.query("INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,scopes,expires_at) VALUES ('synthetic','bench','bench','epoch','read','history:read messages:send',$1)",[Date.now()+3600_000]);
 await db.query("INSERT INTO av_sessions SELECT 'bench','bench','epoch','review-'||lpad(i::text,3,'0'),'g',100,jsonb_build_object('title','Project '||i,'archived',false,'deleted',false,'visible_before',null),now() FROM generate_series(0,$1::int-1) i",[count]);
 await db.query("INSERT INTO av_messages SELECT owner_id,device_id,database_epoch,session_id,generation,'m'||j,j,CASE WHEN j%2=0 THEN 'assistant' ELSE 'user' END,'Turn '||j||' on '||session_id||': '||repeat('Project detail. ',CASE WHEN j%2=0 THEN 150 ELSE 20 END),j*1000+right(session_id,3)::int,j*1000+right(session_id,3)::int FROM av_sessions CROSS JOIN generate_series(1,$1::int) j",[turns]);
 const samples=[[],[]],keys=[];
 for(let i=-8;i<rounds;i++){
  if(i%8===0)keys.length=0;
  let candidate;
  for(const more of i%2===0?[false,true]:[true,false]){
   const start=performance.now();const item=await rpc('next_visible_session',{reviewed_keys:keys});let bytes=item.bytes;
   const c=item.value.candidate;assert(c?.user&&c.agent&&c.review_key,'benchmark requires one-call context');
   assert(c.user.length<=600&&c.agent.length<=600,'single-call previews stay concise');
   if(more){const brief=await rpc('session_brief',{session_id:c.id});assert.equal(brief.value.session.session_id,c.id.slice('opencode:host:'.length));bytes+=brief.bytes;}
   const elapsed=performance.now()-start;
   if(candidate)assert.equal(c.review_key,candidate.review_key);candidate=c;
   if(i>=0)samples[+more].push({elapsed,bytes});
  }
  keys.push(candidate.review_key);
 }
 for(const [i,s] of samples.entries())console.log(JSON.stringify({route:i?'next+brief':'next',calls_per_item:i+1,rows:count,messages:count*turns,samples:s.length,ms:stats(s.map(x=>x.elapsed)),response_bytes:stats(s.map(x=>x.bytes))}));
} finally {await db.close();}

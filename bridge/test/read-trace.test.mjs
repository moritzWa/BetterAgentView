import {test,before,after} from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFile} from 'node:fs/promises';
import {PGlite} from '@electric-sql/pglite';
import {ReadTrace} from '../private/read-trace.mjs';
import {privateMcp} from '../private/mcp.mjs';
import {Timing} from '../private/timing.mjs';
import {application} from '../private/worker.mjs';
import {SyncStore} from '../sync/store.mjs';
import {digest} from '../sync/projection.mjs';
import {OWNER} from '../private/auth.mjs';

let db,principal;
const token='j'.repeat(43),id='ses_private_trace_target',canary='PRIVATE_QUERY_AND_SQL_CANARY';
const hash=text=>createHash('sha256').update(text).digest('hex');
const req=(name,args,bearer=token)=>new Request('https://trace.invalid/mcp',{method:'POST',headers:{authorization:'Bearer '+bearer,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})});
before(async()=>{
 db=new PGlite();for(const path of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(path,import.meta.url),'utf8'));
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(token),OWNER,'device','epoch','read',Date.now()+3600000,'history:read']);
 principal=await new SyncStore(db).authenticate(token,'read');
 await db.query('INSERT INTO av_sessions(owner_id,device_id,database_epoch,session_id,generation,cursor,state) VALUES($1,$2,$3,$4,$5,$6,$7)',[OWNER,'device','epoch',id,'g',1,{title:canary,archived:false,deleted:false}]);
});
after(()=>db.close());
const gate={activity:async()=>({mac_seen_recently:true}),runtime:async()=>({available:true,checked_at:Date.now(),statuses:[{session_id:id,status:'done',top_level:true,directory:'/private'}]})};

test('full/raw IDs and spoken names correlate without retaining any raw input',async()=>{
 const records=[];
 for(const args of [{session_id:id},{session_id:'opencode:host:'+id},{query:canary}]) {
  const trace=new ReadTrace('session_brief');await trace.bind(principal,args);
  const response=await privateMcp(req('session_brief',args),{db,principal,gate,readTrace:trace,timing:new Timing()});
  const wire=await response.clone().text(),rpc=JSON.parse(wire);
  assert.equal(rpc.result._meta.bav_request_id,trace.request_id);
  const record=await trace.outcome(response);
  assert.equal(record.result_state,'success');assert.equal(record.stage,'complete');assert(record.trace_in_body);
  assert.equal(record.wire_bytes,Buffer.byteLength(wire));assert.equal(record.wire_sha256,hash(wire));
  assert.equal(record.text_sha256,hash(rpc.result.content[0].text));
  records.push(record);
 }
 assert.equal(records[0].requested_target,records[1].requested_target);
 assert.equal(records[0].resolved_target,records[2].resolved_target);
 assert.equal(records[2].lookup_by,'name');assert(!records[2].requested_target);
 const logged=JSON.stringify(records);
 for(const secret of [id,canary,token,OWNER,'/private'])assert(!logged.includes(secret));
 const other=new ReadTrace('session_brief');await other.bind({...principal,database_epoch:'different'},{session_id:id});
 assert.notEqual((await other.outcome(Response.json({result:{}}))).requested_target,records[0].requested_target,'hashes are source scoped');
});

test('handler, response contract and grant failures have distinct redacted stages',async()=>{
 for(const failure of ['handler','output_validation','grant_recheck']) {
  const trace=new ReadTrace('session_brief');await trace.bind(principal,{session_id:id});
  const wrapped={transaction:fn=>db.transaction(fn),query:(sql,args)=>failure==='grant_recheck'?Promise.resolve({rows:[]}):db.query(sql,args)};
  const injectedGate={...gate,runtime:async()=>{
   if(failure==='handler')throw new Error(canary);
   const runtime=await gate.runtime();if(failure==='output_validation')runtime.statuses[0].status='invalid';return runtime;
  }};
  const response=await privateMcp(req('session_brief',{session_id:id}),{db:wrapped,principal,gate:injectedGate,readTrace:trace,timing:new Timing()});
  const record=await trace.outcome(response);
  assert.equal(record.result_state,'tool_error');assert.equal(record.failure_stage,failure);
  assert.equal(record.error_class,failure==='handler'?'unexpected':failure==='output_validation'?'contract':'sync');
  assert(!JSON.stringify(record).includes(canary));assert(!JSON.stringify(record).includes(id));
 }
});

test('worker correlates HTTP, MCP metadata, durable log and pre-handler failures; logging failure never fails the read',async()=>{
 const saved=[],events=[],warnings=[],pending=[];let persistFails=false;
 const originalWarn=console.warn;console.warn=(...args)=>warnings.push(args);
 const namespace={idFromName:x=>x,get:()=>({fetch:async(url,init)=>{
  const path=new URL(url).pathname;
  if(path==='/call-log'){if(persistFails)throw new Error(canary);saved.push(JSON.parse(init.body).record);return Response.json({ok:true});}
  if(path==='/runtime-read')return Response.json(await gate.runtime());
  return Response.json({mac_seen_recently:true});
 }})};
 const app=application({database:async()=>({query:(...a)=>db.query(...a),transaction:fn=>db.transaction(fn),close:async()=>{}}),readLog:r=>events.push(r)});
 const env={ISSUER:'https://trace.invalid',DATABASE_URL:'fixture',GATE:namespace},ctx={waitUntil:p=>pending.push(p)};
 try {
  const response=await app.fetch(req('read_session',{session_id:id}),env,ctx);
  const wire=await response.clone().text(),requestId=response.headers.get('X-BAV-Request-ID');
  assert.equal(JSON.parse(wire).result._meta.bav_request_id,requestId);
  await Promise.all(pending);assert.equal(saved[0].request_id,requestId);
  assert.equal(saved[0].wire_sha256,hash(wire));assert.equal(saved[0].result_state,'success');
  assert.equal(events[0].event,'bridge_mcp_read_received');assert.equal(events[1].request_id,requestId);
  const invalid=await app.fetch(req('read_session',{session_id:42,query:canary}),env,ctx);
  assert((await invalid.json()).result.isError);await Promise.all(pending);
  assert.equal(saved.at(-1).failure_stage,'input_validation');assert.equal(saved.at(-1).result_state,'tool_error');
  const denied=await app.fetch(req('read_session',{session_id:id},'wrong'),env,ctx);
  assert.equal(denied.status,401);await Promise.all(pending);
  assert.equal(events.at(-1).failure_stage,'authentication');
  persistFails=true;
  const success=await app.fetch(req('read_session',{session_id:id}),env,ctx);
  assert(!(await success.json()).result.isError);await Promise.all(pending);
  assert(warnings.some(w=>w[0]==='bridge_mcp_trace_persist_failed'));
  for(const secret of [id,canary,token,OWNER])assert(!JSON.stringify({events,saved,warnings}).includes(secret));
 } finally {console.warn=originalWarn;}
});

test('wire fingerprint hashes UTF-8 bytes, and an unreadable response is explicit',async()=>{
 const trace=new ReadTrace('read_session');
 const wire=JSON.stringify({result:{content:[{type:'text',text:'雪🙂'}]}});
 const record=await trace.outcome(new Response(wire));
 assert.equal(record.wire_sha256,hash(wire));assert.equal(record.text_bytes,Buffer.byteLength('雪🙂'));
 assert.equal((await trace.outcome(new Response('not JSON'))).failure_stage,'response_encoding');
});

test('one retry shares the existing budget request ID and does not leave a failed final trace',async()=>{
 const events=[],audit=[],pending=[];let attempts=0;
 const namespace={idFromName:x=>x,get:()=>({fetch:async url=>new URL(url).pathname==='/runtime-read'?Response.json(await gate.runtime()):Response.json({mac_seen_recently:true})})};
 const app=application({reviewReadMs:5000,writeLog:r=>audit.push(r),readLog:r=>events.push(r),database:async()=>{
  if(++attempts===1)throw Object.assign(new Error(canary),{code:'ECONNRESET'});
  return {query:(...a)=>db.query(...a),transaction:fn=>db.transaction(fn),close:async()=>{}};
 }});
 const response=await app.fetch(req('next_visible_session',{}),{ISSUER:'https://trace.invalid',DATABASE_URL:'fixture',GATE:namespace},{waitUntil:p=>pending.push(p)});
 const result=await response.json();assert(!result.result.isError);await Promise.all(pending);
 assert.equal(attempts,2);assert.equal(audit.length,2);assert.equal(events.length,1);
 const fingerprint=events[0];assert.equal(fingerprint.event,'bridge_mcp_read_fingerprint');
 assert.equal(response.headers.get('X-Request-Id'),response.headers.get('X-BAV-Request-ID'));
 assert.equal(fingerprint.request_id,result.result._meta.bav_request_id);assert.equal(fingerprint.request_id,audit[0].request_id);
 assert.equal(fingerprint.attempts,2);assert.equal(fingerprint.previous_failure_stage,'database_connect');
 assert.equal(fingerprint.result_state,'success');assert.equal(fingerprint.failure_stage,undefined);assert.equal(fingerprint.error_code,undefined);
});

test('a deadline during teardown reports cleanup rather than a completed handler as the failure stage',{timeout:5000},async()=>{
 let enteredClose,releaseClose;
 const entered=new Promise(resolve=>{enteredClose=resolve;}),closing=new Promise(resolve=>{releaseClose=resolve;});
 const events=[],pending=[];
 const namespace={idFromName:x=>x,get:()=>({fetch:async url=>new URL(url).pathname==='/runtime-read'?Response.json(await gate.runtime()):Response.json({mac_seen_recently:true})})};
 const app=application({reviewReadMs:500,writeLog:()=>{},readLog:r=>events.push(r),database:async()=>({query:(...a)=>db.query(...a),transaction:fn=>db.transaction(fn),close:()=>{enteredClose();return closing;}})});
 try {
  const work=app.fetch(req('next_visible_session',{}),{ISSUER:'https://trace.invalid',DATABASE_URL:'fixture',GATE:namespace},{waitUntil:p=>pending.push(p)});
  await entered;
  const response=await work,rpc=await response.json();releaseClose();await Promise.all(pending);
  assert.equal(JSON.parse(rpc.result.content[0].text).error,'review_read_timeout');
  assert.equal(events[0].failure_stage,'cleanup');assert.equal(events[0].error_class,'timeout');
  assert.equal(events[0].request_id,rpc.result._meta.bav_request_id);assert.equal(events[0].request_id,response.headers.get('X-Request-Id'));
 } finally {releaseClose();}
});

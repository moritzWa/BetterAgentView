/** Matched alternating full application.fetch benchmark, Linux fixture only.
 * Replays an actual native start receipt from start-conflict-native.py.
 * Network/model/native execution excluded here; covered by the native E2E.
 */
import assert from 'node:assert/strict';
import {readFile,writeFile} from 'node:fs/promises';
import {performance} from 'node:perf_hooks';
import {PGlite} from '@electric-sql/pglite';
const stage=process.env.STARTQA_STAGE;assert(process.platform==='linux'&&stage?.startsWith('/tmp/startqa-'));
const {application:baseline}=await import(stage+'/baseline/bridge/private/worker.mjs');
const {application:candidate}=await import(stage+'/bridge/private/worker.mjs');
const {Starts}=await import(stage+'/bridge/private/starts.mjs');
const {SyncStore}=await import(stage+'/bridge/sync/store.mjs');
const {OWNER}=await import(stage+'/bridge/private/auth.mjs');
const {WakeGate,gateClient}=await import(stage+'/bridge/private/gate.mjs');
const {digest}=await import(stage+'/bridge/sync/projection.mjs');
const evidence=JSON.parse(await readFile(stage+'/evidence/results-candidate.json','utf8'));
const original=evidence.find(r=>r.tool==='start_session'&&r.result.enqueued).args;
const receipt=evidence.find(r=>r.tool==='start_status'&&r.args.operation_id===original.operation_id).result;
assert.equal(receipt.status,'started');assert(receipt.session_id);
const db=new PGlite();
for(const name of ['sync','private'])await db.exec(await readFile(stage+'/bridge/'+name+'/schema.sql','utf8'));
const memory=new Map(),storage={
 get:async key=>Array.isArray(key)?new Map(key.filter(k=>memory.has(k)).map(k=>[k,structuredClone(memory.get(k))])):structuredClone(memory.get(key)),
 put:async(key,value)=>{for(const [k,v]of typeof key==='object'?Object.entries(key):[[key,value]])memory.set(k,structuredClone(v));},
 delete:async key=>memory.delete(key),transaction:async fn=>fn(storage)};
const gate=new WakeGate({storage}),GATE={idFromName:x=>x,get:()=>({fetch:(url,init)=>gate.fetch(new Request(url,init))})};
const endpoint='https://fixture.invalid',device='startqa_bench',epoch='fixture',expires_at=Date.now()+3600000;
const token='r'.repeat(43),writerToken='w'.repeat(43);
for(const [value,audience,scopes] of [[token,'read','history:read messages:send'],[writerToken,'sync','history:sync messages:deliver']])
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(value),OWNER,device,epoch,audience,expires_at,scopes]);
const store=new SyncStore(db),reader=await store.authenticate(token,'read'),writer=await store.authenticate(writerToken,'sync');
const starts=new Starts(db,{signal:async()=>{},activity:async()=>({mac_seen_recently:true})});
await starts.enqueue(reader,original);await starts.lease(writer);
await starts.ack(writer,{operation_id:original.operation_id,status:receipt.status,session_id:receipt.session_id});
const apps=Object.fromEntries(Object.entries({baseline,candidate}).map(([key,create])=>[key,create({database:async()=>({query:(...args)=>db.query(...args),transaction:fn=>db.transaction(fn),close:async()=>{}}),writeLog:()=>{},readLog:()=>{}})]));
async function rpc(variant,tool,args){
 const request=new Request(endpoint+'/mcp',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name:tool,arguments:args}})});
 const response=await apps[variant].fetch(request,{ISSUER:endpoint,GATE,DATABASE_URL:'fixture'});
 assert.equal(response.status,200);
 const body=await response.json();return {body,result:JSON.parse(body.result.content[0].text)};
}
const samples={baseline:{},candidate:{}},cases=['new_request','exact_retry','conflict','status'];
try{
 for(let pass=0;pass<210;pass++){
  for(const name of pass%2?[...cases].reverse():cases){
   for(const variant of pass%2?['candidate','baseline']:['baseline','candidate']){
    const args=name==='new_request'?{...original,operation_id:'bench_'+variant+'_'+pass}:name==='status'?{operation_id:original.operation_id}:name==='conflict'?{...original,text:'Changed synthetic task'}:original;
    const tool=name==='status'?'start_status':'start_session';
    const begin=performance.now(),out=await rpc(variant,tool,args),elapsed=performance.now()-begin;
    if(name==='conflict'){
     assert.equal(out.result.error,'operation_id_conflict');
     if(variant==='candidate'){assert.equal(out.result.existing_start.session_id,receipt.session_id);assert.equal(out.result.delivery_state,'uncertain');assert(!('text' in out.result.existing_start));}
     else{assert.equal(out.result.delivery_state,'not_sent');assert(!('existing_start' in out.result));}
    }else if(name==='status')assert.equal(out.result.session_id,receipt.session_id);
    else assert(out.result.enqueued);
    if(pass>=10)(samples[variant][name]??=[]).push(elapsed);
    if(name==='new_request')assert.equal((await rpc(variant,'cancel_start',{operation_id:args.operation_id,confirmed:true})).result.status,'cancelled');
   }
  }
 }
 const stats=values=>{const xs=[...values].sort((a,b)=>a-b);return {n:xs.length,p50:xs[Math.ceil(xs.length*.5)-1],p95:xs[Math.ceil(xs.length*.95)-1],max:xs.at(-1)};};
 const output={method:'paired alternating full application.fetch + consumed JSON response; shared PGlite DB and gate; replay of actual native-confirmed receipt',native_receipt_session_id:receipt.session_id,latency_ms:Object.fromEntries(Object.entries(samples).map(([variant,paths])=>[variant,Object.fromEntries(Object.entries(paths).map(([path,xs])=>[path,stats(xs)]))])),raw_timings_ms:samples,limitations:'No TLS/network, native execution or model overhead in this paired microbenchmark. Native E2E separately covers those paths. PGlite and in-memory gate, not production Neon/Cloudflare storage.'};
 await writeFile(stage+'/evidence/paired-summary.json',JSON.stringify(output,null,2));console.log(JSON.stringify({...output,raw_timings_ms:undefined}));
}finally{await db.close();}

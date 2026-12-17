// Full application.fetch transport replay; isolated PGlite and captured owner view.
// node test/bench-review-transport-real.mjs capture.json baseline/bridge [rounds=1000]
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {createHash} from 'node:crypto';
import {PGlite} from '@electric-sql/pglite';
import {application} from '../private/worker.mjs';
import {OWNER} from '../private/auth.mjs';
import {digest} from '../sync/projection.mjs';
import {observedOwner} from './fixtures/owner-view.mjs';

const capturePath=resolve(process.argv[2]),baseline=resolve(process.argv[3]);
// The stale captured snapshot logs once per read. Use the same no-op info sink
// for both workers, avoiding terminal I/O noise and keeping stdout valid JSON.
const originalInfo=console.info;console.info=()=>{};
const rounds=Number(process.argv[4]??1000);
assert(Number.isInteger(rounds)&&rounds>0);
const captureBytes=await readFile(capturePath),capture=JSON.parse(captureBytes);
const {application:before}=await import(pathToFileURL(resolve(baseline,'private/worker.mjs')));
const token='r'.repeat(43),device='transport-replay',epoch='transport-replay';
const runtime={available:false,partial:false,checked_at:0,statuses:[],...observedOwner(capture.snapshot)};
const gatePaths={};
const namespace={idFromName:x=>x,get:()=>({fetch:async(url,init)=>{
  const path=new URL(url).pathname;gatePaths[path]=(gatePaths[path]??0)+1;
  assert.equal(JSON.parse(init.body).source,device+'|'+epoch);
  if(path==='/activity')return Response.json({mac_seen_recently:false});
  if(path==='/runtime-read')return Response.json(runtime);
  throw new Error('Unexpected gate route '+path);
}})};
const env={ISSUER:'https://replay.invalid',GATE:namespace,DATABASE_URL:'isolated-pglite'};
const db=new PGlite();
const adapter={query:(...args)=>db.query(...args),transaction:fn=>db.transaction(fn),close:async()=>{}};
const options={database:async()=>adapter,writeLog:()=>{}};
const apps={before:before(options),after:application(options)};
const names={next:'next_visible_session',list:'list_visible_sessions'};
const samples={before:{next:[],list:[]},after:{next:[],list:[]}};
const projection=(path,value)=>path==='next'?{state:value.state,id:value.candidate?.id??null,review_key:value.candidate?.review_key??null}:value.directories.flatMap(d=>d.sessions.map(s=>({id:s.id,review_key:s.review_key})));
const stats=xs=>{
  const sorted=xs.toSorted((a,b)=>a-b);
  return {n:xs.length,...Object.fromEntries([['p50',.5],['p95',.95],['max',1]].map(([key,q])=>[key,+sorted[Math.ceil(sorted.length*q)-1].toFixed(3)]))};
};
async function rpc(label,path,args={}){
  const start=performance.now();
  const response=await apps[label].fetch(new Request(env.ISSUER+'/mcp',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name:names[path],arguments:args}})}),env);
  const body=await response.json(),elapsed=performance.now()-start;
  assert.equal(response.status,200);assert.equal(body.error,undefined,JSON.stringify(body));
  assert(!body.result.isError,JSON.stringify(body));
  return {value:JSON.parse(body.result.content[0].text),elapsed};
}
async function parity(args){
  const report={};
  for(const path of Object.keys(names)){
    const input=path==='list'&&args.include_other_sessions?{inventory:true,include_scheduled_and_paused:true}:args;
    const a=await rpc('before',path,input),b=await rpc('after',path,input);
    assert.deepEqual(projection(path,b.value),projection(path,a.value));
    report[path]=projection(path,a.value);
  }
  return report;
}
try {
  for(const path of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(path,import.meta.url),'utf8'));
  await db.query('INSERT INTO av_owner_source VALUES ($1,$2,$3)',[OWNER,device,epoch]);
  for(const [raw,audience,d,e] of [[token,'read','*','*'],['s'.repeat(43),'sync',device,epoch]])
    await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,scopes,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(raw),OWNER,d,e,audience,'history:read history:sync messages:send',Date.now()+3600_000]);
  for(const row of capture.snapshot.sessions){
    const s=row.session_id;
    await db.query('INSERT INTO av_sessions(owner_id,device_id,database_epoch,session_id,generation,cursor,state) VALUES($1,$2,$3,$4,$5,100,$6)',[OWNER,device,epoch,s,'g',JSON.stringify({title:row.title,archived:false,deleted:false,visible_before:null})]);
    for(const [role,m] of Object.entries(capture.turns[s]??{}))await db.query('INSERT INTO av_messages(owner_id,device_id,database_epoch,session_id,generation,message_id,message_order,role,text,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10)',[OWNER,device,epoch,s,'g',m.id,m.order,role,m.text,m.created_at]);
  }
  const expected=await parity({}),expanded=await parity({include_other_sessions:true});
  for(let i=-20;i<rounds;i++)for(const label of i%2?['before','after']:['after','before'])for(const path of i%2?['next','list']:['list','next']){
    const result=await rpc(label,path);
    assert.deepEqual(projection(path,result.value),expected[path]);
    if(i>=0)samples[label][path].push(result.elapsed);
  }
  const walks={};
  for(const includeOther of [false,true]){
    const reviewed_ids=[],reviewed_keys=[];
    for(;;){
      const args={reviewed_ids,reviewed_keys,include_other_sessions:includeOther};
      const a=(await rpc('before','next',args)).value,b=(await rpc('after','next',args)).value;
      assert.deepEqual(projection('next',b),projection('next',a));
      if(a.state==='exhausted'){assert.equal(a.candidate,null);break;}
      assert.equal(a.state,'ready');assert(!reviewed_ids.includes(a.candidate.id));
      reviewed_ids.push(a.candidate.id);reviewed_keys.push(a.candidate.review_key);
      assert(reviewed_ids.length<=capture.snapshot.sessions.length);
    }
    const listed=(includeOther?expanded:expected).list.map(s=>s.id);
    // Baseline list filters and next progression differ. Cross-path policy is
    // not this transport change's contract; assert each path against baseline.
    if(includeOther)assert.deepEqual(new Set(reviewed_ids),new Set(capture.snapshot.sessions.map(s=>s.id)));
    walks[includeOther?'expanded':'default']={count:reviewed_ids.length,list_count:listed.length,ordered_ids:reviewed_ids,exhausted:true};
  }
  const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
  const hashes={capture_sha256:hash(captureBytes),harness_sha256:hash(await readFile(new URL(import.meta.url)))};
  for(const [label,root] of [['before',baseline],['after',resolve(new URL('..',import.meta.url).pathname)]]){
    hashes[label]={};
    for(const file of ['private/worker.mjs','private/mcp.mjs','private/read-budget.mjs']){
      try{hashes[label][file]=hash(await readFile(resolve(root,file)));}catch(error){if(error.code!=='ENOENT')throw error;hashes[label][file]=null;}
    }
  }
  console.log(JSON.stringify({transport:'application.fetch through response body JSON consumption',rows:capture.snapshot.sessions.length,messages:Object.values(capture.turns).reduce((n,v)=>n+Object.keys(v).length,0),samples_per_path:rounds,latency_ms:Object.fromEntries(Object.entries(samples).map(([label,paths])=>[label,Object.fromEntries(Object.entries(paths).map(([path,xs])=>[path,stats(xs)]))])),parity:{exact_candidate_and_review_key:true,ordered_list_ids_and_review_keys:true,full_set:true,walks},gate_paths:gatePaths,hashes,limitations:['Captured 38 rows: 36 real dashboard rows plus 2 reconstructed labels; 76 latest messages.','Same in-process Node/PGlite database, injected no-op connection close and audit sink; no network, production DB, actual Durable Object storage, or Cloudflare isolate overhead.','Default priority semantics preserved from baseline, not redefined; expanded traversal proves captured full-set parity.','Fresh request construction, auth, gate client serialization, MCP SDK transport and response consumption included; fixture setup excluded.']},null,2));
} finally {console.info=originalInfo;await db.close();}

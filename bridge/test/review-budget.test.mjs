import {test,before,after} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {PGlite} from '@electric-sql/pglite';
import {application} from '../private/worker.mjs';
import {normalizeReadError} from '../private/database.mjs';
import {OWNER} from '../private/auth.mjs';
import {WakeGate,gateClient} from '../private/gate.mjs';
import {SyncStore} from '../sync/store.mjs';
import {digest} from '../sync/projection.mjs';
import {ownerCapture} from './fixtures/owner-view.mjs';

const tools=['next_visible_session','list_visible_sessions'];
const token='r'.repeat(43),writerToken='s'.repeat(43);
const title='PRIVATE_REVIEW_TITLE_CANARY',text='PRIVATE_REVIEW_TRANSCRIPT_CANARY';
const directory='/private/review-directory-canary',sessionId='ses_review_privacy_canary';
const deferred=()=>{let resolve;const promise=new Promise(r=>{resolve=r;});return {promise,resolve};};
const flush=()=>new Promise(resolve=>setImmediate(resolve));
let db,tokenHash,writerHash;
function storage(){
  const map=new Map();
  const s={get:async key=>Array.isArray(key)?new Map(key.filter(k=>map.has(k)).map(k=>[k,structuredClone(map.get(k))])):structuredClone(map.get(key)),
    put:async(key,value)=>{for(const [k,v] of typeof key==='string'?[[key,value]]:Object.entries(key))map.set(k,structuredClone(v));},
    delete:async key=>map.delete(key),transaction:async fn=>fn(s)};
  return s;
}
before(async()=>{
  db=new PGlite();
  await db.exec(await readFile(new URL('../sync/schema.sql',import.meta.url),'utf8'));
  await db.exec(await readFile(new URL('../private/schema.sql',import.meta.url),'utf8'));
  tokenHash=await digest(token);writerHash=await digest(writerToken);
  await db.query('INSERT INTO av_owner_source VALUES ($1,$2,$3)',[OWNER,'device123','epoch123']);
  for(const [hash,audience] of [[tokenHash,'read'],[writerHash,'sync']])
    await db.query('INSERT INTO av_credentials (token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES ($1,$2,$3,$4,$5,$6,$7)',[hash,OWNER,'device123','epoch123',audience,Date.now()+3600_000,'history:read history:sync messages:send']);
  const store=new SyncStore(db),writer=await store.authenticate(writerToken,'sync');
  await store.apply(writer,{version:1,batch_id:'review-budget-baseline',session_id:sessionId,kind:'baseline',from:0,through:10,upload_id:'review-budget-upload',chunk:0,complete:true,
    session:{title,archived:false,deleted:false,visible_before:null},messages:[
      {id:'review_user',role:'user',order:1,created_at:1,updated_at:1,text:'PRIVATE_REVIEW_USER_CANARY'},
      {id:'review_reply',role:'assistant',order:2,created_at:2,updated_at:2,text}],delete_ids:[]});
  // Warm real SDK and SQL paths outside measured deadline tests.
  const f=await fixture({reviewReadMs:5000});
  for(const name of tools)assertSuccess(name,(await f.call(name)).rpc);
});
after(async()=>db?.close());

async function fixture({reviewReadMs=100,onConnect,onQuery,onGate,onClose}={}){
  const logs=[],queries=[],gateCalls=[],closes=[],connections=[];
  const object=new WakeGate({storage:storage()});
  const rawFetch=(url,init)=>object.fetch(new Request(url,init));
  const namespace={idFromName:x=>x,get:()=>({fetch:async(url,init)=>{
    const path=new URL(url).pathname;gateCalls.push(path);
    const proceed=()=>rawFetch(url,init);
    return onGate?onGate(path,proceed):proceed();
  }})};
  const setup=gateClient({idFromName:x=>x,get:()=>({fetch:rawFetch})},OWNER);
  await setup.enroll({token_hash:writerHash,owner_id:OWNER,device_id:'device123',database_epoch:'epoch123',expires_at:Date.now()+3600_000});
  const publish=async(newTitle=title)=>setup.setRuntime(writerHash,{available:true,partial:false,statuses:[{session_id:sessionId,status:'done'}],
    owner_view:ownerCapture({captured_at:Date.now(),sessions:[{id:'opencode:host:'+sessionId,session_id:sessionId,title:newTitle,provider:'OpenCode',directory,directory_id:'cwd:'+directory,directory_path:directory,directory_label:directory,category:'task_done'}]})});
  await publish();
  const app=application({reviewReadMs,writeLog:record=>logs.push(record),database:async(...args)=>{
    connections.push(args);const attempt=connections.length;
    const adapter={query:async(sql,params)=>{queries.push(sql);return onQuery?onQuery(sql,params,()=>db.query(sql,params),attempt):db.query(sql,params);},
      transaction:fn=>db.transaction(fn),close:async()=>{closes.push(attempt);if(onClose)await onClose(attempt);}};
    return onConnect?onConnect(attempt,adapter):adapter;
  }});
  const env={ISSUER:'https://bridge.invalid',GATE:namespace,DATABASE_URL:'synthetic-private-database-canary'};
  return {logs,queries,gateCalls,closes,connections,publish,fetch:request=>app.fetch(request,env),async call(name,bearer=token,ctx){
    const started=performance.now();
    const response=await app.fetch(new Request(env.ISSUER+'/mcp',{method:'POST',headers:{authorization:'Bearer '+bearer,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},
      body:JSON.stringify({jsonrpc:'2.0',id:731,method:'tools/call',params:{name,arguments:{}}})}),env,ctx);
    return {response,rpc:await response.json(),elapsed:performance.now()-started};
  }};
}
function assertAudit(f,name,reason){
  assert.equal(f.logs.length,2,'exactly one arrival and one terminal outcome');
  const [arrival,outcome]=f.logs;
  assert.equal(arrival.event,'bridge_mcp_read_received');assert.equal(outcome.event,'bridge_mcp_read_outcome');
  assert.equal(arrival.tool,name);assert.equal(outcome.tool,name);assert.equal(outcome.request_id,arrival.request_id);
  assert.equal(typeof arrival.request_id,'string');assert.equal(outcome.reason,reason);
  assert.deepEqual(Object.keys(arrival).sort(),['at_ms','event','request_id','tool']);
  assert.deepEqual(Object.keys(outcome).sort(),['at_ms','event','http_status','ms','phase','reason','request_id','tool']);
  const serialized=JSON.stringify(f.logs);
  for(const secret of [token,tokenHash,writerToken,writerHash,title,text,directory,sessionId,OWNER,'synthetic-private-database-canary','SELECT','arguments'])
    assert(!serialized.includes(secret),'audit must not contain '+secret);
}
function value(rpc){assert.equal(rpc.id,731);assert.equal(rpc.error,undefined);return JSON.parse(rpc.result.content[0].text);}
function assertReadError(name,result,code){
  assert.equal(result.response.status,200);assert.equal(result.rpc.result.isError,true);
  const body=value(result.rpc);
  assert.equal(body.error,code);assert.equal(body.action,name);assert.equal(body.retryable,true);
  assert.equal(body.state,undefined);assert.equal(body.candidate,undefined);assert.equal(body.directories,undefined);
  assert.match(body.say_to_owner,/No session was selected/);
  assert(result.elapsed<1500,`actual application deadline exceeded generous acceptance margin: ${result.elapsed}ms`);
}
function assertSuccess(name,rpc,expectedTitle=title){
  assert(!rpc.result.isError,JSON.stringify(rpc));const body=value(rpc);
  if(name==='next_visible_session'){
    assert.equal(body.state,'ready');assert.equal(body.candidate.title,expectedTitle);assert.equal(body.candidate.agent,text);
  }else{
    assert.equal(body.counts.total,1);assert.equal(body.directories[0].sessions[0].title,expectedTitle);assert.equal(body.directories[0].sessions[0].agent,text);
  }
}

for(const name of tools){
  for(const attempt of [1,2])test(`${name}: expired pending connection attempt ${attempt} owns late cleanup through waitUntil`,{timeout:10000},async t=>{
    const entered=deferred(),release=deferred(),closed=deferred(),owned=[];
    t.after(()=>release.resolve());
    const f=await fixture({onConnect:async(index,adapter)=>{
      if(index<attempt)throw Object.assign(new Error('PRIVATE_RETRY_CONNECT_CANARY'),{code:'ECONNRESET'});
      assert.equal(index,attempt);entered.resolve();await release.promise;return adapter;
    },onClose:()=>closed.resolve()});
    const ctx={waitUntil(work){assert.equal(typeof work?.then,'function');owned.push(work);}};
    const pending=f.call(name,token,ctx);
    await entered.promise;
    const result=await pending;
    assertReadError(name,result,'review_read_timeout');assertAudit(f,name,'review_read_timeout');
    assert.equal(f.connections.length,attempt);assert.equal(f.closes.length,0,'response returns while late connection is unresolved');
    assert.equal(f.queries.length,0);assert.equal(f.gateCalls.filter(path=>path!=='/call-log').length,0);
    // waitUntil receives cleanup before diagnostic logging, and that cleanup
    // must stay pending until the late connection can actually be closed.
    assert(owned.length>=1,'expiry must submit owned cleanup even during connect');
    const cleanup=owned[0];let cleanupDone=false;cleanup.then(()=>{cleanupDone=true;});
    await flush();assert.equal(cleanupDone,false,'cleanup must own the unresolved connection, not just the completed audit');
    release.resolve();await closed.promise;await cleanup;await Promise.all(owned);await flush();
    assert.deepEqual(f.closes,[attempt],'late connection closes exactly once');
    assert.equal(f.queries.length,0,'expired late connection must never authenticate or start SQL');
    assertAudit(f,name,'review_read_timeout');
  });
  test(`${name}: connect failure followed by handler failure shares one retry allowance`,{timeout:10000},async()=>{
    let handlerFailures=0;
    const f=await fixture({onConnect:(attempt,adapter)=>{
      if(attempt===1)throw Object.assign(new Error('PRIVATE_FIRST_CONNECT_FAILURE_CANARY'),{code:'ECONNRESET'});
      return adapter;
    },onQuery:(sql,_args,proceed)=>{
      if(sql.includes('md5(m.text) AS content_hash')){
        handlerFailures++;
        throw Object.assign(new Error('PRIVATE_SECOND_HANDLER_FAILURE_CANARY'),{code:'ECONNRESET'});
      }
      return proceed();
    }});
    const result=await f.call(name);
    assertReadError(name,result,'review_read_unavailable');
    assert.equal(f.connections.length,2,'retry cap applies across connection and handler failures');
    assert.equal(handlerFailures,1);assert.deepEqual(f.closes,[2]);
    assert.equal(f.queries.filter(q=>q.startsWith('SELECT * FROM av_credentials')).length,1);
    assertAudit(f,name,'review_read_unavailable');
    assert(!JSON.stringify(f.logs).includes('PRIVATE_FIRST_CONNECT_FAILURE_CANARY'));
    assert(!JSON.stringify(f.logs).includes('PRIVATE_SECOND_HANDLER_FAILURE_CANARY'));
  });
  for(const phase of ['connect','auth','touch','runtime','review-turn SQL','close']){
    test(`${name}: hanging ${phase} is one private, bounded timeout and cannot resume querying`,{timeout:10000},async t=>{
      const entered=deferred(),release=deferred(),closed=deferred();let blocked=false;
      const block=async proceed=>{assert(!blocked,'operation must not retry after timeout');blocked=true;entered.resolve();await release.promise;return proceed();};
      t.after(()=>release.resolve());
      const f=await fixture({
        onConnect:(_n,adapter)=>phase==='connect'?block(()=>adapter):adapter,
        onQuery:(sql,_args,proceed)=>((phase==='auth'&&sql.startsWith('SELECT * FROM av_credentials'))||(phase==='review-turn SQL'&&sql.includes('md5(m.text) AS content_hash')))?block(proceed):proceed(),
        onGate:(path,proceed)=>((phase==='touch'&&path==='/activity')||(phase==='runtime'&&path==='/runtime-read'))?block(proceed):proceed(),
        onClose:async()=>{if(phase==='close')await block(()=>undefined);closed.resolve();},
      });
      const pending=f.call(name);
      // Prove the selected dependency was reached, rather than timing setup.
      await entered.promise;
      const result=await pending;
      assertReadError(name,result,'review_read_timeout');assertAudit(f,name,'review_read_timeout');
      if(phase!=='connect')assert.equal(f.closes.length,1,'expiry must initiate cleanup before the blocked dependency resolves');
      const queryCount=f.queries.length,gateCount=f.gateCalls.length;
      release.resolve();await closed.promise;await flush();
      assert.equal(f.connections.length,1);assert.equal(f.queries.length,queryCount,'late resolution cannot start more SQL');
      assert.equal(f.gateCalls.length,gateCount,'late resolution cannot fetch another gate value');
      assert.equal(f.closes.length,1);assertAudit(f,name,'review_read_timeout');
    });
  }
  for(const persistent of [false,true])test(`${name}: ${persistent?'persistent':'single'} ECONNRESET uses at most two fresh connections`,{timeout:10000},async()=>{
    const f=await fixture({onConnect:(attempt,adapter)=>{
      if(attempt===1||persistent)throw Object.assign(new Error('PRIVATE_CONNECTION_ERROR_CANARY'),{code:'ECONNRESET'});
      return adapter;
    }});
    const result=await f.call(name);assert.equal(f.connections.length,2);
    if(persistent)assertReadError(name,result,'review_read_unavailable');else assertSuccess(name,result.rpc);
    assert.equal(f.queries.filter(q=>q.startsWith('SELECT * FROM av_credentials')).length,persistent?0:1);
    assertAudit(f,name,persistent?'review_read_unavailable':'returned');
    assert(!JSON.stringify(f.logs).includes('PRIVATE_CONNECTION_ERROR_CANARY'));
  });
  test(`${name}: handler runtime 503 re-reads the whole view without publishing partial results`,{timeout:10000},async()=>{
    let runtimeReads=0,f;
    f=await fixture({onGate:async(path,proceed)=>{
      if(path==='/runtime-read'&&++runtimeReads===1){
        await f.publish('REPLACED_AFTER_TRANSIENT_CANARY');
        return new Response('PRIVATE_503_BODY_CANARY',{status:503});
      }
      return proceed();
    }});
    const result=await f.call(name);assertSuccess(name,result.rpc,'REPLACED_AFTER_TRANSIENT_CANARY');
    assert.equal(runtimeReads,2);assert.equal(f.connections.length,2,'retry opens a fresh authenticated invocation');
    assert.equal(f.queries.filter(q=>q.startsWith('SELECT * FROM av_credentials')).length,2);
    assert.equal(f.gateCalls.filter(p=>p==='/activity').length,4,'both initial touches and both complete reads');
    assert.deepEqual(f.closes,[1,2]);
    assert.equal(f.queries.filter(q=>q.includes('md5(m.text) AS content_hash')).length,1,'failed view must not advance to turn SQL');
    assertAudit(f,name,'returned');assert(!JSON.stringify(f.logs).includes('PRIVATE_503_BODY_CANARY'));
  });
  for(const persistent of [false,true])test(`${name}: ${persistent?'persistent':'single'} mid-handler ECONNRESET discards the unusable connection`,{timeout:10000},async()=>{
    const broken=new Set();let failedTurns=0;
    const f=await fixture({onQuery:(sql,_args,proceed,attempt)=>{
      assert(!broken.has(attempt),'a failed connection must never be queried again');
      if(sql.includes('md5(m.text) AS content_hash')&&(attempt===1||persistent)){
        broken.add(attempt);failedTurns++;
        throw Object.assign(new Error('PRIVATE_BROKEN_CONNECTION_CANARY'),{code:'ECONNRESET'});
      }
      return proceed();
    }});
    const result=await f.call(name);
    assert.equal(f.connections.length,2);assert.equal(failedTurns,persistent?2:1);
    assert.equal(f.queries.filter(q=>q.startsWith('SELECT * FROM av_credentials')).length,2,'both connections authenticate independently');
    assert.deepEqual(f.closes,[1,2]);
    if(persistent)assertReadError(name,result,'review_read_unavailable');else assertSuccess(name,result.rpc);
    assertAudit(f,name,persistent?'review_read_unavailable':'returned');
    assert(!JSON.stringify(f.logs).includes('PRIVATE_BROKEN_CONNECTION_CANARY'));
  });
  for(const phase of ['auth','review-turn SQL'])for(const kind of ['57014','Query read timeout'])
    test(`${name}: ${phase} ${kind} is an explicit MCP timeout without retry`,{timeout:10000},async()=>{
      const f=await fixture({onQuery:(sql,_args,proceed)=>{
        if((phase==='auth'&&sql.startsWith('SELECT * FROM av_credentials'))||(phase==='review-turn SQL'&&sql.includes('md5(m.text) AS content_hash')))
          throw kind==='57014'?Object.assign(new Error('PRIVATE_SQL_TIMEOUT_CANARY'),{code:'57014'}):new Error('Query read timeout');
        return proceed();
      }});
      const result=await f.call(name);
      assertReadError(name,result,'review_read_timeout');assert.equal(f.connections.length,1);assert.deepEqual(f.closes,[1]);
      if(phase==='auth'){assert.equal(f.queries.length,1);assert.equal(f.gateCalls.length,0);}
      assertAudit(f,name,'review_read_timeout');assert(!JSON.stringify(f.logs).includes('PRIVATE_SQL_TIMEOUT_CANARY'));
    });
  test(`${name}: rejected bearer authentication is never retried`,{timeout:10000},async()=>{
    const f=await fixture(),result=await f.call(name,'x'.repeat(43));
    assert.equal(result.response.status,401);assert.deepEqual(result.rpc,{error:'unauthorized'});
    assert.equal(f.connections.length,1);assert.equal(f.queries.length,1);assert.equal(f.gateCalls.length,0);assert.equal(f.closes.length,1);
    assertAudit(f,name,'http_rejected');
  });
  test(`${name}: handler gate authentication failure is never retried`,{timeout:10000},async()=>{
    let reads=0;
    const f=await fixture({onGate:(path,proceed)=>path==='/runtime-read'?(reads++,new Response(null,{status:401})):proceed()});
    const result=await f.call(name);
    assert.equal(result.rpc.result.isError,true);assert.equal(reads,1);assert.equal(f.connections.length,1);
    // Gate failures now preserve a typed auth denial rather than masking it
    // as an operation failure. Neither the response nor audit may invite retry.
    const denial=value(result.rpc);
    assert.equal(denial.error,'unauthorized');assert.equal(denial.retryable,false);
    assertAudit(f,name,'unauthorized');
  });
}

test('read-only driver transport normalization recognizes exact native errors and preserves other failures',()=>{
  for(const [message,code] of [['Connection terminated unexpectedly','ECONNRESET'],['Connection terminated','ECONNRESET'],['timeout expired','ETIMEDOUT']]){
    const error=new Error(message);
    assert.equal(normalizeReadError(error),error,'preserve native error identity');
    assert.equal(error.code,code);assert.equal(error.message,message);
  }
  for(const error of [new Error('arbitrary application failure'),new Error('prefix Connection terminated unexpectedly'),
    Object.assign(new Error('Connection terminated'),{code:'57014'}),
    Object.assign(new Error('canceling statement due to statement timeout'),{code:'57014'}),
    Object.assign(new Error('timeout expired'),{code:'ECONNREFUSED'})]){
    const descriptors=Object.getOwnPropertyDescriptors(error);
    assert.equal(normalizeReadError(error),error);
    assert.deepEqual(Object.getOwnPropertyDescriptors(error),descriptors,'existing SQL codes and arbitrary application errors stay unchanged');
  }
});

test('incomplete MCP request stream times out and cancels its reader before opening a database',{timeout:10000},async()=>{
  const f=await fixture(),cancelled=deferred();let cancelCount=0;
  const body=new ReadableStream({start(controller){controller.enqueue(new TextEncoder().encode('{"jsonrpc":"2.0","params":'));},
    cancel(){cancelCount++;cancelled.resolve();}});
  const started=performance.now();
  const response=await f.fetch(new Request('https://bridge.invalid/mcp',{method:'POST',duplex:'half',headers:{authorization:'Bearer '+token,'Content-Type':'application/json'},body}));
  assert.equal(response.status,408);assert.deepEqual(await response.json(),{error:'request_body_timeout'});
  assert(performance.now()-started<1500,'body timeout must bound the actual application request');
  await cancelled.promise;assert.equal(cancelCount,1);assert(!body.locked,'timed-out reader releases its lock');
  assert.equal(f.connections.length,0);assert.equal(f.queries.length,0);assert.equal(f.gateCalls.length,0);assert.deepEqual(f.logs,[]);
});

test('oversized chunked MCP body is cancelled and rejected before envelope parsing or database open',{timeout:10000},async()=>{
  const f=await fixture(),cancelled=deferred();let cancelCount=0;
  const body=new ReadableStream({start(controller){controller.enqueue(new Uint8Array(600_000));controller.enqueue(new Uint8Array(400_001));},
    cancel(){cancelCount++;cancelled.resolve();}});
  const request=new Request('https://bridge.invalid/mcp',{method:'POST',duplex:'half',headers:{authorization:'Bearer '+token,'Content-Type':'application/json'},body});
  assert.equal(request.headers.get('content-length'),null,'exercise chunked byte counting, not declared size');
  const response=await f.fetch(request);
  assert.equal(response.status,413);assert.deepEqual(await response.json(),{error:'request_too_large'});
  await cancelled.promise;assert.equal(cancelCount,1);assert(!body.locked);
  assert.equal(f.connections.length,0);assert.equal(f.queries.length,0);assert.equal(f.gateCalls.length,0);assert.deepEqual(f.logs,[]);
});

test('normal MCP initialize still succeeds through bounded request pre-reading',{timeout:10000},async()=>{
  const f=await fixture();
  const response=await f.fetch(new Request('https://bridge.invalid/mcp',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},
    body:JSON.stringify({jsonrpc:'2.0',id:732,method:'initialize',params:{protocolVersion:'2024-11-05',capabilities:{},clientInfo:{name:'review-budget-regression',version:'1.0'}}})}));
  assert.equal(response.status,200);const rpc=await response.json();
  assert.equal(rpc.id,732);assert.equal(rpc.error,undefined);assert.equal(typeof rpc.result.protocolVersion,'string');
  assert.equal(typeof rpc.result.serverInfo.name,'string');assert(rpc.result.capabilities.tools);
  assert.equal(f.connections.length,1);assert.deepEqual(f.closes,[1]);assert.deepEqual(f.logs,[]);
});

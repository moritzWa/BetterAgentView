import {test,before,after} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {randomBytes} from 'node:crypto';
import {PGlite} from '@electric-sql/pglite';
import {WakeGate,gateClient} from '../private/gate.mjs';
import {OWNER} from '../private/auth.mjs';
import {application} from '../private/worker.mjs';
import {SyncStore} from '../sync/store.mjs';
import {digest} from '../sync/projection.mjs';
import {validateSecret,verifyWebhook} from '../private/reply-events.mjs';

let db,gate,gateStorage,namespace,store,writer,cursor=10;
const writerToken='s'.repeat(43),readerToken='r'.repeat(43),SOURCE='device123|epoch123';
const secret='whsec_'+randomBytes(32).toString('base64'),key=validateSecret(secret);
const state={title:'Synthetic penguin project',archived:false,deleted:false,visible_before:null};
const on={REPLY_EVENTS:'on',EVENTS_KEY:'k'.repeat(40)};
let env,hooks,hookStatus,app;
function storage() {
  const map=new Map();
  const s={get:async k=>Array.isArray(k)?new Map(k.filter(x=>map.has(x)).map(x=>[x,structuredClone(map.get(x))])):structuredClone(map.get(k)),put:async(k,v)=>{if(typeof k==='object')for(const [a,b] of Object.entries(k))map.set(a,structuredClone(b));else map.set(k,structuredClone(v));},delete:async k=>map.delete(k),transaction:async fn=>fn(s)};
  return s;
}
const req=(path,options={})=>new Request('https://bridge.invalid'+path,options);
const rpc=async(body,token=readerToken,e=env)=>(await app.fetch(req('/mcp',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,...body})}),e)).json();
const tool=async(name,args={})=>{const r=await rpc({method:'tools/call',params:{name,arguments:args}});return r.result.isError?{error:r.result.content[0].text}:JSON.parse(r.result.content[0].text);};
const runtime=(status,updated_at,last_user_message_id='u1')=>app.fetch(req('/v1/connector/runtime',{method:'POST',headers:{authorization:'Bearer '+writerToken},body:JSON.stringify({available:true,partial:false,statuses:[{session_id:'ses_fixture',status,completion:'unconfirmed',reason:null,updated_at,can_message:true,last_user_message_id,health:'idle'}]})}),env);
const addMessage=async(id,role,order,text)=>{const from=cursor;cursor++;await store.apply(writer,{version:1,batch_id:'b'+cursor,session_id:'ses_fixture',kind:'delta',from,through:cursor,session:state,messages:[{id,role,order,created_at:order,updated_at:order,text}],delete_ids:[]});};

before(async()=>{
  db=new PGlite();
  for(const f of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(f,import.meta.url),'utf8'));
  gateStorage=storage();
  const object=new WakeGate({storage:gateStorage});
  namespace={idFromName:x=>x,get:()=>({fetch:(url,init)=>object.fetch(new Request(url,init))})};
  gate=gateClient(namespace,OWNER);
  env={ISSUER:'https://bridge.invalid',GATE:namespace,DATABASE_URL:'synthetic',...on};
  await db.query('INSERT INTO av_owner_source VALUES ($1,$2,$3)',[OWNER,'device123','epoch123']);
  for(const [token,audience,scopes] of [[writerToken,'sync','history:sync messages:deliver'],[readerToken,'read','history:read messages:send']])
    await db.query('INSERT INTO av_credentials (token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES ($1,$2,$3,$4,$5,$6,$7)',[await digest(token),OWNER,'device123','epoch123',audience,Date.now()+3600_000,scopes]);
  await gate.enroll({token_hash:await digest(writerToken),owner_id:OWNER,device_id:'device123',database_epoch:'epoch123',expires_at:Date.now()+3600_000});
  store=new SyncStore(db);writer=await store.authenticate(writerToken,'sync');
  await store.apply(writer,{version:1,batch_id:'baseline',session_id:'ses_fixture',kind:'baseline',from:0,through:10,upload_id:'initial',chunk:0,complete:true,session:state,
    messages:[{id:'u1',role:'user',order:1,created_at:1,updated_at:1,text:'Check the penguins'},{id:'a1',role:'assistant',order:2,created_at:2,updated_at:2,text:'Old reply about penguins.'}],delete_ids:[]});
  hooks=[];hookStatus=()=>200;
  app=application({database:async()=>({query:(...a)=>db.query(...a),transaction:fn=>db.transaction(fn),close:async()=>{}}),resolve:async()=>['93.184.216.34'],
    replyFetch:async(url,init)=>{
      const body=JSON.parse(init.body),headers=Object.fromEntries(Object.entries(init.headers).map(([k,v])=>[k.toLowerCase(),v]));
      hooks.push({url,headers,body,signed:verifyWebhook(key,headers,init.body,Number(headers['webhook-timestamp'])*1000)});
      return body.type==='verification'?Response.json({challenge:body.challenge}):new Response(null,{status:hookStatus()});
    }});
});
after(async()=>db?.close());

test('the feature is invisible until REPLY_EVENTS is on',async()=>{
  const off={...env,REPLY_EVENTS:undefined};
  const init=await rpc({method:'initialize',params:{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'t',version:'1'}}},readerToken,off);
  assert.equal(init.result.capabilities.events,undefined);
  const list=await rpc({method:'tools/list',params:{}},readerToken,off);
  assert.equal(list.result.tools.some(t=>t.name==='session_replies'),false);
  assert.equal(JSON.stringify(init.result.instructions).includes('new_replies'),false);
});

test('initialize advertises events; the tool list has session_replies; events/list describes session.reply',async()=>{
  const init=await rpc({method:'initialize',params:{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'t',version:'1'}}});
  assert.deepEqual(init.result.capabilities.events,{});assert(init.result.capabilities.tools);
  assert.match(init.result.instructions,/new_replies/);
  assert((await rpc({method:'tools/list',params:{}})).result.tools.some(t=>t.name==='session_replies'));
  const list=await rpc({method:'events/list'});
  assert.equal(list.result.events[0].name,'session.reply');
});

let subId;
test('end to end: subscribe, runtime says done, reply syncs late, one signed webhook, feed and piggyback see it once',async()=>{
  const start=await tool('session_replies');assert.deepEqual(start.replies,[]);const from=start.cursor;
  const sub=await rpc({method:'events/subscribe',params:{name:'session.reply',arguments:{session_ids:['opencode:host:ses_fixture']},delivery:{mode:'webhook',url:'https://chatgpt-callback.test/h/1',secret},cursor:null}});
  assert(sub.result,JSON.stringify(sub));assert.match(sub.result.id,/^sub_/);subId=sub.result.id;
  assert.equal(hooks.length,1);assert.equal(hooks[0].body.type,'verification');assert(hooks[0].signed);
  const stored=(await db.query('SELECT * FROM av_event_subs WHERE id=$1',[subId])).rows[0];
  assert(!JSON.stringify(stored).includes(secret.slice(6)),'the signing secret is sealed at rest');
  const watch=await gateStorage.get('reply_watch:'+SOURCE);
  assert.equal(watch.ses_fixture.baseline,2,'the watch starts at the newest existing reply');
  // The turn runs, then the runtime says done before the assistant text has synced.
  assert.equal((await runtime('working',5,'u2')).status,200);
  assert.equal((await runtime('done',6,'u2')).status,200);
  assert.equal(hooks.length,1,'no event without a new assistant message');
  assert.equal((await gateStorage.get('reply_watch:'+SOURCE)).ses_fixture.pending_since!==null,true);
  await addMessage('u2','user',3,'Now check the walruses');await addMessage('a2','assistant',4,'The walruses are fine. Details below.');
  assert.equal((await runtime('done',6,'u2')).status,200);
  assert.equal(hooks.length,2);
  const event=hooks[1];
  assert(event.signed);assert.equal(event.headers['x-mcp-subscription-id'],subId);assert.equal(event.headers['webhook-id'],event.body.eventId);
  assert.deepEqual(event.body.data,{session_id:'ses_fixture',message_id:'a2',message_order:4,chars:37,title:'Synthetic penguin project'});
  assert.equal(JSON.stringify(event.body).includes('walruses'),false,'reply text is not in the payload');
  // Further done snapshots do nothing.
  await runtime('done',6,'u2');await runtime('done',6,'u2');assert.equal(hooks.length,2);
  assert.equal((await gateStorage.get('reply_watch:'+SOURCE)).ses_fixture.pending_since,null);
  // The same reply through the other two routes, each exactly once.
  const presence=await tool('mac_presence');
  assert.equal(presence.new_replies.count,1);assert.equal(presence.new_replies.replies[0].message_id,'a2');
  assert.equal((await tool('mac_presence')).new_replies,undefined,'announced once');
  const feed=await tool('session_replies',{cursor:from});
  assert.deepEqual(feed.replies.map(r=>r.message_id),['a2']);assert.equal(feed.more,false);
  assert.deepEqual((await tool('session_replies',{cursor:feed.cursor})).replies,[]);
  assert.equal((await tool('session_replies',{cursor:'c999999'})).error,'operation_failed');
});

test('a retry is scheduled by the gate and delivered by the cron trigger; the owner is never woken when idle',async()=>{
  hookStatus=()=>503;
  await addMessage('u3','user',5,'And the seals?');await addMessage('a3','assistant',6,'Seals checked.');
  await runtime('working',7,'u3');await runtime('done',8,'u3');
  assert.equal(hooks.at(-1).body.data.message_id,'a3');
  const due=(await db.query("SELECT * FROM av_event_deliveries WHERE state='pending'")).rows;
  assert.equal(due.length,1);assert.equal(Number(due[0].attempts),1);
  assert(await gateStorage.get('reply_delivery_due'),'the gate remembers when to retry');
  let opened=0;const idle=application({database:async()=>{opened++;throw new Error('must not open');}});
  const wait=[];await idle.scheduled({},{...env},{waitUntil:p=>wait.push(p)});await Promise.all(wait);
  assert.equal(opened,0,'nothing due yet: the database stays asleep');
  hookStatus=()=>200;const before=hooks.length;
  await db.query("UPDATE av_event_deliveries SET next_at=1 WHERE state='pending'");await gateStorage.put('reply_delivery_due',1);
  const pending=[];await app.scheduled({},env,{waitUntil:p=>pending.push(p)});await Promise.all(pending);
  assert.equal(hooks.length,before+1);assert.equal(hooks.at(-1).body.data.message_id,'a3');assert(hooks.at(-1).signed);
  assert.equal((await db.query("SELECT state FROM av_event_deliveries ORDER BY next_at DESC LIMIT 1")).rows[0].state,'delivered');
  assert.equal(await gateStorage.get('reply_delivery_due'),undefined);
});

test('naming sessions starts a live watch that keeps the Mac at the active cadence',async()=>{
  assert.equal((await tool('session_replies',{session_ids:['opencode:host:ses_fixture']})).watching[0],'ses_fixture');
  const watch=await gateStorage.get('reply_watch:'+SOURCE);
  assert(watch.ses_fixture.live_until>Date.now());
  const poll=await (await app.fetch(req('/v1/connector/poll',{method:'POST',headers:{authorization:'Bearer '+writerToken},body:'{}'}),env)).json();
  assert(poll.active_until>Date.now()+4*60_000,'a pending reply keeps the publication window open');
  await gateStorage.put('reply_watch:'+SOURCE,{ses_fixture:{...watch.ses_fixture,live_until:0}});
  const after=await (await app.fetch(req('/v1/connector/poll',{method:'POST',headers:{authorization:'Bearer '+writerToken},body:'{}'}),env)).json();
  assert.equal(after.active_until,(await gateStorage.get('active_until:'+SOURCE))??0,'without a live watch the window is only what the owner activity set');
  const pollWith=async pending_since=>{
    await gateStorage.put('reply_watch:'+SOURCE,{ses_fixture:{...watch.ses_fixture,live_until:0,pending_since}});
    return gate.inspect(await digest(writerToken));
  };
  assert((await pollWith(Date.now())).active_until>Date.now()+4*60_000,'a finished reply asks an idle Mac to sync');
  assert.equal((await pollWith(Date.now()-11*60_000)).active_until,after.active_until,'an expired wait does not');
  await gateStorage.put('reply_watch:'+SOURCE,{ses_fixture:{...watch.ses_fixture,live_until:0}});
});

test('revoking the OAuth grant cancels the subscription instead of delivering',async()=>{
  await db.query("UPDATE av_credentials SET revoked=true WHERE audience='read'");
  const before=hooks.length;
  await addMessage('u4','user',7,'More?');await addMessage('a4','assistant',8,'Walrus follow-up.');
  await tool;await runtime('working',9,'u4');await runtime('done',10,'u4');
  assert.equal(hooks.length,before,'no webhook after the grant is gone');
  assert.equal((await db.query('SELECT state,secret_enc FROM av_event_subs WHERE id=$1',[subId])).rows[0].state,'cancelled');
  assert.equal((await db.query('SELECT secret_enc FROM av_event_subs WHERE id=$1',[subId])).rows[0].secret_enc,null);
});

test('a failure while recording a reply never breaks the runtime upload',async()=>{
  const broken=application({database:async()=>{throw new Error('database unavailable');}});
  await gateStorage.put('reply_watch:'+SOURCE,{ses_fixture:{until:Date.now()+1e6,live_until:0,baseline:-1,mark:null,pending_since:null}});
  const res=await broken.fetch(req('/v1/connector/runtime',{method:'POST',headers:{authorization:'Bearer '+writerToken},body:JSON.stringify({available:true,partial:false,statuses:[{session_id:'ses_fixture',status:'done',completion:'unconfirmed',reason:null,updated_at:99,can_message:true,last_user_message_id:'u9',health:'idle'}]})}),env);
  assert.equal(res.status,200);
});

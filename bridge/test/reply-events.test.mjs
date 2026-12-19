import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import {randomBytes} from 'node:crypto';
import {ReplyEvents,LIMITS,EVENT_NAME,RPC_ERRORS,validateCallbackUrl,validateSecret,verifyWebhook,signWebhook,canonicalJson,eventId,privateAddress} from '../private/reply-events.mjs';

const secret='whsec_'+randomBytes(32).toString('base64'),key=validateSecret(secret);
const alice={owner_id:'alice@example.test',device_id:'mac',database_epoch:'e1'},bob={...alice,owner_id:'bob@example.test'};
const PUBLIC=async()=>['93.184.216.34'];
const reply=(n,order,text='Done. Tests pass.')=>({session_id:'ses_'+n,title:'Task '+n,message_id:'msg_'+n+'_'+order,message_order:order,role:'assistant',text});
const sub=(over={})=>({name:EVENT_NAME,arguments:{session_ids:['ses_a','ses_b']},delivery:{mode:'webhook',url:'https://callback.test/h/1',secret},cursor:null,...over});

// In-process stand-in for the ChatGPT callback endpoint: verifies every signature independently.
function host({status=200,verify=true}={}) {
  const calls=[];
  const fetch=async(url,init)=>{
    const body=init.body,headers=Object.fromEntries(Object.entries(init.headers).map(([k,v])=>[k.toLowerCase(),v]));
    assert.equal(init.redirect,'manual','redirects are never followed');
    const signed=verifyWebhook(key,headers,body,Number(headers['webhook-timestamp'])*1000);
    calls.push({url,headers,body:JSON.parse(body),signed});
    const parsed=JSON.parse(body);
    if(parsed.type==='verification')return verify?Response.json({challenge:parsed.challenge}):Response.json({challenge:'wrong'});
    return new Response(null,{status:typeof status==='function'?status(calls.length):status});
  };
  return {fetch,calls,events:()=>calls.filter(c=>!c.body.type)};
}
// A world with a movable clock and the newest assistant message per session, as the Worker's query would see it.
const make=(h,extra={})=>{
  let t=1_700_000_000_000;const clock={now:()=>t,tick:ms=>{t+=ms;}},latest=new Map(),watches=[];
  const broker=new ReplyEvents({fetch:h.fetch,resolve:PUBLIC,now:clock.now,latestAssistant:async(_,s)=>latest.get(s)??null,watch:async(p,sessions,o)=>{watches.push({p,sessions,o});},...extra});
  // The runtime watcher reports these sessions as done; the reply is whatever is synced.
  const snap=async(principal,...replies)=>{for(const r of replies)latest.set(r.session_id,r);return broker.observe(principal,replies.map(r=>({session_id:r.session_id,baseline:-1})));};
  return {clock,broker,latest,watches,snap};
};

test('events/list advertises one webhook event; subscribe verifies the callback and is idempotent',async()=>{
  const h=host(),{broker,watches}=make(h);
  const list=await broker.handle(alice,{id:1,method:'events/list'});
  assert.equal(list.result.events[0].name,EVENT_NAME);assert.deepEqual(list.result.events[0].delivery,['webhook']);
  const a=await broker.handle(alice,{id:2,method:'events/subscribe',params:sub()});
  assert.match(a.result.id,/^sub_/);assert.equal(a.result.cursor,null);
  assert.equal(h.calls.length,1);assert.equal(h.calls[0].body.type,'verification');assert(h.calls[0].signed);assert.match(h.calls[0].headers['webhook-id'],/^msg_verification_/);
  assert.deepEqual(watches[0].sessions.map(s=>s.session_id),['ses_a','ses_b'],'the runtime watcher is told what to look for');
  const b=await broker.handle(alice,{id:3,method:'events/subscribe',params:sub({arguments:{session_ids:['ses_b','opencode:host:ses_a','ses_a']}})});
  assert.equal(b.result.id,a.result.id,'key order, duplicates and the dashboard prefix do not create a second subscription');
  assert.equal(h.calls.length,1,'a refresh inside the cache window does not challenge again');
  const other=await broker.handle(bob,{id:4,method:'events/subscribe',params:sub()});
  assert.notEqual(other.result.id,a.result.id,'subscription identity includes the principal');
});

test('a redirecting callback is refused, not followed',async()=>{
  const seen=[];
  const {broker}=make({fetch:async(url,init)=>{seen.push(url);return new Response(null,{status:302,headers:{location:'https://169.254.169.254/latest'}});}});
  const r=await broker.handle(alice,{id:1,method:'events/subscribe',params:sub()});
  assert.equal(r.error.data.reason,'challenge_failed');assert.deepEqual(seen,['https://callback.test/h/1']);
});

test('callback verification failure returns -32015 and stores nothing',async()=>{
  const h=host({verify:false}),{broker}=make(h);
  const r=await broker.handle(alice,{id:1,method:'events/subscribe',params:sub()});
  assert.equal(r.error.code,RPC_ERRORS.callback);assert.equal(r.error.data.reason,'challenge_failed');
  assert.equal(broker.store.subs.size,0,'no subscription is stored');
});

test('subscribe rejects bad arguments, secrets, delivery modes and callback addresses',async()=>{
  const h=host(),{broker}=make(h);
  const code=async p=>(await broker.handle(alice,{id:1,method:'events/subscribe',params:p})).error?.data?.reason;
  assert.equal(await code(sub({name:'x'})),'unknown_event');
  assert.equal(await code(sub({arguments:{session_ids:[]}})),'invalid_session_ids');
  assert.equal(await code(sub({arguments:{session_ids:['a'],extra:1}})),'unknown_argument');
  assert.equal(await code(sub({arguments:{session_ids:Array.from({length:21},(_,i)=>'s'+i)}})),'invalid_session_ids');
  assert.equal(await code(sub({delivery:{mode:'stream'}})),'unsupported_delivery_mode');
  assert.equal(await code(sub({delivery:{mode:'webhook',url:'https://callback.test/x',secret:'whsec_AAAA'}})),'invalid_secret');
  for(const url of ['http://callback.test/x','https://127.0.0.1/x','https://10.1.2.3/x','https://[::1]/x','https://169.254.169.254/x','https://localhost/x','https://u:p@callback.test/x','https://callback.test/x#f','https://intranet/x','https://x.internal/x'])
    assert.equal(await code(sub({delivery:{mode:'webhook',url,secret}})),url.startsWith('https://u:')||url.startsWith('http:')||url.includes('#')?'invalid_callback_url':'private_address',url);
  await assert.rejects(()=>validateCallbackUrl('https://rebind.test/x',async()=>['10.0.0.5']),/private_address/);
  await assert.rejects(()=>validateCallbackUrl('https://down.test/x',async()=>{throw new Error('doh');}),/dns_failed/,'an unresolvable name fails closed');
  assert.equal(h.calls.length,0,'nothing was sent to a rejected destination');
  assert(privateAddress('100.64.0.1')&&privateAddress('::ffff:10.0.0.1')&&privateAddress('fd00::1')&&!privateAddress('93.184.216.34'));
});

test('a reply is logged and delivered once, signed, never replays history, and waits for the sync',async()=>{
  const h=host(),{broker,latest,snap}=make(h);
  latest.set('ses_a',reply('a',7));
  await broker.subscribe(alice,sub());
  // The runtime says done but the new assistant message is not synced yet: still pending, nothing logged.
  const early=await broker.observe(alice,[{session_id:'ses_a',baseline:7}]);
  assert.deepEqual([early.logged.length,early.pending],[0,['ses_a']]);
  // An older reply logged by some other watch is not delivered to a subscription that began after it.
  assert.equal((await snap(alice,reply('a',7))).logged.length,1);
  assert.equal((await broker.store.due(broker.now())).length,0);
  await snap(alice,reply('a',9,'Fixed the bug. Details inside.'));
  assert.deepEqual((await broker.deliverDue()).report.map(r=>r[1]),['delivered']);
  const [ev]=h.events();
  assert(ev.signed);assert.equal(ev.headers['webhook-id'],ev.body.eventId);assert.equal(ev.headers['x-mcp-subscription-id'],broker.store.subs.keys().next().value);
  assert.deepEqual(ev.body.data,{session_id:'ses_a',message_id:'msg_a_9',message_order:9,chars:30,title:'Task a'});
  assert.equal(ev.body.cursor,null);assert.equal('excerpt' in ev.body.data,false,'reply text is withheld by default');
  for(let i=0;i<3;i++)await snap(alice,reply('a',9));
  assert.equal((await broker.deliverDue()).report.length,0);assert.equal(h.events().length,1,'duplicate snapshots add nothing');
});

test('include_excerpt is opt in and bounded',async()=>{
  const h=host(),{broker,snap}=make(h);
  await broker.subscribe(alice,sub({arguments:{session_ids:['ses_a'],include_excerpt:true}}));
  await snap(alice,reply('a',1,'x'.repeat(1000)));
  await broker.deliverDue();
  assert.equal(h.events()[0].body.data.excerpt.length,LIMITS.excerpt);
});

test('retries keep one event id; failures back off, then suspend; 410 cancels; a revoked grant stops delivery',async()=>{
  let n=0;const h=host({status:()=>(++n<=2?503:200)}),{broker,clock,snap}=make(h);
  await broker.subscribe(alice,sub());
  await snap(alice,reply('a',1));
  const first=await broker.deliverDue();
  assert.equal(first.report[0][1],'retry');assert.equal(first.nextAt,clock.now()+LIMITS.retryMs[0]);
  assert.equal((await broker.deliverDue()).report.length,0,'not due before the backoff');
  clock.tick(LIMITS.retryMs[0]);assert.equal((await broker.deliverDue()).report[0][1],'retry');
  clock.tick(LIMITS.retryMs[1]);const last=await broker.deliverDue();assert.equal(last.report[0][1],'delivered');assert.equal(last.nextAt,null);
  const ids=new Set(h.events().map(e=>e.body.eventId));assert.equal(ids.size,1);
  assert(h.events().every(e=>e.signed&&e.headers['webhook-id']===[...ids][0]));
  const dead=host({status:500}),m=make(dead);await m.broker.subscribe(alice,sub());
  for(let i=0;i<3;i++){await m.snap(alice,reply('a',i+1));
    for(let r=0;r<=LIMITS.retryMs.length;r++){await m.broker.deliverDue();m.clock.tick(3600_001);}}
  assert.equal([...m.broker.store.subs.values()][0].state,'suspended');
  const gone=host({status:410}),g=make(gone);const s=await g.broker.subscribe(alice,sub());
  await g.snap(alice,reply('a',1));await g.broker.deliverDue();
  assert.equal(g.broker.store.getSub(s.id).state,'cancelled');assert.equal(g.broker.store.getSub(s.id).secret,null);
  const open=host(),r=make(open,{grantActive:async()=>false});const t=await r.broker.subscribe(alice,sub());
  await r.snap(alice,reply('a',1));assert.equal((await r.broker.deliverDue()).report[0][1],'revoked');
  assert.equal(open.events().length,0,'nothing is sent after the OAuth grant is gone');
  assert.equal(r.broker.store.getSub(t.id).state,'cancelled');
});

test('expiry, unsubscribe, refresh, subscription cap and tenant isolation',async()=>{
  const h=host(),{broker,clock,snap}=make(h);
  const a=await broker.subscribe(alice,sub()),b=await broker.subscribe(bob,sub());
  assert.notEqual(a.id,b.id);
  await snap(alice,reply('a',1));
  assert.equal(broker.store.due(clock.now()).length,1,"only alice's subscription matches alice's event");
  assert.equal(broker.store.due(clock.now())[0].sub,a.id);
  await broker.unsubscribe(bob,{id:a.id});assert.equal(broker.store.getSub(a.id).state,'active','another owner cannot cancel it');
  await broker.unsubscribe(alice,{id:a.id});await broker.deliverDue();assert.equal(h.events().length,0,'cancelled before delivery');
  const c=await broker.subscribe(alice,sub({arguments:{session_ids:['ses_c']}}));
  clock.tick(LIMITS.ttlMs-1000);await broker.subscribe(alice,sub({arguments:{session_ids:['ses_c']}}));
  clock.tick(2000);assert.equal(broker.store.activeSubs(alice.owner_id,clock.now()).length,1,'refresh extended the lease');
  clock.tick(LIMITS.ttlMs);assert.equal(broker.store.activeSubs(alice.owner_id,clock.now()).length,0,'an unrefreshed subscription stops delivering');
  assert.match(c.refreshBefore,/Z$/);
  for(let i=0;i<LIMITS.subscriptions;i++)await broker.subscribe(alice,sub({arguments:{session_ids:['ses_'+i]}}));
  const over=await broker.handle(alice,{id:9,method:'events/subscribe',params:sub({arguments:{session_ids:['ses_over']}})});
  assert.equal(over.error.code,RPC_ERRORS.limit);
});

test('multi-session feed: interleaved replies, each exactly once, resumable, owner scoped, announced once',async()=>{
  const h=host(),{broker,snap}=make(h);
  const first=await broker.feed(alice,{});assert.deepEqual(first.replies,[]);const cursor=first.cursor;
  await snap(alice,reply('a',1),reply('b',1));await snap(alice,reply('c',1));await snap(alice,reply('a',2));
  const seen=[];
  let page=await broker.feed(alice,{cursor,limit:2});seen.push(...page.replies);assert.equal(page.more,true);
  page=await broker.feed(alice,{cursor:page.cursor,limit:2});seen.push(...page.replies);assert.equal(page.more,false);
  assert.deepEqual(seen.map(r=>r.message_id),['msg_a_1','msg_b_1','msg_c_1','msg_a_2']);
  assert.deepEqual((await broker.feed(alice,{cursor:page.cursor})).replies,[],'nothing is returned twice');
  assert.deepEqual((await broker.feed(alice,{cursor,session_ids:['opencode:host:ses_b']})).replies.map(r=>r.session_id),['ses_b']);
  await assert.rejects(()=>broker.feed(alice,{cursor:'bogus'}),/invalid_cursor/);
  await assert.rejects(()=>broker.feed(alice,{cursor:'c999'}),/invalid_cursor/,'a cursor from the future is an error, not a reset');
  await assert.rejects(()=>broker.feed(bob,{cursor:page.cursor}),/invalid_cursor/,"alice's position is beyond bob's empty log");
  assert.deepEqual((await broker.feed(bob,{})).replies,[],"bob never sees alice's replies");
  const news=await broker.announce(alice);assert.equal(news.count,4);assert.equal(news.replies.length,LIMITS.announceMax>=4?4:LIMITS.announceMax);
  assert.equal(await broker.announce(alice),null,'announced once');
  await snap(alice,reply('d',1));await broker.markSeen(alice,(await broker.feed(alice,{cursor:page.cursor})).cursor);
  assert.equal(await broker.announce(alice),null,'a reply read through the feed is not announced again');
  assert.equal(await broker.announce(bob),null);
});

test('watchSessions records a baseline for each session at the newest reply',async()=>{
  const h=host(),{broker,latest,watches}=make(h);
  latest.set('ses_a',reply('a',12));
  assert.deepEqual(await broker.watchSessions(alice,['opencode:host:ses_a','ses_new']),[{session_id:'ses_a',baseline:12},{session_id:'ses_new',baseline:-1}]);
  assert.equal(watches[0].o.live,true);
});

test('real HTTP round trip: signed body bytes survive the wire and verify',async()=>{
  const got=[];
  const server=http.createServer((req,res)=>{let b='';req.on('data',c=>b+=c).on('end',()=>{
    got.push({headers:req.headers,body:b,ok:verifyWebhook(key,req.headers,b,Number(req.headers['webhook-timestamp'])*1000)});
    const j=JSON.parse(b);res.setHeader('content-type','application/json');res.end(JSON.stringify(j.type?{challenge:j.challenge}:{}));});});
  await new Promise(r=>server.listen(0,'127.0.0.1',r));const port=server.address().port;
  try{
    const {broker,snap}=make({fetch:(url,init)=>fetch(url.replace('https://callback.test','http://127.0.0.1:'+port),init)});
    await broker.subscribe(alice,sub());
    await snap(alice,reply('a',1,'héllo "quoted" \u2028 text'));
    assert.equal((await broker.deliverDue()).report[0][1],'delivered');
    assert.equal(got.length,2);assert(got.every(g=>g.ok),'signature covers the exact bytes received');
    assert.equal(got[1].headers['content-type'],'application/json');
  }finally{server.close();}
});

test('canonical JSON and event ids are stable',()=>{
  assert.equal(canonicalJson({b:1,a:[{d:1,c:2}]}),canonicalJson({a:[{c:2,d:1}],b:1}));
  assert.equal(eventId('o','s','m'),eventId('o','s','m'));assert.notEqual(eventId('o','s','m'),eventId('p','s','m'));
  assert.notEqual(signWebhook(key,'i','1','{}'),signWebhook(key,'i','2','{}'));
  assert.equal(verifyWebhook(key,{'webhook-id':'i','webhook-timestamp':'1','webhook-signature':signWebhook(key,'i','1','{}')},'{}',2000),true);
  assert.equal(verifyWebhook(key,{'webhook-id':'i','webhook-timestamp':'1','webhook-signature':signWebhook(key,'i','1','{}')},'{}',1_000_000),false,'replay window');
});

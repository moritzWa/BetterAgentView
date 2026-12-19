/** Operator-only live check of reply events against the deployed Worker and the installed Mac connector.
 * Real path: OpenCode V2 -> connector -> Worker -> Neon, and the Worker's signed webhook to a public
 * HTTPS tunnel. Uses a short-lived read credential and one disposable session; everything is removed.
 * Costs one tiny model turn. Usage: node test/e2e/reply-events-live.mjs <cloudflared-binary>
 */
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {randomBytes,randomUUID} from 'node:crypto';
import {readFile,mkdir} from 'node:fs/promises';
import http from 'node:http';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {openDatabase} from '../../private/database.mjs';
import {digest} from '../../sync/projection.mjs';
import {nativeConnection} from '../../release/gate.mjs';
import {validateSecret,verifyWebhook} from '../../private/reply-events.mjs';

const cloudflared=process.argv[2];
const owner='wallawitsch@gmail.com',project='frosty-pond-48075355',sleep=ms=>new Promise(r=>setTimeout(r,ms));
const state=join(process.env.XDG_STATE_HOME??join(homedir(),'.local/state'),'agentview');
const config=JSON.parse(await readFile(join(state,'bridge/config.json'),'utf8'));
const {base,authorization}=nativeConnection(JSON.parse(await readFile(join(state,'opencode/server.json'),'utf8')));
const reader=randomBytes(32).toString('base64url'),secret='whsec_'+randomBytes(32).toString('base64'),key=validateSecret(secret);
const title='Reply events e2e '+randomUUID(),marker='PONG'+randomBytes(3).toString('hex').toUpperCase();
const log=(...a)=>console.log(new Date().toISOString().slice(11,19),...a);
const native=async(method,path,body)=>{const r=await fetch(base+path,{method,headers:{authorization,'Content-Type':'application/json'},...(body?{body:JSON.stringify(body)}:{}),signal:AbortSignal.timeout(30_000)});if(!r.ok)throw new Error('native '+r.status+' '+path);return r.status===204?null:(await r.json()).data;};
let rpcId=0;
const rpc=async(method,params)=>{const r=await fetch(config.endpoint+'/mcp',{method:'POST',headers:{authorization:'Bearer '+reader,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:++rpcId,method,params}),signal:AbortSignal.timeout(40_000)});assert.equal(r.status,200,method+' HTTP '+r.status);return r.json();};
const tool=async(name,args={})=>{const r=await rpc('tools/call',{name,arguments:args});if(r.result?.isError)throw new Error(name+': '+r.result.content[0].text);return JSON.parse(r.result.content[0].text);};

const deliveries=[];
const receiver=http.createServer((req,res)=>{let b='';req.on('data',c=>b+=c).on('end',()=>{
  const ts=Number(req.headers['webhook-timestamp'])*1000,ok=verifyWebhook(key,req.headers,b,ts),j=JSON.parse(b);
  deliveries.push({at:Date.now(),ok,verification:Boolean(j.type),body:j,headers:req.headers});
  res.setHeader('content-type','application/json');res.end(JSON.stringify(j.type?{challenge:j.challenge}:{}));});});
await new Promise(r=>receiver.listen(0,'127.0.0.1',r));
const tunnel=spawn(cloudflared,['tunnel','--no-autoupdate','--url','http://127.0.0.1:'+receiver.address().port],{stdio:['ignore','ignore','pipe']});
const publicUrl=await new Promise((resolve,reject)=>{let buf='';const t=setTimeout(()=>reject(new Error('tunnel did not start')),45_000);
  tunnel.stderr.on('data',c=>{buf+=c;const m=buf.match(/https:\/\/[a-z0-9-]+\.trycloudflare\.com/);if(m){clearTimeout(t);resolve(m[0]);}});});
log('tunnel',publicUrl);
// A quick tunnel prints its URL before the name resolves everywhere. Wait until a request reaches the receiver.
for(let i=0;;i++){
  const ok=await fetch(publicUrl+'/ready',{method:'POST',body:'{"type":"ready"}',signal:AbortSignal.timeout(5000)}).then(r=>r.ok,()=>false);
  if(ok)break;if(i>40)throw new Error('tunnel never became reachable');await sleep(2000);
}
deliveries.length=0;log('tunnel reachable');

const neon=execFileSync('neonctl',['connection-string','--project-id',project,'--role-name','neondb_owner','--pooled'],{encoding:'utf8'}).trim();
const db=await openDatabase(neon),hash=await digest(reader);
let sessionId=null,subscription=null;
const result={};
try {
  await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[hash,owner,config.device_id,config.database_epoch,'read',Date.now()+30*60_000,'history:read messages:send']);
  const cwd=join(state,'bridge/gate-fixture');await mkdir(cwd,{recursive:true,mode:0o700});
  sessionId=(await native('POST','/api/session',{title,location:{directory:cwd}})).id;
  log('disposable session',sessionId);

  const init=await rpc('initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'reply-events-e2e',version:'1'}});
  result.initialize={events:init.result.capabilities.events,instructionsMentionReplies:/new_replies/.test(init.result.instructions)};
  assert.deepEqual(init.result.capabilities.events,{},'events capability advertised');
  assert((await rpc('tools/list',{})).result.tools.some(t=>t.name==='session_replies'),'session_replies listed');

  // The connector must sync the new session before the Worker can see it.
  for(let i=0;i<40;i++){const l=await tool('list_sessions',{query:title,view:'all',limit:5});if(JSON.stringify(l).includes(sessionId))break;await sleep(3000);if(i===39)throw new Error('session never synced');}
  log('session synced');

  const start=await tool('session_replies');result.startCursor=start.cursor;
  const watch=await tool('session_replies',{session_ids:[sessionId]});assert.deepEqual(watch.watching,[sessionId]);
  const sub=await rpc('events/subscribe',{name:'session.reply',arguments:{session_ids:[sessionId]},delivery:{mode:'webhook',url:publicUrl+'/hook',secret},cursor:null});
  assert(sub.result,'subscribe: '+JSON.stringify(sub));subscription=sub.result;
  const verification=deliveries.find(d=>d.verification);assert(verification?.ok,'callback challenge was signed and echoed');
  log('subscribed',subscription.id,'verification signed',verification.ok);

  const sent=Date.now();
  const send=await tool('send_session_message',{operation_id:'e2e_'+randomBytes(8).toString('hex'),session_id:sessionId,text:'Reply with exactly this single token and nothing else: '+marker});
  assert.equal(send.enqueued,true);log('sent',marker);

  // The first tool call after the reply carries it once; the webhook should already be on its way.
  let news=null;
  for(let i=0;i<90&&!news;i++){await sleep(2000);const p=await tool('mac_presence');if(p.new_replies){news=p.new_replies;result.piggybackAfterMs=Date.now()-sent;}}
  assert(news,'new_replies never appeared');assert.equal(news.replies[0].session_id,sessionId);
  log('new_replies after',result.piggybackAfterMs,'ms');
  assert.equal((await tool('mac_presence')).new_replies,undefined,'announced once');

  const event=deliveries.find(d=>!d.verification);
  assert(event,'webhook delivered');assert(event.ok,'webhook signature verifies');
  result.webhookAfterMs=event.at-sent;
  assert.equal(event.body.data.session_id,sessionId);assert(!JSON.stringify(event.body).includes(marker),'payload carries no reply text');
  assert.equal(event.headers['x-mcp-subscription-id'],subscription.id);
  log('webhook after',result.webhookAfterMs,'ms, signed');

  const feed=await tool('session_replies',{cursor:start.cursor});
  assert.equal(feed.replies.length,1);assert.equal(feed.replies[0].message_id,news.replies[0].message_id);
  const text=await tool('read_session',{session_id:sessionId,after:Math.max(0,feed.replies[0].message_order-1),limit:5});
  assert(JSON.stringify(text).includes(marker),'the reply the event names is the model reply');
  assert.equal(deliveries.filter(d=>!d.verification).length,1,'exactly one webhook');
  result.passed=true;
} catch(error){result.error=String(error?.stack??error).split('\n').slice(0,4).join(' | ');process.exitCode=1;}
finally {
  const tidy=async(label,fn)=>{try{await fn();}catch(e){console.error('cleanup',label,String(e.message??e));process.exitCode=1;}};
  if(subscription)await tidy('subscription',()=>db.query('DELETE FROM av_event_subs WHERE id=$1',[subscription.id]));
  await tidy('events',()=>db.query("DELETE FROM av_reply_events WHERE owner_id=$1 AND session_id=$2",[owner,sessionId??'none']));
  await tidy('deliveries',()=>db.query("DELETE FROM av_event_deliveries WHERE sub_id=$1",[subscription?.id??'none']));
  if(sessionId)await tidy('session',()=>native('DELETE','/api/session/'+sessionId));
  await tidy('credential',()=>db.query('DELETE FROM av_credentials WHERE token_hash=$1',[hash]));
  await tidy('database',()=>db.close());
  tunnel.kill();receiver.close();
  console.log(JSON.stringify(result,null,1));
}

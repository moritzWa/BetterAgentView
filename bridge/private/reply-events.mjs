// Reply events: one durable per-owner log of "an agent session finished a reply",
// served three ways: MCP Events webhooks (ChatGPT Work and dots), a cursor feed
// tool, and a bounded long-poll tool. Prototype: the store is an interface with an
// in-memory implementation; production maps it to Neon tables and a DO alarm.
import {createHash,createHmac,randomBytes,timingSafeEqual} from 'node:crypto';
import {isIP} from 'node:net';

export const EVENT_NAME='session.reply';
export const LIMITS={sessions:20,ttlMs:24*3600_000,excerpt:280,webhookBytes:256*1024,retryMs:[5_000,30_000,120_000,600_000,3600_000],logKeep:5000,feedMax:50};
export const RPC_ERRORS={invalidParams:-32602,unauthorized:-32001,callback:-32015};

export class EventsError extends Error { constructor(code,message,data){super(message);this.code=code;this.data=data;} }
const fail=(reason,code=RPC_ERRORS.invalidParams)=>{throw new EventsError(code,reason,{reason});};

export function canonicalJson(v) {
  if(Array.isArray(v))return '['+v.map(canonicalJson).join(',')+']';
  if(v&&typeof v==='object')return '{'+Object.keys(v).sort().map(k=>JSON.stringify(k)+':'+canonicalJson(v[k])).join(',')+'}';
  return JSON.stringify(v);
}
const sha=s=>createHash('sha256').update(s).digest('hex');
export const subscriptionId=(owner,url,name,args)=>'sub_'+sha(canonicalJson([owner,url,name,args])).slice(0,32);
// Same assistant message, same event id, on every retry, replay and duplicate snapshot.
export const eventId=(owner,session,message)=>'evt_'+sha(canonicalJson([owner,session,message])).slice(0,32);

export function eventDefinition() {
  return {name:EVENT_NAME,description:'A watched agent session finished a reply. Fires once per completed assistant turn, never while it streams. Read the reply with read_message.',delivery:['webhook'],
    inputSchema:{type:'object',properties:{session_ids:{type:'array',items:{type:'string'},minItems:1,maxItems:LIMITS.sessions,uniqueItems:true,description:'Exact session IDs to watch.'},include_excerpt:{type:'boolean',description:'Also include the first 280 characters of the reply. Off by default: reply text is untrusted.'}},required:['session_ids'],additionalProperties:false},
    payloadSchema:{type:'object',properties:{session_id:{type:'string'},title:{type:'string'},message_id:{type:'string'},message_order:{type:'integer'},chars:{type:'integer'},excerpt:{type:'string'}},required:['session_id','message_id','message_order'],additionalProperties:false}};
}

export function normalizeArguments(args) {
  if(!args||typeof args!=='object'||Array.isArray(args))fail('invalid_arguments');
  const extra=Object.keys(args).filter(k=>!['session_ids','include_excerpt'].includes(k));
  if(extra.length)fail('unknown_argument');
  const ids=args.session_ids;
  if(!Array.isArray(ids)||!ids.length||ids.length>LIMITS.sessions||ids.some(i=>typeof i!=='string'||!/^[\w.:-]{1,128}$/.test(i)))fail('invalid_session_ids');
  if(args.include_excerpt!==undefined&&typeof args.include_excerpt!=='boolean')fail('invalid_include_excerpt');
  return {session_ids:[...new Set(ids)].sort(),include_excerpt:args.include_excerpt===true};
}

export function validateSecret(secret) {
  if(typeof secret!=='string'||!secret.startsWith('whsec_'))fail('invalid_secret');
  const raw=secret.slice(6);
  if(!/^[A-Za-z0-9+/]+={0,2}$/.test(raw))fail('invalid_secret');
  const key=Buffer.from(raw,'base64');
  if(key.length<24||key.length>64)fail('invalid_secret');
  return key;
}

// Literal-address and name screening. The DNS answer is checked again at connect time by the transport.
export function privateAddress(ip) {
  const v=isIP(ip);
  if(v===4){const [a,b]=ip.split('.').map(Number);return a===0||a===10||a===127||a>=224||(a===100&&b>=64&&b<=127)||(a===169&&b===254)||(a===172&&b>=16&&b<=31)||(a===192&&b===168)||(a===192&&b===0)||(a===198&&(b===18||b===19));}
  if(v===6){const x=ip.toLowerCase();if(x.startsWith('::ffff:'))return privateAddress(x.slice(7));return x==='::'||x==='::1'||/^f[cd]/.test(x)||/^fe[89ab]/.test(x)||x.startsWith('ff');}
  return true;
}
export async function validateCallbackUrl(raw,resolve=async()=>[]) {
  let u;try{u=new URL(raw);}catch{fail('invalid_callback_url',RPC_ERRORS.callback);}
  if(u.protocol!=='https:'||u.username||u.password||u.hash)fail('invalid_callback_url',RPC_ERRORS.callback);
  const host=u.hostname.replace(/^\[|\]$/g,'');
  if(isIP(host)){if(privateAddress(host))fail('private_address',RPC_ERRORS.callback);return u;}
  if(host==='localhost'||/\.(local|internal|localhost|lan|home)$/.test(host)||!host.includes('.'))fail('private_address',RPC_ERRORS.callback);
  for(const ip of await resolve(host))if(privateAddress(ip))fail('private_address',RPC_ERRORS.callback);
  return u;
}

// Standard Webhooks: HMAC-SHA256 over "id.timestamp.body", "v1," prefix.
export function signWebhook(key,id,timestamp,body) {
  return 'v1,'+createHmac('sha256',key).update(id+'.'+timestamp+'.'+body).digest('base64');
}
export function verifyWebhook(key,headers,body,now=Date.now(),toleranceS=300) {
  const id=headers['webhook-id'],ts=headers['webhook-timestamp'],sigs=String(headers['webhook-signature']??'').split(' ');
  if(!id||!/^\d+$/.test(ts??'')||Math.abs(now/1000-Number(ts))>toleranceS)return false;
  const want=Buffer.from(signWebhook(key,id,ts,body));
  return sigs.some(s=>{const got=Buffer.from(s);return got.length===want.length&&timingSafeEqual(got,want);});
}

export class MemoryEventStore {
  constructor(){this.subs=new Map();this.log=[];this.byEvent=new Map();this.deliveries=new Map();this.last=new Map();this.waiters=new Set();this.seq=0;}
  getSub(id){return this.subs.get(id)??null;}
  putSub(sub){this.subs.set(sub.id,sub);}
  activeSubs(owner,now){return [...this.subs.values()].filter(s=>s.owner===owner&&s.state==='active'&&s.expires_at>now);}
  lastOrder(owner,session){return this.last.get(owner+'|'+session)??null;}
  // Idempotent on event_id; returns the entry and whether it was new.
  append(entry){
    const found=this.byEvent.get(entry.event_id);if(found)return {entry:found,created:false};
    const row={...entry,seq:++this.seq};this.log.push(row);this.byEvent.set(row.event_id,row);
    this.last.set(row.owner+'|'+row.session_id,Math.max(row.message_order,this.last.get(row.owner+'|'+row.session_id)??-1));
    if(this.log.length>LIMITS.logKeep)this.byEvent.delete(this.log.shift().event_id);
    for(const wake of this.waiters)wake();
    return {entry:row,created:true};
  }
  since(owner,seq,sessions,limit){return this.log.filter(e=>e.owner===owner&&e.seq>seq&&(!sessions||sessions.includes(e.session_id))).slice(0,limit);}
  head(owner){return this.log.reduce((m,e)=>e.owner===owner?Math.max(m,e.seq):m,0);}
  enqueue(subId,eventId,now){const k=subId+'|'+eventId;if(this.deliveries.has(k))return false;this.deliveries.set(k,{sub:subId,event:eventId,state:'pending',attempts:0,next_at:now});return true;}
  due(now){return [...this.deliveries.values()].filter(d=>d.state==='pending'&&d.next_at<=now);}
  update(d){this.deliveries.set(d.sub+'|'+d.event,d);}
  wait(ms){return new Promise(res=>{const done=()=>{clearTimeout(t);this.waiters.delete(done);res();};const t=setTimeout(done,ms);this.waiters.add(done);});}
}

export class ReplyEvents {
  constructor({store=new MemoryEventStore(),now=Date.now,fetch=globalThis.fetch,resolve,latestOrder=async()=>null,newId=()=>randomBytes(16).toString('hex'),cursorSecret=randomBytes(16).toString('hex')}={}) {
    Object.assign(this,{store,now,fetch,resolve,latestOrder,newId,cursorSecret});
  }
  list(){return {events:[eventDefinition()]};}

  async subscribe(principal,params) {
    if(!params||params.name!==EVENT_NAME)fail('unknown_event');
    const args=normalizeArguments(params.arguments),d=params.delivery;
    if(d?.mode!=='webhook')fail('unsupported_delivery_mode');
    const url=(await validateCallbackUrl(d.url,this.resolve)).toString(),key=validateSecret(d.secret);
    const id=subscriptionId(principal.owner_id,url,EVENT_NAME,args),now=this.now(),old=this.store.getSub(id);
    const sub=old?{...old,secret:d.secret,expires_at:now+LIMITS.ttlMs,state:'active',failures:0}:{id,owner:principal.owner_id,url,secret:d.secret,args,baseline:{},created_at:now,expires_at:now+LIMITS.ttlMs,state:'active',failures:0,verified_at:0};
    // New sessions start from "now": subscribing never replays history. Refresh keeps old baselines.
    for(const s of args.session_ids)if(!(s in sub.baseline))sub.baseline[s]=(await this.latestOrder(principal,s))??this.store.lastOrder(principal.owner_id,s)??-1;
    if(!old||now-old.verified_at>5*60_000){
      const challenge=randomBytes(24).toString('base64url'),body=JSON.stringify({type:'verification',challenge});
      const res=await this.#post(sub,'msg_verification_'+this.newId(),body,key).catch(()=>null);
      const echoed=res?.ok?await res.json().catch(()=>null):null;
      const a=Buffer.from(String(echoed?.challenge??'')),b=Buffer.from(challenge);
      if(!res||!res.ok||a.length!==b.length||!timingSafeEqual(a,b))fail(res?'challenge_failed':'timeout',RPC_ERRORS.callback);
      sub.verified_at=now;
    }
    this.store.putSub(sub);
    return {id,refreshBefore:new Date(sub.expires_at).toISOString(),cursor:null,truncated:false};
  }
  unsubscribe(principal,params) {
    const sub=this.store.getSub(params?.id);
    if(sub&&sub.owner===principal.owner_id)this.store.putSub({...sub,state:'cancelled',secret:null});
    return {};
  }

  // Called with the runtime snapshot and the newest synced assistant message per session.
  // A reply event needs status done AND a newer assistant message than the last one logged.
  async observe(principal,statuses,latest) {
    const out=[];
    for(const st of statuses){
      const m=latest.get(st.session_id);
      if(!m||st.status!=='done'||m.role!=='assistant')continue;
      const prior=this.store.lastOrder(principal.owner_id,st.session_id);
      if(prior!==null&&m.message_order<=prior)continue;
      const {entry,created}=this.store.append({owner:principal.owner_id,event_id:eventId(principal.owner_id,st.session_id,m.message_id),session_id:st.session_id,title:m.title??'',message_id:m.message_id,message_order:m.message_order,chars:m.text.length,excerpt:m.text.replace(/\s+/g,' ').slice(0,LIMITS.excerpt),at:this.now()});
      if(!created)continue;
      out.push(entry);
      for(const sub of this.store.activeSubs(principal.owner_id,this.now()))
        if(sub.args.session_ids.includes(entry.session_id)&&entry.message_order>sub.baseline[entry.session_id])this.store.enqueue(sub.id,entry.event_id,this.now());
    }
    return out;
  }

  async deliverDue() {
    const report=[];
    for(const d of this.store.due(this.now())){
      const sub=this.store.getSub(d.sub),entry=this.store.byEvent.get(d.event);
      if(!sub||sub.state!=='active'||sub.expires_at<=this.now()||!entry){this.store.update({...d,state:'dropped'});continue;}
      const data={session_id:entry.session_id,message_id:entry.message_id,message_order:entry.message_order,chars:entry.chars,...(entry.title?{title:entry.title}:{}),...(sub.args.include_excerpt?{excerpt:entry.excerpt}:{})};
      const body=JSON.stringify({eventId:entry.event_id,name:EVENT_NAME,timestamp:new Date(entry.at).toISOString(),data,cursor:null});
      if(Buffer.byteLength(body)>LIMITS.webhookBytes){this.store.update({...d,state:'dropped'});continue;}
      let status=0;
      try{status=(await this.#post(sub,entry.event_id,body,validateSecret(sub.secret))).status;}catch{}
      if(status>=200&&status<300){this.store.update({...d,state:'delivered',attempts:d.attempts+1,delivered_at:this.now()});report.push([entry.event_id,'delivered']);continue;}
      if(status===410){this.store.putSub({...sub,state:'cancelled',secret:null});this.store.update({...d,state:'dropped'});report.push([entry.event_id,'gone']);continue;}
      const attempts=d.attempts+1;
      if(attempts>LIMITS.retryMs.length){this.store.update({...d,attempts,state:'dead'});this.store.putSub({...sub,failures:sub.failures+1,state:sub.failures+1>=3?'suspended':'active'});report.push([entry.event_id,'dead']);}
      else{this.store.update({...d,attempts,next_at:this.now()+LIMITS.retryMs[attempts-1]});report.push([entry.event_id,'retry']);}
    }
    return report;
  }
  #post(sub,id,body,key) {
    const ts=String(Math.floor(this.now()/1000));
    return this.fetch(sub.url,{method:'POST',redirect:'error',signal:AbortSignal.timeout(10_000),headers:{'content-type':'application/json','webhook-id':id,'webhook-timestamp':ts,'webhook-signature':signWebhook(key,id,ts,body),'x-mcp-subscription-id':sub.id},body});
  }

  // Cursor feed for clients that cannot receive pushes (ChatGPT Voice). Cursors are
  // opaque and bound to the owner. A stale or foreign cursor is an error, never a reset.
  feed(principal,{cursor=null,session_ids,limit=LIMITS.feedMax}={}) {
    const head=this.store.head(principal.owner_id);
    let seq=0;
    if(cursor!==null){const m=/^c(\d+)\.([0-9a-f]{8})$/.exec(cursor);if(!m||m[2]!==this.#mac(principal,m[1]))fail('invalid_cursor');seq=Number(m[1]);if(seq>head)fail('invalid_cursor');}
    else seq=head;
    const rows=this.store.since(principal.owner_id,seq,session_ids,Math.min(limit,LIMITS.feedMax));
    const next=rows.length?rows[rows.length-1].seq:(session_ids?seq:head);
    return {replies:rows.map(({event_id,session_id,title,message_id,message_order,chars,at})=>({event_id,session_id,title,message_id,message_order,chars,at})),cursor:'c'+next+'.'+this.#mac(principal,next),more:rows.length===Math.min(limit,LIMITS.feedMax)&&this.store.since(principal.owner_id,next,session_ids,1).length>0};
  }
  #mac(principal,seq){return sha('cursor|'+principal.owner_id+'|'+seq+'|'+this.cursorSecret).slice(0,8);}
  // Bounded long-poll: returns as soon as a watched session replies, else empty at the deadline.
  async waitForReplies(principal,{cursor,session_ids,timeoutMs=20_000}) {
    const deadline=this.now()+Math.min(timeoutMs,25_000);
    for(;;){
      const r=this.feed(principal,{cursor,session_ids});
      if(r.replies.length||this.now()>=deadline)return r;
      await this.store.wait(deadline-this.now());
    }
  }

  // JSON-RPC surface for the events/* methods, same endpoint as tools.
  async handle(principal,msg) {
    const ok=result=>({jsonrpc:'2.0',id:msg.id,result}),err=e=>({jsonrpc:'2.0',id:msg.id,error:{code:e.code??-32603,message:e.message,data:e.data}});
    try{
      if(msg.method==='events/list')return ok(this.list());
      if(msg.method==='events/subscribe')return ok(await this.subscribe(principal,msg.params));
      if(msg.method==='events/unsubscribe')return ok(this.unsubscribe(principal,msg.params));
    }catch(e){if(e instanceof EventsError)return err(e);throw e;}
    return {jsonrpc:'2.0',id:msg.id,error:{code:-32601,message:'method_not_found'}};
  }
}

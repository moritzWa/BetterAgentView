// Reply events: one durable per-owner log of "an agent session finished a reply",
// served as MCP Events webhooks (ChatGPT Work chats and dots), a cursor feed tool, and a
// piggyback list on ordinary tool results. The store is async and injected: a Postgres
// store in the Worker (reply-store.mjs), the in-memory one here for tests.
import {createHash,createHmac,randomBytes,timingSafeEqual} from 'node:crypto';
import {isIP} from 'node:net';

export const EVENT_NAME='session.reply';
export const LIMITS={sessions:20,subscriptions:10,ttlMs:24*3600_000,excerpt:280,webhookBytes:256*1024,retryMs:[5_000,30_000,120_000,600_000,3600_000],logKeep:5000,feedMax:50,announceMax:5,announceAgeMs:24*3600_000,suspendAfter:3,verifyCacheMs:5*60_000};
export const RPC_ERRORS={invalidParams:-32602,callback:-32015,limit:-32016};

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
export const rawSessionId=id=>id.replace(/^opencode:host:/,'');

export function eventDefinition() {
  return {name:EVENT_NAME,description:'A watched agent session finished a reply. Fires once per completed assistant turn, never while it streams. Read the reply with read_message or read_session.',delivery:['webhook'],
    inputSchema:{type:'object',properties:{session_ids:{type:'array',items:{type:'string'},minItems:1,maxItems:LIMITS.sessions,uniqueItems:true,description:'Exact session IDs to watch.'},include_excerpt:{type:'boolean',description:'Also include the first 280 characters of the reply. Off by default: reply text is untrusted.'}},required:['session_ids'],additionalProperties:false},
    payloadSchema:{type:'object',properties:{session_id:{type:'string'},title:{type:'string'},message_id:{type:'string'},message_order:{type:'integer'},chars:{type:'integer'},excerpt:{type:'string'}},required:['session_id','message_id','message_order'],additionalProperties:false}};
}

export function normalizeArguments(args) {
  if(!args||typeof args!=='object'||Array.isArray(args))fail('invalid_arguments');
  const extra=Object.keys(args).filter(k=>!['session_ids','include_excerpt'].includes(k));
  if(extra.length)fail('unknown_argument');
  const ids=args.session_ids;
  if(!Array.isArray(ids)||!ids.length||ids.length>LIMITS.sessions||ids.some(i=>typeof i!=='string'||!/^[\w.:-]{1,200}$/.test(i)))fail('invalid_session_ids');
  if(args.include_excerpt!==undefined&&typeof args.include_excerpt!=='boolean')fail('invalid_include_excerpt');
  return {session_ids:[...new Set(ids.map(rawSessionId))].sort(),include_excerpt:args.include_excerpt===true};
}

export function validateSecret(secret) {
  if(typeof secret!=='string'||!secret.startsWith('whsec_'))fail('invalid_secret');
  const raw=secret.slice(6);
  if(!/^[A-Za-z0-9+/]+={0,2}$/.test(raw))fail('invalid_secret');
  const key=Buffer.from(raw,'base64');
  if(key.length<24||key.length>64)fail('invalid_secret');
  return key;
}

// Literal-address and name screening. The DNS answers are checked again through resolve().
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
  let addresses;
  try{addresses=await resolve(host);}catch{fail('dns_failed',RPC_ERRORS.callback);}
  for(const ip of addresses)if(privateAddress(ip))fail('private_address',RPC_ERRORS.callback);
  return u;
}

// DNS-over-HTTPS lookup for the callback host, so a name that points at a private address is refused.
export async function dohResolve(host,fetchImpl=globalThis.fetch) {
  const out=[];
  for(const [type,code] of [['A',1],['AAAA',28]]) {
    const r=await fetchImpl('https://cloudflare-dns.com/dns-query?name='+encodeURIComponent(host)+'&type='+type,{headers:{accept:'application/dns-json'},signal:AbortSignal.timeout(2500)});
    if(!r.ok)throw new Error('dns_failed');
    for(const a of (await r.json()).Answer??[])if(a.type===code)out.push(a.data);
  }
  return out;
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

// Every method may return a value or a promise, so the Postgres store is a drop-in.
export class MemoryEventStore {
  constructor(){this.subs=new Map();this.log=[];this.byEvent=new Map();this.deliveries=new Map();this.last=new Map();this.announced=new Map();this.seq=0;}
  getSub(id){return this.subs.get(id)??null;}
  putSub(sub){this.subs.set(sub.id,sub);}
  activeSubs(owner,now){return [...this.subs.values()].filter(s=>s.owner===owner&&s.state==='active'&&s.expires_at>now);}
  lastOrder(owner,session){return this.last.get(owner+'|'+session)??null;}
  getEvent(eventId){return this.byEvent.get(eventId)??null;}
  // Idempotent on event_id; returns the entry and whether it was new.
  append(entry){
    const found=this.byEvent.get(entry.event_id);if(found)return {entry:found,created:false};
    const row={...entry,seq:++this.seq};this.log.push(row);this.byEvent.set(row.event_id,row);
    const k=row.owner+'|'+row.session_id;this.last.set(k,Math.max(row.message_order,this.last.get(k)??-1));
    if(this.log.length>LIMITS.logKeep)this.byEvent.delete(this.log.shift().event_id);
    return {entry:row,created:true};
  }
  since(owner,seq,sessions,limit){return this.log.filter(e=>e.owner===owner&&e.seq>seq&&(!sessions||sessions.includes(e.session_id))).slice(0,limit);}
  head(owner){return this.log.reduce((m,e)=>e.owner===owner?Math.max(m,e.seq):m,0);}
  // Entries after the owner's announce marker, then advances it. At most once per entry.
  announce(owner,minAt,limit){
    const from=this.announced.get(owner)??0,rows=this.log.filter(e=>e.owner===owner&&e.seq>from&&e.at>=minAt);
    const shown=rows.slice(0,limit);
    if(rows.length)this.announced.set(owner,rows[rows.length-1].seq);
    return {rows:shown,total:rows.length};
  }
  markAnnounced(owner,seq){this.announced.set(owner,Math.max(this.announced.get(owner)??0,seq));}
  enqueue(subId,eventId,now){const k=subId+'|'+eventId;if(this.deliveries.has(k))return false;this.deliveries.set(k,{sub:subId,event:eventId,state:'pending',attempts:0,next_at:now});return true;}
  due(now){return [...this.deliveries.values()].filter(d=>d.state==='pending'&&d.next_at<=now);}
  nextDue(){const t=[...this.deliveries.values()].filter(d=>d.state==='pending').map(d=>d.next_at);return t.length?Math.min(...t):null;}
  update(d){this.deliveries.set(d.sub+'|'+d.event,d);}
}

export class ReplyEvents {
  /** latestAssistant(principal, sessionId) -> {message_id,message_order,title,text}|null
   *  grantActive(sub) -> boolean, false cancels the subscription instead of delivering
   *  watch(principal, [{session_id,baseline}], {live}) tells the runtime watcher what to look for */
  constructor({store=new MemoryEventStore(),now=Date.now,fetch=globalThis.fetch,resolve,latestAssistant=async()=>null,grantActive=async()=>true,watch=async()=>{},newId=()=>randomBytes(16).toString('hex')}={}) {
    Object.assign(this,{store,now,fetch,resolve,latestAssistant,grantActive,watch,newId});
  }
  list(){return {events:[eventDefinition()]};}

  async baselines(principal,ids) {
    const out=[];
    for(const id of ids){const latest=await this.latestAssistant(principal,id);out.push({session_id:id,baseline:Math.max(latest?.message_order??-1,(await this.store.lastOrder(principal.owner_id,id))??-1)});}
    return out;
  }
  // Start recording replies for these sessions (a message was just sent, or the owner asked).
  async watchSessions(principal,ids,{live=true}={}) {
    const clean=[...new Set(ids.map(rawSessionId))].slice(0,LIMITS.sessions);
    if(!clean.length)return [];
    const baselines=await this.baselines(principal,clean);
    await this.watch(principal,baselines,{live});
    return baselines;
  }

  async subscribe(principal,params) {
    if(!params||params.name!==EVENT_NAME)fail('unknown_event');
    const args=normalizeArguments(params.arguments),d=params.delivery;
    if(d?.mode!=='webhook')fail('unsupported_delivery_mode');
    const url=(await validateCallbackUrl(d.url,this.resolve)).toString(),key=validateSecret(d.secret);
    const id=subscriptionId(principal.owner_id,url,EVENT_NAME,args),now=this.now(),old=await this.store.getSub(id);
    if(!old&&(await this.store.activeSubs(principal.owner_id,now)).length>=LIMITS.subscriptions)fail('too_many_subscriptions',RPC_ERRORS.limit);
    const sub=old?{...old,secret:d.secret,expires_at:now+LIMITS.ttlMs,state:'active',failures:0,family:principal.family??old.family??null}:{id,owner:principal.owner_id,family:principal.family??null,url,secret:d.secret,args,baseline:{},created_at:now,expires_at:now+LIMITS.ttlMs,state:'active',failures:0,verified_at:0};
    // New sessions start from "now": subscribing never replays history. Refresh keeps old baselines.
    const fresh=args.session_ids.filter(s=>!(s in sub.baseline)),marks=await this.baselines(principal,args.session_ids);
    for(const m of marks)if(fresh.includes(m.session_id))sub.baseline[m.session_id]=m.baseline;
    if(!old||now-old.verified_at>LIMITS.verifyCacheMs){
      const challenge=randomBytes(24).toString('base64url'),body=JSON.stringify({type:'verification',challenge});
      let failure='timeout';
      const res=await this.#post(sub,'msg_verification_'+this.newId(),body,key).catch(error=>{
        failure=error?.name==='TimeoutError'||error?.name==='AbortError'?'timeout':'unreachable';
        // Class and a URL-free message only: the callback address is a capability.
        console.error('bridge_event_callback_failed',String(error?.name??'Error').slice(0,40),String(error?.message??'').replace(/https?:\/\/\S+/g,'<url>').slice(0,100));
        return null;
      });
      const echoed=res?.ok?await res.json().catch(()=>null):null;
      const a=Buffer.from(String(echoed?.challenge??'')),b=Buffer.from(challenge);
      if(!res||!res.ok||a.length!==b.length||!timingSafeEqual(a,b))fail(res?'challenge_failed':failure,RPC_ERRORS.callback);
      sub.verified_at=now;
    }
    await this.store.putSub(sub);
    await this.watch(principal,marks,{live:false});
    return {id,refreshBefore:new Date(sub.expires_at).toISOString(),cursor:null,truncated:false};
  }
  async unsubscribe(principal,params) {
    const sub=await this.store.getSub(params?.id);
    if(sub&&sub.owner===principal.owner_id)await this.store.putSub({...sub,state:'cancelled',secret:null});
    return {};
  }

  // Candidates come from the runtime watcher: the session shows done. A reply event needs an
  // assistant message newer than both the watch baseline and the last one logged. Not yet synced
  // means still pending, and the watcher offers the session again on the next snapshot.
  async observe(principal,candidates) {
    const logged=[],pending=[],resolved=[],now=this.now();
    for(const {session_id,baseline=-1} of candidates){
      const m=await this.latestAssistant(principal,session_id);
      const prior=Math.max(baseline,(await this.store.lastOrder(principal.owner_id,session_id))??-1);
      if(!m||m.message_order<=prior){pending.push(session_id);continue;}
      const {entry,created}=await this.store.append({owner:principal.owner_id,event_id:eventId(principal.owner_id,session_id,m.message_id),session_id,title:m.title??'',message_id:m.message_id,message_order:m.message_order,chars:m.text.length,excerpt:m.text.replace(/\s+/g,' ').slice(0,LIMITS.excerpt),at:now});
      resolved.push({session_id,order:m.message_order});
      if(!created)continue;
      logged.push(entry);
      for(const sub of await this.store.activeSubs(principal.owner_id,now))
        if(sub.args.session_ids.includes(session_id)&&entry.message_order>(sub.baseline[session_id]??Infinity))await this.store.enqueue(sub.id,entry.event_id,now);
    }
    return {logged,pending,resolved};
  }

  async deliverDue() {
    const report=[];
    for(const d of await this.store.due(this.now())){
      const sub=await this.store.getSub(d.sub),entry=await this.store.getEvent(d.event);
      if(!sub||sub.state!=='active'||sub.expires_at<=this.now()||!entry){await this.store.update({...d,state:'dropped'});continue;}
      if(!await this.grantActive(sub)){await this.store.putSub({...sub,state:'cancelled',secret:null});await this.store.update({...d,state:'dropped'});report.push([entry.event_id,'revoked']);continue;}
      const data={session_id:entry.session_id,message_id:entry.message_id,message_order:entry.message_order,chars:entry.chars,...(entry.title?{title:entry.title}:{}),...(sub.args.include_excerpt?{excerpt:entry.excerpt}:{})};
      const body=JSON.stringify({eventId:entry.event_id,name:EVENT_NAME,timestamp:new Date(entry.at).toISOString(),data,cursor:null});
      if(Buffer.byteLength(body)>LIMITS.webhookBytes){await this.store.update({...d,state:'dropped'});continue;}
      let status=0;
      try{status=(await this.#post(sub,entry.event_id,body,validateSecret(sub.secret))).status;}catch{}
      if(status>=200&&status<300){await this.store.update({...d,state:'delivered',attempts:d.attempts+1,delivered_at:this.now()});report.push([entry.event_id,'delivered']);continue;}
      if(status===410){await this.store.putSub({...sub,state:'cancelled',secret:null});await this.store.update({...d,state:'dropped'});report.push([entry.event_id,'gone']);continue;}
      const attempts=d.attempts+1;
      if(attempts>LIMITS.retryMs.length){
        await this.store.update({...d,attempts,state:'dead'});
        const failures=sub.failures+1;
        await this.store.putSub({...sub,failures,state:failures>=LIMITS.suspendAfter?'suspended':'active'});
        report.push([entry.event_id,'dead']);
      } else {await this.store.update({...d,attempts,next_at:this.now()+LIMITS.retryMs[attempts-1]});report.push([entry.event_id,'retry']);}
    }
    return {report,nextAt:await this.store.nextDue()};
  }
  // Workers reject redirect:'error' without a compatibility flag. 'manual' never follows, and a 3xx is not a 2xx.
  #post(sub,id,body,key) {
    const ts=String(Math.floor(this.now()/1000));
    return this.fetch(sub.url,{method:'POST',redirect:'manual',signal:AbortSignal.timeout(10_000),headers:{'content-type':'application/json','webhook-id':id,'webhook-timestamp':ts,'webhook-signature':signWebhook(key,id,ts,body),'x-mcp-subscription-id':sub.id},body});
  }

  // Cursor feed. A cursor is only a position in the owner's own log, so a foreign cursor can
  // never expose another owner's rows. A malformed or future cursor is an error, never a reset.
  async feed(principal,{cursor=null,session_ids,limit=LIMITS.feedMax}={}) {
    const head=await this.store.head(principal.owner_id),ids=session_ids?.map(rawSessionId);
    let seq=head;
    if(cursor!==null&&cursor!==undefined){const m=/^c(\d{1,15})$/.exec(cursor);if(!m||Number(m[1])>head)fail('invalid_cursor');seq=Number(m[1]);}
    const take=Math.min(limit,LIMITS.feedMax),rows=await this.store.since(principal.owner_id,seq,ids,take+1),page=rows.slice(0,take);
    const next=page.length?page[page.length-1].seq:(ids&&cursor!==null&&cursor!==undefined?seq:head);
    return {replies:page.map(({event_id,session_id,title,message_id,message_order,chars,at})=>({event_id,session_id,title,message_id,message_order,chars,at})),cursor:'c'+next,more:rows.length>take};
  }
  async markSeen(principal,cursor) {
    const m=/^c(\d{1,15})$/.exec(cursor);
    if(m)await this.store.markAnnounced(principal.owner_id,Number(m[1]));
  }
  // Newly logged replies the owner has not been told about yet, returned once.
  async announce(principal) {
    const {rows,total}=await this.store.announce(principal.owner_id,this.now()-LIMITS.announceAgeMs,LIMITS.announceMax);
    if(!total)return null;
    return {count:total,replies:rows.map(({session_id,title,message_id,message_order,chars,at})=>({session_id,title,message_id,message_order,chars,at})),more:total>rows.length};
  }

  // JSON-RPC surface for the events/* methods, same endpoint as tools.
  async handle(principal,msg) {
    const ok=result=>({jsonrpc:'2.0',id:msg.id,result}),err=e=>({jsonrpc:'2.0',id:msg.id,error:{code:e.code??-32603,message:e.message,data:e.data}});
    try{
      if(msg.method==='events/list')return ok(this.list());
      if(msg.method==='events/subscribe')return ok(await this.subscribe(principal,msg.params));
      if(msg.method==='events/unsubscribe')return ok(await this.unsubscribe(principal,msg.params));
    }catch(e){if(e instanceof EventsError)return err(e);throw e;}
    return {jsonrpc:'2.0',id:msg.id,error:{code:-32601,message:'method_not_found'}};
  }
}

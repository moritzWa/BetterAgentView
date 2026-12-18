// Postgres store for reply events, subscriptions and webhook deliveries. Webhook signing
// secrets are sealed with AES-GCM under a Worker secret and never logged.
import {LIMITS} from './reply-events.mjs';

const b64=bytes=>btoa(String.fromCharCode(...bytes));
const unb64=text=>Uint8Array.from(atob(text),c=>c.charCodeAt(0));
async function aesKey(secret) {
  if(typeof secret!=='string'||secret.length<32)throw new Error('events_key_missing');
  return crypto.subtle.importKey('raw',await crypto.subtle.digest('SHA-256',new TextEncoder().encode('reply-events-v1|'+secret)),'AES-GCM',false,['encrypt','decrypt']);
}
export async function sealSecret(secret,plain) {
  const iv=crypto.getRandomValues(new Uint8Array(12));
  const body=new Uint8Array(await crypto.subtle.encrypt({name:'AES-GCM',iv},await aesKey(secret),new TextEncoder().encode(plain)));
  return b64(iv)+'.'+b64(body);
}
export async function openSecret(secret,sealed) {
  const [iv,body]=sealed.split('.');
  return new TextDecoder().decode(await crypto.subtle.decrypt({name:'AES-GCM',iv:unb64(iv)},await aesKey(secret),unb64(body)));
}

const num=v=>v===null||v===undefined?v:Number(v);
const eventRow=r=>({owner:r.owner_id,seq:Number(r.seq),event_id:r.event_id,session_id:r.session_id,title:r.title,message_id:r.message_id,message_order:Number(r.message_order),chars:Number(r.chars),excerpt:r.excerpt,at:Number(r.at)});
const where='s.owner_id=$1 AND s.device_id=$2 AND s.database_epoch=$3';
const visible="s.cursor IS NOT NULL AND (s.state->>'deleted')::boolean=false";
const active="((s.state->>'visible_before') IS NULL OR m.message_order<(s.state->>'visible_before')::bigint)";

export class PgEventStore {
  constructor(db,eventsKey) {this.db=db;this.key=eventsKey;}

  async getSub(id) {
    const r=(await this.db.query('SELECT * FROM av_event_subs WHERE id=$1',[id])).rows[0];
    if(!r)return null;
    return {id:r.id,owner:r.owner_id,family:r.family,url:r.url,secret:r.secret_enc?await openSecret(this.key,r.secret_enc):null,args:r.args,baseline:r.baseline,state:r.state,failures:Number(r.failures),verified_at:Number(r.verified_at),created_at:Number(r.created_at),expires_at:Number(r.expires_at)};
  }
  async putSub(s) {
    const sealed=s.secret?await sealSecret(this.key,s.secret):null;
    await this.db.query(`INSERT INTO av_event_subs (id,owner_id,family,url,secret_enc,args,baseline,state,failures,verified_at,created_at,expires_at)
      VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
      ON CONFLICT (id) DO UPDATE SET family=EXCLUDED.family,secret_enc=EXCLUDED.secret_enc,baseline=EXCLUDED.baseline,state=EXCLUDED.state,failures=EXCLUDED.failures,verified_at=EXCLUDED.verified_at,expires_at=EXCLUDED.expires_at`,
      [s.id,s.owner,s.family??null,s.url,sealed,JSON.stringify(s.args),JSON.stringify(s.baseline),s.state,s.failures,s.verified_at,s.created_at,s.expires_at]);
  }
  async activeSubs(owner,now) {
    const rows=(await this.db.query("SELECT id FROM av_event_subs WHERE owner_id=$1 AND state='active' AND expires_at>$2",[owner,now])).rows;
    return (await Promise.all(rows.map(r=>this.getSub(r.id)))).filter(Boolean);
  }
  async lastOrder(owner,session) {
    const r=(await this.db.query('SELECT max(message_order) AS n FROM av_reply_events WHERE owner_id=$1 AND session_id=$2',[owner,session])).rows[0];
    return r?.n===null||r?.n===undefined?null:Number(r.n);
  }
  async getEvent(eventId) {
    const r=(await this.db.query('SELECT * FROM av_reply_events WHERE event_id=$1',[eventId])).rows[0];
    return r?eventRow(r):null;
  }
  // The advisory lock serializes appends per owner, so sequence numbers become visible in order
  // and a feed cursor can never skip a row that commits late.
  async append(e) {
    return this.db.transaction(async tx=>{
      await tx.query('SELECT pg_advisory_xact_lock(hashtext($1))',['reply-events|'+e.owner]);
      const inserted=(await tx.query(`INSERT INTO av_reply_events (owner_id,event_id,session_id,title,message_id,message_order,chars,excerpt,at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (owner_id,event_id) DO NOTHING RETURNING *`,
        [e.owner,e.event_id,e.session_id,e.title,e.message_id,e.message_order,e.chars,e.excerpt,e.at])).rows[0];
      if(inserted){
        await tx.query('DELETE FROM av_reply_events WHERE owner_id=$1 AND at<$2',[e.owner,e.at-7*24*3600_000]);
        await tx.query("DELETE FROM av_event_deliveries WHERE state<>'pending' AND next_at<$1",[e.at-24*3600_000]);
        return {entry:eventRow(inserted),created:true};
      }
      return {entry:eventRow((await tx.query('SELECT * FROM av_reply_events WHERE owner_id=$1 AND event_id=$2',[e.owner,e.event_id])).rows[0]),created:false};
    });
  }
  async since(owner,seq,sessions,limit) {
    const rows=(await this.db.query(`SELECT * FROM av_reply_events WHERE owner_id=$1 AND seq>$2 AND ($3::text[] IS NULL OR session_id=ANY($3::text[])) ORDER BY seq LIMIT $4`,[owner,seq,sessions??null,limit])).rows;
    return rows.map(eventRow);
  }
  async head(owner) {
    return Number((await this.db.query('SELECT COALESCE(max(seq),0) AS n FROM av_reply_events WHERE owner_id=$1',[owner])).rows[0].n);
  }
  async announce(owner,minAt,limit) {
    const rows=(await this.db.query(`SELECT e.*,count(*) OVER () AS total,max(e.seq) OVER () AS top FROM av_reply_events e
      WHERE e.owner_id=$1 AND e.at>=$2 AND e.seq>COALESCE((SELECT announced_seq FROM av_reply_state WHERE owner_id=$1),0) ORDER BY e.seq LIMIT $3`,[owner,minAt,limit])).rows;
    if(!rows.length)return {rows:[],total:0};
    await this.db.query(`INSERT INTO av_reply_state (owner_id,announced_seq) VALUES ($1,$2)
      ON CONFLICT (owner_id) DO UPDATE SET announced_seq=GREATEST(av_reply_state.announced_seq,EXCLUDED.announced_seq)`,[owner,rows[0].top]);
    return {rows:rows.map(eventRow),total:Number(rows[0].total)};
  }
  async markAnnounced(owner,seq) {
    await this.db.query(`INSERT INTO av_reply_state (owner_id,announced_seq) VALUES ($1,$2)
      ON CONFLICT (owner_id) DO UPDATE SET announced_seq=GREATEST(av_reply_state.announced_seq,EXCLUDED.announced_seq)`,[owner,seq]);
  }
  async enqueue(subId,eventId,now) {
    const r=await this.db.query("INSERT INTO av_event_deliveries (sub_id,event_id,state,attempts,next_at) VALUES ($1,$2,'pending',0,$3) ON CONFLICT DO NOTHING",[subId,eventId,now]);
    return (r.rowCount??1)>0;
  }
  async due(now) {
    const rows=(await this.db.query("SELECT * FROM av_event_deliveries WHERE state='pending' AND next_at<=$1 ORDER BY next_at LIMIT 50",[now])).rows;
    return rows.map(r=>({sub:r.sub_id,event:r.event_id,state:r.state,attempts:Number(r.attempts),next_at:Number(r.next_at)}));
  }
  async nextDue() {
    return num((await this.db.query("SELECT min(next_at) AS t FROM av_event_deliveries WHERE state='pending'")).rows[0].t)??null;
  }
  async update(d) {
    await this.db.query('UPDATE av_event_deliveries SET state=$3,attempts=$4,next_at=$5,delivered_at=$6 WHERE sub_id=$1 AND event_id=$2',[d.sub,d.event,d.state,d.attempts,d.next_at,d.delivered_at??null]);
  }
}

/** The newest assistant message of one visible session, with its title. */
export async function latestAssistant(db,principal,sessionId) {
  const r=(await db.query(`SELECT m.message_id,m.message_order,m.text,s.state->>'title' AS title FROM av_sessions s
    JOIN av_messages m ON m.owner_id=s.owner_id AND m.device_id=s.device_id AND m.database_epoch=s.database_epoch AND m.session_id=s.session_id AND m.generation=s.generation
    WHERE ${where} AND ${visible} AND ${active} AND s.session_id=$4 AND m.role='assistant' ORDER BY m.message_order DESC LIMIT 1`,[principal.owner_id,principal.device_id,principal.database_epoch,sessionId])).rows[0];
  return r?{message_id:r.message_id,message_order:Number(r.message_order),text:r.text,title:r.title??''}:null;
}

/** A subscription lives as long as the OAuth grant that created it. */
export async function grantActive(db,sub,now=Date.now()) {
  const r=await db.query(`SELECT 1 FROM av_credentials WHERE owner_id=$1 AND audience='read' AND revoked=false AND expires_at>$2 AND ($3::text IS NULL OR family=$3)
    UNION ALL SELECT 1 FROM av_refresh WHERE owner_id=$1 AND revoked=false AND consumed=false AND expires_at>$2 AND ($3::text IS NULL OR family=$3) LIMIT 1`,[sub.owner,now,sub.family??null]);
  return r.rows.length>0;
}

export {LIMITS};

import { digest, SyncError } from '../sync/projection.mjs';
import { ReadContext,readContext,sameContext } from './context.mjs';
import {validateSchedule,normalizeSchedule} from './schedule.mjs';
import { wakeQueue } from './queue-wake.mjs';
import { requireGrant } from './grant.mjs';
const scope=p=>[p.owner_id,p.device_id,p.database_epoch];
const where='owner_id=$1 AND device_id=$2 AND database_epoch=$3';
// Reserve a receipt ID namespace for local registry operations. The existing
// outbox stores their action in text; normal sends always use msg_agentvoice_.
const visibilityPrefix='visibility_agentvoice_';
const messagePrefix='msg_agentvoice_';
const activeStates=['queued','leased','needs_confirmation','uncertain'];
// Never clear the lease marker: the Mac can still have a journaled copy.
const expiredState="CASE WHEN state='leased' THEN 'uncertain' ELSE 'expired' END";
const revisionSql="encode(sha256(convert_to(text,'UTF8')),'hex') AS revision";
function messageOperation({operation_id,message_id}) {
  if(operation_id===undefined&&message_id===undefined)throw new SyncError('message_reference_required',400);
  const operation=operation_id??message_id.slice(messagePrefix.length);
  return message_id===undefined||message_id===messagePrefix+operation?operation:null;
}
function effectiveState(row,now) {
  if(['queued','leased','needs_confirmation'].includes(row.state)&&Number(row.expires_at)<=now)
    return row.state==='leased'?'uncertain':'expired';
  return row.state;
}
function queueFields(row,state=row.state) {
  const preview=[...(row.text_preview??row.text)].slice(0,501);
  const wasLeased=row.lease_until!=null;
  return {created_at:Number(row.created_at),revision:row.revision,text_preview:preview.slice(0,500).join(''),
    preview_truncated:preview.length>500,can_edit:!wasLeased&&state==='queued',
    can_cancel:!wasLeased&&['queued','needs_confirmation'].includes(state)};
}
function queueEntry(row,state) {
  // Outbox state alone cannot prove a user turn appeared in history.
  return {...publicReceipt({...row,state}),...queueFields(row,state),delivery_confirmed:false};
}
const isVisibility=column=>`starts_with(${column},'${visibilityPrefix}')`;

// Read-only projection of the durable queue. It never changes delivery state.
export async function reviewActions(db,principal,rows,dashboard,now=Date.now(),scheduleObservedAt=dashboard.captured_at) {
  const ids=rows.filter(s=>s.id==='opencode:host:'+s.session_id).map(s=>s.session_id);
  if(!ids.length)return new Map();
  const {rows:actions}=await db.query(`WITH scoped AS (
    SELECT q.*, ${isVisibility('q.message_id')} AS visibility,
      CASE WHEN ${isVisibility('q.message_id')} AND q.text LIKE '{%' THEN 'schedule' WHEN ${isVisibility('q.message_id')} THEN 'visibility' ELSE 'reply' END AS channel,
      CASE WHEN ${isVisibility('q.message_id')} THEN q.session_id ELSE 'opencode:host:'||q.session_id END AS target_id,
      CASE WHEN expires_at<=$5 AND state IN ('queued','needs_confirmation','leased') THEN ${expiredState} ELSE state END AS status
    FROM av_outbox q WHERE ${where} AND ((NOT ${isVisibility('q.message_id')} AND session_id=ANY($4::text[]))
      OR (${isVisibility('q.message_id')} AND session_id=ANY($8::text[])))
  ), latest AS (
    SELECT DISTINCT ON (target_id,channel,CASE WHEN channel='schedule' THEN operation_id ELSE '' END) * FROM scoped
    WHERE NOT visibility OR status IN ('queued','leased','accepted','uncertain')
    ORDER BY target_id,channel,CASE WHEN channel='schedule' THEN operation_id ELSE '' END,
      CASE WHEN NOT visibility AND status IN ('needs_confirmation','uncertain') THEN 0
           WHEN NOT visibility AND status IN ('queued','leased') THEN 1 ELSE 2 END,
      CASE WHEN NOT visibility AND status IN ('needs_confirmation','uncertain') THEN sequence END,
      sequence DESC
  )
  SELECT q.target_id,q.operation_id,q.status,q.visibility,q.channel,q.sequence,q.text AS action
  FROM latest q
  WHERE (q.visibility AND (q.status!='accepted' OR $7::boolean OR
     COALESCE((q.receipt->>'acknowledged_at')::bigint,q.created_at)>=CASE WHEN q.channel='schedule' THEN $9::bigint ELSE $6::bigint END))
    OR (NOT q.visibility AND (
      q.status IN ('queued','leased','needs_confirmation','uncertain') OR
      (q.status IN ('failed','expired','cancelled') AND (q.created_at>=$6 OR q.expires_at>$5)) OR
      (q.status='accepted' AND (q.expires_at>$5 OR q.created_at>=$6) AND NOT EXISTS (
        SELECT 1 FROM av_sessions s JOIN av_messages u USING (owner_id,device_id,database_epoch,session_id)
        JOIN av_messages a ON a.owner_id=u.owner_id AND a.device_id=u.device_id AND a.database_epoch=u.database_epoch
          AND a.session_id=u.session_id AND a.generation=u.generation
        WHERE s.owner_id=q.owner_id AND s.device_id=q.device_id AND s.database_epoch=q.database_epoch
          AND s.session_id=q.session_id AND NOT (s.state->>'deleted')::boolean AND u.generation=s.generation
          AND u.message_id=q.message_id AND u.role='user' AND u.text=q.text AND a.role='assistant'
          AND a.message_order>u.message_order AND btrim(a.text)!=''
          AND ((s.state->>'visible_before') IS NULL OR a.message_order<(s.state->>'visible_before')::bigint)
          AND q.created_at<=$6 AND a.updated_at<=$6
      ))
    ))`,[...scope(principal),ids,now,dashboard.captured_at,dashboard.partial,ids.map(id=>'opencode:host:'+id),scheduleObservedAt]);
  const byId=new Map(),schedules=new Map();
  for(const row of actions) {
    const id=row.target_id;
    if(!byId.has(id))byId.set(id,{});
    const info=byId.get(id);
    if(row.channel==='schedule') {
      if(!schedules.has(id))schedules.set(id,[]);
      schedules.get(id).push(row);
    } else if(row.visibility)info.visibility={operation_id:row.operation_id,action:row.action,status:row.status==='accepted'?'applied':row.status};
    else info.reply={operation_id:row.operation_id,status:row.status};
  }
  // Project queued intent in native sequence order, by exact reminder identity.
  // A later unrelated reminder/cancellation must not erase an earlier snooze.
  for(const [id,changes] of schedules) {
    const holds=new Map();
    for(const row of changes.sort((a,b)=>Number(a.sequence??0)-Number(b.sequence??0))) {
      if(!['queued','leased','accepted'].includes(row.status))continue;
      const change=JSON.parse(row.action),reminder=change.reminder_id??'wl_mcp_'+await digest(row.operation_id);
      if(change.kind==='keep')holds.clear();
      else if(change.kind==='cancel')holds.delete(reminder);
      else if(change.kind==='snooze'||change.kind==='reminder'&&holds.has(reminder))
        holds.set(reminder,{operation_id:row.operation_id,due_at:change.due_at,status:row.status==='accepted'?'applied':row.status});
    }
    const active=[...holds.values()].filter(h=>Date.parse(h.due_at)>now).sort((a,b)=>Date.parse(a.due_at)-Date.parse(b.due_at))[0];
    if(active)byId.get(id).schedule=active;
  }
  return byId;
}

export function reviewHold(actions) {
  if(actions?.visibility?.action==='hide'&&['queued','leased','applied'].includes(actions.visibility.status))return 'visibility';
  if(['queued','leased','applied'].includes(actions?.schedule?.status))return 'visibility';
  if(['queued','leased','accepted'].includes(actions?.reply?.status))return 'reply';
  return null;
}

export class Outbox {
  constructor(db,gate,defer) { this.db=db;this.gate=gate;this.defer=defer; }
  send(principal,args) {return this.enqueue(principal,args);}
  setVisibility(principal,{operation_id,session_id,confirmed},action) {
    if((action==='unhide' && confirmed!==true) || !['hide','unhide'].includes(action) || typeof session_id!=='string' || !/^[^\p{Cc}]+$/u.test(session_id))throw new SyncError('invalid_visibility_request',400);
    return this.enqueue(principal,{operation_id,session_id,text:action},true);
  }
  async setSchedule(principal,{operation_id,session_id,...schedule}) {
    if(!/^opencode:host:ses_[A-Za-z0-9_]+$/.test(session_id))throw new SyncError('invalid_schedule_request',400);
    validateSchedule(schedule,Date.now(),false);
    const reminder_id=schedule.kind==='keep'?undefined:schedule.reminder_id??'wl_mcp_'+await digest(operation_id);
    const receipt=await this.enqueue(principal,{operation_id,session_id,text:JSON.stringify(schedule)},true);
    return {...receipt,...(reminder_id?{reminder_id}:{})};
  }
  async enqueue(principal,{operation_id,session_id,text,base_cursor,context},visibility=false) {
    if(!principal.scopes?.split(' ').includes('messages:send'))throw new SyncError('write_permission_required',403);
    if(!/^[A-Za-z0-9_-]{8,160}$/.test(operation_id??'') || typeof session_id!=='string' || session_id.length>200 || typeof text!=='string' || !text.trim() || text.length>50_000 || (base_cursor!==undefined && (!Number.isSafeInteger(base_cursor) || base_cursor<0)))throw new SyncError('invalid_message',400);
    if(context && !ReadContext.safeParse(context).success)throw new SyncError('invalid_read_context',400);
    const hash=await digest({operation_id,session_id,text,...(visibility?{visibility}:{}),...(base_cursor===undefined?{}:{base_cursor}),...(context?{context}:{})});
    const receipt=await this.db.transaction(async tx=>{
      await requireGrant(tx,principal,{scope:'messages:send',lock:true});
      const s=scope(principal);
      const device=(await tx.query(`SELECT 1 FROM av_credentials WHERE ${where} AND audience='sync' AND revoked=false AND expires_at>$4 LIMIT 1`,[...s,Date.now()])).rows[0];
      if(!device)throw new SyncError('device_disconnected',409);
      await tx.query('SELECT pg_advisory_xact_lock(hashtextextended($1, 0))',[JSON.stringify([...s,operation_id])]);
      const old=(await tx.query(`SELECT * FROM av_outbox WHERE ${where} AND operation_id=$4`,[...s,operation_id])).rows[0];
      if(old) { if(old.payload_hash!==hash)throw new SyncError('operation_id_conflict');return publicReceipt(old); }
      // -1 can never match a transcript cursor, even if the Worker is rolled back.
      let cursor=-1,guard=null;
      if(visibility&&text.startsWith('{')) {
        text=JSON.stringify(normalizeSchedule(validateSchedule(JSON.parse(text))));
        const raw=session_id.slice('opencode:host:'.length);
        const target=(await tx.query(`SELECT state FROM av_sessions WHERE ${where} AND session_id=$4 FOR SHARE`,[...s,raw])).rows[0];
        const kind=JSON.parse(text).kind;
        if(!target||target.state.deleted||target.state.archived&&!['cancel','keep'].includes(kind))throw new SyncError('session_not_found',404);
      }
      if(!visibility) {
        const session=(await tx.query(`SELECT cursor,state FROM av_sessions WHERE ${where} AND session_id=$4 AND cursor IS NOT NULL FOR SHARE`,[...s,session_id])).rows[0];
        if(!session || session.state.deleted || session.state.archived)throw new SyncError('session_not_found',404);
        // Omitted cursor: take the current state. The guard still checks it at delivery.
        cursor=base_cursor===undefined?Number(session.cursor):base_cursor;
        if(cursor>Number(session.cursor) || (!context && Number(session.cursor)!==cursor))throw new SyncError('context_changed_re_read_and_confirm',409);
        guard=await readContext(tx,principal,session_id,context??null);
        if(context && !sameContext(context,guard))throw new SyncError('history_changed_re_read_and_confirm',409);
      }
      const row=(await tx.query(`INSERT INTO av_outbox (owner_id,device_id,database_epoch,operation_id,session_id,message_id,text,payload_hash,base_cursor,created_at,expires_at,context_guard)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING *`,[...s,operation_id,session_id,(visibility?visibilityPrefix:messagePrefix)+operation_id,text,hash,cursor,Date.now(),Date.now()+86400_000,guard===null?null:JSON.stringify(guard)])).rows[0];
      return publicReceipt(row);
    });
    // Wake only after commit. The connector also reconciles the durable queue.
    if (['queued','leased'].includes(receipt.status)) {
      await wakeQueue(this.gate,principal,visibility&&!text.startsWith('{')?undefined:this.defer);
    }
    return receipt;
  }
  async lease(principal,supportsVisibility=false,supportsScheduling=false) {
    const message=await this.db.transaction(async tx=>{
      await requireGrant(tx,principal,{audience:'sync',scope:'messages:deliver',lock:true});
      const s=scope(principal),now=Date.now();
      await tx.query(`UPDATE av_outbox SET state=${expiredState} WHERE ${where} AND state IN ('queued','leased','needs_confirmation') AND expires_at<=$4`,[...s,now]);
      const row=(await tx.query(`SELECT * FROM av_outbox q WHERE ${where} AND (state='queued' OR (state='leased' AND lease_until<$4))
        AND ($5 OR NOT ${isVisibility('q.message_id')})
        AND ($6 OR NOT (${isVisibility('q.message_id')} AND q.text LIKE '{%'))
        AND NOT EXISTS (SELECT 1 FROM av_outbox earlier WHERE earlier.owner_id=q.owner_id AND earlier.device_id=q.device_id AND earlier.database_epoch=q.database_epoch
        AND earlier.session_id=q.session_id AND earlier.sequence<q.sequence AND ${isVisibility('earlier.message_id')}=${isVisibility('q.message_id')}
        AND (earlier.state IN ('queued','leased','needs_confirmation') OR (earlier.state='uncertain' AND NOT ${isVisibility('q.message_id')})))
        ORDER BY sequence LIMIT 1 FOR UPDATE SKIP LOCKED`,[...s,now,supportsVisibility,supportsScheduling])).rows[0];
      if(!row)return null;
      if(row.message_id.startsWith(visibilityPrefix)) {
        await tx.query(`UPDATE av_outbox SET state='leased',lease_until=$5 WHERE ${where} AND operation_id=$4`,[...s,row.operation_id,now+60_000]);
        return {operation_id:row.operation_id,session_id:row.session_id,message_id:row.message_id,...(row.text.startsWith('{')?{action:'schedule',schedule:JSON.parse(row.text)}:{action:row.text}),expires_at:Number(row.expires_at)};
      }
      const live=(await tx.query(`SELECT cursor,state FROM av_sessions WHERE ${where} AND session_id=$4`,[...s,row.session_id])).rows[0];
      const guard=live && !live.state.deleted && row.context_guard ? await readContext(tx,principal,row.session_id,row.context_guard):null;
      if(!live || live.state.deleted || (row.context_guard ? !sameContext(row.context_guard,guard):Number(live.cursor)!==Number(row.base_cursor))) {
        await tx.query(`UPDATE av_outbox SET state=$5 WHERE ${where} AND operation_id=$4`,[...s,row.operation_id,row.lease_until==null?'needs_confirmation':'uncertain']);
        return {needs_confirmation:row.operation_id};
      }
      await tx.query(`UPDATE av_outbox SET state='leased',lease_until=$5 WHERE ${where} AND operation_id=$4`,[...s,row.operation_id,now+60_000]);
      return {operation_id:row.operation_id,session_id:row.session_id,message_id:row.message_id,text:row.text,base_cursor:Number(row.base_cursor),expires_at:Number(row.expires_at),context:row.context_guard};
    });
    if(message?.needs_confirmation)await this.gate.signalReceipt(`${principal.device_id}|${principal.database_epoch}`,message.needs_confirmation);
    return message;
  }
  async ack(principal,{operation_id,message_id,status}) {
    if(!['accepted','needs_confirmation','failed'].includes(status))throw new SyncError('invalid_receipt',400);
    const result=await this.db.transaction(async tx=>{
      await requireGrant(tx,principal,{audience:'sync',scope:'messages:deliver',lock:true});
      return tx.query(`UPDATE av_outbox SET state=$6,receipt=$7::jsonb || jsonb_build_object('acknowledged_at', CASE WHEN state=$6 THEN COALESCE((receipt->>'acknowledged_at')::bigint,$8::bigint) ELSE $8::bigint END) WHERE ${where} AND operation_id=$4 AND message_id=$5 AND lease_until IS NOT NULL AND state IN ('leased','needs_confirmation','uncertain','expired',$6) RETURNING *`,
        [...scope(principal),operation_id,message_id,status,JSON.stringify({message_id,status}),Date.now()]);
    });
    if(!result.rows.length)throw new SyncError('receipt_conflict');
    await this.gate.signalReceipt(`${principal.device_id}|${principal.database_epoch}`,operation_id);
    return publicReceipt(result.rows[0]);
  }
  async list(principal,{session_id,include_history,before_sequence,limit}) {
    const now=Date.now();
    const {rows}=await this.db.query(`SELECT operation_id,session_id,message_id,state,lease_until,created_at,expires_at,
      sequence::text AS page_key,left(text,501) AS text_preview,${revisionSql}
      FROM av_outbox WHERE ${where} AND NOT ${isVisibility('message_id')}
      AND ($4::text IS NULL OR session_id=$4) AND ($5::numeric IS NULL OR sequence<$5)
      AND ($6 OR state IN ('uncertain','leased') OR (state=ANY($7::text[]) AND expires_at>$8))
      ORDER BY sequence DESC LIMIT $9`,[...scope(principal),session_id??null,before_sequence??null,include_history,activeStates,now,limit+1]);
    const page=rows.slice(0,limit);
    return {as_of:now,messages:page.map(row=>queueEntry(row,effectiveState(row,now))),
      next_before_sequence:rows.length>limit?page.at(-1).page_key:null};
  }
  async status(principal,operation_id,visibility=false,{include_text=false}={}) {
    const row=(await this.db.query(`SELECT *,${revisionSql} FROM av_outbox WHERE ${where} AND operation_id=$4`,[...scope(principal),operation_id])).rows[0];
    if(!row || row.message_id.startsWith(visibilityPrefix)!==visibility)throw new SyncError(visibility?'visibility_operation_not_found':'message_not_found',404);
    const now=Date.now(),state=effectiveState(row,now);
    const receipt=publicReceipt({...row,state});
    if(visibility) {
      if(!row.text.startsWith('{'))return {...receipt,action:row.text};
      const schedule=JSON.parse(row.text),reminder_id=schedule.kind==='keep'?undefined:schedule.reminder_id??'wl_mcp_'+await digest(operation_id);
      return {...receipt,action:'schedule',schedule,...(reminder_id?{reminder_id}:{})};
    }
    Object.assign(receipt,queueFields(row,state),include_text?{text:row.text}:{});
    if(state==='queued') {
      const earlier=(await this.db.query(`SELECT operation_id,state,expires_at,lease_until FROM av_outbox WHERE ${where} AND session_id=$4 AND sequence<$5 AND NOT ${isVisibility('message_id')}
        AND state=ANY($6::text[]) AND (state IN ('uncertain','leased') OR expires_at>$7) ORDER BY sequence LIMIT 1`,[...scope(principal),row.session_id,row.sequence,activeStates,now])).rows[0];
      if(earlier){const status=effectiveState(earlier,now);receipt.blocked_by={operation_id:earlier.operation_id,status};if(['needs_confirmation','uncertain'].includes(status))receipt.next_action='resolve_earlier_operation';}
    }
    return receipt;
  }
  messageStatus(principal,args) {
    return this.status(principal,messageOperation(args),false,args);
  }
  async changeMessage(principal,args,action) {
    if(!principal.scopes?.split(' ').includes('messages:send'))throw new SyncError('write_permission_required',403);
    const {text,expected_revision}=args;
    if(action==='edit'&&(typeof text!=='string'||!text.trim()||text.length>50_000||text.includes('\0')))throw new SyncError('invalid_edit_text',400);
    const operation=messageOperation(args);
    const result=await this.db.transaction(async tx=>{
      await requireGrant(tx,principal,{scope:'messages:send',lock:true});
      const params=[...scope(principal),operation];
      // The connector takes this same row lock before it can receive text.
      const row=(await tx.query(`SELECT *,${revisionSql} FROM av_outbox WHERE ${where} AND operation_id=$4 AND NOT ${isVisibility('message_id')} FOR UPDATE`,params)).rows[0];
      if(!row)return {outcome:'not_found',message:null};
      const state=effectiveState(row,Date.now());
      const result=(outcome,r=row,s=state)=>({outcome,message:queueEntry(r,s)});
      if(state==='accepted')return result('already_accepted');
      if(state==='leased')return result('delivery_started');
      if(state==='uncertain')return result('delivery_unknown');
      if(state==='cancelled')return result('already_cancelled');
      if(state==='expired'||state==='failed')return result(state);
      if(row.lease_until!=null)return result('delivery_unknown');
      if(action==='edit'&&state==='needs_confirmation')return result('held');
      if(action==='edit'&&row.text===text)return result('unchanged');
      if(expected_revision!==undefined&&row.revision!==expected_revision)return result('revision_conflict');
      // Keep the original payload hash, history guard, queue order and expiry.
      const updated=action==='edit'
        ?(await tx.query(`UPDATE av_outbox SET text=$5 WHERE ${where} AND operation_id=$4 RETURNING *,${revisionSql}`,[...params,text])).rows[0]
        :(await tx.query(`UPDATE av_outbox SET state='cancelled' WHERE ${where} AND operation_id=$4 RETURNING *,${revisionSql}`,params)).rows[0];
      return result(action==='edit'?'edited':'cancelled',updated,updated.state);
    });
    if(['edited','cancelled'].includes(result.outcome))await wakeQueue(this.gate,principal,this.defer);
    return result;
  }
}
function publicReceipt(row) {
  return {operation_id:row.operation_id,session_id:row.session_id,status:row.state,message_id:row.message_id,expires_at:Number(row.expires_at),
    delivery_confirmed:row.state==='accepted',
    next_action:['queued','leased'].includes(row.state)?'check_message_status':row.state==='needs_confirmation'?'read_session_and_request_confirmation':row.state==='accepted'?'read_session_for_agent_reply':null};
}

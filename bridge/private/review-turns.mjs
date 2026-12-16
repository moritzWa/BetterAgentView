import {createHash} from 'node:crypto';
import {readableExcerpt} from './voice-view.mjs';

// Query only authorized, visible generations and respect their revert boundaries.
export async function reviewTurns(db,p,ids) {
 if(!ids.length)return new Map();
 const {rows}=await db.query(
   `SELECT s.session_id,m.role,m.message_id,m.message_order,m.created_at,md5(m.text) AS content_hash,
    length(m.text) AS total_characters,left(m.text,600) AS text_head,right(m.text,600) AS text_tail
    FROM av_sessions s CROSS JOIN (VALUES ('user'),('assistant')) r(role)
    CROSS JOIN LATERAL (SELECT role,message_id,message_order,created_at,updated_at,text FROM av_messages m
     WHERE m.owner_id=s.owner_id AND m.device_id=s.device_id AND m.database_epoch=s.database_epoch
     AND m.session_id=s.session_id AND m.generation=s.generation AND m.role=r.role AND btrim(m.text)<>''
     AND (r.role<>'user' OR (ltrim(m.text) NOT LIKE '[from another agent, not the user:%' AND ltrim(m.text) !~ '^(<background-result[ >]|<system-(update|reminder)[ >]|<peer-message[ >])'))
     AND ((s.state->>'visible_before') IS NULL OR m.message_order<(s.state->>'visible_before')::bigint)
     ORDER BY m.message_order DESC LIMIT 1) m
    WHERE s.owner_id=$1 AND s.device_id=$2 AND s.database_epoch=$3 AND s.session_id=ANY($4::text[])
     AND s.cursor IS NOT NULL AND (s.state->>'deleted')::boolean=false AND (s.state->>'archived')::boolean=false`,
    [p.owner_id,p.device_id,p.database_epoch,ids]);
 const byId=new Map();
 for(const row of rows){const turn=byId.get(row.session_id)??{};turn[row.role]=row;byId.set(row.session_id,turn);}
 return byId;
}
export function reviewTurn(entry,turn={},includeOther=false) {
 const {row,urgent}=entry,{user,assistant}=turn;
 const reply=assistant&&(!user||Number(assistant.message_order)>Number(user.message_order))?assistant:null;
 // A misleading Needs Input label must not turn an explicit passive waiter
 // into an owner decision. Keep this narrow; a confirmed native blocker wins.
 const passive=reply&&/(?:^|\n)\s*(?:watching|monitoring)\b[^\n]*\b(?:nothing (?:is )?needed from you|no (?:action|input) (?:is )?(?:needed|required)(?: from you)?)\b[.!]?\s*$/i.test(reply.text_tail??'');
 // A heartbeat, renaming a session, or a metadata-only edit must not reopen the turn.
 const key=createHash('sha256').update(JSON.stringify([row.session_id,user?.message_id,user?.content_hash,
   reply?.message_id,reply?.content_hash])).digest('base64url').slice(0,22);
 const preview=m=>m?readableExcerpt(m,600):null;
 return {...entry,owner_ms:Number(user?.created_at)||0,review_key:key,user:preview(user),agent:preview(reply),
  deferral:entry.deferral??(!includeOther&&!urgent&&passive?'monitors':!includeOther&&!urgent&&((user&&!reply)||(['idle','unknown'].includes(row.category)&&!reply))?'not_ready':null)};
}

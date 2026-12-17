import {createHash} from 'node:crypto';
import {readableExcerpt} from './voice-view.mjs';

// These are evidence about the latest reply, not dashboard lifecycle labels.
// Concrete owner requests survive unrelated passive/progress sentences. Do not
// reuse finalAsk here: it also recognizes automatic blockers and rhetorical Q&A.
// Repeated next/list calls see the same text. Bound the memo to 256 excerpts;
// never cache eligibility, native health, user ordering or review suppression.
const evidenceCache=new Map();
export function reviewEvidence(reply) {
 const text=reply?.text_tail??'';
 if(evidenceCache.has(text))return evidenceCache.get(text);
 const sentences=text.split(/(?<=[.!?])\s+|\n+/).filter(s=>s.trim());
 let waiting=false,asking=false,delivered=false;
 for(const [index,sentence] of sentences.entries()) {
  if(/\b(?:merged,? verified|implemented and tested|delivered the|published the|completed and verified|merged and deployed|(?:finished|completed) (?:the|your|this|requested) (?:task|pass|fix|work)|fixed and verified)\b/i.test(sentence)&&!/\b(?:not|never|not yet)\b/i.test(sentence))delivered=true;
  // Require owner-directed language or an explicit choice/approval question.
  // "Blocked on CI" and "Why was it slow? It was the cache" are not asks.
  const request=/\b(?:please (?:approve|confirm|decide|choose|pick|provide)|(?:waiting (?:on|for)|awaiting|need(?:s)?|requires?) (?:you\b|your (?:approval|answer|decision|input|confirmation))|(?:requires?|needs?) (?:owner|human) (?:approval|action|intervention))\b/i.test(sentence)
   || index===sentences.length-1&&/\?/.test(sentence)&&/\b(?:(?:can|could|would|will) you\b|(?:choose|pick|approve|confirm)\b|which (?:one|option|approach|of these)\b|should (?:we|i)\b|may i\b|is it (?:okay|ok) to\b)/i.test(sentence);
  if(request&&!/\b(?:optional|if you (?:want|like)|already (?:approved|answered|confirmed)|(?:not|never|no longer|don['’]t|doesn['’]t) (?:need|require|await|wait)|(?:approval|input|answer) (?:is not|isn't|is no longer) (?:required|needed|necessary))\b/i.test(sentence))asking=true;
  if(/\b(?:no (?:action|input|response) (?:is )?(?:needed|required)|nothing (?:is )?needed from you|(?:remains?|still|currently) (?:running|pending|under verification)|(?:verification|checks?|tests?|comparison|deploy(?:ment)?) (?:is |are |remains? )?(?:still )?(?:running|pending|underway)|(?:fix(?:es)?|changes?) (?:is |are )?(?:still )?under verification|(?:watching|monitoring)\b[^\n]*\b(?:reports?|automatically|by itself)|running and watched|blocked on (?:CI|checks?|tests?|deployment)|(?:resume|continue|proceed|reports?) automatically)\b/i.test(sentence))waiting=true;
 }
 const evidence=asking?'decision':delivered?'completed':waiting?'progress':'result';
 if(evidenceCache.size>=256)evidenceCache.delete(evidenceCache.keys().next().value);
 evidenceCache.set(text,evidence);
 return evidence;
}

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
 const evidence=reviewEvidence(reply);
 // A heartbeat, renaming a session, or a metadata-only edit must not reopen the turn.
 const identity=[row.session_id,user?.message_id,user?.content_hash,reply?.message_id,reply?.content_hash];
 // A fresh native blocker is new review evidence even without a new text turn.
 // Do not include capture times/heartbeats, which would reopen every refresh.
 if(entry.blocker)identity.push(entry.blocker);
 const key=createHash('sha256').update(JSON.stringify(identity)).digest('base64url').slice(0,22);
 const preview=m=>m?readableExcerpt(m,600):null;
 const completed=evidence==='completed'||evidence!=='progress'&&['task_done','project_done','ready_for_review'].includes(row.category);
 const decision=urgent||evidence==='decision';
 return {...entry,priority:decision?0:completed?(row.category==='needs_input'?1:entry.priority):3,
  review_reason:decision?'decision':completed?'completed_work':'unconfirmed_reply',
  owner_ms:Number(user?.created_at)||0,review_key:key,user:preview(user),agent:preview(reply),
  deferral:entry.deferral??(!includeOther&&!urgent&&evidence==='progress'&&!completed?'monitors':!includeOther&&!urgent&&((user&&!reply)||(!reply&&!completed))?'not_ready':null)};
}

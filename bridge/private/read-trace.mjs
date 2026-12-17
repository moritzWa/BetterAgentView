import {digest} from '../sync/projection.mjs';
import {pairedSessionId} from './session-id.mjs';

export const tracedReads=new Set(['list_visible_sessions','next_visible_session','list_sessions','session_brief','read_session','read_message']);
const encoder=new TextEncoder();
const byteHash=async bytes=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',bytes)),n=>n.toString(16).padStart(2,'0')).join('');
const targetId=id=>typeof id==='string'&&/^ses_[A-Za-z0-9_]{1,180}$/.test(pairedSessionId(id))?pairedSessionId(id):null;

/** No raw identifiers, queries, titles, errors, or transcript text are retained.
 * Only opaque native session IDs can be fingerprinted, scoped to the paired source.
 * A trace proves what we built, not that ChatGPT received or understood it. */
export class ReadTrace {
 constructor(tool) {this.request_id=crypto.randomUUID();this.tool=tool;this.stage='routing';this.fields={};}
 beginAttempt() {
  const previous=this.fields;
  this.fields={attempts:(previous.attempts??0)+1,...(previous.failure_stage?{previous_failure_stage:previous.failure_stage}:{}),...(previous.error_code?{previous_error_code:previous.error_code}:{})};
  this.scope=this.requestedId=this.resolvedId=undefined;this.stage='routing';
 }
 bind(principal,args) {
  this.scope=[principal.owner_id,principal.device_id,principal.database_epoch].join('\0');
  this.fields.lookup_by=args&&Object.hasOwn(args,'session_id')?'id':args&&Object.hasOwn(args,'query')?'name':'inventory';
  if(typeof args?.session_id==='string') {
   this.fields.id_form=args.session_id.startsWith('opencode:host:')?'paired':args.session_id.startsWith('ses_')?'raw':'unsupported';
   this.requestedId=targetId(args.session_id);
  }
 }
 async target(id) {return (await digest(this.scope+'\0'+id)).slice(0,24);}
 resolved(value) {
  this.resolvedId=targetId(value?.session?.session_id??value?.candidate?.id);
  if(!this.resolvedId&&['read_session','read_message'].includes(this.tool))this.resolvedId=this.requestedId;
  const age=value?.data_age??value;
  if(['fresh','stale','partial','unavailable'].includes(age?.snapshot_state))this.fields.snapshot_state=age.snapshot_state;
  if(Number.isFinite(age?.snapshot_age_ms))this.fields.snapshot_age_ms=age.snapshot_age_ms;
  for(const key of ['mac_seen_recently','history_fresh','status_fresh','context_fresh'])if(typeof age?.[key]==='boolean')this.fields[key]=age[key];
  if(Number.isFinite(value?.cursor))this.fields.cursor=value.cursor;
 }
 meta() {return {bav_request_id:this.request_id};}
 async outcome(response) {
  const fields={...this.fields,http_status:response.status,stage:this.stage};
  // Hash the exact wire envelope and text payload, never log either. This runs
  // in waitUntil, off the response path, and catches SDK rejections too.
  try {
   // Target hashing is deferred too, never on the lookup's response path.
   const requested=this.requestedId?this.target(this.requestedId):null;
   const resolved=this.resolvedId===this.requestedId?requested:this.resolvedId?this.target(this.resolvedId):null;
   const targets=await Promise.all([requested,resolved,this.scope?digest(this.scope):null]);
   if(targets[0])fields.requested_target=targets[0];if(targets[1])fields.resolved_target=targets[1];
   if(targets[2])fields.source_fingerprint=targets[2].slice(0,24);
   const wire=await response.arrayBuffer();fields.wire_bytes=wire.byteLength;
   fields.wire_sha256=await byteHash(wire);
   const rpc=JSON.parse(new TextDecoder().decode(wire));
   fields.result_state=rpc.error?'rpc_error':rpc.result?.isError?'tool_error':rpc.result?'success':'no_result';
   if(Number.isFinite(rpc.error?.code))fields.rpc_error_code=rpc.error.code;
   const texts=rpc.result?.content?.filter(c=>c.type==='text').map(c=>c.text)??[];
   const text=texts.join('');fields.text_parts=texts.length;fields.text_bytes=encoder.encode(text).byteLength;
   fields.text_sha256=await digest(text);
   fields.trace_in_body=rpc.result?._meta?.bav_request_id===this.request_id;
   if(fields.result_state!=='success'&&!fields.failure_stage)fields.failure_stage=this.stage;
  } catch {fields.result_state='unreadable_response';fields.failure_stage??='response_encoding';}
  return {request_id:this.request_id,...fields};
 }
}

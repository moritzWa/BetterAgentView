/** Read-only deployed lookup check. SESSION_ID is a raw ID or a listed row ID.
 * Temporary history:read grant is deleted in finally. No sends or native mutations.
 * Optional CAPTURE_PATH exports this session alone for the isolated replay harness.
 */
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {createHash} from 'node:crypto';
import {readFile,writeFile,readdir,stat} from 'node:fs/promises';
import {homedir} from 'node:os';
import {openDatabase} from '../../private/database.mjs';
import {digest} from '../../sync/projection.mjs';
import {pairedSessionId} from '../../private/session-id.mjs';
const id=pairedSessionId(process.env.SESSION_ID??'');
assert(id,'Set SESSION_ID to the exact raw or listed ID');
const base=process.env.BASE??'https://agentvoice-private.moritzw.workers.dev',owner='wallawitsch@gmail.com';
const token=randomBytes(32).toString('base64url'),hash=await digest(token);
const observations=[];
const db=await openDatabase(execFileSync('neonctl',['connection-string','--project-id','frosty-pond-48075355','--role-name','neondb_owner','--pooled'],{encoding:'utf8',timeout:30000}).trim());
async function rpc(name,args={},failureStage=null) {
 const start=performance.now();
 const r=await fetch(base+'/mcp',{method:'POST',headers:{authorization:`Bearer ${token}`,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}}),signal:AbortSignal.timeout(60000)});
 assert.equal(r.status,200);const wire=await r.text(),body=JSON.parse(wire);
 assert(!body.error,JSON.stringify(body.error));
 if(failureStage)assert(body.result?.isError,'Expected a safe read rejection');else assert(!body.result?.isError,body.result?.content?.[0]?.text);
 let value;try{value=JSON.parse(body.result.content[0].text);}catch{assert(failureStage);value={};}
 const request_id=r.headers.get('X-BAV-Request-ID');
 if(process.env.VERIFY_TRACE==='1'&&name!=='mac_presence') {
  assert(request_id);if(failureStage!=='input_validation')assert.equal(body.result._meta?.bav_request_id,request_id);
  observations.push({request_id,wire_sha256:createHash('sha256').update(wire).digest('hex'),wire_bytes:Buffer.byteLength(wire),text_sha256:createHash('sha256').update(body.result.content[0].text).digest('hex'),result_state:failureStage?'tool_error':'success',...(failureStage?{failure_stage:failureStage}:{stage:'complete'})});
 }
 console.log(JSON.stringify({name,request_id,ms:Math.round(performance.now()-start),found:value.found,history_state:value.history_state,messages:value.transcript?.length??value.messages?.length,snapshot_state:value.snapshot_state??value.data_age?.snapshot_state,bridge:value.bridge,server_timing:r.headers.get('server-timing')}));
 return value;
}
try {
 const source=(await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0];assert(source);
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[hash,owner,source.device_id,source.database_epoch,'read',Date.now()+600000,'history:read']);
 await rpc('mac_presence');
 const list=await rpc('list_visible_sessions',{inventory:true});
 const listed=list.directories.flatMap(d=>[...d.sessions,...d.working]).find(s=>s.id==='opencode:host:'+id);assert(listed,'Session not in current dashboard inventory');
 for(const args of [{session_id:listed.id},{session_id:id},{query:listed.title}]) {
  const brief=await rpc('session_brief',args);assert(brief.found);assert.equal(brief.session.session_id,id);assert.equal(brief.history_state,'available');assert(brief.transcript.length);
 }
 for(const session_id of [listed.id,id])assert((await rpc('read_session',{session_id})).messages.length);
 if(process.env.VERIFY_TRACE==='1') {
  await rpc('read_session',{session_id:'ses_trace_missing_'+randomBytes(12).toString('hex')},'handler');
  await rpc('read_session',{session_id:42},'input_validation');
  let calls=[];
  const deadline=Date.now()+10000;
  do {
   const response=await fetch(base+'/v1/timings?hours=1',{headers:{authorization:`Bearer ${token}`},signal:AbortSignal.timeout(10000)});assert.equal(response.status,200);
   calls=(await response.json()).calls;
   if(observations.every(o=>calls.some(c=>c.request_id===o.request_id)))break;
   await new Promise(resolve=>setTimeout(resolve,250));
  }while(Date.now()<deadline);
  for(const observation of observations) {
   const record=calls.find(c=>c.request_id===observation.request_id);assert(record,'Trace must be durably visible');
   for(const [key,value] of Object.entries(observation))assert.equal(record[key],value);
   if(record.failure_stage!=='input_validation')assert(record.trace_in_body);
  }
  console.log(`LIVE TRACE PASS: ${observations.length} HTTP/MCP IDs and exact response fingerprints match retained logs`);
 }
 if(process.env.CAPTURE_PATH) {
  const dir=homedir()+'/.local/state/agentview/dashboard-snapshots';
  const files=await Promise.all((await readdir(dir)).filter(n=>n.endsWith('.json')).map(async n=>({path:dir+'/'+n,mtime:(await stat(dir+'/'+n)).mtimeMs})));
  files.sort((a,b)=>b.mtime-a.mtime);
  let snapshot;
  for(const file of files){const candidate=JSON.parse(await readFile(file.path,'utf8'));if(candidate.sessions.some(s=>s.id===listed.id)){snapshot=candidate;break;}}
  assert(snapshot,'No local dashboard capture contains the listed target');
  snapshot.sessions=snapshot.sessions.filter(s=>s.id===listed.id);assert.equal(snapshot.sessions.length,1);
  // Group metadata can name unrelated projects even after filtering sessions.
  snapshot.groups=(snapshot.groups??[]).filter(g=>[snapshot.sessions[0].group_key,snapshot.sessions[0].directory_id].includes(g.key));
  const scope=[owner,source.device_id,source.database_epoch,id];
  const session=(await db.query('SELECT * FROM av_sessions WHERE owner_id=$1 AND device_id=$2 AND database_epoch=$3 AND session_id=$4',scope)).rows[0];assert(session);
  const messages=(await db.query('SELECT * FROM av_messages WHERE owner_id=$1 AND device_id=$2 AND database_epoch=$3 AND session_id=$4 AND generation=$5 ORDER BY message_order',[...scope,session.generation])).rows;
  await writeFile(process.env.CAPTURE_PATH,JSON.stringify({snapshot,session,messages}),{mode:0o600});
  console.log(JSON.stringify({capture_messages:messages.length}));
 }
 console.log('LIVE SESSION DETAIL PASS (read-only; no send or approval)');
} finally {await db.query('DELETE FROM av_credentials WHERE token_hash=$1',[hash]);await db.close();}

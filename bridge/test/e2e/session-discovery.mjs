/** Deployed Worker check for named discovery and last-observed dashboard review.
 * Synthetic cloud-only source like tool-contracts.mjs; tokens are revoked and rows removed on every exit path.
 */
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {randomUUID,randomBytes} from 'node:crypto';
import {openDatabase} from '../../private/database.mjs';
import {digest} from '../../sync/projection.mjs';
const base='https://agentvoice-private.moritzw.workers.dev',owner='wallawitsch@gmail.com';
const device='discovery_'+randomUUID().replaceAll('-',''),epoch=randomUUID().replaceAll('-','');
const reader=randomBytes(32).toString('base64url');let writer,db,timer,refreshChain=Promise.resolve(),failedRefresh;
const source=[owner,device,epoch];
const LIVE=['ses_'+device+'_live','Dating coach live'],PAUSED=['ses_'+device+'_paused','Draft dating texts and schedule dates'],HIDDEN=['ses_'+device+'_hidden','Hidden match planner'];
const statuses=[{session_id:LIVE[0],status:'done',reason:null,updated_at:100,can_message:true,last_user_message_id:null,attention_assessed:true,top_level:true,last_user_ms:Date.now(),directory:'/fixtures/live'}];
const row=(s,category,directory)=>({id:'opencode:host:'+s[0],session_id:s[0],title:s[1],provider:'OpenCode',directory,directory_id:'cwd:'+directory,directory_path:directory,directory_label:directory,category,group_key:'state:'+category,listed:true});
async function post(path,token,body){
 const response=await fetch(base+path,{method:'POST',headers:{'Content-Type':'application/json',...(token?{authorization:`Bearer ${token}`}:{})},body:JSON.stringify(body),signal:AbortSignal.timeout(35_000)});
 if(!response.ok)throw new Error(`Fixture HTTP ${response.status} at ${path}`);return response.json();
}
const publish=captured_at=>post('/v1/connector/runtime',writer,{available:true,partial:false,truncated:false,statuses,
 owner_view:{scope:'paired_owner',version:1,capture_id:'owner:'+device,captured_at,partial:false,
  sessions:[row(LIVE,'task_done','/fixtures/live'),row(PAUSED,'paused','/Users/m')].map(({group_key,listed,...rest})=>rest)}});
const refresh=()=>refreshChain=refreshChain.then(async()=>{await post('/v1/connector/checked',writer,{});await publish(Date.now());});
async function rpc(name,args){
 if(failedRefresh)throw failedRefresh;
 const response=await fetch(base+'/mcp',{method:'POST',headers:{authorization:`Bearer ${reader}`,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}}),signal:AbortSignal.timeout(35_000)});
 assert.equal(response.status,200);const body=await response.json();
 assert(!body.result?.isError,body.result?.content?.[0]?.text);return JSON.parse(body.result.content[0].text);
}
try{
 const url=execFileSync('neonctl',['connection-string','--project-id','frosty-pond-48075355','--role-name','neondb_owner','--pooled'],{encoding:'utf8',timeout:30_000}).trim();db=await openDatabase(url);
 const primary=(await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0];assert(primary&&primary.device_id!==device);
 const pairing=await post('/pair/start',null,{device_id:device,database_epoch:epoch,label:'Disposable session discovery fixture'});
 await db.query('UPDATE av_pairings SET approved=true WHERE code_hash=$1 AND device_id=$2',[await digest(pairing.device_code),device]);
 writer=(await post('/pair/token',null,{device_code:pairing.device_code})).access_token;assert(writer);
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(reader),...source,'read',Date.now()+30*60_000,'history:read messages:send']);
 const msgs=text=>[{id:'m1',role:'user',order:1,created_at:1,updated_at:1,text:'Please help.'},{id:'m2',role:'assistant',order:2,created_at:2,updated_at:2,text}];
 for(const [s,text] of [[LIVE,'Coaching notes.'],[PAUSED,'Here are drafts for Alexis.'],[HIDDEN,'Match schedule planned.']])
  await post('/v1/sync/batches',writer,{version:1,batch_id:'batch_'+s[0],session_id:s[0],kind:'baseline',from:0,through:100,upload_id:'gen_'+s[0],chunk:0,complete:true,session:{title:s[1],archived:false,deleted:false,visible_before:null},messages:msgs(text),delete_ids:[]});
 await refresh();timer=setInterval(()=>{refresh().catch(error=>{failedRefresh=error;});},1500);
 const ids=r=>r.sessions.map(s=>s.session_id);
 const visible=await rpc('list_visible_sessions',{});assert(!JSON.stringify(visible).includes(PAUSED[0]),'default visible list excludes Paused');
 const dating=await rpc('list_sessions',{query:'dating',view:'all',limit:30});
 assert(ids(dating).includes(PAUSED[0]),'list_sessions(query=dating) finds the Paused session');
 assert.equal(dating.sessions.find(s=>s.session_id===PAUSED[0]).listing,'paused');
 assert(ids(dating).includes(LIVE[0]));
 const match=await rpc('list_sessions',{query:'match',view:'all',limit:30});
 assert.equal(match.sessions.find(s=>s.session_id===HIDDEN[0])?.listing,'history_only');
 assert((await rpc('search_history',{query:'Alexis',limit:5})).matches.some(m=>m.session_id===PAUSED[0]));
 const withPaused=await rpc('list_visible_sessions',{include_scheduled_and_paused:true});
 assert(JSON.stringify(withPaused).includes(PAUSED[0]));
 const brief=await rpc('session_brief',{query:'dating texts'});
 assert.equal(brief.found,true);assert.equal(brief.session.session_id,PAUSED[0]);assert.equal(brief.session.listing,'paused');assert.equal(brief.send_params.session_id,PAUSED[0]);
 const previousTitle=LIVE[1];LIVE[1]='Renamed synthetic dashboard review';await refresh();
 const renamed=await rpc('session_brief',{query:LIVE[1]});
 assert.equal(renamed.found,true);assert.equal(renamed.session.session_id,LIVE[0]);
 for(const session_id of [LIVE[0],'opencode:host:'+LIVE[0]]) {
  assert.equal((await rpc('session_brief',{session_id})).session.title,LIVE[1]);
  assert.equal((await rpc('read_session',{session_id})).messages.at(-1).text,'Coaching notes.');
 }
 LIVE[1]=previousTitle;await refresh();
 const recent=await rpc('list_sessions',{});assert(!ids(recent).includes(PAUSED[0]));assert.equal(recent.off_list.paused,1);
 clearInterval(timer);timer=null;await refreshChain;
 await publish(Date.now()-11*60_000);
 const retained=await rpc('list_visible_sessions',{});
 assert.equal(retained.snapshot_state,'stale');assert.equal(retained.counts.total,1);assert.equal(retained.warning,undefined);
 const next=await rpc('next_visible_session',{});
 assert.equal(next.snapshot_state,'stale');assert.equal(next.candidate.id,'opencode:host:'+LIVE[0]);
 const stale=await rpc('session_brief',{session_id:next.candidate.id});
 assert.equal(stale.data_age.snapshot_state,'stale');assert.equal(stale.data_age.caveat,null);
 assert.equal(stale.history_state,'available');assert.equal(stale.transcript.at(-1).text,'Coaching notes.');assert(stale.send_params);
 const reply={...stale.send_params,operation_id:'stale_review_fixture',text:'Synthetic review reply. Do not run a model.'};
 const saved=await rpc('send_session_message',reply);
 assert.equal(saved.enqueued,true);assert.equal((await rpc('send_session_message',reply)).message_id,saved.message_id);
 const remaining=await rpc('next_visible_session',{});
 assert.equal(remaining.state,'exhausted');assert.equal(remaining.snapshot_state,'stale');assert.equal(remaining.coverage.held.reply,1);
 const status=await rpc('message_status',{operation_id:reply.operation_id});
 assert.equal(status.status,'queued');assert.equal(status.delivery_confirmed,false);
 console.log('SESSION DISCOVERY AND STALE REVIEW PASS on the deployed Worker.');
}catch(error){console.error(error.message);process.exitCode=1;}
finally{
 if(timer)clearInterval(timer);await refreshChain.catch(()=>{});
 for(const token of [reader,writer].filter(Boolean))await fetch(base+'/revoke',{method:'POST',body:new URLSearchParams({token}),signal:AbortSignal.timeout(30_000)}).catch(()=>{});
 if(db){
  let clean=true;
  for(const table of ['av_staged_deletes','av_messages','av_baselines','av_receipts','av_sessions','av_outbox','av_starts','av_credentials'])try{await db.query(`DELETE FROM ${table} WHERE owner_id=$1 AND device_id=$2 AND database_epoch=$3`,source);}catch{clean=false;}
  try{await db.query('DELETE FROM av_pairings WHERE device_id=$1 AND database_epoch=$2',[device,epoch]);}catch{clean=false;}
  if(!clean){console.error('Synthetic fixture cleanup was incomplete');process.exitCode=1;}else console.log('Synthetic fixture grants and database rows removed.');
  await db.close();
 }
}
process.exit(process.exitCode??0);

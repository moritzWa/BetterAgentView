/** Deployed review-queue regression. Disposable cloud-only source, no production
 * owner-source switch, sends or native changes. All grants and rows removed.
 */
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {spawn} from 'node:child_process';
import {mkdtemp,mkdir,readFile,writeFile,rm} from 'node:fs/promises';
import {homedir,tmpdir} from 'node:os';
import {join} from 'node:path';
import {randomUUID,randomBytes} from 'node:crypto';
import {openDatabase} from '../../private/database.mjs';
import {digest} from '../../sync/projection.mjs';
const base=process.env.BASE??'https://agentvoice-private.moritzw.workers.dev',owner='wallawitsch@gmail.com';
const device='review_'+randomUUID().replaceAll('-',''),epoch=randomUUID().replaceAll('-','');
const reader=randomBytes(32).toString('base64url');let writer,db,timer,refreshChain=Promise.resolve(),failedRefresh;
const source=[owner,device,epoch],directory='/fixtures/owner-review';
let statuses=[];
const cases=[
 ['decision','needs_input','Watching the checks. Choose A or B?','decision'],
 ['task','task_done','Implemented and tested the fix. Wider rollout verification continues.','completed_work'],
 ['project','project_done','Merged, verified and cleaned up. No action needed.','completed_work'],
 ['unhappy customer review','needs_input','The comparison remains running and watched; no action needed.',null],
 ['claude mcp usage limit','needs_input','CI also caught worker-loading and test-isolation issues. Those fixes are under verification before the next push.',null],
 ['ongoing','working','The tests are running.',null],
 ['stale done','task_done','The fix is not done. Verification is still running. Nothing needed from you.',null],
 ['automatic blocker','needs_input','Blocked on CI. The watcher will resume automatically when it passes.',null],
].map(([title,category,text,reason],i)=>({title,category,text,reason,session_id:'ses_'+device+'_'+i}));
const rows=cases.map(({title,category,session_id})=>({title,category,session_id,id:'opencode:host:'+session_id,provider:'OpenCode',directory,directory_id:'cwd:'+directory,directory_path:directory,directory_label:directory}));
async function post(path,token,body){
 const response=await fetch(base+path,{method:'POST',headers:{'Content-Type':'application/json',...(token?{authorization:`Bearer ${token}`}:{})},body:JSON.stringify(body),signal:AbortSignal.timeout(35000)});
 assert(response.ok,'Fixture HTTP '+response.status+' at '+path);return response.json();
}
const refresh=()=>refreshChain=refreshChain.then(async()=>{
 await post('/v1/connector/checked',writer,{});
 await post('/v1/connector/runtime',writer,{available:true,partial:false,truncated:false,statuses,owner_view:{scope:'paired_owner',version:1,capture_id:'review:'+device,captured_at:Date.now(),partial:false,sessions:rows}});
});
async function rpc(name,args={}){
 if(failedRefresh)throw failedRefresh;
 const response=await fetch(base+'/mcp',{method:'POST',headers:{authorization:`Bearer ${reader}`,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}}),signal:AbortSignal.timeout(35000)});
 assert.equal(response.status,200);const body=await response.json();assert(!body.result?.isError,body.result?.content?.[0]?.text);return JSON.parse(body.result.content[0].text);
}
async function openCodeReview(){
 assert(process.env.OPENCODE_SMOKE_BIN,'Set OPENCODE_SMOKE_BIN to the native executable, not a launcher that overwrites XDG isolation');
 const dir=await mkdtemp(join(tmpdir(),'bav-review-runner-'));
 try {
  const data=join(dir,'data/opencode'),config=join(dir,'config/opencode');
  await mkdir(data,{recursive:true});await mkdir(config,{recursive:true});
  const auth=JSON.parse(await readFile(join(process.env.XDG_DATA_HOME??join(homedir(),'.local/share'),'opencode/auth.json'),'utf8'));
  if(process.env.OPENCODE_SMOKE_CODEX_AUTH){
   const {tokens}=JSON.parse(await readFile(process.env.OPENCODE_SMOKE_CODEX_AUTH,'utf8'));
   const {exp}=JSON.parse(Buffer.from(tokens.access_token.split('.')[1],'base64url').toString());
   assert(exp*1000>Date.now(),'Codex smoke credential expired');
   auth.openai={type:'oauth',access:tokens.access_token,refresh:tokens.refresh_token,expires:exp*1000,accountId:tokens.account_id};
  }
  assert(auth.openai,'OpenCode runner requires an authenticated OpenAI provider');
  await writeFile(join(data,'auth.json'),JSON.stringify({openai:auth.openai}),{mode:0o600});
  await writeFile(join(config,'opencode.json'),JSON.stringify({model:{providerID:'openai',model:'gpt-6.1-sol'},plugins:[],mcp:{servers:{bav_review:{type:'remote',url:base+'/mcp',oauth:false,codemode:false,headers:{Authorization:'Bearer {env:BAV_REVIEW_TOKEN}'}}}}}));
  const prompt='This is a read-only MCP regression. Call bav_review next_visible_session for '+directory+'. Review the returned decision, then Task Done, then Project Done, preserving cumulative reviewed_keys on every call. Stop only on exhausted. Never send, start, hide, or use other tools. Report the three titles and exhaustion. Routine monitoring and fixes under verification must not be presented. The source is disposable and isolated.';
  const result=await new Promise((resolve,reject)=>{
   const env={...Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith('OPENCODE_')&&!k.startsWith('XDG_')&&!k.startsWith('CLAUDE_'))),OPENCODE_CONFIG_DIR:config,XDG_CONFIG_HOME:join(dir,'config'),XDG_DATA_HOME:join(dir,'data'),XDG_STATE_HOME:join(dir,'state'),XDG_CACHE_HOME:join(dir,'cache'),BAV_REVIEW_TOKEN:reader};
   const child=spawn(process.env.OPENCODE_SMOKE_BIN,['--standalone','run','--archived','--model','openai/gpt-6.1-sol','--format','json',prompt],{cwd:dir,env,stdio:['ignore','pipe','pipe']});
   let output='';child.stdout.on('data',b=>{output+=b;});child.stderr.on('data',b=>{output+=b;});
   const deadline=setTimeout(()=>child.kill('SIGTERM'),180000);
   child.on('error',reject);child.on('close',code=>{clearTimeout(deadline);resolve({code,output});});
  });
  assert.equal(result.code,0,'Isolated OpenCode runner failed: '+result.output.slice(-2500).replaceAll(reader,'[redacted]'));
  assert((result.output.match(/next_visible_session/g)??[]).length>=4,'Runner did not walk the review queue');
  assert.match(result.output,/exhausted/);
  assert.match(result.output,/completed_work/);
  for(const c of cases)assert.equal(result.output.includes(c.session_id),Boolean(c.reason),'OpenCode review membership: '+c.title);
  assert.doesNotMatch(result.output,/"isError":true/);
  console.log('ISOLATED OPENCODE READ-ONLY REVIEW PASS');
 } finally {await rm(dir,{recursive:true,force:true});}
}
try{
 const url=execFileSync('neonctl',['connection-string','--project-id','frosty-pond-48075355','--role-name','neondb_owner','--pooled'],{encoding:'utf8',timeout:30_000}).trim();db=await openDatabase(url);
 const primary=(await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0];assert(primary&&primary.device_id!==device);
 const pairing=await post('/pair/start',null,{device_id:device,database_epoch:epoch,label:'Disposable session discovery fixture'});
 await db.query('UPDATE av_pairings SET approved=true WHERE code_hash=$1 AND device_id=$2',[await digest(pairing.device_code),device]);
 writer=(await post('/pair/token',null,{device_code:pairing.device_code})).access_token;assert(writer);
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(reader),...source,'read',Date.now()+30*60_000,'history:read']);
 for(const c of cases)await post('/v1/sync/batches',writer,{version:1,batch_id:c.session_id,session_id:c.session_id,kind:'baseline',from:0,through:100,upload_id:c.session_id,chunk:0,complete:true,session:{title:c.title,archived:false,deleted:false,visible_before:null},messages:[{id:'m1',role:'user',order:1,created_at:1,updated_at:1,text:'Fix the requested behavior.'},{id:'m2',role:'assistant',order:2,created_at:2,updated_at:2,text:c.text}],delete_ids:[]});
 await refresh();timer=setInterval(()=>refresh().catch(e=>{failedRefresh=e;}),10000);
 const reviewed_keys=[];
 for(const c of cases.filter(c=>c.reason)){
  const {candidate}=await rpc('next_visible_session',{directory,reviewed_keys});
  assert.equal(candidate?.id,'opencode:host:'+c.session_id);assert.equal(candidate.review_reason,c.reason);
  reviewed_keys.push(candidate.review_key);await refresh();
 }
 const end=await rpc('next_visible_session',{directory,reviewed_keys});assert.equal(end.state,'exhausted');assert.equal(end.coverage.deferred.monitors,4);
 assert.equal((await rpc('list_visible_sessions',{directory,reviewed_keys})).counts.total,0);
 assert.equal((await rpc('list_visible_sessions',{directory,inventory:true})).counts.total,cases.length);
 statuses=[{session_id:cases[1].session_id,status:'needs_you',reason:'approval',updated_at:Date.now(),can_message:true,last_user_message_id:'m1',attention_assessed:true,top_level:true,directory}];await refresh();
 const approval=await rpc('next_visible_session',{directory,reviewed_keys});assert.equal(approval.candidate.id,'opencode:host:'+cases[1].session_id);assert.equal(approval.candidate.blocker,'approval');assert(!reviewed_keys.includes(approval.candidate.review_key));
 reviewed_keys.push(approval.candidate.review_key);await refresh();assert.equal((await rpc('next_visible_session',{directory,reviewed_keys})).state,'exhausted');
 statuses=[];await refresh();
 // A changed assistant turn reopens only that item, without losing earlier keys.
 const c=cases[0];await post('/v1/sync/batches',writer,{version:1,batch_id:'revised',session_id:c.session_id,kind:'delta',from:100,through:110,session:{title:c.title,archived:false,deleted:false,visible_before:null},messages:[{id:'m3',role:'assistant',order:3,created_at:3,updated_at:3,text:'Please approve option C.'}],delete_ids:[]});
 const reopened=await rpc('next_visible_session',{directory,reviewed_keys});assert.equal(reopened.candidate.id,'opencode:host:'+c.session_id);assert(!reviewed_keys.includes(reopened.candidate.review_key));
 reviewed_keys.push(reopened.candidate.review_key);assert.equal((await rpc('next_visible_session',{directory,reviewed_keys})).state,'exhausted');
 console.log('LIVE OWNER REVIEW PRIORITY PASS: decisions, Task Done, Project Done; both reported false positives deferred; refresh dedup and new-turn reopening verified.');
 if(process.env.OPENCODE_SMOKE==='1')await openCodeReview();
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


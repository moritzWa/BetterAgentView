/** Run only AFTER parent deployment notification, in the host bridge directory.
 * BAV_STARTQA_DEPLOY_APPROVED=1 STARTQA_TEST_SPACE=local:profile-proof-pb9z
 * node test/e2e/start-conflict-remote.mjs
 * Real native runner remote MCP, never the production-owner grant.
 */
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {randomUUID,randomBytes} from 'node:crypto';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {openDatabase} from '../../private/database.mjs';
import {digest} from '../../sync/projection.mjs';

assert.equal(process.env.BAV_STARTQA_DEPLOY_APPROVED,'1','Wait for the parent deployment notification');
const space=process.env.STARTQA_TEST_SPACE;
assert(['local:profile-proof-pb9z','local:getapp-dec15-lonf'].includes(space),'Use only the approved headless Space');
const stage=process.env.STARTQA_STAGE;
assert(/^\/tmp\/startqa-[A-Za-z0-9-]+$/.test(stage??''),'Unique owned staging path required');
const base='https://agentvoice-private.moritzw.workers.dev',owner='wallawitsch@gmail.com';
const device='startqa_remote_'+randomUUID().replaceAll('-',''),epoch=randomUUID().replaceAll('-','');
const reader=randomBytes(32).toString('base64url'),source=[owner,device,epoch];
let writer,db,primary,folder;
function cua(args){return execFileSync('cua',args,{stdio:'inherit',timeout:600_000});}
async function post(path,token,body){
 const response=await fetch(base+path,{method:'POST',headers:{'Content-Type':'application/json',...(token?{authorization:'Bearer '+token}:{})},body:JSON.stringify(body),signal:AbortSignal.timeout(35000)});
 assert(response.ok,'Fixture HTTP '+response.status+' at '+path);return response.json();
}
try{
 const url=execFileSync('neonctl',['connection-string','--project-id','frosty-pond-48075355','--role-name','neondb_owner','--pooled'],{encoding:'utf8',timeout:30000}).trim();
 db=await openDatabase(url);
 primary=(await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0];
 assert(primary&&primary.device_id!==device);
 const pairing=await post('/pair/start',null,{device_id:device,database_epoch:epoch,label:'Disposable native start conflict acceptance'});
 await db.query('UPDATE av_pairings SET approved=true WHERE code_hash=$1 AND device_id=$2',[await digest(pairing.device_code),device]);
 writer=(await post('/pair/token',null,{device_code:pairing.device_code})).access_token;assert(writer);
 const expires_at=Date.now()+30*60_000;
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[await digest(reader),...source,'read',expires_at,'history:read messages:send']);
 folder=await mkdtemp(join(process.env.TMPDIR??'/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode','startqa-remote-'));
 const file=join(folder,'credentials.json');
 await writeFile(file,JSON.stringify({endpoint:base,device_id:device,database_epoch:epoch,reader_token:reader,writer_token:writer,primary_source:primary,expires_at}),{mode:0o600});
 cua(['sandbox','cp',file,space+':'+stage+'/remote-credentials.json']);
 cua(['sandbox','exec','--timeout','0',space,'--',`chmod 600 ${stage}/remote-credentials.json; STARTQA_STAGE=${stage} STARTQA_CREDENTIALS=${stage}/remote-credentials.json STARTQA_VARIANT=deployed python3 ${stage}/bridge/test/e2e/start-conflict-native.py > ${stage}/evidence/remote.log 2>&1; result=$?; cat ${stage}/evidence/remote.log; exit $result`]);
 assert.deepEqual((await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0],primary);
 console.log('PASS isolated native remote start correctness; production primary unchanged');
}finally{
 // Revoke all credentials even when the native script failed.
 for(const token of [reader,writer].filter(Boolean))await fetch(base+'/revoke',{method:'POST',body:new URLSearchParams({token}),signal:AbortSignal.timeout(30000)}).catch(()=>{});
 if(db){
  let clean=true;
  for(const table of ['av_staged_deletes','av_messages','av_baselines','av_receipts','av_sessions','av_outbox','av_starts','av_credentials']){
   try{await db.query(`DELETE FROM ${table} WHERE owner_id=$1 AND device_id=$2 AND database_epoch=$3`,source);}catch{clean=false;}
  }
  try{await db.query('DELETE FROM av_pairings WHERE device_id=$1 AND database_epoch=$2',[device,epoch]);}catch{clean=false;}
  try{assert.deepEqual((await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0],primary);}catch{clean=false;}
  await db.close();
  if(!clean)process.exitCode=1;
  console.log(clean?'CLEANUP synthetic grants/rows removed; primary source unchanged':'FAIL fixture cleanup or primary-source verification');
 }
 try{cua(['sandbox','exec',space,'--',`rm -f ${stage}/remote-credentials.json`]);}finally{if(folder)await rm(folder,{recursive:true,force:true});}
}
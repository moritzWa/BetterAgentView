/** Linux-only full Worker -> native connector -> native OpenCode E2E.
 * STARTQA_STAGE=/tmp/startqa-... STARTQA_VARIANT=candidate node this-file
 * Baseline uses a stage copy of bridge/private from the parent branch base.
 * PGlite PostgreSQL and deterministic model are explicitly fixture components.
 */
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {readFile,writeFile,mkdir} from 'node:fs/promises';
import {createServer} from 'node:https';
import {spawn} from 'node:child_process';
import {PGlite} from '@electric-sql/pglite';
const stage=process.env.STARTQA_STAGE, variant=process.env.STARTQA_VARIANT??'candidate';
assert(process.platform==='linux'&&stage?.startsWith('/tmp/startqa-'));
assert(['baseline','candidate'].includes(variant));
const base=variant==='baseline'?stage+'/baseline/bridge':stage+'/bridge';
const {application}=await import(base+'/private/worker.mjs');
const {OWNER}=await import(base+'/private/auth.mjs');
const {WakeGate,gateClient}=await import(base+'/private/gate.mjs');
const {digest}=await import(base+'/sync/projection.mjs');
const db=new PGlite();
for(const name of ['sync','private'])await db.exec(await readFile(base+'/'+name+'/schema.sql','utf8'));
const app=application({database:async()=>({query:(...args)=>db.query(...args),transaction:fn=>db.transaction(fn),close:async()=>{}})});
const memory=new Map();
const storage={get:async key=>Array.isArray(key)?new Map(key.filter(k=>memory.has(k)).map(k=>[k,structuredClone(memory.get(k))])):structuredClone(memory.get(key)),
put:async(key,value)=>{for(const [k,v]of typeof key==='object'?Object.entries(key):[[key,value]])memory.set(k,structuredClone(v));},
delete:async key=>memory.delete(key),transaction:async fn=>fn(storage)};
const gate=new WakeGate({storage}),GATE={idFromName:x=>x,get:()=>({fetch:(url,init)=>gate.fetch(new Request(url,init))})};
const endpoint='https://127.0.0.1:32744', device_id='startqa_local',database_epoch='fixture';
const credentials={endpoint,device_id,database_epoch,expires_at:Date.now()+3600000};
for(const [audience,scopes,key] of [['read','history:read messages:send','reader_token'],['sync','history:sync messages:deliver','writer_token']]){
 const token=randomBytes(32).toString('base64url'),token_hash=await digest(token);
 credentials[key]=token;
 await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[token_hash,OWNER,device_id,database_epoch,audience,credentials.expires_at,scopes]);
 if(audience==='sync')await gateClient(GATE,OWNER).enroll({token_hash,owner_id:OWNER,device_id,database_epoch,expires_at:credentials.expires_at});
}
await mkdir(stage+'/evidence',{recursive:true});
await writeFile(stage+'/credentials.json',JSON.stringify(credentials),{mode:0o600});
const server=createServer({key:await readFile(stage+'/key.pem'),cert:await readFile(stage+'/cert.pem')},async(req,res)=>{
 try{
  const chunks=[];for await(const chunk of req)chunks.push(chunk);
  const response=await app.fetch(new Request(endpoint+req.url,{method:req.method,headers:req.headers,...(req.method==='POST'?{body:Buffer.concat(chunks)}:{})}),{ISSUER:endpoint,GATE,DATABASE_URL:'fixture'});
  res.writeHead(response.status,Object.fromEntries(response.headers));res.end(Buffer.from(await response.arrayBuffer()));
 }catch(error){res.writeHead(500);res.end(String(error));}
});
try{
 await new Promise((resolve,reject)=>server.once('error',reject).listen(32744,'127.0.0.1',resolve));
 const child=spawn('python3',[stage+'/bridge/test/e2e/start-conflict-native.py'],{stdio:'inherit',env:{...process.env,STARTQA_CREDENTIALS:stage+'/credentials.json',STARTQA_VARIANT:variant}});
 assert.equal(await new Promise((resolve,reject)=>child.once('error',reject).once('exit',resolve)),0);
}finally{
 if(server.listening){const closed=new Promise(r=>server.close(r));server.closeAllConnections();await closed;}
 await db.close();
}

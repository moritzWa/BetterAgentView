// Disposable Linux Space only. This Worker has a process-local Durable Object store.
import assert from 'node:assert/strict';
import {randomBytes,randomUUID} from 'node:crypto';
import {readFile,writeFile} from 'node:fs/promises';
import {createServer} from 'node:https';
import {spawn} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {Pool} from 'pg';
import {application} from '../../private/worker.mjs';
import {OWNER} from '../../private/auth.mjs';
import {WakeGate,gateClient} from '../../private/gate.mjs';
import {digest} from '../../sync/projection.mjs';

await readFile('/tmp/bav-hidden-e2e-disposable-space');
const url=new URL(process.env.OUTBOUND_QUEUE_TEST_DATABASE_URL);
assert.equal(url.hostname,'127.0.0.1');assert.equal(url.pathname,'/outbound_queue_e2e');
const schema='queue_native_'+randomUUID().replaceAll('-','');
const pool=new Pool({connectionString:url.href,options:'-c search_path='+schema+' -c statement_timeout=5000'});
const database=async()=>{
  const client=await pool.connect();
  const db={close:()=>client.release(),query:(sql,args)=>client.query(sql,args),transaction:async fn=>{
    await client.query('BEGIN');try {const result=await fn(db);await client.query('COMMIT');return result;}
    catch(error){await client.query('ROLLBACK');throw error;}
  }};return db;
};
const app=application({database});
const memory=new Map();
const storage={get:async key=>Array.isArray(key)?new Map(key.filter(k=>memory.has(k)).map(k=>[k,structuredClone(memory.get(k))])):structuredClone(memory.get(key)),
  put:async(key,value)=>{for(const [k,v] of typeof key==='object'?Object.entries(key):[[key,value]])memory.set(k,structuredClone(v));},
  delete:async key=>memory.delete(key),transaction:async fn=>fn(storage)};
const gate=new WakeGate({storage});
const GATE={idFromName:x=>x,get:()=>({fetch:(url,init)=>gate.fetch(new Request(url,init))})};
const origin='https://127.0.0.1:31844';
const server=createServer({key:await readFile('/tmp/key.pem'),cert:await readFile('/tmp/cert.pem')},async(req,res)=>{
  try {
    const chunks=[];for await(const chunk of req)chunks.push(chunk);
    const response=await app.fetch(new Request(origin+req.url,{method:req.method,headers:req.headers,
      ...(req.method==='POST'?{body:Buffer.concat(chunks)}:{})}),{ISSUER:origin,GATE,DATABASE_URL:'local-test'});
    res.writeHead(response.status,Object.fromEntries(response.headers));res.end(Buffer.from(await response.arrayBuffer()));
  } catch(error){res.writeHead(500);res.end(String(error));}
});
try {
  await pool.query('CREATE SCHEMA '+schema);
  for(const name of ['sync','private'])await pool.query(await readFile(new URL('../../'+name+'/schema.sql',import.meta.url),'utf8'));
  const expiry=Date.now()+3600_000;
  for(const [audience,scopes,path] of [['read','history:read messages:send','reader'],['sync','history:sync messages:deliver','connector']]){
    const token=randomBytes(32).toString('base64url');const token_hash=await digest(token);
    await pool.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES ($1,$2,$3,$4,$5,$6,$7)',[token_hash,OWNER,'main','fixture',audience,expiry,scopes]);
    if(audience==='sync')await gateClient(GATE,OWNER).enroll({token_hash,owner_id:OWNER,device_id:'main',database_epoch:'fixture',expires_at:expiry});
    await writeFile('/tmp/qa-'+path+'.token',token,{mode:0o600});
  }
  await new Promise((resolve,reject)=>server.once('error',reject).listen(31844,'127.0.0.1',resolve));
  const nativeTest=process.env.BAV_DIRECTORY_TEST==='1'?'directory-start-native.py':'outbound-queue-native.py';
  const p=spawn('python3',[fileURLToPath(new URL('./'+nativeTest,import.meta.url))],{stdio:'inherit'});
  assert.equal(await new Promise((resolve,reject)=>p.once('error',reject).once('exit',resolve)),0);
} finally {
  if(server.listening){const closed=new Promise(r=>server.close(r));server.closeAllConnections();await closed;}
  try{await pool.query('DROP SCHEMA IF EXISTS '+schema+' CASCADE');}finally{await pool.end();}
}

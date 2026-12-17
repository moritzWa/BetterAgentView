// Operator-only, deterministic read probe. Never pass this primary-source
// credential to a model or a disposable OpenCode runner. No session mutations.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {openDatabase} from '../../private/database.mjs';
import {digest} from '../../sync/projection.mjs';

const base=process.env.BASE??'https://agentvoice-private.moritzw.workers.dev';
const owner='wallawitsch@gmail.com',token=randomBytes(32).toString('base64url');
const samples=Number(process.env.SAMPLES??10),results={};
assert(Number.isSafeInteger(samples)&&samples>0&&samples<=30);
const stats=xs=>{const sorted=xs.toSorted((a,b)=>a-b);return Object.fromEntries([['p50',.5],['p95',.95],['max',1]].map(([key,p])=>[key,Math.round(sorted[Math.ceil(sorted.length*p)-1])]));};
let db,hash;
try{
  const url=execFileSync('neonctl',['connection-string','--project-id','frosty-pond-48075355','--role-name','neondb_owner','--pooled'],{encoding:'utf8',timeout:30000}).trim();
  db=await openDatabase(url,{reviewRead:true});
  const source=(await db.query('SELECT device_id,database_epoch FROM av_owner_source WHERE owner_id=$1',[owner])).rows[0];
  assert(source);
  hash=await digest(token);
  await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',
    [hash,owner,source.device_id,source.database_epoch,'read',Date.now()+5*60_000,'history:read']);
  for(let i=0;i<samples;i++)for(const tool of ['next_visible_session','list_visible_sessions']){
    const start=performance.now();
    const response=await fetch(base+'/mcp',{method:'POST',headers:{authorization:'Bearer '+token,'Content-Type':'application/json',Accept:'application/json, text/event-stream'},
      body:JSON.stringify({jsonrpc:'2.0',id:i+1,method:'tools/call',params:{name:tool,arguments:{}}}),signal:AbortSignal.timeout(15000)});
    assert.equal(response.status,200);
    const rpc=await response.json(),elapsed=performance.now()-start;
    assert.equal(rpc.id,i+1);assert(!rpc.error&&!rpc.result.isError,'deployed review returned an error');
    if(process.env.REQUIRE_READ_AUDIT==='1')assert.match(response.headers.get('X-Request-Id')??'',/^[0-9a-f-]{36}$/);
    const value=JSON.parse(rpc.result.content[0].text);
    if(tool==='next_visible_session'){
      assert(['ready','exhausted','unavailable'].includes(value.state));
      assert(value.state==='ready'?typeof value.candidate?.id==='string':value.candidate===null);
    }else assert(Array.isArray(value.directories));
    (results[tool]??=[]).push(elapsed);
  }
  console.log(JSON.stringify({samples_per_tool:samples,latency_ms:Object.fromEntries(Object.entries(results).map(([tool,xs])=>[tool,stats(xs)])),
    read_only:true,limitations:'Real deployed Worker, Neon and installed owner source; deterministic HTTP client, not ChatGPT Voice. No injected production outages.'},null,2));
}finally{
  if(db&&hash)await db.query('DELETE FROM av_credentials WHERE token_hash=$1',[hash]);
  await db?.close();
}

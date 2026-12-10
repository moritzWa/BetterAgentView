// Real HTTP MCP client, Worker, PostgreSQL and connector API. The native
// connector is driven at the lease/ACK boundary without a Mac or paid model.
import test from 'node:test';
import assert from 'node:assert/strict';
import {randomBytes,randomUUID} from 'node:crypto';
import {readFile} from 'node:fs/promises';
import {createServer} from 'node:http';
import {Pool} from 'pg';
import {Client} from '@modelcontextprotocol/sdk/client/index.js';
import {StreamableHTTPClientTransport} from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import {application} from '../../private/worker.mjs';
import {OWNER} from '../../private/auth.mjs';
import {WakeGate,gateClient} from '../../private/gate.mjs';
import {digest} from '../../sync/projection.mjs';
import {routes} from '../../contracts/contract.mjs';

test('outbound queue over MCP and concurrent PostgreSQL',{timeout:30_000},async t=>{
  const url=new URL(process.env.OUTBOUND_QUEUE_TEST_DATABASE_URL);
  assert(['127.0.0.1','localhost','[::1]'].includes(url.hostname)&&url.pathname==='/outbound_queue_e2e',
    'Use a disposable local outbound_queue_e2e database, never a live bridge.');
  const schema='test_queue_'+randomUUID().replaceAll('-','');
  const pool=new Pool({connectionString:url.href,options:'-c search_path='+schema+' -c statement_timeout=5000'});
  const barriers=[];
  function pauseQuery(match,position='after') {
    const entered=Promise.withResolvers(),release=Promise.withResolvers();
    const timer=setTimeout(()=>{entered.resolve(false);release.resolve();},5000);
    barriers.push({match,position,entered,release});
    return {entered:entered.promise,release:()=>{clearTimeout(timer);release.resolve();}};
  }
  const database=async()=>{
    const client=await pool.connect();
    const db={close:()=>client.release(),transaction:async fn=>{
      await client.query('BEGIN');
      try{const result=await fn(db);await client.query('COMMIT');return result;}
      catch(error){await client.query('ROLLBACK');throw error;}
    },query:async(sql,args)=>{
      const index=barriers.findIndex(b=>b.match(sql));
      const barrier=index<0?null:barriers.splice(index,1)[0];
      const pause=async()=>{barrier.entered.resolve(true);await barrier.release.promise;};
      if(barrier?.position==='before')await pause();
      const result=await client.query(sql,args);
      if(barrier?.position==='after')await pause();
      return result;
    }};
    return db;
  };
  const log=[],app=application({database,writeLog:entry=>log.push(entry)});
  const memory=new Map();
  const storage={get:async key=>Array.isArray(key)?new Map(key.filter(k=>memory.has(k)).map(k=>[k,structuredClone(memory.get(k))])):structuredClone(memory.get(key)),
    put:async (key,value)=>{for(const [k,v] of typeof key==='object'?Object.entries(key):[[key,value]])memory.set(k,structuredClone(v));},
    delete:async key=>memory.delete(key),transaction:async fn=>fn(storage)};
  const gate=new WakeGate({storage});
  const GATE={idFromName:x=>x,get:()=>({fetch:(url,init)=>gate.fetch(new Request(url,init))})};
  const server=createServer(async(req,res)=>{
    try {
      const chunks=[];for await(const chunk of req)chunks.push(chunk);
      const response=await app.fetch(new Request(origin+req.url,{method:req.method,headers:req.headers,
        ...(req.method==='POST'?{body:Buffer.concat(chunks)}:{})}),{ISSUER:origin,GATE,DATABASE_URL:'local-test'});
      res.writeHead(response.status,Object.fromEntries(response.headers));res.end(Buffer.from(await response.arrayBuffer()));
    }catch(error){res.writeHead(500);res.end(String(error));}
  });
  const clients=[];
  t.after(async()=>{
    for(const client of clients)await client.close();
    if(server.listening){const closed=new Promise(resolve=>server.close(resolve));server.closeAllConnections();await closed;}
    try{await pool.query('DROP SCHEMA IF EXISTS '+schema+' CASCADE');}finally{await pool.end();}
  });
  await pool.query('CREATE SCHEMA '+schema);
  for(const file of ['sync/schema.sql','private/schema.sql'])await pool.query(await readFile(new URL('../../'+file,import.meta.url),'utf8'));
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  const origin='http://127.0.0.1:'+server.address().port;
  const token=()=>randomBytes(32).toString('base64url');
  const reader=token(),writer=token(),readonly=token(),other=token();
  const expiry=Date.now()+60_000;
  for(const [key,audience,scopes,device] of [[reader,'read','history:read messages:send','main'],[readonly,'read','history:read','main'],
    [writer,'sync','history:sync messages:deliver','main'],[other,'read','history:read messages:send','other']]){
    await pool.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES ($1,$2,$3,$4,$5,$6,$7)',
      [await digest(key),OWNER,device,'fixture',audience,expiry,scopes]);
  }
  await gateClient(GATE,OWNER).enroll({token_hash:await digest(writer),owner_id:OWNER,device_id:'main',database_epoch:'fixture',expires_at:expiry});
  async function connect(key) {
    const client=new Client({name:'queue-e2e',version:'1.0.0'});clients.push(client);
    await client.connect(new StreamableHTTPClientTransport(new URL(origin+'/mcp'),{requestInit:{headers:{authorization:'Bearer '+key}}}));
    return client;
  }
  const owner=await connect(reader),observer=await connect(readonly),otherSource=await connect(other);
  const manifest=await owner.listTools();
  for(const name of ['list_outbound_messages','message_status','edit_queued_message','cancel_message'])assert(manifest.tools.some(tool=>tool.name===name));
  assert.equal(manifest.tools.find(tool=>tool.name==='cancel_message').annotations.destructiveHint,true);
  async function rpc(name,args={},client=owner,isError=false) {
    const res=await client.callTool({name,arguments:args});
    assert.equal(Boolean(res.isError),isError,res.content[0].text);
    return JSON.parse(res.content[0].text);
  }
  async function connector(path,body={}) {
    const response=await fetch(origin+path,{method:'POST',headers:{authorization:'Bearer '+writer,'Content-Type':'application/json'},body:JSON.stringify(body)});
    const data=await response.json();assert.equal(response.status,200,JSON.stringify(data));return data;
  }
  const session_id='ses_queue_fixture';
  const state={title:'Disposable project',archived:false,deleted:false,visible_before:null};
  await connector(routes.batches,{version:1,batch_id:'baseline',session_id,kind:'baseline',from:0,through:1,upload_id:'generation',chunk:0,complete:true,session:state,
    messages:[{id:'msg_baseline',role:'user',order:1,created_at:1,updated_at:1,text:'Existing transcript anchor'}],delete_ids:[]});
  const send=(operation_id,text='Discard this draft')=>rpc('send_session_message',{operation_id,session_id,text});
  const list=(args,client)=>rpc('list_outbound_messages',args,client);
  const status=(message_id,include_text=false)=>rpc('message_status',{message_id,include_text});
  const cancel=(message_id,expected_revision,client)=>rpc('cancel_message',{message_id,expected_revision,confirmed:true},client);
  const edit=(from,text)=>rpc('edit_queued_message',{message_id:from.message_id,expected_revision:from.revision,text,confirmed:true});
  const lease=async()=>(await connector(routes.lease)).message;
  const ack=(msg,status='accepted')=>connector(routes.ack,{operation_id:msg.operation_id,message_id:msg.message_id,status});

  await t.test('inspect, page, edit and retract without another send',async()=>{
    const first=await send('fixture_retract');
    const original='🧭'.repeat(501),second=await send('fixture_edited',original);
    await rpc('hide_session',{session_id:'opencode:host:'+session_id,operation_id:'fixture_visibility'});
    const page=await list({session_id:'opencode:host:'+session_id,limit:1});
    assert.deepEqual(page.messages.map(m=>m.message_id),[second.message_id]);
    assert.equal([...page.messages[0].text_preview].length,500);assert.equal(page.messages[0].preview_truncated,true);
    assert.equal((await status(second.message_id,true)).text,original);
    assert.equal((await list({before_sequence:page.next_before_sequence})).messages[0].message_id,first.message_id);
    assert.deepEqual((await list({},otherSource)).messages,[]);
    assert.equal((await cancel(first.message_id,undefined,otherSource)).outcome,'not_found');
    assert.equal((await rpc('cancel_message',{message_id:first.message_id,confirmed:true},observer,true)).error,'write_permission_required');
    const replacement=['  Corrected draft','','  '].join(String.fromCharCode(10));
    const before=page.messages[0],changed=await edit(before,replacement);
    assert.equal(changed.outcome,'edited');assert.equal(changed.message_id,before.message_id);
    assert.equal(changed.expires_at,before.expires_at);assert.equal(changed.created_at,before.created_at);
    assert.notEqual(changed.revision,before.revision);
    assert.equal((await edit(before,replacement)).outcome,'unchanged');
    assert.equal((await edit(before,'Stale competing edit')).outcome,'revision_conflict');
    assert.equal((await cancel(second.message_id,before.revision)).outcome,'revision_conflict');
    assert.equal((await send(second.operation_id,original)).message_id,second.message_id);
    assert.equal((await cancel(first.message_id)).outcome,'cancelled');
    assert.equal((await cancel(first.message_id)).outcome,'already_cancelled');
    assert.equal((await send(first.operation_id)).message_id,first.message_id);
    const delivered=await lease();
    assert.equal(delivered.message_id,second.message_id);assert.equal(delivered.text,replacement);
    assert.equal((await cancel(second.message_id)).outcome,'delivery_started');
    assert.equal(await lease(),null);
    await ack(delivered);
    const refused=await cancel(second.message_id);
    assert.equal(refused.outcome,'already_accepted');assert.equal(refused.status,'accepted');
    assert.equal(refused.delivery_confirmed,false,'an ACK does not prove the user turn appeared');
    assert.doesNotMatch(refused.say_to_owner,/was cancell?ed/i);
    assert.equal((await edit(changed,'Too late')).outcome,'already_accepted');
    assert.deepEqual((await list()).messages,[]);
    assert.deepEqual((await list({include_history:true})).messages.map(m=>m.status),['accepted','cancelled']);
    assert(log.some(row=>row.tool==='edit_queued_message'&&row.reason==='edited'));
    assert(!JSON.stringify(log).includes('Corrected draft'));
  });

  for(const action of ['cancel','edit']){
    const mutationLock=sql=>sql.startsWith('SELECT *,')&&sql.endsWith('FOR UPDATE');
    await t.test(action+' commits first: connector skips the locked item',async()=>{
      const saved=await send('first_'+action),entry=await status(saved.message_id);
      const hold=pauseQuery(mutationLock);
      const change=action==='cancel'?cancel(saved.message_id):edit(entry,'Revised before pickup');
      try{assert(await hold.entered);assert.equal(await lease(),null);}finally{hold.release();}
      assert.equal((await change).outcome,action==='cancel'?'cancelled':'edited');
      const next=await lease();
      if(action==='cancel')assert.equal(next,null);
      else{assert.equal(next.message_id,saved.message_id);assert.equal(next.text,'Revised before pickup');await ack(next);}
    });
    await t.test('lease commits first: '+action+' cannot change the leased copy',async()=>{
      const saved=await send('lease_first_'+action),entry=await status(saved.message_id);
      const hold=pauseQuery(sql=>sql.includes('FOR UPDATE SKIP LOCKED'));
      const pickup=lease();assert(await hold.entered);
      const reached=pauseQuery(mutationLock,'before');
      const change=action==='cancel'?cancel(saved.message_id):edit(entry,'Must not replace leased text');
      try{assert(await reached.entered);}finally{reached.release();hold.release();}
      const delivered=await pickup;
      assert.equal(delivered.message_id,saved.message_id);assert.equal(delivered.text,'Discard this draft');
      assert.equal((await change).outcome,'delivery_started');await ack(delivered);
    });
  }

  await t.test('expired and held items do not yield false cancellation',async()=>{
    const expired=await send('fixture_expired');
    await pool.query('UPDATE av_outbox SET expires_at=0 WHERE message_id=$1',[expired.message_id]);
    assert.equal((await cancel(expired.message_id)).outcome,'expired');
    const held=await send('fixture_cloud_hold'),entry=await status(held.message_id);
    const updateVisibility=value=>pool.query("UPDATE av_sessions SET state=jsonb_set(state,'{visible_before}',$1::jsonb) WHERE session_id=$2",[value,session_id]);
    await updateVisibility('0');assert.equal((await lease()).needs_confirmation,held.operation_id);
    assert.equal((await edit(entry,'Would bypass the guard')).outcome,'held');
    assert.equal((await cancel(held.message_id)).outcome,'cancelled');
    await updateVisibility('null');
    const native=await send('fixture_native_hold'),leased=await lease();
    assert.equal(leased.message_id,native.message_id);
    await pool.query('UPDATE av_outbox SET lease_until=0 WHERE message_id=$1',[native.message_id]);
    assert.equal((await cancel(native.message_id)).outcome,'delivery_started','an elapsed lease can still have a connector copy');
    await ack(leased,'needs_confirmation');
    assert.equal((await cancel(native.message_id)).outcome,'delivery_unknown');
    await ack(leased); // An outstanding receipt can still prove acceptance.
    assert.equal((await cancel(native.message_id)).outcome,'already_accepted');
  });
});

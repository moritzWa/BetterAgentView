import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {PGlite} from '@electric-sql/pglite';
import {privateMcp} from '../private/mcp.mjs';
import {Timing} from '../private/timing.mjs';

test('read diagnostics distinguish a successful lookup, missing name, missing history and tool error without text or IDs',async()=>{
 const db=new PGlite(),principal={owner_id:'test',device_id:'test',database_epoch:'test',token_hash:'read-test',audience:'read'};
 try {
  for(const path of ['../sync/schema.sql','../private/schema.sql'])await db.exec(await readFile(new URL(path,import.meta.url),'utf8'));
  await db.query('INSERT INTO av_credentials(token_hash,owner_id,device_id,database_epoch,audience,expires_at,scopes) VALUES($1,$2,$3,$4,$5,$6,$7)',[principal.token_hash,'test','test','test','read',Date.now()+60000,'history:read']);
  await db.query('INSERT INTO av_sessions(owner_id,device_id,database_epoch,session_id,generation,cursor,state) VALUES($1,$2,$3,$4,$5,$6,$7)',['test','test','test','fixture','g',1,{title:'Private title',archived:false,deleted:false}]);
  const runtime={available:true,checked_at:Date.now(),statuses:[{session_id:'fixture',title:'Private title',status:'done',directory:'/private',top_level:true},{session_id:'unsynced',title:'Uncommitted',status:'done',top_level:true}]};
  const gate={activity:async()=>({mac_seen_recently:true}),runtime:async()=>runtime};
  for(const [name,args,expected] of [
   ['session_brief',{session_id:'fixture'},{lookup_state:'found',history_state:'available',message_count:0}],
   ['session_brief',{query:'no matching name'},{lookup_state:'not_found'}],
   ['session_brief',{session_id:'unsynced'},{lookup_state:'found',history_state:'unavailable',message_count:0}],
   ['read_session',{session_id:'fixture'},{message_count:0}],
   ['read_session',{session_id:'unsynced'},{error:'session_not_found'}],
  ]) {
   const timing=new Timing();
   const response=await privateMcp(new Request('https://test.invalid/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})}),{db,gate,principal,timing});
   const result=(await response.json()).result;
   assert.equal(Boolean(result.isError),Boolean(expected.error),JSON.stringify({name,args,result}));
   for(const [key,value] of Object.entries(expected))assert.equal(timing.notes.get(key),value);
   assert(!timing.header().includes('Private title'));assert(!timing.header().includes('/private'));assert(!timing.header().includes('unsynced'));
  }
 } finally {await db.close();}
});

import {test} from 'node:test';
import assert from 'node:assert/strict';
import {privateMcp} from '../private/mcp.mjs';
import {application} from '../private/worker.mjs';
import {reviewRead,reviewErrorResult} from '../private/read-budget.mjs';
const request=(name,args)=>new Request('https://fixture.invalid/mcp',{method:'POST',headers:{authorization:'Bearer '+'r'.repeat(43),'Content-Type':'application/json',Accept:'application/json, text/event-stream'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})});
test('scheduling reads inherit bounded retry/error handling, never mutating tools',async()=>{
 for(const name of ['list_session_reminders','schedule_operation_status']) {
  assert(reviewRead(name));const result=reviewErrorResult(name,'review_read_timeout','fixture_request');
  const error=JSON.parse(result.content[0].text);assert.equal(error.action,name);assert(error.retryable);
  assert.match(error.say_to_owner,/reminder read timed out/);assert(!/session was selected/.test(error.say_to_owner));
  const app=application({database:async()=>new Promise(()=>{}),reviewReadMs:20,writeLog:()=>{}});
  const response=await app.fetch(request(name,name==='schedule_operation_status'?{operation_id:'fixture_operation'}:{}),{ISSUER:'https://fixture.invalid',GATE:{idFromName:x=>x,get:()=>({fetch:async()=>Response.json({})})},DATABASE_URL:'fixture'});
  const timed=await response.json();assert(timed.result.isError);assert.equal(JSON.parse(timed.result.content[0].text).action,name);
 }
 for(const name of ['snooze_session','set_session_reminder','cancel_session_reminder','unsnooze_session'])assert(!reviewRead(name));
});
test('a committed schedule enqueue acknowledges its receipt without another fallible database read',async()=>{
 let writes=0;
 const receipt={operation_id:'fixture_operation',session_id:'opencode:host:ses_fixture',status:'queued'};
 const response=await privateMcp(request('snooze_session',{operation_id:receipt.operation_id,session_id:receipt.session_id,duration_seconds:60,text:'Read synthetic status'}),{
  db:{query:async()=>{throw new Error('must not reread after commit');}},principal:{device_id:'fixture',database_epoch:'fixture'},
  outbox:{setSchedule:async()=>{writes++;return receipt;},status:async()=>{throw new Error('must not reread receipt');}},gate:{},
 });
 const body=await response.json();assert(!body.result.isError,body.result.content[0].text);
 const value=JSON.parse(body.result.content[0].text);assert.equal(value.status,'queued');assert.match(value.say_to_owner,/not confirmed/);assert.equal(writes,1);
});

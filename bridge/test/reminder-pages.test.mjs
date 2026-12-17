import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readReminders,writeReminderPage} from '../private/reminders.mjs';
function storage() {
 const map=new Map(),s={get:async k=>structuredClone(map.get(k)),put:async(k,v)=>map.set(k,structuredClone(v)),delete:async k=>map.delete(k),transaction:async fn=>fn(s)};return s;
}
const row=i=>({reminder_id:'wl_'+i,session_id:'opencode:host:ses_'+i,due_at:'2099-01-01T00:00:00Z',text:'Fixture',status:'pending',deferred:true});
test('exact session lookup reaches beyond 1000 entries and list paging has no missing records',async()=>{
 const s=storage(),source='fixture',captured_at=Date.now(),rows=Array.from({length:1005},(_,i)=>row(i));
 for(let page=0;page<11;page++)await writeReminderPage(s,source,{capture_id:'full',captured_at,page,complete:page===10,reminders:rows.slice(page*100,(page+1)*100)});
 const exact=await readReminders(s,source,{session_id:'opencode:host:ses_1004'});
 assert.equal(exact.snapshot.reminders[0].reminder_id,'wl_1004');assert.equal(exact.next_cursor,null);
 const all=[];let cursor;
 do {const result=await readReminders(s,source,{limit:30,cursor});all.push(...result.snapshot.reminders);cursor=result.next_cursor;}while(cursor);
 assert.deepEqual(all,rows);
});
test('incomplete captures never replace complete state and pagination refuses changed capture/filter',async()=>{
 const s=storage(),source='fixture',captured_at=Date.now();
 await writeReminderPage(s,source,{capture_id:'one',captured_at,page:0,complete:true,reminders:[row(1),row(2)]});
 const first=await readReminders(s,source,{limit:1});assert(first.next_cursor);
 await writeReminderPage(s,source,{capture_id:'two',captured_at:captured_at+1,page:0,complete:false,reminders:[row(3)]});
 assert.equal((await readReminders(s,source,{})).snapshot.reminders[0].reminder_id,'wl_1');
 await assert.rejects(readReminders(s,source,{cursor:first.next_cursor,session_id:'opencode:host:ses_1'}),/reminder_snapshot_changed/);
 await writeReminderPage(s,source,{capture_id:'two',captured_at:captured_at+1,page:1,complete:true,reminders:[]});
 await assert.rejects(readReminders(s,source,{cursor:first.next_cursor}),/reminder_snapshot_changed/);
 await assert.rejects(writeReminderPage(s,source,{capture_id:'two',captured_at,page:0,complete:true,reminders:[row(4)]}),/reminder_page_conflict/);
});
test('unchanged content refresh preserves cursor and page retry is idempotent',async()=>{
 const s=storage(),source='fixture',page={capture_id:'one',captured_at:Date.now()-60000,page:0,complete:true,reminders:[row(1),row(2)]};
 await writeReminderPage(s,source,page);const first=await readReminders(s,source,{limit:1});assert.equal(first.snapshot_state,'stale');
 await writeReminderPage(s,source,{...page,captured_at:Date.now()});
 assert.equal((await readReminders(s,source,{limit:1,cursor:first.next_cursor})).snapshot.reminders[0].reminder_id,'wl_2');
 assert.equal((await readReminders(s,source,{})).snapshot_state,'fresh');
});
test('bounded scan supplies continuation through sparse exact-session pages',async()=>{
 const s=storage(),source='fixture',captured_at=Date.now();
 for(let page=0;page<34;page++)await writeReminderPage(s,source,{capture_id:'sparse',captured_at,page,complete:page===33,reminders:[row(page)]});
 const first=await readReminders(s,source,{session_id:'opencode:host:ses_33'});assert.equal(first.snapshot.reminders.length,0);assert(first.next_cursor);
 const last=await readReminders(s,source,{session_id:'opencode:host:ses_33',cursor:first.next_cursor});assert.equal(last.snapshot.reminders[0].reminder_id,'wl_33');assert.equal(last.next_cursor,null);
});

test('interrupted upload resumes with the same content ID and a new capture time',async()=>{
 const s=storage(),source='fixture',old=Date.now()-1000;
 await writeReminderPage(s,source,{capture_id:'retry',captured_at:old,page:0,complete:false,reminders:[row(1)]});
 await writeReminderPage(s,source,{capture_id:'retry',captured_at:old+1,page:0,complete:false,reminders:[row(1)]});
 await writeReminderPage(s,source,{capture_id:'retry',captured_at:old+1,page:1,complete:true,reminders:[row(2)]});
 assert.deepEqual((await readReminders(s,source,{})).snapshot.reminders,[row(1),row(2)]);
});

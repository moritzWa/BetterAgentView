import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {visibleView} from '../private/visible.mjs';
import {observedOwner} from './fixtures/owner-view.mjs';
import {reviewActions,reviewHold} from '../private/outbox.mjs';
const fixture=JSON.parse(await readFile(new URL('./fixtures/dashboard.json',import.meta.url)));
test('durable snoozes suppress running jobs and confirmed failures until due without changing history or status',()=>{
 const now=100000, row={...fixture.sessions[0],id:'opencode:host:ses_snoozed',session_id:'ses_snoozed',category:'working'};
 const native={session_id:row.session_id,status:'working',health:'failed',reason:'failed',last_user_ms:10};
 const reminder={reminder_id:'wl_test',session_id:row.id,due_at:new Date(now+1000).toISOString(),text:'Read status',status:'pending',deferred:true,deferred_at_ms:20};
 const runtime={available:true,partial:false,checked_at:now,...observedOwner({...fixture,captured_at:now,sessions:[row]}),statuses:[native],reminders:{captured_at:now,available:true,partial:false,reminders:[reminder]}};
 const view=(opts={},time=now)=>visibleView(runtime,{mac_seen_recently:true},time,opts);
 assert.equal(view().review_ids.length,0);assert.equal(view().counts.total,0);
 assert.deepEqual(view({include_other_sessions:true}).review_ids,[row.id]);
 assert.equal(view({include_scheduled_and_paused:true}).counts.total,1);
 assert.deepEqual(view({},now+1001).review_ids,[row.id],'deadline passes independently of background execution');
 reminder.due_at=new Date(now+1000).toISOString();native.last_user_ms=21;
 assert.deepEqual(view().review_ids,[row.id],'new owner message clears defer');
 native.last_user_ms=10;reminder.deferred=false;
 assert.deepEqual(view().review_ids,[row.id],'plain reminder never shelves');
 reminder.deferred=true;reminder.status='cancelled';
 assert.deepEqual(view().review_ids,[row.id],'cancelled snooze does not shelve');
 assert.equal(native.health,'failed');assert.equal(row.category,'working');
});
test('a queued snooze suppresses immediate next-review repetition, but ambiguous failures do not claim applied',()=>{
 for(const status of ['queued','leased','applied'])assert.equal(reviewHold({schedule:{status}}),'visibility');
 for(const status of ['failed','expired','uncertain'])assert.equal(reviewHold({visibility:{action:'schedule',status}}),null);
});

test('queued snooze deadlines and independent hide lanes cannot mask each other',async()=>{
 const now=Date.now(),row={id:'opencode:host:ses_fixture',session_id:'ses_fixture'},dashboard={captured_at:now,partial:false};
 const actions=[
 {target_id:row.id,operation_id:'hide_test',visibility:true,channel:'visibility',action:'hide',status:'queued'},
 {target_id:row.id,operation_id:'snooze_test',visibility:true,channel:'schedule',action:JSON.stringify({kind:'snooze',due_at:new Date(now+1000).toISOString()}),status:'accepted'}];
 const db={query:async()=>({rows:actions})};
 const result=(await reviewActions(db,{},[row],dashboard,now)).get(row.id);
 assert.equal(result.visibility.action,'hide');assert.equal(result.schedule.status,'applied');
 assert.equal(reviewHold(result),'visibility');
 actions[0].action='unhide';
 const due=(await reviewActions(db,{},[row],dashboard,now+1001)).get(row.id);
 assert.equal(due.schedule,undefined);assert.equal(reviewHold(due),null,'pending or applied schedule hold expires at due even with stale owner metadata');
});

test('unrelated reminder creation/cancellation cannot erase an earlier offline snooze',async()=>{
 const now=Date.now(),row={id:'opencode:host:ses_fixture',session_id:'ses_fixture'},dashboard={captured_at:now,partial:false};
 const snooze={target_id:row.id,operation_id:'snooze_original',visibility:true,channel:'schedule',status:'queued',sequence:1,action:JSON.stringify({kind:'snooze',due_at:new Date(now+60000).toISOString()})};
 const changes=[snooze,{...snooze,operation_id:'unrelated_visible',sequence:2,action:JSON.stringify({kind:'reminder',due_at:new Date(now+120000).toISOString()})}];
 const db={query:async()=>({rows:changes})},view=async()=>(await reviewActions(db,{},[row],dashboard,now)).get(row.id);
 assert.equal((await view()).schedule.operation_id,'snooze_original');
 changes.push({...snooze,operation_id:'cancel_other',sequence:3,action:JSON.stringify({kind:'cancel',reminder_id:'wl_other'})});
 assert.equal((await view()).schedule.operation_id,'snooze_original');
 const {digest}=await import('../sync/projection.mjs');
 changes.push({...snooze,operation_id:'cancel_original',sequence:4,action:JSON.stringify({kind:'cancel',reminder_id:'wl_mcp_'+await digest('snooze_original')})});
 assert.equal((await view()).schedule,undefined);
 changes.push({...snooze,operation_id:'snooze_again',sequence:5});
 assert.equal((await view()).schedule.operation_id,'snooze_again');
 changes.push({...snooze,operation_id:'keep_visible',sequence:6,action:JSON.stringify({kind:'keep'})});
 assert.equal((await view()).schedule,undefined);
});

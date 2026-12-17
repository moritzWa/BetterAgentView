import {test} from 'node:test';
import assert from 'node:assert/strict';
import {reviewEvidence,reviewTurn} from '../private/review-turns.mjs';

test('review evidence requires an owner-directed request, not an automatic blocker or rhetorical question',()=>{
 for(const text of [
  'The comparison remains running and watched; no action needed.',
  'CI also caught worker-loading and test-isolation issues. Those fixes are under verification before the next push.',
  'Blocked on CI. The watcher will resume automatically when it passes.',
  'I do not need your approval. Verification is still running; I will continue automatically.',
 ])assert.equal(reviewEvidence({text_tail:text}),'progress',text);
 assert.equal(reviewEvidence({text_tail:'Why was the build slow? The compiler cache was cold. Fixed and verified.'}),'completed');
 assert.equal(reviewEvidence({text_tail:'Should we retry the rollout? No, it already succeeded. Fixed and verified.'}),'completed');
 for(const text of [
  'Please approve the rollout before I deploy. Watching the audit; no action needed.',
  'Watching the checks; nothing needed from you. Choose A or B?',
  'Could you approve the production migration?',
 ])assert.equal(reviewEvidence({text_tail:text}),'decision',text);
});

const entry=(category='task_done',blocker=null)=>({row:{session_id:'review-test',category},priority:1,urgent:Boolean(blocker),blocker});
const turn=text=>({assistant:{message_id:'a',content_hash:text,text_head:text,text_tail:text,message_order:2}});

test('stale Done cannot turn pure ongoing work into a completed result, but real results survive',()=>{
 const progress='The fix is not done. Verification is still running. Nothing needed from you.';
 assert.equal(reviewTurn(entry(),turn(progress)).deferral,'monitors');
 assert.equal(reviewTurn(entry('project_done'),turn(progress)).deferral,'monitors');
 for(const category of ['needs_input','task_done','project_done']){
  const result=reviewTurn(entry(category),turn('Merged, verified and cleaned up. No action needed.'));
  assert.equal(result.deferral,null);assert.equal(result.review_reason,'completed_work');
 }
 const mixed=reviewTurn(entry(),turn('Implemented and tested the requested fix. Wider rollout verification is still running.'));
 assert.equal(mixed.deferral,null);assert.equal(mixed.review_reason,'completed_work');
});

test('native blocker changes review identity, but heartbeat metadata does not',()=>{
 const reply=turn('Merged, verified and cleaned up.');
 const result=reviewTurn(entry(),reply),approval=reviewTurn(entry('task_done','approval'),reply);
 assert.notEqual(result.review_key,approval.review_key);
 assert.notEqual(approval.review_key,reviewTurn(entry('task_done','question'),reply).review_key);
 assert.equal(approval.review_key,reviewTurn({...entry('task_done','approval'),captured_at:Date.now()},reply).review_key);
});

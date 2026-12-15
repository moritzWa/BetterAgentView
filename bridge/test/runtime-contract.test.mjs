import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {RuntimeSnapshot} from '../private/runtime.mjs';

// The Rust producer asserts byte-for-field parity with this same fixture.
// Adding a connector field without updating the strict Worker rejects every
// snapshot, freezing all statuses even while heartbeats/history keep working.
const status=JSON.parse(readFileSync(new URL('./fixtures/runtime-status.json',import.meta.url),'utf8'));
const snapshot=status=>({available:true,partial:false,truncated:false,statuses:[status]});
test('accept the exact native Rust status contract, including completion',()=>{
  assert.deepEqual(RuntimeSnapshot.parse(snapshot(status)),snapshot(status));
  for(const completion of ['unconfirmed','task_done','project_done']) {
    assert.equal(RuntimeSnapshot.parse(snapshot({...status,completion})).statuses[0].completion,completion);
  }
});
test('older connectors remain compatible while unknown fields still fail closed',()=>{
  const {completion,...older}=status;
  assert.equal(RuntimeSnapshot.parse(snapshot(older)).statuses[0].completion,'unconfirmed');
  assert.equal(RuntimeSnapshot.safeParse(snapshot({...status,completion:'invented'})).success,false);
  assert.equal(RuntimeSnapshot.safeParse(snapshot({...status,private_tool_output:'never accept'})).success,false);
});

test('optional canonical project catalog supports rollout and rollback without changing status contracts',()=>{
  const project_catalog={directories:[{path:'/Users/m/Code/understand',aliases:['understand','Code/understand','~/Code/understand'],session_count:3,last_used_at:123}],partial:false};
  assert.deepEqual(RuntimeSnapshot.parse({...snapshot(status),project_catalog}).project_catalog,project_catalog);
  assert.equal(RuntimeSnapshot.parse(snapshot(status)).project_catalog,undefined);
  assert.equal(RuntimeSnapshot.safeParse({...snapshot(status),project_catalog:{...project_catalog,preview:'private'}}).success,false);
  assert.equal(RuntimeSnapshot.safeParse({...snapshot(status),project_catalog:{directories:Array(1001).fill(project_catalog.directories[0]),partial:false}}).success,false);
});

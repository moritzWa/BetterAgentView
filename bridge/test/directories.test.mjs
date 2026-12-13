import {test} from 'node:test';
import assert from 'node:assert/strict';
import {frequentDirectories} from '../private/directories.mjs';
import {directoryShape} from '../private/starts.mjs';

test('project discovery is metadata-only, bounded, deduplicated and searchable without casing', () => {
  const rows = [
    {session_id:'one', directory:'/Users/m/Code/understand', updated_at:12, preview:'NEVER RETURN'},
    {session_id:'two', directory:'/Users/m/Code/understand', updated_at:20},
    {session_id:'three', directory:'/Users/m/Code/agent-view', updated_at:30},
  ];
  const runtime = {available:true, partial:false, statuses:rows, owner_view:{sessions:rows}};
  const all = frequentDirectories(runtime, {limit:1});
  assert.equal(all.has_more, true);
  assert.equal(all.partial, false);
  assert.deepEqual(all.directories, [{path:'/Users/m/Code/understand', display_name:'understand', aliases:['understand'], session_count:2, last_used_at:20}]);
  assert.equal(JSON.stringify(all).includes('NEVER RETURN'), false);
  assert.equal(frequentDirectories(runtime, {query:'Understand'}).directories[0].path, '/Users/m/Code/understand');
  assert.ok(frequentDirectories(runtime, {query:'agent view'}).directories[0].aliases.includes('agent view'));
  assert.deepEqual(frequentDirectories(runtime, {query:'nonexistent'}).directories, []);
  assert.equal(frequentDirectories({available:false}).partial, true);
  assert.equal(frequentDirectories({...runtime, truncated:true}).partial, true);
  assert.deepEqual(frequentDirectories({available:true,statuses:[{session_id:'root',directory:'/'}]}).directories, []);
});

test('cloud accepts only literal paths or whole names for native resolution', () => {
  for (const path of ['~/Code/Understand', '/Users/m/Code/Understand', 'Understand', 'agent view']) assert.equal(directoryShape(path), path);
  for (const path of ['~other/Code', '~/Code/../.ssh', '~/./Code', '~/Code/\0bad', 'relative/path', 'C:\\Users\\m', '/etc', '/System', '/Users/m/Code/\u007fbad']) assert.throws(() => directoryShape(path));
});

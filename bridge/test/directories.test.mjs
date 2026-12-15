import {test} from 'node:test';
import assert from 'node:assert/strict';
import {frequentDirectories} from '../private/directories.mjs';
import {directoryShape} from '../private/starts.mjs';
import {WakeGate,gateClient} from '../private/gate.mjs';
import {WakeGate as PreviousWakeGate} from './compat/previous/private/gate.mjs';
import {Timing,timedGate} from '../private/timing.mjs';

test('project discovery is metadata-only, bounded, deduplicated and searchable without casing', () => {
  const rows = [
    {session_id:'one', directory:'/Users/m/Code/understand', updated_at:12, preview:'NEVER RETURN'},
    {session_id:'two', directory:'/Users/m/Code/understand', updated_at:20},
    {session_id:'three', directory:'/Users/m/Code/agent-view', updated_at:30},
  ];
  const runtime = {available:true, partial:false, statuses:rows, owner_view:{sessions:rows}};
  const all = frequentDirectories(runtime, {limit:1});
  assert.equal(all.has_more, true);
  assert.equal(all.partial, true); // Old connector cannot cover hidden projects.
  assert.deepEqual(all.directories, [{path:'/Users/m/Code/understand', display_name:'understand', aliases:['understand'], session_count:2, last_used_at:20}]);
  assert.equal(JSON.stringify(all).includes('NEVER RETURN'), false);
  assert.equal(frequentDirectories(runtime, {query:'Understand'}).directories[0].path, '/Users/m/Code/understand');
  assert.ok(frequentDirectories(runtime, {query:'agent view'}).directories[0].aliases.includes('agent view'));
  assert.deepEqual(frequentDirectories(runtime, {query:'nonexistent'}).directories, []);
  assert.equal(frequentDirectories({available:false}).partial, true);
  assert.equal(frequentDirectories({...runtime, truncated:true}).partial, true);
  assert.deepEqual(frequentDirectories({available:true,statuses:[{session_id:'root',directory:'/'}]}).directories, []);
});

test('canonical catalog covers off-list projects, preserves usage and marks only catalog truncation', () => {
  const paths = ['hidden', 'paused', 'scheduled', 'ordinary'];
  const directories = paths.map((name,i) => ({path:'/Users/m/Code/'+name, aliases:[name,'Code/'+name,'~/Code/'+name],session_count:i+1,last_used_at:100-i}));
  const runtime = {available:true,partial:true,truncated:true,statuses:[],project_catalog:{directories,partial:false}};
  const result = frequentDirectories(runtime);
  assert.equal(result.partial,false);
  assert.equal(result.directories.length,4);
  assert.equal(result.directories[0].display_name,'ordinary');
  for (const name of paths) {
    const row = frequentDirectories(runtime,{query:'CODE/'+name.toUpperCase()}).directories[0];
    assert.equal(row.path,'/Users/m/Code/'+name);
    assert.ok(row.aliases.includes('~/Code/'+name));
  }
  assert.equal(frequentDirectories({...runtime,project_catalog:{directories,partial:true}}).partial,true);
  assert.equal(frequentDirectories({...runtime,available:false}).partial,true);
});

test('cloud accepts only literal paths or whole names for native resolution', () => {
  for (const path of ['code/understand', 'Code/understand', 'understand', '~/Code/understand', '~/Code/Understand', '/Users/m/Code/understand', '/Users/m/Code/Understand', 'Understand', 'agent view']) assert.equal(directoryShape(path), path);
  for (const path of ['~other/Code', 'Code/../.ssh', '~/Code/../.ssh', '~/./Code', '~/Code/\0bad', 'C:\\Users\\m', '/etc', '/System', '/Users/m/Code/\u007fbad']) assert.throws(() => directoryShape(path));
});

test('catalog survives durable storage, lightweight reads avoid session buckets, old connectors clear stale catalogs', async () => {
  const map=new Map(),reads=[];
  const storage={get:async key=>{reads.push(key);return Array.isArray(key)?new Map(key.filter(k=>map.has(k)).map(k=>[k,structuredClone(map.get(k))])):structuredClone(map.get(key));},
    put:async(key,value)=>{for(const [k,v] of typeof key==='object'?Object.entries(key):[[key,value]])map.set(k,structuredClone(v));}};
  const binding={idFromName:x=>x,get:()=>({fetch:(url,init)=>new WakeGate({storage}).fetch(new Request(url,init))})};
  const gate=gateClient(binding,'owner');
  await gate.enroll({token_hash:'fixture',device_id:'device',database_epoch:'epoch',expires_at:Date.now()+60_000});
  const project_catalog={directories:[{path:'/Users/m/Code/hidden',aliases:['hidden','Code/hidden'],session_count:42,last_used_at:123}],partial:false};
  await gate.setRuntime('fixture',{available:true,partial:false,truncated:false,statuses:[],project_catalog});
  reads.length=0;
  assert.deepEqual((await gate.directories('device|epoch')).project_catalog,project_catalog);
  assert.deepEqual(reads,[['runtime_meta:device|epoch','project_catalog:device|epoch']]);
  assert.equal((await gate.runtime('device|epoch')).project_catalog,undefined,'existing inventory reads do not gain catalog payload');
  await gate.setRuntime('fixture',{available:true,partial:false,truncated:false,statuses:[]});
  const fallback=await gate.directories('device|epoch');
  assert.equal(fallback.project_catalog,undefined);
  assert.equal(frequentDirectories(fallback).partial,true);
});

test('timed directory reads fall back against the frozen previous Durable Object', async () => {
  const source='fixture|epoch',requests=[];
  const status={session_id:'one',directory:'/Users/fixture/Code/project',updated_at:123};
  const map=new Map([['runtime_meta:'+source,{available:true,partial:false}],['runtime:'+source+':0',JSON.stringify([status])]]);
  const storage={get:async key=>Array.isArray(key)?new Map(key.filter(k=>map.has(k)).map(k=>[k,structuredClone(map.get(k))])):structuredClone(map.get(key))};
  const object=new PreviousWakeGate({storage});
  const binding={idFromName:x=>x,get:()=>({fetch:async(url,init)=>{
    const response=await object.fetch(new Request(url,init));
    requests.push([new URL(url).pathname,response.status]);
    return response;
  }})};
  const timing=new Timing(),gate=timedGate(gateClient(binding,'owner'),timing);
  const runtime=await gate.directories(source);
  assert.deepEqual(requests,[['/project-directories-read',401],['/runtime-read',200]]);
  assert.deepEqual(runtime.statuses,[status]);
  const result=frequentDirectories(runtime);
  assert.equal(result.partial,true);
  assert.equal(result.directories[0].path,status.directory);
  assert.equal(timing.phases.get('gate').n,1);
});

test('directory route compatibility fallback is restricted and preserves failures', async () => {
  const source='fixture|epoch';
  for (const [metadataStatus,runtimeStatus] of [[404,200],[500,200],[401,503],[404,401]]) {
    const requests=[];
    const binding={idFromName:x=>x,get:()=>({fetch:async(url,init)=>{
      const path=new URL(url).pathname;
      requests.push([path,JSON.parse(init.body)]);
      const status=path==='/project-directories-read'?metadataStatus:runtimeStatus;
      if(status===404)return new Response('Not Found',{status});
      return Response.json(status===200?{available:true,statuses:[]}:{error:'fixture_failure'},{status});
    }})};
    const gate=timedGate(gateClient(binding,'owner'),new Timing());
    if(metadataStatus===404&&runtimeStatus===200) {
      assert.deepEqual(await gate.directories(source),{available:true,statuses:[]});
    } else {
      await assert.rejects(gate.directories(source),error=>error.status===(metadataStatus===500?500:runtimeStatus));
    }
    assert.deepEqual(requests,metadataStatus===500
      ?[['/project-directories-read',{source}]]
      :[['/project-directories-read',{source}],['/runtime-read',{source}]]);
  }
});

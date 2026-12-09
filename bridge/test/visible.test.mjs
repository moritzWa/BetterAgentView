import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {visibleView,listVisibleSessions,REVIEW_RULES,snapshotDiagnostics} from '../private/visible.mjs';
import {addVisibleContext,CONTEXT_CHARACTERS} from '../private/visible-context.mjs';
import {voiceView,readableExcerpt} from '../private/voice-view.mjs';
import {observedOwner,ownerCapture} from './fixtures/owner-view.mjs';
import {WakeGate,gateClient} from '../private/gate.mjs';
const dashboard=JSON.parse(await readFile(new URL('./fixtures/dashboard.json',import.meta.url)));
const directoryDashboard=JSON.parse(await readFile(new URL('./fixtures/dashboard-directories.json',import.meta.url)));
const runtime={available:true,partial:false,checked_at:100000,...observedOwner(dashboard),statuses:Array.from({length:381},(_,i)=>({session_id:`old-${i}`,status:'done'}))};
test('MCP counts use only owner view membership, not 381 old done turns',()=>{
  const result=visibleView(runtime,{mac_seen_recently:true},100001);
  assert.equal(result.exact,true);
  assert.equal(result.counts.total,5);
  assert.equal(result.counts.needs_input,1);
  assert.equal(result.counts.task_done,1);
  assert.equal(result.counts.project_done,1);
  assert.equal(result.counts.idle,1);
  assert.deepEqual(result.owner_view,ownerCapture(dashboard));
  assert.deepEqual(result.review_ids,['opencode:host:needs','opencode:host:task','opencode:host:project','opencode:host:idle']);
});
test('missing or invalid owner scope/version never falls back to desktop or history',()=>{
  for(const owner_view of [undefined,{...runtime.owner_view,scope:'desktop'},{...runtime.owner_view,version:2},dashboard]) {
    const result=visibleView({...runtime,owner_view,dashboard},{mac_seen_recently:true},100001);
    assert.equal(result.available,false);assert.equal(result.counts,null);
  }
  for(const r of [{...runtime,owner_view:{...runtime.owner_view,partial:true}},runtime]) {
    const result=visibleView(r,{mac_seen_recently:true},140001);
    assert.equal(result.exact,false);assert.equal(result.review_ids.length,4);
  }
});
test('persisted and late legacy writes cannot feed or refresh the paired-owner view',async t=>{
  t.mock.timers.enable({apis:['Date','setTimeout'],now:Date.now()});
  const map=new Map();
  const storage={get:async k=>Array.isArray(k)?new Map(k.filter(key=>map.has(key)).map(key=>[key,map.get(key)])):map.get(k),
    put:async (entries,value)=>{for(const [key,item] of typeof entries==='string'?[[entries,value]]:Object.entries(entries))map.set(key,structuredClone(item));},transaction:async fn=>fn(storage)};
  const gate=gateClient({idFromName:()=>0,get:()=>({fetch:(url,init)=>new WakeGate({storage}).fetch(new Request(url,init))})},'owner');
  const principal={owner_id:'owner',device_id:'d',database_epoch:'e'},source='d|e';
  const db={query:async()=>({rows:[]})};
  await gate.enroll({...principal,token_hash:'hash',expires_at:Date.now()+60_000});
  const native={available:true,partial:false,statuses:[{session_id:'history-only',status:'done'}]};
  const list=args=>listVisibleSessions({db,gate,principal},{...args,inventory:true});
  const legacy={...dashboard,captured_at:Date.now()};
  const legacyTrace={read_at:Date.now(),read_source:'desktop',read_result:'accepted'};
  map.set('runtime_meta:'+source,{available:true,partial:false,checked_at:Date.now(),dashboard:legacy,snapshot_trace:legacyTrace});
  const persisted=await gate.runtime(source);
  assert(!('dashboard' in persisted));assert(!('snapshot_trace' in persisted));
  assert.equal(visibleView(persisted,{mac_seen_recently:true}).counts,null);
  assert.equal((await snapshotDiagnostics(gate,principal)).state,'unavailable');
  const observed={...dashboard,captured_at:Date.now()-2_000};
  await gate.setRuntime('hash',{...native,owner_view:ownerCapture(observed)});
  const original=await snapshotDiagnostics(gate,principal);
  assert.equal(original.state,'fresh');
  assert.equal(visibleView(await gate.runtime(source),{mac_seen_recently:true}).exact,true);
  const trace={read_at:Date.now(),read_source:'desktop',read_result:'expired',previous_upload_at:original.runtime_stored_at,previous_upload_result:'ok'};
  for(let i=0;i<2;i++){
    t.mock.timers.tick(2);
    await gate.setRuntime('hash',{...native,dashboard:{...legacy,captured_at:Date.now()},snapshot_trace:trace,statuses:[{session_id:'history-only',status:'working'}]});
  }
  const diagnostic=await snapshotDiagnostics(gate,principal);
  assert.equal(diagnostic.state,'stale');
  assert.deepEqual(diagnostic.reasons,['latest_upload_omitted_owner_snapshot']);
  assert.equal(diagnostic.snapshot_stored_at,original.snapshot_stored_at);
  assert.equal(diagnostic.snapshot_captured_at,observed.captured_at);
  assert.equal(diagnostic.session_count,5);
  assert(!('connector' in diagnostic));
  assert(diagnostic.runtime_stored_at>original.runtime_stored_at);
  assert(!JSON.stringify(diagnostic).includes('Needs test'));
  const saved=await gate.runtime(source);
  assert.deepEqual(saved.owner_view,ownerCapture(observed));
  assert(!JSON.stringify(map.get('runtime_meta:'+source)).includes(legacy.sessions[0].title));
  assert.equal(saved.statuses[0].status,'working');
  assert.equal((await gate.runtime('d|other-epoch')).owner_view,undefined);
  assert.equal(visibleView(saved,{mac_seen_recently:true}).review_ids.length,4,'a retained owner view stays reviewable, marked stale');
  for(const [args,total] of [[{},5],[{directory:'/work'},4]]) {
    const pending=list(args);
    await new Promise(resolve=>setImmediate(resolve));
    t.mock.timers.tick(1500);
    const value=await pending;
    assert.equal(value.counts.total,total);
    assert.equal(value.snapshot_state,'stale');
    assert.match(value.warning,/message context is unavailable/);
    assert.doesNotMatch(value.warning,/snapshot|last observed|lag/);
    assert(!JSON.stringify(value).includes('history-only'));
  }
  // A real empty list replaces the old one and restores fresh results.
  await gate.setRuntime('hash',{...native,owner_view:ownerCapture({...observed,captured_at:Date.now(),sessions:[]})});
  const empty=await list({});
  assert.equal(empty.snapshot_state,'fresh');assert.deepEqual(empty.counts,{total:0});assert.deepEqual(empty.directories,[]);
});
test('only fresh stalled/decision Working rows join the review queue, after completed work',()=>{
  for(const extra of [{health:'potentially_stalled'},{reason:'question'}]) {
    const r={...runtime,statuses:[{session_id:'working',...extra}]};
    assert.deepEqual(visibleView(r,{mac_seen_recently:true},100001).review_ids,['opencode:host:needs','opencode:host:task','opencode:host:project','opencode:host:working','opencode:host:idle']);
    assert.deepEqual(visibleView({...r,partial:true},{mac_seen_recently:true},100001).review_ids,['opencode:host:needs','opencode:host:task','opencode:host:project','opencode:host:idle']);
  }
  assert.match(REVIEW_RULES,/Never infer permission to send, hide or close/);
});
test('cached owner lists return without waiting, but first owner snapshot and explicit waiters keep the bootstrap budget',async t=>{
  const now=Date.now();
  t.mock.timers.enable({apis:['Date','setTimeout'],now});
  const principal={owner_id:'owner',device_id:'d',database_epoch:'e'},source='d|e';
  const metaKey='runtime_meta:'+source;
  const map=new Map([['last_seen:'+source,now],['runtime_checked:'+source,now],[metaKey,{...runtime,owner_view:undefined,dashboard:{...dashboard,captured_at:now}}]]);
  const storage={get:async key=>Array.isArray(key)?new Map(key.filter(k=>map.has(k)).map(k=>[k,map.get(k)])):map.get(key),put:async values=>{for(const [k,v] of Object.entries(values))map.set(k,v);},transaction:async fn=>fn(storage)};
  const object=new WakeGate({storage}),gate=gateClient({idFromName:()=>0,get:()=>({fetch:(url,init)=>object.fetch(new Request(url,init))})},'owner');
  const db={query:async()=>({rows:[]})};
  const flush=()=>new Promise(resolve=>setImmediate(resolve));
  const list=()=>listVisibleSessions({db,gate,principal},{inventory:true});

  let firstDone=false;
  const first=list().then(result=>{firstDone=true;return result;});
  await flush();
  t.mock.timers.tick(1500);
  await flush();
  assert.equal(firstDone,false,'the wait for the first snapshot is not shortened');
  map.set(metaKey,{available:true,partial:false,checked_at:Date.now()});
  map.set('owner_view_v1:'+source,{snapshot:ownerCapture({...dashboard,captured_at:Date.now()}),stored_at:Date.now()});
  map.set('owner_view_current_v1:'+source,Date.now());
  map.set('runtime_checked:'+source,Date.now());
  await gate.activity(source); // Wakes the pending read as a production upload does.
  const fresh=await first;
  assert.equal(fresh.counts.total,5);
  assert.doesNotMatch(fresh.warning??'',/last observed/);

  t.mock.timers.tick(40_000);
  let fallback;
  const pending=list().then(result=>{fallback=result;});
  await flush();
  assert(fallback,'cached rows return without advancing the clock');
  await pending;
  assert.deepEqual(fallback.counts,fresh.counts);
  assert.equal(fallback.snapshot_state,'stale');
  assert.equal(fallback.snapshot_age_ms,40_000);
  assert.match(fallback.warning,/message context is unavailable/);
  assert.doesNotMatch(fallback.warning,/snapshot|last observed|lag/);
  assert.equal(map.get('owner_view_v1:'+source).snapshot.captured_at,now+1500);

  let otherDone=false;
  const other=gate.activity(source,true,'runtime').then(()=>{otherDone=true;});
  await flush();
  t.mock.timers.tick(1500);
  await flush();
  assert.equal(otherDone,false);
  t.mock.timers.tick(6500);
  await other;
});

test('inventory stays UI-owned; history enrichment only queries the selected directory IDs',async()=>{
  const fresh={...runtime,checked_at:Date.now(),...observedOwner({...dashboard,captured_at:Date.now()})};
  const queries=[];
  const db={query:async(sql,args)=>{assert.match(sql,/^(SELECT |WITH scoped AS)/);queries.push(args);return {rows:[]};}};
  const result=await listVisibleSessions({db,principal:{owner_id:'owner',device_id:'d',database_epoch:'e'},gate:{activity:async()=>({mac_seen_recently:true}),runtime:async()=>fresh}},{directory:'/work',inventory:true});
  assert.equal(result.counts.total,4);
  assert.equal(queries.length,2,'one outbox projection and one preview query');
  for(const args of queries){
    assert.deepEqual(args.slice(0,3),['owner','d','e']);
    assert.deepEqual(args[3].sort(),['idle','needs','task','working']);
  }
  assert(result.directories[0].sessions.every(s=>s.user===null&&s.agent===null));
  assert.match(result.warning,/context is unavailable/);
  assert(fresh.owner_view.sessions.every(s=>!('recent_messages' in s)));
});

test('directory grouping matches actual UI directory headers, counts, membership and worktree folding',()=>{
  const result=visibleView({...runtime,...observedOwner(directoryDashboard)},{mac_seen_recently:true},100001);
  assert.deepEqual(result.directories.map(d=>[d.directory_id,d.label,d.counts.total]),directoryDashboard.groups.map(g=>[g.key,g.label,g.total]));
  for(const d of result.directories) {
    const ui=directoryDashboard.sessions.filter(s=>s.group_key===d.directory_id);
    assert.deepEqual([...d.sessions,...d.working].map(s=>s.id).sort(),ui.map(s=>s.id).sort());
    for(const category of ['needs_input','working','task_done','project_done','idle'])assert.equal(d.counts[category],ui.filter(s=>s.category===category).length);
  }
  const work=result.directories.find(d=>d.path==='/work');
  assert.deepEqual(work.sessions.map(s=>s.category),['needs_input','task_done','idle']);
  assert.deepEqual(work.working.map(s=>s.id),['opencode:host:working']);
  assert.deepEqual(work.review_ids,['opencode:host:needs','opencode:host:task','opencode:host:idle']);
  assert.equal(work.sessions.find(s=>s.session_id==='task').directory,'/work/.claude/worktrees/feature');
});
test('directory selection intersects the owner view without broadening its membership',()=>{
  for(const directory of ['cwd:/work','/work']) {
    const r=visibleView({...runtime,...observedOwner(directoryDashboard)},{mac_seen_recently:true},100001,{directory});
    assert.equal(r.directories.length,1);assert.equal(r.counts.total,4);
    assert.deepEqual(r.review_ids,['opencode:host:needs','opencode:host:task','opencode:host:idle']);
    assert.deepEqual(r.directories[0].working.map(s=>s.id),['opencode:host:working']);
  }
  const filtered={...directoryDashboard,sessions:directoryDashboard.sessions.filter(s=>s.session_id==='needs')};
  assert.equal(visibleView({...runtime,...observedOwner(filtered)},{mac_seen_recently:true},100001,{directory:'/work'}).counts.total,1);
  const missing=visibleView(runtime,{mac_seen_recently:true},100001,{directory:'/not-visible'});
  assert.deepEqual(missing.directories,[]);assert.equal(missing.counts.total,0);assert.equal(missing.directory_found,false);
});
test('a fresh stalled Working row is reviewed only in its selected directory',()=>{
  const r={...runtime,statuses:[{session_id:'working',health:'potentially_stalled'}]};
  assert.deepEqual(visibleView(r,{mac_seen_recently:true},100001,{directory:'/work'}).directories[0].review_ids,['opencode:host:needs','opencode:host:task','opencode:host:working','opencode:host:idle']);
  assert.deepEqual(visibleView(r,{mac_seen_recently:true},100001,{directory:'/other'}).directories[0].review_ids,['opencode:host:project']);
});

test('overview context has a shared Unicode budget and never leaks a matching ID from another provider',async()=>{
 const rows=Array.from({length:400},(_,i)=>({...dashboard.sessions[0],id:`opencode:host:s${i}`,session_id:`s${i}`}));
 rows.push({...rows[0],id:'codex:host:s0',provider:'Codex'});
 const view=visibleView({...runtime,...observedOwner({...dashboard,sessions:rows})},{mac_seen_recently:true},100001);
 const db={query:async(sql,args)=>({rows:args?args[3].map(session_id=>({session_id,synced_at:new Date(100000),recent_messages:Array.from({length:2},(_,i)=>({message_id:`m${i}`,message_order:i,role:i%2?'assistant':'user',total_characters:10000,text_head:'🧪'.repeat(args[4])}))})):[]})};
 const result=await addVisibleContext({db,principal:{owner_id:'o',device_id:'d',database_epoch:'e'},runtime,freshness:{}},view);
 const sessions=result.directories.flatMap(d=>[...d.sessions,...d.working]);
 const characters=sessions.flatMap(s=>s.recent_messages).reduce((n,m)=>n+[...(m.text??'')].length,0);
 assert(characters<=CONTEXT_CHARACTERS);
 assert(result.context_budget.budget_limited_sessions>0);
 assert(sessions.some(s=>s.context_synced_at===new Date(100000).toISOString()));
 const other=sessions.find(s=>s.provider==='Codex');
 assert.equal(other.context_state,'unsupported_provider');assert.deepEqual(other.recent_messages,[]);
 assert(result.owner_view.sessions.every(s=>!('recent_messages' in s)));
});

test('voice response keeps UI membership and ordering without duplicate IDs, zero counts or debugger fields',()=>{
 const internal=visibleView(runtime,{mac_seen_recently:true},100001);
 for(const d of internal.directories)for(const s of [...d.sessions,...d.working]) {
  s.context_state='available';s.context_fresh=true;
  s.recent_messages=[{role:'user',text:'Ship the layout.'},{role:'assistant',text:'Deployed and verified.'}];
 }
 const result=voiceView(internal);
 assert.deepEqual(Object.keys(result),['snapshot_state','snapshot_age_ms','snapshot_partial','directory_match','counts','directories']);
 assert.equal(result.snapshot_state,'fresh');assert.equal(result.snapshot_age_ms,1);assert.equal(result.directory_match,null);
 assert(!('scheduled' in result.counts));
 const work=result.directories.find(d=>d.path==='/work');
 assert.deepEqual(Object.keys(work),['path','label','counts','sessions','working']);
 assert.deepEqual(work.sessions.map(s=>s.status),['needs_input','task_done','idle']);
 assert.deepEqual(Object.keys(work.sessions[0]),['id','title','status','user','agent']);
 assert.equal(work.sessions[0].agent,'Deployed and verified.');
 assert(!JSON.stringify(result).includes('review_ids'));
 const stalled=voiceView(visibleView({...runtime,statuses:[{session_id:'working',health:'potentially_stalled'}]},{mac_seen_recently:true},100001));
 assert.equal(stalled.directories.find(d=>d.path==='/work').working[0].review,true);
 const missing=voiceView(visibleView({...runtime,owner_view:undefined},{},100001));
 assert.equal(missing.counts,null);assert.deepEqual(missing.directories,[]);assert.match(missing.warning,/unavailable/);
 const stale=voiceView(visibleView(runtime,{mac_seen_recently:true},140001));
 assert.equal(stale.snapshot_state,'stale');assert.equal(stale.warning,undefined);
 const partial=voiceView(visibleView({...runtime,...observedOwner({...dashboard,partial:true})},{mac_seen_recently:true},100001));
 assert.equal(partial.snapshot_state,'partial');assert.equal(partial.warning,undefined);
});

test('long excerpts preserve complete opening and concluding units, never chopped fragments',()=>{
 const text='The shared layout is deployed. Final checks passed for the hero, cards and responsive layout. Additional implementation detail follows.';
 const cut=readableExcerpt({text_head:text.slice(0,100),total_characters:text.length},100);
 assert.equal(cut,'The shared layout is deployed. Final checks passed for the hero, cards and responsive layout. …');
 const word=readableExcerpt({text_head:'Updated the research page without changing',total_characters:200},34);
 assert.equal(word,null);
 assert.equal(readableExcerpt({text_head:'Done 🧪',total_characters:6},600),'Done 🧪');
 const unicode=readableExcerpt({text_head:'🧪'.repeat(100),total_characters:200},40);
 assert.equal(unicode,null);
 const long='Opening task delivered. '+'More implementation details. '.repeat(30)+'Final checks passed. No work remains.';
 const balanced=readableExcerpt({text_head:long.slice(0,100),text_tail:long.slice(-100),total_characters:long.length},100);
 assert(balanced.startsWith('Opening task delivered.'));assert(balanced.endsWith('No work remains.'));assert([...balanced].length<=100);
 const markdown=readableExcerpt({text_head:'**Scheduled for November 30.** '+'Implementation continues '.repeat(20),text_tail:'some cut fragment\n\n**Final checks passed.** Nothing remains.',total_characters:1000},120);
 assert(markdown.includes('**Scheduled for November 30.**'));assert(markdown.endsWith('**Final checks passed.** Nothing remains.'));
});

test('Scheduled and Paused are excluded by default; opt-in still cannot reveal hidden history',()=>{
 const shelved=[{...dashboard.sessions[0],id:'opencode:host:scheduled',session_id:'scheduled',category:'scheduled'},{...dashboard.sessions[0],id:'opencode:host:paused',session_id:'paused',category:'paused'}];
 const r={...runtime,...observedOwner({...dashboard,sessions:[...dashboard.sessions,...shelved]}),statuses:[...runtime.statuses,{session_id:'hidden-history',status:'done'}]};
 const main=voiceView(visibleView(r,{mac_seen_recently:true},100001));
 assert.equal(main.counts.total,5);assert(!('scheduled' in main.counts));assert(!('paused' in main.counts));
 const all=voiceView(visibleView(r,{mac_seen_recently:true},100001,{include_scheduled_and_paused:true}));
 assert.equal(all.counts.total,7);assert.equal(all.counts.scheduled,1);assert.equal(all.counts.paused,1);
 assert(!all.directories.flatMap(d=>[...d.sessions,...d.working]).some(s=>s.id.includes('hidden-history')));
});

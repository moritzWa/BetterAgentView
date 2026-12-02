import {reviewActions,reviewHold} from './outbox.mjs';
import {DashboardSnapshot,SnapshotTrace} from '../contracts/contract.mjs';
import {addVisibleContext} from './visible-context.mjs';
import {reviewPlan} from './review-plan.mjs';
import {voiceView} from './voice-view.mjs';

export const REVIEW_RULES='For every review item, including "next", call next_visible_session with the same scope and all exact IDs already covered or skipped by the owner. Omit directory for the whole dashboard. Continue if the snapshot is stale or partial. Say how old the last-observed data is and do not present it as live. Only ready names a candidate. Use its exact ID for session_brief and its exact title in speech. If the brief lacks history, say so and do not substitute another item. Replies can be saved while the Mac is offline. Review holds are not proof of execution; if an action needs confirmation or is uncertain, explain the issue and do not resend automatically. On exhausted, report the scope and nonzero deferred and held counts. For stale or partial data, say no more items are known in that snapshot, not that the live dashboard is clear. A stale or partial directory match describes only the observed snapshot. If no usable snapshot exists or the tool errors, retry once then pause. Never substitute historical inventory. Never ask whether to close after each review or hide, archive, or close based on a completion label.';
async function readVisibleView({db,gate,principal,timing},options) {
  const source=`${principal.device_id}|${principal.database_epoch}`;
  const freshness=await gate.activity(source,true,'runtime',{visible_list:true});
  const runtime=await (timing?timing.time('visible_snapshot',()=>gate.runtime(source)):gate.runtime(source));
  const now=Date.now();
  const view=visibleView(runtime,freshness,now,options);
  if(!view.exact)console.info('bridge_dashboard_read_not_fresh',{checked_at:now,reasons:snapshotReasons(runtime,freshness.mac_seen_recently,now)});
  if(view.available)timing?.note('visible_snapshot_age_ms',view.dashboard_age_ms);
  timing?.note('visible_snapshot_state',view.snapshot_state);
  if(view.available) {
    const rows=view.directories.flatMap(d=>[...d.sessions,...d.working]);
    view.actions=await reviewActions(db,principal,rows,view.dashboard,now);
  }
  return {view,runtime,freshness};
}

export async function listVisibleSessions(deps,options) {
  const {view,runtime,freshness}=await readVisibleView(deps,options);
  const {db,principal,timing}=deps;
  const context=()=>addVisibleContext({db,principal,runtime,freshness},view);
  return voiceView(view.available?await (timing?timing.time('visible_context',context):context()):view);
}

/**
 * @param {any} deps
 * @param {import('../contracts/contract.mjs').ToolInput<'next_visible_session'>} args
 * @returns {Promise<import('../contracts/responses.mjs').ToolOutput<'next_visible_session'>>}
 */
export async function nextVisibleSession(deps,{directory,reviewed_ids}) {
  const {view}=await readVisibleView(deps,{directory});
  const snapshot_age_ms=view.dashboard_age_ms??null;
  if(!view.available)return {state:'unavailable',snapshot_state:'unavailable',snapshot_age_ms:null,candidate:null};
  const snapshot={snapshot_state:view.snapshot_state,snapshot_age_ms,snapshot_partial:view.dashboard.partial};
  if(view.exact&&!view.directory_found)return {...snapshot,snapshot_state:'fresh',state:'directory_absent',candidate:null};
  const reviewed=new Set(reviewed_ids);
  const coverage={reviewed:0,remaining:0,held:{reply:0,visibility:0},deferred:{workers:0,monitors:0,routine_working:0,unsupported:0}};
  let candidate=null;
  for(const {row,deferral} of view.review_plan) {
    const actions=view.actions.get(row.id),hold=reviewHold(actions);
    if(reviewed.has(row.id)&&deferral!=='unsupported')coverage.reviewed++;
    else if(hold)coverage.held[hold]++;
    else if(deferral)coverage.deferred[deferral]++;
    else {
      coverage.remaining++;
      candidate??={id:row.id,title:row.title,status:row.category,directory:row.directory_path,...(actions?{review_actions:actions}:{})};
    }
  }
  const scope={...snapshot,directory:directory??null,directory_match:directory?view.directory_found:null,coverage};
  return candidate?{...scope,state:'ready',candidate}:{...scope,state:'exhausted',candidate:null};
}

function snapshotReasons(runtime,macSeen,now) {
  const reasons=[];
  if(!runtime.dashboard)reasons.push('no_stored_snapshot');
  if(runtime.dashboard_retained)reasons.push('latest_upload_omitted_snapshot');
  if(!macSeen)reasons.push('mac_not_seen_recently');
  if(!(runtime.checked_at>now-30_000))reasons.push('runtime_upload_not_recent');
  if(runtime.dashboard?.captured_at<=now-30_000)reasons.push('snapshot_capture_not_recent');
  if(runtime.dashboard?.captured_at>now)reasons.push('snapshot_clock_ahead');
  if(runtime.dashboard?.partial)reasons.push('snapshot_partial');
  return reasons;
}

/** @returns {Promise<import('../contracts/responses.mjs').ToolOutput<'snapshot_diagnostics'>>} */
export async function snapshotDiagnostics(gate,principal) {
  const source=`${principal.device_id}|${principal.database_epoch}`;
  const [runtime,presence]=await Promise.all([gate.runtime(source),gate.presence(source)]),now=Date.now();
  const reasons=snapshotReasons(runtime,presence.last_seen>now-60_000,now);
  const trace=SnapshotTrace.safeParse(runtime.snapshot_trace);
  // Older gate instances stored the dashboard in the same record as checked_at.
  // This is proof of its write time only when that write did not retain an older list.
  const storedAt=runtime.dashboard_stored_at??(runtime.dashboard&&!runtime.dashboard_retained?runtime.checked_at:null);
  return {state:!runtime.dashboard?'unavailable':reasons.length?'stale':'fresh',reasons,checked_at:now,
    runtime_stored_at:runtime.checked_at??null,last_mac_seen_at:presence.last_seen??null,snapshot_captured_at:runtime.dashboard?.captured_at??null,
    snapshot_stored_at:storedAt??null,session_count:runtime.dashboard?.sessions?.length??null,connector:trace.success?trace.data:null};
}

export function visibleView(runtime,freshness={},now=Date.now(),{directory,include_scheduled_and_paused=false}={}) {
  const dashboard=runtime.dashboard?(DashboardSnapshot.safeParse(runtime.dashboard).data??null):null;
  const status_fresh=dashboardRecentlyObserved(runtime,freshness,now);
  const exact=Boolean(dashboard&&status_fresh&&!dashboard.partial);
  const native_status_fresh=Boolean(runtime.available&&!runtime.partial&&freshness.mac_seen_recently&&runtime.checked_at>now-30_000);
  if(!dashboard)return {available:false,exact:false,snapshot_state:'unavailable',status_fresh:false,dashboard:null,counts:null,displayed_counts:null,directories:[],review_ids:[],note:'No live dashboard snapshot. Restart an updated Agent View dashboard if needed. The historical inventory is NOT a substitute for the displayed set.'};
  const categories=['needs_input','working','task_done','project_done','idle','ready_for_review','scheduled','paused','unknown'];
  const count=(rows,listed=false)=>{
    const result=Object.fromEntries(categories.map(k=>[k,0]));result.total=0;
    for(const s of rows){if(listed&&!s.listed)continue;result[s.category]++;result.total++;}
    return result;
  };
  const scoped=dashboard.sessions.filter(s=>!directory||s.directory_id===directory||s.directory_path===directory);
  const selected=scoped.filter(s=>include_scheduled_and_paused||!['scheduled','paused'].includes(s.category));
  const counts=count(selected),displayed_counts=count(selected,true);
  const review_plan=reviewPlan(selected,runtime.statuses??[],native_status_fresh);
  const review_ids=[],review_ids_by_directory=new Map();
  for(const {row,deferral} of review_plan) {
    if(deferral)continue;
    review_ids.push(row.id);
    if(!review_ids_by_directory.has(row.directory_id))review_ids_by_directory.set(row.directory_id,[]);
    review_ids_by_directory.get(row.directory_id).push(row.id);
  }
  const listOrder=s=>s.category==='needs_input'?0:s.category==='task_done'?1:s.category==='project_done'?3:2;
  const grouped=new Map();
  for(const s of selected){if(!grouped.has(s.directory_id))grouped.set(s.directory_id,[]);grouped.get(s.directory_id).push(s);}
  const directories=[...grouped.values()].sort((a,b)=>a[0].directory_path<b[0].directory_path?-1:a[0].directory_path>b[0].directory_path?1:0).map(rows=>{
    const directory_id=rows[0].directory_id;
    return {
      directory_id,path:rows[0].directory_path,label:rows[0].directory_label,
      counts:count(rows),displayed_counts:count(rows,true),
      sessions:rows.filter(s=>s.category!=='working').sort((a,b)=>listOrder(a)-listOrder(b)),
      working:rows.filter(s=>s.category==='working'),review_ids:review_ids_by_directory.get(directory_id)??[],
    };
  });
  return {available:true,exact,snapshot_state:!status_fresh?'stale':dashboard.partial?'partial':'fresh',status_fresh,native_status_fresh,dashboard,counts,displayed_counts,directories,review_ids,review_plan,dashboard_age_ms:Math.max(0,now-dashboard.captured_at),status_observed_at:runtime.checked_at,directory_filter:directory??null,directory_found:!directory||scoped.length>0,dashboard_counts:count(dashboard.sessions),
    counts_scope:'Current dashboard group membership after UI discovery, visibility and filters, intersected with directory selection. Group totals include collapsed and Show More rows. displayed_counts includes only expanded/paged rows, not viewport clipping. dashboard is the unmodified source snapshot; directories, counts and review_ids are the selected result.',
    note:(exact?'':'Snapshot is stale or partial. Counts are last observed, not exact current counts; review can continue from those rows. ')+REVIEW_RULES};
}

// Capture freshness and completeness are separate from whether rows are usable.
export function dashboardRecentlyObserved(runtime,freshness,now) {
  const captured=runtime.dashboard?.captured_at;
  return Boolean(!runtime.dashboard_retained&&freshness.mac_seen_recently&&runtime.checked_at>now-30_000&&captured>now-30_000&&captured<=now);
}

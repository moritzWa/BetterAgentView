// The dashboard defines scope. Native runtime can change priority, but never
// supplies a candidate of its own.
export function confirmedBlocker(status,nativeFresh) {
  return nativeFresh&&(status?.health==='failed'?'failed':['question','approval','failed'].includes(status?.reason)?status.reason:null)||null;
}
export function reviewPlan(rows,nativeStatuses=[],nativeFresh=true,{include_other_sessions=false}={}) {
  const native=new Map(nativeStatuses.map(s=>[s.session_id,s]));
  const projects=new Map();
  const plan=[];
  for(const row of rows) {
    const status=native.get(row.session_id),blocker=confirmedBlocker(status,nativeFresh);
    // Snooze is an owner hold, not an attention label. Only the native backend
    // waking/reclassifying the row can return it to the default review queue.
    if(!include_other_sessions&&(row.category==='scheduled'||row.category==='paused'&&!blocker))continue;
    if(!projects.has(row.directory_id))projects.set(row.directory_id,projects.size);
    const project=projects.get(row.directory_id);
    if(row.id!=='opencode:host:'+row.session_id) {
      plan.push({row,deferral:'unsupported',project,priority:Infinity});
      continue;
    }
    const title=row.title.trim().toLowerCase();
    // Standalone benchmark runs can have no parent link. The benchmark launcher
    // uses the literal title "bench". Don't match project titles that contain it.
    const worker=status?.top_level===false||(title==='bench'&&/(?:^|[/-])bench\/?$/i.test(row.directory_path));
    const monitor=/^(?:passive (?:monitor|watcher)\b|(?:monitor|watcher)$)/.test(title);
    const meaningful=Boolean(blocker);
    const eligible=['needs_input','task_done','project_done','ready_for_review'].includes(row.category);
    const deferral=include_other_sessions?null:worker&&!meaningful?'workers':monitor&&!meaningful?'monitors':!eligible&&!meaningful?(row.category==='working'?'routine_working':'not_ready'):null;
    const priority=row.category==='needs_input'||meaningful?0:
      row.category==='task_done'?1:row.category==='project_done'?2:
      row.category==='ready_for_review'?3:row.category==='working'?4:5;
    plan.push({row,deferral,project,priority,urgent:Boolean(blocker),blocker});
  }
  // Keep projects together within each priority tier, in dashboard order.
  return plan.sort((a,b)=>a.priority-b.priority||a.project-b.project);
}

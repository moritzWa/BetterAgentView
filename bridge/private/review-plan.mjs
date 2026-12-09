// The dashboard defines scope. Native runtime can change priority, but never
// supplies a candidate of its own.
export function reviewPlan(rows,nativeStatuses=[],nativeFresh=true) {
  const native=new Map(nativeStatuses.map(s=>[s.session_id,s]));
  const projects=new Map();
  const plan=[];
  for(const row of rows) {
    if(row.category==='scheduled'||row.category==='paused')continue;
    if(!projects.has(row.directory_id))projects.set(row.directory_id,projects.size);
    const project=projects.get(row.directory_id);
    if(row.id!=='opencode:host:'+row.session_id) {
      plan.push({row,deferral:'unsupported',project,priority:Infinity});
      continue;
    }
    const status=native.get(row.session_id);
    const title=row.title.trim().toLowerCase();
    // Standalone benchmark runs can have no parent link. The benchmark launcher
    // uses the literal title "bench". Don't match project titles that contain it.
    const worker=status?.top_level===false||(title==='bench'&&/(?:^|[/-])bench\/?$/i.test(row.directory_path));
    const monitor=/^(?:passive (?:monitor|watcher)\b|(?:monitor|watcher)$)/.test(title);
    const meaningful=nativeFresh&&(['question','approval','failed'].includes(status?.reason)||['failed','potentially_stalled'].includes(status?.health));
    const exception=meaningful||(nativeFresh&&status?.reason==='reply');
    const deferral=worker&&!meaningful?'workers':monitor&&!meaningful?'monitors':row.category==='working'&&!exception?'routine_working':null;
    const priority=row.category==='needs_input'||((worker||monitor)&&meaningful)?0:
      row.category==='task_done'?1:row.category==='project_done'?2:
      row.category==='ready_for_review'?3:row.category==='working'?4:5;
    const blocker=nativeFresh&&(status?.health==='failed'?'failed':['question','approval','failed'].includes(status?.reason)?status.reason:null)||null;
    plan.push({row,deferral,project,priority,urgent:Boolean(blocker),blocker});
  }
  // Keep projects together within each priority tier, in dashboard order.
  return plan.sort((a,b)=>a.priority-b.priority||a.project-b.project);
}

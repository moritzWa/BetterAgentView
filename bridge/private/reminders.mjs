import {SyncError} from '../sync/projection.mjs';
// Paged native metadata, never a second scheduler. Incomplete captures cannot
// replace the last complete list. Each page stays below one DO value's limit.
export async function writeReminderPage(storage,source,page) {
 return storage.transaction(async tx=>{
  const key='reminder_pages:'+source,stageKey=key+':stage',current=await tx.get(key),stage=await tx.get(stageKey);
  const prefix=key+':'+page.capture_id+':';
  if(current?.capture_id===page.capture_id) {
   if(page.page>=current.pages||JSON.stringify(await tx.get(prefix+page.page))!==JSON.stringify(page.reminders))throw new SyncError('reminder_page_conflict',409);
   if(page.complete&&page.page===current.pages-1&&page.captured_at>=current.captured_at)await tx.put(key,{...current,captured_at:page.captured_at});
   return {ok:true};
  }
  if(current&&page.captured_at<current.captured_at)throw new SyncError('stale_reminder_capture',409);
  let pending=stage;
  if(page.page===0&&stage?.capture_id!==page.capture_id) {
   if(stage)for(let i=0;i<stage.pages;i++)await tx.delete(key+':'+stage.capture_id+':'+i);
   pending={capture_id:page.capture_id,captured_at:page.captured_at,pages:0};
  }
  if(page.page===0&&pending?.capture_id===page.capture_id&&page.captured_at>=pending.captured_at) {
   pending={...pending,captured_at:page.captured_at};await tx.put(stageKey,pending);
  }
  if(!pending||pending.capture_id!==page.capture_id||pending.captured_at!==page.captured_at||page.page>pending.pages)throw new SyncError('reminder_page_gap',409);
  if(page.page<pending.pages) {
   if(JSON.stringify(await tx.get(prefix+page.page))!==JSON.stringify(page.reminders))throw new SyncError('reminder_page_conflict',409);
   return {ok:true};
  }
  await tx.put(prefix+page.page,page.reminders);
  pending={...pending,pages:page.page+1};
  if(page.complete) {
   await tx.put(key,pending);await tx.delete(stageKey);
   if(current)for(let i=0;i<current.pages;i++)await tx.delete(key+':'+current.capture_id+':'+i);
  } else await tx.put(stageKey,pending);
  return {ok:true};
 });
}
export async function readReminders(storage,source,{session_id,include_history=false,cursor,limit=20}={}) {
 return storage.transaction(async tx=>{
  const key='reminder_pages:'+source,meta=await tx.get(key);
  if(!meta)return {snapshot:null,snapshot_state:'unavailable',next_cursor:null};
  let page=0,index=0;
  if(cursor) {
   let decoded;try{decoded=JSON.parse(cursor);}catch{throw new SyncError('invalid_reminder_cursor',409);}
   if(!Array.isArray(decoded)||decoded.length!==5||decoded[0]!==meta.capture_id||decoded[3]!== (session_id??null)||decoded[4]!==include_history||
      !Number.isSafeInteger(decoded[1])||decoded[1]<0||decoded[1]>=meta.pages||!Number.isSafeInteger(decoded[2])||decoded[2]<0)throw new SyncError('reminder_snapshot_changed',409);
   [ ,page,index]=decoded;
  }
  const reminders=[],start=page;
  while(page<meta.pages&&page<start+32) {
   const rows=await tx.get(key+':'+meta.capture_id+':'+page)??[];
   while(index<rows.length) {
    const r=rows[index];
    if((!session_id||r.session_id===session_id)&&(include_history||r.status==='pending')) {
     if(reminders.length===limit)break;
     reminders.push(r);
    }
    index++;
   }
   if(index<rows.length)break;
   page++;index=0;
  }
  const now=Date.now();
  return {snapshot:{available:true,partial:false,captured_at:meta.captured_at,reminders},
   snapshot_state:meta.captured_at<=now&&now-meta.captured_at<30000?'fresh':'stale',
   next_cursor:page<meta.pages?JSON.stringify([meta.capture_id,page,index,session_id??null,include_history]):null};
 });
}

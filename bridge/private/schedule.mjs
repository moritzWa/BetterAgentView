import {SyncError} from '../sync/projection.mjs';
import {z} from 'zod';
import {ScheduleRequest} from '../contracts/contract.mjs';
export function validateSchedule(input,now=Date.now(),checkFuture=true) {
  const parsed=ScheduleRequest.safeParse(input);
  if(!parsed.success)throw new SyncError('invalid_schedule_request',400);
  const s=parsed.data, timed=s.kind==='snooze'||s.kind==='reminder';
  if(timed) {
    if((s.due_at!==undefined)===(s.duration_seconds!==undefined)||!s.text?.trim())throw new SyncError('invalid_schedule_request',400);
    if(s.due_at!==undefined&&(!z.iso.datetime({offset:true}).safeParse(s.due_at).success||!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$/.test(s.due_at)||!Number.isFinite(Date.parse(s.due_at))))throw new SyncError('invalid_schedule_request',400);
    if(checkFuture&&s.due_at!==undefined&&Date.parse(s.due_at)<=now)throw new SyncError('invalid_schedule_request',400);
  } else if(s.due_at!==undefined||s.duration_seconds!==undefined||s.text!==undefined||s.kind==='cancel'&&!s.reminder_id||s.kind==='keep'&&s.reminder_id)throw new SyncError('invalid_schedule_request',400);
  return s;
}
export function normalizeSchedule(s,now=Date.now()) {
  if(s.duration_seconds===undefined)return s;
  const {duration_seconds,...rest}=s;
  return {...rest,due_at:new Date(now+duration_seconds*1000).toISOString()};
}

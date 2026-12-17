import {SyncError} from '../sync/projection.mjs';

export const REVIEW_READ_MS=12_000;
export const reviewRead=name=>name==='list_visible_sessions'||name==='next_visible_session'||name==='list_session_reminders'||name==='schedule_operation_status';
export class ReadTimeout extends SyncError {
  constructor(phase){super('review_read_timeout',504);this.phase=phase;}
}
// One wall-clock budget, including authentication and teardown. A timed-out
// invocation cannot start another dependency call or publish a late candidate.
export class ReadBudget {
  constructor(ms=REVIEW_READ_MS){this.ms=Math.max(1,ms);this.phase='request';this.expired=false;this.cleanups=new Set();}
  onExpire(fn){this.cleanups.add(fn);return ()=>this.cleanups.delete(fn);}
  async run(fn){
    let timer;
    try{return await Promise.race([Promise.resolve().then(fn),new Promise((_,reject)=>{
      timer=setTimeout(()=>{
        this.expired=true;
        reject(new ReadTimeout(this.phase));
        for(const cleanup of this.cleanups)Promise.resolve().then(cleanup).catch(()=>{});
      },this.ms);
    })]);}finally{clearTimeout(timer);}
  }
  check(){if(this.expired)throw new ReadTimeout(this.phase);}
  async step(phase,fn){this.check();this.phase=phase;const result=await fn();this.check();return result;}
  wrap(target,phase){return new Proxy(target,{get:(object,key)=>{
    const value=Reflect.get(object,key,object);
    return typeof value==='function'? (...args)=>this.step(phase,()=>value.apply(object,args)):value;
  }});}
}
// No automatic retries of mutations, grant failures, validation errors, or
// arbitrary failures. The caller must start a new read, not reuse partial data.
export const transientReadError=error=>['ECONNRESET','ECONNREFUSED','ETIMEDOUT','EPIPE','57P01','57P02','57P03','08006'].includes(error?.code)||[502,503,504].includes(error?.status);
export const readTimedOut=error=>error instanceof ReadTimeout||error?.code==='57014'||error?.message==='Query read timeout';
// Own teardown while a connection is still being established, without giving
// waitUntil an unbounded promise if a faulty adapter never resolves at all.
export async function boundedCleanup(work,ms=3500){
  let timer;
  try{await Promise.race([Promise.resolve(work).catch(()=>{}),new Promise(resolve=>{timer=setTimeout(resolve,ms);})]);}
  finally{clearTimeout(timer);}
}

/** @returns {import('@modelcontextprotocol/sdk/types.js').CallToolResult} */
export function reviewErrorResult(tool,code,requestId){
  const retryable=['review_read_timeout','review_read_unavailable'].includes(code);
  const metadata=tool==='list_session_reminders'||tool==='schedule_operation_status';
  const say=metadata?(code==='unauthorized'?'Reminder access has expired. Reconnect BetterAgentView and retry.':code==='review_read_timeout'?'The reminder read timed out. This read made no changes. Retry the same request.':code==='review_read_unavailable'?'The reminder service is temporarily unavailable. This read made no changes. Retry the same request.':'The reminder read failed. Report this request ID to the BetterAgentView operator.'):code==='review_read_timeout'?'The session review request timed out. No session was selected. Retry the same review request.':
    code==='unauthorized'?'Session review access has expired. No session was selected. Reconnect BetterAgentView in ChatGPT and retry.':
    code==='review_read_unavailable'?'The session review service is temporarily unavailable. No session was selected. Retry the same review request.':
    'The session review failed. No session was selected. Report this request ID to the BetterAgentView operator.';
  return {isError:true,...(requestId?{_meta:{bav_request_id:requestId}}:{}),content:[{type:'text',text:JSON.stringify({
    error:code,action:tool,retryable,say_to_owner:say,...(requestId?{request_id:requestId}:{}),
  })}]};
}
export const reviewReadError=(id,tool,code,requestId)=>Response.json({jsonrpc:'2.0',id,result:reviewErrorResult(tool,code,requestId)},{headers:{'Cache-Control':'no-store'}});

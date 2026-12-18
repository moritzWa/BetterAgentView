import { OwnerAuth, OWNER, json, html } from './auth.mjs';
import { openDatabase } from './database.mjs';
import { gateClient } from './gate.mjs';
import { Outbox } from './outbox.mjs';
import { Starts } from './starts.mjs';
import { isEnqueueTool, isScheduleTool, privateMcp } from './mcp.mjs';
import { Timing } from './timing.mjs';
import {ReadTrace,tracedReads} from './read-trace.mjs';
import { SyncStore } from '../sync/store.mjs';
import { privateHandler } from '../sync/http.mjs';
import { digest, SyncError } from '../sync/projection.mjs';
import { RuntimeSnapshot } from './runtime.mjs';
import {publishArtifact} from './artifacts.mjs';
import {ReplyEvents,dohResolve} from './reply-events.mjs';
import {PgEventStore,latestAssistant,grantActive} from './reply-store.mjs';
import {ReminderPage,CheckedRequest,EmptyRequest,ProbeResult,AckRequest,StartAckRequest,routes,toolInputs} from '../contracts/contract.mjs';
import {responseByRoute} from '../contracts/responses.mjs';
import {ReadBudget,reviewRead,reviewReadError,transientReadError,readTimedOut,boundedCleanup,REVIEW_READ_MS} from './read-budget.mjs';
export { WakeGate } from './gate.mjs';

const AUTH_PATHS=new Set(['/register','/authorize','/token','/revoke','/pair/start','/pair/token','/pair','/consent','/auth/google/callback']);
async function wire(schema,request,code='invalid_connector_request') {
  const parsed=schema.safeParse(request.body===null?{}:await request.json().catch(()=>null));
  if(!parsed.success)throw new SyncError(code,400);
  return parsed.data;
}
async function bounded(request,limit,timeout=0) {
  if(!request.body)return request;
  const reader=request.body.getReader(),chunks=[];let n=0;
  let timer;
  const deadline=timeout?new Promise((_,reject)=>{timer=setTimeout(()=>reject(new SyncError('request_body_timeout',408)),timeout);}):null;
  try {
    for(;;) { const {done,value}=await (deadline?Promise.race([reader.read(),deadline]):reader.read());if(done)break;n+=value.length;
      if(n>limit)throw new SyncError('request_too_large',413);chunks.push(value); }
  } catch(error){reader.cancel().catch(()=>{});throw error;}
  finally {clearTimeout(timer);reader.releaseLock();}
  const bytes=new Uint8Array(n);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.length;}
  return new Request(request.url,{method:request.method,headers:request.headers,body:bytes});
}
// Never copy client-supplied names, IDs, arguments, headers, or response bodies into the audit.
const writeTools=new Set(['send_session_message','start_session','hide_session','unhide_session','snooze_session','set_session_reminder','cancel_session_reminder','unsnooze_session','cancel_message','edit_queued_message','cancel_start']);
const writeErrors=new Set([
  'unauthorized','write_permission_required','device_disconnected','session_not_found','start_not_found',
  'invalid_message','invalid_edit_text','message_reference_required','invalid_start','invalid_directory','invalid_read_context','invalid_visibility_request','invalid_schedule_request',
  'directory_not_allowed','operation_id_conflict','context_changed_re_read_and_confirm',
  'history_changed_re_read_and_confirm','cannot_cancel_admitted_or_inflight_message','operation_failed',
]);
const rpcMethods=new Set(['initialize','notifications/initialized','ping','tools/list','tools/call','events/list','events/subscribe','events/unsubscribe']);

// Reply events are off until REPLY_EVENTS=on and the schema is applied. Webhook subscriptions also need EVENTS_KEY.
function replyEventsFor(env,db,gate,{fetch,resolve}) {
  if(env.REPLY_EVENTS!=='on')return null;
  const events=new ReplyEvents({store:new PgEventStore(db,env.EVENTS_KEY),fetch,resolve,
    latestAssistant:(principal,id)=>latestAssistant(db,principal,id),
    grantActive:sub=>grantActive(db,sub),
    watch:(principal,sessions,{live})=>gate.watchAdd(principal.device_id+'|'+principal.database_epoch,sessions,{live})});
  events.subscriptions=Boolean(env.EVENTS_KEY);
  return events;
}
// Runs after the runtime snapshot is stored. Failures are logged by class only and retried on the next snapshot.
async function observeReplies(env,gate,result,{database,fetch,resolve}) {
  let connection;
  try {
    connection=await database(env.DATABASE_URL);
    const principal={owner_id:result.principal.owner_id??OWNER,device_id:result.principal.device_id,database_epoch:result.principal.database_epoch};
    const events=replyEventsFor(env,connection,gate,{fetch,resolve});
    const {logged,resolved}=await events.observe(principal,result.reply_candidates);
    if(resolved.length)await gate.watchResolve(principal.device_id+'|'+principal.database_epoch,resolved);
    if(logged.length&&env.EVENTS_KEY)await gate.deliveryNote((await events.deliverDue()).nextAt);
  } catch {console.error('bridge_reply_observe_failed');}
  finally {await connection?.close?.().catch(()=>{});}
}
// Cron: retry webhooks that are due. The gate says whether any are, so an idle owner never wakes the database.
async function retryDeliveries(env,{database,fetch,resolve}) {
  if(env.REPLY_EVENTS!=='on'||!env.EVENTS_KEY||!env.GATE||!env.DATABASE_URL)return;
  const gate=gateClient(env.GATE,OWNER);
  if(!(await gate.deliveryDue()).due)return;
  let connection;
  try {
    connection=await database(env.DATABASE_URL);
    await gate.deliveryNote((await replyEventsFor(env,connection,gate,{fetch,resolve}).deliverDue()).nextAt);
  } catch {console.error('bridge_reply_delivery_failed');}
  finally {await connection?.close?.().catch(()=>{});}
}
function timingNote(response,name) {
  return response.headers.get('server-timing')?.match(new RegExp('(?:^|, )'+name+';desc="([^"]*)"'))?.[1]??null;
}
async function writeOutcome(response,tool,args) {
  if(response.status===401)return 'unauthorized';
  if(response.status===403)return 'forbidden';
  if(response.status===413)return 'request_too_large';
  if(response.status>=500)return 'server_error';
  if(!response.ok)return 'http_rejected';
  const error=timingNote(response,'error');
  if(error)return writeErrors.has(error)?error:'operation_failed';
  if(timingNote(response,'tool_name')===tool)return isEnqueueTool(tool)?'saved':timingNote(response,'queue_outcome')??'ok';
  // The SDK can reject arguments before the handler sets a timing note.
  // Classify locally; SDK error text can contain input values.
  const rpc=await response.clone().json().catch(()=>null);
  if(rpc?.result?.isError&&!toolInputs[tool].safeParse(args).success)return 'invalid_arguments';
  return 'mcp_rejected_before_handler';
}
export function application({database=openDatabase,writeLog=record=>console.info(record),reviewReadMs=REVIEW_READ_MS,readLog=record=>console.info(record),replyFetch=(...args)=>globalThis.fetch(...args),resolve=host=>dohResolve(host)}={}) {
  const replyIo={database,fetch:replyFetch,resolve};
  const app={async fetch(request,env,envelope,defer,budget,readTrace) {
    const url=new URL(request.url),path=url.pathname;
    if(path==='/health')return json({ok:true,private:true});
    if(path==='/oauth/test-callback')return html('<h1>Authorization callback received</h1><p>The integration test can finish exchanging its one-use code. You can close this tab.</p>');
    if(!env.ISSUER || url.origin!==env.ISSUER || !env.GATE) return json({error:'not_configured'},503);
    const rawGate=gateClient(env.GATE,OWNER),gate=budget?budget.wrap(rawGate,'gate'):rawGate;
    const authHeader=request.headers.get('authorization')??'',token=authHeader.startsWith('Bearer ')?authHeader.slice(7):'';
    let db,connected,closeConnection,removeCleanup;
    try {
      if(Number(request.headers.get('content-length')??0)>1_000_000)throw new SyncError('request_too_large',413);
      if(path.startsWith('/.well-known/'))return await new OwnerAuth(null,env).handle(request)??json({error:'not_found'},404);
      if(path==='/')return new Response('AgentVoice private bridge. Pair a device to get started.',{headers:{'Cache-Control':'no-store'}});
      if(path===routes.checked && request.method==='POST') {
        if(!/^[A-Za-z0-9_-]{43}$/.test(token))throw new SyncError('unauthorized',401);
        const body=await wire(CheckedRequest,request);
        await gate.checked(await digest(token),{complete:body?.complete!==false,skipped:Number(body?.skipped)||0,behind:Number(body?.behind)||0,behind_since:Number(body?.behind_since)||null});
        return json({ok:true}); // No Neon query. A partial scan does not stamp history fresh.
      }
      if(path===routes.poll && request.method==='POST') {
        if(!/^[A-Za-z0-9_-]{43}$/.test(token))throw new SyncError('unauthorized',401);
        await wire(EmptyRequest,request);
        const value=await gate.poll(await digest(token));
        return json({pending:value.pending,generation:value.generation,active_until:value.active_until,runtime_alert:value.runtime_alert??null,probe:value.probe??null}); // No Neon query.
      }
      if(path===routes.probe && request.method==='POST') {
        if(!/^[A-Za-z0-9_-]{43}$/.test(token))throw new SyncError('unauthorized',401);
        const result=await wire(ProbeResult,await bounded(request,100_000));
        await gate.probeWrite(await digest(token),result);return json({ok:true}); // No Neon query.
      }
      if(path===routes.runtime && request.method==='POST') {
        if(!/^[A-Za-z0-9_-]{43}$/.test(token))throw new SyncError('unauthorized',401);
        request=await bounded(request,850_000);
        const body=await request.json();
        // Legacy desktop captures may be in flight during a rollout. Accept the
        // native update, but never validate/store desktop presentation as owner data.
        if(body&&typeof body==='object'&&!Array.isArray(body)) {
          delete body.dashboard;
          delete body.snapshot_trace;
        }
        const parsed=RuntimeSnapshot.safeParse(body);
        if(!parsed.success){console.warn('bridge_owner_view_runtime_rejected',{received_at:Date.now(),reason:'invalid_runtime_snapshot'});throw new SyncError('invalid_runtime_snapshot',400);}
        const stored=await gate.setRuntime(await digest(token),parsed.data);
        if(stored?.reply_candidates?.length&&env.REPLY_EVENTS==='on'&&env.DATABASE_URL) {
          const work=observeReplies(env,gate,stored,replyIo);
          if(defer)defer(work);else await work;
        }
        return json({ok:true});
      }
      if(readTrace)readTrace.stage='authentication';
      if(AUTH_PATHS.has(path)) {
        const ip=request.headers.get('cf-connecting-ip')??'local';
        const rate=await gate.rate(await digest(`${ip}:${path}`));
        if(!rate.allowed)throw new SyncError('rate_limited',429);
      } else if(!token) {
        return new Response(null,{status:401,headers:{'Cache-Control':'no-store','WWW-Authenticate':`Bearer resource_metadata="${env.ISSUER}/.well-known/oauth-protected-resource/mcp"`}});
      }
      request=await bounded(request,AUTH_PATHS.has(path)?32_000:1_000_000);
      if(!env.DATABASE_URL)throw new SyncError('not_configured',503);
      const timing=new Timing();
      if(readTrace)readTrace.stage='database_connect';
      if(budget)budget.phase='connect';
      const connection=timing.time('connect',()=>database(env.DATABASE_URL,{reviewRead:Boolean(budget)}));
      let closing;
      closeConnection=()=>closing??=connection.then(value=>value.close());
      if(budget)removeCleanup=budget.onExpire(()=>{
        const cleanup=boundedCleanup(closeConnection());
        defer?.(cleanup);
        return cleanup;
      });
      connected=await connection;
      db=budget?budget.wrap(connected,'database'):connected;
      budget?.check();
      const auth=await new OwnerAuth(db,env,{gate}).handle(request);if(auth)return auth;
      const store=new SyncStore(db),outbox=new Outbox(db,gate),starts=new Starts(db,gate);
      if(path==='/v1/timings' && request.method==='GET') {
        await store.authenticate(token,'read');
        return json(await gate.callLog(Math.min(336,Math.max(1,Number(url.searchParams.get('hours'))||24))));
      }
      if(path===routes.reminderPage && request.method==='POST') {
        request=await bounded(request,96000);
        await store.authenticate(token,'sync');
        const page=await wire(ReminderPage,request,'invalid_reminder_page');
        if(new TextEncoder().encode(JSON.stringify(page)).length>96000)throw new SyncError('invalid_reminder_page',413);
        return json(await gate.setReminders(await digest(token),page));
      }
      if(path==='/mcp') {
        if(readTrace)readTrace.stage='authentication';
        const principal=await timing.time('auth',()=>store.authenticate(token,'read'));
        if(readTrace){try{readTrace.bind(principal,envelope.params?.arguments);}catch{readTrace.fields.diagnostic_error=true;}readTrace.stage='freshness';}
        const tool=envelope?.method==='tools/call'?envelope.params?.name:null;
        const queueWrite=isEnqueueTool(tool)||isScheduleTool(tool)||tool==='cancel_message'||tool==='edit_queued_message';
        const initialPresence=queueWrite?undefined:await timing.time('touch',()=>gate.activity(`${principal.device_id}|${principal.database_epoch}`));
        if(readTrace)readTrace.stage='dispatch';
        return await privateMcp(request,{db,store,principal,gate,timing,initialPresence,defer,readBudget:budget,readTrace,replyEvents:replyEventsFor(env,db,gate,replyIo)});
      }
      if(path===routes.lease && request.method==='POST') {
        await wire(EmptyRequest,request);
        const principal=await store.authenticate(token,'sync'),value=await gate.inspect(await digest(token));
        // Old connectors must never interpret a registry operation as a prompt.
        const message=await outbox.lease(principal,url.searchParams.get('session_visibility')==='1',url.searchParams.get('session_scheduling')==='1');
        if(!message)await gate.clear(`${principal.device_id}|${principal.database_epoch}`,value.generation);
        if(message?.action)return json({message:null,visibility:message});
        return json({message});
      }
      if(path===routes.ack && request.method==='POST') {
        const principal=await store.authenticate(token,'sync');return json(await outbox.ack(principal,await wire(AckRequest,request,'invalid_receipt')));
      }
      if(path===routes.startLease && request.method==='POST') {
        await wire(EmptyRequest,request);
        const principal=await store.authenticate(token,'sync');
        return json({start:await starts.lease(principal)});
      }
      if(path===routes.startAck && request.method==='POST') {
        const principal=await store.authenticate(token,'sync'),ack=await wire(StartAckRequest,request,'invalid_receipt'),receipt=await starts.ack(principal,ack);
        // A started session has no history yet, so its first reply is what we watch for.
        if(ack.session_id&&ack.status==='started')await replyEventsFor(env,db,gate,replyIo)?.watchSessions(principal,[ack.session_id]).catch(()=>console.error('bridge_reply_watch_failed'));
        return json(receipt);
      }
      if((path===routes.cursors || path===routes.verify) && request.method==='POST') {
        const principal=await store.authenticate(token,'sync');
        const body=await request.json();
        return json(path===routes.cursors?await store.cursors(principal,body):await store.verify(principal,body));
      }
      if(path===routes.artifact && request.method==='POST') {
        const principal=await store.authenticate(token,'sync');
        return json(await publishArtifact(db,principal,await request.json()));
      }
      return await privateHandler(store)(request);
    } catch(e) {
      if(budget&&(readTimedOut(e)||transientReadError(e)))throw e;
      if(e instanceof SyncError){const response=json({error:e.code},e.status);if(e.status===401)response.headers.set('WWW-Authenticate',`Bearer resource_metadata="${env.ISSUER}/.well-known/oauth-protected-resource/mcp"`);return response;}
      if(e?.status===401)return json({error:'unauthorized'},401);
      // Static class/code only. Never log the message, stack, URL, token or SQL.
      const name=/^[A-Za-z]{1,60}$/.test(e?.name??'')?e.name:'Error';
      const code=/^[A-Z0-9_]{1,60}$/.test(String(e?.code??''))?String(e.code):'UNKNOWN';
      console.error('bridge_request_failed',name,code);
      return json({error:'request_failed'},500); // Deliberately no SQL, token or body logging.
    } finally {
      // Never let a websocket close swallow a fully computed MCP response.
      // Production adapter has its own bounded close; the outer read deadline
      // also covers injected adapters and server/transport teardown.
      try{if(budget&&!budget.expired)budget.phase='cleanup';await closeConnection?.();}catch{console.error('bridge_db_close_failed');}
      finally{removeCleanup?.();}
    }
  }};
  return {async scheduled(event,env,ctx) {
    ctx.waitUntil(retryDeliveries(env,replyIo));
  },async fetch(request,env,ctx) {
    const url=new URL(request.url),started=Date.now();
    if(url.pathname==='/mcp'&&request.method==='POST'){
      try{request=await bounded(request,1_000_000,Math.min(reviewReadMs,3000));}
      catch(error){return json({error:error instanceof SyncError?error.code:'invalid_request'},error instanceof SyncError?error.status:400);}
    }
    // Which tool a call named, from the JSON-RPC envelope only; never its arguments.
    const envelope=url.pathname==='/mcp'&&request.method==='POST'&&Number(request.headers.get('content-length')??0)<=1_000_000
      ?await request.clone().json().catch(()=>null):null;
    const tool=envelope?.method==='tools/call'&&writeTools.has(envelope.params?.name)?envelope.params.name:null;
    const audit=tool?{request_id:crypto.randomUUID(),tool}:null;
    if(audit)writeLog({event:'bridge_mcp_write_received',...audit,at_ms:started});
    const readTool=envelope?.method==='tools/call'&&reviewRead(envelope.params?.name)?envelope.params.name:null;
    const readTrace=envelope?.method==='tools/call'&&(tracedReads.has(envelope.params?.name)||readTool)?new ReadTrace(envelope.params.name):null;
    const readAudit=readTool?{request_id:readTrace.request_id,tool:readTool}:null;
    const budget=readTool?new ReadBudget(reviewReadMs-(Date.now()-started)):null;
    if(budget)budget.requestId=readAudit.request_id;
    if(readAudit)writeLog({event:'bridge_mcp_read_received',...readAudit,at_ms:started});
    else if(readTrace)readLog({event:'bridge_mcp_read_received',request_id:readTrace.request_id,tool:readTrace.tool,at_ms:started});
    let response;
    try {
      const execute=async()=>{
        if(budget)budget.retryError=null;
        readTrace?.beginAttempt();
        const value=await app.fetch(budget?request.clone():request,env,envelope,ctx?.waitUntil?.bind(ctx),budget,readTrace);
        if(budget?.retryError)throw budget.retryError;
        return value;
      };
      response=budget?await budget.run(async()=>{
        try{return await execute();}catch(error){
          if(!transientReadError(error))throw error;
          if(readTrace){readTrace.fields.failure_stage=readTrace.stage;readTrace.fields.error_code='review_read_unavailable';}
          budget.check();
          return execute(); // Fresh connection and authentication, never partial results.
        }
      }):await execute();
    }
    catch(error) {
      if(readAudit&&(readTimedOut(error)||transientReadError(error))){
        if(readTrace){readTrace.fields.failure_stage=['request','connect','database','gate','cleanup'].includes(error.phase)?error.phase:readTrace.stage;readTrace.fields.error_class=readTimedOut(error)?'timeout':'transient';readTrace.fields.error_code=readTimedOut(error)?'review_read_timeout':'review_read_unavailable';}
        response=reviewReadError(envelope.id,readTool,readTimedOut(error)?'review_read_timeout':'review_read_unavailable',readAudit.request_id);
        response.headers.set('Server-Timing',`error;desc="${readTimedOut(error)?'review_read_timeout':'review_read_unavailable'}"`);
      } else {
      if(audit)writeLog({event:'bridge_mcp_write_outcome',...audit,at_ms:Date.now(),reason:'worker_exception'});
      if(readTrace)readLog({event:'bridge_mcp_read_outcome',request_id:readTrace.request_id,tool:readTrace.tool,at_ms:Date.now(),failure_stage:readTrace.stage,result_state:'worker_exception'});
      throw error;
      }
    }
    if(readAudit&&response.status>=500){
      response=reviewReadError(envelope.id,readTool,'review_read_failed',readAudit.request_id);
      response.headers.set('Server-Timing','error;desc="review_read_failed"');
    }
    if(readAudit)response.headers.set('X-Request-Id',readAudit.request_id);
    if(readAudit)writeLog({event:'bridge_mcp_read_outcome',...readAudit,at_ms:Date.now(),ms:Date.now()-started,http_status:response.status,
      phase:budget.phase,reason:timingNote(response,'error')??(response.ok?'returned':'http_rejected')});
    if(audit)writeLog({event:'bridge_mcp_write_outcome',...audit,at_ms:Date.now(),http_status:response.status,
      reason:await writeOutcome(response,tool,envelope.params.arguments)});
    const schema=responseByRoute[url.pathname];
    if(readTrace) {
      response.headers.set('X-BAV-Request-ID',readTrace.request_id);
      response.headers.set('X-Request-Id',readTrace.request_id);
      // SDK argument validation happens before a registered handler is entered.
      if(readTrace.stage==='dispatch'&&!toolInputs[readTrace.tool].safeParse(envelope.params?.arguments).success){readTrace.fields.failure_stage='input_validation';readTrace.fields.error_code='invalid_arguments';}
    }
    // Authenticated MCP calls only: they are the ones that carry Server-Timing.
    const logTimings=envelope&&env.GATE&&response.headers.has('server-timing')&&(!readTrace||readTrace.scope!==undefined);
    if(logTimings||readTrace) {
      const header=response.headers.get('server-timing')??'',note=name=>header.match(new RegExp(`${name};desc="([^"]*)"`))?.[1]??null;
      const name=envelope.params?.name;
      const tool=typeof name==='string'&&Object.hasOwn(toolInputs,name)?name:null;
      const snapshotState=note('visible_snapshot_state'),snapshotAge=note('visible_snapshot_age_ms'),reviewState=note('review_state');
      const record={t:started,ms:Date.now()-started,method:rpcMethods.has(envelope.method)?envelope.method:null,
        tool,status:response.status,...(readAudit?{phase:budget.phase}:{}),
        result_chars:Number(note('result_chars'))||null,error:note('error'),
        ...(snapshotState?{snapshot_state:snapshotState,snapshot_age_ms:snapshotAge===null?null:Number(snapshotAge)}:{}),
        ...(reviewState?{review_state:reviewState}:{}),
        ...(note('lookup_state')?{lookup_state:note('lookup_state')}:{}),
        ...(note('history_state')?{history_state:note('history_state')}:{}),
        ...(note('message_count')!==null?{message_count:Number(note('message_count'))}:{}),
        phases:Object.fromEntries([...header.matchAll(/(?:^|, )([a-z_]+);dur=([\d.]+)/g)].map(m=>[m[1],Math.round(Number(m[2]))]))};
      // Clone before returning; read and hash it off the response path. Never
      // claim client receipt: we can only prove the envelope the Worker built.
      const copy=readTrace?response.clone():null;
      const persist=async()=>{
        const detail=readTrace?await readTrace.outcome(copy):{};
        if(readTrace)readLog({...record,...detail,event:readAudit?'bridge_mcp_read_fingerprint':'bridge_mcp_read_outcome',at_ms:Date.now()});
        if(logTimings)try{await gateClient(env.GATE,OWNER).logCall({...record,...detail});}
        catch {console.warn('bridge_mcp_trace_persist_failed',{...(readTrace?{request_id:readTrace.request_id}:{}),tool});}
      };
      if(ctx?.waitUntil)ctx.waitUntil(persist());else await persist();
    }
    if(response.ok&&schema) {
      const parsed=schema.safeParse(await response.clone().json().catch(()=>null));
      if(!parsed.success){console.error('bridge_response_contract_failed');return json({error:'invalid_server_response'},500);}
    }
    return response;
  }};
}
export default application();

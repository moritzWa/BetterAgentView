/** Strip anything that could carry a credential from text printed by the gate:
 * URLs keep only scheme, host and port; bearer/basic tokens, key=value secrets and long opaque tokens go. */
export function redact(text) {
  return String(text)
    .replace(/\b([a-z][a-z0-9+.-]*):\/\/(?:[^\s/@'"]*@)?([^\s/?#'"]+)[^\s'"]*/gi,'$1://$2')
    .replace(/\b(Bearer|Basic)\s+\S+/gi,'$1 <redacted>')
    .replace(/\b(token|password|passwd|secret|api[_-]?key|authorization)(["']?\s*[=:]\s*)("[^"]*"|'[^']*'|\S+)/gi,'$1$2<redacted>')
    .replace(/[A-Za-z0-9_-]{40,}/g,'<redacted>');
}

/** The real, credential-free reason for a failure: message, error code and nested cause. */
export function describeFailure(error,limit=800) {
  // JSON.parse messages quote the start of the document, which can be a credentials file.
  if(error instanceof SyntaxError)return 'invalid JSON (content withheld)';
  const raw=error instanceof Error?error.message:String(error);
  const parts=[raw];
  if(typeof error?.code==='string'&&!raw.includes(error.code))parts.push(`(${error.code})`);
  const cause=error?.cause&&(error.cause.code??error.cause.message);
  if(cause&&!raw.includes(cause))parts.push(`cause: ${cause}`);
  return redact(parts.join(' ')).replace(/\s*\n\s*/g,' | ').slice(0,limit);
}

/** Accept native V2 service discovery and AgentView's retained supervisor record. */
export function nativeConnection(server) {
  if(server.api!=='v2'&&!String(server.version).startsWith('2.'))throw new Error('Release gate requires the actual V2 service');
  const url=new URL(server.url??`http://127.0.0.1:${server.port}`);
  if(url.protocol!=='http:'||!['127.0.0.1','localhost','[::1]'].includes(url.hostname)||url.username||url.password||url.pathname!=='/'||url.search||url.hash)throw new Error('Release gate requires a local native service');
  if(typeof server.password!=='string'||!server.password)throw new Error('Native service credentials unavailable');
  return {base:url.origin,authorization:'Basic '+Buffer.from(`${server.username??'opencode'}:${server.password}`).toString('base64')};
}

/** Fail closed on stale, partial, missing or incorrectly labelled observations. */
export function matchesObservation(value,{id,status,since,now}) {
  if(value?.status_fresh!==true||value.mac_seen_recently!==true||value.partial!==false||value.truncated===true)return false;
  const at=value.status_observed_at;
  if(!Number.isSafeInteger(at)||at<since||at>now||now-at>=30_000)return false;
  const rows=value.sessions?.filter(row=>row.session_id===id)??[];
  return status==='absent'?rows.length===0:rows.length===1&&rows[0].status===status;
}

/** The driver supplies real native operations and MCP calls. No fake publication,
 * manual sync or restart is allowed between phases: the installed daemon must
 * discover each transition itself. Cleanup is part of passing, even on failure. */
export async function verifyTransitions(io,{timeoutMs=120_000,pollMs=1000}={}) {
  const observations=[];
  let fixture,work,originalError;
  async function wait(status,since,phase) {
    const deadline=io.now()+timeoutMs;
    let last, polls=0;
    while(io.now()<deadline) {
      const value=await io.read(fixture);
      polls++;
      const rows=value?.sessions?.filter(row=>row.session_id===fixture.id)??[];
      last={observed_at:value?.status_observed_at??null,fresh:value?.status_fresh??null,
        mac_seen:value?.mac_seen_recently??null,partial:value?.partial??null,truncated:value?.truncated??null,
        statuses:rows.map(row=>row.status),reasons:rows.map(row=>row.reason??null)};
      if(matchesObservation(value,{id:fixture.id,status,since,now:io.now()})) {
        observations.push({status,observed_at:value.status_observed_at,latency_ms:io.now()-since});
        return;
      }
      await io.sleep(pollMs);
    }
    let native=null;
    try{native=(await io.describe?.(fixture))??null;}catch{/* Diagnostics must not mask the timeout. */}
    throw Object.assign(new Error(`Release gate timed out waiting for fresh ${status} status: ${JSON.stringify({phase,since,polls,last,native})}`),{gateStep:`wait for ${status} status (${phase})`});
  }
  try {
    let since=io.now();fixture=await io.create();
    await wait('done',since,'after_create');
    since=io.now();work=await io.start(fixture);
    await wait('working',since,'after_start');
    since=io.now();await io.stop(work);work=null;
    await wait('done',since,'after_stop');
  } catch(error) {originalError=error;}
  const failures=[];
  if(work)try{await io.stop(work);}catch(error){failures.push('probe shell cleanup failed: '+describeFailure(error));}
  if(fixture)try{
    const since=io.now();await io.remove(fixture);await wait('absent',since,'after_remove');
  }catch(error){failures.push('probe session cleanup failed: '+describeFailure(error));}
  try{await io.finish();}catch(error){failures.push('diagnostic credential cleanup failed: '+describeFailure(error));}
  if(originalError||failures.length)throw Object.assign(new Error([originalError?.message,...failures].filter(Boolean).join('; ')),{gateStep:originalError?.gateStep??(failures.length?'transition cleanup':undefined)});
  return observations;
}

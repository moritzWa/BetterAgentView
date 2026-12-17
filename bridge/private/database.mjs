import { Client } from '@neondatabase/serverless';

// pg/neon emits these exact, code-less transport errors. Normalize only at
// the driver boundary, never arbitrary application messages or SQL failures.
export function normalizeReadError(error){
  if(!error?.code&&['Connection terminated unexpectedly','Connection terminated','timeout expired'].includes(error?.message))
    error.code=error.message==='timeout expired'?'ETIMEDOUT':'ECONNRESET';
  return error;
}
async function closeReadClient(client) {
  let timer;
  try{await Promise.race([client.end(),new Promise(resolve=>{timer=setTimeout(resolve,250);})]);}
  finally{clearTimeout(timer);}
}
// One client per Worker request; never share a transaction-bearing client across requests.
export async function openDatabase(url,{reviewRead=false}={}) {
  const client = new Client(reviewRead?{connectionString:url,connectionTimeoutMillis:3000,query_timeout:4000,statement_timeout:4000}:url);
  // A late websocket error must not become an unhandled event after a read
  // deadline. Query/connect still reject normally with their original error.
  if(reviewRead)client.on('error',()=>{});
  try{await client.connect();}catch(error){
    if(reviewRead)await closeReadClient(client).catch(()=>{});
    throw reviewRead?normalizeReadError(error):error;
  }
  return {
    query: (sql, args) => reviewRead?client.query(sql,args).catch(error=>{throw normalizeReadError(error);}):client.query(sql,args),
    transaction: async fn => {
      await client.query('BEGIN');
      try { const value = await fn(client); await client.query('COMMIT'); return value; }
      catch (e) { await client.query('ROLLBACK'); throw e; }
    },
    close: () => reviewRead?closeReadClient(client):client.end(),
  };
}

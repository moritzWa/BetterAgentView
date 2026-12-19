// Operator-only, idempotent: adds the reply-event tables to the existing database and grants the
// runtime role. Additive (CREATE ... IF NOT EXISTS); touches no existing table.
import {execFileSync} from 'node:child_process';
import {readFile} from 'node:fs/promises';
import {openDatabase} from '../private/database.mjs';

const project=process.env.NEON_PROJECT_ID??'frosty-pond-48075355';
const url=execFileSync('neonctl',['connection-string','--project-id',project,'--role-name','neondb_owner','--pooled'],{encoding:'utf8'}).trim();
const schema=await readFile(new URL('../private/schema.sql',import.meta.url),'utf8');
const section=schema.slice(schema.indexOf('-- Reply events:'));
if(!section.includes('av_reply_events'))throw new Error('reply-event section not found');
const tables=['av_reply_events','av_event_subs','av_event_deliveries','av_reply_state'];
const db=await openDatabase(url);
try {
  await db.transaction(async tx=>{
    await tx.query(section);
    for(const table of tables)await tx.query(`GRANT SELECT,INSERT,UPDATE,DELETE ON TABLE ${table} TO agentvoice_runtime`);
    await tx.query('GRANT USAGE,SELECT ON SEQUENCE av_reply_events_seq_seq TO agentvoice_runtime');
  });
  const seen=(await db.query("SELECT table_name,has_table_privilege('agentvoice_runtime',table_name,'INSERT') AS runtime_insert FROM information_schema.tables WHERE table_schema='public' AND table_name=ANY($1)",[tables])).rows;
  const sequence=(await db.query("SELECT has_sequence_privilege('agentvoice_runtime','av_reply_events_seq_seq','USAGE') AS usage")).rows[0];
  console.log(JSON.stringify({tables:seen,sequence}));
} finally {await db.close();}

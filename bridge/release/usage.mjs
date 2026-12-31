// Month-to-date Neon usage against the Free limits. Read-only, needs a signed-in neonctl.
import { execFileSync } from 'node:child_process';

const PROJECT='frosty-pond-48075355',LIMITS={egress_gb:5,compute_hours:100};
const project=JSON.parse(execFileSync('neonctl',['projects','get',PROJECT,'-o','json'],{encoding:'utf8'}));
const start=Date.parse(project.consumption_period_start),end=Date.parse(project.consumption_period_end);
const elapsed=Math.max(1,Date.now()-start)/(end-start);
const used={egress_gb:project.data_transfer_bytes/1e9,compute_hours:project.compute_time_seconds/3600};
for(const [name,limit] of Object.entries(LIMITS)) {
  const projected=used[name]/elapsed;
  console.log(`${name}: ${used[name].toFixed(2)} of ${limit} used, on pace for ${projected.toFixed(1)}${projected>limit?' (OVER)':''}`);
}

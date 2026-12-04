import {execFileSync} from 'node:child_process';
import {invalidateReceipt,reportFailure,runLiveGate} from './live.mjs';

await invalidateReceipt();
execFileSync('wrangler',['deploy','--config','wrangler.private.jsonc'],{stdio:'inherit',timeout:120_000});
try{await runLiveGate();}catch(error){reportFailure(error);process.exit(1);}
console.log('Next check: run the OpenCode MCP smoke test (SETUP.md#mcp-client-smoke-test).');

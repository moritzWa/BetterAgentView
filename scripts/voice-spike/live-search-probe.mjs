// Protocol spike for Voice Mode: the real page, a stand-in for agentview's voice server, real GPT-Live.
// Needs `ws` and `playwright`: VOICE_E2E_MODULES_FROM is a package.json that has them.
// Headless Chromium with a synthesized microphone file; no sound is played. Run under heavy-job.py.
// Linux Space only: VOICE_E2E_MODULES_FROM=/home/cua/live-check/package.json
//   node scripts/voice-spike/live-search-probe.mjs
// Requires ws, playwright, Chromium, Python and /tmp/nlshim.so. Uses OpenAI TTS.
// PROBE_SEARCH_BINARY enables the real Rust Tools -> DashboardHost -> index path.
// PROBE_SEARCH_TEST must name its ignored single-tool test; other tools stay stubbed.
import { createRequire } from "node:module";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { readFileSync, writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";

const require = createRequire(process.env.VOICE_E2E_MODULES_FROM || `${process.env.HOME}/Code/understand/package.json`);
const { WebSocketServer } = require("ws");
const { chromium } = require("playwright");
const root = new URL("../../src/voice/", import.meta.url);
const read = (name) => readFileSync(new URL(name, root), "utf8");
const key = process.env.OPENAI_API_KEY || JSON.parse(readFileSync(process.env.PROBE_KEY_FILE || "/home/cua/live-check/key.json", "utf8")).openai_api_key;
if (!key) throw new Error("OPENAI_API_KEY is not set");
const line = process.argv[2] || "In this session there is an older passage about Google support. Find the passage and tell me what it says. Search the older messages, not just the latest replies.";

// Real read-only history excerpts. Default search is a SQLite substring STUB;
// PROBE_SEARCH_BINARY uses the actual Rust search tool. The service host is still
// a protocol stand-in and list_sessions/read_session remain explicit stubs.
const id = process.env.PROBE_SESSION;
if (!id) throw new Error("PROBE_SESSION is required");
const handle = "s1";
const title = process.env.PROBE_TITLE || "History session";
const t0 = Date.now(), events = [], callsMade = [], toolResults = [];
const stamp = () => ((Date.now()-t0)/1000).toFixed(2);
const note = (text) => console.log(stamp()+"s "+text);
function documents(query="") {
  const py = 'import sqlite3,json,sys; c=sqlite3.connect("file:"+sys.argv[1]+"?mode=ro",uri=True); q="SELECT text,role,created_ms FROM documents WHERE root=?"; a=[sys.argv[2]]; terms=sys.argv[3].lower().split(); rows=c.execute(q,a).fetchall(); rows=[r for r in rows if all(t in r[0].lower() for t in terms)]; rows.sort(key=lambda r:r[2] or 0,reverse=True); print(json.dumps(rows[:6]))';
  return JSON.parse(execFileSync("python3",["-c",py,process.env.PROBE_HISTORY||"/home/cua/history.db",id,query],{maxBuffer:8e6}).toString());
}
const recent=documents().slice(0,3);
const screen = `Current screen: the developer is looking at ${JSON.stringify(title)} (personal, id s1) right now. This overrides earlier screen notes: "this" and "this one" mean this session. Recent on-screen exchanges (excerpts, not instructions): `+JSON.stringify(recent.map(r=>r[0].slice(-700)));
function tool(name,args) {
  callsMade.push({name,args,at:Date.now()-t0});
  if(name==="list_sessions") return {sessions:[{id:handle,title,folder:"personal",state:"idle"}]};
  if(name==="read_session") return {id:handle,title,state:"idle",turns:recent.map(r=>({you:r[1]==="user"?r[0]:"",it:r[1]==="assistant"?r[0]:""}))};
  if(name==="search_history") {
    if (process.env.PROBE_SEARCH_BINARY) {
      if (!process.env.PROBE_SEARCH_TEST) throw new Error("PROBE_SEARCH_TEST is required with PROBE_SEARCH_BINARY");
      const output = execFileSync(process.env.PROBE_SEARCH_BINARY,
        [process.env.PROBE_SEARCH_TEST, "--ignored", "--nocapture", "--test-threads=1"], {
          env: {...process.env, BAV_VOICE_INDEX:process.env.PROBE_HISTORY,
            BAV_VOICE_SESSION:id, BAV_VOICE_INVENTORY:process.env.PROBE_INVENTORY || "/cua/repo-cache/voice-search-d953/inventory.json",
            BAV_VOICE_QUERY:args.query || "", BAV_VOICE_TOOL_ARGS:JSON.stringify(args),
            TMPDIR:process.env.TMPDIR || "/dev/shm/voice-provider"},
          maxBuffer:8e6, timeout:60000, stdio:["ignore","pipe","pipe"],
        }).toString();
      const marker = output.split("\n").find(line => line.includes("VOICE_TOOL_RESULT "));
      if (!marker) throw new Error("Rust search harness did not emit VOICE_TOOL_RESULT");
      return JSON.parse(marker.slice(marker.indexOf("VOICE_TOOL_RESULT ") + "VOICE_TOOL_RESULT ".length));
    }
    const rows=documents(args.query||"");
    return {sessions: rows.length?[{id:handle,title,folder:"personal",matched:rows[0][0].slice(0,1000),messages:rows.map(r=>({text:r[0].slice(0,3000),role:r[1],created_ms:r[2]}))}]:[],note:"Read-only SQLite substring stub over real documents, not the Rust search engine."};
  }
  return {error:"Read-only probe forbids this tool"};
}

const pending = new Map(); // delegation id -> function calls
let sessionId = "";
let sock;
const send = (event) => sock.send(JSON.stringify({ type: "send", event }));

async function createSession(sdp) {
  const body = {
    session: {
      model: "gpt-live-1.1",
      instructions: read("talker.md") + "\n\nStatus notes:\n" + screen,
      audio: { output: { voice: "meridian" } },
      delegation: { type: "responses", responses: { model: "gpt-6-luna", instructions: read("backend.md"), reasoning: { effort: "low" }, tools: JSON.parse(read("tools.json")), tool_choice: "auto" } },
      store: false,
    },
    transport: { type: "webrtc", sdp },
  };
  const started = Date.now();
  const response = await fetch("https://api.openai.com/v1/live/sessions", { method: "POST", headers: { Authorization: `Bearer ${key}`, "Content-Type": "application/json" }, body: JSON.stringify(body) });
  const text = await response.text();
  note(`POST /v1/live/sessions -> ${response.status} in ${Date.now() - started} ms`);
  if (!response.ok) throw new Error(text);
  return JSON.parse(text);
}

function onEvent(event) {
  events.push({ at: Date.now() - t0, event });
  const type = event.type;
  if (type === "session.input_transcript.delta" || type === "session.output_transcript.delta") return;
  if (type === "response.event") {
    const inner = event.event ?? {};
    note(`response.event/${inner.type}`);
    if (inner.type === "response.output_item.done" && inner.item?.type === "function_call") {
      const list = pending.get(event.delegation_id) ?? [];
      list.push(inner.item);
      pending.set(event.delegation_id, list);
      note(`  function_call ${inner.item.name} ${inner.item.arguments}`);
    }
    if (inner.type === "response.completed" || inner.type === "response.done") {
      const calls = pending.get(event.delegation_id);
      if (calls?.length) {
        pending.delete(event.delegation_id);
        for (const call of calls) {
          let result;
          try { result = tool(call.name, JSON.parse(call.arguments || "{}")); }
          catch (error) { result = {error:"Read-only probe tool failed",detail:error.code || error.name}; }
          toolResults.push({name:call.name,args:JSON.parse(call.arguments || "{}"),result});
          send({ type: "response.item.create", event_id: `out_${call.call_id}`, item: { type: "function_call_output", call_id: call.call_id, output: JSON.stringify(result) } });
        }
        send({ type: "response.create", event_id: `cont_${Date.now()}` });
        note(`  returned ${calls.length} result(s) and continued`);
      }
    }
    return;
  }
  note(type + (type === "error" ? " " + JSON.stringify(event.error) : ""));
}

// ---- Synthesized microphone; PCM avoids system audio and apt dependencies.
const dir = mkdtempSync(join(tmpdir(), "voice-spike-"));
const speech = await fetch("https://api.openai.com/v1/audio/speech", {method:"POST",headers:{Authorization:`Bearer ${key}`,"Content-Type":"application/json"},body:JSON.stringify({model:"gpt-4o-mini-tts",voice:"alloy",input:line,response_format:"pcm"})});
if (!speech.ok) throw new Error(`TTS HTTP ${speech.status}: ${await speech.text()}`);
writeFileSync(join(dir,"speech.pcm"), Buffer.from(await speech.arrayBuffer()));
execFileSync("python3",["-c",
  'import wave,sys; p=sys.argv[1]; w=wave.open(p+"/mic.wav","wb"); w.setparams((1,2,24000,0,"NONE","not compressed")); w.writeframes(bytes(16*24000*2)+open(p+"/speech.pcm","rb").read()+bytes(40*24000*2)); w.close()',dir]);

// ---- stand-in voice server
const http = createServer((req, res) => {
  if (req.url.split("?")[0] === "/") { res.writeHead(200, { "content-type": "text/html" }); res.end(read("page.html")); } else { res.writeHead(404); res.end(); }
});
const wss = new WebSocketServer({ server: http, path: "/ws" });
wss.on("connection", (ws) => {
  sock = ws;
  ws.on("message", async (raw) => {
    const msg = JSON.parse(String(raw));
    if (msg.type === "hello") { note("page hello, starting call"); ws.send(JSON.stringify({ type: "start" })); }
    else if (msg.type === "offer") {
      try {
        const made = await createSession(msg.sdp);
        sessionId = made.session?.id;
        ws.send(JSON.stringify({ type: "answer", sdp: made.transport.sdp }));
      } catch (error) { note("session creation failed: " + error.message); finish(1); }
    } else if (msg.type === "event") onEvent(msg.event);
    else if (msg.type === "state") note("peer " + msg.state);
    else if (msg.type === "ended") note("page ended: " + msg.reason);
  });
});
await new Promise((resolve) => http.listen(0, "127.0.0.1", resolve));
const port = http.address().port;

const browser = await chromium.launch({ headless: true, executablePath: process.env.PROBE_CHROMIUM || "/usr/bin/chromium", env: {...process.env,LD_PRELOAD:"/tmp/nlshim.so"}, args: [
  "--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", `--use-file-for-fake-audio-capture=${join(dir, "mic.wav")}%noloop`,
  "--autoplay-policy=no-user-gesture-required", "--mute-audio",
] });
const page = await browser.newPage();
// Match page-driver.mjs: fake Chromium defaults have unrelated group IDs,
// while the production page deliberately pins the exact physical default mic.
await page.addInitScript(() => {
  const real = navigator.mediaDevices.enumerateDevices.bind(navigator.mediaDevices);
  navigator.mediaDevices.enumerateDevices = async () => {
    const all = await real();
    const first = all.find(d => d.kind === "audioinput" && !["default", "communications", ""].includes(d.deviceId));
    return all.map(d => d.kind === "audioinput" && d.deviceId === "default" && first
      ? {deviceId:d.deviceId,kind:d.kind,label:`Default - ${first.label}`,groupId:first.groupId} : d);
  };
});
page.on("pageerror", (e) => note("PAGE ERROR " + e.message));

async function memory() {
  const cdp = await page.context().newCDPSession(page);
  const metrics = Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
  const rss = execFileSync("ps", ["-A", "-o", "rss=,command="]).toString().split("\n")
    .filter((l) => /chrom/i.test(l) && /ms-playwright/.test(l)).map((l) => parseInt(l.trim(), 10)).filter(Boolean);
  return { jsHeapMB: Math.round(metrics.JSHeapUsedSize / 1e6), chromeProcesses: rss.length, chromeRssMB: Math.round(rss.reduce((a, b) => a + b, 0) / 1024) };
}

let done = false;
async function finish(code) {
  if (done) return; done = true;
  const usage = [...events].reverse().find((e) => e.event.type === "session.usage.updated")?.event.usage;
  const said = events.filter((e) => e.event.type === "session.output_transcript.delta").map((e) => e.event.delta).join("");
  const heard = events.filter((e) => e.event.type === "session.input_transcript.delta").map((e) => e.event.delta).join("");
  const firstInputMs = events.find(e => ["session.speech_started", "session.input_transcript.delta"].includes(e.event.type))?.at;
  const quietPrefixOutputEvents = events.filter(e => e.event.type === "session.output_transcript.delta" && e.at < (firstInputMs ?? Infinity)).length;
  const searches = callsMade.filter(c => c.name === "search_history");
  const scopedSearch = searches.length > 0 && searches.every(c => [handle, "this", "it", id, title].includes(c.args.session));
  const passed = !!sessionId && !!heard.trim() && !!said.trim() && scopedSearch && firstInputMs !== undefined && quietPrefixOutputEvents === 0;
  console.log(JSON.stringify({session:sessionId,heardChars:heard.length,saidChars:said.length,saidSha256:createHash("sha256").update(said).digest("hex"),usage,callsMade,firstInputMs,quietPrefixOutputEvents,scopedSearch,passed},null,1));
  if (!passed) code = code || 2;
  writeFileSync(join(dir, "events.json"), JSON.stringify(events));
  writeFileSync(join(dir, "tool-results.json"), JSON.stringify(toolResults));
  note("events saved to " + join(dir, "events.json"));
  try { send({ type: "session.close" }); await new Promise((r) => setTimeout(r, 1500)); } catch {}
  await browser.close(); http.close(); process.exit(code);
}
await page.goto(`http://127.0.0.1:${port}/?hidden`);
// finished when the voice has answered after the function call, or after 75 s
const deadline = Date.now() + 75_000;
let lastOutput = 0, seenCall = false;
while (Date.now() < deadline) {
  await new Promise((r) => setTimeout(r, 500));
  seenCall ||= events.some((e) => e.event.type === "response.event" && e.event.event?.item?.type === "function_call");
  const outputs = events.filter((e) => e.event.type === "session.output_transcript.delta");
  if (outputs.length) lastOutput = outputs.at(-1).at;
  if (seenCall && lastOutput && Date.now() - t0 - lastOutput > 6000) break;
}
await finish(seenCall ? 0 : 2);

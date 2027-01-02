// A phone with this Mac's app, for .github/workflows/background-check.yml: `node phone-check.mjs <room key> <step>`.
const [, , key, step, name = "Dexed"] = process.argv;
const ws = new WebSocket(`wss://yc-discord.demenciaemail.workers.dev/room/${key}?as=phone`);
ws.binaryType = "arraybuffer";
const heard = [];
const wakes = new Set();
ws.onmessage = (e) => {
  heard.push(typeof e.data === "string" ? (e.data === "pong" ? {} : JSON.parse(e.data)) : new Uint8Array(e.data));
  for (const wake of [...wakes]) wake();
};
ws.onclose = (e) => { console.log("closed", e.code); process.exit(1); };
const send = (what) => ws.send(JSON.stringify(what));
// The first message that `is` takes, and how long it took.
async function wait(what, is, secs = 60) {
  const from = performance.now();
  for (;;) {
    const at = heard.findIndex(is);
    if (at >= 0) {
      console.log(`${what}: ${Math.round(performance.now() - from)} ms`);
      return heard.splice(0, at + 1).at(-1);
    }
    if (performance.now() - from > secs * 1000) { console.log(`${what}: NOT in ${secs} s`); process.exit(1); }
    await new Promise((ok) => { const wake = () => { wakes.delete(wake); ok(); }; wakes.add(wake); setTimeout(wake, 500); });
  }
}
await new Promise((ok) => { ws.onopen = ok; });
await wait("the Mac is there", (m) => m.mac === true, 90);
if (step === "paused") {
  await wait("the Mac is gone", (m) => m.mac === false, 30);
  process.exit(0);
}
let plugin;
for (let i = 0; i < 24 && !plugin; i++) {
  send({ do: "plugins" });
  const { plugins } = await wait("its plugins", (m) => m.plugins, 30);
  plugin = plugins.find((p) => p.name === name);
  if (!plugin) { console.log(plugins.map((p) => p.name).join()); await new Promise((ok) => setTimeout(ok, 5000)); }
}
if (step === "list") process.exit(plugin ? 0 : 1);
send({ do: "window", uid: plugin.uid });
await wait("its window", (m) => m.stage?.open);
await wait("a picture", (m) => m instanceof Uint8Array && m[0] === 1);
send({ window: [{ seen: 1 }, { note: [60, 0.8] }] });
await wait("its sound, live", (m) => m instanceof Uint8Array && m[0] === 2);
// Whether it comes without holes while a knob is moved, which sends pictures too.
{
  const from = performance.now();
  let last = from, hole = 0, sound = 0, pictures = 0, bytes = 0;
  heard.length = 0;
  for (let i = 0; performance.now() - from < 4000; i++) {
    send({ window: [i ? { drag: [0.5, 0.3 + (i % 20) / 50] } : { down: [0.5, 0.3] }] });
    await new Promise((ok) => setTimeout(ok, 50));
    for (const m of heard.splice(0)) {
      if (!(m instanceof Uint8Array)) continue;
      bytes += m.length;
      if (m[0] === 2) { const now = performance.now(); hole = Math.max(hole, now - last); last = now; sound += (m.length - 5) / 192; }
      if (m[0] === 1) { const v = new DataView(m.buffer, m.byteOffset); if (m[5] === 0) { pictures++; send({ window: [{ seen: v.getUint32(1, true) }] }); } }
    }
  }
  send({ window: [{ up: [0.5, 0.5] }] });
  console.log(`4 s with a knob moving: ${Math.round(sound)} ms of sound, longest wait ${Math.round(hole)} ms, ${pictures} pictures, ${Math.round(bytes / 1024)} KB`);
}
send({ window: ["keep"] });
let long = "";
const kept = await wait("its state", (m) => {
  if (m.stage?.part) { long += m.stage.part; m.stage = {}; }
  if (m.stage?.whole) m.stage = JSON.parse(long);
  return m.stage?.kept;
});
const { state, params } = kept.stage.kept;
console.log(`state ${state.length}, params ${params.length}`);
if (step === "hold") await new Promise((ok) => setTimeout(ok, 40_000));
send({ do: "window-close" });
for (let i = 0; i < state.length; i += 40960) send({ part: state.slice(i, i + 40960), first: i === 0 });
const colon = plugin.uid.indexOf(":");
send({ do: "sound", format: plugin.uid.slice(0, colon), id: plugin.uid.slice(colon + 1), name });
let size = 0;
const told = await wait("its recording", (m) => {
  if (m instanceof Uint8Array && m[0] === 3 && !m.taken) { m.taken = true; size += m.length - 2; }
  return m.stage?.sound;
}, 120);
const { sound } = told.stage;
console.log(sound.failed ?? `${size} bytes of ${sound.size}, ${sound.text.split("<region>").length - 1} keys`);
process.exit(size && size === sound.size ? 0 : 1);

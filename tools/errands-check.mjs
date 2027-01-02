// The user's phone at work on their Mac, for .github/workflows/errands-check.yml: its Chrome, a download, what it
// holds, its installation and an installer's window. `node errands-check.mjs <room key> <link of a
// download> <magnet> <password of the Mac>`.
import { writeFileSync } from "node:fs";
const [, , key, link] = process.argv;
const ws = new WebSocket(`wss://yc-discord.demenciaemail.workers.dev/room/${key}?as=phone`);
ws.binaryType = "arraybuffer";
const heard = [], wakes = new Set(), pictures = {};
const send = (what) => ws.send(JSON.stringify(what));
let bad = 0;
ws.onmessage = (e) => {
  if (typeof e.data === "string") { if (e.data !== "pong") heard.push(JSON.parse(e.data)); }
  else {
    const b = new Uint8Array(e.data), v = new DataView(e.data, 1);
    const head = b[0] === 4 ? 11 : 19;
    if (b[0] === 4 || b[0] === 1) {
      const p = (pictures[b[0]] ??= { parts: [] }), number = v.getUint32(0, true);
      if (p.number !== number) Object.assign(p, { number, parts: [] });
      p.parts[v.getUint8(4)] = b.subarray(head);
      if (p.parts.filter(Boolean).length === v.getUint8(5)) {
        p.count = (p.count ?? 0) + 1;
        const jpeg = Buffer.concat(p.parts);
        if (jpeg.length > (p.biggest?.length ?? 0) || b[0] === 4) p.last = jpeg;
        p.size = b[0] === 1 && [5, 7, 9, 11, 13, 15].map((k) => v.getUint16(k + 1, true));
        send(b[0] === 4 ? { browse: { seen: number } } : { window: [{ seen: number }] });
      }
    }
  }
  for (const wake of [...wakes]) wake();
};
ws.onclose = (e) => { console.log("closed", e.code); process.exit(1); };
const later = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function wait(what, is, secs = 40) {
  const from = performance.now();
  for (;;) {
    const at = heard.findIndex(is);
    if (at >= 0) { console.log(`ok ${what}: ${Math.round(performance.now() - from)} ms`); return heard.splice(0, at + 1).at(-1); }
    if (performance.now() - from > secs * 1000) { bad++; console.log(`FAILED ${what}: not in ${secs} s. Heard:`, JSON.stringify(heard.slice(-4)).slice(0, 900)); heard.length = 0; return null; }
    await new Promise((ok) => { const wake = () => { wakes.delete(wake); ok(); }; wakes.add(wake); setTimeout(wake, 500); });
  }
}
const shot = (name, kind = 4) => pictures[kind]?.last && writeFileSync(`shots/${name}.jpg`, pictures[kind].last);
await new Promise((ok) => { ws.onopen = ok; });
if (!(await wait("the Mac is there", (m) => m.mac === true, 90))) process.exit(1);
setInterval(() => send({ shelf: { here: true } }), 8000);
send({ shelf: { hello: true } });
await wait("its downloads", (m) => m.shelf?.files);

send({ browse: { hello: true, size: [390, 660, 2] } });
send({ browse: { go: "https://www.kvraudio.com" } });
await wait("a page", (m) => m.browse?.tabs?.some((t) => t.url.includes("kvraudio")) && !m.browse.loading, 30);
await later(3000);
console.log("pictures", pictures[4]?.count ?? 0);
shot("browser");
await later(12000);
shot("browser-later");
send({ browse: { add: "https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh" } });
console.log(JSON.stringify((await wait("an extension of the store", (m) => m.browse?.added || m.browse?.refused))?.browse));
const all = await wait("the extensions", (m) => m.browse?.extensions);
const popup = all?.browse.extensions[0]?.page;
if (popup) { send({ browse: { new: popup } }); await later(3000); shot("extension"); }

send({ browse: { go: link } });
const name = (await wait("the download", (m) => m.shelf?.whole, 120))?.shelf.whole;
send({ browse: { close: true } });
let at = "", found = null;
for (let deep = 0; name && deep < 4 && !found; deep++) {
  send({ shelf: { look: { name, at } } });
  const looked = (await wait(`what it holds (${at || name})`, (m) => m.shelf?.looked, 60))?.shelf.looked;
  console.log(JSON.stringify(looked).slice(0, 1500));
  found = looked?.items?.find((i) => i.kind === "pkg");
  at = looked?.items?.find((i) => i.kind === "image" || i.kind === "archive")?.at ?? "";
  if (!at) break;
}
if (found) {
  send({ shelf: { choices: { name, at: found.at } } });
  console.log(JSON.stringify((await wait("its parts", (m) => m.shelf?.choices))?.shelf));

  send({ shelf: { run: { name, at: found.at, anyway: false } } });
  const first = await wait("the installer's window, or that somebody is there", (m) => m.stage, 50);
  console.log(JSON.stringify(first));
  if (first?.stage.busy) { send({ shelf: { run: { name, at: found.at, anyway: true } } }); console.log(JSON.stringify(await wait("the installer's window", (m) => m.stage, 50))); }
  await later(2500);
  shot("installer-1", 1);
  // The button at the lower right: Continue. What it changes shows in a new picture.
  const still = pictures[1]?.count ?? 0;
  send({ window: [{ down: [0.89, 0.94] }] });
  await later(120);
  send({ window: [{ up: [0.89, 0.94] }] });
  await later(3000);
  console.log("pictures of it", pictures[1]?.count ?? 0);
  shot("installer-2", 1);
  const before = pictures[1]?.count ?? 0;
  if (before <= still) { bad++; console.log("FAILED to press the installer's button"); }
  // The parts' step, then Install, which asks for the password in a window of macOS's.
  for (const name of ["installer-3", "installer-4"]) {
    send({ window: [{ down: [0.89, 0.94] }] });
    await later(120);
    send({ window: [{ up: [0.89, 0.94] }] });
    await later(3500);
    shot(name, 1);
  }
  const had = pictures[1]?.count ?? 0;
  send({ window: [{ text: "abc" }] });
  await later(3000);
  shot("installer-5", 1);
  if ((pictures[1]?.count ?? 0) <= had) { bad++; console.log("FAILED to type the password"); }
  send({ do: "window-close" });
  await later(2500);

  const install = (password) => send({ shelf: { install: { name, at: [found.at], password, out: [] } } });
  install("surely not this");
  const wrong = await wait("a wrong password", (m) => m.shelf?.installing?.ok || m.shelf?.installing?.failed || m.shelf?.installing?.wrong, 60);
  if (!wrong?.shelf.installing.wrong) { bad++; console.log("FAILED to refuse it", JSON.stringify(wrong)); }
  install(process.argv[5]);
  const done = await wait("the installation", (m) => m.shelf?.installing?.ok || m.shelf?.installing?.failed || m.shelf?.installing?.wrong, 120);
  console.log(JSON.stringify(done?.shelf));
  if (!done?.shelf.installing.ok) bad++;
  const ready = await wait("the new plugins", (m) => m.shelf?.ready, 90);
  console.log(JSON.stringify(ready?.shelf));
  if (!ready?.shelf.ready.length) bad++;
}
// Ubuntu's own: whether anybody is found and it moves is enough.
send({ shelf: { magnet: process.argv[4] } });
const moving = await wait("a torrent", (m) => m.shelf?.coming?.some((t) => t.got > 1e6), 75);
const torrent = moving?.shelf.coming[0];
console.log(JSON.stringify(torrent));
if (torrent) { send({ shelf: { stop: torrent.id } }); await wait("no torrent", (m) => m.shelf?.coming?.length === 0); }
console.log(bad ? `${bad} failed` : "all well");
process.exit(bad ? 1 : 0);

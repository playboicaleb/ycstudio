// Whether Chrome, hidden and with a profile of its own, runs extensions as a VPN's are (they set the proxy), shows its
// pages and takes downloads: .github/workflows/browser-check.yml. `node browser-check.mjs <chrome> <folder> <say>`.
import { spawn } from "node:child_process";
import { createServer, request } from "node:http";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const [, , chrome, folder] = process.argv;
mkdirSync(join(folder, "down"), { recursive: true });
let proxied = 0;
createServer((q, r) => {
  const through = q.url.startsWith("http://");
  if (through) proxied++;
  const path = new URL(q.url, "http://x").pathname;
  if (path === "/file.zip") { r.writeHead(200, { "content-type": "application/zip", "content-disposition": "attachment" }); return r.end(Buffer.alloc(300_000, 7)); }
  r.writeHead(200, { "content-type": "text/html" });
  r.end(`<title>${through ? "THROUGH" : "DIRECT"}</title><body style="background:#1b6;font:60px sans-serif">${through ? "THROUGH" : "DIRECT"}<br><input id=i><br><a id=a href="/file.zip">download</a><script>onclick=()=>open("/pop")</script>`);
}).listen(8899);
const ext = join(folder, "vpn");
mkdirSync(ext, { recursive: true });
writeFileSync(join(ext, "manifest.json"), JSON.stringify({ manifest_version: 3, name: "VPN", version: "1", permissions: ["proxy"], background: { service_worker: "w.js" }, action: { default_popup: "p.html" } }));
writeFileSync(join(ext, "w.js"), `chrome.proxy.settings.set({ value: { mode: "fixed_servers", rules: { singleProxy: { host: "127.0.0.1", port: 8899 }, bypassList: ["<-loopback>"] } }, scope: "regular" });`);
writeFileSync(join(ext, "p.html"), "<title>POPUP</title><button>Connect</button>");
function start(more = []) {
  const p = spawn(chrome, ["--headless=new", "--remote-debugging-pipe", `--user-data-dir=${join(folder, "profile")}`, "--no-first-run", "--no-default-browser-check", "--mute-audio", "--window-size=1100,1400", ...more, "about:blank"], { stdio: ["ignore", "ignore", "pipe", "pipe", "pipe"] });
  let err = ""; p.stderr.on("data", (d) => { err += d; });
  p.on("exit", (c) => console.log("chrome ended", c, c ? err.slice(-600) : ""));
  let n = 0, rest = ""; const waits = new Map(), seen = [];
  p.stdio[4].on("data", (d) => { rest += d; const all = rest.split("\0"); rest = all.pop(); for (const t of all) { const m = JSON.parse(t); if (m.id) { waits.get(m.id)?.(m); waits.delete(m.id); } else seen.push(m); } });
  const ask = (method, params = {}, sessionId) => new Promise((ok) => { const id = ++n; waits.set(id, (m) => ok(m.error ? { error: m.error.message } : m.result)); p.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + "\0"); setTimeout(() => ok({ error: "late" }), 15000); });
  return { p, ask, seen };
}
const nap = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function look(c, url, shot) {
  const { targetId } = await c.ask("Target.createTarget", { url });
  const { sessionId } = await c.ask("Target.attachToTarget", { targetId, flatten: true });
  await c.ask("Page.enable", {}, sessionId);
  await nap(2500);
  const title = await c.ask("Runtime.evaluate", { expression: "document.title + ' ' + innerWidth + 'x' + innerHeight + ' ' + navigator.userAgent" }, sessionId);
  console.log(url, "->", title.result?.value ?? title.error);
  if (shot) writeFileSync(join(folder, shot), Buffer.from((await c.ask("Page.captureScreenshot", {}, sessionId)).data ?? "", "base64"));
  return sessionId;
}
let c = start(["--enable-unsafe-extension-debugging"]);
console.log((await c.ask("Browser.getVersion")).product);
await look(c, "http://127.0.0.1:8899/", "1-direct.png");
const loaded = await c.ask("Extensions.loadUnpacked", { path: ext });
console.log("extension", JSON.stringify(loaded));
await nap(1500);
const s = await look(c, "http://127.0.0.1:8899/", "2-through.png");
console.log("through the extension's proxy:", proxied);
if (loaded.id) await look(c, `chrome-extension://${loaded.id}/p.html`, "3-popup.png");
// Pictures as they change, a click and what is typed.
await c.ask("Page.startScreencast", { format: "jpeg", quality: 60, maxWidth: 1100, maxHeight: 1400 }, s);
await c.ask("Runtime.evaluate", { expression: "i.focus()" }, s);
await c.ask("Input.insertText", { text: "hola" }, s);
await c.ask("Browser.setDownloadBehavior", { behavior: "allowAndName", downloadPath: join(folder, "down"), eventsEnabled: true });
await c.ask("Target.setDiscoverTargets", { discover: true });
const { result } = await c.ask("Runtime.evaluate", { expression: "JSON.stringify(a.getBoundingClientRect())" }, s);
const box = JSON.parse(result.value);
for (const type of ["mousePressed", "mouseReleased"]) await c.ask("Input.dispatchMouseEvent", { type, x: box.x + 20, y: box.y + 20, button: "left", clickCount: 1 }, s);
await nap(3000);
console.log("typed", (await c.ask("Runtime.evaluate", { expression: "i.value" }, s)).result?.value);
console.log("pictures", c.seen.filter((m) => m.method === "Page.screencastFrame").length, "popups", c.seen.filter((m) => m.method === "Target.targetCreated" && m.params.targetInfo.url.endsWith("/pop")).length);
for (const m of c.seen.filter((m) => m.method.startsWith("Browser.download"))) console.log(m.method, JSON.stringify(m.params).slice(0, 220));
console.log("downloaded", readdirSync(join(folder, "down")));
await c.ask("Browser.close"); await nap(2500);
// The next time, with nothing said of the extension: one of the store, which a policy put there, runs too.
c = start();
await nap(6000);
await c.ask("Target.setDiscoverTargets", { discover: true });
await nap(1000);
const workers = c.seen.filter((m) => m.method === "Target.targetCreated" && m.params.targetInfo.url.startsWith("chrome-extension"));
console.log("extensions the next time:", [...new Set(workers.map((m) => m.params.targetInfo.url))]);
await look(c, "chrome://extensions/", "4-extensions.png");
await look(c, "https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh", "5-store.png");
await c.ask("Browser.close"); await nap(1000);
process.exit(0);

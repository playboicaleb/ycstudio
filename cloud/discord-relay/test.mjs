// The whole way but Discord: the page's code (cloud/site/discord.js) in a browser, this relay under `wrangler dev`, and
// the Mac app's bridge (the ignored test of src/app/discord/bridge.rs, which stands for the bot).
//   node cloud/discord-relay/test.mjs   (needs playwright and a built `cargo test --lib --no-run`)
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)("playwright");
const here = new URL(".", import.meta.url).pathname;
const key = "0123456789abcdef0123456789abcdef";
const at = "127.0.0.1:8799";
const relay = spawn("npx", ["--yes", "wrangler@4", "dev", "--port", "8799", "--ip", "127.0.0.1"], { cwd: here, stdio: ["ignore", "inherit", "inherit"], detached: true });
const later = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let browser;
try {
  for (let i = 0; i < 80 && !(await fetch(`http://${at}/`).catch(() => null)); i++) await later(500);
  // A code gives its key once.
  assert.equal((await fetch(`http://${at}/code/ABCD2345`, { method: "PUT", body: key })).status, 200);

  browser = await chromium.launch({ args: ["--disable-features=LocalNetworkAccessChecks"] });
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  page.on("console", (m) => console.log("page:", m.text()));
  page.on("pageerror", (e) => console.log("page:", e.message));
  const script = ["yc-lib.js", "discord.js"].map((f) => readFileSync(`${here}../site/${f}`, "utf8")).join("\n").replace(/const RELAY = .*/, `const RELAY = "${at}";`).replaceAll("wss://", "ws://").replaceAll("https://$", "http://$");
  await page.route(`http://${at}/studio`, (r) => r.fulfill({ contentType: "text/html; charset=utf-8", body: `<body style="background:#111"><div id="yc-bar"><span id="yc-status"></span></div><script>
    let on = false;
    globalThis.wasmBindings = { live_sound_on: (o) => (on = o), live_sound() {
      if (!on) return new Uint8Array();
      const d = new DataView(new ArrayBuffer(4 + 2205 * 4));
      d.setUint32(0, 44100, true);
      for (let i = 0; i < 2205; i++) { d.setInt16(4 + 4 * i, 16384, true); d.setInt16(6 + 4 * i, -8192, true); }
      return new Uint8Array(d.buffer);
    } };</script><script>${script}</script>` }));
  await page.goto(`http://${at}/studio`);
  await page.click("#yc-discord");
  await page.screenshot({ path: "/tmp/discord-1.png" });
  await page.fill("#yc-discord-sheet input", "abcd 2345");
  await page.click("text=Unir con mi Mac");
  await page.waitForSelector("text=Buscando tu Mac");
  await page.screenshot({ path: "/tmp/discord-2.png" });
  assert.equal((await fetch(`http://${at}/code/ABCD2345`)).status, 404, "a code works once");

  const mac = spawn("cargo", ["test", "--lib", "the_browser_reaches_the_bot", "--", "--ignored", "--nocapture"], {
    cwd: `${here}../..`,
    env: { ...process.env, YC_RELAY_ROOM: `ws://${at}/room/${key}?as=mac` },
    stdio: "inherit",
  });
  const ended = new Promise((resolve) => mac.on("exit", resolve));
  await page.waitForSelector("text=En vivo en General", { timeout: 40_000 });
  await page.screenshot({ path: "/tmp/discord-3.png" });
  assert.equal(await ended, 0, "the Mac heard the page's sound");
  // The Mac gone, the page says so.
  await page.waitForSelector("text=Buscando tu Mac");
  console.log("ok");
} finally {
  await browser?.close();
  process.kill(-relay.pid);
}

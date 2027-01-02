// Shared by the library page and the editor's page (both inline it): ZIP reading and writing, SHA-256, and the
// sound-file store (`/api/blobs`, files named by their SHA-256).
const ycLib = (() => {
  const AUDIO = ["wav", "flac", "mp3", "ogg", "m4a", "aif", "aiff"];
  const PROJECTS = ["flp", "flm"];
  const ext = (name) => (/\.([^./]+)$/.exec(name)?.[1] || "").toLowerCase();
  const base = (path) => path.split("/").pop();
  const stem = (name) => base(name).replace(/\.[^.]+$/, "");

  const CRC = new Uint32Array(256).map((_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  function crc32(bytes) {
    let c = 0xffffffff;
    for (let i = 0; i < bytes.length; i++) c = CRC[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  }

  async function sha256(bytes) {
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
    return [...digest].map((b) => b.toString(16).padStart(2, "0")).join("");
  }

  async function inflate(bytes) {
    const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate-raw"));
    return new Uint8Array(await new Response(stream).arrayBuffer());
  }

  // The files of a ZIP (stored or deflated), without folders, hidden files or macOS's __MACOSX copies.
  async function readZip(buffer) {
    const bytes = new Uint8Array(buffer);
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    let end = -1;
    for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 65557); i--) {
      if (view.getUint32(i, true) === 0x06054b50) {
        end = i;
        break;
      }
    }
    if (end < 0) throw new Error("No es un archivo .zip válido");
    const count = view.getUint16(end + 10, true);
    let at = view.getUint32(end + 16, true);
    const utf8 = new TextDecoder();
    const files = [];
    for (let n = 0; n < count; n++) {
      if (view.getUint32(at, true) !== 0x02014b50) throw new Error("El .zip está dañado");
      const method = view.getUint16(at + 10, true);
      const packed = view.getUint32(at + 20, true);
      const size = view.getUint32(at + 24, true);
      const nameLen = view.getUint16(at + 28, true);
      const extraLen = view.getUint16(at + 30, true);
      const commentLen = view.getUint16(at + 32, true);
      const local = view.getUint32(at + 42, true);
      const path = utf8.decode(bytes.subarray(at + 46, at + 46 + nameLen)).replace(/\\/g, "/");
      at += 46 + nameLen + extraLen + commentLen;
      const parts = path.split("/").filter(Boolean);
      if (path.endsWith("/") || !parts.length || parts.some((p) => p.startsWith(".") || p === "__MACOSX" || p === "..")) continue;
      const start = local + 30 + view.getUint16(local + 26, true) + view.getUint16(local + 28, true);
      const data = bytes.subarray(start, start + packed);
      if (method !== 0 && method !== 8) continue;
      files.push({ path: parts.join("/"), size, read: () => (method === 8 ? inflate(data) : Promise.resolve(data.slice())) });
    }
    return files;
  }

  // A ZIP of `files` ({ path, bytes }), stored (sounds barely compress).
  function writeZip(files) {
    const enc = new TextEncoder();
    const parts = [];
    const central = [];
    let offset = 0;
    for (const { path, bytes } of files) {
      const name = enc.encode(path);
      const crc = crc32(bytes);
      const local = new Uint8Array(30 + name.length);
      const lv = new DataView(local.buffer);
      lv.setUint32(0, 0x04034b50, true);
      lv.setUint16(4, 20, true);
      lv.setUint16(6, 0x0800, true);
      lv.setUint32(14, crc, true);
      lv.setUint32(18, bytes.length, true);
      lv.setUint32(22, bytes.length, true);
      lv.setUint16(26, name.length, true);
      local.set(name, 30);
      const dir = new Uint8Array(46 + name.length);
      const dv = new DataView(dir.buffer);
      dv.setUint32(0, 0x02014b50, true);
      dv.setUint16(4, 20, true);
      dv.setUint16(6, 20, true);
      dv.setUint16(8, 0x0800, true);
      dv.setUint32(16, crc, true);
      dv.setUint32(20, bytes.length, true);
      dv.setUint32(24, bytes.length, true);
      dv.setUint16(28, name.length, true);
      dv.setUint32(42, offset, true);
      dir.set(name, 46);
      parts.push(local, bytes);
      central.push(dir);
      offset += local.length + bytes.length;
    }
    const size = central.reduce((n, d) => n + d.length, 0);
    const end = new Uint8Array(22);
    const ev = new DataView(end.buffer);
    ev.setUint32(0, 0x06054b50, true);
    ev.setUint16(8, files.length, true);
    ev.setUint16(10, files.length, true);
    ev.setUint32(12, size, true);
    ev.setUint32(16, offset, true);
    return new Blob([...parts, ...central, end]);
  }

  async function api(path, init = {}) {
    const res = await fetch(`api/${path}`, { credentials: "same-origin", ...init });
    if (!res.ok) {
      let msg = `Error ${res.status}`;
      try {
        msg = (await res.json()).error || msg;
      } catch {}
      throw Object.assign(new Error(msg), { status: res.status });
    }
    return res;
  }

  // Uploads the sound files the store lacks; `files` are { hash, bytes }. `progress(done, total)` after each.
  // Files bigger than PART go up and down in parts, one request each (the server has little time per request).
  const PART = 1_000_000;
  const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");

  // Uploads the files the server lacks. progress(sentBytes, totalBytes) follows every part.
  async function uploadBlobs(files, progress = () => {}) {
    const unique = [...new Map(files.map((f) => [f.hash, f])).values()];
    if (!unique.length) return progress(1, 1);
    const { missing } = await (
      await api("blobs/missing", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ hashes: unique.map((f) => f.hash) }) })
    ).json();
    const todo = unique.filter((f) => missing.includes(f.hash));
    const jobs = [];
    for (const f of todo) {
      if (f.bytes.length <= PART) jobs.push({ f, size: f.bytes.length });
      else for (let i = 0, idx = 0; i < f.bytes.length; i += PART, idx++) jobs.push({ f, idx, part: f.bytes.subarray(i, i + PART), size: Math.min(PART, f.bytes.length - i) });
    }
    const total = jobs.reduce((n, j) => n + j.size, 0) || 1;
    let sent = 0;
    progress(0, total);
    const left = new Map(todo.map((f) => [f.hash, Math.max(1, Math.ceil(f.bytes.length / PART))]));
    await each(jobs, 4, async (j) => {
      const headers = { "content-type": "application/octet-stream" };
      if (j.part) {
        headers["x-part-sha256"] = hex(await crypto.subtle.digest("SHA-256", j.part));
        await retry(() => api(`blobs/${j.f.hash}/${j.idx}`, { method: "PUT", headers, body: j.part }));
        if (left.set(j.f.hash, left.get(j.f.hash) - 1).get(j.f.hash) === 0) {
          const parts = Math.ceil(j.f.bytes.length / PART);
          await retry(() => api(`blobs/${j.f.hash}/done`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ size: j.f.bytes.length, parts }) }));
        }
      } else await retry(() => api(`blobs/${j.f.hash}`, { method: "PUT", headers, body: j.f.bytes }));
      progress((sent += j.size), total);
    });
  }

  // A phone's connection drops now and then: try a request up to three times.
  async function retry(fn) {
    for (let i = 0; ; i++) {
      try {
        return await fn();
      } catch (e) {
        if (i >= 2 || (e.status && e.status < 500)) throw e;
        await new Promise((r) => setTimeout(r, 800 * (i + 1)));
      }
    }
  }

  async function getBlob(hash) {
    const { size, parts } = await (await retry(() => api(`blobs/${hash}/info`))).json();
    if (parts === 1) return new Uint8Array(await (await retry(() => api(`blobs/${hash}`))).arrayBuffer());
    const out = new Uint8Array(size);
    await each([...Array(parts).keys()], 4, async (idx) => {
      out.set(new Uint8Array(await (await retry(() => api(`blobs/${hash}/${idx}`))).arrayBuffer()), idx * PART);
    });
    return out;
  }

  // Runs `fn` over `items`, `n` at a time.
  async function each(items, n, fn) {
    const queue = items.map((item, i) => [item, i]);
    const out = [];
    const worker = async () => {
      for (let job; (job = queue.shift()); ) out[job[1]] = await fn(job[0]);
    };
    await Promise.all(Array.from({ length: Math.min(n, items.length) }, worker));
    return out;
  }

  // ---- The database away (functions/_songs.js): the user's songs in their own Drive ----

  const away = async (path, init) => {
    const res = await fetch(`api/away/${path}`, { credentials: "same-origin", ...init });
    if (res.ok) return res;
    const { error } = await res.json().catch(() => ({}));
    throw Object.assign(new Error(error || `Error ${res.status}`), { status: res.status });
  };
  // A sound by its parts' files.
  async function awaySound(files) {
    const parts = await each(files, 4, async (id) => (await retry(() => away(`files/${id}`))).blob());
    return new Uint8Array(await new Blob(parts).arrayBuffer());
  }
  // Uploads a sound; returns its parts' files.
  const awayUpload = ({ hash, bytes }) =>
    each([...Array(Math.max(1, Math.ceil(bytes.length / PART))).keys()], 4, async (idx) => {
      const body = bytes.subarray(idx * PART, (idx + 1) * PART);
      return (await (await retry(() => away(`parts/${hash}/${idx}`, { method: "PUT", body }))).json()).file;
    });

  // ---- "Desde un audio": one recorded note as an instrument ----

  // The pitch of `x` at `rate` in Hz, or null without one: the normalised difference of YIN, whose first deep dip is the
  // period.
  function pitchOf(x, rate) {
    const size = Math.min(4096, x.length >> 1);
    if (size < 256) return null;
    const most = Math.min(size, Math.floor(rate / 27));
    const least = Math.floor(rate / 2500);
    const d = new Float32Array(most + 1);
    let sum = 0;
    for (let lag = 1; lag <= most; lag++) {
      let diff = 0;
      for (let i = 0; i < size; i++) diff += (x[i] - x[i + lag]) ** 2;
      sum += diff;
      d[lag] = sum ? (diff * lag) / sum : 1;
    }
    for (let lag = Math.max(2, least); lag < most; lag++) {
      if (d[lag] > 0.18) continue;
      while (lag + 1 < most && d[lag + 1] < d[lag]) lag++;
      const [a, b, c] = [d[lag - 1], d[lag], d[lag + 1]];
      const bend = a - 2 * b + c;
      return rate / (lag + (bend ? (0.5 * (a - c)) / bend : 0));
    }
    return null;
  }

  function wav16(channels, rate) {
    const [n, count] = [channels[0].length, channels.length];
    const out = new Uint8Array(44 + n * count * 2);
    const view = new DataView(out.buffer);
    const tag = (at, s) => [...s].forEach((c, i) => (out[at + i] = c.charCodeAt(0)));
    tag(0, "RIFF");
    view.setUint32(4, out.length - 8, true);
    tag(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, count, true);
    view.setUint32(24, rate, true);
    view.setUint32(28, rate * count * 2, true);
    view.setUint16(32, count * 2, true);
    view.setUint16(34, 16, true);
    tag(36, "data");
    view.setUint32(40, n * count * 2, true);
    for (let i = 0, at = 44; i < n; i++) for (const c of channels) {
      view.setInt16(at, Math.round(Math.max(-1, Math.min(1, c[i])) * 32767), true);
      at += 2;
    }
    return out;
  }

  // An instrument named `name` of the note in `channels` (one or two Float32Arrays at `rate`): { files, note }, its SFZ
  // and its sample. A note that holds is looped, so a longer one goes on. Throws when it hears no note.
  const NOTES = ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
  function noteInstrument(name, channels, rate) {
    const peak = channels.reduce((m, c) => c.reduce((n, x) => Math.max(n, Math.abs(x)), m), 0);
    if (peak < 0.001) throw new Error("Ese audio está en silencio");
    const loud = (i) => channels.some((c) => Math.abs(c[i]) > peak * 0.02);
    let from = 0;
    while (!loud(from)) from++;
    let to = channels[0].length;
    while (!loud(to - 1)) to--;
    from = Math.max(0, from - Math.round(rate * 0.002));
    to = Math.min(to, from + rate * 12);
    const cut = channels.map((c) => Float32Array.from(c.subarray(from, to), (x) => (x / peak) * 0.9));
    const n = cut[0].length;
    const mono = cut[0].map((x, i) => (cut.length > 1 ? (x + cut[1][i]) / 2 : x));
    // Heard at several places past the attack; the middle one, so a slide or a breath does not decide.
    const heard = [];
    for (let at = 0.08; at < 0.7; at += 0.06) {
      const hz = pitchOf(mono.subarray(Math.floor(n * at), Math.floor(n * at) + 8192), rate);
      if (hz) heard.push(hz);
    }
    if (heard.length < 2) throw new Error("No se oye una nota clara. Usa un audio con una sola nota, sin batería ni acordes.");
    const hz = heard.sort((a, b) => a - b)[heard.length >> 1];
    const midi = 69 + 12 * Math.log2(hz / 440);
    const key = Math.round(midi);
    const rms = (a, b) => Math.sqrt(mono.subarray(a, b).reduce((s, x) => s + x * x, 0) / (b - a));
    let loop = "";
    const [a, b] = [Math.floor(n * 0.4), Math.floor(n * 0.85)];
    const [start, end] = [rms(a, a + ((b - a) >> 2)), rms(b - ((b - a) >> 2), b)];
    if (n > rate * 0.8 && end > start * 0.5 && end < start * 2) {
      const period = rate / hz;
      const fade = Math.min(Math.round(rate * 0.12), a);
      // Where the sound a loop back is most like the end's: whole periods, near the longest.
      let best = { score: -1, length: 0 };
      const span = Math.min(2048, fade);
      for (let k = Math.floor((b - a) / period); k > 0 && k * period > (b - a) / 3; k--) {
        const length = Math.round(k * period);
        let [ab, aa, bb] = [0, 0, 0];
        for (let i = 0; i < span; i++) {
          const [x, y] = [mono[b - span + i], mono[b - length - span + i]];
          ab += x * y;
          aa += x * x;
          bb += y * y;
        }
        const score = ab / Math.sqrt(aa * bb || 1);
        if (score > best.score) best = { score, length };
      }
      if (best.length) {
        for (const c of cut) for (let i = 0; i < fade; i++) {
          const t = i / fade;
          c[b - fade + i] = c[b - fade + i] * (1 - t) + c[b - best.length - fade + i] * t;
        }
        loop = ` loop_mode=loop_continuous loop_start=${b - best.length} loop_end=${b - 1}`;
      }
    }
    const sample = `${name}/nota.wav`;
    const sfz = `<region> sample=${sample} pitch_keycenter=${key} tune=${-Math.round((midi - key) * 100)}${loop} ampeg_release=0.3\n`;
    return {
      note: `${NOTES[key % 12]}${Math.floor(key / 12) - 1}`,
      files: [{ path: `${name}.sfz`, bytes: new TextEncoder().encode(sfz) }, { path: sample, bytes: wav16(cut, rate) }],
    };
  }

  // How like the original a plugin of the library is, and what that was measured on: the numbers don't compare without it.
  // An effect's is a share of what the real one does: a copy that does nothing is 0.
  function likeness({ percent, measured, presetHash, source, name, fx }) {
    if (percent != null && measured === "setting") return fx ? `Hace el ${percent}% de lo que hace el real con estos ajustes` : `${percent}% igual al real en este sonido`;
    if (percent != null && measured === "knobs") return `Hace el ${percent}% de lo que hace el real, en promedio al mover sus perillas`;
    if (percent != null && measured === "recording") return `Grabación ${percent}% igual al real`;
    // Our own Autotune has no original.
    return presetHash && (source !== "Skatotune" || /^Copia de /.test(name)) ? "Parecido con el real sin medir" : "";
  }

  // The instruments a picked file holds: a .sf2 itself, or each .sfz and .sf2 of a .zip. `files(name)` gives an
  // instrument's files, under `name`, as `plugins` keeps them.
  async function instruments(file) {
    if (ext(file.name) === "sf2") {
      const read = async () => new Uint8Array(await file.arrayBuffer());
      return [{ name: stem(file.name), files: async (name) => [{ path: `${name}.sf2`, bytes: await read() }] }];
    }
    if (ext(file.name) === "sfz") throw new Error("El .sfz solo no trae los sonidos. Sube el .zip completo.");
    if (ext(file.name) !== "zip") throw new Error("Usa un .sf2, o un .zip con el .sfz y sus sonidos. Un VST se instala en la Mac.");
    const all = await readZip(await file.arrayBuffer());
    const found = all.filter((f) => ["sfz", "sf2"].includes(ext(f.path)));
    if (!found.length) throw new Error("Ese .zip no trae ningún .sf2 ni .sfz. Un VST se instala en la Mac.");
    return found.map((main) => ({
      name: stem(base(main.path)),
      files: async (name) => (ext(main.path) === "sf2" ? [{ path: `${name}.sf2`, bytes: await main.read() }] : sfzFiles(name, all, main)),
    }));
  }

  // The SFZ `main` of `all` (a ZIP's files) with its samples in one folder `name` beside it: its `#include`s read in,
  // its sample paths rewritten.
  async function sfzFiles(name, all, main) {
    const byPath = new Map(all.map((f) => [f.path.toLowerCase(), f]));
    const root = main.path.split("/").slice(0, -1);
    const find = (path) => {
      const parts = [...root];
      for (const p of path.replaceAll("\\", "/").split("/")) {
        if (p === "..") parts.pop();
        else if (p && p !== ".") parts.push(p);
      }
      return byPath.get(parts.join("/").toLowerCase());
    };
    const text = async (file, depth = 0) => {
      const lines = new TextDecoder().decode(await file.read()).replace(/^\ufeff/, "").replace(/\/\*[^]*?\*\//g, " ").split(/\r\n?|\n/);
      const out = [];
      for (const line of lines) {
        const include = /^\s*#include\s*"([^"]+)"/.exec(line);
        const file = include && depth < 8 && find(include[1]);
        out.push(file ? await text(file, depth + 1) : include ? "" : line.replace(/\/\/.*$/, ""));
      }
      return out.join("\n");
    };
    const defines = [];
    const plain = (value) => defines.reduce((v, [from, to]) => v.replaceAll(from, to), value);
    const kept = new Map(); // a sample's file → its new path
    let folder = "";
    let missing = 0;
    const lines = (await text(main)).split("\n").map((line) => {
      const define = /^\s*#define\s+(\$\S+)\s+(\S+)/.exec(line);
      if (define) {
        defines.push([define[1], define[2]]);
        defines.sort((a, b) => b[0].length - a[0].length);
        return line;
      }
      // A path runs to the end of its line, the next opcode or the next header: it may hold spaces.
      return line.replace(/\b(default_path|sample)=(.*?)(?=\s+[\w$]+=|\s*<|\s*$)/g, (whole, opcode, value) => {
        const path = plain(value.trim());
        if (opcode === "default_path") {
          folder = path;
          return "";
        }
        if (path.startsWith("*")) return whole;
        const file = find(folder + path);
        if (!file) {
          missing++;
          return whole;
        }
        if (!kept.has(file)) kept.set(file, `${name}/${kept.size + 1}.${ext(file.path)}`);
        return `sample=${kept.get(file)}`;
      });
    });
    if (missing && !kept.size) throw new Error("Ese .sfz no trae sus sonidos en el .zip");
    if (kept.size > 999) throw new Error("Ese instrumento trae más de 999 sonidos, es muy grande para el celular");
    const files = [{ path: `${name}.sfz`, bytes: new TextEncoder().encode(lines.join("\n")) }];
    for (const [file, path] of kept) files.push({ path, bytes: await file.read() });
    return files;
  }

  // A new project's name: "Sin título 31 dic 4:15 p. m."
  const untitled = () => {
    const d = new Date();
    return `Sin título ${d.toLocaleDateString("es", { day: "numeric", month: "short" }).replace(".", "")} ${d.toLocaleTimeString("es", { hour: "numeric", minute: "2-digit", hour12: true })}`;
  };
  // Where those with the same song open meet (cloud/live-relay).
  const LIVE = "yc-live.demenciaemail.workers.dev";

  return { untitled, LIVE, likeness, instruments, noteInstrument, AUDIO, PROJECTS, ext, base, stem, sha256, readZip, writeZip, uploadBlobs, getBlob, each, away, awaySound, awayUpload };
})();

// The user's Mac, through a relay (cloud/discord-relay): its bot plays the studio's sound in Discord (discord.js), and it
// records its plugins (index.html). The Mac must be on with YC Studio open. This browser is paired with it once, by a
// code the Mac shows; the key it gives stays here. One page at a time: a newer one takes the place.
const ycMacAt = (KEY) => {
  const RELAY = "yc-discord.demenciaemail.workers.dev";
  let socket = null;
  // Who wants the Mac: { here(on), said(message), bytes?(message), replaced() }. One is the page's own (`open`); a
  // plugin's window comes and goes beside it (`add`). The connection is for all, and lasts as long as any.
  let hooks = null;
  const users = new Set();
  const each = (act) => { for (const user of [...users]) if (users.has(user)) act(user); };
  let here = false;
  let retry = 0;
  let pings = 0;
  const send = (what) => socket?.readyState === 1 && socket.send(typeof what === "string" || what instanceof Uint8Array ? what : JSON.stringify(what));
  function join() {
    const ws = new WebSocket(`wss://${RELAY}/room/${localStorage.getItem(KEY)}?as=phone`);
    ws.binaryType = "arraybuffer";
    socket = ws;
    ws.addEventListener("message", (e) => {
      if (ws !== socket || e.data === "pong") return;
      if (typeof e.data !== "string") return each((u) => u.bytes?.(new Uint8Array(e.data))); // a window of its (mac-window.js)
      const message = JSON.parse(e.data);
      if (!("mac" in message)) return each((u) => u.said(message));
      here = message.mac;
      each((u) => u.here(here));
    });
    ws.addEventListener("close", (e) => {
      if (ws !== socket) return;
      socket = null;
      here = false;
      if (e.code !== 4000) {
        retry = setTimeout(join, 2000);
        return each((u) => u.here(false));
      }
      const all = [...users];
      end();
      for (const u of all) { u.here(false); u.replaced(); }
    });
  }
  function enter(user) {
    users.add(user);
    if (users.size > 1) {
      if (here) queueMicrotask(() => here && users.has(user) && user.here(true));
      return;
    }
    // The relay closes a quiet connection.
    pings = setInterval(() => send("ping"), 30_000);
    join();
  }
  function leave(user) {
    if (users.delete(user) && !users.size) end();
  }
  function end() {
    clearTimeout(retry);
    clearInterval(pings);
    users.clear();
    const ws = socket;
    socket = hooks = null;
    here = false;
    ws?.close();
  }
  return {
    send,
    get here() { return here; },
    get paired() { return !!localStorage.getItem(KEY); },
    get waiting() { return socket?.bufferedAmount ?? 0; }, // bytes yet to leave
    async pair(code) {
      code = code.toUpperCase().replace(/[^A-Z0-9]/g, "");
      if (code.length !== 8) throw Error("El código tiene 8 letras y números.");
      const res = await fetch(`https://${RELAY}/code/${code}`).catch(() => {
        throw Error("No hay conexión. Intenta otra vez.");
      });
      const key = await res.text();
      if (!res.ok || !/^[0-9a-f]{32}$/.test(key)) throw Error("Ese código no sirve o ya venció. Saca otro en la Mac.");
      // A friend's Mac is not this user's, whatever page the code was typed in (src/app/discord/friends.rs).
      localStorage.setItem(key.endsWith("f00d") ? FRIENDS_MAC : MY_MAC, key);
    },
    forget() {
      end();
      localStorage.removeItem(KEY);
    },
    open(to) {
      this.close();
      enter((hooks = to));
    },
    close() {
      if (hooks) leave(hooks);
      hooks = null;
    },
    // Beside whoever has it open; what it returns leaves.
    add(user) {
      enter(user);
      return () => leave(user);
    },
  };
};
const MY_MAC = "yc-discord-room", FRIENDS_MAC = "yc-friend-mac";
const ycMac = ycMacAt(MY_MAC);
// One that a friend shares: its plugins' windows and nothing else.
const ycFriendMac = ycMacAt(FRIENDS_MAC);

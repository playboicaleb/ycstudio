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
    const { size, parts } = await (await api(`blobs/${hash}/info`)).json();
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

  return { AUDIO, PROJECTS, ext, base, stem, sha256, readZip, writeZip, uploadBlobs, getBlob, each };
})();

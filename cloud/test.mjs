// The API's sounds in a user's Google Drive, against an SQLite database and a stand-in for Google.
// `node --test cloud/test.mjs` (Node 22.5 or later).
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { beforeEach, test } from "node:test";
import { pathToFileURL } from "node:url";

const here = new URL(".", import.meta.url).pathname;
// The functions are .js modules for Pages; Node reads them so only under a package that says it.
const dir = mkdtempSync(join(tmpdir(), "yc-api-"));
mkdirSync(join(dir, "api"));
writeFileSync(join(dir, "package.json"), '{"type":"module"}');
for (const file of ["_google.js", "_songs.js", "_trash.js", "_projects.js", "_bytes.js"]) copyFileSync(join(here, "functions", file), join(dir, file));
copyFileSync(join(here, "functions/api/[[path]].js"), join(dir, "api/path.js"));
const { onRequest } = await import(pathToFileURL(join(dir, "api/path.js")));

const sha = (b) => createHash("sha256").update(b).digest("hex");

function d1() {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON");
  db.exec(readFileSync(join(here, "schema.sql"), "utf8"));
  const statement = (sql, args = []) => {
    const run = () => {
      if (env.away) throw new Error("Your account has exceeded D1's free tier daily row read limit. Upgrade to a paid plan or wait until tomorrow");
      const s = db.prepare(sql);
      const results = s.columns().length ? s.all(...args) : (s.run(...args), []);
      return { results, meta: {} };
    };
    return { bind: (...a) => statement(sql, a), all: async () => run(), run: async () => run(), first: async () => run().results[0] ?? null, now: run };
  };
  return {
    db,
    prepare: statement,
    batch: async (list) => {
      db.exec("BEGIN");
      try {
        const out = list.map((s) => s.now());
        db.exec("COMMIT");
        return out;
      } catch (err) {
        db.exec("ROLLBACK");
        throw err;
      }
    },
  };
}

let env, google;
beforeEach(() => {
  env = { DB: d1(), GOOGLE_CLIENT_ID: "id", GOOGLE_CLIENT_SECRET: "secret" };
  google = { made: 0, files: new Map(), folders: 0, refresh: 0, down: false, revoked: false, corrupt: false, ids: 0, tree: new Map(), places: new Map(), about: new Map(), trash: new Set() };
});

globalThis.fetch = async (input, init = {}) => {
  const url = new URL(input);
  const answer = (body, status = 200) => new Response(JSON.stringify(body), { status });
  if (url.host === "oauth2.googleapis.com") {
    if (init.body.get("grant_type") === "refresh_token") {
      google.refresh++;
      if (google.revoked) return answer({ error: "invalid_grant" }, 400);
    }
    return answer({ access_token: "a", refresh_token: "r", expires_in: 3600, scope: google.scope ?? "https://www.googleapis.com/auth/drive.file" });
  }
  if (url.host === "drive.usercontent.google.com") {
    const [from, to] = /(\d+)-(\d+)/.exec(init.headers.range).slice(1).map(Number);
    const part = SHARED.subarray(from, to + 1);
    return new Response(part, { status: 206, headers: { "content-disposition": "attachment", "content-range": `bytes ${from}-${from + part.length - 1}/${SHARED.length}` } });
  }
  assert.equal(url.host, "www.googleapis.com");
  assert.equal(init.headers.authorization, "Bearer a");
  if (google.down) return answer({ error: "down" }, 500);
  if (url.pathname.startsWith("/upload/")) {
    const raw = Buffer.from(await init.body.arrayBuffer());
    const boundary = /boundary=(.*)/.exec(init.headers["content-type"])[1];
    const start = raw.indexOf("\r\n\r\n", raw.indexOf("octet-stream\r\n\r\n", raw.indexOf(`--${boundary}`, 5))) + 4;
    const bytes = raw.subarray(start, raw.lastIndexOf(`\r\n--${boundary}--`));
    const id = `file${google.made++}`;
    google.files.set(id, bytes);
    google.about.set(id, JSON.parse(raw.toString("latin1").split("\r\n\r\n")[1].split("\r\n--")[0]));
    return answer({ id, sha256Checksum: google.corrupt ? "0" : sha(bytes) });
  }
  if (url.pathname.endsWith("/about")) return answer({ storageQuota: { usage: "5", limit: "15" } });
  if (url.searchParams.get("alt") === "media") {
    const bytes = google.files.get(url.pathname.split("/").pop());
    return bytes ? new Response(bytes) : answer({}, 404);
  }
  if (url.pathname.endsWith("/generateIds")) return answer({ ids: [`made${google.ids++}`] });
  if (init.method === "DELETE") {
    if (google.down) return answer({}, 503);
    return google.files.delete(url.pathname.split("/").pop()) ? new Response(null, { status: 204 }) : answer({}, 404);
  }
  if (init.method === "PATCH" || url.searchParams.get("fields")?.startsWith("parents")) {
    const id = url.pathname.split("/").pop();
    if (!google.files.has(id)) return answer({}, 404);
    if (init.body === '{"trashed":true}') return google.trash.add(id), answer({ id });
    const at = google.places.get(id) ?? { parents: ["folder1"] };
    if (init.method !== "PATCH") return answer(at);
    const to = url.searchParams.get("addParents");
    if (!google.tree.has(to)) return answer({}, 404);
    const parents = [...at.parents.filter((p) => !(url.searchParams.get("removeParents") ?? "").split(",").includes(p)), to];
    google.places.set(id, { parents, ...JSON.parse(init.body) });
    return answer({ id, trashed: false });
  }
  if (init.method === "POST" && JSON.parse(init.body).id) {
    const { id, name, parents } = JSON.parse(init.body);
    if (google.tree.has(id)) return answer({}, 409);
    const up = google.tree.get(parents[0]);
    assert.ok(up !== undefined || parents[0] === "folder1");
    google.tree.set(id, up ? `${up}/${name}` : name);
    return answer({ id });
  }
  if (init.method === "POST" && JSON.parse(init.body).parents) {
    const { name, parents } = JSON.parse(init.body);
    const id = `made${google.ids++}`;
    google.tree.set(id, parents[0] === "folder1" ? name : `${google.tree.get(parents[0])}/${name}`);
    return answer({ id });
  }
  if (init.method === "POST") {
    google.owner = JSON.parse(init.body).appProperties.ycstudio;
    return answer({ id: `folder${++google.folders}` });
  }
  const q = url.searchParams.get("q");
  if (q.includes("google-apps.folder")) {
    const [, parent, name] = /'([^']+)' in parents and name = '([^']+)'/.exec(q) ?? [];
    if (!name) return answer({ files: google.folders ? [{ id: "folder1", appProperties: { ycstudio: google.owner } }] : [] });
    const path = parent === "folder1" ? name : `${google.tree.get(parent)}/${name}`;
    return answer({ files: [...google.tree].filter(([, at]) => at === path).map(([id]) => ({ id })) });
  }
  const marks = [...q.matchAll(/key='(\w+)' and value='([^']*)'/g)];
  const files = [...google.about].filter(([id, f]) => google.files.has(id) && !google.trash.has(id) && marks.every(([, k, v]) => f.appProperties?.[k] === v));
  return answer({ files: files.map(([id, f]) => ({ id, name: f.name, size: String(google.files.get(id).length), appProperties: f.appProperties })) });
};

function client() {
  const jar = new Map();
  const call = async (method, path, body, headers = {}) => {
    const raw = body instanceof Uint8Array;
    const url = `https://yc.test/api/${path}`;
    const request = new Request(url, { method, headers: { cookie: [...jar].map((c) => c.join("=")).join("; "), ...headers }, body: raw ? body : body && JSON.stringify(body) });
    const waits = [];
    const res = await onRequest({ request, env, params: { path: new URL(url).pathname.split("/").slice(2) }, waitUntil: (p) => waits.push(p) });
    await Promise.all(waits);
    for (const cookie of res.headers.getSetCookie()) {
      const [, name, value] = /^([^=]+)=([^;]*)/.exec(cookie);
      if (value) jar.set(name, value);
      else jar.delete(name);
    }
    return res;
  };
  return Object.assign(call, { jar });
}
const ok = async (res) => {
  assert.ok(res.status < 400, `${res.status} ${await res.clone().text()}`);
  return res.json();
};
async function signUp(username) {
  const call = client();
  await ok(await call("POST", "signup", { username, password: "12345678" }));
  return call;
}
async function connect(call) {
  const to = new URL((await call("GET", "google/connect")).headers.get("location"));
  const back = await call("GET", `google/callback?code=c&state=${to.searchParams.get("state")}`);
  return new URL(back.headers.get("location")).search;
}
const noise = (n, seed) => Uint8Array.from({ length: n }, (_, i) => (i * 31 + seed + (i >> 8)) & 255);

const SHARED = noise(1_200_000, 8); // what a shared Drive link holds

async function upload(call, bytes, name = "kick.wav") {
  const hash = sha(bytes);
  if (bytes.length <= 1e6) await ok(await call("PUT", `blobs/${hash}`, bytes));
  else {
    const parts = Math.ceil(bytes.length / 1e6);
    for (let i = 0; i < parts; i++) {
      const part = bytes.subarray(i * 1e6, (i + 1) * 1e6);
      await ok(await call("PUT", `blobs/${hash}/${i}`, part, { "x-part-sha256": sha(part) }));
    }
    await ok(await call("POST", `blobs/${hash}/done`, { size: bytes.length, parts }));
  }
  await ok(await call("POST", "sounds", { name, hash }));
  return hash;
}
const count = (table) => env.DB.db.prepare(`SELECT count(*) n FROM ${table}`).get().n;
const download = async (call, hash) => {
  const res = await call("GET", `blobs/${hash}`);
  return res.ok ? sha(new Uint8Array(await res.arrayBuffer())) : res.status;
};

test("new sounds go to the Drive and come back, for a friend too", async () => {
  const call = await signUp("ana");
  assert.equal(await connect(call), "?drive=ok");
  const small = await upload(call, noise(1000, 1));
  const big = await upload(call, noise(2_300_000, 2));
  assert.deepEqual([count("blob_chunks"), count("drive_chunks"), google.files.size], [0, 4, 4]);
  const friend = await signUp("beto");
  assert.equal(await download(friend, small), small);
  assert.equal(await download(friend, big), big);
  const part = await friend("GET", `blobs/${big}/2`);
  assert.equal((await part.arrayBuffer()).byteLength, 300_000);
  const at = await ok(await call("GET", "google"));
  assert.deepEqual([at.state, at.room], ["on", { used: 5, limit: 15 }]);
});

test("tokens are not in the database as they are, and an answer to another session is refused", async () => {
  const call = await signUp("ana");
  const other = await signUp("beto");
  const to = new URL((await other("GET", "google/connect")).headers.get("location"));
  const res = await call("GET", `google/callback?code=c&state=${to.searchParams.get("state")}`);
  assert.match(res.headers.get("location"), /drive=no$/);
  google.scope = "openid";
  assert.equal(await connect(call), "?drive=scope");
  assert.equal(count("google_accounts"), 0);
  google.scope = undefined;
  await connect(call);
  const row = env.DB.db.prepare("SELECT * FROM google_accounts").get();
  assert.ok(row.refresh_token.length > 20 && row.access_token.length > 20);
});

test("sounds move from the database, and only once Google holds them", async () => {
  const call = await signUp("ana");
  const big = await upload(call, noise(1_500_000, 3));
  const other = await signUp("beto");
  const theirs = await upload(other, noise(500, 9));
  assert.equal((await call("POST", "google/move")).status, 409);
  await connect(call);
  const { import: job } = await ok(await call("POST", "google/move"));
  assert.deepEqual([job.total, job.state], [2, "running"]);
  assert.equal((await ok(await call("POST", "google/move"))).import.id, job.id, "one at a time");
  // With the page closed the background Worker asks for the steps, by the job's token.
  const { token } = env.DB.db.prepare("SELECT token FROM drive_imports").get();
  const step = async () => {
    const request = new Request(`https://yc.test/api/drive-imports/${job.id}/step`, { method: "POST", headers: { "x-import-token": token } });
    return ok(await onRequest({ request, env, params: { path: ["drive-imports", job.id, "step"] } }));
  };
  google.corrupt = true;
  assert.equal((await step()).wait, true);
  assert.equal(count("blob_chunks"), 3);
  google.corrupt = false;
  env.DB.db.exec("UPDATE drive_import_items SET lease = 0");
  await step();
  assert.equal((await step()).import.state, "done");
  assert.equal((await ok(await call("POST", "google/move"))).done, true);
  assert.deepEqual([count("blob_chunks"), count("drive_chunks")], [1, 2], "another user's stay");
  assert.equal(await download(call, big), big);
  assert.equal(await download(call, theirs), theirs);
});

test("without Google a sound still saves; a lost connection says so and comes back", async () => {
  const call = await signUp("ana");
  await connect(call);
  const kept = await upload(call, noise(100, 4));
  google.down = true;
  const fallback = await upload(call, noise(100, 5));
  assert.equal(count("blob_chunks"), 1);
  assert.equal(await download(call, fallback), fallback);
  assert.equal(await download(call, kept), 503);
  google.down = false;
  env.DB.db.exec("UPDATE google_accounts SET expires = 0");
  google.revoked = true;
  assert.equal(await download(call, kept), 404);
  assert.equal((await ok(await call("GET", "google"))).state, "lost");
  google.revoked = false;
  await connect(call);
  assert.equal(await download(call, kept), kept);
  assert.equal(google.folders, 1, "the same folder again");
  await ok(await call("PATCH", "google", { on: false }));
  await upload(call, noise(100, 6));
  assert.equal(count("blob_chunks"), 2);
});

test("the Drive is laid out as the library is, and follows it", async () => {
  const call = await signUp("ana");
  await connect(call);
  const kick = await upload(call, noise(100, 1), "Kick 1.wav");
  const big = await upload(call, noise(1_500_000, 2), "Loop.wav");
  const stray = noise(90, 3);
  await ok(await call("PUT", `blobs/${sha(stray)}`, stray));
  const files = [];
  for (const [path, seed] of [["Mellow.sfz", 4], ["Mellow/C3.ogg", 5]]) {
    const bytes = noise(80, seed);
    await ok(await call("PUT", `blobs/${sha(bytes)}`, bytes));
    files.push({ path, hash: sha(bytes) });
  }
  await ok(await call("POST", "plugins", { name: "Mellow EP", source: "Purity", percent: null, files }));
  const inSong = noise(70, 6);
  await ok(await call("PUT", `blobs/${sha(inSong)}`, inSong));
  const { song } = await ok(await call("POST", "songs", { name: "Milan" }));
  await ok(await call("PUT", `songs/${song.id}/sounds`, { sounds: [{ path: "My Samples/voz.wav", hash: sha(inSong) }, { path: "k.wav", hash: kick }] }));
  const { folder } = await ok(await call("POST", "sound-folders", { name: "Kit" }));
  const id = env.DB.db.prepare("SELECT id FROM sounds WHERE hash = ?").get(kick).id;
  await ok(await call("PATCH", `sounds/${id}`, { folder: folder.id }));

  // Steps at the same time, as the page asks for them.
  const tidy = async () => {
    env.DB.db.exec("UPDATE google_accounts SET tidied = 0");
    for (let round = 0; round < 40; round++) {
      env.DB.db.exec("UPDATE drive_import_items SET lease = 0");
      const { imports } = await ok(await call("GET", "drive-imports"));
      if (!imports.length) return round;
      await Promise.all([1, 2, 3].map(async () => ok(await call("POST", `drive-imports/${imports[0].id}/step`))));
    }
    assert.fail("it does not end");
  };
  const layout = () => [...google.places.values()].map((f) => `${google.tree.get(f.parents.join())}/${f.name}`).sort();
  await tidy();
  assert.deepEqual(layout(), [
    "Canciones/Milan/voz.wav",
    `Otros/${sha(stray).slice(0, 12)}`,
    "Plugins/Purity/Mellow EP/Mellow.sfz",
    "Plugins/Purity/Mellow EP/Mellow:C3.ogg",
    "Sonidos/Kit/Kick 1.wav",
    "Sonidos/Loop.wav (parte 1 de 2)",
    "Sonidos/Loop.wav (parte 2 de 2)",
  ]);
  assert.equal(new Set(google.tree.values()).size, google.tree.size, "no folder twice");
  for (const hash of [kick, big, sha(stray), sha(inSong)]) assert.equal(await download(call, hash), hash);
  assert.equal(await tidy(), 0, "nothing left to do");

  await ok(await call("PATCH", `sounds/${id}`, { name: "Bombo.wav" }));
  google.tree.clear(); // the user deleted the folders in their Drive
  await tidy();
  assert.ok(layout().includes("Sonidos/Kit/Bombo.wav"));
  await ok(await call("PATCH", `sounds/${id}`, { name: "Otro.wav" }));
  const file = env.DB.db.prepare("SELECT file_id FROM drive_chunks WHERE hash = ?").get(kick).file_id;
  const bytes = google.files.get(file);
  google.files.delete(file);
  await tidy();
  assert.equal(await tidy(), 0, "a file deleted there is not tried forever");
  google.files.set(file, bytes);
  assert.equal(await download(call, kick), kick);
});

test("what nothing uses is deleted from the Drive, and what came into use stays", async () => {
  const call = await signUp("ana");
  await connect(call);
  const kept = await upload(call, noise(100, 1), "Kick.wav");
  const stray = async (bytes) => {
    await ok(await call("PUT", `blobs/${sha(bytes)}`, bytes));
    return sha(bytes);
  };
  const [gone, late, inBeat] = [await stray(noise(1_500_000, 2)), await stray(noise(90, 3)), await stray(noise(90, 4))];
  const { db } = env.DB;
  const owner = db.prepare("SELECT id FROM users").get().id;
  const parts = db.prepare("SELECT hash, idx, file_id FROM drive_chunks ORDER BY hash, idx").all();
  db.prepare("INSERT INTO drive_imports (id, owner_id, token, name, total, created) VALUES (?, ?, 't', 'Limpiar', ?, 0)").run(`sweep-${owner}`, owner, parts.length);
  const add = db.prepare("INSERT INTO drive_import_items (import_id, idx, drive_id, folder_id, name, part) VALUES (?, ?, ?, '', ?, ?)");
  parts.forEach((p, i) => add.run(`sweep-${owner}`, i, p.hash, p.file_id, p.idx));
  // Used since the list was made.
  await ok(await call("POST", "sounds", { name: "Tarde.wav", hash: late }));
  db.prepare("INSERT INTO beat_copies (user_id, id, data, updated) VALUES (?, 'x', ?, 0)").run(owner, JSON.stringify({ rows: [{ hash: inBeat }] }));
  const step = () => call("POST", `drive-imports/sweep-${owner}/step`).then(ok);
  google.down = true;
  for (let i = 0; i < 5; i++) await step();
  assert.equal(google.files.size, 5, "Google was away: later");
  google.down = false;
  db.exec("UPDATE drive_import_items SET lease = 0");
  let last;
  for (let i = 0; i < 5; i++) last = await step();
  assert.deepEqual([last.import.state, last.import.done, last.import.skipped], ["done", 5, 0]);
  assert.equal(google.files.size, 3);
  assert.equal(await call("GET", `blobs/${gone}/info`).then((r) => r.status), 404);
  for (const hash of [kept, late, inBeat]) assert.equal(await download(call, hash), hash);
  assert.deepEqual([count("blobs"), count("drive_chunks")], [3, 3]);
});

test("without the secrets nothing changes", async () => {
  delete env.GOOGLE_CLIENT_SECRET;
  const call = await signUp("ana");
  assert.deepEqual(await ok(await call("GET", "google")), { available: false });
  const hash = await upload(call, noise(100, 7));
  assert.equal(await download(call, hash), hash);
});

test("a shared folder's sounds are copied into the user's Drive, past a full database", async () => {
  const call = await signUp("ana");
  await connect(call);
  const { prepare } = env.DB;
  env.DB.prepare = (sql) => {
    const made = prepare(sql);
    if (!sql.includes("SET lease = ?1")) return made;
    return { bind: (...a) => ({ all: async () => ({ ...(await made.bind(...a).all()), meta: { size_after: 499_000_000 } }) }) };
  };
  const made = await ok(await call("POST", "drive-imports", { name: "Kit", files: [{ id: "abcdefghijkl", name: "loop.wav", dir: "" }] }));
  for (let i = 0; i < 2; i++) await ok(await call("POST", `drive-imports/${made.import.id}/step`));
  const { sounds } = await ok(await call("GET", "sounds/all"));
  assert.deepEqual([count("blob_chunks"), count("drive_chunks"), count("sounds")], [0, 2, 1]);
  assert.ok(sounds);
  const { hash } = env.DB.db.prepare("SELECT hash FROM sounds").get();
  assert.equal(await download(call, hash), sha(SHARED));
});

test("a recorded plugin is shared, listed for the editor, and answers a friend's request", async () => {
  const ana = await signUp("ana");
  const beto = await signUp("beto");
  const make = async (more = {}, seed = 2) => {
    const files = [];
    for (const [path, bytes] of [["Pad.sfz", noise(50, 1)], ["Pad/C3 40.ogg", noise(80, seed)]]) {
      await ok(await ana("PUT", `blobs/${sha(bytes)}`, bytes));
      files.push({ path, hash: sha(bytes) });
    }
    return ok(await ana("POST", "plugins", { name: "Pad", source: "Serum", percent: 97, files, ...more }));
  };
  await make();
  await make();
  await make({}, 4);
  const font = noise(90, 3);
  await ok(await ana("PUT", `blobs/${sha(font)}`, font));
  const { plugin } = await ok(await ana("POST", "plugins", { name: "Keys", source: "Instalado", files: [{ path: "Keys.sf2", hash: sha(font) }] }));
  assert.equal((await ok(await ana("GET", "sounds/all"))).plugins.find((p) => p.id === plugin.id).main, "Keys.sf2");
  // One with that name in another plugin is not one of them.
  const other = (await ok(await ana("POST", "plugins", { name: "Pad", source: "Hybrid", files: [{ path: "Pad.sf2", hash: sha(font) }] }))).plugin;
  assert.equal((await ok(await ana("GET", "sounds/all"))).plugins.find((p) => p.id === other.id).folder, "Pad");
  await ok(await ana("DELETE", `sound-folders/${other.id}`));
  await ok(await ana("DELETE", `sound-folders/${plugin.id}`));
  const library = await ok(await ana("GET", "plugins"));
  assert.deepEqual(library.plugins.map((p) => [p.folder, p.source, p.percent]), [["Pad", "Serum", 97], ["Pad (2)", "Serum", 97]]);
  const all = await ok(await ana("GET", "sounds/all"));
  assert.deepEqual([all.sounds.length, all.plugins.length, all.plugins[0].main, all.plugins[0].source], [0, 2, "Pad.sfz", "Serum"]);
  assert.deepEqual(all.plugins[0].files.map((f) => f.path).sort(), ["Pad.sfz", "Pad/C3 40.ogg"]);
  const star = (call, on) => call("PUT", "plugins/stars", { id: library.plugins[0].id, on });
  await ok(await star(ana, true));
  await ok(await star(beto, true));
  assert.deepEqual((await ok(await ana("GET", "plugins"))).plugins.map((p) => p.starred), [1, 0]);
  await ok(await star(ana, false));
  assert.equal((await ok(await ana("GET", "plugins"))).plugins[0].starred, 0);
  // What was left out: asked for, kept when the list comes again, gone once that preset is recorded.
  const left = { source: "Serum", skipped: [{ category: "Drums", name: "Kit 1", reason: "drums" }, { name: "Frase", reason: "frase" }] };
  await ok(await ana("POST", "plugins/skipped", left));
  await ok(await ana("PUT", "plugins/skipped", { source: "Serum", category: "Drums", name: "Kit 1", wanted: true }));
  await ok(await ana("POST", "plugins/skipped", left));
  assert.deepEqual((await ok(await ana("GET", "plugins/skipped?source=Serum"))).skipped.map((s) => [s.name, s.wanted]), [["Frase", 0], ["Kit 1", 1]]);
  assert.equal((await beto("PUT", "plugins/skipped", { source: "Serum", category: "Drums", name: "Kit 1", wanted: true })).status, 404);
  await make({ name: "Kit 1", category: "Drums" });
  const now = await ok(await ana("GET", "plugins"));
  assert.deepEqual([now.skipped, now.plugins.find((p) => p.name === "Kit 1").category], [[{ source: "Serum", count: 1 }], "Drums"]);
  await ok(await ana("DELETE", `sound-folders/${now.plugins.find((p) => p.name === "Kit 1").id}`));
  const one = `plugins/${library.plugins[0].id}/files`;
  assert.deepEqual((await ok(await ana("GET", one))).files.map((f) => f.path), ["Pad.sfz", "Pad/C3 40.ogg"]);
  assert.equal((await ok(await ana("GET", "sounds"))).folders.length, 0, "no kit");
  assert.equal((await ok(await beto("GET", "plugins"))).plugins.length, 0, "private");

  await ok(await ana("PUT", "plugins/pc", { plugins: [{ name: "Serum", vendor: "Xfer" }] }));
  const { user } = await ok(await ana("GET", "me"));
  assert.equal((await beto("GET", `plugins/pc/${user.id}`)).status, 404);
  assert.equal((await beto("POST", "plugins/requests", { to: user.id, plugin: "Serum", note: "" })).status, 403);
  await ok(await ana("POST", "plugins/viewers", { username: "beto" }));
  const seen = await ok(await beto("GET", "plugins"));
  assert.deepEqual(seen.pcs.map((p) => p.username), ["ana"]);
  assert.equal((await ok(await beto("GET", `plugins/pc/${user.id}`))).plugins[0].name, "Serum");
  await ok(await beto("POST", "plugins/requests", { to: user.id, plugin: "Serum", note: "un pad oscuro" }));
  const [wish] = (await ok(await ana("GET", "plugins"))).requests;
  assert.deepEqual([wish.received, wish.username, wish.note], [1, "beto", "un pad oscuro"]);
  await make({ request: wish.id, name: "Pad oscuro" });
  const got = await ok(await beto("GET", "plugins"));
  assert.deepEqual([got.plugins.map((p) => p.folder), got.requests[0].state], [["Pad oscuro (@ana)"], "done"]);
  assert.equal((await ok(await beto("GET", "sounds/all"))).plugins.length, 1);
  assert.equal((await ok(await beto("GET", "sounds?folder=shared"))).folders.length, 0);
});

test("a preset saved again takes its own place, and is deleted by its name", async () => {
  const ana = await signUp("ana");
  const beto = await signUp("beto");
  const save = async (name, bytes) => {
    await ok(await ana("PUT", `blobs/${sha(bytes)}`, bytes));
    return ok(await ana("POST", "plugins", { name, source: "Hybrid", percent: 80, files: [{ path: `${name}.flmpst`, hash: sha(bytes) }] }));
  };
  const { plugin } = await save("General", noise(50, 1));
  await save("Whistle", noise(50, 2));
  const again = await save("General", noise(50, 3));
  assert.equal(again.plugin.id, plugin.id);
  const names = async () => (await ok(await ana("GET", "sounds/all"))).plugins.map((p) => [p.folder, p.files.map((f) => f.hash)]).sort();
  assert.deepEqual(await names(), [["General", [sha(noise(50, 3))]], ["Whistle", [sha(noise(50, 2))]]]);
  await ok(await beto("DELETE", "plugins", { source: "Hybrid", name: "Whistle" }));
  assert.equal((await names()).length, 2, "somebody else's stays");
  await ok(await ana("DELETE", "plugins", { source: "Hybrid", name: "Whistle" }));
  assert.deepEqual((await names()).map((n) => n[0]), ["General"]);
});

test("a percent is kept only with what it was measured on", async () => {
  const ana = await signUp("ana");
  const save = async (name, path, more, seed) => {
    const bytes = noise(50, seed);
    await ok(await ana("PUT", `blobs/${sha(bytes)}`, bytes));
    await ok(await ana("POST", "plugins", { name, source: "Pro-Q 4", percent: 84, files: [{ path, hash: sha(bytes) }], ...more }));
  };
  await save("General", "General.flmpst", { percent: 77, measured: "knobs" }, 1);
  await save("Milan", "Milan.flmpst", { percent: 95, measured: "setting" }, 2);
  await save("Viejo", "Viejo.flmpst", {}, 3); // an app that gave every preset the whole map's
  await save("Raro", "Raro.flmpst", { measured: "x" }, 4);
  await save("Pad", "Pad.sfz", {}, 5);
  const seen = async () => Object.fromEntries((await ok(await ana("GET", "plugins"))).plugins.map((p) => [p.name, [p.percent, p.measured]]));
  assert.deepEqual(await seen(), { General: [77, "knobs"], Milan: [95, "setting"], Viejo: [null, null], Raro: [null, null], Pad: [84, "recording"] });
  // Saved again with other settings, it was not measured.
  await save("Milan", "Milan.flmpst", { percent: null }, 6);
  assert.deepEqual((await seen()).Milan, [null, null]);
});

test("a whole plugin is shared, or categories of it, with what is recorded later", async () => {
  const [ana, beto, caro] = [await signUp("ana"), await signUp("beto"), await signUp("caro")];
  let seed = 10;
  const make = async (name, more = {}) => {
    const bytes = noise(60, seed++);
    await ok(await ana("PUT", `blobs/${sha(bytes)}`, bytes));
    return (await ok(await ana("POST", "plugins", { name, source: "Purity", percent: 90, files: [{ path: `${more.track ?? name}.sfz`, hash: sha(bytes) }], ...more }))).plugin.id;
  };
  await make("Piano 1", { category: "Piano" });
  await make("Pad 1", { category: "Synth / Pads" });
  await make("Lead 1", { category: "Synth/Leads" });
  await make("Otro", { source: "Nexus" });
  const sees = async (call) => (await ok(await call("GET", "plugins"))).plugins.map((p) => p.name).sort();
  const share = async (call, json) => ok(await call("POST", "plugins/shares", { sources: ["Purity"], ...json }));
  const shares = async () => (await ok(await ana("GET", `plugins/shares?sources=${encodeURIComponent('["Purity"]')}`))).shares;

  assert.equal((await beto("POST", "plugins/shares", { sources: ["Purity"], username: "caro" })).status, 404, "not theirs");
  assert.deepEqual(await share(ana, { username: "beto", categories: ["Piano"] }), { ok: true, waiting: true });
  // Said again before it was answered: one request, the last.
  await share(ana, { username: "beto", categories: ["Synth"] });
  const { requests } = await ok(await beto("GET", "requests"));
  assert.deepEqual(requests.map((r) => [r.type, r.name, r.from]), [["plugin", "Purity: Synth", "ana"]]);
  assert.deepEqual(await sees(beto), [], "not accepted yet");
  await ok(await beto("POST", `requests/${requests[0].id}`));
  assert.deepEqual(await sees(beto), ["Lead 1", "Pad 1"]);
  await make("Pad 2", { category: "Synth/Pads" });
  assert.deepEqual(await sees(beto), ["Lead 1", "Pad 1", "Pad 2"], "the later one");
  // All of it, at once: they said yes before.
  assert.equal((await share(ana, { username: "beto" })).waiting, false);
  assert.deepEqual(await sees(beto), ["Lead 1", "Pad 1", "Pad 2", "Piano 1"]);
  const [one] = (await ok(await beto("GET", "plugins"))).plugins;
  await ok(await beto("GET", `plugins/${one.id}/files`));
  await ok(await beto("PUT", "plugins/stars", { id: one.id, on: true }));
  assert.equal((await ok(await beto("GET", "sounds/all"))).plugins.length, 4);
  assert.equal((await caro("GET", `plugins/${one.id}/files`)).status, 404);
  assert.deepEqual(await shares(), [{ username: "beto", categories: [] }]);
  await ok(await ana("DELETE", "plugins/shares", { sources: ["Purity"], username: "beto" }));
  assert.deepEqual([await sees(beto), await shares()], [[], []]);
  assert.equal((await beto("GET", `plugins/${one.id}/files`)).status, 404);

  // And the one it was shared with can leave it.
  await share(ana, { username: "caro" });
  await ok(await caro("POST", `requests/${(await ok(await caro("GET", "requests"))).requests[0].id}`));
  assert.equal((await sees(caro)).length, 4);
  await ok(await caro("DELETE", "plugins/shares", { sources: ["Purity"], from: "ana" }));
  assert.deepEqual(await sees(caro), []);

  // A plugin that does not say its preset's name: a number, and the track it was of.
  for (const [track, name] of [["Canción Acordes", "Sonido"], ["Canción Bajo", "Sonido + Pro-Q 4"]]) await make(name, { source: "Nexus", track, itself: true, state: String(seed).padStart(24, "0") });
  const nexus = (await ok(await ana("GET", "plugins"))).plugins.filter((p) => p.source === "Nexus");
  assert.deepEqual(nexus.map((p) => [p.name, p.track]), [["Otro", null], ["Sonido 1", "Canción Acordes"], ["Sonido 2 + Pro-Q 4", "Canción Bajo"]]);
});

test("one plugin under two names stays one", async () => {
  const ana = await signUp("ana");
  const text = (s) => { const b = Buffer.alloc(2 + s.length); b.writeUInt16LE(s.length); b.write(s, 2); return b; };
  const preset = (id, seed) => {
    const chunk = Buffer.concat([text("VST3"), text(id), noise(20, seed)]);
    const head = Buffer.alloc(8);
    head.write("PLUG");
    head.writeUInt32LE(chunk.length, 4);
    return Buffer.concat([head, chunk]);
  };
  const save = async (source, name, bytes) => {
    await ok(await ana("PUT", `blobs/${sha(bytes)}`, bytes));
    return ok(await ana("POST", "plugins", { name, source, percent: 80, files: [{ path: "x.flmpst", hash: sha(bytes) }] }));
  };
  await save("Hybrid", "General", preset("abc", 1));
  await save("Hybrid Test", "Whistle", preset("abc", 2));
  await save("Hybrid Test", "General", preset("abc", 3));
  await save("Twin", "General", preset("def", 4));
  const { plugins } = await ok(await ana("GET", "plugins"));
  assert.deepEqual(plugins.map((p) => [p.source, p.name]).sort(), [["Hybrid", "General"], ["Hybrid", "Whistle"], ["Twin", "General"]]);
});

test("a plugin's files stay inside its folder", async () => {
  const ana = await signUp("ana");
  const hash = await upload(ana, noise(10, 1));
  for (const path of ["../x.sfz", "a/b/c.sfz", "x.wav", "/x.sfz", ".sfz", "a\\b.sfz"])
    assert.equal((await ana("POST", "plugins", { name: "x", source: "x", files: [{ path, hash }] })).status, 400, path);
});

test("a note becomes an instrument in tune, looped when it holds", () => {
  const lib = new Function(`${readFileSync(join(here, "site/yc-lib.js"), "utf8")}; return ycLib;`)();
  const tone = (hz, seconds, level = () => 0.5) =>
    Float32Array.from({ length: 44100 * seconds }, (_, i) => level(i / 44100) * (Math.sin((2 * Math.PI * hz * i) / 44100) + 0.4 * Math.sin((4 * Math.PI * hz * i) / 44100)));
  for (const [hz, key, note] of [[55, 33, "La1"], [265, 60, "Do4"], [1046.5, 84, "Do6"]]) {
    const { files, note: heard } = lib.noteInstrument("Pad", [tone(hz, 2)], 44100);
    const sfz = new TextDecoder().decode(files[0].bytes);
    assert.equal(heard, note);
    const tune = Number(/tune=(-?\d+)/.exec(sfz)[1]);
    const right = -1200 * Math.log2(hz / (440 * 2 ** ((key - 69) / 12)));
    assert.ok(sfz.includes(`pitch_keycenter=${key} `) && Math.abs(tune - right) <= 3, `${hz}: ${sfz} ${right}`);
    const [from, to] = [/loop_start=(\d+)/, /loop_end=(\d+)/].map((r) => Number(r.exec(sfz)[1]));
    const pcm = new Int16Array(files[1].bytes.buffer, 44);
    // The jump back is no bigger than the wave's own steps.
    const steepest = Math.max(...pcm.subarray(from, from + 2000).map((x, i) => Math.abs(pcm[from + i + 1] - x)));
    assert.ok(Math.abs(pcm[from] - pcm[to]) <= steepest * 1.6, `${hz}: click`);
  }
  const pluck = lib.noteInstrument("Bell", [tone(440, 2, (t) => Math.exp(-4 * t))], 44100);
  assert.ok(!new TextDecoder().decode(pluck.files[0].bytes).includes("loop"));
  let seed = 1;
  const hiss = Float32Array.from({ length: 44100 }, () => ((seed = (seed * 16807) % 2147483647) / 2147483647) - 0.5);
  assert.throws(() => lib.noteInstrument("x", [hiss], 44100), /nota clara/);
  assert.throws(() => lib.noteInstrument("x", [new Float32Array(1000)], 44100), /silencio/);
});

test("a .zip with an SFZ installs: its includes read in, its samples in one folder", async () => {
  const lib = new Function(`${readFileSync(new URL("./site/yc-lib.js", import.meta.url), "utf8")}; return ycLib;`)();
  const text = new TextEncoder();
  const zip = lib.writeZip([
    { path: "Pack/Presets/Soft Keys.sfz", bytes: text.encode('#define $DIR ../Samples\n<control> default_path=$DIR/\n#include "map/keys.inc"\n<region> sample=*sine key=1') },
    { path: "Pack/Presets/map/keys.inc", bytes: text.encode("// comment\r\n<region> sample=Soft C4.WAV key=60 <region> key=62 sample=soft c4.wav\r\n") },
    { path: "Pack/Samples/Soft C4.wav", bytes: noise(40, 1) },
    { path: "Pack/Samples/unused.wav", bytes: noise(40, 2) },
  ]);
  const [found, ...more] = await lib.instruments(new File([zip], "Pack.zip"));
  assert.deepEqual([found.name, more.length], ["Soft Keys", 0]);
  const files = await found.files("Teclas");
  assert.deepEqual(files.map((f) => f.path), ["Teclas.sfz", "Teclas/1.wav"]);
  const sfz = new TextDecoder().decode(files[0].bytes);
  assert.match(sfz, /<region> sample=Teclas\/1\.wav key=60 <region> key=62 sample=Teclas\/1\.wav/);
  assert.match(sfz, /sample=\*sine key=1/);
  assert.doesNotMatch(sfz, /default_path|include/);
  await assert.rejects(lib.instruments(new File([zip], "Serum.vst3")), /Mac/);
});

test("beats: a page's owner says who sees it and what they may do", async () => {
  const [ana, bob, eve] = [await signUp("beats_ana"), await signUp("beats_bob"), await signUp("beats_eve")];
  const hash = "a".repeat(64);
  const row = { name: "808 Kick", sound: { hash, name: "kick 1.wav" }, steps: [3, 0, 7], tip: { text: "llénalo de hats", bar: 1 } };
  const beat = (name, more) => ({ name, genre: "Trap", type: "replica", bpm: 120, bars: 2, rows: [row], evil: 1, ...more });
  const get = async (call) => ok(await call("GET", "beats"));
  const put = (call, id, body) => call("PUT", `beats/${id}`, { page: "beats", ...body });
  const status = async (res) => (await res).status;

  assert.equal(await status(put(ana, "tk", { beat: beat("  ") })), 400);
  await ok(await put(ana, "tk", { beat: beat("Tay Keith", {snapshot: {hash, name:"p.flm"}, preview:{hash, name:"p.wav"}, instrument:"Hybrid"}) }));
  await ok(await put(ana, "tk", { beat: beat("Tay Keith 2"), draft: true }));
  await ok(await put(ana, "new", { beat: beat("Secreto"), draft: true }));
  await ok(await put(ana, "open", { beat: beat("Abierto", { open: true }) }));
  await ok(await ana("PUT", "beats/pages/mis", { name: "Mis drums", kind: "steps", genres: ["Trap"] }));
  await ok(await ana("PUT", "beats/mio", { page: "mis", beat: beat("Mío") }));
  let mine = (await get(ana)).libraries[0];
  const of = (lib, id) => lib.beats.find((b) => b.id === id);
  const tk = of(mine, "tk");
  assert.equal(tk.data.snapshot.hash, hash);
  assert.equal(tk.data.preview.hash, hash);
  assert.deepEqual([tk.data.name, tk.draft.name, tk.data.evil, tk.data.rows[0].steps.length], ["Tay Keith", "Tay Keith 2", undefined, 32]);
  assert.equal(tk.data.rows[0].tip.text, "llénalo de hats");
  assert.equal(mine.pages[0].name, "Mis drums");

  // Shared, it waits in the other's requests, and shows only once they say yes.
  assert.equal(await status(ana("POST", "beats/shares", { page: "beats", username: "nadie_asi", can: 0 })), 404);
  await ok(await ana("POST", "beats/shares", { page: "beats", username: "@beats_bob", can: 0 }));
  assert.deepEqual([(await get(bob)).libraries.length, (await get(bob)).requests], [1, 1]);
  assert.equal(await status(put(bob, "tk", { owner: "beats_ana", beat: beat("Hack") })), 403);
  let [asked] = (await ok(await bob("GET", "requests"))).requests;
  assert.deepEqual([asked.from, asked.name, asked.type], ["beats_ana", "Beats", "beat_page"]);
  assert.equal(await status(eve("POST", `requests/${asked.id}`)), 404);
  await ok(await bob("POST", `requests/${asked.id}`));

  // A guest gets that page only: no drafts, and no exact sounds that are not opened.
  const seen = (await get(bob)).libraries[1];
  assert.deepEqual(seen.beats.map((b) => b.id).sort(), ["open", "tk"]);
  assert.deepEqual([of(seen, "tk").data.rows[0].sound, of(seen, "tk").data.rows[0].kept, "draft" in of(seen, "tk")], [null, true, false]);
  assert.equal(of(seen, "tk").data.snapshot, undefined);
  assert.equal(of(seen, "tk").data.preview, undefined);
  assert.equal(of(seen, "open").data.rows[0].sound.hash, hash);
  assert.ok(!JSON.stringify(seen).includes("Secreto"));

  // Only seeing it, they change nothing of it.
  const theirs = { owner: "beats_ana" };
  assert.equal(await status(put(bob, "tk", { ...theirs, beat: beat("Hack") })), 403);
  assert.equal(await status(put(bob, "otro", { ...theirs, beat: beat("Hack") })), 403);
  assert.equal(await status(bob("POST", "beats/tk/remove", { ...theirs, page: "beats" })), 403);
  await ok(await put(bob, "tk", { beat: beat("De Bob") })); // on their own page
  await ok(await bob("PUT", "beats/copies/c1", { source: "tk", beat: beat("Mi copia") }));
  mine = (await get(ana)).libraries[0];
  assert.equal(of(mine, "tk").data.name, "Tay Keith");
  assert.equal((await get(ana)).copies.length, 0);
  assert.equal((await get(bob)).copies[0].name, "Mi copia");

  // Allowed to change: the sounds they were not shown stay the owner's.
  await ok(await ana("POST", "beats/shares", { page: "beats", username: "beats_bob", can: 2 }));
  const edited = of((await get(bob)).libraries[1], "tk").data;
  edited.rows[0].steps[1] = 3;
  await ok(await put(bob, "tk", { ...theirs, beat: edited }));
  mine = (await get(ana)).libraries[0];
  assert.deepEqual([of(mine, "tk").data.rows[0].steps[1], of(mine, "tk").data.rows[0].sound.hash, of(mine, "tk").by], [3, hash, "beats_bob"]);
  assert.equal(await status(put(bob, "otro", { ...theirs, beat: beat("Nuevo") })), 403);
  assert.equal(await status(bob("PUT", "beats/mio", { ...theirs, page: "beats", beat: beat("Hack") })), 403); // of another page
  assert.equal(await status(put(bob, "tk", { ...theirs, beat: beat("x"), draft: true })), 403);
  const { versions } = await ok(await ana("GET", "beats/tk/history"));
  assert.deepEqual([versions.length, versions[0].beat.rows[0].steps[1], versions[0].by], [1, 0, "beats_ana"]);

  // Allowed to add and remove: what they remove is still the owner's, one call away.
  await ok(await ana("POST", "beats/shares", { page: "beats", username: "beats_bob", can: 5 }));
  await ok(await put(bob, "otro", { ...theirs, beat: beat("Nuevo") }));
  // A duplicate they make keeps the sounds they were not shown, and does not open them.
  const twin = { ...of((await get(bob)).libraries[1], "tk").data, name: "Tay Keith (copia)", open: true };
  await ok(await put(bob, "tk2", { ...theirs, from: "tk", beat: twin }));
  const copied = of((await get(ana)).libraries[0], "tk2").data;
  assert.deepEqual([copied.rows[0].sound.hash, copied.open], [hash, false]);
  assert.equal(of((await get(bob)).libraries[1], "tk2").data.rows[0].sound, null);
  await ok(await bob("POST", "beats/tk/remove", { ...theirs, page: "beats" }));
  await ok(await bob("POST", "beats/base-trap/remove", { ...theirs, page: "beats" }));
  assert.equal(await status(bob("POST", "beats/mio/remove", { ...theirs, page: "beats" })), 404);
  mine = (await get(ana)).libraries[0];
  assert.ok(!of(mine, "tk") && of(mine, "base-trap").removed && of(mine, "otro").data);
  assert.deepEqual((await ok(await bob("GET", "trash"))).items, []);
  await ok(await ana("POST", `trash/${(await ok(await ana("GET", "trash"))).items.find((i) => i.kind === "beat").id}`));
  mine = (await get(ana)).libraries[0];
  assert.deepEqual([of(mine, "tk").removed, of(mine, "tk").data.rows[0].sound.hash], [undefined, hash]);

  // Examples only from who said yes, without pointing at files; no again deletes them.
  const examples = () => env.DB.db.prepare("SELECT kind, data FROM beat_examples").all();
  assert.equal(examples().length, 0);
  await ok(await bob("PUT", "beats/learn", { on: true }));
  await ok(await bob("POST", "beats/used", { source: "tk", beat: beat("Usado") }));
  assert.deepEqual([examples().length, examples()[0].kind, examples()[0].data.includes(hash), examples()[0].data.includes("kick 1.wav")], [1, "studio", false, true]);
  await ok(await bob("PUT", "beats/learn", { on: false }));
  assert.equal(examples().length, 0);

  // Favourites are each one's own, and survive being sent twice.
  const star = (who, keys, on) => who("PUT", "beats/stars", { keys, on });
  await ok(await star(ana, ["beat:x/beats/tk", `sound:${hash}`], true));
  await ok(await star(ana, [`sound:${hash}`], true));
  assert.deepEqual([(await get(ana)).stars.sort(), (await get(bob)).stars], [["beat:x/beats/tk", `sound:${hash}`], []]);
  await ok(await star(ana, ["beat:x/beats/tk"], false));
  assert.deepEqual((await get(ana)).stars, [`sound:${hash}`]);
  assert.equal(await status(star(ana, ["otra"], true)), 400);

  // From a song: 32 bars, drums that are played with one key, and the first part's own name.
  const long = { ...beat("Largo"), bars: 32, part: "Drums", layers: [{ name: "808", bars: 32, notes: [[60, 500, 4, 100]], hit: 60 }] };
  await ok(await ana("PUT", "beats/largo", { page: "beats", beat: long }));
  const kept = of((await get(ana)).libraries[0], "largo").data;
  assert.deepEqual([kept.bars, kept.part, kept.layers[0].hit, kept.layers[0].notes.length], [32, "Drums", 60, 1]);

  await ok(await ana("DELETE", "beats/shares", { page: "beats", username: "beats_bob" }));
  assert.equal((await get(bob)).libraries.length, 1);
  await ok(await ana("DELETE", "beats/pages/mis"));
});

test("everything shared waits for a yes", async () => {
  const [ana, bob] = [await signUp("req_ana"), await signUp("req_bob")];
  const { song } = await ok(await ana("POST", "songs", { name: "Tema", folder: null }));
  const share = (canEdit) => ana("POST", "shares", { type: "song", id: song.id, username: "req_bob", canEdit });
  const list = async () => (await ok(await bob("GET", "requests"))).requests;
  await ok(await share(true));
  await ok(await share(true));
  assert.equal((await bob("GET", `songs/${song.id}`)).status, 404);
  const [asked, ...more] = await list();
  assert.deepEqual([asked.name, asked.from, asked.can, more.length], ["Tema", "req_ana", 1, 0]);
  assert.equal((await ok(await ana("GET", `shares?type=song&id=${song.id}`))).shares[0].waiting, 1);
  // No, then asked again and yes.
  await ok(await bob("DELETE", `requests/${asked.id}`));
  await ok(await share(true));
  await ok(await bob("POST", `requests/${(await list())[0].id}`));
  assert.equal((await ok(await bob("GET", `songs/${song.id}`))).song.access, "edit");
  // What they may do changes without asking again.
  await ok(await share(false));
  assert.deepEqual([(await list()).length, (await ok(await bob("GET", `songs/${song.id}`))).song.access], [0, "read"]);
  // Taken back before the answer.
  await ok(await ana("DELETE", `shares/${(await ok(await ana("GET", `shares?type=song&id=${song.id}`))).shares[0].id}`));
  await ok(await share(false));
  await ok(await ana("DELETE", `shares/${(await ok(await ana("GET", `shares?type=song&id=${song.id}`))).shares[0].id}`));
  assert.equal((await list()).length, 0);
});

test("a song's drums become the beat they came from", () => {
  const site = (name) => readFileSync(new URL(`./site/${name}.js`, import.meta.url), "utf8");
  const page = { matches: false, addEventListener() {} };
  const beats = new Function("document", "matchMedia", `${site("yc-lib")};${site("beats")}; return globalThis.ycBeats;`)(page, () => page);
  for (const [id, beat] of Object.entries(beats.BASE)) {
    // As src/app/beats.rs tells them: a step's hits as a roll, odd ones late by the swing.
    const hits = (steps) => steps.flatMap((v, s) => {
      const n = v ? Math.floor((v - 1) / 3) + 1 : 0;
      return Array.from({ length: n }, (_, k) => [s + k / n + (s % 2 ? beat.swing / 2 : 0), [0.45, 0.72, 1][(v - 1) % 3]]).filter(([at]) => at < 32);
    });
    const rows = beat.rows.map((r) => ({ name: r.name, sample: "", builtin: r.builtin, level: r.level, tone: 0, hits: hits(r.steps) }));
    const back = beats.fromSong({ name: "Drums", swing: beat.swing, rows }, beat.bpm);
    // A roll on a late step can end in the next one, which then is not empty; the built-in beats have none.
    assert.deepEqual(back.rows.map((r) => r.steps), beat.rows.map((r) => r.steps), id);
  }
});

test("rack survives doubling length and editing, including fractional timing and pan", async () => {
  const page = { matches: false, addEventListener() {} };
  const source = readFileSync(join(here, "site/beats.js"), "utf8")
    .replace("return { mount,", "return { S,resize,playbackKey,touched,gather, mount,")
    .replace("let ctx = null;", "let ctx = {decodeAudioData:async()=>({numberOfChannels:1,getChannelData:()=>[1]})};");
  const calls = [];
  const bindings = { render_beat(json) { calls.push(JSON.parse(json)); return new Uint8Array(4); } };
  const api = new Function("document", "matchMedia", "ycLib", "globalThis", source + ";return globalThis.ycBeats")(
    page, () => page, { getBlob: async () => new Uint8Array(), each: (list, n, fn) => Promise.all(list.map(fn)) }, { wasmBindings: bindings });
  const b = api.fromSong({ name:"test", notes:[[0,.125,60,.4]], expression:[[23,true]] },123.45);
  b.snapshot = {hash:"rack"};
  b.preview = {hash:"audio"};
  api.S.rack = {beat:b,keys:new Map([[b,api.playbackKey(b)]])};
  api.resize(b,4);
  api.touched();
  assert.equal(b.preview.hash,"audio");
  b.notes[0][3] = .7;
  api.touched();
  assert.equal(b.preview,undefined);
  assert.equal(b.snapshot.hash,"rack");
  await api.gather(b);
  assert.equal(calls[0].bars,4);
  assert.equal(calls[0].tempo,123.45);
  // Longer, the melody repeats, as its audio does.
  assert.deepEqual(calls[0].expression,[[23,true],[23,true]]);
  assert.deepEqual(calls[0].notes,[[0,.125,60,.7],[32,.125,60,.4]]);
});

test("the sound picker goes by what a sound is, not by the song's folder it came in", () => {
  const source = readFileSync(join(here, "site/beats.js"), "utf8").replace("return { mount,", "return { indexed, findSounds, mount,");
  const page = { matches: false, addEventListener() {} };
  const lib = readFileSync(join(here, "site/yc-lib.js"), "utf8");
  const { indexed, findSounds } = new Function("document", "matchMedia", `${lib};${source};return globalThis.ycBeats;`)(page, () => page);
  const files = {
    kick: ["PLUGG/Kicks/GoKick1.wav", "Yo Perreo Sola/KICK 1.wav", "POOF/pi'erre kick - 1.wav", "Kit/808 Kick.wav"],
    808: ["PLUGG/808s/Goyxrd 8081.wav", "PLUGG/808s/3 (POLOBOYSHAWTY).wav", "PLUGG/808s/XanGang Sub.wav", "DIOR/MELO 808 2.wav"],
    snare: ["PLUGG/Snares/GoSNR.wav", "PLUGG/Snares/4.wav", "DIOR/DIOR SNARE.wav"],
    clap: ["PLUGG/Klaps/Klap1.wav", "PLUGG/Klaps/3 (Plugg).wav", "POOF/luger clap.wav"],
    hat: ["PLUGG/HHs/(RARE) MexikoDro HiHat.wav", "PLUGG/HHs/6.wav", "Bryson Tiller/Hi Hat 1.wav", "PLUGG/HHs/Goyxrd MainHH.wav"],
    open: ["friendzone:(/@xhqrr - nice simple open hat.wav"],
    perc: ["PLUGG/Percs/7 (MEXIKODRO).wav", "frente al mar/Conga.wav", "PLUGG/Percs/GoRim (2).wav"],
    tune: ["POOF/POOF LEAD.wav", "DIOR/Dior String.mp3"],
    fx: ["POOF/ah shit tag.wav", "DIOR/[Vox] Tribal Chant (Drillers).wav"],
    other: ["Extra/Lighter.wav", "DIOR/POP SMOKE - DIOR (Official Instrumental) Prod By 808Melo.mp3"],
  };
  const sounds = Object.values(files).flat().map((path, i) => ({ path, hash: String(i), size: path.includes("Official") ? 5e6 : 1e5 }));
  const list = indexed([...sounds, { ...sounds[0], path: "Otra/GoKick1.wav" }]);
  assert.equal(list.length, sounds.length); // one file in two folders is one sound
  for (const [sort, paths] of Object.entries(files)) assert.deepEqual(list.filter((s) => s.sort === sort).map((s) => s.sound.name).sort(), paths.map((p) => p.split("/").pop()).sort(), sort);
  const found = (q) => findSounds(list, q).map((s) => s.label);
  assert.equal(found("clap")[0], "luger clap");
  assert.ok(found("clap").includes("Klap1"));
  assert.ok(found("hihat").includes("Hi Hat 1") && found("hi hat").includes("(RARE) MexikoDro HiHat"));
  assert.ok(found("percusión").includes("Conga"));
  assert.deepEqual(found("dior snare"), ["DIOR SNARE"]);
  assert.deepEqual(found("nada de esto"), []);
});

test("the looks at who uses a file go by an index", () => {
  const plan = (sql) => env.DB.db.prepare(`EXPLAIN QUERY PLAN ${sql}`).all("x").map((r) => r.detail).join();
  for (const table of ["sounds", "song_sounds"]) assert.match(plan(`SELECT 1 FROM ${table} WHERE hash = ?`), /USING .*INDEX/);
});

// ---- Songs in the Drive too ----
const FLM = (text) => new TextEncoder().encode(`10LFHEAD ${text}`);
const inDrive = (yc) => [...google.about].filter(([id, f]) => google.files.has(id) && !google.trash.has(id) && f.appProperties?.yc === yc).map(([id, f]) => ({ ...f.appProperties, id, name: f.name, bytes: Buffer.from(google.files.get(id)) }));
async function makeSong(call, name, text, sounds = []) {
  const { song } = await ok(await call("POST", "songs", { name }));
  await ok(await call("PUT", `songs/${song.id}/file`, FLM(text)));
  await ok(await call("PUT", `songs/${song.id}/sounds`, { sounds }));
  return song.id;
}
const fileOf = async (call, id) => (await (await call("GET", `songs/${id}/file`)).text()).slice(9);
const awayPut = (call, id, text, { sounds = [], by = "visit1", base = "", fresh = "", name = "Old Nav", dir = "" } = {}) => {
  const list = new TextEncoder().encode(JSON.stringify(sounds));
  const query = new URLSearchParams({ list: list.length, by, base, fresh, name, dir });
  return call("PUT", `away/songs/${id}?${query}`, new Uint8Array(Buffer.concat([list, FLM(text)])));
};
const bring = async (call, id) => (await ok(await call("POST", `drive-songs${id ? `?song=${id}` : ""}`))).brought;

test("a song is in its owner's Drive as the cloud has it, once", async () => {
  const call = await signUp("ana");
  const before = await makeSong(call, "Vieja", "de antes");
  await connect(call);
  const hash = await upload(call, noise(1_500_000, 2));
  const id = await makeSong(call, "Old Nav", "uno", [{ path: "kick.wav", hash }]);
  await ok(await call("PUT", `songs/${id}/file`, FLM("dos")));
  let [song, ...more] = inDrive("song");
  assert.deepEqual([song.name, song.bytes.toString().slice(9), more.length], ["Old Nav.flm", "dos", 0]);
  const [list, ...lists] = inDrive("list");
  assert.equal(lists.length, 0);
  assert.equal(JSON.parse(list.bytes).sounds[0].files.length, 2);
  // Those of before the Drive, and what a save could not copy, are made up for.
  google.down = true;
  await ok(await call("PUT", `songs/${id}/file`, FLM("tres")));
  google.down = false;
  assert.equal((await ok(await call("POST", "drive-songs"))).left, 0);
  assert.deepEqual(inDrive("song").map((f) => f.bytes.toString().slice(9)).sort(), ["de antes", "tres"]);
  const made = google.made;
  await ok(await call("POST", "drive-songs"));
  assert.equal(google.made, made, "nothing to do again");
  // A friend's save goes to the owner's.
  const friend = await signUp("beto");
  await ok(await call("POST", "shares", { type: "song", id, username: "beto", canEdit: true }));
  await ok(await friend("POST", `requests/${(await ok(await friend("GET", "requests"))).requests[0].id}`));
  await ok(await friend("PUT", `songs/${id}/file`, FLM("de beto")));
  assert.ok(inDrive("song").some((f) => f.bytes.toString().endsWith("de beto")));
  // A deleted one's go to the Drive's trash.
  await ok(await call("DELETE", `songs/${before}`));
  await ok(await call("POST", "drive-songs"));
  assert.deepEqual(inDrive("song").map((f) => f.name), ["Old Nav.flm"]);
});

test("with the database away a song opens and saves in the Drive, and comes back in", async () => {
  const call = await signUp("ana");
  await connect(call);
  const kick = await upload(call, noise(500, 1));
  const id = await makeSong(call, "Old Nav", "uno", [{ path: "kick.wav", hash: kick }]);
  await ok(await call("GET", "me"));
  env.away = true;
  const down = await call("GET", `songs/${id}`);
  assert.deepEqual([down.status, (await down.json()).away], [503, true]);
  assert.equal((await ok(await call("GET", "away/songs"))).songs[0].name, "Old Nav");
  const { song } = await ok(await call("GET", `away/songs/${id}`));
  assert.equal((await (await call("GET", `away/files/${song.file}`)).text()).slice(9), "uno");
  assert.equal(sha(new Uint8Array(await (await call("GET", `away/files/${song.sounds[0].files[0]}`)).arrayBuffer())), kick);
  // A take recorded meanwhile, of two parts.
  const take = noise(1_200_000, 7);
  const files = [];
  for (const i of [0, 1]) files.push((await ok(await call("PUT", `away/parts/${sha(take)}/${i}`, take.subarray(i * 1e6, (i + 1) * 1e6)))).file);
  const sounds = [...song.sounds, { path: "voz.wav", hash: sha(take), size: take.length, files }];
  const first = await ok(await awayPut(call, id, "dos", { sounds, base: song.base }));
  await ok(await awayPut(call, id, "tres", { sounds, base: `${song.base},${first.updated}` }));
  const fresh = crypto.randomUUID();
  await ok(await awayPut(call, fresh, "nueva", { by: "visit2", fresh: 1, name: "Nueva" }));
  assert.equal((await ok(await call("GET", `away/songs/${id}`))).song.by, "visit1");
  env.away = false;
  assert.deepEqual((await bring(call)).map((b) => b.copy), [undefined, undefined]);
  assert.deepEqual([await fileOf(call, id), await fileOf(call, fresh)], ["tres", "nueva"]);
  assert.equal(await download(call, sha(take)), sha(take));
  assert.equal((await ok(await call("GET", `songs/${id}`))).song.sounds.length, 2);
  assert.deepEqual([(await bring(call)).length, inDrive("song").length, inDrive("song").some((f) => f.out)], [0, 2, false]);
  assert.equal((await ok(await call("GET", `songs/${id}/backups`))).backups.length, 1, "the one it replaced is kept");
});

test("a big song is the same after the database, its copy in the Drive and a version", async () => {
  const call = await signUp("ana");
  await connect(call);
  const id = await makeSong(call, "Grande", "uno");
  const big = new Uint8Array(Buffer.concat([FLM(""), noise(1_234_567, 3)]));
  await ok(await call("PUT", `songs/${id}/file`, big));
  const read = async (path) => sha(new Uint8Array(await (await call("GET", path)).arrayBuffer()));
  const { id: version } = await ok(await call("POST", `songs/${id}/versions`, {}));
  assert.equal((await ok(await call("POST", `songs/${id}/versions`, {}))).id, version);
  assert.deepEqual([await read(`songs/${id}/file`), await read(`songs/${id}/versions/${version}/file`), sha(inDrive("song")[0].bytes)], Array(3).fill(sha(big)));
  // Its parts go to the Drive later; from there it is the same, and the song can go back to it.
  while ((await ok(await call("POST", "drive-songs"))).left);
  assert.equal(env.DB.db.prepare("SELECT count(*) AS n FROM blob_chunks").get().n, 0);
  assert.equal(await read(`songs/${id}/versions/${version}/file`), sha(big));
  await ok(await call("PUT", `songs/${id}/file`, FLM("otra")));
  await ok(await call("POST", `songs/${id}/versions/${version}/restore`));
  assert.equal(await read(`songs/${id}/file`), sha(big));
  const { versions } = await ok(await call("GET", `songs/${id}/versions`));
  assert.deepEqual(versions.map((v) => v.size), [big.length, FLM("otra").length, big.length]);
});

test("a big song's copies go to the Drive, come back whole, and leave nothing behind", async () => {
  const call = await signUp("ana");
  const big = (n) => new Uint8Array(Buffer.concat([FLM(""), noise(1_100_000, n)]));
  const id = await makeSong(call, "Grande", "uno");
  const db = env.DB.db;
  const save = async (n) => {
    db.exec("UPDATE song_backups SET created = created - 700000");
    await ok(await call("PUT", `songs/${id}/file`, big(n)));
    await new Promise((r) => setTimeout(r, 20));
  };
  const weight = () => db.prepare("SELECT (SELECT coalesce(sum(length(data)), 0) FROM song_backups) + (SELECT coalesce(sum(length(data)), 0) FROM blob_chunks) AS n").get().n;
  const moved = async () => { for (let n = 0; (await ok(await call("POST", "drive-songs"))).left; n++) assert.ok(n < 20); };
  for (const n of [1, 2, 3]) await save(n);
  assert.ok(weight() > 2_000_000, "no Drive: in the database");
  const versions = async () => (await ok(await call("GET", `songs/${id}/versions`))).copies;
  const count = (await versions()).length;
  await connect(call);
  // Google down: nothing leaves.
  google.down = true;
  const before = weight();
  await call("POST", "drive-songs");
  assert.equal(weight(), before);
  google.down = false;
  await moved();
  assert.ok(weight() < 1000);
  assert.equal((await versions()).length, count);
  const [newest] = await versions();
  const file = async (path) => sha(new Uint8Array(await (await call("GET", path)).arrayBuffer()));
  assert.equal(await file(`songs/${id}/versions/${newest.id}/file`), sha(big(2)));
  // Saved with the Drive there, it goes by itself; restored, it is the song again.
  await save(4);
  assert.equal(weight() > 0 && weight() < 1_000_000, true, "a part each save");
  await moved();
  assert.ok(weight() < 1000);
  await ok(await call("POST", `songs/${id}/backups?t=${(await versions())[1].id.slice(5)}`));
  assert.equal(await file(`songs/${id}/file`), sha(big(2)));
  // Past the last 30, its blob goes too.
  for (let n = 10; n < 42; n++) await save(n);
  await moved();
  assert.equal((await versions()).length, 30);
  assert.equal(db.prepare("SELECT count(*) AS n FROM blobs").get().n, 30);
  assert.ok(weight() < 5_000);
});

test("the audio a Mac makes stays, and takes the browser's away", async () => {
  const call = await signUp("ana");
  await connect(call);
  const id = await makeSong(call, "Con Purity", "uno");
  const { id: version } = await ok(await call("POST", `songs/${id}/versions`, {}));
  const put = async (bytes, more) => ok(await call("PUT", `songs/${id}/versions/${version}/audio`, { hash: sha(bytes), ...more }));
  const audio = async () => (await ok(await call("GET", `songs/${id}/versions/${version}`))).version.audio;
  const [browser, mac] = [noise(900, 1), noise(900, 2)];
  for (const bytes of [browser, mac]) await ok(await call("PUT", `blobs/${sha(bytes)}`, bytes));
  await put(browser);
  assert.equal((await ok(await call("GET", "unheard"))).songs.length, 0);
  assert.deepEqual((await ok(await call("GET", "unheard?mac=1"))).songs.map((s) => [s.id, s.version, s.audio]), [[id, version, sha(browser)]]);
  await put(mac, { mac: true });
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(await audio(), sha(mac));
  assert.equal(env.DB.db.prepare("SELECT count(*) AS n FROM blobs WHERE hash = ?").get(sha(browser)).n, 0);
  await put(browser);
  assert.equal(await audio(), sha(mac));
  assert.equal((await ok(await call("GET", "unheard?mac=1"))).songs.length, 0);
  // The next version is another one; without plugins, the browser's is right.
  await ok(await call("PUT", `songs/${id}/file`, FLM("dos")));
  const { id: next } = await ok(await call("POST", `songs/${id}/versions`, {}));
  assert.equal((await ok(await call("GET", "unheard?mac=1"))).songs[0].version, next);
  await ok(await call("PUT", `songs/${id}/versions/${next}/audio`, { mac: true }));
  assert.equal((await ok(await call("GET", "unheard?mac=1"))).songs.length, 0);
  assert.equal((await ok(await call("GET", "unheard"))).songs.length, 1);
  // Its plugins' presets are still to be recorded: nobody asks again once they are.
  await ok(await call("PUT", `songs/${id}/versions/${next}/audio`, { mac: 1 }));
  assert.deepEqual((await ok(await call("GET", "unheard?mac=2"))).songs.map((s) => [s.version, s.heard]), [[next, 1]]);
  await ok(await call("PUT", `songs/${id}/versions/${next}/audio`, { mac: 2 }));
  assert.equal((await ok(await call("GET", "unheard?mac=2"))).songs.length, 0);
});

test("a preset recorded of a song is found by its very sound, and says so", async () => {
  const call = await signUp("ana");
  await connect(call);
  const [one, two, three] = ["a", "b", "c"].map((c) => c.repeat(24));
  const add = async (name, n, more) => {
    const bytes = noise(900, n);
    await ok(await call("PUT", `blobs/${sha(bytes)}`, bytes));
    return ok(await call("POST", "plugins", { name, source: "Purity", kind: "Instrumento", itself: true, files: [{ path: `${name}.sfz`, hash: sha(bytes), size: 900 }], ...more }));
  };
  const all = async () => (await ok(await call("GET", "plugins"))).plugins.map((p) => [p.name, p.states, p.in_song]).sort();
  await add("Breath Bell 2", 1, { state: one });
  assert.deepEqual(await all(), [["Breath Bell 2", one, 1]]);
  // The same sound takes its place; another sound with its name does not.
  await add("Breath Bell 2", 2, { state: one });
  assert.equal((await all()).length, 1);
  await add("Breath Bell 2", 3, { state: two });
  assert.equal((await all()).length, 2);
  await add("Breath Bell 2 + Pro-Q 4", 4, { state: three });
  assert.equal((await all()).length, 3);
  // The same preset under another state.
  const more = { source: "Purity", name: "Breath Bell 2 + Pro-Q 4" };
  await ok(await call("PUT", "plugins/state", { ...more, state: "d".repeat(24) }));
  await ok(await call("PUT", "plugins/state", { ...more, state: "d".repeat(24) }));
  assert.equal((await all()).find(([name]) => name === more.name)[1], `${"d".repeat(24)} ${three}`);
  assert.equal((await call("PUT", "plugins/state", { ...more, state: "no" })).status, 400);
});

test("what was saved away never takes the place of something newer", async () => {
  const call = await signUp("ana");
  await connect(call);
  const id = await makeSong(call, "Old Nav", "uno");
  await ok(await call("GET", "me"));
  const { song } = await ok(await call("GET", `away/songs/${id}`));
  await ok(await awayPut(call, id, "del iPhone", { base: song.base }));
  await new Promise((r) => setTimeout(r, 5));
  await ok(await call("PUT", `songs/${id}/file`, FLM("de la Mac")));
  assert.ok(inDrive("song").some((f) => f.out), "a normal copy leaves it there");
  const versions = async () => (await ok(await call("GET", `songs/${id}/versions`))).versions;
  const [{ copy, both }] = await bring(call, id);
  assert.deepEqual([await fileOf(call, id), both, copy, count("songs")], ["de la Mac", true, undefined, 1]);
  const [kept] = await versions();
  assert.equal((await (await call("GET", `songs/${id}/versions/${kept.id}/file`)).text()).slice(9), "del iPhone");
  // The one saved away is the last: it stays, and the song's own goes to the versions.
  await ok(await awayPut(call, id, "la ultima", { base: song.base, by: "visit2" }));
  assert.equal((await bring(call, id))[0].both, true);
  assert.equal(await fileOf(call, id), "la ultima");
  assert.deepEqual((await versions()).map((v) => v.size), [FLM("de la Mac").length, FLM("del iPhone").length]);
  // A save that did get there, whose answer was lost: nothing new.
  await ok(await awayPut(call, id, "la ultima", { base: song.base, by: "visit4" }));
  await bring(call, id);
  assert.deepEqual([(await versions()).length, count("songs")], [2, 1]);
  assert.equal((await bring(call, id)).length, 0);
  // Google down half way: the same again, not a second copy.
  await ok(await awayPut(call, id, "otra", { base: "1", by: "visit3" }));
  const keep = globalThis.fetch;
  globalThis.fetch = (url, init) => (String(url).includes("/upload/") ? Promise.resolve(new Response("{}", { status: 500 })) : keep(url, init));
  await bring(call, id);
  globalThis.fetch = keep;
  await bring(call, id);
  assert.deepEqual([await fileOf(call, id), (await versions()).length, count("songs")], ["otra", 3, 1]);
  assert.equal(inDrive("song").filter((f) => f.out).length, 0);
});

test("the pass opens one's own Drive and nothing else, and can be made with the database away", async () => {
  const call = await signUp("ana");
  await connect(call);
  const id = await makeSong(call, "Old Nav", "uno");
  const other = await signUp("beto");
  await ok(await other("GET", "me"));
  assert.equal((await other("GET", "away/songs")).status, 428, "no Drive, no pass");
  assert.equal((await call("GET", "away/songs")).status, 428, "not before it is given");
  env.away = true;
  const to = new URL((await call("GET", "google/connect")).headers.get("location"));
  assert.match((await other("GET", `google/callback?code=c&state=${to.searchParams.get("state")}`)).headers.get("location"), /drive=no$/);
  assert.equal(other.jar.has("yc_drive"), false);
  assert.match((await call("GET", `google/callback?code=c&state=${to.searchParams.get("state")}`)).headers.get("location"), /drive=away$/);
  assert.equal((await ok(await call("GET", "away/songs"))).songs[0].id, id);
  assert.equal((await call("PUT", "away/songs/x?by=a&list=2&name=x", new Uint8Array(3))).status >= 400, true);
  env.away = false;
  const stranger = client();
  stranger.jar.set("yc_drive", call.jar.get("yc_drive"));
  assert.equal((await stranger("GET", "library")).status, 401);
  await ok(await call("POST", "logout"));
  assert.equal(call.jar.has("yc_drive"), false);
});

test("beats: a rack's samples are kept with it, and an old one's are found in the user's songs only", async () => {
  const [ana, bob] = [await signUp("ana"), await signUp("beto")];
  const hash = sha("conga");
  await ok(await ana("PUT", `blobs/${hash}`, new TextEncoder().encode("conga")));
  const id = await makeSong(ana, "Mar", "uno", [{ path: "Unzipped songs/mar/Conga.wav", hash }]);
  const paths = ["Unzipped songs/mar/Conga.wav", "otro.wav"];
  assert.deepEqual((await ok(await ana("POST", "beats/found", { paths }))).sounds, [{ path: paths[0], hash }]);
  assert.deepEqual((await ok(await bob("POST", "beats/found", { paths }))).sounds, []);
  // Gone from every song, the file of that name in one's Sounds is it, when it is the only one.
  const loose = sha("conga suelta");
  await ok(await ana("PUT", `blobs/${loose}`, new TextEncoder().encode("conga suelta")));
  await ok(await ana("POST", "sounds", { name: "Bongo.wav", hash: loose }));
  const bongo = ["lejos/Bongo.wav"];
  assert.deepEqual((await ok(await ana("POST", "beats/found", { paths: bongo }))).sounds, [{ path: bongo[0], hash: loose }]);
  assert.deepEqual((await ok(await bob("POST", "beats/found", { paths: bongo }))).sounds, []);
  await ok(await ana("POST", "sounds", { name: "Bongo.wav", hash }));
  assert.deepEqual((await ok(await ana("POST", "beats/found", { paths: bongo }))).sounds, []);
  const rack = { hash, name: "rack.flm" };
  const beat = { name: "Mar", genre: "Trap", bpm: 100, bars: 1, notes: [[0, 1, 60, 1]], snapshot: rack, samples: [{ path: paths[0], hash }, { path: "x", hash: "no" }] };
  await ok(await ana("PUT", "beats/mar", { page: "beats", beat }));
  const mine = (await ok(await ana("GET", "beats"))).libraries[0].beats.find((b) => b.id === "mar");
  assert.deepEqual(mine.data.samples, [{ path: paths[0], hash }]);
  // Where a beat can go: one's own songs, and those shared to edit.
  assert.deepEqual((await ok(await ana("GET", "pick"))).songs.map((s) => [s.id, s.owner]), [[id, null]]);
  assert.deepEqual((await ok(await bob("GET", "pick"))).songs, []);
});

test("the bin keeps what was deleted for 30 days, where it was and with whom", async () => {
  const [ana, bob] = [await signUp("ana"), await signUp("beto")];
  const db = env.DB.db;
  const n = (sql, ...a) => Object.values(db.prepare(sql).get(...a))[0];
  const items = async (call = ana) => (await ok(await call("GET", "trash"))).items;
  const lib = async (call, q = "") => ok(await call("GET", `library${q}`));
  const hash = sha("x");
  await ok(await ana("PUT", `blobs/${hash}`, new TextEncoder().encode("x")));
  const { folder } = await ok(await ana("POST", "folders", { name: "Viejas" }));
  const inner = (await ok(await ana("POST", "folders", { name: "Dentro", parent: folder.id }))).folder;
  const id = await makeSong(ana, "Mar", "uno", [{ path: "a.wav", hash }]);
  await ok(await ana("PATCH", `songs/${id}`, { folder: inner.id }));
  await ok(await ana("POST", "shares", { type: "song", id, username: "beto", edit: true }));
  await ok(await bob("POST", `requests/${(await ok(await bob("GET", "requests"))).requests[0].id}`));
  assert.equal((await bob("GET", `songs/${id}`)).status, 200);
  // The song, and then the folder it was in.
  await ok(await ana("DELETE", `songs/${id}`));
  assert.equal((await ana("GET", `songs/${id}`)).status, 404);
  assert.equal((await bob("GET", `songs/${id}`)).status, 404);
  assert.deepEqual((await items()).map((i) => [i.kind, i.name, i.days]), [["song", "Mar", 30]]);
  assert.deepEqual(await items(bob), []);
  assert.equal((await bob("POST", `trash/${(await items())[0].id}`)).status, 404);
  await ok(await ana("POST", `trash/${(await items())[0].id}`));
  assert.equal((await ok(await ana("GET", `songs/${id}`))).song.folder_id, inner.id);
  assert.equal((await bob("GET", `songs/${id}`)).status, 200, "still shared");
  assert.equal(await fileOf(ana, id), "uno");
  await ok(await ana("DELETE", `folders/${folder.id}`));
  assert.equal((await lib(ana)).folders.length, 0);
  assert.equal((await ana("GET", `songs/${id}`)).status, 404);
  assert.equal((await ok(await ana("GET", "pick"))).songs.length, 0);
  await ok(await ana("POST", `trash/${(await items())[0].id}`));
  assert.equal((await lib(ana, `?folder=${inner.id}`)).songs[0].id, id);
  assert.equal((await bob("GET", `songs/${id}`)).status, 200);
  // Beats: a name, one gone and back, one that comes with the page, and a whole page.
  const beat = { name: "Tay", genre: "Trap", bpm: 130, bars: 1, rows: [{ name: "Kick", steps: [3], sound: { hash, name: "k.wav" } }] };
  const names = async () => (await ok(await ana("GET", "beats"))).libraries[0].beats.filter((b) => b.data && !b.removed).map((b) => b.data.name);
  await ok(await ana("PUT", "beats/pages/mis", { name: "Mis drums", kind: "steps" }));
  await ok(await ana("PUT", "beats/uno", { page: "mis", beat }));
  await ok(await ana("PUT", "beats/uno/name", { page: "mis", name: "Tay Keith" }));
  assert.deepEqual(await names(), ["Tay Keith"]);
  assert.equal((await bob("PUT", "beats/uno/name", { page: "mis", owner: "ana", name: "No" })).status, 403);
  await ok(await ana("POST", "beats/uno/remove", { page: "mis" }));
  assert.deepEqual(await names(), []);
  await ok(await ana("PUT", "beats/base-trap", { page: "beats", beat: { ...beat, name: "Mío" } }));
  await ok(await ana("POST", "beats/base-trap/remove", { page: "beats" }));
  assert.ok((await ok(await ana("GET", "beats"))).libraries[0].beats.find((b) => b.id === "base-trap").removed);
  for (const it of await items()) await ok(await ana("POST", `trash/${it.id}`));
  assert.deepEqual((await names()).sort(), ["Mío", "Tay Keith"]);
  await ok(await ana("DELETE", "beats/pages/mis"));
  assert.deepEqual(await names(), ["Mío"]);
  assert.equal((await items())[0].beats, 1);
  await ok(await ana("POST", `trash/${(await items())[0].id}`));
  assert.deepEqual((await names()).sort(), ["Mío", "Tay Keith"]);
  // A plugin with all its presets, and nobody else's of the same name.
  for (const [call, name] of [[ana, "Piano"], [ana, "Pad"], [bob, "Suyo"]]) {
    await ok(await call("PUT", `blobs/${sha(name)}`, new TextEncoder().encode(name)));
    await ok(await call("POST", "plugins", { source: "Purity", name, files: [{ path: `${name}.sfz`, hash: sha(name) }] }));
  }
  const presets = async (call) => (await ok(await call("GET", "plugins"))).plugins.map((p) => p.name).sort();
  await ok(await ana("DELETE", "plugins/whole", { source: "Purity" }));
  assert.deepEqual([await presets(ana), await presets(bob)], [[], ["Suyo"]]);
  assert.deepEqual((await items())[0].name, "Purity");
  await ok(await ana("POST", `trash/${(await items())[0].id}`));
  assert.deepEqual(await presets(ana), ["Pad", "Piano"]);
  await ok(await ana("DELETE", "plugins/whole", { source: "Purity" }));
  await ok(await ana("DELETE", `songs/${id}`));
  // After 30 days it is gone, by itself.
  db.prepare("UPDATE trash SET created = created - 31 * 86400000 WHERE kind = 'song'").run();
  assert.deepEqual((await items()).map((i) => i.name), ["Purity"]);
  assert.equal(n("SELECT COUNT(*) FROM songs"), 0);
  assert.deepEqual(await ok(await ana("DELETE", "trash")), { gone: 1, more: false });
  assert.equal(n("SELECT COUNT(*) FROM plugins"), 1);
  assert.equal(n("SELECT COUNT(*) FROM sound_folders"), 1);
});

test("voice presets are only their owner's until shared, and a friend gets a copy", async () => {
  const [ana, bob] = [await signUp("ana"), await signUp("beto")];
  const all = async (call) => (await ok(await call("GET", "voice"))).presets;
  assert.deepEqual(await all(ana), [], "empty for whoever is new");
  assert.equal((await ana("POST", "voice", { name: "X", says: "", modules: [] })).status, 400);
  const { id } = await ok(await ana("POST", "voice", { name: "PND", says: "Autotune, EQ", modules: ["QUJD"] }));
  assert.deepEqual((await all(ana)).map((p) => [p.name, p.says, p.modules, p.from]), [["PND", "Autotune, EQ", ["QUJD"], undefined]]);
  assert.deepEqual(await all(bob), []);
  assert.equal((await bob("PATCH", `voice/${id}`, { name: "Mío" })).status, 404);
  assert.equal((await bob("POST", `voice/${id}/share`, { username: "ana" })).status, 404);
  await ok(await ana("PATCH", `voice/${id}`, { name: "Noche" }));
  await ok(await ana("POST", `voice/${id}/share`, { username: "@beto" }));
  const [asked] = (await ok(await bob("GET", "requests"))).requests;
  assert.deepEqual([asked.type, asked.name, asked.from], ["voice", "Noche", "ana"]);
  await ok(await bob("POST", `requests/${asked.id}`));
  // Out of its owner's list the friend's copy stays, and it comes back from the bin.
  await ok(await ana("DELETE", `voice/${id}`));
  assert.deepEqual([(await all(ana)).length, (await all(bob)).map((p) => [p.name, p.from])], [0, [["Noche", "ana"]]]);
  const [kept] = (await ok(await ana("GET", "trash"))).items;
  assert.equal(kept.kind, "voice");
  await ok(await ana("POST", `trash/${kept.id}`));
  assert.deepEqual((await all(ana)).map((p) => p.name), ["Noche"]);
});

test("a beat that is accepted brings its sounds, to the friend's own Drive too", async () => {
  const [ana, bob, eva] = [await signUp("ana"), await signUp("beto"), await signUp("eva")];
  await connect(ana);
  const up = async (text) => { await ok(await ana("PUT", `blobs/${sha(text)}`, new TextEncoder().encode(text))); return sha(text); };
  const [kick, rack, pre, sample] = [await up("kick"), await up("rack"), await up("pre"), await up("sample")];
  await connect(bob);
  const beat = { name: "Frente", genre: "Trap", bpm: 130, bars: 1, rows: [{ name: "Kick", steps: [3], sound: { hash: kick, name: "k.wav" } }],
    layers: [{ name: "Piano", bars: 1, bpm: 130, notes: [[0, 1, 60, 1]], snapshot: { hash: rack, name: "r" }, preview: { hash: pre, name: "p" }, samples: [{ path: "Kits/Piano C4.wav", hash: sample }] }] };
  await ok(await ana("PUT", "beats/uno", { page: "beats", beat }));
  assert.equal((await bob("POST", "beats/uno/share", { page: "beats", username: "eva" })).status, 404, "not theirs to share");
  const send = async (to) => ok(await ana("POST", "beats/uno/share", { page: "beats", username: to }));
  const accept = async (call) => {
    const [r] = (await ok(await call("GET", "requests"))).requests;
    return { ...r, ...(await ok(await call("POST", `requests/${r.id}`))) };
  };
  await send("@beto");
  const got = await accept(bob);
  assert.deepEqual([got.type, got.name, got.from, got.sounds], ["beat", "Frente", "ana", 2]);
  const [folder] = (await ok(await bob("GET", "sounds"))).folders;
  assert.equal(folder.name, "Beats de @ana");
  assert.deepEqual((await ok(await bob("GET", `sounds?folder=${folder.id}`))).sounds.map((s) => s.name).sort(), ["Piano C4.wav", "k.wav"]);
  const [copy] = (await ok(await bob("GET", "beats"))).copies;
  assert.deepEqual([copy.rows[0].sound.hash, copy.layers[0].samples[0].hash], [kick, sample]);
  // Twice, it does not repeat the sounds.
  await send("beto");
  assert.equal((await accept(bob)).sounds, 0);
  const jobs = async () => (await ok(await bob("GET", "drive-imports"))).imports;
  assert.equal((await jobs())[0].total, 4);
  for (let i = 0; i < 4; i++) await ok(await bob("POST", `drive-imports/${(await jobs())[0].id}/step`));
  assert.equal(env.DB.db.prepare("SELECT count(*) n FROM drive_copies").get().n, 4);
  // Ana's files gone, bob still hears it; so does who took it from him.
  for (const { file_id } of env.DB.db.prepare("SELECT file_id FROM drive_chunks").all()) google.files.delete(file_id);
  await ok(await ana("POST", "beats/uno/remove", { page: "beats" }));
  assert.equal(await (await bob("GET", `blobs/${kick}`)).text(), "kick");
  await ok(await bob("POST", `beats/${copy.id}/share`, { page: "copies", username: "eva" }));
  assert.equal((await accept(eva)).sounds, 2);
  assert.equal(await (await eva("GET", `blobs/${sample}`)).text(), "sample");
  // A melody brings the plugin it plays too, with its own preset and no other, once.
  const preset = async (call, source, name, texts) => {
    const files = [];
    for (const [path, text] of Object.entries(texts)) { await ok(await call("PUT", `blobs/${sha(text)}`, new TextEncoder().encode(text))); files.push({ path, hash: sha(text) }); }
    return ok(await call("POST", "plugins", { name, source, files }));
  };
  for (const name of ["Warm Pad", "Bell", "Lead"]) await preset(ana, "Purity", name, { [`${name}.sfz`]: `sfz ${name}`, "C4.wav": `c4 ${name}` });
  await preset(ana, "Twin 2", "Pad", { "Pad.sfz": "sfz twin" });
  const melody = (plugin, samples = []) => ({ ...beat, layers: [{ ...beat.layers[0], plugin, samples }] });
  const plugins = async (call) => (await ok(await call("GET", "plugins"))).plugins.map((p) => `${p.source}/${p.name}`).sort();
  const melodies = async (b) => { await ok(await ana("PUT", "beats/mel", { page: "beats", beat: b })); await ok(await ana("POST", "beats/mel/share", { page: "beats", username: "beto" })); return accept(bob); };
  assert.equal((await melodies(melody(["Purity", "warm pad"]))).plugins, 1);
  assert.deepEqual(await plugins(bob), ["Purity/Warm Pad"]);
  const [pad] = (await ok(await bob("GET", "plugins"))).plugins;
  assert.equal(await (await bob("GET", `blobs/${(await ok(await bob("GET", `plugins/${pad.id}/files`))).files[0].hash}`)).text(), "sfz Warm Pad");
  assert.equal((await melodies(melody(["Purity", "Warm Pad"]))).plugins, 0, "has it");
  // Told by the recording's own file; and one bob recorded himself stays his.
  assert.equal((await melodies(melody(undefined, [{ path: "x/Bell.sfz", hash: sha("sfz Bell") }]))).plugins, 1);
  await preset(bob, "FabFilter Twin 2", "Pad", { "Pad.sfz": "de beto" });
  assert.equal((await melodies(melody(["Twin 2", "Pad"]))).plugins, 0);
  assert.deepEqual(await plugins(bob), ["FabFilter Twin 2/Pad", "Purity/Bell", "Purity/Warm Pad"]);
  // A page brings the sounds its owner opened, and no others.
  const other = await up("snare");
  await ok(await ana("PUT", "beats/pages/mis", { name: "Mis", kind: "steps" }));
  await ok(await ana("PUT", "beats/dos", { page: "mis", beat: { ...beat, layers: [], rows: [{ name: "S", steps: [3], sound: { hash: other, name: "s.wav" } }] } }));
  for (const can of [0, 8]) {
    await ok(await ana("POST", "beats/shares", { page: "mis", username: "eva", can }));
    assert.equal((await accept(eva)).sounds, can ? 1 : 0);
    await ok(await eva("DELETE", "beats/shares", { page: "mis", owner: "ana" }));
  }
});

test("a song's versions, link, cover and photo", async () => {
  const [ana, bob] = [await signUp("ana"), await signUp("beto")];
  const jpeg = new Uint8Array([0xff, 0xd8, 1, 2, 3]);
  const pic = (await ok(await ana("POST", "pictures", jpeg))).id;
  {
    // A first photo is the cover of the songs there were; another one takes its place where it is, not a song's own.
    const [was, own] = [await makeSong(ana, "Antes", "a", []), await makeSong(ana, "Propia", "b", [])];
    const cover = async (song) => (await ok(await ana("GET", `songs/${song}`))).song.cover;
    const other = (await ok(await ana("POST", "pictures", new Uint8Array([0xff, 0xd8, 9])))).id;
    await ok(await ana("PUT", `songs/${own}/cover`, { picture: other }));
    const before = (await ok(await ana("POST", "pictures", new Uint8Array([0xff, 0xd8, 7])))).id;
    const beto = await makeSong(bob, "De beto", "c", []);
    await ok(await ana("PUT", "photo", { picture: before }));
    assert.deepEqual([await cover(was), await cover(own)], [before, other]);
    await ok(await ana("PUT", "photo", { picture: pic }));
    assert.deepEqual([await cover(was), await cover(own)], [pic, other]);
    assert.equal((await ok(await bob("GET", `songs/${beto}`))).song.cover, null);
  }
  await ok(await ana("PUT", "photo", { picture: pic }));
  assert.equal((await ok(await ana("GET", "me"))).user.photo, pic);
  assert.equal((await bob("PUT", "photo", { picture: pic })).status, 404, "not theirs");
  assert.equal((await ana("POST", "pictures", new TextEncoder().encode("<svg>"))).status, 400);
  const hash = sha("x");
  await ok(await ana("PUT", `blobs/${hash}`, new TextEncoder().encode("x")));
  const id = await makeSong(ana, "Mar", "uno", [{ path: "a.wav", hash }]);
  const meta = async (call = ana) => (await ok(await call("GET", `songs/${id}`))).song;
  assert.equal((await meta()).cover, pic);
  assert.ok((await meta()).edited);
  // Left: a version. Left again with nothing changed: the same one.
  const leave = async (call = ana) => (await ok(await call("POST", `songs/${id}/versions`, {}))).id;
  const first = await leave();
  assert.equal((await meta()).edited, null);
  assert.equal(await leave(), first);
  // Nobody heard it yet; with nothing that sounds it says so once, and an audio takes its place.
  const unheard = async () => (await ok(await ana("GET", "unheard"))).songs.filter((s) => s.id === id).map((s) => s.version);
  assert.deepEqual(await unheard(), [first]);
  await ok(await ana("PUT", `songs/${id}/versions/${first}/audio`, { hash: "silent" }));
  assert.deepEqual(await unheard(), []);
  // From before there were versions: its first one, once, as old as the song.
  const old = await makeSong(ana, "Vieja", "antes", []);
  env.DB.db.exec(`UPDATE song_info SET edited = NULL WHERE song_id = '${old}'; UPDATE songs SET updated = 1234 WHERE id = '${old}'`);
  assert.deepEqual((await ok(await ana("GET", "unheard"))).songs.filter((s) => s.id === old).map((s) => s.version), [null]);
  const made = await Promise.all([0, 1].map(async () => (await ok(await ana("POST", `songs/${old}/versions`, { first: true }))).id));
  assert.equal(made[0], made[1]);
  assert.deepEqual((await ok(await ana("GET", `songs/${old}/versions`))).versions.map((v) => v.created), [1234]);
  // Its link lets bob in, to change it; turned off, it does not work.
  assert.equal((await ok(await ana("GET", `songs/${id}/link`))).link, null);
  const { link } = await ok(await ana("PUT", `songs/${id}/link`, { on: true }));
  assert.equal((await ok(await bob("POST", `join/${link}`))).song.id, id);
  assert.equal((await bob("PUT", `songs/${id}/link`, { on: false })).status, 403);
  await ok(await ana("PUT", `songs/${id}/link`, { on: false }));
  assert.equal((await bob("POST", `join/${link}`)).status, 404);
  const put = (call, text, live) => call("PUT", `songs/${id}/file`, FLM(text), live ? { "x-live": live } : {});
  await ok(await put(bob, "dos", "abcdef0123:5"));
  await ok(await ana("PUT", `songs/${id}/sounds`, { sounds: [] }));
  // In the same session, a save from before what the others did changes nothing.
  await ok(await put(ana, "viejo", "abcdef0123:4"));
  assert.equal(await fileOf(ana, id), "dos");
  await leave(bob);
  let list = await ok(await ana("GET", `songs/${id}/versions`));
  assert.deepEqual(list.versions.map((v) => v.by), ["beto", "ana"]);
  assert.deepEqual(list.people.map((p) => [p.username, p.photo]), [["ana", pic], ["beto", null]]);
  // Back to the first, with its sounds; what there was is still there.
  await ok(await put(ana, "tres"));
  await ok(await ana("POST", `songs/${id}/versions/${first}/restore`));
  assert.equal(await fileOf(ana, id), "uno");
  assert.equal((await meta()).sounds.length, 1);
  assert.equal((await meta()).edited, null);
  list = await ok(await ana("GET", `songs/${id}/versions`));
  assert.equal(list.versions.length, 4);
  const files = [];
  for (const v of list.versions) files.push((await (await ana("GET", `songs/${id}/versions/${v.id}/file`)).text()).slice(9));
  assert.deepEqual(files, ["uno", "tres", "dos", "uno"]);
  await ok(await ana("PATCH", `songs/${id}/versions/${first}`, { name: "con coro" }));
  await ok(await ana("PUT", `songs/${id}/versions/${first}/audio`, { hash }));
  assert.deepEqual((await ok(await ana("GET", `songs/${id}/versions`))).versions.at(-1).audio, hash);
  const other = (await ok(await ana("POST", `songs/${id}/versions/${first}/open`))).song;
  assert.deepEqual([other.name, other.sounds.length, await fileOf(ana, other.id)], ["Mar (copia)", 1, "uno"]);
  await ok(await ana("DELETE", `songs/${id}/versions/${first}`));
  assert.equal((await ana("GET", `songs/${id}/versions/${first}`)).status, 404);
  // The room is for who may change it, and another one once someone is out.
  const room = async (call) => (await ok(await call("GET", `songs/${id}/room`))).room;
  const was = await room(ana);
  assert.equal(await room(bob), was);
  const share = (await ok(await ana("GET", `shares?type=song&id=${id}`))).shares[0];
  await ok(await ana("DELETE", `shares/${share.id}`));
  assert.equal((await bob("GET", `songs/${id}/room`)).status, 404);
  assert.notEqual(await room(ana), was);
});

test("a recorded preset goes in its one plugin, and is not there twice", async () => {
  const eva = await signUp("evaplug");
  let seed = 90;
  const keep = async (body, wave = noise(20, seed++)) => {
    const sfz = Buffer.from(`<region> sample=${body.name}/a.ogg`);
    for (const b of [sfz, wave]) await ok(await eva("PUT", `blobs/${sha(b)}`, b));
    return ok(await eva("POST", "plugins", { files: [{ path: `${body.name}.sfz`, hash: sha(sfz) }, { path: `${body.name}/a.ogg`, hash: sha(wave) }], ...body }));
  };
  const list = async () => (await ok(await eva("GET", "plugins"))).plugins.map((p) => [p.source, p.name, p.category]).sort();
  const wave = noise(20, 80);
  const first = await keep({ source: "Purity", name: "Glass", category: "Bell", identity: "vst2 50757269" }, wave);
  // Sent again after its answer was lost.
  assert.equal((await keep({ source: "Purity", name: "Glass", category: "Bell" }, wave)).plugin.id, first.plugin.id);
  await keep({ source: "Purity (VST)", name: "Hall", category: "Strings" });
  await keep({ source: "NexSynth", name: "Lead", category: "Lead", identity: "vst2 50757269" });
  // Recorded anew, in its place; the same name in another category is another.
  assert.equal((await keep({ source: "Purity", name: "Glass", category: "Bell" })).plugin.id, first.plugin.id);
  await keep({ source: "Purity", name: "Glass", category: "Perc" });
  // What the app records by itself of a track follows it; what was asked for stays.
  await keep({ source: "Purity", name: "Coros", itself: true });
  await keep({ source: "Purity", name: "Coros", itself: true });
  await keep({ source: "Twin 2", name: "Coros" });
  await keep({ source: "Twin 3", name: "Coros" });
  assert.deepEqual(await list(), [
    ["Purity", "Coros", null], ["Purity", "Glass", "Bell"], ["Purity", "Glass", "Perc"], ["Purity", "Hall", "Strings"], ["Purity", "Lead", "Lead"], ["Twin 2", "Coros", null], ["Twin 3", "Coros", null],
  ]);
  await ok(await eva("DELETE", "plugins/whole", { sources: ["Purity", "Twin 2"] }));
  assert.deepEqual(await list(), [["Twin 3", "Coros", null]]);
});

test("a drum kept from a song takes another sound, and keeps its hits", () => {
  const source = readFileSync(join(here, "site/beats.js"), "utf8").replace("return { mount,", "return { S, changeHit, mount,");
  const page = { matches: false, addEventListener() {} };
  const lib = readFileSync(join(here, "site/yc-lib.js"), "utf8");
  const { S, changeHit } = new Function("document", "matchMedia", `${lib};${source};return globalThis.ycBeats;`)(page, () => page);
  const sound = { hash: "a".repeat(64), name: "GoKick1.wav" };
  const kept = (notes) => ({ name: "Kick 2", notes, hit: 60, root: 60, sound: null, snapshot: {}, preview: {}, samples: [], instrument: "DW Sampler", tip: null });
  const change = (notes, ...picked) => {
    const part = kept(notes);
    S.rack = { beat: { bars: 1 } };
    changeHit(part, "Kick 2", ...picked);
    assert.deepEqual(["snapshot", "preview", "samples", "instrument"].filter((k) => k in part), []);
    return part;
  };
  const steps = [3, ...Array(3).fill(0), 5, ...Array(11).fill(0)];
  const row = change([[0, 1, 60, 1], [4, 0.5, 60, 0.78], [4.5, 0.5, 60, 0.78]], sound).rows[0];
  assert.deepEqual([row.sound, row.name, row.steps], [sound, "Kick 2", steps]);
  assert.deepEqual(change([[0, 1, 60, 1]], null, "Snare").rows[0].builtin, "Snare");
  // Off the steps it keeps its timing.
  const late = change([[0, 1, 60, 1], [2.2, 1, 60, 1]], sound);
  assert.deepEqual([late.rows, late.sound, late.root, late.notes.map((n) => n[0])], [undefined, sound, 60, [0, 2.2]]);
});

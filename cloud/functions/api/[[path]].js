// The cloud library's API (Cloudflare Pages Functions, D1 bound as `DB`). Accounts are a user name and a password;
// a session is an HttpOnly cookie. Everything is private to its owner; `shares` opens one song or one folder (with
// everything inside it) to one other user, to read or to edit.

import * as google from "../_google.js";

const SESSION_DAYS = 60;
const CHUNK = 1_000_000; // bytes per song_chunks row, under D1's 2 MB per row
const MAX_SONG = 64 * 1024 * 1024;
const MAX_DEPTH = 32; // folders inside folders
const SONG_EXTS = ["flm", "flp", "mid", "zip"];

export async function onRequest(ctx) {
  const { request, env, params } = ctx;
  const path = params.path || [];
  try {
    const user = await currentUser(env, request);
    const res = await route(request, env, path, user);
    return res;
  } catch (err) {
    if (err instanceof HttpError) return json({ error: err.message }, err.status);
    console.error(err);
    return json({ error: "Error del servidor" }, 500);
  }
}

class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}
const fail = (status, message) => {
  throw new HttpError(status, message);
};

function json(body, status = 200, headers = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "cache-control": "no-store", ...headers },
  });
}

const now = () => Date.now();
const newId = () => crypto.randomUUID();

async function body(request) {
  try {
    return await request.json();
  } catch {
    fail(400, "Datos no válidos");
  }
}

function cleanName(name, max = 100) {
  const s = String(name ?? "").replace(/[\u0000-\u001f\u007f/\\]/g, "").trim();
  if (!s) fail(400, "Falta el nombre");
  return s.slice(0, max);
}

async function route(request, env, path, user) {
  const [head, id, sub] = path;
  const method = request.method;
  if (head === "signup" && method === "POST") return signup(request, env);
  if (head === "login" && method === "POST") return login(request, env);
  if (head === "logout" && method === "POST") return logout(request, env);
  if (head === "me" && method === "GET") return json({ user: user && { id: user.id, username: user.username } });
  // The background Worker goes on with an import by its token, without a session.
  if (head === "drive-imports" && id && sub === "step" && method === "POST") return driveStep(request, env, user, id);
  // Google sends the browser back here, which needs a page and not an error's JSON.
  if (head === "google" && id === "callback" && method === "GET") return googleCallback(request, env, user);
  if (!user) fail(401, "Inicia sesión");
  if (head === "google") {
    if (!id && method === "GET") return googleStatus(env, user);
    if (!id && method === "PATCH") return switchGoogle(request, env, user);
    if (id === "connect" && method === "GET") return googleConnect(request, env);
    if (id === "move" && method === "POST") return moveToDrive(env, user);
  }
  if (head === "drive-imports") {
    if (!id && method === "GET") return driveImports(env, user);
    if (!id && method === "POST") return createDriveImport(request, env, user);
    if (id && !sub && method === "PATCH") return resumeDriveImport(env, user, id);
    if (id && !sub && method === "DELETE") return deleteDriveImport(env, user, id);
  }
  if (head === "library" && method === "GET") return library(request, env, user);
  if (head === "folders") {
    if (!id && method === "POST") return createFolder(request, env, user);
    if (id && method === "PATCH") return updateFolder(request, env, user, id);
    if (id && method === "DELETE") return deleteFolder(env, user, id);
  }
  if (head === "songs") {
    if (!id && method === "POST") return createSong(request, env, user);
    if (id && !sub && method === "GET") return json({ song: await readableSong(env, user, id) });
    if (id && !sub && method === "PATCH") return updateSong(request, env, user, id);
    if (id && !sub && method === "DELETE") return deleteSong(env, user, id);
    if (id && sub === "file" && method === "GET") return getSongFile(env, user, id);
    if (id && sub === "file" && method === "PUT") return putSongFile(request, env, user, id);
    if (id && sub === "duplicate" && method === "POST") return duplicateSong(env, user, id);
    if (id && sub === "backups" && method === "GET") return songBackups(env, user, id);
    if (id && sub === "backups" && method === "POST") return restoreSongBackup(env, user, id, Number(new URL(request.url).searchParams.get("t")));
  }
  if (head === "drive" && id && method === "GET") {
    if (!sub) return driveFolder(request, id);
    if (sub === "file") return driveFile(request, id);
  }
  if (head === "blobs") {
    if (id === "missing" && method === "POST") return missingBlobs(request, env);
    if (id && !sub && method === "GET") return getBlob(env, id);
    if (id && !sub && method === "PUT") return putBlob(request, env, user, id);
    if (id && sub === "info" && method === "GET") return blobInfo(env, id);
    if (id && sub === "done" && method === "POST") return finishBlob(request, env, id);
    if (id && /^\d+$/.test(sub ?? "") && method === "GET") return getBlobPart(env, id, Number(sub));
    if (id && /^\d+$/.test(sub ?? "") && method === "PUT") return putBlobPart(request, env, user, id, Number(sub));
  }
  if (head === "songs" && id && sub === "sounds" && method === "PUT") return putSongSounds(request, env, user, id);
  if (head === "sounds") {
    if (id === "all" && method === "GET") return allSounds(env, user);
    if (!id && method === "GET") return soundLibrary(request, env, user);
    if (!id && method === "POST") return createSound(request, env, user);
    if (id && method === "PATCH") return updateSound(request, env, user, id);
    if (id && method === "DELETE") return deleteSound(env, user, id);
  }
  if (head === "plugins") {
    if (!id && method === "GET") return pluginLibrary(env, user);
    if (!id && method === "POST") return createPlugin(request, env, user);
    if (!id && method === "DELETE") return deletePluginPreset(request, env, user);
    if (id === "pc" && !sub && method === "PUT") return putPcPlugins(request, env, user);
    if (id === "pc" && sub && method === "GET") return pcPlugins(env, user, sub);
    if (id === "viewers" && !sub && method === "POST") return addPcViewer(request, env, user);
    if (id === "viewers" && sub && method === "DELETE") return removePcViewer(env, user, sub);
    if (id === "requests" && !sub && method === "POST") return requestPlugin(request, env, user);
    if (id === "requests" && sub && method === "DELETE") return endPluginRequest(env, user, sub);
  }
  if (head === "sound-folders") {
    if (!id && method === "POST") return createSoundFolder(request, env, user);
    if (id && method === "PATCH") return updateSoundFolder(request, env, user, id);
    if (id && method === "DELETE") return deleteSoundFolder(env, user, id);
  }
  if (head === "shares") {
    if (!id && method === "GET") return listShares(request, env, user);
    if (!id && method === "POST") return createShare(request, env, user);
    if (id && method === "DELETE") return deleteShare(env, user, id);
  }
  fail(404, "No existe");
}

// ---- Accounts ----

async function hashPassword(password, saltHex) {
  const salt = saltHex ? hexToBytes(saltHex) : crypto.getRandomValues(new Uint8Array(16));
  const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(password), "PBKDF2", false, ["deriveBits"]);
  const bits = await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt, iterations: 100_000 }, key, 256);
  return { hash: bytesToHex(new Uint8Array(bits)), salt: bytesToHex(salt) };
}
const bytesToHex = (b) => [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
const hexToBytes = (h) => new Uint8Array(h.match(/../g).map((x) => parseInt(x, 16)));

function sameText(a, b) {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

function checkCredentials({ username, password }) {
  const name = String(username ?? "").trim();
  if (!/^[A-Za-z0-9_.-]{3,30}$/.test(name)) fail(400, "El usuario debe tener 3 a 30 letras, números, _ . o -");
  if (typeof password !== "string" || password.length < 8) fail(400, "La contraseña debe tener al menos 8 caracteres");
  if (password.length > 200) fail(400, "Contraseña demasiado larga");
  return { name, password };
}

async function signup(request, env) {
  const { name, password } = checkCredentials(await body(request));
  const exists = await env.DB.prepare("SELECT 1 FROM users WHERE username = ?").bind(name).first();
  if (exists) fail(409, "Ese usuario ya existe");
  const { hash, salt } = await hashPassword(password);
  const id = newId();
  await env.DB.prepare("INSERT INTO users (id, username, pass_hash, salt, created) VALUES (?, ?, ?, ?, ?)")
    .bind(id, name, hash, salt, now())
    .run();
  return startSession(env, request, { id, username: name });
}

async function login(request, env) {
  const { username, password } = await body(request);
  const user = await env.DB.prepare("SELECT id, username, pass_hash, salt FROM users WHERE username = ?")
    .bind(String(username ?? "").trim())
    .first();
  if (!user || typeof password !== "string") fail(401, "Usuario o contraseña incorrectos");
  const { hash } = await hashPassword(password, user.salt);
  if (!sameText(hash, user.pass_hash)) fail(401, "Usuario o contraseña incorrectos");
  return startSession(env, request, user);
}

async function startSession(env, request, user) {
  const token = bytesToHex(crypto.getRandomValues(new Uint8Array(32)));
  const expires = now() + SESSION_DAYS * 86400_000;
  await env.DB.prepare("DELETE FROM sessions WHERE expires < ?").bind(now()).run();
  await env.DB.prepare("INSERT INTO sessions (token, user_id, expires) VALUES (?, ?, ?)").bind(token, user.id, expires).run();
  const secure = new URL(request.url).protocol === "https:" ? "; Secure" : "";
  const cookie = `yc_session=${token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=${SESSION_DAYS * 86400}${secure}`;
  return json({ user: { id: user.id, username: user.username } }, 200, { "set-cookie": cookie });
}

function sessionToken(request) {
  const m = /(?:^|;\s*)yc_session=([0-9a-f]{64})/.exec(request.headers.get("cookie") || "");
  return m && m[1];
}

async function currentUser(env, request) {
  const token = sessionToken(request);
  if (!token) return null;
  return env.DB.prepare(
    "SELECT users.id, users.username FROM sessions JOIN users ON users.id = sessions.user_id WHERE token = ? AND expires > ?",
  )
    .bind(token, now())
    .first();
}

async function logout(request, env) {
  const token = sessionToken(request);
  if (token) await env.DB.prepare("DELETE FROM sessions WHERE token = ?").bind(token).run();
  return json({ ok: true }, 200, { "set-cookie": "yc_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0" });
}

// ---- Access ----

// The two kinds of folder: songs' and the sound library's.
const FOLDERS = { table: "folders", type: "folder" };
const SOUND_FOLDERS = { table: "sound_folders", type: "sound_folder" };

// What `user` may do with a folder: "own", "edit", "read", or null. A share of a folder covers all inside it.
async function folderAccess(env, user, folderId, kind = FOLDERS) {
  let id = folderId;
  let best = null;
  for (let depth = 0; id && depth <= MAX_DEPTH; depth++) {
    const folder = await env.DB.prepare(`SELECT id, owner_id, parent_id FROM ${kind.table} WHERE id = ?`).bind(id).first();
    if (!folder) return best;
    if (folder.owner_id === user.id) return "own";
    const share = await env.DB.prepare("SELECT can_edit FROM shares WHERE item_type = ? AND item_id = ? AND user_id = ?")
      .bind(kind.type, folder.id, user.id)
      .first();
    if (share) best = share.can_edit ? "edit" : best === "edit" ? "edit" : "read";
    if (best === "edit") return best;
    id = folder.parent_id;
  }
  return best;
}

async function songAccess(env, user, song) {
  if (song.owner_id === user.id) return "own";
  const share = await env.DB.prepare("SELECT can_edit FROM shares WHERE item_type = 'song' AND item_id = ? AND user_id = ?")
    .bind(song.id, user.id)
    .first();
  let access = share ? (share.can_edit ? "edit" : "read") : null;
  if (access !== "edit" && song.folder_id) {
    const inherited = await folderAccess(env, user, song.folder_id);
    if (inherited === "edit" || inherited === "own") access = "edit";
    else if (inherited === "read") access = "read";
  }
  return access;
}

const SONG_COLUMNS =
  "songs.id, songs.owner_id, songs.folder_id, songs.name, songs.ext, songs.size, songs.color, songs.created, songs.updated, users.username AS owner";

async function songRow(env, id) {
  return env.DB.prepare(`SELECT ${SONG_COLUMNS} FROM songs JOIN users ON users.id = songs.owner_id WHERE songs.id = ?`)
    .bind(id)
    .first();
}

async function readableSong(env, user, id) {
  const song = await songRow(env, id);
  const access = song && (await songAccess(env, user, song));
  if (!access) fail(404, "Canción no encontrada");
  const sounds = await env.DB.prepare(
    "SELECT song_sounds.path, song_sounds.hash, blobs.size FROM song_sounds JOIN blobs ON blobs.hash = song_sounds.hash WHERE song_id = ?",
  )
    .bind(id)
    .all();
  return { ...song, access, sounds: sounds.results };
}

async function editableSong(env, user, id) {
  const song = await readableSong(env, user, id);
  if (song.access === "read") fail(403, "Solo puedes ver esta canción");
  return song;
}

// A folder the user may put things in; null is the top of their own library.
async function writableFolder(env, user, folderId) {
  if (!folderId) return null;
  const access = await folderAccess(env, user, folderId);
  if (access !== "own" && access !== "edit") fail(403, "No puedes guardar en esa carpeta");
  return folderId;
}

// ---- Library ----

async function library(request, env, user) {
  const url = new URL(request.url);
  const folderId = url.searchParams.get("folder") || null;
  if (folderId === "shared") return sharedWithMe(env, user);
  let access = "own";
  const path = [];
  if (folderId) {
    access = await folderAccess(env, user, folderId);
    if (!access) fail(404, "Carpeta no encontrada");
    let id = folderId;
    for (let depth = 0; id && depth <= MAX_DEPTH; depth++) {
      const f = await env.DB.prepare("SELECT id, name, parent_id, owner_id FROM folders WHERE id = ?").bind(id).first();
      if (!f) break;
      path.unshift({ id: f.id, name: f.name });
      if (f.owner_id !== user.id && (await folderAccess(env, user, f.parent_id)) == null) break;
      id = f.parent_id;
    }
  }
  const folders = await env.DB.prepare(
    `SELECT folders.id, folders.name, folders.updated, folders.owner_id, users.username AS owner,
       (SELECT COUNT(*) FROM songs WHERE songs.folder_id = folders.id) AS songs,
       (SELECT COUNT(*) FROM shares WHERE item_type = 'folder' AND item_id = folders.id) AS shared
     FROM folders JOIN users ON users.id = folders.owner_id
     WHERE ${folderId ? "folders.parent_id = ?1" : "folders.parent_id IS NULL AND folders.owner_id = ?1"}`,
  )
    .bind(folderId || user.id)
    .all();
  const songs = await env.DB.prepare(
    `SELECT ${SONG_COLUMNS}, (SELECT COUNT(*) FROM shares WHERE item_type = 'song' AND item_id = songs.id) AS shared
     FROM songs JOIN users ON users.id = songs.owner_id
     WHERE ${folderId ? "songs.folder_id = ?1" : "songs.folder_id IS NULL AND songs.owner_id = ?1"}`,
  )
    .bind(folderId || user.id)
    .all();
  return json({ folder: folderId, access, path, folders: folders.results, songs: songs.results });
}

async function sharedWithMe(env, user) {
  const folders = await env.DB.prepare(
    `SELECT folders.id, folders.name, folders.updated, folders.owner_id, users.username AS owner, shares.can_edit,
       (SELECT COUNT(*) FROM songs WHERE songs.folder_id = folders.id) AS songs, 1 AS shared
     FROM shares JOIN folders ON folders.id = shares.item_id JOIN users ON users.id = folders.owner_id
     WHERE shares.item_type = 'folder' AND shares.user_id = ?`,
  )
    .bind(user.id)
    .all();
  const songs = await env.DB.prepare(
    `SELECT ${SONG_COLUMNS}, shares.can_edit, 1 AS shared
     FROM shares JOIN songs ON songs.id = shares.item_id JOIN users ON users.id = songs.owner_id
     WHERE shares.item_type = 'song' AND shares.user_id = ?`,
  )
    .bind(user.id)
    .all();
  return json({ folder: "shared", access: "read", path: [], folders: folders.results, songs: songs.results });
}

// ---- Folders ----

async function createFolder(request, env, user) {
  const { name, parent } = await body(request);
  const parentId = await writableFolder(env, user, parent || null);
  // A folder inside a shared one belongs to that folder's owner, so the share covers it.
  const owner = parentId
    ? (await env.DB.prepare("SELECT owner_id FROM folders WHERE id = ?").bind(parentId).first()).owner_id
    : user.id;
  const id = newId();
  const t = now();
  await env.DB.prepare("INSERT INTO folders (id, owner_id, parent_id, name, created, updated) VALUES (?, ?, ?, ?, ?, ?)")
    .bind(id, owner, parentId, cleanName(name), t, t)
    .run();
  return json({ folder: { id } }, 201);
}

async function ownFolder(env, user, id) {
  const folder = await env.DB.prepare("SELECT * FROM folders WHERE id = ? AND owner_id = ?").bind(id, user.id).first();
  if (!folder) fail(404, "Carpeta no encontrada");
  return folder;
}

async function updateFolder(request, env, user, id) {
  const folder = await ownFolder(env, user, id);
  const changes = await body(request);
  const name = changes.name !== undefined ? cleanName(changes.name) : folder.name;
  let parent = folder.parent_id;
  if (changes.parent !== undefined) {
    parent = changes.parent || null;
    if (parent) {
      await ownFolder(env, user, parent);
      // Not into itself or a folder inside it.
      let at = parent;
      for (let depth = 0; at && depth <= MAX_DEPTH; depth++) {
        if (at === id) fail(400, "Una carpeta no puede ir dentro de sí misma");
        at = (await env.DB.prepare("SELECT parent_id FROM folders WHERE id = ?").bind(at).first())?.parent_id;
      }
    }
  }
  await env.DB.prepare("UPDATE folders SET name = ?, parent_id = ?, updated = ? WHERE id = ?").bind(name, parent, now(), id).run();
  return json({ ok: true });
}

async function deleteFolder(env, user, id) {
  await ownFolder(env, user, id);
  // Shares of what is inside go too (songs, folders and chunks cascade).
  const ids = [id];
  for (let i = 0; i < ids.length && ids.length < 5000; i++) {
    const kids = await env.DB.prepare("SELECT id FROM folders WHERE parent_id = ?").bind(ids[i]).all();
    ids.push(...kids.results.map((k) => k.id));
  }
  for (const folderId of ids) {
    await env.DB.batch([
      env.DB.prepare("DELETE FROM shares WHERE item_type = 'song' AND item_id IN (SELECT id FROM songs WHERE folder_id = ?)").bind(folderId),
      env.DB.prepare("DELETE FROM shares WHERE item_type = 'folder' AND item_id = ?").bind(folderId),
    ]);
  }
  await env.DB.prepare("DELETE FROM folders WHERE id = ?").bind(id).run();
  return json({ ok: true });
}

// ---- Songs ----

function songExt(name, fallback = "flm") {
  const m = /\.([A-Za-z0-9]+)$/.exec(name || "");
  const ext = m ? m[1].toLowerCase() : fallback;
  if (!SONG_EXTS.includes(ext)) fail(400, "Tipo de archivo no válido");
  return ext;
}
const stem = (name) => String(name || "").replace(/\.[A-Za-z0-9]+$/, "");

async function createSong(request, env, user) {
  const { name, folder, ext } = await body(request);
  const folderId = await writableFolder(env, user, folder || null);
  const owner = folderId
    ? (await env.DB.prepare("SELECT owner_id FROM folders WHERE id = ?").bind(folderId).first()).owner_id
    : user.id;
  const id = newId();
  const t = now();
  const color = crypto.getRandomValues(new Uint8Array(1))[0] % 8;
  await env.DB.prepare(
    "INSERT INTO songs (id, owner_id, folder_id, name, ext, size, color, created, updated) VALUES (?, ?, ?, ?, ?, 0, ?, ?, ?)",
  )
    .bind(id, owner, folderId, cleanName(stem(name)), songExt(`x.${ext || "flm"}`), color, t, t)
    .run();
  return json({ song: await readableSong(env, user, id) }, 201);
}

async function updateSong(request, env, user, id) {
  const song = await editableSong(env, user, id);
  const changes = await body(request);
  const name = changes.name !== undefined ? cleanName(stem(changes.name)) : song.name;
  let folder = song.folder_id;
  if (changes.folder !== undefined) {
    if (song.access !== "own") fail(403, "Solo quien la creó puede moverla");
    folder = changes.folder || null;
    if (folder) await ownFolder(env, user, folder);
  }
  await env.DB.prepare("UPDATE songs SET name = ?, folder_id = ?, updated = ? WHERE id = ?").bind(name, folder, now(), id).run();
  return json({ ok: true });
}

async function deleteSong(env, user, id) {
  const song = await readableSong(env, user, id);
  if (song.access !== "own") fail(403, "Solo quien la creó puede borrarla");
  await env.DB.batch([
    env.DB.prepare("DELETE FROM shares WHERE item_type = 'song' AND item_id = ?").bind(id),
    env.DB.prepare("DELETE FROM songs WHERE id = ?").bind(id),
  ]);
  return json({ ok: true });
}

async function getSongFile(env, user, id) {
  const song = await readableSong(env, user, id);
  const chunks = await env.DB.prepare("SELECT data FROM song_chunks WHERE song_id = ? ORDER BY idx").bind(id).all();
  const parts = chunks.results.map((c) => new Uint8Array(c.data));
  const bytes = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    bytes.set(p, at);
    at += p.length;
  }
  const fileName = encodeURIComponent(`${song.name}.${song.ext}`);
  return new Response(bytes, {
    headers: {
      "content-type": "application/octet-stream",
      "cache-control": "no-store",
      "x-file-name": fileName,
    },
  });
}

// What a song file is, by its first bytes: the name the editor gives it can be wrong (a song opened from a ZIP is
// saved under the ZIP's name but is not one).
function sniffExt(bytes, fallback) {
  const head = String.fromCharCode(...bytes.subarray(0, 8));
  if (head.startsWith("PK\x03\x04")) return "zip";
  if (head.startsWith("FLhd")) return "flp";
  if (head.startsWith("MThd")) return "mid";
  if (head.startsWith("10LFHEAD")) return "flm";
  return fallback === "zip" ? "flm" : fallback;
}

const BACKUP_EVERY = 3 * 60 * 1000; // at most one saved copy of a song's previous file per 3 minutes
const BACKUPS_KEPT = 30;

async function putSongFile(request, env, user, id) {
  const song = await editableSong(env, user, id);
  const bytes = new Uint8Array(await request.arrayBuffer());
  if (!bytes.length) fail(400, "Archivo vacío");
  if (bytes.length > MAX_SONG) fail(413, "La canción es demasiado grande");
  const header = request.headers.get("x-file-name");
  const fileName = header ? decodeURIComponent(header) : `${song.name}.${song.ext}`;
  const ext = sniffExt(bytes, songExt(fileName, song.ext));
  const name = header ? cleanName(stem(fileName)) : song.name;
  const t = now();
  const statements = [];
  // Keeps the file being replaced, so a bad save (a song that failed to open, then autosaved) can be undone.
  const last = await env.DB.prepare("SELECT max(created) t FROM song_backups WHERE song_id = ?").bind(id).first();
  if (song.size && !(last?.t > t - BACKUP_EVERY)) {
    statements.push(
      env.DB.prepare("INSERT INTO song_backups (song_id, created, idx, ext, size, data) SELECT song_id, ?, idx, ?, ?, data FROM song_chunks WHERE song_id = ?").bind(t, song.ext, song.size, id),
      env.DB.prepare(
        "DELETE FROM song_backups WHERE song_id = ? AND created NOT IN (SELECT DISTINCT created FROM song_backups WHERE song_id = ? ORDER BY created DESC LIMIT ?)",
      ).bind(id, id, BACKUPS_KEPT),
    );
  }
  statements.push(env.DB.prepare("DELETE FROM song_chunks WHERE song_id = ?").bind(id));
  for (let i = 0, idx = 0; i < bytes.length; i += CHUNK, idx++) {
    statements.push(
      env.DB.prepare("INSERT INTO song_chunks (song_id, idx, data) VALUES (?, ?, ?)").bind(id, idx, bytes.subarray(i, i + CHUNK)),
    );
  }
  statements.push(
    env.DB.prepare("UPDATE songs SET name = ?, ext = ?, size = ?, updated = ? WHERE id = ?").bind(name, ext, bytes.length, t, id),
  );
  await env.DB.batch(statements);
  return json({ song: await readableSong(env, user, id) });
}

// The saved copies of a song's earlier files, newest first.
async function songBackups(env, user, id) {
  await editableSong(env, user, id);
  const rows = await env.DB.prepare("SELECT DISTINCT created, ext, size FROM song_backups WHERE song_id = ? ORDER BY created DESC").bind(id).all();
  return json({ backups: rows.results });
}

// Puts an earlier file back; the file it replaces is kept as a copy too.
async function restoreSongBackup(env, user, id, created) {
  const song = await editableSong(env, user, id);
  const backup = await env.DB.prepare("SELECT ext, size FROM song_backups WHERE song_id = ? AND created = ? LIMIT 1").bind(id, created).first();
  if (!backup) fail(404, "No existe esa copia");
  const t = now();
  await env.DB.batch([
    env.DB.prepare("INSERT INTO song_backups (song_id, created, idx, ext, size, data) SELECT song_id, ?, idx, ?, ?, data FROM song_chunks WHERE song_id = ?").bind(t, song.ext, song.size, id),
    env.DB.prepare("DELETE FROM song_chunks WHERE song_id = ?").bind(id),
    env.DB.prepare("INSERT INTO song_chunks (song_id, idx, data) SELECT song_id, idx, data FROM song_backups WHERE song_id = ? AND created = ?").bind(id, created),
    env.DB.prepare("UPDATE songs SET ext = ?, size = ?, updated = ? WHERE id = ?").bind(backup.ext, backup.size, t, id),
  ]);
  return json({ song: await readableSong(env, user, id) });
}

// A copy of a song the user can read: theirs, next to the original when that is in their own folder, else at the top.
async function duplicateSong(env, user, id) {
  const song = await readableSong(env, user, id);
  const folder = song.owner_id === user.id ? song.folder_id : null;
  const copy = newId();
  const t = now();
  const name = `${song.name} (copia)`.slice(0, 100);
  await env.DB.batch([
    env.DB.prepare(
      "INSERT INTO songs (id, owner_id, folder_id, name, ext, size, color, created, updated) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    ).bind(copy, user.id, folder, name, song.ext, song.size, (song.color + 1) % 8, t, t),
    env.DB.prepare("INSERT INTO song_chunks (song_id, idx, data) SELECT ?, idx, data FROM song_chunks WHERE song_id = ?").bind(copy, id),
    env.DB.prepare("INSERT INTO song_sounds (song_id, path, hash) SELECT ?, path, hash FROM song_sounds WHERE song_id = ?").bind(copy, id),
  ]);
  return json({ song: await readableSong(env, user, copy) }, 201);
}

// ---- Sharing ----

async function ownItem(env, user, type, id) {
  if (type === "folder") return ownFolder(env, user, id);
  if (type === "sound_folder") return ownSoundFolder(env, user, id);
  if (type === "sound") {
    const sound = await env.DB.prepare("SELECT * FROM sounds WHERE id = ? AND owner_id = ?").bind(id, user.id).first();
    if (!sound) fail(404, "Sonido no encontrado");
    return sound;
  }
  if (type === "song") {
    const song = await env.DB.prepare("SELECT * FROM songs WHERE id = ? AND owner_id = ?").bind(id, user.id).first();
    if (!song) fail(404, "Canción no encontrada");
    return song;
  }
  fail(400, "Tipo no válido");
}

async function listShares(request, env, user) {
  const url = new URL(request.url);
  const type = url.searchParams.get("type");
  const id = url.searchParams.get("id");
  await ownItem(env, user, type, id);
  const rows = await env.DB.prepare(
    "SELECT shares.id, users.username, shares.can_edit FROM shares JOIN users ON users.id = shares.user_id WHERE item_type = ? AND item_id = ?",
  )
    .bind(type, id)
    .all();
  return json({ shares: rows.results });
}

async function createShare(request, env, user) {
  const { type, id, username, canEdit } = await body(request);
  await ownItem(env, user, type, id);
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim()).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ya es tuyo");
  await env.DB.prepare(
    `INSERT INTO shares (id, item_type, item_id, user_id, can_edit, created) VALUES (?, ?, ?, ?, ?, ?)
     ON CONFLICT (item_type, item_id, user_id) DO UPDATE SET can_edit = excluded.can_edit`,
  )
    .bind(newId(), type, id, other.id, canEdit ? 1 : 0, now())
    .run();
  return json({ ok: true }, 201);
}

async function deleteShare(env, user, id) {
  const share = await env.DB.prepare("SELECT * FROM shares WHERE id = ?").bind(id).first();
  if (!share) fail(404, "No existe");
  // The owner takes a share back; the one it was shared with can leave it.
  if (share.user_id !== user.id) await ownItem(env, user, share.item_type, share.item_id);
  await env.DB.prepare("DELETE FROM shares WHERE id = ?").bind(id).run();
  return json({ ok: true });
}

// ---- Google Drive ----
// A folder or file shared as "anyone with the link", read as a visitor without an account: the folder's embeddable
// list, and the file's download, handed on as it streams (Google allows neither from another site's page).

const DRIVE_ID = /^[A-Za-z0-9_-]{10,100}$/;

function driveUrl(base, request, id) {
  if (!DRIVE_ID.test(id)) fail(400, "Ese link de Drive no es válido");
  const url = new URL(base);
  url.searchParams.set("id", id);
  // Links from before 2021 carry a key besides the id.
  const key = new URL(request.url).searchParams.get("resourcekey");
  if (key && /^[A-Za-z0-9_-]{1,100}$/.test(key)) url.searchParams.set("resourcekey", key);
  return url;
}

const unescapeHtml = (s) =>
  s.replace(/&(?:#(\d+)|#x([0-9a-f]+)|(amp|lt|gt|quot|apos));/gi, (_, dec, hex, name) =>
    name ? { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" }[name.toLowerCase()] : String.fromCodePoint(Math.min(0x10ffff, dec ? Number(dec) : parseInt(hex, 16))),
  );

async function driveFolder(request, id) {
  const res = await fetch(driveUrl("https://drive.google.com/embeddedfolderview", request, id));
  if (res.status === 429) fail(503, "Google está limitando las descargas. Inténtalo en unos minutos.");
  const html = res.ok ? await res.text() : "";
  // A private or missing folder answers with an error or a sign-in page, neither with a list.
  if (!html.includes("flip-entries")) fail(404, "No pude abrir la carpeta. En Drive ponla como «Cualquier persona con el enlace».");
  const entries = [];
  const entry = /<a href="https:\/\/drive\.google\.com\/(drive\/folders|file\/d)\/([A-Za-z0-9_-]+)([^"]*)"[\s\S]*?<div class="flip-entry-title">([^<]*)<\/div>/g;
  for (const [, kind, entryId, rest, name] of html.matchAll(entry)) {
    const key = /[?&;]resourcekey=([A-Za-z0-9_-]+)/.exec(rest)?.[1];
    entries.push({ id: entryId, name: unescapeHtml(name), folder: kind !== "file/d", ...(key ? { key } : {}) });
  }
  return json({ name: unescapeHtml(/<title>([^<]*)<\/title>/.exec(html)?.[1] || "").trim() || "Drive", entries });
}

async function driveFile(request, id) {
  const url = driveUrl("https://drive.usercontent.google.com/download", request, id);
  url.searchParams.set("export", "download");
  url.searchParams.set("confirm", "t"); // big files: past the "can't scan for viruses" page
  const res = await fetch(url);
  // A page instead of the file: it is private, or was downloaded too often today.
  if (!res.ok || !res.headers.get("content-disposition")) {
    await res.body?.cancel();
    if (res.status === 429 || res.status >= 500) fail(503, "Google está limitando las descargas. Inténtalo en unos minutos.");
    fail(403, "Drive no dejó bajar un archivo. Revisa que esté compartido con el enlace.");
  }
  const headers = { "content-type": "application/octet-stream", "cache-control": "no-store", "x-content-type-options": "nosniff" };
  const name = /filename\*=UTF-8''([^;]+)/i.exec(res.headers.get("content-disposition"))?.[1] ?? encodeURIComponent(/filename="([^"]*)"/i.exec(res.headers.get("content-disposition"))?.[1] ?? "");
  if (/^[\x21-\x7e]+$/.test(name)) headers["x-file-name"] = name;
  const size = res.headers.get("content-length");
  if (size) headers["x-file-size"] = size;
  return new Response(res.body, { headers });
}

// The server copies a folder's sounds from Drive itself, so a phone neither carries them nor has to stay: the client
// lists the files once, then each `step` copies one part of one file (a Worker on the free plan has little CPU time a
// request). The open page asks for steps, and so does the background Worker (cloud/import-cron).

const STORE_LIMIT = 450_000_000; // the free plan's database holds 500 MB; songs still need room to save
const DRIVE_LEASE = 90_000; // a step that takes longer is given to another
const DRIVE_TRIES = 8;
const IMPORT_COLUMNS = "id, name, state, total, done, skipped";

async function driveImports(env, user) {
  const rows = await env.DB.prepare(`SELECT ${IMPORT_COLUMNS} FROM drive_imports WHERE owner_id = ? AND state != 'done' ORDER BY created`).bind(user.id).all();
  return json({ imports: rows.results });
}

async function createDriveImport(request, env, user) {
  const { name, files } = await body(request);
  if (!Array.isArray(files) || !files.length || files.length > 3000) fail(400, "Datos no válidos");
  const t = now();
  const folder = (folderId, parent, folderName) =>
    env.DB.prepare("INSERT INTO sound_folders (id, owner_id, parent_id, name, color, created, updated) VALUES (?, ?, ?, ?, ?, ?, ?)").bind(
      folderId, user.id, parent, cleanName(folderName), crypto.getRandomValues(new Uint8Array(1))[0] % 8, t, t,
    );
  const id = newId();
  const kit = newId();
  const title = cleanName(name);
  const statements = [
    env.DB.prepare("DELETE FROM drive_imports WHERE state = 'done' AND created < ?").bind(t - 7 * 86400_000),
    folder(kit, null, title),
  ];
  const folders = new Map([["", kit]]);
  const folderOf = (dir) => {
    if (!folders.has(dir)) {
      const cut = dir.lastIndexOf("/");
      const parent = folderOf(dir.slice(0, Math.max(0, cut)));
      const folderId = newId();
      statements.push(folder(folderId, parent, dir.slice(cut + 1)));
      folders.set(dir, folderId);
    }
    return folders.get(dir);
  };
  const items = files.map((f) => {
    const dir = String(f?.dir ?? "");
    if (!DRIVE_ID.test(f?.id ?? "") || dir.length > 1000 || dir.split("/").length > 20) fail(400, "Datos no válidos");
    return { id: f.id, key: /^[A-Za-z0-9_-]{1,100}$/.test(f.key ?? "") ? f.key : null, folder: folderOf(dir), name: cleanName(f.name, 200) };
  });
  if (folders.size > 400) fail(400, "Son demasiadas carpetas");
  statements.push(
    env.DB.prepare("INSERT INTO drive_imports (id, owner_id, token, name, total, created) VALUES (?, ?, ?, ?, ?, ?)").bind(
      id, user.id, bytesToHex(crypto.getRandomValues(new Uint8Array(32))), title, items.length, t,
    ),
    env.DB.prepare(
      `INSERT INTO drive_import_items (import_id, idx, drive_id, resource_key, folder_id, name)
       SELECT ?, key, value ->> 'id', value ->> 'key', value ->> 'folder', value ->> 'name' FROM json_each(?)`,
    ).bind(id, JSON.stringify(items)),
  );
  await env.DB.batch(statements);
  return json({ import: await env.DB.prepare(`SELECT ${IMPORT_COLUMNS} FROM drive_imports WHERE id = ?`).bind(id).first() }, 201);
}

async function resumeDriveImport(env, user, id) {
  await env.DB.prepare("UPDATE drive_imports SET state = 'running' WHERE id = ? AND owner_id = ? AND state = 'full'").bind(id, user.id).run();
  return json({ ok: true });
}

// Stops an import: what it copied stays.
async function deleteDriveImport(env, user, id) {
  await env.DB.prepare("DELETE FROM drive_imports WHERE id = ? AND owner_id = ?").bind(id, user.id).run();
  return json({ ok: true });
}

async function driveStep(request, env, user, id) {
  const job = await env.DB.prepare("SELECT * FROM drive_imports WHERE id = ?").bind(id).first();
  const token = request.headers.get("x-import-token") || "";
  if (!job || !(job.owner_id === user?.id || sameText(token, job.token))) fail(404, "No existe");
  const reply = async (more = {}) =>
    json({ import: await env.DB.prepare(`SELECT ${IMPORT_COLUMNS} FROM drive_imports WHERE id = ?`).bind(id).first(), ...more });
  if (job.state !== "running") return reply();
  const t = now();
  const claimed = await env.DB.prepare(
    `UPDATE drive_import_items SET lease = ?1 WHERE import_id = ?2 AND idx =
       (SELECT idx FROM drive_import_items WHERE import_id = ?2 AND status = 0 AND lease < ?3 ORDER BY lease, idx LIMIT 1)
     RETURNING *`,
  )
    .bind(t + DRIVE_LEASE, id, t)
    .all();
  const item = claimed.results[0];
  // All taken by other steps, or waiting to be tried again.
  if (!item) return reply({ wait: true });
  const mine = [id, item.idx];
  const drive = await storesInDrive(env, job.owner_id);
  const moves = id.startsWith(MOVE);
  if (!moves && !drive && claimed.meta?.size_after > STORE_LIMIT) {
    await env.DB.batch([
      env.DB.prepare("UPDATE drive_imports SET state = 'full' WHERE id = ?").bind(id),
      env.DB.prepare("UPDATE drive_import_items SET lease = 0 WHERE import_id = ? AND idx = ?").bind(...mine),
    ]);
    return reply();
  }
  // Counts the item once, whoever ends it, and the import with its last one.
  const end = (status) => [
    env.DB.prepare(
      `UPDATE drive_imports SET ${status === 1 ? "done = done + 1" : "skipped = skipped + 1"},
         state = CASE WHEN done + skipped + 1 >= total THEN 'done' ELSE state END
       WHERE id = ?1 AND EXISTS (SELECT 1 FROM drive_import_items WHERE import_id = ?1 AND idx = ?2 AND status = 0)`,
    ).bind(...mine),
    env.DB.prepare("UPDATE drive_import_items SET status = ? WHERE import_id = ? AND idx = ?").bind(status, ...mine),
  ];
  // Later, further apart each time; then without it.
  const again = async () => {
    if (item.tries + 1 >= DRIVE_TRIES) await env.DB.batch(end(2));
    else
      await env.DB.prepare("UPDATE drive_import_items SET tries = tries + 1, lease = ? WHERE import_id = ? AND idx = ?")
        .bind(now() + 5000 * 2 ** item.tries, ...mine)
        .run();
    return reply({ wait: true });
  };

  if (moves) {
    const part = [item.drive_id, item.part];
    const kept = await env.DB.prepare("SELECT data FROM blob_chunks WHERE hash = ? AND idx = ?").bind(...part).first();
    // It goes from the database only once Google holds the same bytes.
    const stored = kept && (await storePart(env, drive, ...part, new Uint8Array(kept.data), false));
    if (kept && !stored) return again();
    const moved = kept ? [stored, env.DB.prepare("DELETE FROM blob_chunks WHERE hash = ? AND idx = ?").bind(...part)] : [];
    await env.DB.batch([...moved, ...end(1)]);
    return reply();
  }

  const url = driveUrl("https://drive.usercontent.google.com/download", request, item.drive_id);
  if (item.resource_key) url.searchParams.set("resourcekey", item.resource_key);
  url.searchParams.set("export", "download");
  url.searchParams.set("confirm", "t");
  const from = item.part * CHUNK;
  let res;
  let bytes;
  try {
    res = await fetch(url, { headers: { range: `bytes=${from}-${from + CHUNK - 1}` } });
    const isFile = res.headers.get("content-disposition");
    if (res.status === 206 && isFile) bytes = new Uint8Array(await res.arrayBuffer());
    else {
      await res.body?.cancel();
      if (res.status === 429 || res.status >= 500) return again();
      // Private, gone, blocked for today, or empty (no range of it exists).
      await env.DB.batch(end(2));
      return reply();
    }
  } catch {
    return again();
  }
  const size = Number(/\/(\d+)$/.exec(res.headers.get("content-range") || "")?.[1]);
  if (!size || size > MAX_BLOB) {
    await env.DB.batch(end(2));
    return reply();
  }
  if (bytes.length !== Math.min(CHUNK, size - from)) return again();
  // A file of one part is named by its SHA-256 as ever. Hashing a bigger one whole takes more than a step has: its name
  // is the hash of which Drive file it is, in which version.
  const parts = Math.ceil(size / CHUNK);
  const named = parts === 1 ? bytes : new TextEncoder().encode(`drive:${item.drive_id}:${size}:${res.headers.get("last-modified")}`);
  const hash = bytesToHex(new Uint8Array(await crypto.subtle.digest("SHA-256", named)));
  const have = await env.DB.prepare("SELECT ready FROM blobs WHERE hash = ?").bind(hash).first();
  const last = have?.ready || item.part === parts - 1;
  const statements = [];
  if (!have?.ready) {
    // Never into the database past its limit: with the Drive away for a while, the part is tried again.
    const full = claimed.meta?.size_after > STORE_LIMIT;
    const stored = await storePart(env, drive, hash, item.part, bytes, !full);
    if (!stored) return again();
    statements.push(env.DB.prepare("INSERT OR IGNORE INTO blobs (hash, size, created, ready) VALUES (?, ?, ?, 0)").bind(hash, size, t), stored);
  }
  if (!last)
    statements.push(env.DB.prepare("UPDATE drive_import_items SET part = ?, tries = 0, lease = 0 WHERE import_id = ? AND idx = ? AND status = 0").bind(item.part + 1, ...mine));
  else {
    if (!have?.ready) {
      // Every part must be of this version: a file changed on Drive half way starts again.
      const others = await env.DB.prepare(`SELECT count(*) n FROM (${PARTS}) WHERE idx < ?2`).bind(hash, parts - 1).first();
      if (others.n !== parts - 1) {
        await env.DB.prepare("UPDATE drive_import_items SET part = 0 WHERE import_id = ? AND idx = ?").bind(...mine).run();
        return again();
      }
      statements.push(env.DB.prepare("UPDATE blobs SET size = ?, ready = 1 WHERE hash = ?").bind(size, hash));
    }
    statements.push(
      // Not twice, and not into a folder deleted meanwhile.
      env.DB.prepare(
        `INSERT INTO sounds (id, owner_id, folder_id, name, hash, size, created, updated)
         SELECT ?1, owner_id, id, ?2, ?3, ?4, ?5, ?5 FROM sound_folders WHERE id = ?6
           AND EXISTS (SELECT 1 FROM drive_import_items WHERE import_id = ?7 AND idx = ?8 AND status = 0)`,
      ).bind(newId(), item.name, hash, size, t, item.folder_id, ...mine),
      ...end(1),
    );
  }
  await env.DB.batch(statements);
  return reply();
}

// ---- The user's own Drive ----

async function googleStatus(env, user) {
  if (!google.configured(env)) return json({ available: false });
  const row = await google.account(env, user.id);
  const left = await env.DB.prepare(`SELECT count(*) AS parts, coalesce(sum(length(data)), 0) AS bytes FROM blob_chunks WHERE ${MINE}`).bind(user.id).first();
  const room = row && row.state !== "lost" ? await google.room(env, row) : null;
  return json({ available: true, state: row?.state ?? null, room, left });
}

async function googleConnect(request, env) {
  if (!google.configured(env)) fail(503, "Google Drive todavía no está configurado");
  return Response.redirect(await google.connectUrl(env, request, sessionToken(request)), 302);
}

async function googleCallback(request, env, user) {
  const how = !user || !google.configured(env) ? "no" : await google.connect(env, request, sessionToken(request), user).catch((err) => (console.error(err), "error"));
  return Response.redirect(`${new URL(request.url).origin}/?drive=${how}`, 302);
}

// Whether new sounds go to the Drive. The connection stays either way: the sounds already there are read through it.
async function switchGoogle(request, env, user) {
  const { on } = await body(request);
  await env.DB.prepare("UPDATE google_accounts SET state = ? WHERE user_id = ? AND state != 'lost'").bind(on ? "on" : "off", user.id).run();
  return googleStatus(env, user);
}

// The parts in the database of finished sounds that the user ?1 owns, in their library or in a song.
const MINE = `hash IN (SELECT hash FROM blobs WHERE ready = 1) AND hash IN
  (SELECT hash FROM sounds WHERE owner_id = ?1 UNION SELECT hash FROM song_sounds WHERE song_id IN (SELECT id FROM songs WHERE owner_id = ?1))`;

// Moves the user's sounds from the database to their Drive: a job like an import's, one item a part, so that the page
// may be closed (`driveStep`, which knows it by its id).
const MOVE = "move-";

async function moveToDrive(env, user) {
  if (!(await storesInDrive(env, user.id))) fail(409, "Conecta tu Google Drive primero");
  const id = MOVE + user.id;
  const job = () => env.DB.prepare(`SELECT ${IMPORT_COLUMNS} FROM drive_imports WHERE id = ?`).bind(id).first();
  const under = await job();
  if (under?.state === "running") return json({ done: false, import: under });
  const left = await env.DB.prepare(`SELECT count(*) AS n FROM blob_chunks WHERE ${MINE}`).bind(user.id).first();
  if (!left.n) return json({ done: true });
  await env.DB.batch([
    env.DB.prepare("DELETE FROM drive_imports WHERE id = ?").bind(id),
    env.DB.prepare(
      `INSERT INTO drive_imports (id, owner_id, token, name, total, created)
       SELECT ?2, ?1, ?3, 'Mover al Drive', count(*), ?4 FROM blob_chunks WHERE ${MINE}`,
    ).bind(user.id, id, bytesToHex(crypto.getRandomValues(new Uint8Array(32))), now()),
    env.DB.prepare(
      `INSERT INTO drive_import_items (import_id, idx, drive_id, folder_id, name, part)
       SELECT ?2, row_number() OVER (ORDER BY hash, idx) - 1, hash, '', '', idx FROM blob_chunks WHERE ${MINE}`,
    ).bind(user.id, id),
  ]);
  return json({ done: false, import: await job() });
}

// ---- Sound files (blobs) ----
// Named by their SHA-256: a client that holds a hash is one that was given the file (a song or a sound it may read).

const HASH = /^[0-9a-f]{64}$/;
const MAX_BLOB = 64 * 1024 * 1024;
// The parts of the blob ?1, wherever each one is kept.
const PARTS = "SELECT idx, length(data) AS size FROM blob_chunks WHERE hash = ?1 UNION SELECT idx, size FROM drive_chunks WHERE hash = ?1";

// Where new sounds of the user go: their Drive's account, or null for the database.
async function storesInDrive(env, userId) {
  const row = await google.account(env, userId);
  return row?.state === "on" ? row : null;
}

// The statement that keeps part `idx` of a blob: in the Drive `drive`, whose file is made here, else (or when Google
// refuses it) in the database. Null when it may not go to the database (`orDatabase` false).
async function storePart(env, drive, hash, idx, bytes, orDatabase = true) {
  const file = drive && (await google.putPart(env, drive, hash, idx, bytes).catch(() => null));
  if (file) return env.DB.prepare("INSERT OR REPLACE INTO drive_chunks (hash, idx, size, user_id, file_id) VALUES (?, ?, ?, ?, ?)").bind(hash, idx, bytes.length, drive.user_id, file);
  return orDatabase ? env.DB.prepare("INSERT OR REPLACE INTO blob_chunks (hash, idx, data) VALUES (?, ?, ?)").bind(hash, idx, bytes) : null;
}

// Part `idx` of a blob, as a response's body.
async function readPart(env, hash, idx) {
  const kept = await env.DB.prepare("SELECT data FROM blob_chunks WHERE hash = ? AND idx = ?").bind(hash, idx).first();
  if (kept) return new Uint8Array(kept.data);
  const part = await env.DB.prepare("SELECT user_id, file_id FROM drive_chunks WHERE hash = ? AND idx = ?").bind(hash, idx).first();
  if (!part) fail(404, "No existe");
  const res = await google.getPart(env, part).catch(() => fail(503, "Google Drive está ocupado. Inténtalo en unos segundos."));
  if (!res) fail(404, "Este sonido está en un Google Drive que ya no está conectado, o fue borrado de ahí");
  return res.body;
}

async function missingBlobs(request, env) {
  const { hashes } = await body(request);
  if (!Array.isArray(hashes) || hashes.length > 2000 || !hashes.every((h) => HASH.test(h))) fail(400, "Datos no válidos");
  const have = new Set();
  for (let i = 0; i < hashes.length; i += 90) {
    const part = hashes.slice(i, i + 90);
    const rows = await env.DB.prepare(`SELECT hash FROM blobs WHERE ready = 1 AND hash IN (${part.map(() => "?").join(",")})`).bind(...part).all();
    rows.results.forEach((r) => have.add(r.hash));
  }
  return json({ missing: [...new Set(hashes)].filter((h) => !have.has(h)) });
}

async function putBlob(request, env, user, hash) {
  if (!HASH.test(hash)) fail(400, "Datos no válidos");
  const bytes = new Uint8Array(await request.arrayBuffer());
  if (bytes.length > MAX_BLOB) fail(413, "El sonido es demasiado grande");
  const digest = bytesToHex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
  if (digest !== hash) fail(400, "El archivo no coincide");
  if (await env.DB.prepare("SELECT 1 FROM blobs WHERE hash = ?").bind(hash).first()) return json({ ok: true });
  // One batch, one transaction: the row and all its chunks, or nothing.
  const statements = [env.DB.prepare("INSERT OR IGNORE INTO blobs (hash, size, created) VALUES (?, ?, ?)").bind(hash, bytes.length, now())];
  const drive = await storesInDrive(env, user.id);
  for (let i = 0, idx = 0; i < bytes.length || idx === 0; i += CHUNK, idx++) {
    statements.push(await storePart(env, drive, hash, idx, bytes.subarray(i, i + CHUNK)));
  }
  await env.DB.batch(statements);
  return json({ ok: true }, 201);
}

// Big files go up and down in parts of CHUNK bytes, one request each: a Worker on the free plan has
// little CPU time per request, and hashing or copying a whole 15 MB file in one request runs out of it.
// Each part is checked against its own SHA-256. The whole file's hash is the client's word, as with
// any content-addressed store that is not re-read: a small, trusted group shares this one.
async function putBlobPart(request, env, user, hash, idx) {
  if (!HASH.test(hash) || idx > MAX_BLOB / CHUNK) fail(400, "Datos no válidos");
  const bytes = new Uint8Array(await request.arrayBuffer());
  if (!bytes.length || bytes.length > CHUNK) fail(400, "Datos no válidos");
  const digest = bytesToHex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
  if (digest !== request.headers.get("x-part-sha256")) fail(400, "El archivo no coincide");
  const blob = await env.DB.prepare("SELECT ready FROM blobs WHERE hash = ?").bind(hash).first();
  if (blob?.ready) return json({ ok: true });
  await env.DB.batch([
    env.DB.prepare("INSERT OR IGNORE INTO blobs (hash, size, created, ready) VALUES (?, 0, ?, 0)").bind(hash, now()),
    await storePart(env, await storesInDrive(env, user.id), hash, idx, bytes),
  ]);
  return json({ ok: true }, 201);
}

async function finishBlob(request, env, hash) {
  if (!HASH.test(hash)) fail(400, "Datos no válidos");
  const { size, parts } = await body(request);
  if (!Number.isInteger(size) || !Number.isInteger(parts) || size < 1 || size > MAX_BLOB || parts !== Math.ceil(size / CHUNK)) fail(400, "Datos no válidos");
  const got = await env.DB.prepare(`SELECT count(*) n, sum(size) bytes, max(idx) top FROM (${PARTS})`).bind(hash).first();
  if (got.n !== parts || got.bytes !== size || got.top !== parts - 1) fail(400, "Faltan partes del archivo");
  await env.DB.prepare("UPDATE blobs SET size = ?, ready = 1 WHERE hash = ?").bind(size, hash).run();
  return json({ ok: true });
}

async function readyBlob(env, hash) {
  if (!HASH.test(hash)) fail(400, "Datos no válidos");
  const blob = await env.DB.prepare("SELECT size FROM blobs WHERE hash = ? AND ready = 1").bind(hash).first();
  if (!blob) fail(404, "No existe");
  return blob;
}

async function blobInfo(env, hash) {
  const { size } = await readyBlob(env, hash);
  return json({ size, parts: Math.max(1, Math.ceil(size / CHUNK)) });
}

const IMMUTABLE = { "content-type": "application/octet-stream", "cache-control": "private, max-age=31536000, immutable" };

async function getBlobPart(env, hash, idx) {
  await readyBlob(env, hash);
  return new Response(await readPart(env, hash, idx), { headers: IMMUTABLE });
}

// The whole file, read one part at a time as the client takes it (for downloads).
async function getBlob(env, hash) {
  const { size } = await readyBlob(env, hash);
  const parts = Math.max(1, Math.ceil(size / CHUNK));
  // The first before the answer starts, so that what is not there is an error and not half a file.
  const first = await readPart(env, hash, 0);
  if (parts === 1) return new Response(first, { headers: IMMUTABLE });
  let idx = 0;
  const stream = new ReadableStream({
    async pull(controller) {
      const part = idx ? await readPart(env, hash, idx) : first;
      controller.enqueue(new Uint8Array(await new Response(part).arrayBuffer()));
      if (++idx >= parts) controller.close();
    },
  });
  return new Response(stream, { headers: { ...IMMUTABLE, "content-length": String(size) } });
}

async function putSongSounds(request, env, user, id) {
  await editableSong(env, user, id);
  const { sounds } = await body(request);
  if (!Array.isArray(sounds) || sounds.length > 2000) fail(400, "Datos no válidos");
  for (const s of sounds) if (typeof s.path !== "string" || !s.path || s.path.length > 500 || !HASH.test(s.hash)) fail(400, "Datos no válidos");
  const { missing } = await (await missingBlobs(new Request("http://x", { method: "POST", body: JSON.stringify({ hashes: sounds.map((s) => s.hash) }) }), env)).json();
  if (missing.length) fail(409, "Faltan sonidos por subir");
  const statements = [env.DB.prepare("DELETE FROM song_sounds WHERE song_id = ?").bind(id)];
  for (const s of sounds) {
    statements.push(env.DB.prepare("INSERT OR REPLACE INTO song_sounds (song_id, path, hash) VALUES (?, ?, ?)").bind(id, s.path, s.hash));
  }
  await env.DB.batch(statements);
  return json({ ok: true });
}

// ---- Sound library ----

async function ownSoundFolder(env, user, id) {
  const folder = await env.DB.prepare("SELECT * FROM sound_folders WHERE id = ? AND owner_id = ?").bind(id, user.id).first();
  if (!folder) fail(404, "Carpeta no encontrada");
  return folder;
}

async function writableSoundFolder(env, user, folderId) {
  if (!folderId) return { id: null, owner: user.id };
  const access = await folderAccess(env, user, folderId, SOUND_FOLDERS);
  if (access !== "own" && access !== "edit") fail(403, "No puedes guardar en esa carpeta");
  const f = await env.DB.prepare("SELECT owner_id FROM sound_folders WHERE id = ?").bind(folderId).first();
  return { id: folderId, owner: f.owner_id };
}

const SOUND_COLUMNS =
  "sounds.id, sounds.owner_id, sounds.folder_id, sounds.name, sounds.hash, sounds.size, sounds.created, sounds.updated, users.username AS owner";

const NO_PLUGIN = "sound_folders.id NOT IN (SELECT folder_id FROM plugins)";

async function soundLibrary(request, env, user) {
  const folderId = new URL(request.url).searchParams.get("folder") || null;
  if (folderId === "shared") {
    const folders = await env.DB.prepare(
      `SELECT sound_folders.id, sound_folders.name, sound_folders.color, sound_folders.updated, sound_folders.owner_id, users.username AS owner,
         shares.can_edit, 1 AS shared, (SELECT COUNT(*) FROM sounds WHERE sounds.folder_id = sound_folders.id OR sounds.folder_id IN (SELECT kid.id FROM sound_folders AS kid WHERE kid.parent_id = sound_folders.id)) AS sounds
       FROM shares JOIN sound_folders ON sound_folders.id = shares.item_id JOIN users ON users.id = sound_folders.owner_id
       WHERE shares.item_type = 'sound_folder' AND shares.user_id = ? AND ${NO_PLUGIN}`,
    ).bind(user.id).all();
    const sounds = await env.DB.prepare(
      `SELECT ${SOUND_COLUMNS}, shares.can_edit, 1 AS shared FROM shares JOIN sounds ON sounds.id = shares.item_id
       JOIN users ON users.id = sounds.owner_id WHERE shares.item_type = 'sound' AND shares.user_id = ?`,
    ).bind(user.id).all();
    return json({ folder: "shared", access: "read", path: [], folders: folders.results, sounds: sounds.results });
  }
  let access = "own";
  const path = [];
  if (folderId) {
    access = await folderAccess(env, user, folderId, SOUND_FOLDERS);
    if (!access) fail(404, "Carpeta no encontrada");
    let id = folderId;
    for (let depth = 0; id && depth <= MAX_DEPTH; depth++) {
      const f = await env.DB.prepare("SELECT id, name, parent_id, owner_id FROM sound_folders WHERE id = ?").bind(id).first();
      if (!f) break;
      path.unshift({ id: f.id, name: f.name });
      if (f.owner_id !== user.id && (await folderAccess(env, user, f.parent_id, SOUND_FOLDERS)) == null) break;
      id = f.parent_id;
    }
  }
  const where = folderId ? "parent_id = ?1" : "parent_id IS NULL AND sound_folders.owner_id = ?1";
  const folders = await env.DB.prepare(
    `SELECT sound_folders.id, sound_folders.name, sound_folders.color, sound_folders.updated, sound_folders.owner_id, users.username AS owner,
       (SELECT COUNT(*) FROM sounds WHERE sounds.folder_id = sound_folders.id OR sounds.folder_id IN (SELECT kid.id FROM sound_folders AS kid WHERE kid.parent_id = sound_folders.id)) AS sounds,
       (SELECT COUNT(*) FROM shares WHERE item_type = 'sound_folder' AND item_id = sound_folders.id) AS shared
     FROM sound_folders JOIN users ON users.id = sound_folders.owner_id WHERE ${where} AND ${NO_PLUGIN}`,
  ).bind(folderId || user.id).all();
  const sounds = await env.DB.prepare(
    `SELECT ${SOUND_COLUMNS}, (SELECT COUNT(*) FROM shares WHERE item_type = 'sound' AND item_id = sounds.id) AS shared
     FROM sounds JOIN users ON users.id = sounds.owner_id
     WHERE ${folderId ? "sounds.folder_id = ?1" : "sounds.folder_id IS NULL AND sounds.owner_id = ?1"}`,
  ).bind(folderId || user.id).all();
  return json({ folder: folderId, access, path, folders: folders.results, sounds: sounds.results });
}

// Every sound the user may use, with its folder path, for the editor: their own, and what was shared with them.
async function allSounds(env, user) {
  const folders = new Map();
  const add = (rows, prefix) => rows.forEach((f) => folders.set(f.id, { ...f, prefix }));
  const own = await env.DB.prepare(`SELECT id, parent_id, name, owner_id FROM sound_folders WHERE owner_id = ? AND ${NO_PLUGIN}`).bind(user.id).all();
  add(own.results, null);
  const sharedRoots = await env.DB.prepare(
    `SELECT sound_folders.id, sound_folders.name, users.username AS owner FROM shares
     JOIN sound_folders ON sound_folders.id = shares.item_id JOIN users ON users.id = sound_folders.owner_id
     WHERE shares.item_type = 'sound_folder' AND shares.user_id = ? AND ${NO_PLUGIN}`,
  ).bind(user.id).all();
  // Shared folders and everything below them.
  let frontier = sharedRoots.results.map((f) => ({ id: f.id, parent_id: null, name: `${f.name} (@${f.owner})`, root: true }));
  add(frontier, "Compartido");
  for (let depth = 0; frontier.length && depth <= MAX_DEPTH && folders.size < 5000; depth++) {
    const next = [];
    for (const f of frontier) {
      const kids = await env.DB.prepare(`SELECT id, parent_id, name FROM sound_folders WHERE parent_id = ? AND ${NO_PLUGIN}`).bind(f.id).all();
      next.push(...kids.results.filter((k) => !folders.has(k.id)));
    }
    add(next, null);
    frontier = next;
  }
  const pathOf = (id) => {
    const parts = [];
    for (let at = folders.get(id), depth = 0; at && depth <= MAX_DEPTH; depth++) {
      parts.unshift(at.name);
      if (at.prefix) parts.unshift(at.prefix);
      at = at.root ? null : folders.get(at.parent_id);
    }
    return parts.join("/");
  };
  const ids = [...folders.keys()];
  const rows = [];
  const mine = await env.DB.prepare("SELECT id, folder_id, name, hash, size FROM sounds WHERE owner_id = ? AND folder_id IS NULL").bind(user.id).all();
  rows.push(...mine.results);
  for (let i = 0; i < ids.length; i += 90) {
    const part = ids.slice(i, i + 90);
    const r = await env.DB.prepare(`SELECT id, folder_id, name, hash, size FROM sounds WHERE folder_id IN (${part.map(() => "?").join(",")})`).bind(...part).all();
    rows.push(...r.results);
  }
  const sharedSounds = await env.DB.prepare(
    `SELECT sounds.id, NULL AS folder_id, sounds.name, sounds.hash, sounds.size FROM shares JOIN sounds ON sounds.id = shares.item_id
     WHERE shares.item_type = 'sound' AND shares.user_id = ?`,
  ).bind(user.id).all();
  const list = rows.map((s) => ({ path: [pathOf(s.folder_id), s.name].filter(Boolean).join("/"), hash: s.hash, size: s.size }));
  list.push(...sharedSounds.results.map((s) => ({ path: `Compartido/${s.name}`, hash: s.hash, size: s.size })));
  return json({ sounds: list, plugins: await pluginFiles(env, user) });
}

// ---- Plugins: instruments recorded key by key ----

const PLUGIN_FILES = 1000;
// The file that is the plugin: an SFZ, a SoundFont someone installed, or our Autotune's preset fitted to another one.
const MAIN = /^[^/]+\.(sfz|sf2|flmpst)$/i;

// The user's own, then what is shared with them.
async function pluginRows(env, user) {
  const rows = await env.DB.prepare(
    `SELECT sound_folders.id, sound_folders.name, sound_folders.color, sound_folders.updated, sound_folders.owner_id, users.username AS owner,
       plugins.source, plugins.percent, plugins.created,
       (SELECT COUNT(*) FROM shares WHERE item_type = 'sound_folder' AND item_id = sound_folders.id) AS shared
     FROM plugins JOIN sound_folders ON sound_folders.id = plugins.folder_id JOIN users ON users.id = sound_folders.owner_id
     WHERE sound_folders.owner_id = ?1
       OR sound_folders.id IN (SELECT item_id FROM shares WHERE item_type = 'sound_folder' AND user_id = ?1)
     ORDER BY sound_folders.owner_id != ?1, plugins.created`,
  ).bind(user.id).all();
  // Each one's own folder name for the editor: two with one name are told apart.
  const taken = new Set();
  for (const p of rows.results) {
    const base = p.owner_id === user.id ? p.name : `${p.name} (@${p.owner})`;
    let folder = base;
    for (let n = 2; taken.has(folder.toLowerCase()); n++) folder = `${base} (${n})`;
    taken.add(folder.toLowerCase());
    p.folder = folder;
  }
  return rows.results;
}

async function pluginLibrary(env, user) {
  const [plugins, viewers, pcs, requests] = await Promise.all([
    pluginRows(env, user),
    env.DB.prepare("SELECT users.id, users.username FROM pc_viewers JOIN users ON users.id = user_id WHERE owner_id = ?").bind(user.id).all(),
    env.DB.prepare("SELECT users.id, users.username FROM pc_viewers JOIN users ON users.id = owner_id JOIN pc_plugins ON pc_plugins.user_id = owner_id WHERE pc_viewers.user_id = ?").bind(user.id).all(),
    env.DB.prepare(
      `SELECT plugin_requests.id, plugin, note, state, plugin_requests.created, to_id = ?1 AS received, users.username
       FROM plugin_requests JOIN users ON users.id = CASE WHEN to_id = ?1 THEN from_id ELSE to_id END
       WHERE (to_id = ?1 AND state = 'open') OR from_id = ?1 ORDER BY plugin_requests.created DESC LIMIT 100`,
    ).bind(user.id).all(),
  ]);
  return json({ plugins, viewers: viewers.results, pcs: pcs.results, requests: requests.results });
}

// Every plugin's files for the editor: { folder, main, files: [{ path, hash }] }, `main` its SFZ or SoundFont.
async function pluginFiles(env, user) {
  const plugins = await pluginRows(env, user);
  const files = new Map(plugins.map((p) => [p.id, []]));
  const ids = [...files.keys()];
  for (let i = 0; i < ids.length; i += 90) {
    const part = ids.slice(i, i + 90);
    const rows = await env.DB.prepare(`SELECT folder_id, name, hash FROM sounds WHERE folder_id IN (${part.map(() => "?").join(",")})`).bind(...part).all();
    for (const f of rows.results) files.get(f.folder_id).push({ path: f.name.replaceAll(":", "/"), hash: f.hash });
  }
  return plugins.map((p) => ({ id: p.id, folder: p.folder, source: p.source, main: files.get(p.id).find((f) => MAIN.test(f.path))?.path, files: files.get(p.id) })).filter((p) => p.main);
}

// Keeps an instrument whose files are uploaded: `files` are { path, hash }, the SFZ (or SoundFont) at the top and its samples beside
// it or in a folder. Made for a request of a friend's, it is shared with them and the request is done.
async function createPlugin(request, env, user) {
  const { name, source, percent, files, request: asked } = await body(request);
  const part = /^[^/\\:\u0000-\u001f\u007f]{1,100}$/;
  if (!Array.isArray(files) || !files.length || files.length > PLUGIN_FILES) fail(400, "Datos no válidos");
  for (const f of files) {
    const parts = String(f?.path ?? "").split("/");
    if (!HASH.test(f?.hash ?? "") || parts.length > 2 || !parts.every((p) => part.test(p) && !p.startsWith("."))) fail(400, "Datos no válidos");
  }
  if (files.filter((f) => MAIN.test(f.path)).length !== 1) fail(400, "Datos no válidos");
  if (percent != null && !(Number.isInteger(percent) && percent >= 0 && percent <= 100)) fail(400, "Datos no válidos");
  const { missing } = await (await missingBlobs(new Request("http://x", { method: "POST", body: JSON.stringify({ hashes: files.map((f) => f.hash) }) }), env)).json();
  if (missing.length) fail(409, "Faltan sonidos por subir");
  const wish = asked ? await env.DB.prepare("SELECT * FROM plugin_requests WHERE id = ? AND to_id = ? AND state = 'open'").bind(asked, user.id).first() : null;
  if (asked && !wish) fail(404, "Ese pedido ya no está");
  // A preset saved again (a plugin mapped again) takes the place of the one it was: its folder, and who it is shared with, stay.
  const again = files.length === 1 && /\.flmpst$/i.test(files[0].path) ? await pluginPreset(env, user, source, name) : null;
  const id = again ?? newId();
  const t = now();
  const statements = again ? [
    env.DB.prepare("DELETE FROM sounds WHERE folder_id = ? AND owner_id = ?").bind(id, user.id),
    env.DB.prepare("UPDATE plugins SET percent = ? WHERE folder_id = ?").bind(percent ?? null, id),
  ] : [
    env.DB.prepare("INSERT INTO sound_folders (id, owner_id, parent_id, name, color, created, updated) VALUES (?, ?, NULL, ?, ?, ?, ?)").bind(
      id, user.id, cleanName(name), crypto.getRandomValues(new Uint8Array(1))[0] % 8, t, t,
    ),
    env.DB.prepare("INSERT INTO plugins (folder_id, source, percent, created) VALUES (?, ?, ?, ?)").bind(id, cleanName(source), percent ?? null, t),
  ];
  statements.push(
    // A sound's name holds no "/": a sample's folder goes in it with ":" (pluginFiles).
    env.DB.prepare(
      `INSERT INTO sounds (id, owner_id, folder_id, name, hash, size, created, updated)
       SELECT value ->> 'id', ?1, ?2, value ->> 'name', blobs.hash, blobs.size, ?3, ?3 FROM json_each(?4) JOIN blobs ON blobs.hash = value ->> 'hash'`,
    ).bind(user.id, id, t, JSON.stringify(files.map((f) => ({ id: newId(), name: f.path.replaceAll("/", ":"), hash: f.hash })))),
  );
  if (wish)
    statements.push(
      env.DB.prepare("INSERT INTO shares (id, item_type, item_id, user_id, can_edit, created) VALUES (?, 'sound_folder', ?, ?, 0, ?)").bind(newId(), id, wish.from_id, t),
      env.DB.prepare("UPDATE plugin_requests SET state = 'done' WHERE id = ?").bind(wish.id),
    );
  await env.DB.batch(statements);
  return json({ plugin: { id } }, 201);
}

// The folder of the user's own preset `name` of plugin `source`, or null.
async function pluginPreset(env, user, source, name) {
  const row = await env.DB.prepare(
    `SELECT sound_folders.id FROM plugins JOIN sound_folders ON sound_folders.id = folder_id
     WHERE owner_id = ?1 AND source = ?2 AND sound_folders.name = ?3
       AND EXISTS (SELECT 1 FROM sounds WHERE folder_id = sound_folders.id AND sounds.name LIKE '%.flmpst')
     ORDER BY plugins.created DESC LIMIT 1`,
  ).bind(user.id, cleanName(source), cleanName(name)).first();
  return row?.id ?? null;
}

// A preset deleted from its plugin's card in the editor.
async function deletePluginPreset(request, env, user) {
  const { source, name } = await body(request);
  const id = await pluginPreset(env, user, source, name);
  return id ? deleteSoundFolder(env, user, id) : json({ ok: true });
}

async function putPcPlugins(request, env, user) {
  const { plugins } = await body(request);
  if (!Array.isArray(plugins) || plugins.length > 5000) fail(400, "Datos no válidos");
  const list = plugins.map((p) => ({ name: String(p?.name ?? "").slice(0, 100), vendor: String(p?.vendor ?? "").slice(0, 100) })).filter((p) => p.name);
  await env.DB.prepare("INSERT INTO pc_plugins (user_id, list, updated) VALUES (?1, ?2, ?3) ON CONFLICT (user_id) DO UPDATE SET list = ?2, updated = ?3")
    .bind(user.id, JSON.stringify(list), now())
    .run();
  return json({ ok: true });
}

async function pcPlugins(env, user, ownerId) {
  const row = await env.DB.prepare(
    "SELECT list FROM pc_plugins WHERE user_id = ?1 AND (user_id = ?2 OR EXISTS (SELECT 1 FROM pc_viewers WHERE owner_id = ?1 AND user_id = ?2))",
  ).bind(ownerId, user.id).first();
  if (!row) fail(404, "No existe");
  return json({ plugins: JSON.parse(row.list) });
}

async function addPcViewer(request, env, user) {
  const { username } = await body(request);
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim()).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ese eres tú");
  await env.DB.prepare("INSERT OR IGNORE INTO pc_viewers (owner_id, user_id) VALUES (?, ?)").bind(user.id, other.id).run();
  return json({ ok: true }, 201);
}

async function removePcViewer(env, user, id) {
  await env.DB.prepare("DELETE FROM pc_viewers WHERE owner_id = ? AND user_id = ?").bind(user.id, id).run();
  return json({ ok: true });
}

async function requestPlugin(request, env, user) {
  const { to, plugin, note } = await body(request);
  const allowed = await env.DB.prepare("SELECT 1 FROM pc_viewers WHERE owner_id = ? AND user_id = ?").bind(String(to ?? ""), user.id).first();
  if (!allowed) fail(403, "Esa persona no te compartió su lista de plugins");
  const open = await env.DB.prepare("SELECT count(*) n FROM plugin_requests WHERE from_id = ? AND state = 'open'").bind(user.id).first();
  if (open.n >= 50) fail(429, "Tienes muchos pedidos sin responder");
  await env.DB.prepare("INSERT INTO plugin_requests (id, from_id, to_id, plugin, note, created) VALUES (?, ?, ?, ?, ?, ?)")
    .bind(newId(), user.id, to, cleanName(plugin), String(note ?? "").trim().slice(0, 500), now())
    .run();
  return json({ ok: true }, 201);
}

// The one who asked takes a request away; the one asked says no to it.
async function endPluginRequest(env, user, id) {
  await env.DB.batch([
    env.DB.prepare("DELETE FROM plugin_requests WHERE id = ? AND from_id = ?").bind(id, user.id),
    env.DB.prepare("UPDATE plugin_requests SET state = 'no' WHERE id = ? AND to_id = ? AND state = 'open'").bind(id, user.id),
  ]);
  return json({ ok: true });
}

async function createSoundFolder(request, env, user) {
  const { name, parent } = await body(request);
  const target = await writableSoundFolder(env, user, parent || null);
  const id = newId();
  const t = now();
  const color = crypto.getRandomValues(new Uint8Array(1))[0] % 8;
  await env.DB.prepare("INSERT INTO sound_folders (id, owner_id, parent_id, name, color, created, updated) VALUES (?, ?, ?, ?, ?, ?, ?)")
    .bind(id, target.owner, target.id, cleanName(name), color, t, t)
    .run();
  return json({ folder: { id } }, 201);
}

async function updateSoundFolder(request, env, user, id) {
  const folder = await ownSoundFolder(env, user, id);
  const changes = await body(request);
  const name = changes.name !== undefined ? cleanName(changes.name) : folder.name;
  let parent = folder.parent_id;
  if (changes.parent !== undefined) {
    parent = changes.parent || null;
    if (parent) {
      await ownSoundFolder(env, user, parent);
      let at = parent;
      for (let depth = 0; at && depth <= MAX_DEPTH; depth++) {
        if (at === id) fail(400, "Una carpeta no puede ir dentro de sí misma");
        at = (await env.DB.prepare("SELECT parent_id FROM sound_folders WHERE id = ?").bind(at).first())?.parent_id;
      }
    }
  }
  await env.DB.prepare("UPDATE sound_folders SET name = ?, parent_id = ?, updated = ? WHERE id = ?").bind(name, parent, now(), id).run();
  return json({ ok: true });
}

async function deleteSoundFolder(env, user, id) {
  await ownSoundFolder(env, user, id);
  const ids = [id];
  for (let i = 0; i < ids.length && ids.length < 5000; i++) {
    const kids = await env.DB.prepare("SELECT id FROM sound_folders WHERE parent_id = ?").bind(ids[i]).all();
    ids.push(...kids.results.map((k) => k.id));
  }
  for (const folderId of ids) {
    await env.DB.batch([
      env.DB.prepare("DELETE FROM shares WHERE item_type = 'sound' AND item_id IN (SELECT id FROM sounds WHERE folder_id = ?)").bind(folderId),
      env.DB.prepare("DELETE FROM shares WHERE item_type = 'sound_folder' AND item_id = ?").bind(folderId),
    ]);
  }
  await env.DB.prepare("DELETE FROM sound_folders WHERE id = ?").bind(id).run();
  return json({ ok: true });
}

async function createSound(request, env, user) {
  const { name, folder, hash } = await body(request);
  if (!HASH.test(hash || "")) fail(400, "Datos no válidos");
  const blob = await env.DB.prepare("SELECT size FROM blobs WHERE hash = ?").bind(hash).first();
  if (!blob) fail(409, "Falta subir el sonido");
  const target = await writableSoundFolder(env, user, folder || null);
  const id = newId();
  const t = now();
  await env.DB.prepare("INSERT INTO sounds (id, owner_id, folder_id, name, hash, size, created, updated) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
    .bind(id, target.owner, target.id, cleanName(name, 200), hash, blob.size, t, t)
    .run();
  return json({ sound: { id } }, 201);
}

async function ownSound(env, user, id) {
  const sound = await env.DB.prepare("SELECT * FROM sounds WHERE id = ? AND owner_id = ?").bind(id, user.id).first();
  if (!sound) fail(404, "Sonido no encontrado");
  return sound;
}

async function updateSound(request, env, user, id) {
  const sound = await ownSound(env, user, id);
  const changes = await body(request);
  const name = changes.name !== undefined ? cleanName(changes.name, 200) : sound.name;
  let folder = sound.folder_id;
  if (changes.folder !== undefined) {
    folder = changes.folder || null;
    if (folder) await ownSoundFolder(env, user, folder);
  }
  await env.DB.prepare("UPDATE sounds SET name = ?, folder_id = ?, updated = ? WHERE id = ?").bind(name, folder, now(), id).run();
  return json({ ok: true });
}

async function deleteSound(env, user, id) {
  await ownSound(env, user, id);
  await env.DB.batch([
    env.DB.prepare("DELETE FROM shares WHERE item_type = 'sound' AND item_id = ?").bind(id),
    env.DB.prepare("DELETE FROM sounds WHERE id = ?").bind(id),
  ]);
  return json({ ok: true });
}

// The cloud library's API (Cloudflare Pages Functions, D1 bound as `DB`). Accounts are a user name and a password;
// a session is an HttpOnly cookie. Everything is private to its owner; `shares` opens one song or one folder (with
// everything inside it) to one other user, to read or to edit.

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
  if (!user) fail(401, "Inicia sesión");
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

// What `user` may do with a folder: "own", "edit", "read", or null. A share of a folder covers all inside it.
async function folderAccess(env, user, folderId) {
  let id = folderId;
  let best = null;
  for (let depth = 0; id && depth <= MAX_DEPTH; depth++) {
    const folder = await env.DB.prepare("SELECT id, owner_id, parent_id FROM folders WHERE id = ?").bind(id).first();
    if (!folder) return best;
    if (folder.owner_id === user.id) return "own";
    const share = await env.DB.prepare("SELECT can_edit FROM shares WHERE item_type = 'folder' AND item_id = ? AND user_id = ?")
      .bind(folder.id, user.id)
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
  return { ...song, access };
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

async function putSongFile(request, env, user, id) {
  const song = await editableSong(env, user, id);
  const bytes = new Uint8Array(await request.arrayBuffer());
  if (bytes.length > MAX_SONG) fail(413, "La canción es demasiado grande");
  const header = request.headers.get("x-file-name");
  const fileName = header ? decodeURIComponent(header) : `${song.name}.${song.ext}`;
  const ext = songExt(fileName, song.ext);
  const name = header ? cleanName(stem(fileName)) : song.name;
  const statements = [env.DB.prepare("DELETE FROM song_chunks WHERE song_id = ?").bind(id)];
  for (let i = 0, idx = 0; i < bytes.length; i += CHUNK, idx++) {
    statements.push(
      env.DB.prepare("INSERT INTO song_chunks (song_id, idx, data) VALUES (?, ?, ?)").bind(id, idx, bytes.subarray(i, i + CHUNK)),
    );
  }
  statements.push(
    env.DB.prepare("UPDATE songs SET name = ?, ext = ?, size = ?, updated = ? WHERE id = ?").bind(name, ext, bytes.length, now(), id),
  );
  await env.DB.batch(statements);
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
  ]);
  return json({ song: await readableSong(env, user, copy) }, 201);
}

// ---- Sharing ----

async function ownItem(env, user, type, id) {
  if (type === "folder") return ownFolder(env, user, id);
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

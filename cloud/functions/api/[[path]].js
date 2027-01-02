// The cloud library's API (Cloudflare Pages Functions, D1 bound as `DB`). Accounts are a user name and a password;
// a session is an HttpOnly cookie. Everything is private to its owner; `shares` opens one song or one folder (with
// everything inside it) to one other user, to read or to edit.

import * as google from "../_google.js";
import * as inDrive from "../_songs.js";
import * as bin from "../_trash.js";
import * as projects from "../_projects.js";
import { fromHex, MARKED, markedHash, markOf, PIECE, songFile, toHex } from "../_bytes.js";

const SESSION_DAYS = 60;
const CHUNK = 1_000_000; // bytes per part of a sound, under D1's 2 MB per row
const MAX_SONG = 64 * 1024 * 1024;
const MAX_DEPTH = 32; // folders inside folders
const SONG_EXTS = ["flm", "flp", "mid", "zip"];

export async function onRequest(ctx) {
  const { request, env, params } = ctx;
  const path = params.path || [];
  // What the answer does not wait for.
  const later = (work) => ctx.waitUntil(work.catch((err) => console.error(err)));
  try {
    if (path[0] === "away") return await away(request, env, path);
    const user = await currentUser(env, request).catch((err) => {
      if (path[0] === "google" && ["connect", "callback"].includes(path[1]) && isAway(err)) return null;
      throw err;
    });
    const res = await route(request, env, path, user, later);
    return user ? await withPass(request, env, path, user, res) : res;
  } catch (err) {
    if (err instanceof HttpError) return json({ error: err.message }, err.status);
    console.error(err);
    if (isAway(err)) return json({ error: AWAY, away: true }, 503);
    return json({ error: "Error del servidor" }, 500);
  }
}

// The database does not answer: past its free reads of the day, or down. A query of ours that is wrong is not that.
const isAway = (err) => /\bD1_|D1 DB|D1's/.test(String(err?.message)) && !/no such|syntax error|constraint|SQLITE_(ERROR|CONSTRAINT|MISMATCH)/i.test(err.message);
const AWAY = "La nube de YC Studio no responde o llegó a su límite de hoy";

// Whoever keeps songs in their Drive carries the way to it, for when the database is away (`away`).
async function withPass(request, env, path, user, res) {
  if (request.method !== "GET" || !["me", "library"].includes(path[0]) || !google.configured(env) || google.passIsFresh(request)) return res;
  const pass = await google.passOf(env, user).catch(() => "");
  if (pass) res.headers.append("set-cookie", google.passCookie(pass));
  return res;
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

// "Synth/Lead": a category in another.
const cleanCategory = (category) => String(category).split(/[/\\]/).filter((part) => part.trim()).map((part) => cleanName(part)).join("/").slice(0, 300);

async function route(request, env, path, user, later) {
  const [head, id, sub] = path;
  const method = request.method;
  if (head === "signup" && method === "POST") return signup(request, env);
  if (head === "login" && method === "POST") return login(request, env);
  if (head === "logout" && method === "POST") return logout(request, env);
  if (head === "me" && method === "GET") return json({ user: user && { id: user.id, username: user.username, photo: await projects.photo(env, user.id).catch(() => null) } });
  // The background Worker goes on with an import by its token, without a session.
  if (head === "drive-imports" && id && sub === "step" && method === "POST") return driveStep(request, env, user, id);
  // Google sends the browser back here, which needs a page and not an error's JSON.
  if (head === "google" && id === "callback" && method === "GET") return googleCallback(request, env, user);
  if (head === "google" && id === "connect" && method === "GET") return googleConnect(request, env);
  if (!user) fail(401, "Inicia sesión");
  if (head === "google") {
    if (!id && method === "GET") return googleStatus(env, user);
    if (!id && method === "PATCH") return switchGoogle(request, env, user);
    if (id === "move" && method === "POST") return moveToDrive(env, user);
  }
  if (head === "drive-imports") {
    if (!id && method === "GET") return driveImports(env, user);
    if (!id && method === "POST") return createDriveImport(request, env, user);
    if (id && !sub && method === "PATCH") return resumeDriveImport(env, user, id);
    if (id && !sub && method === "DELETE") return deleteDriveImport(env, user, id);
  }
  if (head === "drive-songs" && !id && method === "POST") return driveSongs(request, env, user);
  if (head === "library" && method === "GET") {
    later(bin.outOfTime(env, user.id).catch(() => {})); // a database without the bin yet
    return library(request, env, user);
  }
  if (head === "pick" && method === "GET") return songsToPick(env, user);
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
    if (id && sub === "file" && method === "PUT") return putSongFile(request, env, user, id, later);
    if (id && sub === "duplicate" && method === "POST") return duplicateSong(env, user, id);
    if (id && ["versions", "link", "cover", "room", "people"].includes(sub)) return project(request, env, user, path, later);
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
  if (head === "songs" && id && sub === "sounds" && method === "PUT") return putSongSounds(request, env, user, id, later);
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
    if (id === "whole" && method === "DELETE") return deletePlugin(request, env, user);
    if (id === "stars" && !sub && method === "PUT") return setPluginStar(request, env, user);
    if (id === "skipped" && !sub && method === "GET") return skippedPresets(request, env, user);
    if (id === "skipped" && !sub && method === "POST") return addSkipped(request, env, user);
    if (id === "skipped" && !sub && method === "PUT") return wantSkipped(request, env, user);
    if (id === "state" && !sub && method === "PUT") return sameRecording(request, env, user);
    if (id === "pc" && !sub && method === "PUT") return putPcPlugins(request, env, user);
    if (id === "pc" && sub && method === "GET") return pcPlugins(env, user, sub);
    if (id === "shares" && !sub && method === "GET") return pluginShares(request, env, user);
    if (id === "shares" && !sub && method === "POST") return sharePlugin(request, env, user);
    if (id === "shares" && !sub && method === "DELETE") return unsharePlugin(request, env, user);
    if (id === "viewers" && !sub && method === "POST") return addPcViewer(request, env, user);
    if (id === "viewers" && sub && method === "DELETE") return removePcViewer(env, user, sub);
    if (id === "requests" && !sub && method === "POST") return requestPlugin(request, env, user);
    if (id === "requests" && sub && method === "DELETE") return endPluginRequest(env, user, sub);
    if (id && sub === "files" && method === "GET") return onePluginFiles(env, user, id);
  }
  if (head === "sound-folders") {
    if (!id && method === "POST") return createSoundFolder(request, env, user);
    if (id && method === "PATCH") return updateSoundFolder(request, env, user, id);
    if (id && method === "DELETE") return deleteSoundFolder(env, user, id);
  }
  if (head === "voice") {
    if (!id && method === "GET") return voicePresets(env, user);
    if (!id && method === "POST") return keepVoice(request, env, user);
    if (id && !sub && method === "PATCH") return renameVoice(request, env, user, id);
    if (id && !sub && method === "DELETE") return deleteVoice(env, user, id);
    if (id && sub === "share" && method === "POST") return shareVoice(request, env, user, id);
  }
  if (head === "beats") {
    if (!id && method === "GET") return beatLibrary(env, user);
    if (id === "pages" && sub && method === "PUT") return putBeatPage(request, env, user, sub);
    if (id === "pages" && sub && method === "DELETE") return deleteBeatPage(env, user, sub);
    if (id === "shares" && method === "POST") return shareBeatPage(request, env, user);
    if (id === "shares" && method === "DELETE") return unshareBeatPage(request, env, user);
    if (id === "copies" && sub && method === "PUT") return putBeatCopy(request, env, user, sub);
    if (id === "copies" && sub && method === "DELETE") return deleteBeatCopy(env, user, sub);
    if (id === "learn" && method === "PUT") return setBeatLearn(request, env, user);
    if (id === "stars" && !sub && method === "PUT") return setBeatStars(request, env, user);
    if (id === "found" && method === "POST") return foundSounds(request, env, user);
    if (id === "used" && method === "POST") return beatUsed(request, env, user);
    if (id && !sub && method === "PUT") return putBeat(request, env, user, id);
    if (id && sub === "remove" && method === "POST") return removeBeat(request, env, user, id, true);
    if (id && sub === "restore" && method === "POST") return removeBeat(request, env, user, id, false);
    if (id && sub === "share" && method === "POST") return shareBeat(request, env, user, id);
    if (id && sub === "name" && method === "PUT") return renameBeat(request, env, user, id);
    if (id && sub === "history" && method === "GET") return beatHistory(env, user, id);
  }
  if (head === "unheard" && method === "GET") return json({ songs: await projects.unheard(env, user.id, new URL(request.url).searchParams.get("mac") | 0) });
  if (head === "join" && id && method === "POST") return json({ song: (await projects.join(env, user.id, id)) ?? fail(404, "Ese enlace ya no sirve. Pide uno nuevo.") });
  if (head === "pictures") {
    if (!id && method === "POST") return json({ id: (await projects.putPicture(env, user.id, new Uint8Array(await request.arrayBuffer()))) ?? fail(400, "Esa imagen no se puede usar") }, 201);
    if (id && method === "GET") return (await projects.picture(env, id)) ?? fail(404, "No existe");
  }
  if (head === "photo" && method === "PUT") return json({ ok: (await projects.setPhoto(env, user.id, (await body(request)).picture)) || fail(404, "No existe esa imagen") });
  if (head === "trash") {
    if (!id && method === "GET") return json({ items: await bin.inBin(env, user.id) });
    if (id && method === "POST") return json((await bin.bringBack(env, user.id, id)) ?? fail(404, "Eso ya no está en la Papelera"));
    if (method === "DELETE") return json(await bin.empty(env, user.id, id));
  }
  if (head === "requests") {
    if (!id && method === "GET") return listRequests(env, user);
    if (id && method === "POST") return acceptRequest(env, user, id, later);
    if (id && method === "DELETE") return dropRequest(env, user, id);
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
  const res = json({ user: { id: user.id, username: user.username } }, 200, { "set-cookie": cookie });
  // Another user's, on a browser that two use.
  res.headers.append("set-cookie", google.passCookie(""));
  return res;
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
  const res = json({ ok: true }, 200, { "set-cookie": "yc_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0" });
  res.headers.append("set-cookie", google.passCookie(""));
  return res;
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
  return env.DB.prepare(`SELECT ${SONG_COLUMNS}, ${projects.INFO} FROM songs JOIN users ON users.id = songs.owner_id ${projects.JOIN_INFO} WHERE songs.id = ?`)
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

// The songs something can be put in: the user's own and those shared with them to edit, the last changed first.
async function songsToPick(env, user) {
  const { results } = await env.DB.prepare(
    `SELECT songs.id, songs.name, songs.updated, folders.name AS folder, NULL AS owner FROM songs LEFT JOIN folders ON folders.id = songs.folder_id WHERE songs.owner_id = ?1
     UNION ALL
     SELECT songs.id, songs.name, songs.updated, NULL, users.username FROM shares JOIN songs ON songs.id = shares.item_id JOIN users ON users.id = songs.owner_id
     WHERE shares.item_type = 'song' AND shares.user_id = ?1 AND shares.can_edit = 1 ORDER BY 3 DESC LIMIT 500`,
  ).bind(user.id).all();
  return json({ songs: results });
}

async function library(request, env, user) {
  const url = new URL(request.url);
  const folderId = url.searchParams.get("folder") || null;
  if (folderId === "shared") return sharedWithMe(env, user);
  const all = !folderId && url.searchParams.has("all"); // every song of the user's, whatever its folder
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
       (SELECT json_group_array(json_object('name', name, 'color', color, 'cover', cover)) FROM
         (SELECT name, color, cover FROM songs ${projects.JOIN_INFO} WHERE songs.folder_id = folders.id ORDER BY songs.updated DESC LIMIT 4)) AS covers,
       (SELECT COUNT(*) FROM shares WHERE item_type = 'folder' AND item_id = folders.id) AS shared
     FROM folders JOIN users ON users.id = folders.owner_id
     WHERE ${folderId ? "folders.parent_id = ?1" : "folders.parent_id IS NULL AND folders.owner_id = ?1"}`,
  )
    .bind(folderId || user.id)
    .all();
  const songs = await env.DB.prepare(
    `SELECT ${SONG_COLUMNS}, ${projects.INFO}, (SELECT COUNT(*) FROM shares WHERE item_type = 'song' AND item_id = songs.id) AS shared
     FROM songs JOIN users ON users.id = songs.owner_id ${projects.JOIN_INFO}
     WHERE ${folderId ? "songs.folder_id = ?1" : all ? "songs.owner_id = ?1" : "songs.folder_id IS NULL AND songs.owner_id = ?1"}`,
  )
    .bind(folderId || user.id)
    .all();
  return json({ folder: folderId, access, path, folders: all ? [] : folders.results, songs: songs.results });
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
    `SELECT ${SONG_COLUMNS}, ${projects.INFO}, shares.can_edit, 1 AS shared
     FROM shares JOIN songs ON songs.id = shares.item_id JOIN users ON users.id = songs.owner_id ${projects.JOIN_INFO}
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
  const folder = await ownFolder(env, user, id);
  await bin.throwAway(env, user.id, "folder", [id], folder.name);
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
  await projects.newSong(env, id, owner).run();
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
  await bin.throwAway(env, user.id, "song", [id], song.name);
  return json({ ok: true });
}

async function getSongFile(env, user, id) {
  const song = await readableSong(env, user, id);
  const bytes = await songFile(env, id);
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
// A song this big has one per 10 minutes, and they go to its owner's Drive (`lighten`): 30 of 3 MB are a fifth of the database.
const BIG = 200_000;
const BIG_EVERY = 10 * 60 * 1000;

async function putSongFile(request, env, user, id, later) {
  const song = await editableSong(env, user, id);
  const bytes = new Uint8Array(await request.arrayBuffer());
  if (!bytes.length) fail(400, "Archivo vacío");
  if (bytes.length > MAX_SONG) fail(413, "La canción es demasiado grande");
  const header = request.headers.get("x-file-name");
  const fileName = header ? decodeURIComponent(header) : `${song.name}.${song.ext}`;
  const ext = sniffExt(bytes, songExt(fileName, song.ext));
  const name = header ? cleanName(stem(fileName)) : song.name;
  const live = request.headers.get("x-live");
  if (await projects.isOld(env, id, live)) return json({ song });
  const t = now();
  // The last copy kept, for one every BACKUP_EVERY.
  const last = await env.DB.prepare("SELECT max(created) t FROM song_backups WHERE song_id = ?").bind(id).first();
  const backs = !(last?.t > t - (song.size > BIG ? BIG_EVERY : BACKUP_EVERY));
  const gone = backs ? await oldCopies(env, id) : [];
  await env.DB.batch([...fileStatements(env, { ...song, name }, bytes, ext, t, backs), projects.changed(env, id, user.username, live, t)]);
  later(inDrive.mirror(env, id, { bytes, t }).finally(async () => {
    if (backs) await lighten(env, song.owner_id, id);
    for (const hash of gone) await dropBlob(env, hash);
    if (bytes.length > BIG) await lightenBlobs(env, song.owner_id, 1);
  }));
  return json({ song: await readableSong(env, user, id) });
}

// The blobs of the song's copies that leave when one more is kept.
async function oldCopies(env, id) {
  const { results } = await env.DB.prepare(
    `SELECT hex(data) AS data FROM song_backups WHERE song_id = ?1 AND idx = 0 AND ${MARKED}
       AND created NOT IN (SELECT created FROM song_backups WHERE song_id = ?1 AND idx = 0 ORDER BY created DESC LIMIT ?2)`,
  ).bind(id, BACKUPS_KEPT - 1).all();
  return results.map((r) => markedHash(fromHex(r.data)));
}

// Takes a blob out, with its files in the Drive, when nothing uses it.
async function dropBlob(env, hash) {
  const { results } = await env.DB.prepare("SELECT user_id, file_id FROM drive_chunks WHERE hash = ?").bind(hash).all();
  await env.DB.prepare(`DELETE FROM blobs WHERE hash = ?1 AND ${UNUSED}`).bind(hash).run();
  if (await env.DB.prepare("SELECT 1 FROM blobs WHERE hash = ?").bind(hash).first()) return;
  for (const { user_id, file_id } of results) {
    const row = await google.account(env, user_id);
    if (row) await google.deletePart(env, row, file_id).catch(() => false);
  }
}

// Makes blobs of the copies of the user's big songs (of the song `only`) that the database has whole; their parts then go
// to the Drive one by one (`lightenBlobs`). The database does it alone: no byte of them comes through here.
async function lighten(env, owner, only = null) {
  if (!(await storesInDrive(env, owner))) return;
  const { results } = await env.DB.prepare(
    `SELECT b.song_id, b.created, b.size FROM song_backups b JOIN songs ON songs.id = b.song_id
     WHERE songs.owner_id = ?1 AND (?2 IS NULL OR b.song_id = ?2) AND b.idx = 0 AND b.size > ${BIG} AND NOT ${MARKED} ORDER BY b.created DESC LIMIT 2`,
  ).bind(owner, only).all();
  for (const { song_id, created, size } of results) {
    const hash = await nameHash(`copy:${song_id}:${created}`);
    const at = [song_id, created];
    await env.DB.batch([
      env.DB.prepare("INSERT OR IGNORE INTO blobs (hash, size, created) VALUES (?, ?, ?)").bind(hash, size, now()),
      env.DB.prepare(joined("song_backups", "song_id = ?2 AND created = ?3")).bind(hash, ...at),
      env.DB.prepare(`UPDATE song_backups SET data = unhex(?1) WHERE song_id = ?2 AND created = ?3 AND idx = 0 AND ${WHOLE}`).bind(markOf(hash), ...at, hash, size),
      env.DB.prepare(`DELETE FROM song_backups WHERE song_id = ?2 AND created = ?3 AND idx > 0 AND ${WHOLE}`).bind(null, ...at, hash, size),
    ]);
  }
}
// The name of a blob that the database made by itself, so that nobody has hashed its bytes.
const nameHash = async (text) => bytesToHex(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text))));
// A song's rows (of PIECE bytes) as the parts of the blob ?1 (of CHUNK, two rows each).
const joined = (table, where) =>
  `INSERT OR IGNORE INTO blob_chunks (hash, idx, data) SELECT ?1, a.idx / 2, CASE WHEN b.data IS NULL THEN a.data ELSE CAST(a.data || b.data AS BLOB) END
   FROM (SELECT idx, data FROM ${table} WHERE ${where}) a LEFT JOIN (SELECT idx, data FROM ${table} WHERE ${where}) b ON b.idx = a.idx + 1 WHERE a.idx % 2 = 0`;
// The blob ?4 has its ?5 bytes in the database.
const WHOLE = "(SELECT sum(length(data)) FROM blob_chunks WHERE hash = ?4) = ?5";

// Moves the parts of the user's sounds, versions, copies and beats that the database has: up to `most` of them. Returns
// how many are left, null when it could not.
async function lightenBlobs(env, owner, most = 2) {
  const drive = await storesInDrive(env, owner);
  // A job of theirs, or of an import, is at it.
  if (!drive || (await env.DB.prepare("SELECT 1 FROM drive_imports WHERE owner_id = ? AND state = 'running'").bind(owner).first())) return 0;
  const { results } = await env.DB.prepare(`SELECT hash, idx FROM blob_chunks WHERE ${MINE} ORDER BY hash, idx`).bind(owner).all();
  for (const { hash, idx } of results.slice(0, most)) if (!(await movePart(env, drive, hash, idx))) return null;
  return Math.max(0, results.length - most);
}

// A part of a blob from the database to the Drive; it leaves only once Google holds the same bytes.
async function movePart(env, drive, hash, idx) {
  const kept = await env.DB.prepare("SELECT hex(data) AS data FROM blob_chunks WHERE hash = ? AND idx = ?").bind(hash, idx).first();
  if (!kept) return true;
  const stored = await storePart(env, drive, hash, idx, fromHex(kept.data), false);
  if (!stored) return false;
  await env.DB.batch([stored, env.DB.prepare("DELETE FROM blob_chunks WHERE hash = ? AND idx = ?").bind(hash, idx)]);
  return true;
}

// The statements that make `bytes` the song's file, as of `t`; `keep`: with a copy of the one it replaces.
function fileStatements(env, { id, name, ext: was, size }, bytes, ext, t, keep) {
  const statements = [];
  // Keeps the file being replaced, so a bad save (a song that failed to open, then autosaved) can be undone.
  if (size && keep) {
    statements.push(
      env.DB.prepare("INSERT INTO song_backups (song_id, created, idx, ext, size, data) SELECT song_id, ?, idx, ?, ?, data FROM song_chunks WHERE song_id = ?").bind(t, was, size, id),
      env.DB.prepare(
        "DELETE FROM song_backups WHERE song_id = ? AND created NOT IN (SELECT DISTINCT created FROM song_backups WHERE song_id = ? ORDER BY created DESC LIMIT ?)",
      ).bind(id, id, BACKUPS_KEPT),
    );
  }
  statements.push(env.DB.prepare("DELETE FROM song_chunks WHERE song_id = ?").bind(id));
  for (let i = 0, idx = 0; i < bytes.length; i += PIECE, idx++) {
    statements.push(
      env.DB.prepare("INSERT INTO song_chunks (song_id, idx, data) VALUES (?, ?, unhex(?))").bind(id, idx, toHex(bytes.subarray(i, i + PIECE))),
    );
  }
  statements.push(
    env.DB.prepare("UPDATE songs SET name = ?, ext = ?, size = ?, updated = ? WHERE id = ?").bind(name, ext, bytes.length, t, id),
  );
  return statements;
}

// ---- Songs in the owner's Drive too (_songs.js) ----

// Brings what was saved in the Drive with the database away, and copies there what it lacks: `?song=` only the first,
// for that song. Asked for when the library or a song opens, again while there are any `left`.
async function driveSongs(request, env, user) {
  if (!google.configured(env)) return json({ brought: [], left: 0 });
  const only = new URL(request.url).searchParams.get("song");
  if (only && !/^[A-Za-z0-9-]{1,60}$/.test(only)) fail(400, "Datos no válidos");
  const brought = await inDrive.bringIn(env, user, only, {
    keep: (song, bytes, t) => fileStatements(env, song, bytes, sniffExt(bytes, song.ext), t, true),
    can: async (song) => ["own", "edit"].includes(await songAccess(env, user, song)),
    version: (song, bytes, more) => projects.keepVersion(env, { ...song, ext: sniffExt(bytes, song.ext) }, bytes, versionFiles(env, song.owner_id), { by: user.username, ...more }),
  });
  if (only) return json({ brought, left: 0 });
  // Then what weighs most in the database: a step each time it is asked for. What does not go now goes another day.
  const left = (await inDrive.catchUp(env, user)) || (await lighten(env, user.id)) || ((await lightenBlobs(env, user.id)) ?? 0);
  return json({ brought, left, drive: (await google.account(env, user.id))?.state ?? null });
}

// The same with the database away: only the Drive, by the pass that the browser keeps. No session is looked at.
async function away(request, env, [, kind, id, sub]) {
  const pass = google.configured(env) && (await google.readPass(env, request));
  if (!pass) fail(428, "Entra con tu Google Drive");
  const { method } = request;
  const query = Object.fromEntries(new URL(request.url).searchParams);
  try {
    if (kind === "me" && method === "GET") return json({ user: { id: pass.user, username: pass.name } });
    if (kind === "songs" && !id && method === "GET") return json(await inDrive.awaySongs(env, pass));
    if (kind === "songs" && id && method === "GET") return json({ song: await inDrive.awaySong(env, pass, id) });
    if (kind === "files" && id && method === "GET") return new Response(await inDrive.awayFile(env, pass, id), { headers: { "content-type": "application/octet-stream", "cache-control": "no-store" } });
    if (kind === "parts" && id && sub && method === "PUT") return json(await inDrive.awayPart(env, pass, id, Number(sub), new Uint8Array(await request.arrayBuffer())), 201);
    if (kind === "songs" && id && method === "PUT") {
      // The project, after the list of its sounds and that one's length.
      const all = new Uint8Array(await request.arrayBuffer());
      const at = Number(query.list);
      if (!(at > 0 && at < all.length) || all.length > MAX_SONG) fail(400, "Datos no válidos");
      const sounds = JSON.parse(new TextDecoder().decode(all.subarray(0, at)));
      const bytes = all.subarray(at);
      return json(await inDrive.awaySave(env, pass, id, { ...query, sounds, name: cleanName(stem(query.name)), ext: sniffExt(bytes, "flm") }, bytes));
    }
  } catch (err) {
    if (err instanceof HttpError) throw err;
    if (err.status) fail(err.status, err.message);
    throw err;
  }
  fail(404, "No existe");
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
  const copy = await projects.oneVersion(env, song, `copy-${Number(created)}`, versionFiles(env, song.owner_id));
  if (!copy) fail(404, "No existe esa copia");
  await env.DB.batch(fileStatements(env, song, copy.bytes, copy.ext, now(), true));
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
    env.DB.prepare("INSERT INTO song_info (song_id, cover) SELECT ?, cover FROM song_info WHERE song_id = ?").bind(copy, id),
  ]);
  return json({ song: await readableSong(env, user, copy) }, 201);
}

// ---- Projects: versions, cover, link, people (_projects.js) ----

// Where a song's versions go: its owner's Drive, or the database, as their sounds.
const versionFiles = (env, owner) => ({
  async store(bytes) {
    const hash = bytesToHex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
    if (await env.DB.prepare("SELECT 1 FROM blobs WHERE hash = ? AND ready = 1").bind(hash).first()) return hash;
    const drive = await storesInDrive(env, owner);
    const statements = [env.DB.prepare("INSERT OR REPLACE INTO blobs (hash, size, created) VALUES (?, ?, ?)").bind(hash, bytes.length, now())];
    for (let i = 0, idx = 0; i < bytes.length; i += CHUNK, idx++) statements.push(await storePart(env, drive, hash, idx, bytes.subarray(i, i + CHUNK)));
    await env.DB.batch(statements);
    return hash;
  },
  // The song's file as it is in the database, `mark` being which one; its parts go to the Drive later (`lightenBlobs`).
  async ofSong({ id }, mark) {
    const hash = await nameHash(`song:${id}:${mark}`);
    await env.DB.batch([
      env.DB.prepare("INSERT OR IGNORE INTO blobs (hash, size, created) SELECT ?, size, ? FROM songs WHERE id = ?").bind(hash, now(), id),
      env.DB.prepare(joined("song_chunks", "song_id = ?2")).bind(hash, id),
    ]);
    return hash;
  },
  read: async (hash) => new Uint8Array(await (await getBlob(env, hash)).arrayBuffer()),
});

async function project(request, env, user, [, id, sub, which, act], later) {
  const { method } = request;
  const reads = method === "GET" && sub !== "room" && sub !== "link";
  const song = await (reads ? readableSong : editableSong)(env, user, id);
  const files = versionFiles(env, song.owner_id);
  const keep = async (first = false) => projects.keepVersion(env, song, null, files, { by: user.username, first });
  const version = async () => (await projects.oneVersion(env, song, which, files)) ?? fail(404, "Esa versión ya no está");
  if (sub === "people" && method === "GET") return json({ people: await projects.people(env, song) });
  if (sub === "room" && method === "GET") return json({ room: await projects.room(env, id) });
  if (sub === "cover" && method === "PUT") {
    if (!(await projects.setCover(env, user.id, id, (await body(request)).picture))) fail(404, "No existe esa imagen");
    return json({ ok: true });
  }
  if (sub === "link") {
    if (song.access !== "own") fail(403, "Solo quien creó la canción puede compartir el enlace");
    if (method === "GET") return json(await projects.link(env, id));
    if (method === "PUT") return json(await projects.setLink(env, id, await body(request)));
  }
  if (sub !== "versions") fail(404, "No existe");
  if (!which && method === "GET") return json({ song, ...(await projects.versions(env, id)), people: await projects.people(env, song) });
  // Leaving the studio, or keeping what there was when it was closed without that.
  if (!which && method === "POST") return json({ id: await keep((await body(request).catch(() => ({}))).first === true) }, 201);
  if (which && !act && method === "GET") {
    const { bytes, ...v } = await version();
    return json({ version: { id: which, created: v.created, name: v.name, ext: v.ext, audio: v.audio ?? null, sounds: v.sounds } });
  }
  if (act === "file" && method === "GET") return new Response((await version()).bytes, { headers: { "content-type": "application/octet-stream", "cache-control": "no-store" } });
  if (act === "audio" && method === "PUT") {
    const { hash, mac } = await body(request);
    const old = await projects.setAudio(env, id, which, String(hash ?? ""), mac === 2 ? 2 : mac ? 1 : 0);
    if (old) later(dropBlob(env, old));
    return json({ ok: true });
  }
  if (which && !act && method === "PATCH") {
    const { name } = await body(request);
    await projects.nameVersion(env, id, which, String(name ?? "").trim() ? cleanName(name, 60) : null);
    return json({ ok: true });
  }
  if (which && !act && method === "DELETE") return await projects.dropVersion(env, id, which), json({ ok: true });
  // Back to it: what there is now is a version first.
  if (act === "restore" && method === "POST") {
    const v = await version();
    await keep();
    const t = now();
    await env.DB.batch([
      ...fileStatements(env, song, v.bytes, v.ext, t, false),
      ...projects.withSounds(env, id, v.sounds),
      projects.changed(env, id, user.username, null, t),
    ]);
    // It stands at the top of the history too, as the one there is now.
    await projects.keepVersion(env, { ...song, ext: v.ext, sounds: v.sounds }, v.bytes, files, { name: v.name, by: user.username, audio: v.audio, file: v.file });
    later(inDrive.mirror(env, id, { bytes: v.bytes, t }));
    return json({ ok: true });
  }
  if (act === "open" && method === "POST") {
    const v = await version();
    const copy = newId();
    const t = now();
    await env.DB.batch([
      env.DB.prepare("INSERT INTO songs (id, owner_id, folder_id, name, ext, size, color, created, updated) VALUES (?, ?, ?, ?, ?, 0, ?, ?, ?)").bind(
        copy, user.id, song.owner_id === user.id ? song.folder_id : null, `${song.name} (copia)`.slice(0, 100), v.ext, (song.color + 1) % 8, t, t,
      ),
      ...fileStatements(env, { id: copy, name: `${song.name} (copia)`.slice(0, 100), ext: v.ext, size: 0 }, v.bytes, v.ext, t, false),
      ...projects.withSounds(env, copy, v.sounds),
      env.DB.prepare("INSERT INTO song_info (song_id, cover) SELECT ?, cover FROM song_info WHERE song_id = ?").bind(copy, id),
    ]);
    return json({ song: await readableSong(env, user, copy) }, 201);
  }
  fail(404, "No existe");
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
  const waiting = await env.DB.prepare(
    "SELECT share_requests.id, users.username, can AS can_edit, 1 AS waiting FROM share_requests JOIN users ON users.id = to_id WHERE from_id = ? AND item_type = ? AND item_id = ?",
  )
    .bind(user.id, type, id)
    .all();
  return json({ shares: [...rows.results, ...waiting.results] });
}

async function createShare(request, env, user) {
  const { type, id, username, canEdit } = await body(request);
  await ownItem(env, user, type, id);
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim()).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ya es tuyo");
  const can = canEdit ? 1 : 0;
  // Already accepted: only what they may do changes.
  const changed = await env.DB.prepare("UPDATE shares SET can_edit = ? WHERE item_type = ? AND item_id = ? AND user_id = ? RETURNING id").bind(can, type, id, other.id).first();
  if (!changed) await requestShare(env, user, other.id, type, id, can);
  return json({ ok: true, waiting: !changed }, 201);
}

async function deleteShare(env, user, id) {
  const share = await env.DB.prepare("SELECT * FROM shares WHERE id = ?").bind(id).first();
  if (!share) return dropRequest(env, user, id);
  // The owner takes a share back; the one it was shared with can leave it.
  if (share.user_id !== user.id) await ownItem(env, user, share.item_type, share.item_id);
  await env.DB.prepare("DELETE FROM shares WHERE id = ?").bind(id).run();
  if (share.item_type === "song") await projects.newRoom(env, share.item_id);
  return json({ ok: true });
}

// ---- Requests: what others want to share, until its user says yes ----

async function requestShare(env, user, to, type, item, can) {
  await env.DB.prepare(
    `INSERT INTO share_requests (id, from_id, to_id, item_type, item_id, can, created) VALUES (?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT (from_id, to_id, item_type, item_id) DO UPDATE SET can = excluded.can`,
  )
    .bind(newId(), user.id, to, type, item, can, now())
    .run();
}

const SHARED_TABLES = { song: "songs", folder: "folders", sound: "sounds", sound_folder: "sound_folders" };

// The name of what a request is about, null once its owner no longer has it.
async function requestedName(env, r) {
  if (r.item_type === "beat_page") {
    const page = await env.DB.prepare("SELECT data FROM beat_pages WHERE owner_id = ? AND id = ?").bind(r.from_id, r.item_id).first();
    return page ? JSON.parse(page.data).name : r.item_id === "beats" ? "Beats" : null;
  }
  if (r.item_type === "beat") return (await sharedBeat(env, r.from_id, r.item_id))?.name ?? null;
  if (r.item_type === "voice") return (await voiceOf(env, r.from_id, r.item_id))?.name ?? null;
  if (r.item_type === "plugin") {
    const { sources, categories } = JSON.parse(r.item_id);
    const { results } = await env.DB.prepare(`SELECT DISTINCT p.source FROM sound_folders f JOIN plugins p ON p.folder_id = f.id WHERE f.owner_id = ?1 AND p.source IN (SELECT value FROM json_each(?2))
      AND (?3 = '[]' OR ${TOP_CATEGORY} IN (SELECT value FROM json_each(?3)))`).bind(r.from_id, JSON.stringify(sources), JSON.stringify(categories)).all();
    return results.length ? [sources[0], categories.join(", ")].filter(Boolean).join(": ") : null;
  }
  const row = await env.DB.prepare(`SELECT name FROM ${SHARED_TABLES[r.item_type]} WHERE id = ? AND owner_id = ?`).bind(r.item_id, r.from_id).first();
  return row?.name ?? null;
}

async function listRequests(env, user) {
  const { results } = await env.DB.prepare(
    `SELECT share_requests.*, users.username, plugins.folder_id IS NOT NULL AS plugin FROM share_requests JOIN users ON users.id = from_id
     LEFT JOIN plugins ON item_type = 'sound_folder' AND plugins.folder_id = item_id WHERE to_id = ? ORDER BY share_requests.created DESC LIMIT 100`,
  )
    .bind(user.id)
    .all();
  const named = await Promise.all(results.map(async (r) => ({ id: r.id, from: r.username, type: r.plugin ? "plugin" : r.item_type, can: r.can, created: r.created, name: await requestedName(env, r) })));
  return json({ requests: named.filter((r) => r.name !== null) });
}

async function acceptRequest(env, user, id, later) {
  const r = await env.DB.prepare("SELECT * FROM share_requests WHERE id = ? AND to_id = ?").bind(id, user.id).first();
  if (!r) fail(404, "Esa solicitud ya no está");
  const gone = (await requestedName(env, r)) === null;
  if (!gone && r.item_type === "beat") {
    const beat = await sharedBeat(env, r.from_id, r.item_id);
    // Theirs from now on, whatever becomes of the one it was.
    await env.DB.batch([
      env.DB.prepare("INSERT INTO beat_copies (user_id, id, data, updated) VALUES (?, ?, ?, ?)").bind(user.id, newId(), JSON.stringify({ ...beat, open: false }), now()),
      env.DB.prepare("DELETE FROM share_requests WHERE id = ?").bind(id),
    ]);
    return json({ ok: true, ...(await give(env, user, r.from_id, [beat], later)) });
  }
  if (!gone && r.item_type === "voice") {
    const { name, data } = await voiceOf(env, r.from_id, r.item_id);
    const { username } = await env.DB.prepare("SELECT username FROM users WHERE id = ?").bind(r.from_id).first();
    await env.DB.batch([
      voiceRow(env, user.id, name, { ...JSON.parse(data), from: username }),
      env.DB.prepare("DELETE FROM share_requests WHERE id = ?").bind(id),
    ]);
    return json({ ok: true });
  }
  if (!gone && r.item_type === "plugin") {
    await env.DB.batch([...pluginShareRows(env, r.from_id, user.id, JSON.parse(r.item_id)), env.DB.prepare("DELETE FROM share_requests WHERE id = ?").bind(id)]);
    return json({ ok: true });
  }
  await env.DB.batch([
    ...(gone
      ? []
      : [
          r.item_type === "beat_page"
            ? env.DB.prepare("INSERT INTO beat_shares (owner_id, page, user_id, can) VALUES (?, ?, ?, ?) ON CONFLICT (owner_id, page, user_id) DO UPDATE SET can = excluded.can").bind(r.from_id, r.item_id, user.id, r.can)
            : env.DB.prepare(
                `INSERT INTO shares (id, item_type, item_id, user_id, can_edit, created) VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT (item_type, item_id, user_id) DO UPDATE SET can_edit = excluded.can_edit`,
              ).bind(newId(), r.item_type, r.item_id, user.id, r.can, now()),
        ]),
    env.DB.prepare("DELETE FROM share_requests WHERE id = ?").bind(id),
  ]);
  if (gone) fail(404, "Ya no existe lo que te compartieron");
  if (r.item_type !== "beat_page") return json({ ok: true });
  const { results } = await env.DB.prepare("SELECT data FROM beats WHERE owner_id = ? AND page = ? AND data IS NOT NULL AND removed IS NULL").bind(r.from_id, r.item_id).all();
  const beats = results.map((b) => guestBeat(b.data, r.can));
  return json({ ok: true, ...(await give(env, user, r.from_id, beats, later)) });
}

// What beats that `user` accepted play: { sounds, plugins }, how many of each are new to them.
async function give(env, user, from, beats, later) {
  const plugins = await givePlugins(env, user, from, beats);
  return { sounds: await giveSounds(env, user, from, beats, plugins.hashes, later), plugins: plugins.given };
}

// A user's own presets: { id, name, color, source, percent, measured, identity, category, hashes, mapped }, the recorded ones first, as
// the one that plays a beat's rack is looked for (`copyOf` in beats.js).
async function ownPresets(env, id) {
  const { results } = await env.DB.prepare(
    `SELECT f.id, f.name, f.color, p.source, p.percent, p.measured, p.identity, p.category, p.track, json_group_array(json_object('name', s.name, 'hash', s.hash)) AS files
     FROM plugins p JOIN sound_folders f ON f.id = p.folder_id JOIN sounds s ON s.folder_id = f.id WHERE f.owner_id = ? GROUP BY f.id ORDER BY p.created`,
  ).bind(id).all();
  const list = results.map((p) => ({ ...p, files: JSON.parse(p.files) })).map((p) => ({ ...p, mapped: p.files.some((f) => /\.flmpst$/i.test(f.name)) }));
  return list.sort((a, b) => a.mapped - b.mapped);
}
const plainWords = (name) => String(name ?? "").toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
// The same words, or one with its maker's name in front ("FabFilter Twin 2", "Twin 2"), as in beats.js.
function samePlugin(a, b) {
  if (plainPlugin(a) === plainPlugin(b)) return true;
  const [short, long] = [plainWords(a), plainWords(b)].sort((x, y) => x.length - y.length);
  return short.length > 0 && short.join(" ") === long.slice(-short.length).join(" ");
}
// The presets that the racks of `beats` play, those and no others, become the user's own too, each once: one they have
// already, recorded by themselves or given before, is not given again.
async function givePlugins(env, user, from, beats) {
  const parts = beats.flatMap((beat) => [beat, ...(beat.layers ?? [])]).filter((p) => p.snapshot);
  if (!parts.length) return { given: 0, hashes: [] };
  const named = (a, b) => plainWords(a).join(" ") === plainWords(b).join(" ");
  const has = await ownPresets(env, from);
  const wanted = new Set();
  for (const part of parts) {
    // A recording that the rack plays from its own files.
    const played = new Set((part.samples ?? []).map((s) => s.hash));
    for (const p of has) if (!p.mapped && p.files.some((f) => MAIN.test(f.name) && played.has(f.hash))) wanted.add(p);
    const [plugin, ...names] = part.plugin ?? [];
    if (plugin == null) continue;
    // The Knobs say no plugin, only the preset.
    const of = has.filter((p) => (plugin ? samePlugin(p.source, plugin) : p.mapped));
    const exact = names.map((n) => of.find((p) => named(p.name, n)) ?? of.find((p) => p.track && named(p.track, n))).find(Boolean);
    const one = exact ?? (plugin ? of[0] : null);
    if (!one) continue;
    wanted.add(one);
    // A mapped plugin's presets may have their map in this one.
    const map = one.mapped && has.find((p) => p.mapped && p.source === one.source && p.name === "General");
    if (map) wanted.add(map);
  }
  const mine = await ownPresets(env, user.id);
  const all = (p) => p.files.map((f) => f.hash).sort().join();
  const statements = [];
  const hashes = [];
  for (const p of wanted) {
    if (mine.some((m) => all(m) === all(p) || (named(m.name, p.name) && samePlugin(m.source, p.source)))) continue;
    mine.push(p);
    hashes.push(...p.files.map((f) => f.hash));
    const source = await pluginCalled(env, user, p.source, p.identity);
    const [id, t] = [newId(), now()];
    statements.push(
      env.DB.prepare("INSERT INTO sound_folders (id, owner_id, parent_id, name, color, created, updated) VALUES (?, ?, NULL, ?, ?, ?, ?)").bind(id, user.id, p.name, p.color, t, t),
      env.DB.prepare("INSERT INTO plugins (folder_id, source, percent, measured, identity, category, track, created) VALUES (?, ?, ?, ?, ?, ?, ?, ?)").bind(id, source, p.percent, p.measured, p.identity, p.category, p.track, t),
      env.DB.prepare(
        `INSERT INTO sounds (id, owner_id, folder_id, name, hash, size, created, updated)
         SELECT lower(hex(randomblob(16))), ?1, ?2, name, hash, size, ?3, ?3 FROM sounds WHERE folder_id = ?4`,
      ).bind(user.id, id, t, p.id),
    );
  }
  if (statements.length) await env.DB.batch(statements);
  return { given: statements.length / 3, hashes };
}

// The sounds of beats that `user` accepted, in a folder of their library, and their files in their own Drive when they
// have one: they go on playing with the other's Drive away. Answers how many are new to them.
async function giveSounds(env, user, from, beats, plugins, later) {
  const named = new Map();
  const files = new Set(plugins);
  for (const beat of beats) for (const part of [beat, ...(beat.layers ?? [])]) {
    for (const s of [part.sound, ...(part.rows ?? []).map((r) => r.sound)]) if (s) named.set(s.hash, s.name);
    for (const s of part.samples ?? []) if (!named.has(s.hash)) named.set(s.hash, s.path.split("/").pop());
    for (const s of [part.snapshot, part.preview]) if (s) files.add(s.hash);
  }
  if (!named.size && !files.size) return 0;
  const { username } = await env.DB.prepare("SELECT username FROM users WHERE id = ?").bind(from).first();
  const name = `Beats de @${username}`;
  const list = JSON.stringify([...named].map(([hash, name]) => ({ hash, name })));
  const NEW = `FROM json_each(?1) j JOIN blobs ON blobs.hash = j.value ->> 'hash' AND ready = 1
    WHERE NOT EXISTS (SELECT 1 FROM sounds WHERE sounds.hash = blobs.hash AND sounds.owner_id = ?2)`;
  const { n } = await env.DB.prepare(`SELECT COUNT(*) AS n ${NEW}`).bind(list, user.id).first();
  if (n) {
    const was = await env.DB.prepare("SELECT id FROM sound_folders WHERE owner_id = ? AND parent_id IS NULL AND name = ?").bind(user.id, name).first();
    const folder = was?.id ?? newId();
    await env.DB.batch([
      ...(was ? [] : [env.DB.prepare("INSERT INTO sound_folders (id, owner_id, name, created, updated) VALUES (?1, ?2, ?3, ?4, ?4)").bind(folder, user.id, name, now())]),
      env.DB.prepare(
        `INSERT INTO sounds (id, owner_id, folder_id, name, hash, size, created, updated)
         SELECT lower(hex(randomblob(16))), ?2, ?3, j.value ->> 'name', blobs.hash, blobs.size, ?4, ?4 ${NEW}`,
      ).bind(list, user.id, folder, now()),
    ]);
  }
  later(keepFiles(env, user.id, [...named.keys(), ...files]).catch((err) => console.error(err)));
  return n;
}

// Copies to the user's Drive the files of `hashes` that are in someone else's: a job like an import's, one item a part.
const KEEP = "keep-";
async function keepFiles(env, userId, hashes) {
  if (!(await storesInDrive(env, userId))) return;
  const id = KEEP + userId;
  const PARTS_LEFT = `FROM json_each(?1) j JOIN drive_chunks c ON c.hash = j.value WHERE c.user_id != ?2
    AND NOT EXISTS (SELECT 1 FROM drive_copies k WHERE k.hash = c.hash AND k.idx = c.idx AND k.user_id = ?2)
    AND NOT EXISTS (SELECT 1 FROM drive_import_items i WHERE i.import_id = ?3 AND i.drive_id = c.hash AND i.part = c.idx AND i.status = 0)`;
  // What is left of the one before goes on with this one.
  await env.DB.batch([
    env.DB.prepare("DELETE FROM drive_imports WHERE id = ? AND state != 'running'").bind(id),
    env.DB.prepare("INSERT OR IGNORE INTO drive_imports (id, owner_id, token, name, total, created) VALUES (?, ?, ?, 'Guardar los sonidos en tu Drive', 0, ?)").bind(
      id, userId, bytesToHex(crypto.getRandomValues(new Uint8Array(32))), now(),
    ),
    env.DB.prepare(
      `INSERT INTO drive_import_items (import_id, idx, drive_id, folder_id, name, part)
       SELECT ?3, row_number() OVER (ORDER BY c.hash, c.idx) + (SELECT coalesce(max(idx), -1) FROM drive_import_items WHERE import_id = ?3), c.hash, '', '', c.idx ${PARTS_LEFT}`,
    ).bind(JSON.stringify(hashes), userId, id),
    env.DB.prepare("UPDATE drive_imports SET total = (SELECT count(*) FROM drive_import_items WHERE import_id = ?1) WHERE id = ?1").bind(id),
    env.DB.prepare("DELETE FROM drive_imports WHERE id = ? AND total = 0").bind(id),
  ]);
}

// Said no to, or taken back by who asked.
async function dropRequest(env, user, id) {
  const gone = await env.DB.prepare("DELETE FROM share_requests WHERE id = ?1 AND (to_id = ?2 OR from_id = ?2) RETURNING id").bind(id, user.id).first();
  if (!gone) fail(404, "No existe");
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
  await tidyDrive(env, user).catch((err) => console.error(err));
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
  const tidies = id.startsWith(TIDY);
  const sweeps = id.startsWith(SWEEP);
  const keeps = id.startsWith(KEEP);
  if (!keeps && !moves && !tidies && !sweeps && !drive && claimed.meta?.size_after > STORE_LIMIT) {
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

  if (tidies) {
    const part = [item.drive_id, item.part, job.owner_id];
    const kept = await env.DB.prepare("SELECT file_id FROM drive_chunks WHERE hash = ? AND idx = ? AND user_id = ?").bind(...part).first();
    const row = await google.account(env, job.owner_id);
    const how = kept && (row ? await google.placePart(env, row, kept.file_id, item.folder_id, item.name).catch(() => null) : null);
    if (kept && !how) return again();
    // One the user deleted from their Drive is not looked for again.
    await env.DB.batch([
      env.DB.prepare("UPDATE drive_chunks SET place = ? WHERE hash = ? AND idx = ? AND user_id = ?").bind(`${item.folder_id}/${item.name}`, ...part),
      ...end(how === "gone" ? 2 : 1),
    ]);
    return reply();
  }

  if (sweeps) {
    const [hash, file] = [item.drive_id, item.name];
    // Its rows first, in one go with the look at who uses it, so that nothing gets to use a file on its way out.
    await env.DB.prepare(`DELETE FROM blobs WHERE hash = ?1 AND ${UNUSED}`).bind(hash).run();
    if (await env.DB.prepare("SELECT 1 FROM drive_chunks WHERE hash = ? AND file_id = ?").bind(hash, file).first()) {
      await env.DB.batch(end(1));
      return reply();
    }
    const row = await google.account(env, job.owner_id);
    if (!row || !(await google.deletePart(env, row, file).catch(() => false))) return again();
    await env.DB.batch(end(1));
    return reply();
  }

  if (keeps) {
    const part = [item.drive_id, item.part];
    const bytes = drive && (await readPart(env, ...part).then((b) => new Response(b).arrayBuffer()).catch(() => null));
    const file = bytes && (await google.putPart(env, drive, ...part, new Uint8Array(bytes)).catch(() => null));
    if (!file) return again();
    await env.DB.batch([env.DB.prepare("INSERT OR REPLACE INTO drive_copies (hash, idx, user_id, file_id) VALUES (?, ?, ?, ?)").bind(...part, job.owner_id, file), ...end(1)]);
    return reply();
  }

  if (moves) {
    if (!(await movePart(env, drive, item.drive_id, item.part))) return again();
    await env.DB.batch(end(1));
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
  const asker = askerOf(request) ?? bytesToHex(crypto.getRandomValues(new Uint8Array(32)));
  const headers = new Headers({ location: await google.connectUrl(env, request, asker) });
  const keep = (name, value) => headers.append("set-cookie", `${name}=${value}; Path=/api/google; HttpOnly; Secure; SameSite=Lax; Max-Age=${value ? 900 : 0}`);
  if (!askerOf(request)) keep("yc_asker", asker);
  // The Mac app waits for the answer at `<port>.<its secret>` of the same computer.
  const app = new URL(request.url).searchParams.get("app") ?? "";
  keep("yc_app", APP.test(app) ? app : "");
  return new Response(null, { status: 302, headers });
}
const APP = /^\d{4,5}\.[0-9a-f]{32}$/;
// Who asked Google: the session, or for someone signed out a cookie made for that question.
const askerOf = (request) => sessionToken(request) ?? /(?:^|;\s*)yc_asker=([0-9a-f]{64})/.exec(request.headers.get("cookie") || "")?.[1];

async function googleCallback(request, env, user) {
  // For the Mac app, signed out, or with the database away: in with the Drive alone.
  const app = /(?:^|;\s*)yc_app=([^;]+)/.exec(request.headers.get("cookie") || "")?.[1];
  if ((app || !user) && google.configured(env) && askerOf(request)) {
    const { pass, why } = await google.connectAway(env, request, askerOf(request)).catch((err) => (console.error(err), { why: "error" }));
    if (APP.test(app)) {
      const [port, secret] = app.split(".");
      const location = `http://127.0.0.1:${port}/${secret}?${new URLSearchParams(pass ? { pass } : { why })}`;
      return new Response(null, { status: 302, headers: { location, "set-cookie": "yc_app=; Path=/api/google; HttpOnly; Secure; SameSite=Lax; Max-Age=0" } });
    }
    return new Response(null, { status: 302, headers: { location: `${new URL(request.url).origin}/?drive=${why ?? "away"}`, ...(pass && { "set-cookie": google.passCookie(pass) }) } });
  }
  const how = !user || !google.configured(env) ? "no" : await google.connect(env, request, sessionToken(request), user).catch((err) => (console.error(err), "error"));
  // The next page asked for brings the pass of this connection.
  return new Response(null, { status: 302, headers: { location: `${new URL(request.url).origin}/?drive=${how}`, "set-cookie": google.passCookie("") } });
}

// Whether new sounds go to the Drive. The connection stays either way: the sounds already there are read through it.
async function switchGoogle(request, env, user) {
  const { on } = await body(request);
  await env.DB.prepare("UPDATE google_accounts SET state = ? WHERE user_id = ? AND state != 'lost'").bind(on ? "on" : "off", user.id).run();
  const res = await googleStatus(env, user);
  if (!on) res.headers.append("set-cookie", google.passCookie(""));
  return res;
}

// The parts in the database of finished files of the user ?1: in their library, a song, one of its versions or a beat.
const MINE = `hash IN (SELECT hash FROM blobs WHERE ready = 1) AND hash IN
  (SELECT hash FROM sounds WHERE owner_id = ?1 UNION SELECT hash FROM song_sounds WHERE song_id IN (SELECT id FROM songs WHERE owner_id = ?1)
   UNION SELECT v.file FROM song_versions v JOIN songs ON songs.id = v.song_id WHERE songs.owner_id = ?1
   UNION SELECT v.audio FROM song_versions v JOIN songs ON songs.id = v.song_id WHERE songs.owner_id = ?1 AND v.audio IS NOT NULL
   UNION SELECT t.value ->> 'hash' FROM beats, json_tree(beats.data) t WHERE beats.owner_id = ?1 AND t.type = 'object' AND t.value ->> 'hash' IS NOT NULL
   UNION SELECT substr(CAST(c.data AS TEXT), 9) FROM songs JOIN song_backups c ON c.song_id = songs.id WHERE songs.owner_id = ?1 AND c.idx = 0 AND ${MARKED.replace("data", "c.data")})`;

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

// Lays the files in the user's Drive out as their library is: Sonidos, Plugins, Canciones and Beats, with the names they
// have there; a file of several parts says which one each is. A sound used in more than one place goes to the first of
// those, and one that none of the user's things uses (it may be a friend's) to Otros. A job like an import's, one item a
// part. Asked for each time the library opens, it looks at most every TIDY_EVERY.
const TIDY = "tidy-";
const TIDY_EVERY = 6 * 60 * 60_000; // it reads the rows of the whole library
const PLACES = `WITH RECURSIVE
  dirs (id, path) AS (
    SELECT f.id, CASE WHEN p.folder_id IS NULL THEN 'Sonidos/' ELSE 'Plugins/' || replace(p.source, '/', '-') || '/' END || replace(f.name, '/', '-')
      FROM sound_folders f LEFT JOIN plugins p ON p.folder_id = f.id WHERE f.owner_id = ?1 AND f.parent_id IS NULL
    UNION ALL SELECT f.id, d.path || '/' || replace(f.name, '/', '-') FROM sound_folders f JOIN dirs d ON f.parent_id = d.id),
  uses (hash, dir, name, sort) AS (
    SELECT s.hash, coalesce(d.path, 'Sonidos'), s.name, 1 FROM sounds s LEFT JOIN dirs d ON d.id = s.folder_id WHERE s.owner_id = ?1
    UNION ALL SELECT s.hash, 'Canciones/' || replace(songs.name, '/', '-'), replace(s.path, rtrim(s.path, replace(s.path, '/', '')), ''), 2
      FROM song_sounds s JOIN songs ON songs.id = s.song_id WHERE songs.owner_id = ?1
    UNION ALL SELECT t.value ->> 'hash', 'Beats', coalesce(t.value ->> 'name', 'Sonido'), 3
      FROM beats, json_tree(beats.data) t WHERE beats.owner_id = ?1 AND t.type = 'object' AND t.value ->> 'hash' IS NOT NULL
    UNION ALL SELECT v.file, 'Versiones/' || replace(songs.name, '/', '-'), strftime('%Y-%m-%d %H.%M', v.created / 1000, 'unixepoch') || '.' || v.ext, 4
      FROM song_versions v JOIN songs ON songs.id = v.song_id WHERE songs.owner_id = ?1
    UNION ALL SELECT v.audio, 'Versiones/' || replace(songs.name, '/', '-'), strftime('%Y-%m-%d %H.%M', v.created / 1000, 'unixepoch') || '.mp3', 5
      FROM song_versions v JOIN songs ON songs.id = v.song_id WHERE songs.owner_id = ?1 AND v.audio IS NOT NULL
    UNION ALL SELECT substr(CAST(b.data AS TEXT), 9), 'Versiones/' || replace(songs.name, '/', '-'), strftime('%Y-%m-%d %H.%M', b.created / 1000, 'unixepoch') || ' (copia).' || b.ext, 6
      FROM song_backups b JOIN songs ON songs.id = b.song_id WHERE songs.owner_id = ?1 AND b.idx = 0 AND ${MARKED.replace("data", "b.data")}),
  first (hash, dir, name) AS (
    SELECT hash, dir, name FROM (SELECT *, row_number() OVER (PARTITION BY hash ORDER BY sort, dir, name) AS n FROM uses) WHERE n = 1),
  places (hash, part, dir, name, place) AS (
    SELECT c.hash, c.idx, coalesce(f.dir, 'Otros'),
      replace(coalesce(f.name, substr(c.hash, 1, 12)), '/', '-') ||
        CASE WHEN b.size > ${CHUNK} THEN ' (parte ' || (c.idx + 1) || ' de ' || ((b.size + ${CHUNK - 1}) / ${CHUNK}) || ')' ELSE '' END,
      c.place
    FROM drive_chunks c JOIN blobs b ON b.hash = c.hash AND b.ready = 1 LEFT JOIN first f ON f.hash = c.hash WHERE c.user_id = ?1),
  todo AS (SELECT * FROM places WHERE place IS NOT dir || '/' || name)`;

// Deletes files of the user's Drive that nothing uses: a job like the others, one item a part (`drive_id` its hash, `name`
// its Drive file). None starts by itself: it is put in the database once its owner has said yes to that list. What came
// into use since stays.
const SWEEP = "sweep-";
// The blob ?1 is in no library, song or beat, a beat's history and copies too.
const UNUSED = `NOT EXISTS (SELECT 1 FROM sounds WHERE hash = ?1) AND NOT EXISTS (SELECT 1 FROM song_sounds WHERE hash = ?1)
  AND NOT EXISTS (SELECT 1 FROM beats WHERE instr(data, ?1) OR instr(draft, ?1)) AND NOT EXISTS (SELECT 1 FROM beat_history WHERE instr(data, ?1))
  AND NOT EXISTS (SELECT 1 FROM song_versions WHERE file = ?1 OR audio = ?1 OR instr(sounds, ?1))
  AND NOT EXISTS (SELECT 1 FROM song_backups WHERE idx = 0 AND ${MARKED} AND CAST(data AS TEXT) = 'yc-blob:' || ?1)
  AND NOT EXISTS (SELECT 1 FROM trash WHERE instr(data, ?1)) AND NOT EXISTS (SELECT 1 FROM beat_copies WHERE instr(data, ?1)) AND NOT EXISTS (SELECT 1 FROM beat_stars WHERE instr(key, ?1))`;

async function tidyDrive(env, user) {
  if (!google.configured(env)) return;
  const t = now();
  // One of two pages opened at once looks.
  const due = await env.DB.prepare("UPDATE google_accounts SET tidied = ?1 WHERE user_id = ?2 AND state != 'lost' AND tidied < ?3 RETURNING user_id")
    .bind(t, user.id, t - TIDY_EVERY)
    .all();
  if (!due.results.length) return;
  const id = TIDY + user.id;
  if (await env.DB.prepare("SELECT 1 FROM drive_imports WHERE owner_id = ? AND state = 'running'").bind(user.id).first()) return;
  const { n } = await env.DB.prepare(`${PLACES} SELECT count(*) AS n FROM todo`).bind(user.id).first();
  if (!n) return;
  await env.DB.batch([
    env.DB.prepare("DELETE FROM drive_imports WHERE id = ?").bind(id),
    env.DB.prepare("INSERT INTO drive_imports (id, owner_id, token, name, total, created) VALUES (?, ?, ?, 'Ordenar tu Drive', ?, ?)").bind(
      id, user.id, bytesToHex(crypto.getRandomValues(new Uint8Array(32))), n, t,
    ),
    env.DB.prepare(
      `INSERT INTO drive_import_items (import_id, idx, drive_id, folder_id, name, part)
       ${PLACES} SELECT ?2, row_number() OVER (ORDER BY dir = 'Otros', dir, name, part) - 1, hash, dir, name, part FROM todo`,
    ).bind(user.id, id),
  ]);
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
  const kept = await env.DB.prepare("SELECT hex(data) AS data FROM blob_chunks WHERE hash = ? AND idx = ?").bind(hash, idx).first();
  if (kept) return fromHex(kept.data);
  const part = await env.DB.prepare("SELECT user_id, file_id FROM drive_chunks WHERE hash = ? AND idx = ?").bind(hash, idx).first();
  if (!part) fail(404, "No existe");
  let busy = false;
  const from = (p) => google.getPart(env, p).catch(() => ((busy = true), null));
  let res = await from(part);
  if (!res) {
    // Who took it with a beat has it too.
    const { results } = await env.DB.prepare("SELECT user_id, file_id FROM drive_copies WHERE hash = ? AND idx = ? LIMIT 3").bind(hash, idx).all().catch(() => ({ results: [] }));
    for (const copy of results) if ((res = await from(copy))) break;
  }
  if (!res && busy) fail(503, "Google Drive está ocupado. Inténtalo en unos segundos.");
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

async function putSongSounds(request, env, user, id, later) {
  const song = await editableSong(env, user, id);
  const { sounds } = await body(request);
  if (!Array.isArray(sounds) || sounds.length > 2000) fail(400, "Datos no válidos");
  for (const s of sounds) if (typeof s.path !== "string" || !s.path || s.path.length > 500 || !HASH.test(s.hash)) fail(400, "Datos no válidos");
  // Most saves change none of them.
  const said = (list) => JSON.stringify([...new Map(list.map((s) => [s.path, s.hash]))].sort());
  if (said(sounds) === said(song.sounds)) return json({ ok: true });
  const { missing } = await (await missingBlobs(new Request("http://x", { method: "POST", body: JSON.stringify({ hashes: sounds.map((s) => s.hash) }) }), env)).json();
  if (missing.length) fail(409, "Faltan sonidos por subir");
  const statements = [env.DB.prepare("DELETE FROM song_sounds WHERE song_id = ?").bind(id)];
  for (const s of sounds) {
    statements.push(env.DB.prepare("INSERT OR REPLACE INTO song_sounds (song_id, path, hash) VALUES (?, ?, ?)").bind(id, s.path, s.hash));
  }
  await env.DB.batch(statements);
  later(
    env.DB.prepare("INSERT INTO drive_songs (song_id, user_id, turn) VALUES (?, ?, 1) ON CONFLICT (song_id) DO UPDATE SET version = 0, turn = turn + 1")
      .bind(id, song.owner_id).run().then(() => inDrive.mirror(env, id)),
  );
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
const MEASURED = ["setting", "knobs", "recording"];
// The file that is the plugin: an SFZ, a SoundFont someone installed, or our Autotune's preset fitted to another one.
const MAIN = /^[^/]+\.(sfz|sf2|flmpst)$/i;

// A preset's outermost category: "Synth / Pads" is in "Synth".
const TOP_CATEGORY = "trim(substr(replace(p.category, '\\', '/') || '/', 1, instr(replace(p.category, '\\', '/') || '/', '/') - 1))";
// The presets that ?1 has by a share of their whole plugin, or of a category of it: the ones recorded later too.
const BY_PLUGIN = `SELECT f.id FROM plugin_shares ps JOIN sound_folders f ON f.owner_id = ps.owner_id JOIN plugins p ON p.folder_id = f.id
  WHERE ps.user_id = ?1 AND p.source = ps.source AND (ps.category = '' OR ps.category = ${TOP_CATEGORY})`;
const SHARED_PRESETS = `SELECT item_id FROM shares WHERE item_type = 'sound_folder' AND user_id = ?1 UNION ALL ${BY_PLUGIN}`;

// ---- A whole plugin shared, or categories of it ----

// The user's plugin as the page names it: under each of the names it has in `plugins.source`.
async function ownSources(env, user, said) {
  if (!Array.isArray(said) || !said.length || said.length > 50) fail(400, "Datos no válidos");
  const { results } = await env.DB.prepare("SELECT DISTINCT p.source FROM sound_folders f JOIN plugins p ON p.folder_id = f.id WHERE f.owner_id = ? AND p.source IN (SELECT value FROM json_each(?))")
    .bind(user.id, JSON.stringify(said.map(String))).all();
  if (!results.length) fail(404, "No existe ese plugin");
  const has = new Set(results.map((r) => r.source));
  return said.map(String).filter((s) => has.has(s));
}

// What `to` has of `from`'s plugin becomes this.
function pluginShareRows(env, from, to, { sources, categories }) {
  const rows = sources.flatMap((source) => (categories.length ? categories : [""]).map((category) => ({ source, category })));
  return [
    env.DB.prepare("DELETE FROM plugin_shares WHERE owner_id = ? AND user_id = ? AND source IN (SELECT value FROM json_each(?))").bind(from, to, JSON.stringify(sources)),
    env.DB.prepare("INSERT OR IGNORE INTO plugin_shares (owner_id, user_id, source, category, created) SELECT ?1, ?2, value ->> 'source', value ->> 'category', ?3 FROM json_each(?4)")
      .bind(from, to, now(), JSON.stringify(rows)),
  ];
}

// The user's requests to share any of `sources` that nobody answered: { id, to_id, username, categories }.
async function waitingPlugins(env, user, sources) {
  const { results } = await env.DB.prepare("SELECT r.id, r.to_id, r.item_id, users.username FROM share_requests r JOIN users ON users.id = r.to_id WHERE r.from_id = ? AND r.item_type = 'plugin'").bind(user.id).all();
  return results.map((r) => ({ ...r, ...JSON.parse(r.item_id) })).filter((r) => r.sources.some((s) => sources.includes(s)));
}

// Who has the plugin, and `people`: whom the user shared any plugin with, to pick from.
async function pluginShares(request, env, user) {
  let said;
  try { said = JSON.parse(new URL(request.url).searchParams.get("sources")); } catch { fail(400, "Datos no válidos"); }
  const sources = await ownSources(env, user, said);
  const { results } = await env.DB.prepare("SELECT ps.source, ps.category, users.username FROM plugin_shares ps JOIN users ON users.id = ps.user_id WHERE ps.owner_id = ? ORDER BY ps.created").bind(user.id).all();
  const has = new Map();
  for (const r of results) if (sources.includes(r.source)) has.set(r.username, new Set([...(has.get(r.username) ?? []), r.category]));
  const shares = [...has].map(([username, of]) => ({ username, categories: of.has("") ? [] : [...of] }));
  const waiting = (await waitingPlugins(env, user, sources)).map((r) => ({ username: r.username, categories: r.categories, waiting: true }));
  return json({ shares: [...shares, ...waiting], people: [...new Set(results.map((r) => r.username))] });
}

async function sharePlugin(request, env, user) {
  const { sources: said, categories = [], username } = await body(request);
  const sources = await ownSources(env, user, said);
  if (!Array.isArray(categories) || categories.length > 200) fail(400, "Datos no válidos");
  const item = { sources, categories: [...new Set(categories.map((c) => cleanCategory(c)))].sort() };
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim()).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ya es tuyo");
  // Already accepted: only what of it they have changes.
  const has = await env.DB.prepare("SELECT 1 FROM plugin_shares WHERE owner_id = ? AND user_id = ? AND source IN (SELECT value FROM json_each(?))").bind(user.id, other.id, JSON.stringify(sources)).first();
  if (has) {
    await env.DB.batch(pluginShareRows(env, user.id, other.id, item));
    return json({ ok: true, waiting: false }, 201);
  }
  const before = (await waitingPlugins(env, user, sources)).filter((r) => r.to_id === other.id);
  if (before.length) await env.DB.batch(before.map((r) => env.DB.prepare("DELETE FROM share_requests WHERE id = ?").bind(r.id)));
  await requestShare(env, user, other.id, "plugin", JSON.stringify(item), 0);
  return json({ ok: true, waiting: true }, 201);
}

// `username`: taken back from them. `from`: the user leaves what that one shared.
async function unsharePlugin(request, env, user) {
  const { sources, username, from } = await body(request);
  if (!Array.isArray(sources) || sources.length > 50) fail(400, "Datos no válidos");
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? from ?? "")).first();
  if (!other) fail(404, "Ese usuario no existe");
  const [owner, to] = from ? [other.id, user.id] : [user.id, other.id];
  const list = JSON.stringify(sources.map(String));
  const statements = [env.DB.prepare("DELETE FROM plugin_shares WHERE owner_id = ? AND user_id = ? AND source IN (SELECT value FROM json_each(?))").bind(owner, to, list)];
  if (from) {
    // And its presets that came one by one.
    statements.push(env.DB.prepare(`DELETE FROM shares WHERE user_id = ?1 AND item_type = 'sound_folder'
      AND item_id IN (SELECT f.id FROM sound_folders f JOIN plugins p ON p.folder_id = f.id WHERE f.owner_id = ?2 AND p.source IN (SELECT value FROM json_each(?3)))`).bind(to, owner, list));
  } else for (const r of await waitingPlugins(env, user, sources.map(String))) {
    if (r.to_id === to) statements.push(env.DB.prepare("DELETE FROM share_requests WHERE id = ?").bind(r.id));
  }
  await env.DB.batch(statements);
  return json({ ok: true });
}

// The user's own, then what is shared with them.
// All of `plugins`, not by name: the live database may get a column later than this code.
async function pluginRows(env, user) {
  const rows = await env.DB.prepare(
    `SELECT sound_folders.id, sound_folders.name, sound_folders.color, sound_folders.updated, sound_folders.owner_id, users.username AS owner,
       plugins.*,
       EXISTS (SELECT 1 FROM plugin_stars WHERE user_id = ?1 AND folder_id = sound_folders.id) AS starred,
       (SELECT hash FROM sounds WHERE folder_id = sound_folders.id AND name LIKE '%.flmpst' LIMIT 1) AS presetHash,
       (SELECT COUNT(*) FROM shares WHERE item_type = 'sound_folder' AND item_id = sound_folders.id) AS shared
     FROM plugins JOIN sound_folders ON sound_folders.id = plugins.folder_id JOIN users ON users.id = sound_folders.owner_id
     WHERE sound_folders.owner_id = ?1
       OR sound_folders.id IN (${SHARED_PRESETS})
     ORDER BY sound_folders.owner_id != ?1, plugins.created`,
  ).bind(user.id).all();
  // Each one's own folder name for the editor, in its plugin's folder: two with one name there are told apart.
  const taken = new Set();
  for (const p of rows.results) {
    const at = (name) => `${p.source ?? ""}/${name}`.toLowerCase();
    const base = p.owner_id === user.id ? p.name : `${p.name} (@${p.owner})`;
    let folder = base;
    for (let n = 2; taken.has(at(folder)); n++) folder = `${base} (${n})`;
    taken.add(at(folder));
    p.folder = folder;
  }
  return rows.results;
}

async function pluginLibrary(env, user) {
  const [plugins, skipped, viewers, pcs, requests] = await Promise.all([
    pluginRows(env, user),
    env.DB.prepare("SELECT source, COUNT(*) AS count FROM plugin_skipped WHERE user_id = ? GROUP BY source").bind(user.id).all(),
    env.DB.prepare("SELECT users.id, users.username FROM pc_viewers JOIN users ON users.id = user_id WHERE owner_id = ?").bind(user.id).all(),
    env.DB.prepare("SELECT users.id, users.username FROM pc_viewers JOIN users ON users.id = owner_id JOIN pc_plugins ON pc_plugins.user_id = owner_id WHERE pc_viewers.user_id = ?").bind(user.id).all(),
    env.DB.prepare(
      `SELECT plugin_requests.id, plugin, note, state, plugin_requests.created, to_id = ?1 AS received, users.username
       FROM plugin_requests JOIN users ON users.id = CASE WHEN to_id = ?1 THEN from_id ELSE to_id END
       WHERE (to_id = ?1 AND state = 'open') OR from_id = ?1 ORDER BY plugin_requests.created DESC LIMIT 100`,
    ).bind(user.id).all(),
  ]);
  return json({ plugins, skipped: skipped.results, viewers: viewers.results, pcs: pcs.results, requests: requests.results });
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
  return plugins.map((p) => ({ id: p.id, folder: p.folder, source: p.source, states: p.states ?? null, main: files.get(p.id).find((f) => MAIN.test(f.path))?.path, files: files.get(p.id) })).filter((p) => p.main);
}

// The files of one plugin the user may play, the one that is the plugin first.
async function onePluginFiles(env, user, id) {
  const rows = await env.DB.prepare(
    `SELECT sounds.name, sounds.hash FROM plugins JOIN sound_folders f ON f.id = plugins.folder_id JOIN sounds ON sounds.folder_id = f.id
     WHERE f.id = ?2 AND (f.owner_id = ?1 OR f.id IN (${SHARED_PRESETS}))`,
  ).bind(user.id, id).all();
  const files = rows.results.map((f) => ({ path: f.name.replaceAll(":", "/"), hash: f.hash }));
  files.sort((a, b) => MAIN.test(b.path) - MAIN.test(a.path));
  if (!files.length || !MAIN.test(files[0].path)) fail(404, "No existe ese plugin");
  return json({ files });
}

// Keeps an instrument whose files are uploaded: `files` are { path, hash }, the SFZ (or SoundFont) at the top and its samples beside
// it or in a folder. Made for a request of a friend's, it is shared with them and the request is done.
async function createPlugin(request, env, user) {
  const { name, source, percent: said, measured: how, category, files, request: asked, identity: told, itself, state } = await body(request);
  if (told != null && !/^[^\u0000-\u001f\u007f]{1,200}$/.test(told)) fail(400, "Datos no válidos");
  if (state != null && !STATE.test(state)) fail(400, "Datos no válidos");
  const part = /^[^/\\:\u0000-\u001f\u007f]{1,100}$/;
  if (!Array.isArray(files) || !files.length || files.length > PLUGIN_FILES) fail(400, "Datos no válidos");
  for (const f of files) {
    const parts = String(f?.path ?? "").split("/");
    if (!HASH.test(f?.hash ?? "") || parts.length > 2 || !parts.every((p) => part.test(p) && !p.startsWith("."))) fail(400, "Datos no válidos");
  }
  if (files.filter((f) => MAIN.test(f.path)).length !== 1) fail(400, "Datos no válidos");
  if (said != null && !(Number.isInteger(said) && said >= 0 && said <= 100)) fail(400, "Datos no válidos");
  // What the percent was measured on (`plugins.measured`). An app from before it said so gave every preset of a mapped
  // plugin the percent of the whole map: that one is not kept.
  const measured = said == null ? null : MEASURED.includes(how) ? how : files.some((f) => /\.flmpst$/i.test(f.path)) ? null : "recording";
  const percent = measured && said;
  const { missing } = await (await missingBlobs(new Request("http://x", { method: "POST", body: JSON.stringify({ hashes: files.map((f) => f.hash) }) }), env)).json();
  if (missing.length) fail(409, "Faltan sonidos por subir");
  const wish = asked ? await env.DB.prepare("SELECT * FROM plugin_requests WHERE id = ? AND to_id = ? AND state = 'open'").bind(asked, user.id).first() : null;
  if (asked && !wish) fail(404, "Ese pedido ya no está");
  // A preset saved again (a plugin mapped again) takes the place of the one it was: its folder, and who it is shared with, stay.
  const mapped = files.length === 1 && /\.flmpst$/i.test(files[0].path);
  const identity = mapped ? await presetIdentity(env, files[0].hash) : told ?? null;
  // A recording is told by its plugin's name for it, never by the name of the file: of a bank, or made by itself of a track.
  const of = await pluginCalled(env, user, cleanName(source), identity);
  const old = mapped ? await pluginPreset(env, user, source, name, files[0].hash) : await recordedPreset(env, user, of, { name: cleanName(name), category: category ? cleanCategory(category) : null, itself, state, files });
  if (old?.same && !wish) {
    if (state) await addState(env, old.id, state);
    return json({ plugin: { id: old.id } }, 201);
  }
  const again = mapped ? old : old?.id ?? null;
  const id = again ?? newId();
  const t = now();
  // Its plugin does not say the preset's name (`UNTOLD` in src/app/capture.rs).
  const untold = itself && !again ? /^Sonido( \+ .*)?$/.exec(cleanName(name)) : null;
  const called = untold ? `Sonido ${await nextSound(env, user, of)}${untold[1] ?? ""}` : cleanName(name);
  const main = files.find((f) => MAIN.test(f.path)).path.replace(/\.[^.]+$/, "");
  const statements = again ? [
    env.DB.prepare("DELETE FROM sounds WHERE folder_id = ? AND owner_id = ?").bind(id, user.id),
    env.DB.prepare("UPDATE plugins SET percent = ? WHERE folder_id = ?").bind(percent, id),
  ] : [
    env.DB.prepare("INSERT INTO sound_folders (id, owner_id, parent_id, name, color, created, updated) VALUES (?, ?, NULL, ?, ?, ?, ?)").bind(
      id, user.id, called, crypto.getRandomValues(new Uint8Array(1))[0] % 8, t, t,
    ),
    env.DB.prepare("INSERT INTO plugins (folder_id, source, percent, category, created) VALUES (?, ?, ?, ?, ?)").bind(id, of, percent, category ? cleanCategory(category) : null, t),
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
  // One that had been left out is here now.
  statements.push(env.DB.prepare("DELETE FROM plugin_skipped WHERE user_id = ? AND source = ? AND name = ?").bind(user.id, of, cleanName(name)));
  await env.DB.batch(statements);
  // By itself: a database without the column yet still keeps the plugin, and its percent reads as not measured.
  await env.DB.prepare("UPDATE plugins SET measured = ? WHERE folder_id = ?").bind(measured, id).run().catch(() => {});
  if (identity) await env.DB.prepare("UPDATE plugins SET identity = ? WHERE folder_id = ?").bind(identity, id).run().catch(() => {});
  if (untold) await env.DB.prepare("UPDATE plugins SET track = ? WHERE folder_id = ?").bind(main, id).run().catch(() => {});
  if (itself) await env.DB.prepare("UPDATE plugins SET in_song = 1 WHERE folder_id = ?").bind(id).run().catch(() => {});
  if (state) await addState(env, id, state);
  return json({ plugin: { id } }, 201);
}

// The number of the plugin's next recording without a name of its own.
async function nextSound(env, user, source) {
  const { results } = await env.DB.prepare("SELECT f.name FROM plugins p JOIN sound_folders f ON f.id = p.folder_id WHERE f.owner_id = ? AND p.source = ? AND f.name LIKE 'Sonido %'").bind(user.id, source).all();
  return 1 + Math.max(0, ...results.map((r) => Number(/^Sonido (\d{1,6})\b/.exec(r.name)?.[1] ?? 0)));
}

// The recording `id` is the sound of `state` too (`plugins.states`), the last 40 of them.
const STATE = /^[0-9a-f]{24}$/;
const addState = (env, id, state) =>
  env.DB.prepare(
    "UPDATE plugins SET states = trim(substr(?2 || ' ' || trim(replace(replace(coalesce(states, ''), ?2, ''), '  ', ' ')), 1, 999)) WHERE folder_id = ?1",
  ).bind(id, state).run().catch(() => {});

// The app played a preset that is in the library under another state: that one's recording is its too.
async function sameRecording(request, env, user) {
  const { source, identity, name, state } = await body(request);
  if (!STATE.test(state ?? "")) fail(400, "Datos no válidos");
  const of = await pluginCalled(env, user, cleanName(source), identity ?? null);
  const { results } = await env.DB.prepare(
    `SELECT f.id FROM plugins p JOIN sound_folders f ON f.id = p.folder_id WHERE f.owner_id = ? AND p.source = ? AND f.name = ?
       AND NOT EXISTS (SELECT 1 FROM sounds s WHERE s.folder_id = f.id AND s.name LIKE '%.flmpst') ORDER BY p.created DESC LIMIT 1`,
  ).bind(user.id, of, cleanName(name)).all();
  if (!results.length) fail(404, "No existe ese plugin");
  await addState(env, results[0].id, state);
  return json({ ok: true });
}

// A plugin's name without what tells its formats apart: "Purity (VST)", "Purity x64" and "purity" are one.
const plainPlugin = (name) => String(name ?? "").normalize("NFD").replace(/\p{M}/gu, "").toLowerCase()
  .replace(/\b(vst ?[23]?i?|clap|au|x64|x86|(32|64) ?-?bits?)\b/g, " ").replace(/[^\p{L}\p{N}]+/gu, "") || String(name ?? "").trim().toLowerCase();

// What the user's library calls the plugin of identifier `identity` (its format and id), or the one of its name: one plugin
// that shows another name (a new version of it, another format's) stays one. `source` itself for one it does not have.
async function pluginCalled(env, user, source, identity) {
  if (identity) {
    // A database without the column yet: told by its presets, below.
    const known = await env.DB.prepare(
      "SELECT p.source FROM plugins p JOIN sound_folders f ON f.id = p.folder_id WHERE f.owner_id = ? AND p.identity = ? ORDER BY p.source != ?, p.created LIMIT 1",
    ).bind(user.id, identity, source).first().catch(() => null);
    if (known) return known.source;
  }
  // One preset tells each plugin.
  const { results } = await env.DB.prepare(
    `SELECT p.source, MAX(CASE WHEN s.name LIKE '%.flmpst' THEN s.hash END) AS hash, MIN(p.created) AS first FROM plugins p JOIN sound_folders f ON f.id = p.folder_id
     LEFT JOIN sounds s ON s.folder_id = f.id WHERE f.owner_id = ? GROUP BY p.source ORDER BY p.source != ?, first`,
  ).bind(user.id, source).all();
  if (identity) for (const p of results) if (p.hash && (await presetIdentity(env, p.hash).catch(() => null)) === identity) return p.source;
  return results.find((p) => plainPlugin(p.source) === plainPlugin(source))?.source ?? source;
}

// The recorded preset that this one is again: the very same files (`same`), the plugin's own preset recorded once more, or
// the same sound of it (`state`). One without a state that the app recorded by itself (`itself`) takes the place of what a
// track of this name sounded like before. Null for a new one.
async function recordedPreset(env, user, source, { name, category, itself, state, files }) {
  const { results } = await env.DB.prepare(
    `SELECT f.id, p.category, (SELECT json_group_array(s.hash) FROM sounds s WHERE s.folder_id = f.id) AS hashes,
       EXISTS (SELECT 1 FROM sounds s WHERE s.folder_id = f.id AND s.name LIKE '%.flmpst') AS mapped
     FROM plugins p JOIN sound_folders f ON f.id = p.folder_id WHERE f.owner_id = ? AND p.source = ? AND f.name = ? ORDER BY p.created`,
  ).bind(user.id, source, name).all();
  const all = (list) => [...list].sort().join();
  const theirs = results.filter((p) => !p.mapped);
  const same = theirs.find((p) => all(JSON.parse(p.hashes)) === all(files.map((f) => f.hash)));
  if (same) return { id: same.id, same: true };
  if (category) return theirs.find((p) => p.category === category) ?? null;
  // Another song's track may have this name and another sound: only the very sound is recorded again in its place.
  if (state) {
    const of = await env.DB.prepare("SELECT f.id FROM plugins p JOIN sound_folders f ON f.id = p.folder_id WHERE f.owner_id = ? AND p.source = ? AND instr(p.states, ?) LIMIT 1").bind(user.id, source, state).first().catch(() => null);
    return of;
  }
  return itself ? theirs.find((p) => !p.category) ?? null : null;
}

// Which plugin the preset file `hash` is of: its format and identifier.
async function presetIdentity(env, hash) {
  const {size} = await readyBlob(env, hash);
  const cache = new Map();
  async function slice(start, n) {
    const out = new Uint8Array(n);
    for (let done = 0; done < n;) {
      const i = Math.floor((start + done) / CHUNK);
      if (!cache.has(i)) cache.set(i, new Uint8Array(await new Response(await readPart(env, hash, i)).arrayBuffer()));
      const pos = (start + done) % CHUNK;
      const part = cache.get(i).subarray(pos, pos+n-done);
      if (!part.length) fail(409, "Preset incompleto");
      out.set(part, done);
      done += part.length;
    }
    return new DataView(out.buffer);
  }
  for (let at = 0, count = 0; at+8 <= size && count++ < 32;) {
    const header = await slice(at,8);
    const end = at+8+header.getUint32(4,true);
    if (end > size) break;
    if (header.getUint32(0) === 0x504c5547) {
      const view = await slice(at+8,Math.min(1024,end-at-8));
      let i = 0;
      function read() {
        if (i+2 > view.byteLength) return "";
        const n = view.getUint16(i,true);
        i += 2+n;
        return i <= view.byteLength ? new TextDecoder().decode(new Uint8Array(view.buffer,i-n,n)) : "";
      }
      const format = read(), id = read();
      return format && id ? `${format} ${id}` : null;
    }
    at = end;
  }
  return null;
}

// The folder of the user's own preset `name` of plugin `source`, or null.
async function pluginPreset(env, user, source, name, hash) {
  if (hash) {
    const identity = await presetIdentity(env, hash);
    const {results} = await env.DB.prepare(
      `SELECT f.id, p.source, s.hash FROM plugins p JOIN sound_folders f ON f.id=p.folder_id
       JOIN sounds s ON s.folder_id=f.id WHERE f.owner_id=? AND f.name=? AND s.name LIKE '%.flmpst'
       ORDER BY p.percent DESC, p.created DESC`
    ).bind(user.id,cleanName(name)).all();
    for (const p of results) {
      if (p.hash === hash && p.source === source) return p.id;
      if (!identity && p.source !== source) continue;
      if (await presetIdentity(env,p.hash) === identity) return p.id;
    }
    return null;
  }
  const row = await env.DB.prepare(
    `SELECT sound_folders.id FROM plugins JOIN sound_folders ON sound_folders.id = folder_id
     WHERE owner_id = ?1 AND trim(source) = trim(?2) COLLATE NOCASE AND sound_folders.name = ?3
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

// A whole plugin, with every preset and map of it that is the user's own.
async function deletePlugin(request, env, user) {
  const { source, sources = [source] } = await body(request);
  if (!Array.isArray(sources) || sources.length > 50) fail(400, "Datos no válidos");
  const { results } = await env.DB.prepare("SELECT folder_id FROM plugins JOIN sound_folders f ON f.id = folder_id WHERE f.owner_id = ? AND source IN (SELECT value FROM json_each(?))").bind(user.id, JSON.stringify(sources.map(String))).all();
  if (!results.length) fail(404, "Ese plugin ya no está");
  await bin.throwAway(env, user.id, "plugin", results.map((p) => p.folder_id), String(source ?? sources[0]));
  return json({ ok: true, presets: results.length });
}

// A favourite preset, the user's own or one shared with them.
async function setPluginStar(request, env, user) {
  const { id, on } = await body(request);
  if (typeof id !== "string") fail(400, "Datos no válidos");
  await (on
    ? env.DB.prepare(
        `INSERT OR IGNORE INTO plugin_stars (user_id, folder_id, created) SELECT ?1, f.id, ?3 FROM plugins JOIN sound_folders f ON f.id = plugins.folder_id
         WHERE f.id = ?2 AND (f.owner_id = ?1 OR f.id IN (${SHARED_PRESETS}))`,
      ).bind(user.id, id, now())
    : env.DB.prepare("DELETE FROM plugin_stars WHERE user_id = ? AND folder_id = ?").bind(user.id, id)
  ).run();
  return json({ ok: true });
}

// ---- The presets of a plugin that its recording left out (phrases, drums), for the user to ask for one ----
async function skippedPresets(request, env, user) {
  const source = new URL(request.url).searchParams.get("source") ?? "";
  const rows = await env.DB.prepare("SELECT category, name, reason, wanted FROM plugin_skipped WHERE user_id = ? AND source = ? ORDER BY category, name")
    .bind(user.id, source).all();
  return json({ skipped: rows.results });
}

// Adds what a recording left out; one that is there keeps whether it is wanted.
async function addSkipped(request, env, user) {
  const { source, skipped } = await body(request);
  if (!Array.isArray(skipped) || skipped.length > 5000) fail(400, "Datos no válidos");
  const rows = skipped.map((s) => ({ category: s?.category ? cleanCategory(s.category) : "", name: cleanName(s?.name), reason: String(s?.reason ?? "").slice(0, 200) }));
  await env.DB.prepare(
    `INSERT INTO plugin_skipped (user_id, source, category, name, reason)
     SELECT ?1, ?2, value ->> 'category', value ->> 'name', value ->> 'reason' FROM json_each(?3) WHERE true
     ON CONFLICT (user_id, source, category, name) DO UPDATE SET reason = excluded.reason`,
  ).bind(user.id, cleanName(source), JSON.stringify(rows)).run();
  return json({ ok: true }, 201);
}

async function wantSkipped(request, env, user) {
  const { source, category, name, wanted } = await body(request);
  const done = await env.DB.prepare("UPDATE plugin_skipped SET wanted = ?1 WHERE user_id = ?2 AND source = ?3 AND category = ?4 AND name = ?5 RETURNING name")
    .bind(wanted ? 1 : 0, user.id, String(source), String(category ?? ""), String(name)).first();
  if (!done) fail(404, "Ese preset ya no está en la lista");
  return json({ ok: true });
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
  const folder = await ownSoundFolder(env, user, id);
  const plugin = await env.DB.prepare("SELECT source FROM plugins WHERE folder_id = ?").bind(id).first();
  await bin.throwAway(env, user.id, plugin ? "plugin" : "sound_folder", [id], plugin ? `${plugin.source}: ${folder.name}` : folder.name);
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
  const sound = await ownSound(env, user, id);
  await bin.throwAway(env, user.id, "sound", [id], sound.name);
  return json({ ok: true });
}

// ---- Beats: pages of ready-made drums and melodies ----
// Who may do what on a page is checked here on every write, whatever the site offers.

const CAN = { add: 1, change: 2, remove: 4, sounds: 8 };
const OWNER = 15;

const MAX_BEAT = 400_000; // characters of JSON
const MAX_BEATS = 2000;
const BEAT_ID = /^[A-Za-z0-9_-]{1,60}$/;
const beatId = (id) => (BEAT_ID.test(id) ? id : fail(400, "Beat no válido"));

// A beat as it is kept: what is known of it, and no more.
// `stored`, the beat it replaces, gives back the sounds its editor was not shown (`kept`).
function cleanBeat(b, stored = null, nested = false) {
  if (!b || typeof b !== "object") fail(400, "Beat no válido");
  const text = (v, max) => String(v ?? "").replace(/[\u0000-\u0009\u000b-\u001f\u007f]/g, "").trim().slice(0, max);
  const num = (v, low, high, or) => (Number.isFinite(v) ? Math.min(high, Math.max(low, v)) : or);
  const sound = (s) => (s && /^[0-9a-f]{64}$/.test(s.hash) ? { hash: s.hash, name: text(s.name, 120) || "sonido.wav" } : null);
  const tip = (t) => (t && text(t.text, 1000) ? { text: text(t.text, 1000), bar: num(t.bar, 0, 32, 0) } : null);
  const bars = num(b.bars, 1, 32, 2) | 0;
  const out = {
    name: cleanName(b.name, 60),
    genre: text(b.genre, 40),
    type: ["general", "replica", "estilo"].includes(b.type) ? b.type : "estilo",
    bpm: num(b.bpm, 40, 240, 120),
    swing: num(b.swing, 0, 1, 0),
    bars,
    open: b.open === true, // the exact sounds are for guests too
    order: num(b.order, -1e15, 1e15, 0),
    label: text(b.label, 40),
  };
  if (b.part) out.part = text(b.part, 60);
  if (b.snapshot || (b.kept && stored?.snapshot)) {
    const source = b.kept && stored?.snapshot ? stored : b;
    out.snapshot = sound(source.snapshot);
    out.preview = sound(source.preview);
    if (out.preview && source.previewBars) out.previewBars = num(source.previewBars,1,bars,bars);
    out.instrument = text(source.instrument, 120);
    // The samples that the rack plays, by the path it has for each.
    if (Array.isArray(source.samples)) out.samples = source.samples.slice(0, 800).filter((s) => typeof s?.path === "string" && s.path && s.path.length <= 500 && /^[0-9a-f]{64}$/.test(s.hash)).map(({ path, hash }) => ({ path, hash }));
    // What to look its plugin up by: the plugin's name ("" where the rack has none), then those its preset may have.
    if (Array.isArray(source.plugin) && source.plugin.length) out.plugin = source.plugin.slice(0, 6).map((n) => text(n, 120));
    if (!out.snapshot) fail(400, "Rack no válido");
  }
  if (Array.isArray(b.notes)) {
    if (b.notes.length > 4096) fail(413, "Demasiadas notas");
    out.notes = b.notes.filter((n) => Array.isArray(n) && [4,6].includes(n.length) && n.every(Number.isFinite))
      .map(([at, len, key, vel, pan, slide]) => [num(at, 0, bars * 16 - 0.000001, 0), num(len, 0.000001, 1024, 1), num(key, 0, 127, 60) | 0, num(vel, 0, 1, 0.8), ...(pan == null ? [] : [num(pan,0,255,127)|0, +!!slide])]);
    out.sound = b.kept && stored?.sound ? stored.sound : sound(b.sound);
    out.root = num(b.root, 0, 127, 60) | 0;
    out.tip = tip(b.tip);
    // Shown as a drum's steps, on this key.
    if (Number.isFinite(b.hit)) out.hit = num(b.hit, 0, 127, 60) | 0;
  } else {
    out.rows = (Array.isArray(b.rows) ? b.rows : []).slice(0, 16).map((r) => ({
      name: text(r?.name, 40) || "Sonido",
      builtin: text(r?.builtin, 40),
      sound: (r?.kept && stored?.rows?.find((s) => s.name === text(r.was ?? r.name, 40) && s.sound)?.sound) || sound(r?.sound),
      level: num(r?.level, 0, 1, 0.8531),
      tone: num(r?.tone, -12, 12, 0) | 0,
      tip: tip(r?.tip),
      steps: Array.from({ length: bars * 16 }, (_, i) => num(r?.steps?.[i], 0, 12, 0) | 0),
    }));
  }
  if (Array.isArray(b.layers) && b.layers.length) {
    if (nested || b.layers.length > 63) fail(400, "Demasiados canales");
    out.layers = b.layers.map((part,i) => JSON.parse(cleanBeat(part,stored?.layers?.[i],true)));
  }
  const json = JSON.stringify(out);
  if (json.length > MAX_BEAT) fail(413, "El beat es demasiado grande");
  return json;
}

// What a guest gets of a beat: without its exact sounds, unless the owner opened them.
function guestBeat(json, can) {
  const beat = JSON.parse(json);
  if (beat.open || can & CAN.sounds) return beat;
  for (const part of [beat,...(beat.layers ?? [])]) for (const s of [part, ...(part.rows ?? [])]) {
    if (s.snapshot) {
      delete s.snapshot;
      delete s.preview;
      delete s.instrument;
      delete s.samples;
      delete s.plugin;
      s.kept = true;
    }
    if (!s.sound) continue;
    s.sound = null;
    s.kept = true; // the owner hears another one here
  }
  return beat;
}

// The page's owner and what the asker may do there.
async function beatAccess(env, user, owner, page) {
  if (!owner || owner === user.username) return { owner: user.id, can: OWNER, own: true };
  const row = await env.DB.prepare(
    "SELECT owner_id, can FROM beat_shares JOIN users ON users.id = owner_id WHERE username = ? AND page = ? AND user_id = ?",
  ).bind(String(owner), String(page), user.id).first();
  if (!row) fail(403, "Esa página ya no está compartida contigo");
  return { owner: row.owner_id, can: row.can, own: false };
}

// Where the user's own songs have the sounds of these paths: a beat's rack kept before its samples were names them by
// the path they had in the song.
async function foundSounds(request, env, user) {
  const { paths } = await body(request);
  if (!Array.isArray(paths) || paths.length > 800 || !paths.every((p) => typeof p === "string" && p.length <= 500)) fail(400, "Datos no válidos");
  const { results } = await env.DB.prepare(
    `SELECT path, song_sounds.hash, MAX(songs.updated) FROM songs JOIN song_sounds ON song_sounds.song_id = songs.id JOIN blobs ON blobs.hash = song_sounds.hash AND blobs.ready = 1
     WHERE songs.owner_id = ? AND path IN (SELECT value FROM json_each(?)) GROUP BY path`,
  ).bind(user.id, JSON.stringify(paths)).all();
  const sounds = results.map(({ path, hash }) => ({ path, hash }));
  // The song may be gone: then the sound of that file name in their Sounds, when only one has it.
  const left = paths.filter((p) => !sounds.some((s) => s.path === p));
  if (left.length) {
    const named = await env.DB.prepare(
      `SELECT name, MIN(sounds.hash) AS hash FROM sounds JOIN blobs ON blobs.hash = sounds.hash AND blobs.ready = 1
       WHERE owner_id = ? AND name IN (SELECT value FROM json_each(?)) GROUP BY name HAVING COUNT(DISTINCT sounds.hash) = 1`,
    ).bind(user.id, JSON.stringify(left.map((p) => p.split(/[\\/]/).pop()))).all();
    const byName = new Map(named.results.map((r) => [r.name, r.hash]));
    for (const path of left) {
      const hash = byName.get(path.split(/[\\/]/).pop());
      if (hash) sounds.push({ path, hash });
    }
  }
  return json({ sounds });
}

async function beatLibrary(env, user) {
  const all = async (sql, ...args) => (await env.DB.prepare(sql).bind(...args).all()).results;
  const [mine, pages, shares, waiting, theirs, copies, learner, asked, stars] = await Promise.all([
    all("SELECT id, page, data, draft, removed, by, updated FROM beats WHERE owner_id = ?", user.id),
    all("SELECT id, data FROM beat_pages WHERE owner_id = ? ORDER BY created", user.id),
    all("SELECT page, username, can FROM beat_shares JOIN users ON users.id = user_id WHERE owner_id = ? ORDER BY username", user.id),
    all("SELECT item_id AS page, username, can, 1 AS waiting FROM share_requests JOIN users ON users.id = to_id WHERE from_id = ? AND item_type = 'beat_page' ORDER BY username", user.id),
    all("SELECT page, can, owner_id, username FROM beat_shares JOIN users ON users.id = owner_id WHERE user_id = ? ORDER BY username, page", user.id),
    all("SELECT id, data FROM beat_copies WHERE user_id = ? ORDER BY updated DESC", user.id),
    env.DB.prepare("SELECT 1 AS yes FROM beat_learners WHERE user_id = ?").bind(user.id).first(),
    env.DB.prepare("SELECT COUNT(*) AS n FROM share_requests WHERE to_id = ?").bind(user.id).first(),
    all("SELECT key FROM beat_stars WHERE user_id = ?", user.id),
  ]);
  const parse = (r) => ({ id: r.id, ...JSON.parse(r.data) });
  const read = (r, can, own) => ({
    id: r.id,
    page: r.page,
    data: r.data && (own ? JSON.parse(r.data) : guestBeat(r.data, can)),
    ...(own && r.draft ? { draft: JSON.parse(r.draft) } : {}),
    ...(r.removed ? { removed: r.removed } : {}),
    by: r.by,
    updated: r.updated,
  });
  const libraries = [{ owner: user.username, own: true, can: OWNER, pages: pages.map(parse), beats: mine.map((r) => read(r, OWNER, true)), shares: [...shares, ...waiting] }];
  for (const s of theirs) {
    const [rows, page] = await Promise.all([
      // A beat that is only a draft yet is not told of; a removed one is, to who can bring it back.
      all("SELECT id, page, data, removed, by, updated FROM beats WHERE owner_id = ? AND page = ? AND (data IS NOT NULL OR draft IS NULL)", s.owner_id, s.page),
      env.DB.prepare("SELECT id, data FROM beat_pages WHERE owner_id = ? AND id = ?").bind(s.owner_id, s.page).first(),
    ]);
    libraries.push({ owner: s.username, own: false, can: s.can, page: s.page, pages: page ? [parse(page)] : [], beats: rows.map((r) => read(r, s.can, false)) });
  }
  return json({ user: user.username, libraries, copies: copies.map(parse), learn: Boolean(learner), requests: asked.n, stars: stars.map((s) => s.key) });
}

async function setBeatStars(request, env, user) {
  const { keys, on } = await body(request);
  const good = (k) => typeof k === "string" && k.length <= 200 && /^(beat|sound):/.test(k);
  if (!Array.isArray(keys) || !keys.length || keys.length > 100 || !keys.every(good)) fail(400, "Favorito no válido");
  await env.DB.batch(
    keys.map((key) =>
      on
        ? env.DB.prepare("INSERT OR IGNORE INTO beat_stars (user_id, key, created) VALUES (?, ?, ?)").bind(user.id, key, now())
        : env.DB.prepare("DELETE FROM beat_stars WHERE user_id = ? AND key = ?").bind(user.id, key),
    ),
  );
  return json({ ok: true });
}

async function putBeat(request, env, user, id) {
  beatId(id);
  const { owner, page, beat, draft, from } = await body(request);
  const at = await beatAccess(env, user, owner, beatId(page));
  const was = await env.DB.prepare("SELECT * FROM beats WHERE owner_id = ? AND id = ?").bind(at.owner, id).first();
  // A built-in beat has no row until someone changes it.
  const exists = Boolean(was?.data || was?.draft) || (was ? !was.removed : id.startsWith("base-"));
  if (!at.own) {
    if (!(at.can & (exists ? CAN.change : CAN.add))) fail(403, exists ? "No puedes cambiar los beats de esta página" : "No puedes agregar a esta página");
    if (draft) fail(403, "Los borradores son solo de quien hizo la página");
    if (was && was.page !== page) fail(403, "Ese beat es de otra página");
    if (was?.removed || (was?.draft && !was.data)) fail(409, "Ese beat ya no está en la página");
  }
  const old = was?.data ?? null;
  let stored = at.own ? null : old && JSON.parse(old);
  if (!at.own && !was && from) {
    // A guest's duplicate keeps the sounds they were not shown, and stays as closed as the beat it comes from.
    const source = await env.DB.prepare("SELECT data FROM beats WHERE owner_id = ? AND id = ? AND page = ? AND removed IS NULL").bind(at.owner, beatId(from), page).first();
    if (source?.data) {
      stored = JSON.parse(source.data);
      if (beat && !stored.open) beat.open = false;
    }
  }
  const data = cleanBeat(beat, stored);
  if (!was) {
    const count = await env.DB.prepare("SELECT COUNT(*) n FROM beats WHERE owner_id = ?").bind(at.owner).first();
    if (count.n >= MAX_BEATS) fail(413, "La página está llena");
  }
  const t = now();
  await env.DB.batch([
    env.DB.prepare(
      draft
        ? `INSERT INTO beats (owner_id, id, page, draft, by, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
           ON CONFLICT (owner_id, id) DO UPDATE SET page = ?3, draft = ?4, removed = NULL, by = ?5, updated = ?6`
        : `INSERT INTO beats (owner_id, id, page, data, by, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
           ON CONFLICT (owner_id, id) DO UPDATE SET page = ?3, data = ?4, draft = NULL, removed = NULL, by = ?5, updated = ?6`,
    ).bind(at.owner, id, page, data, user.username, t),
    ...(old && !draft && old !== data
      ? [
          env.DB.prepare("INSERT INTO beat_history (id, owner_id, beat_id, data, by, created) VALUES (?, ?, ?, ?, ?, ?)").bind(newId(), at.owner, id, old, was.by, was.updated),
          env.DB.prepare(
            "DELETE FROM beat_history WHERE owner_id = ?1 AND beat_id = ?2 AND id NOT IN (SELECT id FROM beat_history WHERE owner_id = ?1 AND beat_id = ?2 ORDER BY created DESC LIMIT 20)",
          ).bind(at.owner, id),
        ]
      : []),
  ]);
  if (!draft) await keepExample(env, user, "page", id, data);
  return json({ ok: true });
}

// Removed, a beat goes to its owner's bin; one that comes with the page leaves a mark, which `remove` false clears.
async function removeBeat(request, env, user, id, remove) {
  beatId(id);
  const { owner, page } = await body(request);
  const at = await beatAccess(env, user, owner, beatId(page));
  if (!(at.can & CAN.remove)) fail(403, "No puedes quitar beats de esta página");
  const was = await env.DB.prepare("SELECT * FROM beats WHERE owner_id = ? AND id = ?").bind(at.owner, id).first();
  if (was ? was.page !== page : !id.startsWith("base-") || page !== "beats") fail(404, "Ese beat no está en la página");
  if (remove && (was?.data || was?.draft)) {
    await bin.throwBeat(env, at.owner, was, user.username);
    return json({ ok: true });
  }
  await env.DB.prepare(
    `INSERT INTO beats (owner_id, id, page, removed, by, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
     ON CONFLICT (owner_id, id) DO UPDATE SET removed = ?4, by = ?5, updated = ?6`,
  )
    .bind(at.owner, id, page, remove ? now() : null, user.username, now())
    .run();
  return json({ ok: true });
}
// Its name alone, on what everyone sees and on the owner's draft.
async function renameBeat(request, env, user, id) {
  beatId(id);
  const { owner, page, name: asked } = await body(request);
  const name = cleanName(asked, 60);
  if (page === "copies") {
    const copy = await env.DB.prepare("SELECT data FROM beat_copies WHERE user_id = ? AND id = ?").bind(user.id, id).first();
    if (!copy) fail(404, "Ese beat ya no está");
    await env.DB.prepare("UPDATE beat_copies SET data = ? WHERE user_id = ? AND id = ?").bind(JSON.stringify({ ...JSON.parse(copy.data), name }), user.id, id).run();
    return json({ ok: true });
  }
  const at = await beatAccess(env, user, owner, beatId(page));
  if (!(at.can & CAN.change)) fail(403, "No puedes cambiar los beats de esta página");
  const was = await env.DB.prepare("SELECT data, draft FROM beats WHERE owner_id = ? AND id = ? AND page = ? AND removed IS NULL").bind(at.owner, id, page).first();
  if (!was?.data && !was?.draft) fail(404, "Ese beat ya no está");
  const named = (json) => json && JSON.stringify({ ...JSON.parse(json), name });
  await env.DB.prepare("UPDATE beats SET data = ?, draft = ?, by = ?, updated = ? WHERE owner_id = ? AND id = ?")
    .bind(named(was.data), at.own ? named(was.draft) : was.draft, user.username, now(), at.owner, id).run();
  return json({ ok: true });
}

async function beatHistory(env, user, id) {
  const { results } = await env.DB.prepare("SELECT data, by, created FROM beat_history WHERE owner_id = ? AND beat_id = ? ORDER BY created DESC").bind(user.id, id).all();
  return json({ versions: results.map((r) => ({ beat: JSON.parse(r.data), by: r.by, created: r.created })) });
}

async function putBeatPage(request, env, user, id) {
  beatId(id);
  const page = await body(request);
  const genres = (Array.isArray(page.genres) ? page.genres : []).slice(0, 40).map((g) => cleanName(g, 40));
  const data = JSON.stringify({ name: cleanName(page.name, 40), kind: page.kind === "notes" ? "notes" : "steps", genres });
  const count = await env.DB.prepare("SELECT COUNT(*) n FROM beat_pages WHERE owner_id = ?").bind(user.id).first();
  if (count.n >= 50) fail(413, "Ya tienes demasiadas páginas");
  await env.DB.prepare(
    "INSERT INTO beat_pages (owner_id, id, data, created) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (owner_id, id) DO UPDATE SET data = ?3",
  )
    .bind(user.id, id, data, now())
    .run();
  return json({ ok: true });
}

async function deleteBeatPage(env, user, id) {
  const page = await env.DB.prepare("SELECT id, data FROM beat_pages WHERE owner_id = ? AND id = ?").bind(user.id, id).first();
  if (!page || id === "beats") fail(404, "Esa página no se puede borrar");
  await bin.throwPage(env, user.id, page);
  return json({ ok: true });
}

// ---- Voice presets: the effects of a vocal track, each one a preset file in base64 (src/ui/views/rack/voice_presets.rs) ----
const voiceOf = (env, owner, id) => env.DB.prepare("SELECT * FROM voice_presets WHERE id = ? AND owner_id = ?").bind(id, owner).first();
const voiceRow = (env, owner, name, data, id = newId()) =>
  env.DB.prepare("INSERT INTO voice_presets (id, owner_id, name, data, created, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?5)").bind(id, owner, name, JSON.stringify(data), now());
async function voicePresets(env, user) {
  const { results } = await env.DB.prepare("SELECT id, name, data, updated FROM voice_presets WHERE owner_id = ? ORDER BY updated DESC").bind(user.id).all();
  return json({ presets: results.map((p) => ({ ...JSON.parse(p.data), id: p.id, name: p.name, updated: p.updated })) });
}
async function keepVoice(request, env, user) {
  const { name, says, modules } = await body(request);
  if (!Array.isArray(modules) || !modules.length || modules.length > 32 || !modules.every((m) => typeof m === "string" && /^[A-Za-z0-9+/]+=*$/.test(m))) fail(400, "Ese preset no se puede guardar");
  if (modules.reduce((n, m) => n + m.length, 0) > 400_000) fail(413, "Ese preset pesa demasiado para guardarlo");
  const { n } = await env.DB.prepare("SELECT COUNT(*) AS n FROM voice_presets WHERE owner_id = ?").bind(user.id).first();
  if (n >= 200) fail(413, "Ya tienes 200 presets de voz: borra alguno");
  const id = newId();
  await voiceRow(env, user.id, cleanName(name, 60), { says: String(says ?? "").slice(0, 200), modules }, id).run();
  return json({ ok: true, id }, 201);
}
async function renameVoice(request, env, user, id) {
  const { name } = await body(request);
  const done = await env.DB.prepare("UPDATE voice_presets SET name = ?, updated = ? WHERE id = ? AND owner_id = ? RETURNING id").bind(cleanName(name, 60), now(), id, user.id).first();
  if (!done) fail(404, "Ese preset ya no está");
  return json({ ok: true });
}
async function deleteVoice(env, user, id) {
  const preset = await voiceOf(env, user.id, id);
  if (!preset) fail(404, "Ese preset ya no está");
  await bin.throwVoice(env, user.id, preset);
  return json({ ok: true });
}
// Who accepts it gets a copy of their own.
async function shareVoice(request, env, user, id) {
  const { username } = await body(request);
  if (!(await voiceOf(env, user.id, id))) fail(404, "Ese preset ya no está");
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim().replace(/^@/, "")).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ya es tuyo");
  await requestShare(env, user, other.id, "voice", id, 0);
  return json({ ok: true, waiting: true }, 201);
}

// One beat, with its sounds: who accepts it gets a copy of their own. `page` is "copies" for one of the user's copies.
async function shareBeat(request, env, user, id) {
  beatId(id);
  const { page, username } = await body(request);
  const item = page === "copies" ? `copies/${id}` : id;
  if (!(await sharedBeat(env, user.id, item))) fail(404, "Publica el beat antes de compartirlo");
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim().replace(/^@/, "")).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ya es tuyo");
  await requestShare(env, user, other.id, "beat", item, 0);
  return json({ ok: true, waiting: true }, 201);
}
async function sharedBeat(env, owner, item) {
  const [id, copy] = item.startsWith("copies/") ? [item.slice(7), true] : [item, false];
  const row = await (copy ? env.DB.prepare("SELECT data FROM beat_copies WHERE user_id = ? AND id = ?") : env.DB.prepare("SELECT data FROM beats WHERE owner_id = ? AND id = ? AND removed IS NULL")).bind(owner, id).first();
  return row?.data ? JSON.parse(row.data) : null;
}

async function shareBeatPage(request, env, user) {
  const { page, username, can } = await body(request);
  beatId(page);
  if (page !== "beats" && !(await env.DB.prepare("SELECT 1 FROM beat_pages WHERE owner_id = ? AND id = ?").bind(user.id, page).first())) fail(404, "No existe esa página");
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? "").trim().replace(/^@/, "")).first();
  if (!other) fail(404, "Ese usuario no existe");
  if (other.id === user.id) fail(400, "Ya es tuya");
  const allowed = Number(can) & OWNER;
  const changed = await env.DB.prepare("UPDATE beat_shares SET can = ? WHERE owner_id = ? AND page = ? AND user_id = ? RETURNING page").bind(allowed, user.id, page, other.id).first();
  if (!changed) await requestShare(env, user, other.id, "beat_page", page, allowed);
  return json({ ok: true, waiting: !changed }, 201);
}

// The owner takes a page back (`username`), or who it was shared with leaves it (`owner`).
async function unshareBeatPage(request, env, user) {
  const { page, username, owner } = await body(request);
  const other = await env.DB.prepare("SELECT id FROM users WHERE username = ?").bind(String(username ?? owner ?? "")).first();
  if (!other) fail(404, "Ese usuario no existe");
  const [from, to] = username ? [user.id, other.id] : [other.id, user.id];
  await env.DB.batch([
    env.DB.prepare("DELETE FROM beat_shares WHERE owner_id = ? AND page = ? AND user_id = ?").bind(from, page, to),
    env.DB.prepare("DELETE FROM share_requests WHERE from_id = ? AND to_id = ? AND item_type = 'beat_page' AND item_id = ?").bind(from, to, page),
  ]);
  return json({ ok: true });
}

async function putBeatCopy(request, env, user, id) {
  beatId(id);
  const { beat, source } = await body(request);
  const data = cleanBeat(beat);
  const count = await env.DB.prepare("SELECT COUNT(*) n FROM beat_copies WHERE user_id = ?").bind(user.id).first();
  if (count.n >= MAX_BEATS) fail(413, "Tienes demasiadas copias");
  await env.DB.prepare(
    "INSERT INTO beat_copies (user_id, id, data, updated) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_id, id) DO UPDATE SET data = ?3, updated = ?4",
  )
    .bind(user.id, id, data, now())
    .run();
  await keepExample(env, user, "copy", source, data);
  return json({ ok: true });
}

async function deleteBeatCopy(env, user, id) {
  const copy = await env.DB.prepare("SELECT id, data FROM beat_copies WHERE user_id = ? AND id = ?").bind(user.id, id).first();
  if (copy) await bin.throwCopy(env, user.id, copy);
  return json({ ok: true });
}

async function setBeatLearn(request, env, user) {
  const { on } = await body(request);
  await env.DB.batch(
    on === true
      ? [env.DB.prepare("INSERT OR IGNORE INTO beat_learners (user_id, since) VALUES (?, ?)").bind(user.id, now())]
      : [
          env.DB.prepare("DELETE FROM beat_learners WHERE user_id = ?").bind(user.id),
          env.DB.prepare("DELETE FROM beat_examples WHERE user_id = ?").bind(user.id),
        ],
  );
  return json({ ok: true });
}

async function beatUsed(request, env, user) {
  const { beat, source, kind } = await body(request);
  await keepExample(env, user, kind === "song" ? "song" : "studio", source, cleanBeat(beat));
  return json({ ok: true });
}

// One more example from a user who said yes; the sounds' names stay, their files are not pointed at.
async function keepExample(env, user, kind, source, data) {
  const plain = JSON.stringify(JSON.parse(data), (key, value) => (key === "hash" ? undefined : value));
  await env.DB.prepare(
    "INSERT INTO beat_examples (id, user_id, kind, source, data, created) SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE EXISTS (SELECT 1 FROM beat_learners WHERE user_id = ?2)",
  )
    .bind(newId(), user.id, kind, source ? String(source).slice(0, 60) : null, plain, now())
    .run();
}

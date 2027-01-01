// Each song's project in its owner's Google Drive too, next to its sounds, so that it opens and saves with the database
// away (past its free reads of the day). No route is exported here.
//
// A song is two files, told by their marks (appProperties) and not by their names or folders: the project ("song"), as
// the editor saves it, and the list of its sounds ("list"), JSON, which says in which Drive files they are. A save makes
// new files and then deletes those of an earlier `t`, so a slow save never takes the place of a newer one. What was saved
// with the database away carries `out`: only `bringIn` ends one, once the database has it.
import { songFile } from "./_bytes.js";
import { accessToken, account, FILES, folderAt, passAccess, uploadFile } from "./_google.js";

const FOLDER = "Proyectos";
const LISTS = "Datos (no borrar)";
const CHUNK = 1_000_000; // as in api/[[path]].js
const ID = /^[A-Za-z0-9-]{1,60}$/;
const HASH = /^[0-9a-f]{64}$/;
const FILE_ID = /^[A-Za-z0-9_-]{5,120}$/;
const partsOf = (size) => Math.max(1, Math.ceil(size / CHUNK));
const bearer = (access) => ({ authorization: `Bearer ${access}` });
const problem = (status, message) => Object.assign(new Error(message), { status });
const busy = () => problem(503, "Google Drive no responde. Inténtalo en unos segundos.");

// When a file is from: never the same twice, for its newer one to be told.
let last = 0;
const stamp = () => (last = Math.max(Date.now(), last + 1));

// The marked files of `user`, the newest first. `marks`: which ones.
async function find(access, user, marks) {
  const q = ["trashed = false", ...Object.entries({ u: user, ...marks }).map(([key, value]) => `appProperties has { key='${key}' and value='${value}' }`)].join(" and ");
  const files = [];
  for (let page = ""; page !== undefined; ) {
    const query = new URLSearchParams({ q, fields: "nextPageToken,files(id,name,size,appProperties)", pageSize: "1000", ...(page && { pageToken: page }) });
    const res = await fetch(`${FILES}?${query}`, { headers: bearer(access) });
    if (!res.ok) throw busy();
    const found = await res.json();
    files.push(...found.files);
    page = found.nextPageToken;
  }
  return files.map((f) => ({ ...f.appProperties, song: f.appProperties.id, t: Number(f.appProperties.t), id: f.id, name: f.name, size: Number(f.size) })).sort((a, b) => b.t - a.t);
}

async function read(access, id) {
  const res = await fetch(`${FILES}/${id}?alt=media`, { headers: bearer(access) });
  if (res.ok) return res;
  await res.body?.cancel();
  throw res.status === 404 ? problem(404, "Ya no está en tu Drive") : busy();
}

// Past the trash, for what a newer file replaced; a miss is made up by the next save.
const remove = (access, files) => Promise.all(files.map((f) => fetch(`${FILES}/${f.id}`, { method: "DELETE", headers: bearer(access) }).then((res) => res.body?.cancel())));

async function put(access, folder, name, marks, bytes) {
  const appProperties = Object.fromEntries(Object.entries(marks).filter(([, v]) => v !== undefined && v !== null && v !== "").map(([k, v]) => [k, String(v)]));
  return uploadFile(access, { name, parents: [folder], mimeType: "application/octet-stream", appProperties }, bytes);
}

const fileName = (name, ext) => `${name}.${ext}`;
const nameOf = (file) => file.name.replace(/\.[A-Za-z0-9]+$/, "");
const digest = async (text) => [...new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)))].slice(0, 8).map((b) => b.toString(16).padStart(2, "0")).join("");

// ---- With the database ----

// Copies the song `id` to its owner's Drive as the database has it now. True once it is there, false when the owner keeps
// none there.
// `known`: the file just saved, { bytes, t }, so that it is not read again while it is still that one.
export async function mirror(env, id, known = null) {
  const t = stamp(); // before the reads: a copy with a later `t` has read later
  const song = await env.DB.prepare("SELECT id, owner_id, folder_id, name, ext, size, updated FROM songs WHERE id = ?").bind(id).first();
  const row = song?.size && (await account(env, song.owner_id));
  if (!row || row.state !== "on") return false;
  const turn = (await env.DB.prepare("SELECT turn FROM drive_songs WHERE song_id = ?").bind(id).first())?.turn ?? 0;
  const access = await accessToken(env, row);
  if (!access) return false;
  const [bytes, sounds, folder, lists] = await Promise.all([
    known?.t === song.updated ? known.bytes : songFile(env, id),
    songSounds(env, song),
    folderAt(env, row, access, FOLDER),
    folderAt(env, row, access, `${FOLDER}/${LISTS}`),
  ]);
  if (!folder || !lists) throw busy();
  if (bytes.length !== song.size) throw problem(409, "La canción cambió mientras se copiaba");
  const old = (await find(access, song.owner_id, { id })).filter((f) => f.t < t && !f.out);
  const list = JSON.stringify({ sounds });
  const same = await digest(list);
  const marks = { u: song.owner_id, id, t };
  const kept = old.find((f) => f.yc === "list");
  const made = [];
  if (kept?.same !== same) made.push(await put(access, lists, fileName(song.name, "sonidos.json"), { ...marks, yc: "list", same }, new TextEncoder().encode(list)));
  if (!made.length || made[0].id) made.push(await put(access, folder, fileName(song.name, song.ext), { ...marks, yc: "song", v: song.updated, dir: song.folder_id }, bytes));
  const failed = made.find((m) => !m.id);
  if (failed) {
    await remove(access, made.filter((m) => m.id));
    // The user deleted the folder: the next copy makes it again.
    if (failed.status === 404) await env.DB.prepare("DELETE FROM drive_folders WHERE user_id = ?1 AND (path = ?2 OR path = ?3)").bind(row.user_id, FOLDER, `${FOLDER}/${LISTS}`).run();
    throw busy();
  }
  await remove(access, old.filter((f) => made.length > 1 || f !== kept));
  // Not when the song's sounds changed meanwhile (`turn`): that copy is still to be made.
  await env.DB.prepare(
    `INSERT INTO drive_songs (song_id, user_id, version) VALUES (?1, ?2, ?3) ON CONFLICT (song_id) DO UPDATE SET version = ?3, user_id = ?2 WHERE turn = ?4`,
  ).bind(id, song.owner_id, song.updated, turn).run();
  return true;
}

// The song's sounds, each with its parts' files where they are all in the owner's Drive.
async function songSounds(env, song) {
  const rows = await env.DB.prepare(
    `SELECT s.path, s.hash, b.size, c.file_id FROM song_sounds s JOIN blobs b ON b.hash = s.hash
     LEFT JOIN drive_chunks c ON c.hash = s.hash AND c.user_id = ?2 WHERE s.song_id = ?1 ORDER BY s.path, c.idx`,
  ).bind(song.id, song.owner_id).all();
  const sounds = new Map();
  for (const { path, hash, size, file_id } of rows.results) {
    if (!sounds.has(path)) sounds.set(path, { path, hash, size, files: [] });
    if (file_id) sounds.get(path).files.push(file_id);
  }
  return [...sounds.values()].map((s) => (s.files.length === partsOf(s.size) ? s : { ...s, files: [] }));
}

// Copies up to `most` of the user's songs that the Drive lacks as they are now, and puts in its trash those of deleted
// songs. Returns how many songs are left.
export async function catchUp(env, user, most = 3) {
  const row = await account(env, user.id);
  if (row?.state !== "on") return 0;
  const lacking = await env.DB.prepare(
    `SELECT songs.id FROM songs LEFT JOIN drive_songs d ON d.song_id = songs.id
     WHERE songs.owner_id = ? AND songs.size > 0 AND (d.version IS NULL OR d.version != songs.updated) ORDER BY songs.updated DESC`,
  ).bind(user.id).all();
  let left = lacking.results.length;
  for (const { id } of lacking.results.slice(0, most)) if (await mirror(env, id).catch((err) => (console.error("song copy", err.message), false))) left--;
  const gone = await env.DB.prepare("SELECT song_id FROM drive_songs WHERE user_id = ? AND NOT EXISTS (SELECT 1 FROM songs WHERE id = song_id AND owner_id != 'nobody') LIMIT 5").bind(user.id).all();
  const access = gone.results.length && (await accessToken(env, row));
  for (const { song_id } of access ? gone.results : []) {
    const files = (await find(access, user.id, { id: song_id })).filter((f) => !f.out);
    const done = await Promise.all(files.map(async (f) => {
      const res = await fetch(`${FILES}/${f.id}`, { method: "PATCH", headers: { ...bearer(access), "content-type": "application/json" }, body: '{"trashed":true}' });
      await res.body?.cancel();
      return res.ok || res.status === 404;
    }));
    if (done.every(Boolean)) await env.DB.prepare("DELETE FROM drive_songs WHERE song_id = ?").bind(song_id).run();
  }
  return left;
}

// Brings what was saved with the database away into it: all of the user's songs, or the song `only`. One the database
// has another file of than the one it was made from: the last of the two stays as the song, and the other one in its
// versions (`both`). It becomes a song of its own (`copy`) only when that song is somebody else's, or is gone.
// `keep(song, bytes, t)` writes a song's file, `can(song)` says whether the user may, `version(song, bytes, more)` keeps
// one of its versions. Returns [{ id, updated, both, copy }].
export async function bringIn(env, user, only, { keep, can, version }) {
  const row = await account(env, user.id);
  if (!row || row.state === "lost") return [];
  const access = await accessToken(env, row);
  if (!access) return [];
  const files = await find(access, user.id, { out: 1, ...(only && { id: only }) });
  const newest = new Map(); // of each song and visit
  for (const f of files) if (f.yc === "song" && ID.test(f.song ?? "") && ID.test(f.by ?? "") && !newest.has(f.song + f.by)) newest.set(f.song + f.by, f);
  const brought = [];
  for (const f of [...newest.values()].slice(0, 3)) {
    const listed = files.find((l) => l.yc === "list" && l.song === f.song && l.by === f.by);
    const song = await env.DB.prepare("SELECT * FROM songs WHERE id = ?").bind(f.song).first();
    const has = song && (await can(song));
    const seen = (f.base ?? "").split(",").map(Number);
    let id = f.song;
    let there = has && song.updated === f.t;
    const both = has && !there && !seen.includes(song.updated) && song.owner_id === user.id;
    // Its own song when there is none any more, it is not the user's to change, or it changed in the database since.
    if (song ? !has || !(there || both || seen.includes(song.updated)) : !f.fresh) {
      id = f.by;
      const made = await env.DB.prepare("SELECT updated FROM songs WHERE id = ?").bind(id).first();
      there = made?.updated === f.t;
      if (made && !there) id = crypto.randomUUID();
    }
    if (!there) {
      const bytes = new Uint8Array(await (await read(access, f.id)).arrayBuffer());
      const { sounds } = listed ? await (await read(access, listed.id)).json() : { sounds: null };
      if (both) {
        const had = await env.DB.prepare("SELECT path, hash FROM song_sounds WHERE song_id = ? ORDER BY path").bind(id).all();
        const now = { ...song, sounds: had.results };
        const file = await songFile(env, id);
        // The same: that save did get there, and only its answer was lost.
        if (file.length === bytes.length && file.every((b, i) => b === bytes[i])) there = true;
        else if (f.t > song.updated) await version(now, file);
        else {
          await env.DB.batch(newSounds(env, user, sounds ?? []));
          await version({ ...now, sounds: sounds ?? now.sounds }, bytes, { id: `${f.by}-${f.t}`, t: f.t });
          there = true;
        }
      }
      const own = id !== song?.id;
      // The bin has the other one, or it is a friend's.
      const name = (own && song && song.owner_id !== "nobody" ? `${nameOf(f)} (copia)` : nameOf(f)).slice(0, 100);
      const folder = own && f.dir && (await env.DB.prepare("SELECT id FROM folders WHERE id = ? AND owner_id = ?").bind(f.dir, user.id).first());
      const before = own
        ? [env.DB.prepare("INSERT INTO songs (id, owner_id, folder_id, name, ext, color, created, updated) VALUES (?, ?, ?, ?, 'flm', ?, ?, ?)")
            .bind(id, user.id, folder ? f.dir : null, name, f.t % 8, f.t, f.t)]
        : [];
      if (!there) await env.DB.batch([
        ...before,
        ...(await keep(own ? { id, size: 0, ext: "flm", name } : song, bytes, f.t)),
        ...(sounds ? takeSounds(env, user, id, sounds) : []),
      ]);
    }
    const copied = await mirror(env, id).catch(() => false);
    // Its files go once the Drive has the song as the database does; until then this is done again, to the same end.
    if (copied) await remove(access, files.filter((l) => l.song === f.song && l.by === f.by && l.t <= f.t));
    brought.push({ id: f.song, updated: f.t, ...(both && { both }), ...(id !== f.song && { copy: id }) });
  }
  return brought;
}

// The statements that give the song `id` these sounds, those only the Drive had first.
const takeSounds = (env, user, id, sounds) => [
  ...newSounds(env, user, sounds),
  env.DB.prepare("DELETE FROM song_sounds WHERE song_id = ?").bind(id),
  ...sounds.map(({ path, hash }) => env.DB.prepare("INSERT OR IGNORE INTO song_sounds (song_id, path, hash) SELECT ?, ?, hash FROM blobs WHERE hash = ?").bind(id, path, hash)),
];
function newSounds(env, user, sounds) {
  const out = [];
  for (const { hash, size, files } of sounds) {
    if (files.length) {
      out.push(env.DB.prepare("INSERT INTO blobs (hash, size, created) VALUES (?1, ?2, ?3) ON CONFLICT (hash) DO UPDATE SET size = ?2, ready = 1 WHERE ready = 0").bind(hash, size, Date.now()));
      files.forEach((file, idx) =>
        out.push(
          env.DB.prepare(
            `INSERT OR IGNORE INTO drive_chunks (hash, idx, size, user_id, file_id)
             SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS (SELECT 1 FROM blob_chunks WHERE hash = ?1 AND idx = ?2)`,
          ).bind(hash, idx, Math.min(CHUNK, size - idx * CHUNK), user.id, file),
        ),
      );
    }
  }
  return out;
}

// ---- With the database away: `pass` is the user's Drive (_google.js) ----

async function opened(env, pass) {
  const access = await passAccess(env, pass);
  if (!access) throw problem(428, "Conecta tu Google Drive otra vez");
  return access;
}

const about = (f) => ({ id: f.song, name: nameOf(f), ext: f.name.split(".").pop(), size: f.size, updated: f.t, folder_id: f.dir ?? null, out: Boolean(f.out) });

export async function awaySongs(env, pass) {
  const songs = new Map();
  for (const f of await find(await opened(env, pass), pass.user, { yc: "song" })) if (!songs.has(f.song)) songs.set(f.song, about(f));
  return { user: { id: pass.user, username: pass.name }, songs: [...songs.values()] };
}

// A song's newest project: its file to read, its sounds, and what a save made from it says (`by`, `base`).
export async function awaySong(env, pass, id) {
  if (!ID.test(id)) throw problem(400, "Datos no válidos");
  const access = await opened(env, pass);
  const files = await find(access, pass.user, { id });
  const f = files.find((x) => x.yc === "song");
  if (!f) throw problem(404, "Esta canción no está en tu Drive. Se abre cuando vuelva la nube.");
  // One saved away goes with its own list; the others share theirs.
  const listed = files.find((l) => l.yc === "list" && (f.out ? l.by === f.by : !l.out));
  const { sounds } = listed ? await (await read(access, listed.id)).json() : { sounds: [] };
  return { ...about(f), file: f.id, sounds, by: f.out ? f.by : null, base: f.out ? `${(f.base ?? "").split(",")[0]},${f.t}` : String(f.v), fresh: Boolean(f.fresh) };
}

export async function awayFile(env, pass, id) {
  if (!FILE_ID.test(id)) throw problem(400, "Datos no válidos");
  return (await read(await opened(env, pass), id)).body;
}

// Where files go: found by name, as the database's note of it is away, or made. By the root, which is the user's own.
const folders = new Map();
async function folderBy(access, root, names) {
  const key = [root, ...names].join("/");
  if (folders.has(key)) return folders.get(key);
  const parent = names.length > 1 ? await folderBy(access, root, names.slice(0, -1)) : root;
  const name = names.at(-1);
  const q = `trashed = false and mimeType = 'application/vnd.google-apps.folder' and '${parent}' in parents and name = '${name}'`;
  const res = await fetch(`${FILES}?${new URLSearchParams({ q, fields: "files(id)", pageSize: "1" })}`, { headers: bearer(access) });
  if (!res.ok) throw busy();
  let id = (await res.json()).files[0]?.id;
  if (!id) {
    const made = await fetch(`${FILES}?fields=id`, {
      method: "POST",
      headers: { ...bearer(access), "content-type": "application/json" },
      body: JSON.stringify({ name, parents: [parent], mimeType: "application/vnd.google-apps.folder" }),
    });
    if (!made.ok) throw busy();
    id = (await made.json()).id;
  }
  if (folders.size > 200) folders.clear();
  folders.set(key, id);
  return id;
}

async function putAway(access, root, names, name, marks, bytes) {
  const made = await put(access, await folderBy(access, root, names), name, marks, bytes);
  if (made.id) return made.id;
  for (const key of [...folders.keys()]) if (key.startsWith(`${root}/`)) folders.delete(key);
  if (made.why?.includes("storageQuotaExceeded")) throw problem(507, "Tu Google Drive está lleno");
  throw busy();
}

// A part of a sound that no song had yet. Its file's id goes in the list of the song's sounds.
export async function awayPart(env, pass, hash, idx, bytes) {
  if (!HASH.test(hash) || !(idx >= 0 && idx < 64) || bytes.length > CHUNK) throw problem(400, "Datos no válidos");
  return { file: await putAway(await opened(env, pass), pass.folder, [FOLDER, LISTS], `${hash}.${idx}`, { u: pass.user, yc: "part" }, bytes) };
}

// Saves a song: the list of its sounds and then its project. `by` is the visit it is saved from, `base` the versions of
// the song it goes on from, `fresh` that the database never had it.
export async function awaySave(env, pass, id, { by, base, fresh, dir, name, ext, sounds }, bytes) {
  const right =
    ID.test(id) && ID.test(by ?? "") && /^[\d,]{0,60}$/.test(base ?? "") && (!dir || ID.test(dir)) && bytes.length && Array.isArray(sounds) && sounds.length <= 2000 &&
    sounds.every((s) => typeof s.path === "string" && s.path && s.path.length <= 500 && HASH.test(s.hash) && Number.isInteger(s.size) && s.size >= 0 &&
      Array.isArray(s.files) && (!s.files.length || s.files.length === partsOf(s.size)) && s.files.every((f) => FILE_ID.test(f)));
  if (!right) throw problem(400, "Datos no válidos");
  const access = await opened(env, pass);
  const t = stamp();
  const marks = { u: pass.user, id, t, out: 1, by };
  const list = new TextEncoder().encode(JSON.stringify({ sounds: sounds.map(({ path, hash, size, files }) => ({ path, hash, size, files })) }));
  await putAway(access, pass.folder, [FOLDER, LISTS], fileName(name, "sonidos.json"), { ...marks, yc: "list" }, list);
  await putAway(access, pass.folder, [FOLDER], fileName(name, ext), { ...marks, yc: "song", base, dir, fresh: fresh ? 1 : "" }, bytes);
  const old = (await find(access, pass.user, { id })).filter((f) => f.out && f.by === by && f.t < t);
  await remove(access, old).catch(() => {});
  return { id, updated: t };
}

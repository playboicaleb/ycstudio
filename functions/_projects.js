// A project, besides its song's file: its versions, its cover, its link, and who last changed it.
// Every change is saved over the song's file; a version is that file kept, with its sounds, when the last one in the
// studio leaves (`keepVersion`). `song_info.edited` says that there are changes no version has: with nobody inside, the
// studio was closed without leaving it. A version's file and audio are blobs, as sounds are.

import { fromHex, markedHash } from "./_bytes.js";

const now = () => Date.now();
const newId = () => crypto.randomUUID();
const hex = (n) => [...crypto.getRandomValues(new Uint8Array(n))].map((x) => x.toString(16).padStart(2, "0")).join("");
const HASH = /^[0-9a-f]{64}$/;
const KEPT = 40; // versions with no name of their own; one that was given a name stays
const MAX_PICTURE = 400_000;

// What the lists and the page of a song say of it, for a query with `songs` in it.
export const INFO = "song_info.cover, song_info.edited, song_info.by";
export const JOIN_INFO = "LEFT JOIN song_info ON song_info.song_id = songs.id";

const setInfo = (env, id, field, value) =>
  env.DB.prepare(`INSERT INTO song_info (song_id, ${field}) VALUES (?1, ?2) ON CONFLICT (song_id) DO UPDATE SET ${field} = ?2`).bind(id, value);

// A new song starts with the photo of whoever owns it.
export const newSong = (env, id, owner) =>
  env.DB.prepare("INSERT INTO song_info (song_id, cover) SELECT ?, photo FROM user_info WHERE user_id = ? AND photo IS NOT NULL").bind(id, owner);

// `live`, "session:rev" of the save, null for one made with nobody else around. An older one of the same session is
// not saved: it lacks what the others already did.
export async function isOld(env, id, live) {
  const [, session, rev] = /^([0-9a-f]{8,32}):(\d+)$/.exec(live ?? "") ?? [];
  if (!session) return false;
  const last = (await env.DB.prepare("SELECT live FROM song_info WHERE song_id = ?").bind(id).first())?.live?.split(":");
  return last?.[0] === session && Number(last[1]) > Number(rev);
}
export const changed = (env, id, by, live, t) =>
  env.DB.prepare(
    `INSERT INTO song_info (song_id, edited, by, live) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (song_id) DO UPDATE SET edited = ?2, by = ?3, live = ?4`,
  ).bind(id, t, by, live ?? null);

// ---- Versions ----

// `first`: only for a song that has none yet, from before there were versions; it is as old as the song's last change.
// `t`, when it is from, and `id` its own, for one that another step may be keeping too.
// `blobs`: { store(bytes) → hash, ofSong(song, mark) → hash, read(hash) → bytes } of the song's owner.
// `bytes` null: the song's file as the database has it, which is copied there without coming through here (a song of 3 MB
// is more than a Worker of the free plan may handle twice: leaving and recovering answered 503). `file`: a blob there is.
export async function keepVersion(env, song, bytes, blobs, { name = null, by = null, audio = null, first = false, id = newId(), t = now(), file = null, size = bytes?.length ?? song.size } = {}) {
  const info = await env.DB.prepare("SELECT edited, by FROM song_info WHERE song_id = ?").bind(song.id).first();
  const last = await env.DB.prepare("SELECT id, file FROM song_versions WHERE song_id = ? ORDER BY created DESC LIMIT 1").bind(song.id).first();
  if (!size || (first && last)) return last?.id ?? null;
  // No save since the last one.
  if (!bytes && !file && last && info && info.edited == null) return last.id;
  file ??= bytes ? await blobs.store(bytes) : await blobs.ofSong(song, info?.edited ?? song.updated);
  const done = env.DB.prepare("UPDATE song_info SET edited = NULL WHERE song_id = ? AND edited IS ?").bind(song.id, info?.edited ?? null);
  // Looked at and left as it was.
  if (last?.file === file) {
    await env.DB.batch([done, ...(name ? [env.DB.prepare("UPDATE song_versions SET name = ? WHERE id = ?").bind(name, last.id)] : [])]);
    return last.id;
  }
  const [put] = await env.DB.batch([
    env.DB.prepare("INSERT OR IGNORE INTO song_versions (id, song_id, created, by, name, ext, size, file, sounds, audio) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 WHERE NOT EXISTS (SELECT 1 FROM song_versions WHERE song_id = ?2 AND (?11 OR (file = ?8 AND created = (SELECT max(created) FROM song_versions WHERE song_id = ?2))))").bind(
      id, song.id, first ? song.updated : t, info?.by ?? by, name, song.ext, size, file, JSON.stringify(song.sounds.map(({ path, hash }) => ({ path, hash }))), audio, first ? 1 : 0, // two that leave at once make one
    ),
    env.DB.prepare(
      `DELETE FROM song_versions WHERE song_id = ?1 AND name IS NULL AND id NOT IN
         (SELECT id FROM song_versions WHERE song_id = ?1 AND name IS NULL ORDER BY created DESC LIMIT ${KEPT})`,
    ).bind(song.id),
    done,
  ]);
  if (!put.meta.changes) return (await env.DB.prepare("SELECT id FROM song_versions WHERE song_id = ? ORDER BY created DESC LIMIT 1").bind(song.id).first()).id;
  return id;
}

export async function versions(env, id) {
  const [kept, copies] = await Promise.all([
    env.DB.prepare("SELECT id, created, by, name, ext, size, audio FROM song_versions WHERE song_id = ? ORDER BY created DESC LIMIT 200").bind(id).all(),
    // The copies made on their own before there were versions, and between them.
    env.DB.prepare("SELECT created, ext, size FROM song_backups WHERE song_id = ? AND idx = 0 ORDER BY created DESC").bind(id).all(),
  ]);
  return { versions: kept.results, copies: copies.results.map((c) => ({ id: `copy-${c.created}`, ...c })) };
}

// A version, or a copy (`copy-<when>`), with its file: { ext, sounds, bytes, name, created }. Null without it.
export async function oneVersion(env, song, id, blobs) {
  const [, t] = /^copy-(\d+)$/.exec(id) ?? [];
  if (t) {
    const { results } = await env.DB.prepare("SELECT ext, hex(data) AS data FROM song_backups WHERE song_id = ? AND created = ? ORDER BY idx").bind(song.id, Number(t)).all();
    if (!results.length) return null;
    const kept = fromHex(...results.map((r) => r.data));
    const hash = markedHash(kept);
    const bytes = hash ? await blobs.read(hash) : kept;
    // What it played was not written down: the song's own list has most of it.
    return { ext: results[0].ext, sounds: song.sounds, bytes, name: null, created: Number(t), file: hash };
  }
  const v = await env.DB.prepare("SELECT * FROM song_versions WHERE song_id = ? AND id = ?").bind(song.id, id).first();
  return v && { ...v, sounds: JSON.parse(v.sounds), bytes: await blobs.read(v.file) };
}
// `SILENT`: heard by the engine, and nothing sounds in it.
const SILENT = "silent";
// `mac`: made by the app of a Mac, with the real plugins (or, without `hash`, the one there needs none of them): it stays,
// whatever a browser makes later. Returns the hash of the one it took the place of.
export async function setAudio(env, song, id, hash, mac = false) {
  const old = mac && hash ? (await env.DB.prepare("SELECT audio FROM song_versions WHERE song_id = ? AND id = ?").bind(song, id).first())?.audio : null;
  if (mac && !hash) await env.DB.prepare("UPDATE song_versions SET heard = max(?, coalesce(heard, 0)) WHERE song_id = ? AND id = ?").bind(Number(mac), song, id).run();
  else if (hash === SILENT) await env.DB.prepare("UPDATE song_versions SET audio = ? WHERE song_id = ? AND id = ? AND audio IS NULL").bind(SILENT, song, id).run();
  else
    await env.DB.prepare("UPDATE song_versions SET audio = ?1, heard = ?4 WHERE song_id = ?2 AND id = ?3 AND (?4 OR heard IS NULL) AND EXISTS (SELECT 1 FROM blobs WHERE hash = ?1 AND ready = 1)")
      .bind(HASH.test(hash) ? hash : "", song, id, mac ? 1 : null).run();
  return old && old !== SILENT && old !== hash ? old : null;
}
// The user's songs whose newest version has no audio yet (`version`), or that have no version (null).
// `mac`: 1: those whose audio no Mac has looked at; 2: and those whose plugins' presets it has not.
export async function unheard(env, user, mac = false) {
  const { results } = await env.DB.prepare(
    `SELECT songs.id, songs.name, songs.updated, v.id AS version, v.audio, v.heard FROM songs ${JOIN_INFO}
       LEFT JOIN song_versions v ON v.id = (SELECT id FROM song_versions WHERE song_id = songs.id ORDER BY created DESC LIMIT 1)
     WHERE songs.owner_id = ? AND songs.size > 0 AND coalesce(v.ext, songs.ext) = 'flm' AND ${mac ? `coalesce(v.heard, 0) < ${mac === 2 ? 2 : 1}` : "v.audio IS NULL"} AND (v.id IS NOT NULL OR edited IS NULL)
     ORDER BY songs.updated DESC LIMIT 60`,
  ).bind(user).all();
  return results;
}
export const nameVersion = (env, song, id, name) => env.DB.prepare("UPDATE song_versions SET name = ? WHERE song_id = ? AND id = ?").bind(name, song, id).run();
export async function dropVersion(env, song, id) {
  const [, t] = /^copy-(\d+)$/.exec(id) ?? [];
  await (t ? env.DB.prepare("DELETE FROM song_backups WHERE song_id = ? AND created = ?").bind(song, Number(t)) : env.DB.prepare("DELETE FROM song_versions WHERE song_id = ? AND id = ?").bind(song, id)).run();
}
// The statements that give a song the sounds of a version.
export const withSounds = (env, id, sounds) => [
  env.DB.prepare("DELETE FROM song_sounds WHERE song_id = ?").bind(id),
  env.DB.prepare("INSERT OR REPLACE INTO song_sounds (song_id, path, hash) SELECT ?1, j.value ->> 'path', hash FROM json_each(?2) j JOIN blobs ON hash = j.value ->> 'hash'").bind(id, JSON.stringify(sounds)),
];

// ---- The link: whoever has it, and an account, comes in ----

// { link, can }: null while it is off.
export async function link(env, id) {
  const row = await env.DB.prepare("SELECT link, link_can FROM song_info WHERE song_id = ?").bind(id).first();
  return { link: row?.link ?? null, can: row?.link_can ?? 1 };
}
// `on` false turns it off, for good: the next is another one.
export async function setLink(env, id, { on, can }) {
  const was = await link(env, id);
  const token = on === false ? null : (was.link ?? hex(12));
  await env.DB.batch([setInfo(env, id, "link", token), setInfo(env, id, "link_can", (can ?? was.can) ? 1 : 0)]);
  return link(env, id);
}
export async function join(env, user, token) {
  const song = /^[0-9a-f]{24}$/.test(token)
    ? await env.DB.prepare("SELECT songs.id, songs.name, owner_id, link_can FROM song_info JOIN songs ON songs.id = song_id WHERE link = ? AND owner_id != 'nobody'").bind(token).first()
    : null;
  if (!song) return null;
  if (song.owner_id !== user) {
    await env.DB.prepare(
      `INSERT INTO shares (id, item_type, item_id, user_id, can_edit, created) VALUES (?, 'song', ?, ?, ?, ?)
       ON CONFLICT (item_type, item_id, user_id) DO UPDATE SET can_edit = max(can_edit, excluded.can_edit)`,
    ).bind(newId(), song.id, user, song.link_can, now()).run();
  }
  return { id: song.id, name: song.name };
}

// ---- Who is in the studio with the same song (cloud/live-relay): the room, only for who may change it ----

export async function room(env, id) {
  await env.DB.prepare("INSERT INTO song_info (song_id, room) VALUES (?1, ?2) ON CONFLICT (song_id) DO UPDATE SET room = coalesce(room, ?2)").bind(id, hex(16)).run();
  return (await env.DB.prepare("SELECT room FROM song_info WHERE song_id = ?").bind(id).first()).room;
}
// Someone who could come in no longer may: the room is another one from now on.
export const newRoom = (env, id) => env.DB.prepare("UPDATE song_info SET room = NULL WHERE song_id = ?").bind(id).run();

// ---- Pictures: users' photos and songs' covers ----

export async function putPicture(env, user, bytes) {
  const jpeg = bytes[0] === 0xff && bytes[1] === 0xd8;
  const png = bytes[0] === 0x89 && bytes[1] === 0x50;
  if (!(jpeg || png) || bytes.length > MAX_PICTURE) return null;
  const id = newId();
  await env.DB.prepare("INSERT INTO pictures (id, owner_id, type, data, created) VALUES (?, ?, ?, ?, ?)").bind(id, user, jpeg ? "image/jpeg" : "image/png", bytes, now()).run();
  return id;
}
export async function picture(env, id) {
  const row = await env.DB.prepare("SELECT type, data FROM pictures WHERE id = ?").bind(id).first();
  return row && new Response(new Uint8Array(row.data), { headers: { "content-type": row.type, "cache-control": "private, max-age=31536000, immutable", "x-content-type-options": "nosniff" } });
}
// Only a picture of the user's own, or null for none.
const mine = (env, user, id) => (id ? env.DB.prepare("SELECT id FROM pictures WHERE id = ? AND owner_id = ?").bind(id, user).first() : { id: null });
export async function setCover(env, user, song, id) {
  const pic = await mine(env, user, id);
  if (pic) await setInfo(env, song, "cover", pic.id).run();
  return Boolean(pic);
}
export async function setPhoto(env, user, id) {
  const pic = await mine(env, user, id);
  if (pic) {
    // The songs with no picture of their own take it: those with none, and those with the photo there was.
    const old = await photo(env, user);
    await env.DB.batch([
      env.DB.prepare("INSERT INTO user_info (user_id, photo) VALUES (?1, ?2) ON CONFLICT (user_id) DO UPDATE SET photo = ?2").bind(user, pic.id),
      env.DB.prepare("INSERT INTO song_info (song_id, cover) SELECT id, ?2 FROM songs WHERE owner_id = ?1 ON CONFLICT (song_id) DO UPDATE SET cover = ?2 WHERE cover IS NULL OR cover = ?3").bind(user, pic.id, old),
    ]);
  }
  return Boolean(pic);
}
export const photo = async (env, user) => (await env.DB.prepare("SELECT photo FROM user_info WHERE user_id = ?").bind(user).first())?.photo ?? null;

// Those with the song, for its page: the owner first.
export async function people(env, song) {
  const { results } = await env.DB.prepare(
    `SELECT username, photo, 1 AS edits, 1 AS owner FROM users LEFT JOIN user_info ON user_id = users.id WHERE users.id = ?1
     UNION ALL SELECT username, photo, max(can_edit), 0 FROM shares JOIN users ON users.id = shares.user_id LEFT JOIN user_info ON user_info.user_id = users.id
       WHERE (item_type = 'song' AND item_id = ?2) OR (item_type = 'folder' AND item_id = ?3) GROUP BY users.id LIMIT 30`,
  ).bind(song.owner_id, song.id, song.folder_id).all();
  return results;
}

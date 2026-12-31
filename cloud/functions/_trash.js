// The bin ("Papelera"): what a user deletes, for 30 days.
// A deleted song, folder, kit, sound, plugin or page changes its owner to a user nobody is (`NOBODY`), so that every
// query by owner stops seeing it, and a row of `trash` says whose it was, where, and who it was shared with. A beat is
// kept whole in that row. Emptied, or once its time is over, it is deleted for good; its files go when nothing else
// uses them (`UNUSED` in api/[[path]].js).

const NOBODY = "nobody";
export const KEPT_MS = 30 * 86400_000;
const PART = 80; // the most ids in one statement: D1 takes 100 values

const TABLES = {
  song: { type: "song", items: "songs", up: "folder_id" },
  folder: { type: "folder", folders: "folders", items: "songs", up: "parent_id", inside: "song" },
  sound: { type: "sound", items: "sounds", up: "folder_id" },
  sound_folder: { type: "sound_folder", folders: "sound_folders", items: "sounds", up: "parent_id", inside: "sound" },
};
TABLES.plugin = TABLES.sound_folder;

const now = () => Date.now();
const newId = () => crypto.randomUUID();
const list = (ids) => ids.map(() => "?").join(",");
const split = (ids) => Array.from({ length: Math.ceil(ids.length / PART) }, (_, i) => ids.slice(i * PART, (i + 1) * PART));

async function rows(env, sql, ...args) {
  return (await env.DB.prepare(sql).bind(...args).all()).results;
}
// D1 takes about a hundred statements at once.
async function run(env, statements) {
  for (let i = 0; i < statements.length; i += 90) await env.DB.batch(statements.slice(i, i + 90));
}
const row = (env, user, kind, name, data, at = now()) =>
  env.DB.prepare("INSERT INTO trash (id, owner_id, kind, name, data, created) VALUES (?, ?, ?, ?, ?, ?)").bind(newId(), user, kind, name, JSON.stringify(data), at);

// The folders `ids` and all those inside them.
async function tree(env, table, ids) {
  const all = [...ids];
  for (let at = 0; at < all.length && all.length < 5000; at += PART) {
    const part = all.slice(at, at + PART);
    all.push(...(await rows(env, `SELECT id FROM ${table} WHERE parent_id IN (${list(part)})`, ...part)).map((r) => r.id));
  }
  return all;
}

// Puts the user's own `ids` of `kind` in the bin, as one thing called `name`.
export async function throwAway(env, userId, kind, ids, name) {
  const { type, folders, items, up, inside } = TABLES[kind];
  const top = folders ?? items;
  const places = [];
  const shares = [];
  for (const part of split(ids)) {
    places.push(...(await rows(env, `SELECT id, ${up} AS up FROM ${top} WHERE id IN (${list(part)}) AND owner_id = ?`, ...part, userId)));
  }
  const found = places.map((p) => p.id);
  if (!found.length) return false;
  const inner = folders ? await tree(env, folders, found) : found;
  const statements = [env.DB.prepare("INSERT OR IGNORE INTO users (id, username, pass_hash, salt, created) VALUES (?, ?, '', '', 0)").bind(NOBODY, "\u0001papelera")];
  for (const part of split(inner)) {
    const q = list(part);
    shares.push(...(await rows(env, `SELECT * FROM shares WHERE item_type = ? AND item_id IN (${q})`, type, ...part)));
    statements.push(env.DB.prepare(`DELETE FROM shares WHERE item_type = ? AND item_id IN (${q})`).bind(type, ...part));
    if (folders) {
      const within = `SELECT id FROM ${items} WHERE folder_id IN (${q})`;
      shares.push(...(await rows(env, `SELECT * FROM shares WHERE item_type = ? AND item_id IN (${within})`, inside, ...part)));
      statements.push(
        env.DB.prepare(`DELETE FROM shares WHERE item_type = ? AND item_id IN (${within})`).bind(inside, ...part),
        // Of others, in a folder shared to edit: they go with it, and come back theirs.
        env.DB.prepare(`UPDATE ${items} SET owner_id = ? WHERE folder_id IN (${q}) AND owner_id = ?`).bind(NOBODY, ...part, userId),
      );
    }
    statements.push(env.DB.prepare(`UPDATE ${top} SET owner_id = ? WHERE id IN (${q}) AND owner_id = ?`).bind(NOBODY, ...part, userId));
  }
  // Out of its folder: that one may go for good before.
  for (const part of split(found)) statements.push(env.DB.prepare(`UPDATE ${top} SET ${up} = NULL WHERE id IN (${list(part)})`).bind(...part));
  statements.push(row(env, userId, kind, name, { places, shares }));
  await run(env, statements);
  return true;
}

// A beat, as its row is; one of those that come with the page leaves a mark that it was removed.
export async function throwBeat(env, owner, beat, by) {
  const json = JSON.parse(beat.data ?? beat.draft ?? "null");
  const mark = beat.id.startsWith("base-")
    ? env.DB.prepare("UPDATE beats SET data = NULL, draft = NULL, removed = ?, by = ?, updated = ? WHERE owner_id = ? AND id = ?").bind(now(), by, now(), owner, beat.id)
    : env.DB.prepare("DELETE FROM beats WHERE owner_id = ? AND id = ?").bind(owner, beat.id);
  await env.DB.batch([row(env, owner, "beat", json?.name ?? "Beat", { beat }, beat.removed || now()), mark]);
}
export async function throwCopy(env, user, copy) {
  await env.DB.batch([
    row(env, user, "beat", JSON.parse(copy.data).name, { copy }),
    env.DB.prepare("DELETE FROM beat_copies WHERE user_id = ? AND id = ?").bind(user, copy.id),
  ]);
}
export async function throwVoice(env, user, preset) {
  await env.DB.batch([
    row(env, user, "voice", preset.name, { preset }),
    env.DB.prepare("DELETE FROM voice_presets WHERE id = ? AND owner_id = ?").bind(preset.id, user),
  ]);
}
// A page and its beats. Its own ids are nobody else's; of one that comes with every page only the mark stays behind.
export async function throwPage(env, user, page) {
  const beats = await rows(env, "SELECT id FROM beats WHERE owner_id = ? AND page = ?", user, page.id);
  const shares = await rows(env, "SELECT page, user_id, can FROM beat_shares WHERE owner_id = ? AND page = ?", user, page.id);
  await run(env, [
    env.DB.prepare("INSERT OR IGNORE INTO users (id, username, pass_hash, salt, created) VALUES (?, ?, '', '', 0)").bind(NOBODY, "\u0001papelera"),
    row(env, user, "page", JSON.parse(page.data).name, { page: page.id, beats: beats.length, shares }),
    env.DB.prepare("UPDATE beat_pages SET owner_id = ? WHERE owner_id = ? AND id = ?").bind(NOBODY, user, page.id),
    env.DB.prepare("UPDATE beats SET owner_id = ? WHERE owner_id = ? AND page = ?").bind(NOBODY, user, page.id),
    env.DB.prepare("DELETE FROM beat_shares WHERE owner_id = ? AND page = ?").bind(user, page.id),
    env.DB.prepare("DELETE FROM share_requests WHERE from_id = ? AND item_type = 'beat_page' AND item_id = ?").bind(user, page.id),
  ]);
}

// Beats removed before there was a bin.
async function oldBeats(env, user) {
  for (const beat of await rows(env, "SELECT * FROM beats WHERE owner_id = ? AND removed IS NOT NULL AND (data IS NOT NULL OR draft IS NOT NULL) LIMIT 40", user)) {
    await throwBeat(env, user, { ...beat, removed: null }, beat.by);
  }
}

export async function inBin(env, user) {
  await oldBeats(env, user);
  await outOfTime(env, user);
  const found = await rows(env, "SELECT id, kind, name, created, CASE WHEN kind = 'page' THEN data ->> 'beats' END AS beats FROM trash WHERE owner_id = ? ORDER BY created DESC LIMIT 500", user);
  return found.map((r) => ({ id: r.id, kind: r.kind, name: r.name, deleted: r.created, days: Math.max(1, Math.ceil((r.created + KEPT_MS - now()) / 86400_000)), ...(r.beats == null ? {} : { beats: r.beats }) }));
}

const one = (env, user, id) => env.DB.prepare("SELECT * FROM trash WHERE id = ? AND owner_id = ?").bind(id, user).first();
const forget = (env, id) => env.DB.prepare("DELETE FROM trash WHERE id = ?").bind(id);

// Back where it was, or at the top when that place is gone. Answers what it is, null when it is not there.
export async function bringBack(env, user, id) {
  const kept = await one(env, user, id);
  if (!kept) return null;
  const data = JSON.parse(kept.data);
  const statements = [];
  if (kept.kind === "voice") {
    const { preset: p } = data;
    statements.push(env.DB.prepare("INSERT OR REPLACE INTO voice_presets (id, owner_id, name, data, created, updated) VALUES (?, ?, ?, ?, ?, ?)").bind(p.id, user, p.name, p.data, p.created, now()));
  } else if (data.beat) {
    const b = data.beat;
    // Its page may be gone: then it is among the first ones.
    const page = b.page === "beats" || (await env.DB.prepare("SELECT 1 FROM beat_pages WHERE owner_id = ? AND id = ?").bind(user, b.page).first()) ? b.page : "beats";
    statements.push(
      env.DB.prepare(
        `INSERT INTO beats (owner_id, id, page, data, draft, removed, by, updated) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7)
         ON CONFLICT (owner_id, id) DO UPDATE SET page = ?3, data = ?4, draft = ?5, removed = NULL, by = ?6, updated = ?7`,
      ).bind(user, b.id, page, b.data, b.draft, b.by, now()),
    );
  } else if (data.copy) {
    statements.push(env.DB.prepare("INSERT OR REPLACE INTO beat_copies (user_id, id, data, updated) VALUES (?, ?, ?, ?)").bind(user, data.copy.id, data.copy.data, now()));
  } else if (kept.kind === "page") {
    statements.push(
      env.DB.prepare("UPDATE beat_pages SET owner_id = ? WHERE owner_id = ? AND id = ?").bind(user, NOBODY, data.page),
      env.DB.prepare("UPDATE beats SET owner_id = ? WHERE owner_id = ? AND page = ?").bind(user, NOBODY, data.page),
      ...data.shares.map((s) => env.DB.prepare("INSERT OR IGNORE INTO beat_shares (owner_id, page, user_id, can) SELECT ?, ?, id, ? FROM users WHERE id = ?").bind(user, s.page, s.can, s.user_id)),
    );
  } else {
    const { folders, items, up } = TABLES[kept.kind];
    const top = folders ?? items;
    const inner = folders ? await tree(env, folders, data.places.map((p) => p.id)) : data.places.map((p) => p.id);
    for (const part of split(inner)) {
      statements.push(env.DB.prepare(`UPDATE ${top} SET owner_id = ? WHERE id IN (${list(part)}) AND owner_id = ?`).bind(user, ...part, NOBODY));
      if (folders) statements.push(env.DB.prepare(`UPDATE ${items} SET owner_id = ? WHERE folder_id IN (${list(part)}) AND owner_id = ?`).bind(user, ...part, NOBODY));
    }
    const holder = folders ?? (items === "songs" ? "folders" : "sound_folders");
    for (const p of data.places) if (p.up) {
      statements.push(env.DB.prepare(`UPDATE ${top} SET ${up} = ? WHERE id = ? AND EXISTS (SELECT 1 FROM ${holder} WHERE id = ? AND owner_id != ?)`).bind(p.up, p.id, p.up, NOBODY));
    }
    for (const s of data.shares) {
      statements.push(
        env.DB.prepare("INSERT OR IGNORE INTO shares (id, item_type, item_id, user_id, can_edit, created) SELECT ?, ?, ?, id, ?, ? FROM users WHERE id = ?").bind(s.id, s.item_type, s.item_id, s.can_edit, s.created, s.user_id),
      );
    }
  }
  statements.push(forget(env, id));
  await run(env, statements);
  return { kind: kept.kind, name: kept.name };
}

// Deleted for good.
async function burn(env, kept) {
  const data = JSON.parse(kept.data);
  const statements = [];
  if (kept.kind === "page") {
    statements.push(
      env.DB.prepare("DELETE FROM beats WHERE owner_id = ? AND page = ?").bind(NOBODY, data.page),
      env.DB.prepare("DELETE FROM beat_pages WHERE owner_id = ? AND id = ?").bind(NOBODY, data.page),
    );
  } else if (data.beat) {
    statements.push(env.DB.prepare("DELETE FROM beat_history WHERE owner_id = ?1 AND beat_id = ?2 AND NOT EXISTS (SELECT 1 FROM beats WHERE owner_id = ?1 AND id = ?2)").bind(kept.owner_id, data.beat.id));
  } else if (data.places) {
    const { folders, items } = TABLES[kept.kind];
    const top = folders ?? items;
    // Songs, folders and pieces inside go with it.
    for (const part of split(data.places.map((p) => p.id))) statements.push(env.DB.prepare(`DELETE FROM ${top} WHERE id IN (${list(part)}) AND owner_id = ?`).bind(...part, NOBODY));
  }
  statements.push(forget(env, kept.id));
  await run(env, statements);
}
export async function outOfTime(env, user) {
  for (const kept of await rows(env, "SELECT * FROM trash WHERE owner_id = ? AND created < ? LIMIT 20", user, now() - KEPT_MS)) await burn(env, kept);
}
// One thing, or all with no `id`. Answers how many went, and whether there are more.
export async function empty(env, user, id) {
  const kept = id ? [await one(env, user, id)].filter(Boolean) : await rows(env, "SELECT * FROM trash WHERE owner_id = ? LIMIT 20", user);
  for (const k of kept) await burn(env, k);
  return { gone: kept.length, more: !id && kept.length === 20 };
}

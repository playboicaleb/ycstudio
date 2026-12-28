// A user's own Google Drive as the store of their sounds: the sign-in (OAuth, scope drive.file: only the files this
// site makes itself), and a sound's parts as files in a folder "YC Studio" of theirs, laid out as their library is. No route is exported here.
//
// GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET are secrets of the Pages project. Without them nothing of this is offered
// and sounds stay in D1.

const FOLDER = "YC Studio (sonidos, no borrar)";
const SCOPE = "https://www.googleapis.com/auth/drive.file";
const FILES = "https://www.googleapis.com/drive/v3/files";

export const configured = (env) => Boolean(env.GOOGLE_CLIENT_ID && env.GOOGLE_CLIENT_SECRET);

const text = (s) => new TextEncoder().encode(s);
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
const base64 = (b) => btoa(String.fromCharCode(...new Uint8Array(b)));
const unbase64 = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));

// The refresh token is kept encrypted: the database alone opens nobody's Drive.
async function tokenKey(env) {
  const secret = await crypto.subtle.digest("SHA-256", text(`drive-token:${env.GOOGLE_CLIENT_SECRET}`));
  return crypto.subtle.importKey("raw", secret, "AES-GCM", false, ["encrypt", "decrypt"]);
}
async function seal(env, value) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const data = await crypto.subtle.encrypt({ name: "AES-GCM", iv }, await tokenKey(env), text(value));
  return `${base64(iv)}.${base64(data)}`;
}
async function open(env, sealed) {
  const [iv, data] = sealed.split(".").map(unbase64);
  return new TextDecoder().decode(await crypto.subtle.decrypt({ name: "AES-GCM", iv }, await tokenKey(env), data));
}

// Ties an answer from Google to the session that asked, so nobody can connect their Drive to another's account.
async function stateOf(env, session) {
  const key = await crypto.subtle.importKey("raw", text(env.GOOGLE_CLIENT_SECRET), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return hex(await crypto.subtle.sign("HMAC", key, text(`drive-state:${session}`)));
}
const callback = (request) => `${new URL(request.url).origin}/api/google/callback`;

export async function connectUrl(env, request, session) {
  const url = new URL("https://accounts.google.com/o/oauth2/v2/auth");
  url.search = new URLSearchParams({
    client_id: env.GOOGLE_CLIENT_ID,
    redirect_uri: callback(request),
    response_type: "code",
    scope: SCOPE,
    access_type: "offline",
    prompt: "consent", // else Google leaves out the refresh token from the second time on
    state: await stateOf(env, session),
  });
  return url.href;
}

async function askToken(env, fields) {
  const res = await fetch("https://oauth2.googleapis.com/token", {
    method: "POST",
    body: new URLSearchParams({ client_id: env.GOOGLE_CLIENT_ID, client_secret: env.GOOGLE_CLIENT_SECRET, ...fields }),
  });
  const answer = await res.json().catch(() => ({}));
  return res.ok ? answer : { error: answer.error || `http ${res.status}` };
}

// Takes Google's answer in. Returns "ok", or why not: "no" (the user said no, or an answer to no question of theirs),
// "scope" (they unticked Drive), "error".
export async function connect(env, request, session, user) {
  const asked = new URL(request.url).searchParams;
  if (!asked.get("code") || asked.get("state") !== (await stateOf(env, session))) return "no";
  const token = await askToken(env, { grant_type: "authorization_code", code: asked.get("code"), redirect_uri: callback(request) });
  if (!token.refresh_token) return "error";
  if (!String(token.scope).split(" ").includes(SCOPE)) return "scope";
  const folder = await makeFolder(token.access_token, user.id);
  if (!folder) return "error";
  await env.DB.prepare(
    `INSERT INTO google_accounts (user_id, refresh_token, access_token, expires, folder_id, state, created) VALUES (?1, ?2, ?3, ?4, ?5, 'on', ?6)
     ON CONFLICT (user_id) DO UPDATE SET refresh_token = ?2, access_token = ?3, expires = ?4, folder_id = ?5, state = 'on'`,
  )
    .bind(user.id, await seal(env, token.refresh_token), await seal(env, token.access_token), Date.now() + token.expires_in * 1000, folder, Date.now())
    .run();
  return "ok";
}

// The folder made before in this Drive, or a new one. It is told by its mark, so the user may rename or move it.
async function makeFolder(access, userId) {
  const headers = { authorization: `Bearer ${access}` };
  const q = `trashed = false and appProperties has { key='ycstudio' and value='${userId}' } and mimeType = 'application/vnd.google-apps.folder'`;
  const found = await fetch(`${FILES}?${new URLSearchParams({ q, fields: "files(id)", pageSize: "1" })}`, { headers });
  if (!found.ok) return null;
  const { files } = await found.json();
  if (files.length) return files[0].id;
  const made = await fetch(`${FILES}?fields=id`, {
    method: "POST",
    headers: { ...headers, "content-type": "application/json" },
    body: JSON.stringify({ name: FOLDER, mimeType: "application/vnd.google-apps.folder", appProperties: { ycstudio: userId } }),
  });
  return made.ok ? (await made.json()).id : null;
}

export async function account(env, userId) {
  if (!configured(env)) return null;
  return env.DB.prepare("SELECT * FROM google_accounts WHERE user_id = ?").bind(userId).first();
}

// `row`'s access token, a new one when it is about to end. Null when the user took the access back (or a testing app's
// week is over): the account is then `lost` until they connect again.
async function accessToken(env, row) {
  if (row.expires > Date.now() + 60_000) {
    // A sealed token that does not open was sealed with an earlier client secret.
    const kept = await open(env, row.access_token).catch(() => null);
    if (kept) return kept;
  }
  const refresh = await open(env, row.refresh_token).catch(() => null);
  const token = refresh ? await askToken(env, { grant_type: "refresh_token", refresh_token: refresh }) : { error: "invalid_grant" };
  if (token.error) {
    if (token.error === "invalid_grant") await env.DB.prepare("UPDATE google_accounts SET state = 'lost' WHERE user_id = ?").bind(row.user_id).run();
    return null;
  }
  await env.DB.prepare("UPDATE google_accounts SET access_token = ?, expires = ? WHERE user_id = ?")
    .bind(await seal(env, token.access_token), Date.now() + token.expires_in * 1000, row.user_id)
    .run();
  return token.access_token;
}

// Puts part `idx` of the sound `hash` in the Drive of `row`, checked against what Google says it holds. Returns the
// file's id, or null when it could not.
export async function putPart(env, row, hash, idx, bytes) {
  const access = await accessToken(env, row);
  if (!access) return null;
  const boundary = `yc${crypto.randomUUID()}`;
  const about = JSON.stringify({ name: `${hash}.${idx}`, parents: [row.folder_id], mimeType: "application/octet-stream" });
  const res = await fetch("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart&fields=id,sha256Checksum", {
    method: "POST",
    headers: { authorization: `Bearer ${access}`, "content-type": `multipart/related; boundary=${boundary}` },
    body: new Blob([
      `--${boundary}\r\ncontent-type: application/json; charset=UTF-8\r\n\r\n${about}\r\n--${boundary}\r\ncontent-type: application/octet-stream\r\n\r\n`,
      bytes,
      `\r\n--${boundary}--`,
    ]),
  });
  if (!res.ok) {
    const why = await res.text();
    console.error("drive upload", res.status, why.slice(0, 300));
    // The folder was deleted: the next connect makes another.
    if (res.status === 404) await env.DB.prepare("UPDATE google_accounts SET state = 'lost' WHERE user_id = ?").bind(row.user_id).run();
    if (why.includes("storageQuotaExceeded")) await env.DB.prepare("UPDATE google_accounts SET state = 'full' WHERE user_id = ?").bind(row.user_id).run();
    return null;
  }
  const file = await res.json();
  return file.sha256Checksum === hex(await crypto.subtle.digest("SHA-256", bytes)) ? file.id : null;
}

// The bytes of a part kept in a Drive, as they come; null when they are not there any more or its owner took the access
// back. Throws `busy` when Google asks to wait.
export async function getPart(env, part) {
  const row = await account(env, part.user_id);
  const access = row && (await accessToken(env, row));
  if (!access) return null;
  const res = await fetch(`${FILES}/${part.file_id}?alt=media`, { headers: { authorization: `Bearer ${access}` } });
  if (res.ok) return res;
  await res.body?.cancel();
  if (res.status === 429 || res.status === 403 || res.status >= 500) throw Object.assign(new Error("busy"), { busy: true });
  return null;
}

// The folder `path` ("Sonidos/Kit/Kicks") inside the folder of `row`, made if it is not there yet; null when Google did
// not answer. Its id is asked for and written down first, so steps at the same time make one folder and not two.
async function folderAt(env, row, access, path) {
  let parent = row.folder_id;
  const names = path.split("/");
  for (let depth = 1; depth <= names.length; depth++) {
    const at = [row.user_id, row.folder_id, names.slice(0, depth).join("/")];
    const known = () => env.DB.prepare("SELECT id, made FROM drive_folders WHERE user_id = ? AND root = ? AND path = ?").bind(...at).first();
    let folder = await known();
    if (!folder) {
      const res = await fetch(`${FILES}/generateIds?count=1&space=drive`, { headers: { authorization: `Bearer ${access}` } });
      if (!res.ok) return null;
      const [id] = (await res.json()).ids;
      await env.DB.prepare("INSERT OR IGNORE INTO drive_folders (user_id, root, path, id) VALUES (?, ?, ?, ?)").bind(...at, id).run();
      folder = await known();
      if (!folder) return null;
    }
    if (!folder.made) {
      const res = await fetch(`${FILES}?fields=id`, {
        method: "POST",
        headers: { authorization: `Bearer ${access}`, "content-type": "application/json" },
        body: JSON.stringify({ id: folder.id, name: names[depth - 1], parents: [parent], mimeType: "application/vnd.google-apps.folder" }),
      });
      await res.body?.cancel();
      // 409: another step made it just now.
      if (!res.ok && res.status !== 409) return null;
      await env.DB.prepare("UPDATE drive_folders SET made = 1 WHERE user_id = ? AND root = ? AND path = ?").bind(...at).run();
    }
    parent = folder.id;
  }
  return parent;
}

// Gives the file of a part its name and its folder. The file stays the same one, so what plays it finds it as before.
// "ok" once Google says it is there, "gone" for a file the user deleted, null to try again.
export async function placePart(env, row, fileId, dir, name) {
  const access = await accessToken(env, row);
  const folder = access && (await folderAt(env, row, access, dir));
  if (!folder) return null;
  const headers = { authorization: `Bearer ${access}` };
  const now = await fetch(`${FILES}/${fileId}?fields=parents,explicitlyTrashed`, { headers });
  if (now.status === 404) return "gone";
  if (!now.ok) return null;
  const { parents, explicitlyTrashed } = await now.json();
  if (explicitlyTrashed) return "gone";
  const old = (parents ?? []).filter((id) => id !== folder);
  const query = new URLSearchParams({ fields: "id,trashed", addParents: folder });
  if (old.length) query.set("removeParents", old.join(","));
  const res = await fetch(`${FILES}/${fileId}?${query}`, {
    method: "PATCH",
    headers: { ...headers, "content-type": "application/json" },
    body: JSON.stringify({ name }),
  });
  const file = res.ok ? await res.json() : null;
  if (file && !file.trashed) return "ok";
  // The user deleted the folder in their Drive: the next try makes it again.
  if (file || res.status === 404) await env.DB.prepare("DELETE FROM drive_folders WHERE user_id = ?1 AND (path = ?2 OR instr(?2, path || '/') = 1)").bind(row.user_id, dir).run();
  return null;
}

// Deletes the file of a part for good, past the Drive's trash. True once it is not there.
export async function deletePart(env, row, fileId) {
  const access = await accessToken(env, row);
  if (!access) return false;
  const res = await fetch(`${FILES}/${fileId}`, { method: "DELETE", headers: { authorization: `Bearer ${access}` } });
  await res.body?.cancel();
  return res.ok || res.status === 404;
}

export async function room(env, row) {
  const access = await accessToken(env, row);
  const res = access && (await fetch("https://www.googleapis.com/drive/v3/about?fields=storageQuota", { headers: { authorization: `Bearer ${access}` } }));
  if (!res || !res.ok) return null;
  const { storageQuota: q } = await res.json();
  return { used: Number(q.usage), limit: q.limit ? Number(q.limit) : null };
}

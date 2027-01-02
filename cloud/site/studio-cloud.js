// The editor under the cloud library: `studio.html?song=<id>` opens that song from the cloud, and every save and
// autosave goes back to it (`globalThis.ycstudioCloud`, which the app calls; see src/project_files/web.rs). A song the
// editor saves under another name (Save New, another song opened inside the editor) becomes a new cloud song in the
// same folder.
(() => {
  const params = new URLSearchParams(location.search);
  let songId = params.get("song");
  const folder = params.get("folder");
  let readOnly = false;
  // A plugin opened from the library to play it (`?plugin=<id>`, no song): nothing is saved until `Guardar canción`.
  let trying = !songId && params.has("plugin");
  let tried = null; // the newest autosave, held back meanwhile
  let triedName = params.get("name") || ""; // the plugin's preset, for the song made of it, or the name given to a new song
  const known = new Map(); // file name in the editor, without its extension → cloud song id
  const key = (name) => (name ? ycLib.stem(name) : name);
  let songName = null; // the name it has in the library
  let boundName = null; // the editor's file name for `songId`, once known
  // Whether the editor has the song of `songId`. Until then what it holds is its empty song: saved, it would take the
  // place of the one still coming, or of the one that did not open.
  let songOpen = !songId;
  let toldFull; // `full`: whether the song that opens has anything in it
  const full = new Promise((resolve) => (toldFull = resolve));

  // ---- No page zoom ----
  // The editor zooms its own views; Safari's pinch and double-tap zoom only blow the page up with no way back.
  // Safari ignores user-scalable=no, so its gesture events are cancelled too.
  const viewport = document.querySelector('meta[name="viewport"]');
  if (viewport) viewport.content = "width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover";
  for (const type of ["gesturestart", "gesturechange", "gestureend"]) document.addEventListener(type, (e) => e.preventDefault(), { passive: false });
  document.addEventListener("touchmove", (e) => e.scale !== undefined && e.scale !== 1 && e.preventDefault(), { passive: false });
  document.addEventListener("dblclick", (e) => e.preventDefault(), { passive: false });
  document.documentElement.style.touchAction = "none";

  // ---- A lighter canvas ----
  // The editor smooths its own edges, but its WebGL canvas asks for none of the browser's options, whose default is 4
  // samples for each pixel, and a depth buffer: a phone fills several times what it shows, each frame.
  const getContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (type, options) {
    return getContext.call(this, type, /^webgl/.test(type) ? { antialias: false, depth: false, ...options } : options);
  };

  // ---- The bar's status and the way back to the library (studio-bar.js) ----
  let statusTimer = 0;
  const setStatus = (text, err = false) => {
    const el = ycBar.status;
    el.textContent = text;
    el.title = text;
    el.className = err ? "err" : text.endsWith("✓") ? "ok" : "";
    clearTimeout(statusTimer);
    // What was done is told for a moment; that the song is saved, always. Errors and work under way stay.
    if (!err && text.endsWith("✓")) statusTimer = setTimeout(() => (el.textContent = "Guardado ✓"), 2500);
  };
  addEventListener("DOMContentLoaded", () => {
    const keep = document.getElementById("yc-keep");
    keep.hidden = !trying;
    keep.addEventListener("click", () => {
      if (!tried) return;
      keepTrying();
      queue(tried);
    });
    document.getElementById("yc-back").addEventListener("click", async (e) => {
      e.preventDefault();
      if (going) return;
      going = true;
      setStatus("Guardando…");
      // Nothing of the studio sounds on the way out.
      if (songOpen && globalThis.ycStudio) await Promise.race([ycPanels.act({ do: "stop" }).catch(() => {}), new Promise((r) => setTimeout(r, 1500))]);
      // The last edits too, which would save themselves in a moment.
      const stays = await ycLive.leave();
      if (songOpen && globalThis.ycPanels) await ycPanels.settle();
      if (unsaved) queue(unsaved);
      await flush();
      // Not saved: leaving loses it, so only a second tap does.
      if (unsaved && !leaving) {
        leaving = true;
        going = false;
        return setStatus("No se guardó. Toca otra vez para salir así", true);
      }
      leaving = true;
      const to = await left(stays);
      gone = true;
      location.href = to;
    });
  });
  let going = false; // on the way out
  let gone = false; // out: this page is over
  let changed = false; // this visit saved something that no version has yet
  let met = false; // somebody else was in, who may have saved and left
  ycLive.listen((s) => (met ||= s.here.length > 1));
  // Closed without the way back (the tab, another address): with all of it in the cloud, that is leaving too. With
  // something still on its way no version is made, and the library asks.
  addEventListener("pagehide", () => {
    if (gone || !changed || !songId || !songOpen || readOnly || away || trying || running || waiting || unsaved || ycLive.status.here.length > 1) return;
    changed = false;
    fetch(`api/songs/${encodeURIComponent(songId)}/versions`, { method: "POST", credentials: "same-origin", keepalive: true, headers: { "content-type": "application/json" }, body: "{}" }).catch(() => {});
  });
  // Brought back as it was by the phone's own back: what it shows is from before it was left.
  addEventListener("pageshow", (e) => e.persisted && gone && location.reload());
  let currentFolder = folder;
  // Leaving makes the version of what changed, if nobody stays inside; the song's page shows it.
  async function left(stays) {
    if (!songId || away || !songOpen) return "./";
    const page = `./?project=${encodeURIComponent(songId)}`;
    // Looked at and left as it was: what there was stays the current one.
    if (readOnly || (!changed && !met)) return page;
    setStatus("Creando la versión…");
    if (!stays) await api(`songs/${encodeURIComponent(songId)}/versions`, { method: "POST", headers: { "content-type": "application/json" }, body: "{}" }).catch((err) => console.warn("version:", err.message));
    return `${page}&left=1`;
  }
  // What was only being tried is a song from now on.
  function keepTrying() {
    trying = false;
    document.getElementById("yc-keep").hidden = true;
  }

  let driveOnly = null; // signed out, but with the user's Drive (functions/_google.js, the pass)
  async function api(path, init = {}) {
    let res;
    // A save cut half way by the server (an error without its words) is asked for again: it is not the cloud away.
    for (const wait of [1000, 3000, 0]) {
      res = await fetch(`api/${path}`, { credentials: "same-origin", ...init });
      if (!wait || res.status < 500 || init.method === "POST" || res.headers.get("content-type")?.includes("json")) break;
      await new Promise((r) => setTimeout(r, wait));
    }
    if (res.status === 401) {
      // In with the Drive alone: the same as with the cloud away.
      driveOnly ??= await ycLib.away("me").then(() => true, () => false);
      if (driveOnly) throw Object.assign(new Error("Entraste solo con tu Google Drive"), { status: 503 });
      location.href = "./";
      throw new Error("Inicia sesión");
    }
    if (!res.ok) {
      let msg = `Error ${res.status}`;
      try {
        msg = (await res.json()).error || msg;
      } catch {}
      throw Object.assign(new Error(msg), { status: res.status });
    }
    return res;
  }

  // The cloud song a save of the editor's file `name` goes to, made with `create(name)` when there is none.
  async function target(name, create = createSong) {
    if (!name) name = boundName;
    if (name && known.has(key(name))) return known.get(key(name));
    if (songId && !boundName) {
      if (name) {
        boundName = name;
        known.set(key(name), songId);
      }
      return songId;
    }
    songId = await create(name);
    readOnly = false;
    boundName = name;
    if (name) known.set(key(name), songId);
    history.replaceState(null, "", `?song=${encodeURIComponent(songId)}`);
    return songId;
  }

  async function createSong(name) {
    const res = await api("songs", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: (titled(name) && name) || triedName || ycLib.untitled(), folder: currentFolder, ext: (name || "").split(".").pop() || "flm" }),
    });
    return (await res.json()).song.id;
  }

  // The editor's untitled names ("New Song (2).flm") keep the name the song has in the library.
  const titled = (name) => name && !/^New Song( \(\d+\))?\.flm$/.test(name);

  // `sounds`: the list that goes with these bytes, where it is not what the editor last said.
  async function upload({ name, bytes, sounds }) {
    if (readOnly) throw new Error("Esta canción es solo para ver: guárdala con otro nombre para tener tu copia");
    const id = await target(name);
    const manifest = await soundsManifest(sounds);
    const res = await api(`songs/${encodeURIComponent(id)}/file`, {
      method: "PUT",
      headers: { "content-type": "application/octet-stream", ...(titled(name) ? { "x-file-name": encodeURIComponent(name) } : {}), ...(ycLive.status.live ? { "x-live": ycLive.status.live } : {}) },
      body: bytes,
    });
    versions.set(id, (await res.json()).song?.updated);
    if (manifest) {
      await api(`songs/${encodeURIComponent(id)}/sounds`, {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ sounds: manifest }),
      });
    }
    await copies("readwrite", (s) => s.delete(id)).catch(() => {});
  }

  // ---- What the cloud did not take ----
  // A song whose save failed is kept in the browser until one gets through, so closing the page does not lose it:
  // { id, name, bytes, sounds, files, base, at }, `base` the version in the cloud that it was made from.
  const versions = new Map(); // cloud song id → when its file there is from
  async function copies(mode, act) {
    const db = await new Promise((resolve, reject) => {
      const req = indexedDB.open("yc-unsaved", 1);
      req.onupgradeneeded = () => req.result.createObjectStore("songs", { keyPath: "id" });
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    try {
      return await new Promise((resolve, reject) => {
        const tx = db.transaction("songs", mode);
        const req = act(tx.objectStore("songs"));
        tx.oncomplete = () => resolve(req.result);
        tx.onerror = tx.onabort = () => reject(tx.error);
      });
    } finally {
      db.close();
    }
  }
  async function keepCopy({ name, bytes, sounds }) {
    const id = known.get(key(name || boundName)) || (boundName ? null : songId);
    if (!id || readOnly) return;
    const copy = { id, name, bytes, sounds: sounds || listed(), files: [...unsent.values()], base: visits.has(id) ? Number(visits.get(id).base.split(",").at(-1)) : versions.get(id), at: Date.now() };
    await copies("readwrite", (s) => s.put(copy)).catch(() => {});
  }

  // ---- The cloud away: songs in the user's own Drive (functions/_songs.js) ----
  // While its database does not answer, saves go to the Drive, and the database takes them in once it is back
  // (`comeBack` here, or the library in any browser).
  let away = false;
  let backAt = 0; // when to ask again whether it is back
  const BACK_MS = 5 * 60_000;
  const visits = new Map(); // song id → { by, base, fresh, name }: what its saves away go on from
  const driveFiles = new Map(); // SHA-256 → { size, files }, for the sounds whose Drive files are known
  let openedSounds = null; // the list the song opened with
  let lost = []; // those of them that could not be brought: the song keeps them
  const isAway = (err) => !err.status || err.status >= 500;

  async function awaySong(id) {
    const { song } = await (await ycLib.away(`songs/${encodeURIComponent(id)}`)).json();
    for (const s of song.sounds) if (s.files.length) driveFiles.set(s.hash, s);
    return song;
  }
  async function saveAway({ name, bytes, sounds }) {
    if (readOnly) throw new Error("Esta canción es solo para ver");
    const id = await target(name, async () => {
      const id = crypto.randomUUID();
      // Not a song yet if there is no Drive to keep it in.
      await awaySong(id).catch((err) => {
        if (err.status !== 404) throw err;
      });
      visits.set(id, { by: crypto.randomUUID(), base: "", fresh: 1, name: titled(name) ? ycLib.stem(name) : triedName || ycLib.untitled() });
      return id;
    });
    let visit = visits.get(id);
    if (!visit) {
      const there = await awaySong(id).catch((err) => {
        if (err.status !== 404) throw err;
      });
      visit = { by: crypto.randomUUID(), base: String(versions.get(id) ?? there?.base ?? ""), fresh: "", name: there?.name ?? songName ?? "Canción" };
      visits.set(id, visit);
    }
    await soundsDone;
    for (const f of [...unsent.values()]) if (!driveFiles.has(f.hash)) driveFiles.set(f.hash, { size: f.bytes.length, files: await ycLib.awayUpload(f) });
    const list = (sounds || listed() || openedSounds || []).map(({ path, hash }) => ({ path, hash, size: driveFiles.get(hash)?.size ?? 0, files: driveFiles.get(hash)?.files ?? [] }));
    if (titled(name)) visit.name = ycLib.stem(name);
    const head = new TextEncoder().encode(JSON.stringify(list));
    const query = new URLSearchParams({ list: head.length, by: visit.by, base: visit.base, fresh: visit.fresh, name: visit.name, dir: currentFolder ?? "" });
    const { updated } = await (await ycLib.away(`songs/${encodeURIComponent(id)}?${query}`, { method: "PUT", body: new Blob([head, bytes]) })).json();
    visit.base = `${visit.base.split(",")[0]},${updated}`;
    if (!away) backAt = Date.now() + BACK_MS;
    away = true;
    await copies("readwrite", (s) => s.delete(id)).catch(() => {});
  }
  // Asks the database to take in what was saved away. Stays `away` while it does not answer.
  async function comeBack() {
    let said;
    backAt = Date.now() + BACK_MS;
    try {
      for (const [id, visit] of visits) {
        const { brought } = await (await api(`drive-songs?song=${encodeURIComponent(id)}`, { method: "POST" })).json();
        const copy = brought.find((b) => b.copy)?.copy;
        // It changed there meanwhile: what is open here goes on as a song of its own.
        if (copy) {
          for (const [name, song] of known) if (song === id) known.set(name, copy);
          if (songId === id) songId = copy;
          history.replaceState(null, "", `?song=${encodeURIComponent(songId)}`);
          said = "La canción cambió en otro lado: esta es ahora una copia tuya";
        }
        const { song } = await (await api(`songs/${encodeURIComponent(copy || id)}`)).json();
        // Google may take a moment to find a file just made.
        if (!brought.length && song.updated < Number(visit.base.split(",").at(-1))) return;
        versions.set(song.id, song.updated);
        // Its sounds are in the database's list now.
        for (const s of song.sounds) unsent.delete(s.hash);
        visits.delete(id);
      }
    } catch (err) {
      if (!isAway(err)) setStatus(`La nube volvió, pero no tomó la canción: ${err.message}. Sigue en tu Drive.`, true);
      return;
    }
    away = false;
    return said;
  }

  // ---- The sounds a song plays: hashed, uploaded once, and listed with the song ----
  const pathHash = new Map(); // user-folder path → SHA-256 of its bytes
  let soundPaths = null; // the paths the song plays, as the editor last said
  let soundsDone = Promise.resolve();
  const unsent = new Map(); // SHA-256 → the sound ({ path, bytes, hash }), until the cloud has it
  function takeSounds({ paths, files }) {
    soundPaths = [...paths];
    const fresh = [...files].map((f) => ({ path: f.path, bytes: f.bytes.slice() }));
    const previous = soundsDone;
    soundsDone = (async () => {
      await previous.catch(() => {});
      if (!fresh.length) return;
      const hashed = await Promise.all(fresh.map(async (f) => ({ ...f, hash: await ycLib.sha256(f.bytes) })));
      hashed.forEach((f) => (pathHash.set(f.path, f.hash), unsent.set(f.hash, f)));
      await sendSounds().catch(() => {}); // the save that needs them tries again, and says what failed
    })();
  }
  async function sendSounds() {
    const files = [...unsent.values()];
    if (!files.length) return;
    await ycLib.uploadBlobs(files, (done, total) => setStatus(`Subiendo sonidos ${Math.floor((100 * done) / total)}%`));
    files.forEach((f) => unsent.delete(f.hash));
  }
  const listed = () => soundPaths && [...soundPaths.filter((p) => pathHash.has(p)).map((path) => ({ path, hash: pathHash.get(path) })), ...lost.filter((s) => !soundPaths.includes(s.path) || !pathHash.has(s.path))];
  async function soundsManifest(sounds) {
    if (!sounds && !soundPaths) return null;
    await soundsDone;
    await sendSounds();
    return sounds || listed();
  }

  // The paths of every sound in the user's library (own and shared), for the editor's samples folder; each one's
  // bytes come once it is picked (`fetchSound`): a big kit is more than a phone's tab can hold.
  const libraryHash = new Map(); // path → SHA-256
  const presetPath = new Map(); // a plugin's preset → where the editor lists it
  let usedPath = null; // the plugin's the page was opened with
  // Recorded plugins go in the SoundFont Player's folder, each in one of its own (src/project_files, CLOUD_PLUGINS).
  // One folder for each plugin, with its presets in it.
  const dirOf = (p) => `\u0001plugins/${(p.source || "").replace(/[/\\:\u0000-\u001f]/g, "_").replace(/^[.\s]+/, "").trim() || "Otros"}/${p.folder}`;
  const note = (p) => {
    for (const f of p.files) libraryHash.set(`${dirOf(p)}/${f.path}`, f.hash);
    presetPath.set(p.id, `${dirOf(p)}/${p.main}`);
  };
  const told = (p) => !p.source ? [] : [
    // An .flp whose plugin does not run here plays the copy recorded from it (src/project_files/copies.rs).
    `\u0001source/${p.source}${dirOf(p)}/${p.main}`,
    // The sounds a recording is of: a song whose plugin does not run here finds its preset by them.
    ...(p.states ? [`\u0001sounds/${p.states}${dirOf(p)}/${p.main}`] : []),
  ];
  async function library() {
    const res = await api("sounds/all");
    const { sounds, plugins = [] } = await res.json();
    for (const s of sounds) libraryHash.set(s.path, s.hash);
    for (const p of plugins) note(p);
    const list = [...libraryHash.keys(), ...plugins.flatMap(told)];
    // "Usar en una canción": the editor opens a new song with it on a channel; a reload does not add it again.
    const use = plugins.find((p) => p.id === params.get("plugin"));
    if (use) {
      setStatus(`Bajando ${use.folder}…`);
      usedPath = `${dirOf(use)}/${use.main}`;
      list.push(`\u0001use/${dirOf(use)}/${use.main}`);
      // In a song that has something, the editor waits for it (src/project_files, CLOUD_INTO).
      if (songId && (await full)) list.push("\u0001into");
      if (songId) history.replaceState(null, "", `?song=${encodeURIComponent(songId)}`);
      else triedName = use.folder;
      if (!songId) document.title = `${use.source || use.folder} · YC Studio`;
    }
    return list;
  }
  async function fetchSound(path) {
    const hash = libraryHash.get(path);
    if (!hash) throw new Error("No existe");
    const bytes = await ycLib.getBlob(hash);
    if (path === usedPath) setStatus("");
    return bytes;
  }

  // Autosaves one at a time; only the newest waiting one is sent.
  let running = null;
  let waiting = null;
  let unsaved = null; // the last one that failed, tried again every RETRY_MS
  let retryTimer = 0;
  let leaving = false;
  const RETRY_MS = 60_000;
  function queue(job) {
    waiting = job;
    if (!running) running = drain();
    return running;
  }
  async function drain() {
    while (waiting) {
      const job = waiting;
      waiting = null;
      if (job.bytes) setStatus("Guardando…");
      try {
        await store(job);
      } catch (err) {
        await notSaved(job, err);
      }
    }
    running = null;
  }
  // Saves in the cloud or, while it is away, in the Drive. A job without bytes only asks whether it is back.
  async function store(job) {
    const said = away && Date.now() >= backAt ? await comeBack() : undefined;
    if (!away) {
      try {
        if (job.bytes) {
          await upload(job);
          changed = true;
        }
        return saved(said);
      } catch (err) {
        if (!isAway(err)) throw err;
        await saveAway(job).catch((why) => {
          const how = why.status === 428 ? "Abre la Biblioteca en otra pestaña y entra con tu Google Drive, sin cerrar esta" : why.message;
          throw Object.assign(new Error(`${err.message}. ${how}`), { status: err.status });
        });
      }
    } else if (job.bytes) await saveAway(job);
    saved("Guardado en tu Drive ✓");
    clearTimeout(retryTimer);
    retryTimer = setTimeout(() => waiting || queue({}), BACK_MS);
  }
  function saved(text = "Guardado en la nube ✓") {
    unsaved = null;
    ycLive.saved();
    leaving = false;
    clearTimeout(retryTimer);
    setStatus(text);
  }
  async function notSaved(job, err) {
    unsaved = job;
    await keepCopy(job);
    // No answer, or the server's own trouble: it may pass. Any other answer would be the same again.
    const passes = !err.status || err.status >= 500 || err.status === 429;
    setStatus(`No se guardó: ${err.message}${passes ? ". Se intentará otra vez en un minuto, no cierres la página" : ""}`, true);
    clearTimeout(retryTimer);
    if (passes) retryTimer = setTimeout(() => unsaved && !waiting && queue(unsaved), RETRY_MS);
  }
  const flush = () => running || Promise.resolve();

  globalThis.ycstudioCloud = {
    // The editor's Save (Ctrl+S, PROJECT Save): resolves once in the cloud.
    async save({ name, bytes }) {
      if (!songOpen) throw new Error("La canción todavía no se abrió: recarga la página antes de guardar");
      if (trying) keepTrying();
      if (readOnly) {
        // A save of a song only shared to read becomes the user's own copy.
        readOnly = false;
        songId = null;
        boundName = null;
        known.clear();
        currentFolder = null;
      }
      await flush();
      setStatus("Guardando…");
      const job = { name, bytes: bytes.slice() };
      try {
        await store(job);
      } catch (err) {
        await notSaved(job, err);
        throw err;
      }
      return { name };
    },
    // The user files the song plays (paths) and those new since the last call ({ path, bytes }).
    sounds(request) {
      takeSounds(request);
    },
    library,
    fetchSound,
    // The channel rack's `Beats` button: what the song plays there, and its samples (src/app/beats.rs).
    beats({ state, files }) {
      ycBeats.studio({ state, files: [...files].map((f) => ({ path: f.path, bytes: f.bytes.slice() })), drop: dropFile });
    },
    // What the panels of the page asked, or that one opens (src/app/panels.rs).
    panel: ({ state }) => ycPanels.told(state),
    // A mapped plugin's preset saved on its card, and one deleted there.
    async keepPlugin({ source, name, percent, measured, file, bytes }) {
      try {
        const data = bytes.slice();
        const hash = await ycLib.sha256(data);
        await ycLib.uploadBlobs([{ path: file, bytes: data, hash }], () => {});
        await api("plugins", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ source, name, percent, measured, files: [{ path: file, hash }] }),
        });
        setStatus(`Preset «${name}» guardado en tu cuenta ✓`);
      } catch (err) {
        setStatus(`No se guardó el preset: ${err.message}`, true);
      }
    },
    async dropPlugin({ source, name }) {
      try {
        await api("plugins", {
          method: "DELETE",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ source, name }),
        });
      } catch (err) {
        setStatus(`No se borró el preset: ${err.message}`, true);
      }
    },
    // Edits once they settle.
    autosave({ name, bytes }) {
      if (!songOpen) return;
      if (readOnly) return setStatus("Solo lectura: guarda para tener tu copia", true);
      const job = { name, bytes: bytes.slice() };
      if (trying) tried = job;
      // Another one here saves the song, with this change in it.
      else if (!ycLive.saves) setStatus("Guardado ✓");
      else {
        // The page is going out of sight, maybe for good: kept here too until the cloud has it.
        if (document.hidden) keepCopy(job);
        queue(job);
      }
    },
  };

  addEventListener("beforeunload", (e) => {
    if (running || (unsaved && !leaving)) e.preventDefault();
  });

  // ---- Audio that Safari stopped ----
  // iOS can suspend, interrupt or freeze the page's AudioContext while the editor is quiet (a pause), and the editor
  // never resumes one: Play then shows playing with the playhead still. Every context the page opens is kept here
  // and resumed when it stops, and again on every tap, since Safari may refuse outside one.
  const audio = new Set();
  const live = () => {
    for (const ctx of audio) if (ctx.state === "closed") audio.delete(ctx);
    return [...audio];
  };
  const wake = (ctx) => (ctx.state === "running" ? Promise.resolve() : ctx.resume().catch(() => {}));
  for (const name of ["AudioContext", "webkitAudioContext"]) {
    const Native = window[name];
    if (!Native) continue;
    window[name] = class extends Native {
      constructor(...args) {
        super(...args);
        audio.add(this);
        let last = 0;
        this.addEventListener("statechange", () => {
          // At most once a second, so a phone call that keeps the audio is not fought over.
          if (document.hidden || this.state === "running" || this.state === "closed" || Date.now() - last < 1000) return;
          last = Date.now();
          wake(this);
        });
      }
    };
  }
  let checking = false;
  let stuck = false; // the last taps did not start the audio
  const later = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const runs = async (ctx) => {
    const before = ctx.currentTime;
    // A phone can take a second to start its audio.
    for (let i = 0; i < 5; i++) {
      await later(300);
      if (ctx.state === "closed" || ctx.currentTime !== before) return true;
    }
    return false;
  };
  async function wakeAudio() {
    const all = live();
    // A call, or another app, holds the phone's audio: a session that mixes with it may still sound. Not while the
    // microphone is open, which needs its own (web_input.js), and only here, inside the tap.
    if (stuck && navigator.audioSession && navigator.audioSession.type !== "play-and-record") {
      try {
        navigator.audioSession.type = "ambient";
      } catch {}
    }
    all.forEach(wake);
    if (checking || !all.length) return;
    checking = true;
    try {
      for (const ctx of all) {
        if (await runs(ctx)) {
          if (stuck) setStatus("Audio listo ✓");
          stuck = false;
          continue;
        }
        // "running" with its clock still: only a suspend and resume restarts it.
        if (ctx.state === "running") await Promise.race([ctx.suspend().catch(() => {}), later(500)]);
        // Whatever its state says: a suspend still under way would land after a resume left out.
        ctx.resume().catch(() => {});
        if ((await runs(ctx)) || document.hidden) continue;
        setStatus(stuck ? "Sin audio: cuelga la llamada y recarga" : "Sin audio: toca otra vez", true);
        stuck = true;
      }
    } finally {
      checking = false;
    }
  }
  // On the window, capturing: before the editor's own listeners, which stop some of these events.
  for (const type of ["pointerup", "touchend", "keydown"]) addEventListener(type, wakeAudio, { capture: true, passive: true });
  document.addEventListener("visibilitychange", () => document.hidden || live().forEach(wake));

  // ---- Loading and errors, shown in the pill (a blank editor otherwise says nothing on a phone) ----
  let started = false;
  const t0 = Date.now();
  const cut = (why) => (/Load failed|Failed to fetch|network error|network connection|importing a module|dynamically imported/i.test(why) ? "Se cortó la conexión. Recarga la página" : `Error: ${why}`);
  addEventListener("error", (e) => setStatus(cut(e.message || e.type), true));
  addEventListener("unhandledrejection", (e) => setStatus(cut(String(e.reason?.message || e.reason)), true));
  const consoleError = console.error;
  console.error = (...args) => {
    if (!started) setStatus(cut(args.map(String).join(" ").slice(0, 140)), true);
    consoleError.apply(console, args);
  };
  addEventListener("DOMContentLoaded", () => {
    const tick = () => {
      if (started) return;
      const canvas = document.getElementById("the_canvas_id");
      if (canvas && canvas.width !== 300 && canvas.width > 0) {
        started = true;
        if (/^Cargando/.test(ycBar.status.textContent)) setStatus(songId ? "Listo" : trying ? "" : "Listo");
        return;
      }
      if (!ycBar.status.classList.contains("err")) setStatus(`Cargando editor… ${Math.round((Date.now() - t0) / 1000)} s`);
      setTimeout(tick, 1000);
    };
    tick();
  });

  // ---- What goes in a song (panels.js) ----
  const json = async (path, init = {}) => {
    const { json: sent, ...rest } = init;
    const res = await api(path, sent === undefined ? init : { method: "POST", ...rest, headers: { "content-type": "application/json" }, body: JSON.stringify(sent) });
    return res.json();
  };
  ycPanels.start({
    api: json, toast: (text) => ycBar.toast(text), user: () => ({}), drop: dropFile,
    act(ask) {
      if (!globalThis.ycStudio) return setStatus("El editor todavía está abriendo");
      if (!songOpen) return setStatus("Tu canción todavía está abriendo");
      ycStudio.act(ask);
    },
    // A plugin's sound that the Mac recorded for this song (mac-window.js): in the account, and the song plays it.
    async recorded({ source, identity, state, name, effects }, { text, folder, sample, bytes }, act) {
      // Its full recording, with the effects, is known by the sound: this one only by its name.
      if (effects && ycMac.paired) state = null;
      name = name.replace(/[/\\:*?"<>|\u0000-\u001f\u007f]/g, "_").replace(/^[.\s]+/, "").slice(0, 80).trim() || "Preset";
      // Another sound of the same name is another one.
      const taken = (folder) => libraryHash.has(`${dirOf({ source, folder })}/${folder}.sfz`);
      const first = name;
      for (let n = 2; taken(name); n++) name = `${first} ${n}`;
      const files = [{ path: `${name}.sfz`, bytes: new TextEncoder().encode(text.replaceAll(folder, name)) }, { path: `${name}/${sample}`, bytes }];
      for (const f of files) f.hash = await ycLib.sha256(f.bytes);
      await ycLib.uploadBlobs(files, () => {});
      const list = files.map(({ path, hash }) => ({ path, hash }));
      const { plugin } = await json("plugins", { json: { source, name, identity, itself: true, state, files: list } });
      const p = { id: plugin.id, folder: name, source, states: state, main: files[0].path, files: list };
      note(p);
      await act({ do: "recorded", modules: [...list.map((f) => `${dirOf(p)}/${f.path}`), ...told(p)] });
    },
    async add(p, channel, act) {
      if (!presetPath.has(p.id)) throw new Error("Ese preset todavía se está bajando. Intenta otra vez.");
      await act({ do: "plugin", path: presetPath.get(p.id), channel });
    },
  });
  // The library sent here to record, or with a voice preset for the song (`new`: to make one).
  async function wanted() {
    const [mic, preset] = [params.has("mic"), params.get("voice")];
    if (readOnly || (!mic && !preset)) return;
    history.replaceState(null, "", `?song=${encodeURIComponent(songId)}`);
    await editorReady();
    await new Promise((resolve) => setTimeout(resolve, 1500));
    if (mic) await ycPanels.act({ do: "track", kind: "voice" });
    else await ycPanels.open("voice", null, preset);
  }

  // ---- Opening the song: a drop of its file on the editor, once the editor listens ----
  async function open() {
    if (!songId) return;
    try {
      await openIt();
      if (songOpen && !readOnly && !away) meet().catch((err) => console.warn("live:", err.message));
      if (songOpen) wanted();
    } catch (err) {
      toldFull(true);
      setStatus(`No se abrió: ${err.message}. Tu canción sigue guardada: recarga la página`, true);
    }
  }
  // Those with this song open now edit it together.
  async function meet() {
    const path = `songs/${encodeURIComponent(songId)}`;
    const [{ user }, { people }, { room }] = await Promise.all([json("me"), json(`${path}/people`), json(`${path}/room`)]);
    const mine = people.find((p) => p.owner)?.username === user.username;
    const copy = async () => {
      const link = json(`${path}/link`, { method: "PUT", json: { on: true } }).then((l) => `${location.origin}/?join=${l.link}`);
      // Asked for in the tap: Safari does not let the clipboard wait for the network otherwise.
      try {
        if (globalThis.ClipboardItem) await navigator.clipboard.write([new ClipboardItem({ "text/plain": link.then((t) => new Blob([t], { type: "text/plain" })) })]);
        else await navigator.clipboard.writeText(await link);
        ycBar.toast("Enlace copiado ✓");
      } catch (err) {
        ycBar.toast(await link.then((t) => t, () => err.message));
      }
    };
    ycBar.who(user, Object.fromEntries(people.map((p) => [p.username, p.photo])), mine ? copy : null);
    // The dropped file is in the editor once it has drawn it.
    await editorReady();
    await new Promise((resolve) => setTimeout(resolve, 1500));
    await ycLive.start(room, user.username);
  }
  async function openIt() {
    const { meta, file: projectFile } = await openMeta();
    openedSounds = meta.sounds;
    songName = meta.name;
    const copy = meta.access === "read" ? null : await unsavedCopy(meta);
    readOnly = meta.access === "read";
    currentFolder = meta.access === "own" ? meta.folder_id : currentFolder;
    document.title = `${meta.name} · YC Studio`;
    ycBar.song(meta.name);
    ycBar.reading(readOnly);
    toldFull(Boolean(meta.size || copy));
    if (!meta.size && !copy) {
      songOpen = true;
      const beat = params.get("beat");
      const beatName = params.get("beatname");
      if (beat && beatName && !readOnly) {
        // "Canción desde un beat": the beat, dropped on the new song, becomes an audio track's clip at bar 1.
        // The URL forgets it first, so a reload does not add it twice.
        history.replaceState(null, "", `?song=${encodeURIComponent(songId)}`);
        setStatus("Bajando el beat…");
        const data = await ycLib.getBlob(beat);
        await editorReady();
        dropFile(new File([data], beatName.replace(/[\/\\]/g, "_"), { type: "application/octet-stream" }));
        setStatus("Beat listo ✓");
        return;
      }
      // A beat the library's Beats sent here.
      if (await putBeat()) return;
      if (started) setStatus(readOnly ? "Solo lectura" : "Listo");
      return;
    }
    const bytes = copy ? copy.bytes : new Uint8Array(await (await projectFile()).arrayBuffer());
    if (copy) {
      meta.ext = "flm"; // what the editor saves
      meta.sounds = copy.sounds || meta.sounds;
      copy.files.forEach((f) => (pathHash.set(f.path, f.hash), unsent.set(f.hash, f)));
    }
    let name = `${meta.name}.${meta.ext}`;
    let file = new File([bytes], name, { type: "application/octet-stream" });
    // A song with its sounds opens as a ZIP of both: the editor puts the sounds in `Unzipped songs/<name>/` and the
    // song plays them from there.
    if (meta.sounds?.length && meta.ext !== "zip") {
      let done = 0;
      const own = `Unzipped songs/${meta.name}/`;
      const sounds = await ycLib.each(meta.sounds, 6, async (s) => {
        const data = unsent.get(s.hash)?.bytes || (away ? await awayBytes(s) : await ycLib.getBlob(s.hash));
        if (!data) return;
        setStatus(`Bajando sonidos ${++done}/${meta.sounds.length}…`);
        // Paths already inside this song's own folder go back to where the ZIP puts them.
        const path = s.path.startsWith(own) ? s.path.slice(own.length) : s.path;
        return { path, bytes: data };
      });
      const songPath = `${meta.name}.${meta.ext}`;
      name = `${meta.name}.zip`;
      file = new File([ycLib.writeZip([{ path: songPath, bytes }, ...sounds.filter(Boolean)])], name, { type: "application/zip" });
    }
    boundName = name;
    known.set(key(name), songId);
    await editorReady();
    dropFile(file);
    songOpen = true;
    if (copy) queue({ name: copy.name, bytes, sounds: copy.sounds });
    if (recovered) setStatus("Recuperamos tus cambios sin guardar. La otra quedó en el historial de versiones ✓");
    if ((await putBeat(true)) || copy) return;
    if (lost.length) return setStatus(`Faltan ${lost.length} sonidos: ${lost.length === 1 ? "no está" : "no están"} en tu Drive. Vuelven con la nube.`, true);
    setStatus(readOnly ? "Solo lectura" : away ? "Abierta de tu Drive ✓" : "Guardado en la nube ✓");
  }

  // A beat the library's Beats sent to this song (`into`: one that has something, whose file was just dropped). What
  // fails is said and the beat stays, for a reload to try again; the song is as it was.
  async function putBeat(into = false) {
    const sent = readOnly ? null : await ycBeats.handed(songId, into);
    if (!sent) return false;
    try {
      setStatus(`Poniendo «${sent.name}»…`);
      await editorReady();
      await sent.drop(dropFile);
      sent.done();
      setStatus("Beat listo ✓");
    } catch (err) {
      setStatus(`El beat no entró: ${err.message}. Tu canción está igual; recarga para intentarlo otra vez`, true);
    }
    return true;
  }

  // What the song is and how to read its project: from the cloud, else from the user's Drive, else this browser's copy.
  async function openMeta() {
    const path = `songs/${encodeURIComponent(songId)}`;
    const read = async () => (await (await api(path)).json()).song;
    try {
      // What was saved with the cloud away comes in first.
      const back = api(`drive-songs?song=${encodeURIComponent(songId)}`, { method: "POST", signal: AbortSignal.timeout?.(6000) }).then((res) => res.json()).catch(() => ({ brought: [] }));
      let meta = await read();
      const { brought } = await back;
      if (brought.length) meta = await read();
      versions.set(songId, meta.updated);
      return { meta, file: () => api(`${path}/file`) };
    } catch (err) {
      if (!isAway(err)) throw err;
      away = true;
      backAt = Date.now() + BACK_MS;
      try {
        const song = await awaySong(songId);
        visits.set(songId, { by: song.by || crypto.randomUUID(), base: song.base, fresh: song.fresh ? 1 : "", name: song.name });
        return { meta: { ...song, access: "own", seen: [song.updated, ...song.base.split(",").map(Number)] }, file: () => ycLib.away(`files/${song.file}`) };
      } catch (why) {
        const copy = await copies("readonly", (s) => s.get(songId)).catch(() => null);
        if (!copy) throw why.status === 428 ? new Error(`${err.message}. Vuelve a la Biblioteca y entra con tu Google Drive`) : why;
        return { meta: { id: songId, name: ycLib.stem(copy.name || "Canción"), ext: "flm", access: "own", size: copy.bytes.length, updated: copy.base, sounds: copy.sounds || [] } };
      }
    }
  }
  // A sound of the song from the Drive; one that is not there stays in the song's list (`lost`).
  async function awayBytes(s) {
    const data = s.files?.length ? await ycLib.awaySound(s.files).catch(() => null) : null;
    if (!data) lost.push({ path: s.path, hash: s.hash });
    return data;
  }

  // The song's changes that an earlier visit could not save: they open and are saved. Where the cloud's song changed
  // since, that one becomes a version first, so nothing is lost and nothing has to be asked.
  async function unsavedCopy(meta) {
    const copy = await copies("readonly", (s) => s.get(meta.id)).catch(() => null);
    if (!copy || (meta.seen ?? [meta.updated]).includes(copy.base)) return copy;
    if (!away) await api(`songs/${encodeURIComponent(meta.id)}/versions`, { method: "POST", headers: { "content-type": "application/json" }, body: "{}" });
    recovered = true;
    return copy;
  }
  let recovered = false;

  function dropFile(file) {
    const canvas = document.getElementById("the_canvas_id");
    const dt = new DataTransfer();
    dt.items.add(file);
    for (const type of ["dragenter", "dragover", "drop"]) {
      canvas.dispatchEvent(new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true }));
    }
  }

  // eframe sizes the canvas once it runs; its listeners are on by then.
  function editorReady() {
    return new Promise((resolve) => {
      const check = () => {
        const canvas = document.getElementById("the_canvas_id");
        if (canvas && canvas.width !== 300 && canvas.width > 0) setTimeout(resolve, 600);
        else setTimeout(check, 150);
      };
      check();
    });
  }

  addEventListener("DOMContentLoaded", open);
})();

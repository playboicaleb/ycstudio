// Projects in the library: a song's page (cover, who is in it, its link, the version there is now and those before),
// the player that sounds any version, what to do with a studio that was closed without leaving it, and the user's own
// page (photo, storage, bin). Inlined in the library's page only (tools/cloud-site.sh).
//
// A version sounds from its audio in the cloud. One that has none yet is rendered here from its file by the studio's
// engine (`render_song`, src/app/song_audio.rs) in a Worker, and that audio is kept with it.
globalThis.ycProjects = (() => {
  const enc = encodeURIComponent;
  let T; // the page's own: api, toast, sheet, item, confirm, ask, load, state, colors, openSong, share, googleSheet, openBin
  const svg = (d, size = 22) => `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${d}</svg>`;
  const ICON = {
    back: svg('<path d="M15 5l-7 7 7 7"/>'), down: svg('<path d="M5 9l7 7 7-7"/>'), more: svg('<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="2.6"/>'), plus: svg('<path d="M12 5v14M5 12h14"/>'),
    save: svg('<path d="M12 4v11M7 11l5 5 5-5M5 20h14"/>'), send: svg('<path d="M12 15V4M8 7.500L12 3.500l4 4M5 12v8h14v-8"/>'), studio: svg('<path d="M4 6h7M15 6h5M4 12h3M11 12h9M4 18h9M17 18h3"/>'),
    lock: svg('<rect x="6" y="11" width="12" height="9" rx="2"/><path d="M9 11V8a3 3 0 0 1 6 0v3"/>', 14), again: svg('<path d="M9 7L4 12l5 5M4 12h10a5 5 0 0 1 0 10h-2" transform="translate(0 -3)"/>'),
    pen: svg('<path d="M4 20l1-4L16 5l3 3L8 19z"/>'), bin: svg('<path d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"/>'), next: svg('<path d="M9 5l7 7-7 7"/>', 20), prevT: svg('<path d="M6 5v14M19 5L9 12l10 7z"/>', 28), nextT: svg('<path d="M18 5v14M5 5l10 7-10 7z"/>', 28),
    play: '<svg aria-hidden="true" width="20" height="20" viewBox="0 0 24 24" fill="currentColor"><path d="M7 4l13 8-13 8z"/></svg>',
    pause: '<svg aria-hidden="true" width="20" height="20" viewBox="0 0 24 24" fill="currentColor"><rect x="5" y="4" width="5" height="16" rx="1"/><rect x="14" y="4" width="5" height="16" rx="1"/></svg>',
    wait: '<i class="pj-wait"></i>',
    image: svg('<rect x="4" y="5" width="16" height="14" rx="2"/><path d="M5 17l5-5 4 4 2-2 3 3"/>'), drive: svg('<path d="M7 18a4 4 0 0 1 0-8 5.500 5.500 0 0 1 10.500 1.500A3.500 3.500 0 0 1 17 18z"/>'),
  };
  // `icon`: one of ICON, which is ours; `text` never is HTML.
  const el = (tag, cls = "", text = null, action = null, icon = null) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (icon) e.innerHTML = ICON[icon];
    if (text !== null) e.append(text);
    if (action) e.addEventListener("click", action);
    return e;
  };
  const round = (icon, label, action, cls = "") => {
    const b = el("button", `pj-round ${cls}`, null, action, icon);
    b.setAttribute("aria-label", label);
    return b;
  };
  const failed = (err) => T.toast(/Load failed|Failed to fetch/.test(err.message) ? "Se cortó la conexión. Inténtalo otra vez." : err.message, 4000);
  const run = (fn) => async () => { try { await fn(); } catch (err) { failed(err); } };

  // "Hoy, 4:15 p. m.", "Ayer, 9:47 p. m.", "28 dic, 4:15 p. m."
  function when(ms) {
    const d = new Date(ms);
    const day = (back) => { const x = new Date(); x.setDate(x.getDate() - back); return x.toDateString(); };
    const time = d.toLocaleTimeString("es", { hour: "numeric", minute: "2-digit", hour12: true });
    const date = () => d.toLocaleDateString("es", { day: "numeric", month: "short", ...(d.getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) });
    return `${d.toDateString() === day(0) ? "Hoy" : d.toDateString() === day(1) ? "Ayer" : date()}, ${time}`;
  }
  const clock = (s) => (Number.isFinite(s) ? `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}` : "0:00");

  // The song's picture, else its letter on its color. One that shows already stays as it is, and one that was seen before
  // is there at once: made anew at each change, the covers blinked.
  const seen = new Map(); // picture id → its loaded image
  function dress(cover, s) {
    const is = s.cover ? `pic ${s.cover}` : `letter ${s.color ?? 0} ${s.name}`;
    if (cover.dataset.is === is) return cover;
    cover.dataset.is = is;
    const plain = () => {
      cover.style.background = T.colors[(s.color ?? 0) % T.colors.length];
      cover.replaceChildren(letter(s.name));
    };
    if (!s.cover) return plain(), cover;
    cover.style.background = "#232730";
    const img = seen.get(s.cover)?.cloneNode() ?? new Image();
    img.alt = "";
    img.decoding = "sync";
    let tries = 0;
    img.addEventListener("load", () => seen.set(s.cover, img));
    img.addEventListener("error", () => {
      if (tries++ < 2) return setTimeout(() => (img.src = `api/pictures/${enc(s.cover)}?${tries}`), 1500 * tries);
      if (cover.dataset.is === is) plain();
    });
    if (!img.src) img.src = `api/pictures/${enc(s.cover)}`;
    cover.replaceChildren(img);
    return cover;
  }
  const letter = (name) => (name.trim()[0] || "♪").toUpperCase();
  function face({ username, photo }, cls = "") {
    const hue = [...username].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
    const f = dress(el("span", `pj-face ${cls}`), { name: username, cover: photo, color: hue });
    f.title = `@${username}`;
    return f;
  }

  // ---- Pictures ----
  // A picture of the phone, square and small.
  async function pickPicture() {
    const input = Object.assign(document.createElement("input"), { type: "file", accept: "image/*" });
    const file = await new Promise((resolve) => { input.addEventListener("change", () => resolve(input.files[0])); input.addEventListener("cancel", () => resolve(null)); input.click(); });
    if (!file) return null;
    const url = URL.createObjectURL(file);
    try {
      const img = new Image();
      img.src = url;
      await img.decode().catch(() => { throw new Error("No se pudo leer esa imagen"); });
      const side = Math.min(img.naturalWidth, img.naturalHeight);
      const canvas = Object.assign(document.createElement("canvas"), { width: 640, height: 640 });
      canvas.getContext("2d").drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2, side, side, 0, 0, 640, 640);
      const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.85));
      return (await T.api("pictures", { method: "POST", headers: { "content-type": "image/jpeg" }, body: blob })).id;
    } finally {
      URL.revokeObjectURL(url);
    }
  }
  async function setPhoto() {
    const picture = await pickPicture();
    if (!picture) return false;
    await T.api("photo", { method: "PUT", json: { picture } });
    T.state.user.photo = picture;
    me();
    T.toast("Foto guardada ✓ Es la portada de tus canciones sin foto propia", 4000);
    T.load();
    return true;
  }
  const me = () => document.getElementById("me").replaceChildren(T.state.away ? "Mi Drive" : face(T.state.user));
  function coverSheet(s, done) {
    const put = (picture) => run(async () => {
      if (picture === undefined) return;
      await T.api(`songs/${enc(s.id)}/cover`, { method: "PUT", json: { picture } });
      s.cover = picture;
      done();
    })();
    T.sheet("Portada de la canción", (box, close) => {
      T.item(box, "Escoger una foto", run(async () => { close(); await put((await pickPicture()) ?? undefined); }));
      if (T.state.user.photo) T.item(box, "Usar mi foto de perfil", () => { close(); put(T.state.user.photo); });
      if (s.cover) T.item(box, "Quitar la foto", () => { close(); put(null); });
      T.item(box, "Cancelar", close);
    });
  }

  // ---- The audio of a version ----
  const SILENT = "silent"; // said by the engine, and kept as a version's audio
  const LACKS = "plugins"; // it plays plugins that are not here
  const NOTHING = "No tiene nada que se escuche todavía";
  const onWay = new Set(); // those of `made` still on their way
  let kept = null; // the last one on its way to the cloud
  const made = new Map(); // "song/version" → its audio's bytes, or the promise of them
  let worker = null;
  let jobs = 0;
  const waiting = new Map();
  function engine() {
    if (worker) return worker;
    const path = new URL(globalThis.ycEngineFile, location.href).href;
    const code = `
      let mod;
      const load = async () => {
        const m = await import(${JSON.stringify(path + ".js")});
        const res = await fetch(${JSON.stringify(path + "_bg.wasm.gz")});
        if (!res.ok) throw Error("No se pudo cargar el studio");
        let bytes = await res.arrayBuffer();
        if (new Uint8Array(bytes)[0] === 31) bytes = await new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
        await m.default({ module_or_path: bytes });
        return m;
      };
      onmessage = async ({ data: { id, file, paths, sounds, whole } }) => {
        let lacks = "";
        try {
          const m = await (mod ??= load());
          lacks = m.lacks_plugins?.(file) ?? "";
          if (lacks && whole) return postMessage({ id, error: "plugins", lacks });
          let said = 0;
          const out = m.render_song(file, paths, sounds, (p) => { if (p - said > 0.02) postMessage({ id, progress: (said = p) }); });
          postMessage({ id, out, lacks }, [out.buffer]);
        } catch (err) { const error = String(err?.message ?? err); postMessage({ id, error: lacks && error === "silent" ? "plugins" : error, lacks }); }
      };`;
    worker = new Worker(URL.createObjectURL(new Blob([code], { type: "text/javascript" })), { type: "module" });
    worker.onmessage = ({ data }) => {
      const job = waiting.get(data.id);
      if (!job) return;
      if (data.progress) return job.progress(data.progress);
      waiting.delete(data.id);
      // Its memory never shrinks: with nothing left to make it goes.
      if (!waiting.size) { worker.terminate(); worker = null; }
      data.out ? job.resolve(data) : job.reject(Object.assign(new Error([SILENT, LACKS].includes(data.error) ? data.error : `No se pudo tocar esta versión (${data.error})`), { lacks: data.lacks }));
    };
    worker.onerror = () => {
      for (const job of waiting.values()) job.reject(new Error("No se pudo tocar esta versión en este navegador"));
      waiting.clear();
      worker?.terminate();
      worker = null;
    };
    return worker;
  }
  const render = (file, paths, sounds, progress, whole) => new Promise((resolve, reject) => {
    const id = ++jobs;
    waiting.set(id, { resolve, reject, progress });
    engine().postMessage({ id, file, paths, sounds, whole });
  });
  // One at a time: a phone does not hold two.
  let last = Promise.resolve();
  // `whole`: not one that would lack plugins that only its computer has; asked to play, it sounds without them, and that
  // is never kept as the version's audio: the Mac makes it.
  function audioOf(song, v, progress = () => {}, whole = false) {
    const key = `${song.id}/${v.id}`;
    if (!made.has(key)) {
      const work = (async () => {
        if (v.audio && v.audio !== SILENT) return ycLib.getBlob(v.audio);
        const base = `songs/${enc(song.id)}/versions/${enc(v.id)}`;
        // The app is making it, with the real plugins.
        if (hearing === v.id) {
          while (hearing === v.id) await new Promise((r) => setTimeout(r, 300));
          v.audio = (await T.api(base)).version.audio;
          if (v.audio && v.audio !== SILENT) return ycLib.getBlob(v.audio);
        }
        await last.catch(() => {});
        const { version } = await T.api(base);
        if (version.ext !== "flm") throw new Error("Ábrela una vez en el Studio para poder oírla aquí");
        const res = await fetch(`api/${base}/file`);
        if (!res.ok) throw new Error("No se pudo bajar esta versión");
        const file = new Uint8Array(await res.arrayBuffer());
        const sounds = await ycLib.each(version.sounds, 4, (s) => ycLib.getBlob(s.hash).then((b) => new Uint8Array(b), () => null));
        const there = version.sounds.map((s, i) => [s.path, sounds[i]]).filter(([, b]) => b);
        const keeps = song.access !== "read" && !v.id.startsWith("copy-");
        const { out, lacks } = await render(file, there.map(([p]) => p), there.map(([, b]) => b), progress, whole).catch(async (err) => {
          if (err.message === LACKS && !whole) throw new Error(`Usa ${err.lacks}, que solo está en la computadora. Abre YC Studio ahí y se graba sola.`);
          if (err.message !== SILENT) throw err;
          if (there.length < version.sounds.length) throw new Error("No se pudieron bajar los sonidos de esta versión");
          if (keeps) await T.api(`${base}/audio`, { method: "PUT", json: { hash: SILENT } }).catch(console.error);
          v.audio = SILENT;
          throw new Error(NOTHING);
        });
        v.lacks = lacks;
        if (keeps && !lacks) kept = keepAudio(base, v, out).catch(console.error);
        return out;
      })();
      last = work;
      made.set(key, work);
      onWay.add(key);
      work.catch(() => made.delete(key)).finally(() => onWay.delete(key));
      // The last few are enough.
      if (made.size > 4) made.delete(made.keys().next().value);
    }
    return made.get(key);
  }
  async function keepAudio(base, v, bytes) {
    const hash = await ycLib.sha256(bytes);
    await ycLib.uploadBlobs([{ path: "version.mp3", bytes, hash }]);
    await T.api(`${base}/audio`, { method: "PUT", json: { hash } });
    v.audio = hash;
  }

  // The songs nobody heard yet: made before there were versions, or closed before their audio was. One after another,
  // while the library is open. One that fails is not tried again here until it changes.
  let hearing = null; // the version whose audio the Mac app is making
  async function heard(id, version) {
    hearing = version;
    if (version) return;
    for (const key of made.keys()) if (key.startsWith(`${id}/`) && !onWay.has(key)) made.delete(key);
    if (open?.id === id) await show(id, { fresh: true });
  }

  async function hearAll() {
    // The Mac app makes them, with its plugins.
    if (globalThis.ycPane?.open) return;
    const { songs } = await T.api("unheard");
    const KEY = "ycUnheard";
    const not = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    for (const s of songs) {
      if (not[s.id] === s.updated) continue;
      const v = { id: s.version, audio: null };
      try {
        v.id ??= (await T.api(`songs/${enc(s.id)}/versions`, { method: "POST", json: { first: true } })).id;
        if (!v.id) continue;
        if (open?.id === s.id) await show(s.id, { fresh: true });
        await audioOf({ id: s.id, access: "own" }, v, undefined, true);
        await kept;
        if (!P.song) made.delete(`${s.id}/${v.id}`);
      } catch (err) {
        if (!navigator.onLine || err.away) return;
        if (err.message !== NOTHING) localStorage.setItem(KEY, JSON.stringify(Object.assign(not, { [s.id]: s.updated })));
      }
      if (open?.id === s.id) await show(s.id, { fresh: true });
    }
  }

  // ---- The player: one for the page, small over the bar, whole when it is touched ----
  const SILENCE = "data:audio/wav;base64,UklGRiQAAABXQVZFZm10IBAAAAABAAEARKwAAIhYAQACABAAZGF0YQAAAAA=";
  const audio = new Audio();
  const P = { song: null, list: [], at: -1, url: null, busy: false, asked: 0, percent: 0 };
  let whole = null; // the whole player, while it shows
  const small = el("div", "pj-mini hidden");
  const listeners = new Set();
  const current = () => P.list[P.at] ?? null;
  const isOn = (song, v) => P.song?.id === song.id && current()?.id === v.id;
  function shown() {
    const v = current();
    small.classList.toggle("hidden", !v);
    document.body.classList.toggle("pj-plays", Boolean(v));
    if (v) {
      small.replaceChildren(dress(el("span", "pj-cover"), P.song), text(P.song.name, P.busy ? making() : versionName(v)), playRound());
      announce();
    }
    whole?.draw();
    for (const fn of listeners) fn();
  }
  // What the phone's lock screen shows: the song, who makes it, and its cover.
  let announced = "";
  function announce() {
    if (!("mediaSession" in navigator)) return;
    const { song } = P;
    const people = open?.song?.id === song.id && open.people?.length ? open.people : [{ username: song.owner, owner: 1 }];
    const artist = [...people].sort((a, b) => (b.owner ?? 0) - (a.owner ?? 0)).map((p) => p.username).filter(Boolean).join(", ");
    const now = JSON.stringify([song.id, song.name, song.cover, artist]);
    if (now === announced) return;
    announced = now;
    const tell = (artwork) => { navigator.mediaSession.metadata = new MediaMetadata({ title: song.name, artist, artwork }); };
    tell([]);
    artworkOf(song).then((src) => now === announced && tell([{ src, sizes: "512x512", type: "image/jpeg" }]), console.warn);
  }
  // The song's cover as a file of its own, as the phone asks for it without the session; with none, its color and letter.
  async function artworkOf(s) {
    const c = Object.assign(document.createElement("canvas"), { width: 512, height: 512 });
    const g = c.getContext("2d");
    const colors = T.colors[(s.color ?? 0) % T.colors.length].match(/#[0-9a-f]{3,8}/gi) ?? ["#e0294a"];
    const fill = g.createLinearGradient(0, 0, 512, 512);
    colors.forEach((color, i) => fill.addColorStop(i / Math.max(1, colors.length - 1), color));
    g.fillStyle = fill;
    g.fillRect(0, 0, 512, 512);
    const img = s.cover && Object.assign(new Image(), { src: `api/pictures/${enc(s.cover)}` });
    if (img && (await img.decode().then(() => true, () => false))) {
      const side = Math.min(img.naturalWidth, img.naturalHeight);
      g.drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2, side, side, 0, 0, 512, 512);
    } else {
      Object.assign(g, { fillStyle: "#fff", font: "800 260px Inter, system-ui, sans-serif", textAlign: "center", textBaseline: "middle" });
      g.fillText(letter(s.name), 256, 268);
    }
    return c.toDataURL("image/jpeg", 0.9);
  }
  const making = () => (P.percent ? `Preparando el audio… ${Math.round(P.percent * 100)}%` : "Preparando el audio…");
  const playRound = () => round(P.busy ? "wait" : audio.paused ? "play" : "pause", audio.paused ? "Tocar" : "Pausar", (e) => { e.stopPropagation(); toggle(); });
  const versionName = (v) => (v.name ? `${v.name} · ${when(v.created)}` : `Versión de ${when(v.created).replace(/^H/, "h").replace(/^A/, "a")}`);
  function text(title, sub) {
    const t = el("span", "pj-text");
    t.append(el("b", "", title), el("small", "", sub));
    return t;
  }
  function toggle() {
    if (P.busy) return;
    audio.paused ? audio.play().catch(failed) : audio.pause();
  }
  // Called in the tap: iPhone lets an element sound later only if it was started in one.
  async function play(song, list, at) {
    if (P.song?.id === song.id && P.list[P.at]?.id === list[at]?.id && !P.busy) return toggle();
    const asked = ++P.asked;
    audio.pause();
    if (P.url) URL.revokeObjectURL(P.url);
    P.url = null;
    audio.src = SILENCE;
    audio.play().catch(() => {});
    Object.assign(P, { song, list, at, busy: true, percent: 0 });
    shown();
    try {
      const bytes = await audioOf(song, list[at], (p) => { if (asked === P.asked) { P.percent = p; shown(); } });
      if (asked !== P.asked) return;
      P.url = URL.createObjectURL(new Blob([bytes], { type: "audio/mpeg" }));
      audio.src = P.url;
      P.busy = false;
      await audio.play().catch(() => {}); // the button is there
      shown();
      if (list[at].lacks) T.toast(`Suena sin ${list[at].lacks}, que solo está en la computadora. Abre YC Studio ahí y se graba completa.`, 7000);
    } catch (err) {
      if (asked !== P.asked) return;
      stop();
      failed(err);
    }
  }
  function stop() {
    P.asked++;
    audio.pause();
    Object.assign(P, { song: null, list: [], at: -1, busy: false });
    whole?.close();
    shown();
  }
  function seek(to) {
    if (P.busy || !Number.isFinite(to)) return;
    audio.currentTime = to;
    whole?.tick();
  }
  for (const type of ["play", "pause", "ended"]) audio.addEventListener(type, () => P.busy || shown());
  audio.addEventListener("timeupdate", () => whole?.tick());
  small.addEventListener("click", openWhole);
  function openWhole() {
    if (whole || !current()) return;
    const page = el("section", "pj-page pj-whole");
    const title = el("b");
    const cover = el("div", "pj-cover");
    const name = el("div", "pj-text");
    const bar = Object.assign(el("input"), { type: "range", min: 0, step: 0.1, value: 0 });
    bar.setAttribute("aria-label", "Por dónde va");
    const [from, to] = [el("span"), el("span")];
    const times = el("div", "pj-times");
    times.append(from, to);
    const keys = el("div", "pj-keys");
    const which = el("p", "pj-dim");
    const head = el("div", "pj-head");
    head.append(round("down", "Cerrar", () => whole.close()), title, round("more", "Opciones", () => versionMenu(P.song, current())));
    const line = el("div", "pj-line");
    line.append(name, round("send", "Compartir", run(() => shareAudio(P.song, current()))));
    const studio = el("button", "pj-go", "Abrir en el Studio", () => openStudio(P.song), "studio");
    page.append(head, cover, line, bar, times, keys, which, studio);
    let held = false;
    bar.addEventListener("input", () => { held = true; from.textContent = clock(bar.value); });
    bar.addEventListener("change", () => { held = false; audio.currentTime = bar.value; });
    whole = {
      draw() {
        title.textContent = versionName(current());
        dress(cover, P.song);
        name.replaceChildren(el("b", "", P.song.name), el("small", "", P.busy ? making() : `@${current().by ?? P.song.owner}`));
        // Of the song: another version is picked from the song's list.
        const [first, last] = [round("prevT", "Ir al inicio", () => seek(0)), round("nextT", "Ir al final", () => seek(audio.duration))];
        first.disabled = last.disabled = P.busy;
        const go = playRound();
        go.classList.add("big");
        keys.replaceChildren(first, go, last);
        const all = P.list.length;
        which.textContent = all < 2 ? "Única versión" : P.at ? `Versión ${all - P.at} de ${all} · La última es de ${when(P.list[0].created).replace(/^[HA]/, (c) => c.toLowerCase())}` : `Última versión, de ${all} en total`;
        whole.tick();
      },
      tick() {
        const length = P.busy || !Number.isFinite(audio.duration) ? 0 : audio.duration;
        bar.max = length || 1;
        if (!held) { bar.value = P.busy ? 0 : audio.currentTime; from.textContent = clock(P.busy ? 0 : audio.currentTime); }
        bar.style.setProperty("--at", `${(100 * bar.value) / bar.max}%`);
        to.textContent = clock(length);
      },
      close() { page.remove(); whole = null; },
    };
    document.body.append(page);
    whole.draw();
  }
  async function shareAudio(song, v) {
    T.toast("Preparando el audio…");
    const file = new File([await audioOf(song, v)], `${song.name}.mp3`, { type: "audio/mpeg" });
    if (navigator.canShare?.({ files: [file] })) return navigator.share({ files: [file] }).catch((err) => { if (err.name !== "AbortError") saveFile(file); });
    saveFile(file);
  }
  function saveFile(file) {
    if (globalThis.ycPane?.open) return ycPane.save(file, file.name);
    const a = Object.assign(document.createElement("a"), { href: URL.createObjectURL(file), download: file.name });
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
  }

  // ---- A song's page ----
  let open = null; // { song, versions, copies, people, el, id }
  const editable = (s) => s.access !== "read";
  async function show(id, { fresh = false } = {}) {
    if (open?.id !== id) {
      open?.el.remove();
      open = { id, el: el("section", "pj-page"), more: false };
      open.el.append(el("p", "pj-dim pj-first", "Abriendo…"));
      document.body.append(open.el);
      // The phone's own back comes back to the library.
      if (new URLSearchParams(location.search).get("project") !== id) history.pushState({ project: id }, "", `?project=${enc(id)}`);
    }
    const mine = open;
    try {
      const data = await T.api(`songs/${enc(id)}/versions`);
      if (open !== mine) return;
      Object.assign(mine, data);
      draw();
    } catch (err) {
      if (open === mine) hide();
      return failed(err);
    }
    const { song, versions: [now] } = mine;
    if (!now && song.size && song.ext === "flm" && !song.edited && editable(song)) {
      // From before there were versions.
      const { id: first } = await T.api(`songs/${enc(id)}/versions`, { method: "POST", json: { first: true } }).catch(() => ({}));
      if (first && open === mine) return show(id, { fresh });
    }
    if (now && !now.audio && now.ext === "flm") { audioOf(song, now, undefined, true).then(draw, draw); draw(); } // ready for the first tap
    if (mine.people.length > 1 || mine.song.edited) inside(mine.song).then((here) => { if (open === mine && here.length) { mine.inside = here; draw(); } });
    if (!fresh) await askRecover(mine.song, mine.versions);
  }
  function hide(back = true) {
    if (!open) return;
    open.el.remove();
    open = null;
    if (back) history.replaceState(null, "", "./");
    T.load();
  }
  addEventListener("popstate", () => {
    const id = new URLSearchParams(location.search).get("project");
    if (id) show(id);
    else if (open) hide(false);
  });
  // A song on its way to the Mac's editor: how far it is.
  const way = el("div", "pj-opening hidden");
  let closing = null; // the song the Mac app is still closing: it was not left behind
  function opening(words, id = null) {
    closing = id;
    if (!way.isConnected) document.body.append(way);
    way.replaceChildren(el("i", "pj-wait"), words);
    way.classList.toggle("hidden", !words);
  }
  // A song with something to recover asks first, each time, until one of the two is picked.
  const openStudio = async (song) => {
    stop();
    try {
      if (song.edited && !T.state.away) {
        const data = await T.api(`songs/${enc(song.id)}/versions`);
        if (await askRecover(data.song, data.versions)) return;
      }
    } catch (err) {
      console.warn("recover:", err.message); // what is there opens
    }
    T.openSong(song.id);
  };
  // The Mac app closed this one: what shows of it is from before.
  function left(id) {
    if (open?.id === id) show(id, { fresh: true });
    else if (!open && ["mine", "folders"].includes(T.state.tab)) T.load();
  }

  function draw() {
    if (!open?.song) return;
    const { song, people, el: page } = open;
    const top = page.scrollTop;
    const head = el("div", "pj-head");
    head.append(round("back", "Volver", () => hide()), el("h1", "", "Proyecto"), round("more", "Opciones", () => T.menu(song)));
    const about = el("div", "pj-about");
    const cover = dress(el("button", "pj-cover"), song);
    cover.setAttribute("aria-label", "Cambiar la portada");
    if (editable(song)) cover.addEventListener("click", () => coverSheet(song, draw));
    const names = el("div", "pj-text");
    const by = el("small");
    const owner = people.find((p) => p.owner) ?? { username: song.owner };
    by.append(face(owner, "tiny"), `@${song.owner}`);
    names.append(el("h2", "", song.name), by);
    about.append(cover, names);
    page.replaceChildren(head, about);

    page.append(el("h3", "", "Colaboradores"));
    const crew = el("div", "pj-line");
    const faces = el("div", "pj-faces");
    faces.append(...people.slice(0, 5).map((p) => face(p)));
    if (song.access === "own") faces.append(round("plus", "Agregar a un amigo", () => T.share("song", song)));
    crew.append(faces);
    page.append(crew);
    if (song.access === "own") {
      crew.append(el("button", "pj-pill", "Copiar enlace", run(() => copyLink(song))));
      const note = el("p", "pj-dim", "Quien tenga el enlace puede entrar y editar. ");
      note.append(el("button", "pj-link", "Ver permisos", run(() => linkSheet(song))));
      page.append(note);
    }
    page.append(el("hr"));

    const list = all();
    page.append(el("h3", "", "Versión actual"));
    if (open.inside?.length) page.append(el("p", "pj-live", `En el studio ahora: ${open.inside.join(", ")}`));
    if (open.versions[0]) page.append(row(list, 0));
    else page.append(el("p", "pj-dim", song.size ? "Se crea cuando sales del studio." : "Todavía está vacío."));
    const act = el("div", "pj-line");
    const left = el("div", "pj-faces");
    if (list[0]) left.append(round("save", "Descargar el audio", run(async () => { T.toast("Preparando el audio…"); saveFile(new File([await audioOf(song, list[0])], `${song.name}.mp3`)); })), round("send", "Compartir el audio", run(() => shareAudio(song, list[0]))));
    act.append(left, el("button", "pj-go", "Studio", () => openStudio(song), "studio"));
    page.append(act);

    const before = list.slice(open.versions.length ? 1 : 0);
    page.append(el("h3", "", "Historial de versiones"));
    const now = open.versions.length ? 1 : 0;
    const kept = open.versions.slice(1).length;
    for (let i = 0; i < kept; i++) page.append(row(list, now + i));
    if (!before.length) page.append(el("p", "pj-dim", "Cada vez que sales del studio con cambios se guarda una versión aquí."));
    // Those the cloud made by itself: before there were versions, they are all there is.
    if (open.copies.length) {
      const opened = open.more || !kept;
      if (opened) for (let i = 0; i < open.copies.length; i++) page.append(row(list, open.versions.length + i));
      else page.append(el("button", "pj-pill", `Ver ${open.copies.length} copias automáticas`, () => { open.more = true; draw(); }));
    }
    page.scrollTop = top;
  }
  const all = () => [...open.versions, ...open.copies];
  function row(list, at) {
    const { song } = open;
    const v = list[at];
    const line = el("div", "pj-row");
    const on = isOn(song, v);
    const cover = dress(el("button", `pj-cover ${on ? "on" : ""}`), { ...song, name: " " });
    if (!song.cover) cover.replaceChildren();
    cover.append(el("i", "", null, null, on ? (P.busy ? "wait" : audio.paused ? "play" : "pause") : "play"));
    cover.setAttribute("aria-label", "Tocar esta versión");
    const go = () => play(song, list, at);
    cover.addEventListener("click", go);
    const says = text(v.name ?? when(v.created), [v.name ? when(v.created) : null, v.id.startsWith("copy-") ? "Copia automática" : `@${v.by ?? song.owner}`].filter(Boolean).join(" · "));
    says.addEventListener("click", go);
    const note = on && P.busy ? making() : onWay.has(`${song.id}/${v.id}`) && !v.audio ? "Preparando el audio…" : v.audio === SILENT ? NOTHING : v.ext !== "flm" ? "Ábrela una vez en el Studio para oírla" : null;
    if (note) says.lastChild.textContent = note;
    line.append(cover, says, round("more", "Opciones de la versión", () => versionMenu(song, v)));
    return line;
  }
  listeners.add(draw);

  function versionMenu(song, v) {
    const base = `songs/${enc(song.id)}/versions/${enc(v.id)}`;
    const copy = v.id.startsWith("copy-");
    const isNow = open?.versions[0]?.id === v.id;
    T.sheet(v.name ?? when(v.created), (box, close) => {
      const act = (label, hint, icon, fn, danger) => {
        const b = el("button", `item ${danger ? "danger" : ""}`, null, run(async () => { close(); await fn(); }), icon);
        b.append(hint ? text(label, hint) : label);
        box.append(b);
      };
      if (editable(song) && !isNow) act("Volver a esta versión", "La de ahora queda en el historial, no se pierde", "again", async () => {
        if ((await inside(song)).length) return T.toast("Hay alguien en el studio con esta canción. Que salga primero.", 4000);
        await T.api(`${base}/restore`, { method: "POST" });
        globalThis.ycPane?.restored(song.id);
        T.toast("Listo: volviste a esa versión ✓");
        await show(song.id);
      });
      if (editable(song)) act("Abrir como proyecto nuevo", null, "studio", async () => { const { song: made } = await T.api(`${base}/open`, { method: "POST" }); T.toast("Proyecto nuevo creado ✓"); await show(made.id); });
      act("Descargar el audio", null, "save", async () => { T.toast("Preparando el audio…"); saveFile(new File([await audioOf(song, v)], `${song.name}.mp3`)); });
      if (editable(song) && !copy) act("Ponerle nombre", "Por ejemplo «con coro»", "pen", async () => T.ask("Nombre de la versión", v.name ?? "", async (name) => { await T.api(base, { method: "PATCH", json: { name } }); await show(song.id); }));
      if (editable(song) && !isNow) act("Borrar esta versión", null, "bin", async () => T.confirm("¿Borrar esta versión? No se puede recuperar. Las demás se quedan.", "Borrar versión", async () => {
        await T.api(base, { method: "DELETE" });
        if (isOn(song, v)) stop();
        await show(song.id);
      }), true);
      T.item(box, "Cancelar", close);
    });
  }

  const linkOf = (token) => `${location.origin}${location.pathname}?join=${token}`;
  async function copyLink(song) {
    // Asked for in the tap: Safari does not let the clipboard wait for the network otherwise.
    const token = T.api(`songs/${enc(song.id)}/link`, { method: "PUT", json: { on: true } }).then((l) => linkOf(l.link));
    try {
      if (globalThis.ClipboardItem) await navigator.clipboard.write([new ClipboardItem({ "text/plain": token.then((t) => new Blob([t], { type: "text/plain" })) })]);
      else await navigator.clipboard.writeText(await token);
      T.toast("Enlace copiado ✓");
    } catch {
      const link = await token;
      T.ask("Tu enlace", link, async () => {});
    }
  }
  async function linkSheet(song) {
    const { link, can } = await T.api(`songs/${enc(song.id)}/link`);
    T.sheet("Permisos", (box, close) => {
      const set = (json, said) => run(async () => { close(); await T.api(`songs/${enc(song.id)}/link`, { method: "PUT", json }); T.toast(said); });
      box.append(el("p", "note pad", link ? `El enlace está prendido: quien lo tenga ${can ? "entra y edita" : "solo puede ver y oír"}.` : "El enlace está apagado: solo entra quien tú agregues."));
      if (link) {
        T.item(box, can ? "Que solo puedan ver y oír" : "Que puedan editar", set({ can: !can }, "Permiso cambiado ✓"));
        T.item(box, "Apagar el enlace", set({ on: false }, "El enlace ya no sirve ✓"), true);
      }
      T.item(box, "Personas con acceso", () => { close(); T.share("song", song); });
      T.item(box, "Cerrar", close);
    });
  }
  async function join(token) {
    history.replaceState(null, "", "./");
    const { song } = await T.api(`join/${enc(token)}`, { method: "POST" });
    T.toast(`Entraste a «${song.name}» ✓`);
    await show(song.id);
  }

  // ---- A studio that was closed without leaving it ----
  // Who is in the studio with the song, by the room where they meet (cloud/live-relay). Unknown: nobody.
  async function inside(song) {
    if (!editable(song) || !ycLib.LIVE) return [];
    try {
      const { room } = await T.api(`songs/${enc(song.id)}/room`);
      const res = await fetch(`https://${ycLib.LIVE}/here/${room}`, { signal: AbortSignal.timeout?.(3000) });
      return res.ok ? (await res.json()).here.map((p) => `@${p.name}`) : [];
    } catch {
      return [];
    }
  }
  // True once it asks. Closing the sheet picks nothing: the notice stays in the library (`waits`).
  async function askRecover(song, versions) {
    if (!song.edited || !editable(song) || !song.size || song.id === closing) return false;
    const here = await inside(song);
    if (open?.id === song.id) { open.inside = here; draw(); }
    if (here.length || song.id === closing) return false;
    const base = `songs/${enc(song.id)}/versions`;
    // With no version before, there is nothing to choose: it is kept.
    if (!versions.length) { await T.api(base, { method: "POST", json: {} }); if (open?.id === song.id) await show(song.id, { fresh: true }); return false; }
    if (document.querySelector(".pj-recover")) return true;
    T.sheet(null, (box, close) => {
      const cover = dress(el("div", "pj-cover pj-mid"), song);
      box.classList.add("pj-recover");
      box.append(cover, el("h2", "pj-center", `¿Recuperar «${song.name}»?`), el("p", "pj-dim pj-center", `Se cerró sin salir del studio: ${when(song.edited).replace(/^H/, "h").replace(/^A/, "a")}. Tenemos guardado hasta tu último cambio.`));
      const act = el("div", "pj-acts");
      const go = (fn) => run(async () => { close(); await fn(); });
      act.append(
        el("button", "pj-go", "Recuperar y seguir", go(async () => {
          // The version is for the history; the changes are in the song already.
          await T.api(base, { method: "POST", json: {} }).catch((err) => console.warn("version:", err.message));
          T.openSong(song.id);
        })),
        el("button", "pj-pill", "Usar la última versión", go(async () => { await T.api(`${base}/${enc(versions[0].id)}/restore`, { method: "POST" }); globalThis.ycPane?.restored(song.id); T.toast("Volviste a la última versión ✓"); await show(song.id); })),
        el("button", "pj-link", "Ahora no", () => { close(); T.load(); }),
      );
      box.append(act, el("p", "pj-dim pj-center", "Escojas lo que escojas, el respaldo queda en el historial de versiones."));
    });
    return true;
  }
  // The songs that were left like that by this user, the last one first.
  const forgotten = (songs) => songs.filter((s) => s.edited && s.size && s.by === T.state.user.username && s.id !== closing && editable(s)).sort((a, b) => b.edited - a.edited);
  // The songs someone has in the studio, as last asked: id → true. One open in another tab was not left.
  const working = new Map();
  // The notice over the library's list, for as long as nothing is picked. It waits to know that nobody is in the song.
  function waits(songs) {
    return forgotten(songs).map((s) => {
      const line = el("div", "pj-waits");
      const go = run(async () => {
        const { song, versions } = await T.api(`songs/${enc(s.id)}/versions`);
        if (await askRecover(song, versions)) return;
        const here = await inside(song);
        if (here.length) { working.set(s.id, true); line.hidden = true; T.toast(`Está abierta en el studio: ${here.join(", ")}`, 4000); }
        else T.load();
      });
      line.hidden = working.get(s.id) !== false;
      inside(s).then((here) => { working.set(s.id, here.length > 0); line.hidden = here.length > 0; });
      const says = text(`«${s.name}» se cerró sin salir`, `Tus cambios están guardados, ${when(s.edited).replace(/^H/, "h").replace(/^A/, "a")}`);
      line.append(dress(el("span", "pj-cover"), s), says, el("button", "pj-pill", "Ver", go));
      return line;
    });
  }
  const settled = new Set();
  // On coming back to the library: the last song that was left like that by this user.
  async function lookBack(songs) {
    const [s] = forgotten(songs);
    if (!s || open) return;
    const { song, versions } = await T.api(`songs/${enc(s.id)}/versions`);
    if (open || (await askRecover(song, versions)) || versions.length || settled.has(s.id)) return;
    settled.add(s.id); // it was kept without asking: the notice goes, and the next one has its turn
    T.load();
  }

  // ---- The user's own page ----
  function account() {
    const page = el("section", "pj-page");
    const { user } = T.state;
    const draw = () => {
      const head = el("div", "pj-head");
      head.append(round("back", "Volver", () => page.remove()), el("h1", "", "Tu cuenta"));
      const who = el("button", "pj-who", null, run(async () => { if (await setPhoto()) draw(); }));
      who.append(face(user, "large"), text(`@${user.username}`, user.photo ? "Cambiar mi foto" : "Ponerme una foto"));
      const line = (icon, title, sub, fn) => {
        const b = el("button", "pj-set", null, fn, icon);
        b.append(text(title, sub), el("i", "", null, null, "next"));
        return b;
      };
      page.replaceChildren(head, who, el("p", "pj-dim", "Tu foto es la portada de las canciones que no tienen una propia. En cada canción la puedes cambiar."),
        line("drive", "Google Drive", "Canciones, sonidos y plugins", T.googleSheet),
        ...(globalThis.ycPane?.open ? [line("studio", "Conectar mi cel", "Abre y descarga plugins de esta Mac desde el cel", () => ycPane.phone()), line("send", "En vivo con amigos", "Que oigan tu studio mientras trabajas", () => ycPane.discord()), line("studio", "Compartir mi Mac", "Que un amigo abra tus plugins desde su YC Studio", () => ycPane.share())] : []),
        line("bin", "Papelera", "Lo que borras se queda 30 días", T.openBin),
        el("button", "pj-pill pj-out", "Cerrar sesión", T.logout));
    };
    draw();
    document.body.append(page);
  }

  const css = `
  .pj-page { position: fixed; inset: 0; z-index: 14; background: var(--bg); overflow-y: auto; overscroll-behavior: contain; padding: calc(8px + env(safe-area-inset-top)) max(18px, calc(50vw - 340px)) calc(160px + env(safe-area-inset-bottom)); }
  .pj-page button, .pj-mini button { touch-action: manipulation; border: 0; } .pj-page h1 { font-size: 20px; flex: 1; margin: 0; } .pj-page h2 { font-size: 20px; margin: 0; line-height: 1.25; } .pj-page h3 { font-size: 17px; margin: 22px 0 10px; } .pj-page hr { border: 0; border-top: 1px solid var(--line); margin: 16px 0 0; }
  .pj-head { display: flex; align-items: center; gap: 4px; margin: 0 -12px 10px; } .pj-round { width: 44px; height: 44px; border-radius: 50%; display: grid; place-items: center; background: none; padding: 0; flex: none; color: inherit; } .pj-round:disabled { opacity: .3; }
  .pj-cover { display: grid; place-items: center; overflow: hidden; position: relative; border-radius: 10px; color: #fff; font-weight: 800; padding: 0; flex: none; } .pj-cover img, .cover img, .pj-face img { width: 100%; height: 100%; object-fit: cover; grid-area: 1 / 1; display: block; }
  .pj-about { display: flex; gap: 16px; align-items: center; } .pj-about .pj-cover { width: 104px; height: 104px; font-size: 42px; border-radius: 12px; } .pj-text { display: block; flex: 1; min-width: 0; } .pj-text b, .pj-text small { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .pj-text b { font-weight: 600; } .pj-text small { color: var(--dim); font-size: 13.5px; margin-top: 2px; } .pj-about small { display: flex; align-items: center; gap: 8px; margin-top: 8px; font-size: 15px; }
  .pj-face { width: 46px; height: 46px; border-radius: 50%; display: inline-grid; place-items: center; overflow: hidden; font-weight: 800; color: #fff; flex: none; } .pj-face.tiny { width: 24px; height: 24px; font-size: 11px; } .pj-face.large { width: 64px; height: 64px; font-size: 26px; } .me .pj-face { width: 32px; height: 32px; font-size: 13px; }
  .pj-line { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin: 10px 0; } .pj-faces { display: flex; gap: 10px; } .pj-faces .pj-round { background: #232730; width: 46px; height: 46px; }
  .pj-pill { background: #232730; border-radius: 24px; min-height: 44px; padding: 0 20px; font-weight: 700; font-size: 15px; } .pj-go { background: #e0294a; color: #fff; border-radius: 24px; min-height: 48px; padding: 0 22px; font-weight: 700; font-size: 15px; display: inline-flex; align-items: center; justify-content: center; gap: 9px; }
  .pj-dim { color: var(--dim); font-size: 14px; margin: 8px 0; } .pj-link { background: none; padding: 0; font: inherit; font-weight: 700; color: var(--text); } .pj-center { text-align: center; margin-inline: 24px; } .pj-live { color: #4ecb8b; font-size: 14px; font-weight: 600; margin: 0 0 8px; }
  .pj-row { display: flex; align-items: center; gap: 13px; min-height: 72px; } .pj-row .pj-cover { width: 54px; height: 54px; } .pj-cover i { grid-area: 1 / 1; z-index: 1; display: grid; } .pj-row .pj-cover img { filter: brightness(.6); }
  .pj-mini { position: fixed; z-index: 15; left: 10px; right: 10px; bottom: calc(80px + env(safe-area-inset-bottom)); max-width: 680px; margin: auto; display: flex; align-items: center; gap: 12px; background: #232730; border-radius: 16px; padding: 9px; box-shadow: 0 8px 30px rgba(0,0,0,.45); cursor: pointer; } .pj-mini .pj-cover { width: 42px; height: 42px; border-radius: 9px; } .pj-mini b { font-size: 14.5px; }
  .pj-whole { z-index: 17; display: flex; flex-direction: column; padding-bottom: calc(22px + env(safe-area-inset-bottom)); } .pj-whole .pj-head b { flex: 1; text-align: center; font-size: 15px; } .pj-whole > .pj-cover { --side: max(96px, min(calc(100vw - 36px), calc(100vh - 430px), 46vh, 420px)); width: var(--side); height: var(--side); margin: 8px auto 18px; font-size: 120px; border-radius: 18px; } .pj-whole .pj-line b { font-size: 20px; } .pj-whole .pj-dim { text-align: center; } .pj-whole .pj-go { width: 100%; margin-top: auto; flex: none; }
  .pj-whole input { width: 100%; height: 28px; margin: 6px 0 0; appearance: none; -webkit-appearance: none; background: none; } .pj-whole input::-webkit-slider-runnable-track { height: 4px; border-radius: 2px; background: linear-gradient(90deg, #fff var(--at, 0%), #3a3f49 0); } .pj-whole input::-webkit-slider-thumb { -webkit-appearance: none; width: 16px; height: 16px; margin-top: -6px; border-radius: 50%; background: #fff; } .pj-whole .pj-times { margin-top: 10px; } .pj-times { display: flex; justify-content: space-between; color: var(--dim); font-size: 13px; font-variant-numeric: tabular-nums; }
  .pj-opening { position: fixed; z-index: 60; left: 50%; top: 42%; transform: translate(-50%, -50%); display: flex; align-items: center; gap: 14px; background: #232730; border-radius: 16px; padding: 18px 24px; box-shadow: 0 8px 30px rgba(0,0,0,.5); font-size: 17px; font-weight: 600; white-space: nowrap; pointer-events: none; } .pj-opening.hidden { display: none; }
  .pj-keys { display: flex; justify-content: center; align-items: center; gap: 36px; margin: 14px 0; } .pj-keys .pj-round { width: 56px; height: 56px; } .pj-keys .big { width: 76px; height: 76px; background: #f2f4f7; color: #0f1115; } .pj-keys .big svg { width: 30px; height: 30px; }
  .pj-wait { width: 20px; height: 20px; border-radius: 50%; border: 3px solid currentColor; border-right-color: transparent; animation: pj-turn .8s linear infinite; display: block; } @keyframes pj-turn { to { transform: rotate(1turn); } }
  .pj-waits:not([hidden]) { display: flex; align-items: center; gap: 12px; background: #3a2028; border: 1px solid #e0294a; border-radius: 16px; padding: 10px 12px; margin: 8px 0 12px; } .pj-waits .pj-pill { border: 0; flex: none; } .pj-waits .pj-cover { width: 42px; height: 42px; } .pj-waits .pj-text b { white-space: normal; } .pj-acts .pj-link { min-height: 40px; }
  .pj-mid { width: 72px; height: 72px; margin: 12px auto; font-size: 30px; border-radius: 14px; } .pj-acts { display: grid; gap: 10px; padding: 8px 18px; } .pj-acts button { border: 0; }
  .pj-who, .pj-set { display: flex; align-items: center; gap: 14px; width: 100%; background: none; text-align: left; padding: 8px 0; color: inherit; } .pj-who b { font-size: 20px; } .pj-set { background: var(--card); border-radius: 16px; padding: 14px; margin-top: 10px; } .pj-set i { color: var(--dim); display: grid; } .pj-out { margin-top: 22px; color: #ff6f88; }
  .sheet button.item svg { flex: none; } body.pj-plays { padding-bottom: calc(170px + env(safe-area-inset-bottom)); }
  @media (prefers-reduced-motion: reduce) { .pj-wait { animation-duration: 3s; } }`;

  return {
    start(tools) {
      T = tools;
      document.head.append(el("style", "", css));
      document.body.append(small);
    },
    when, show, left, openStudio, waits, me, join, lookBack, hearAll, heard, opening, account, coverSheet, dress, face, stop, isOpen: () => Boolean(open), refresh: () => open && show(open.id),
    close: () => { if (open) { open.el.remove(); open = null; history.replaceState(null, "", "./"); } document.querySelectorAll(".pj-page").forEach((page) => page.remove()); whole = null; },
    gone: (id) => { if (P.song?.id === id) stop(); if (open?.id === id) hide(); },
  };
})();

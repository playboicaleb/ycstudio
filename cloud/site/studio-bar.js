// The web studio's own bars: above, the way out, the song's name and whether it is saved, and who is here; below, what
// goes in a song (`ycPanels`, panels.js). The editor's canvas is between them. And `ycLive`, which carries what the
// studios with the same song open tell each other (src/app/live/session.rs) through the relay (cloud/live-relay).
globalThis.ycLive = (() => {
  const hook = () => globalThis.ycSession; // the editor's side, there once it runs
  let room = null; // the relay's address for this song
  let socket = null;
  let status = { online: false, here: [], saves: true, settled: true, live: "", alone: null };
  let wait = 1000;
  let retry = 0;
  let pings = 0;
  let timer = 0;
  let turn = 0;
  let shown = "";
  const listeners = new Set();
  const device = () => {
    const ua = navigator.userAgent;
    if (/iPhone/.test(ua)) return "iPhone";
    if (/iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)) return "iPad";
    return /Android/.test(ua) ? "Android" : /Macintosh/.test(ua) ? "Mac" : /Windows/.test(ua) ? "Windows" : "Computadora";
  };

  function connect() {
    clearTimeout(retry);
    if (!room || socket) return;
    const ws = (socket = new WebSocket(room));
    ws.binaryType = "arraybuffer";
    ws.addEventListener("open", () => {
      wait = 1000;
      clearInterval(pings);
      // The relay takes a quiet studio for one that is gone.
      pings = setInterval(() => ws.readyState === 1 && ws.send("ping"), 25_000);
      hook().tell("opened");
    });
    ws.addEventListener("message", ({ data }) => typeof data !== "string" && hook().tell("message", new Uint8Array(data)));
    ws.addEventListener("close", ({ code }) => {
      if (socket !== ws) return;
      socket = null;
      clearInterval(pings);
      hook().tell("closed");
      if (code === 4000 || !room) return; // this studio is on another connection
      if (code === 4001) return ycBar.toast("Ya hay 8 personas en esta canción: tus cambios no salen en vivo");
      wait = Math.min(wait * 2, 60_000);
      retry = setTimeout(connect, wait);
    });
  }
  // What the editor has to say, many times a second.
  function pump() {
    const said = hook()?.take();
    if (!said) return;
    for (const message of said.out) if (socket?.readyState === 1) socket.send(message);
    for (const text of said.notices) ycBar.toast(text);
    for (const task of said.tasks) carry(task).catch((err) => console.warn("live:", err.message));
    if (said.status !== shown) {
      shown = said.status;
      status = JSON.parse(shown);
      for (const fn of listeners) fn(status);
    }
  }
  async function carry({ id, bytes, hash }) {
    if (hash) return hook().tell("arrived", id, new Uint8Array(await ycLib.getBlob(hash)));
    const name = await ycLib.sha256(bytes);
    await ycLib.uploadBlobs([{ path: id, bytes, hash: name }], () => {});
    hook().tell("shared", id, name);
  }
  return {
    get status() { return status; },
    // Whether this studio is the one that saves the song for all.
    get saves() { return !room || status.saves; },
    get together() { return Boolean(room) && status.here.length > 1; },
    listen: (fn) => listeners.add(fn),
    // `key`: the song's room (`GET songs/:id/room`).
    async start(key, name) {
      this.end();
      if (!ycLib.LIVE) return;
      const mine = ++turn;
      while (!hook()) {
        await new Promise((resolve) => setTimeout(resolve, 200));
        if (mine !== turn) return;
      }
      room = `wss://${ycLib.LIVE}/room/${key}`;
      hook().tell("start", crypto.randomUUID(), name, device());
      timer = setInterval(pump, 40);
      connect();
    },
    saved: () => room && hook().tell("saved"),
    end() {
      turn++;
      if (!room) return;
      room = null;
      clearTimeout(retry);
      clearInterval(timer);
      hook().tell("end");
      const ws = socket;
      socket = null;
      clearInterval(pings);
      ws?.close();
    },
    // Out of the room, with every change in the others' hands: whether somebody stays.
    async leave() {
      if (!room) return false;
      hook().tell("leave");
      const until = Date.now() + 5000;
      do {
        await new Promise((resolve) => setTimeout(resolve, 60));
      } while (status.alone === null && Date.now() < until);
      const stays = status.alone === null ? status.here.length > 1 : !status.alone;
      return stays;
    },
  };
})();

globalThis.ycBar = (() => {
  const svg = (d, size = 22) => `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${d}</svg>`;
  const ICON = {
    back: svg('<path d="M15 5l-7 7 7 7"/>'),
    undo: svg('<path d="M9 7L4 12l5 5M4 12h10a5 5 0 0 1 0 10h-2" transform="translate(0 -3)"/>'),
    people: svg('<circle cx="9" cy="8" r="3.500"/><path d="M3 20c0-3.500 2.700-6 6-6s6 2.500 6 6M16 5a3.500 3.500 0 0 1 0 6.500M17.500 14.500c2.200.8 3.500 2.900 3.500 5.500"/>'),
    more: svg('<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="2.6"/>'),
    close: svg('<path d="M6 6l12 12M18 6L6 18"/>'),
    link: svg('<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>', 18),
    track: svg('<path d="M12 5v14M5 12h14"/>'),
    beats: svg('<rect x="4" y="4" width="6" height="6" rx="1.500"/><rect x="14" y="4" width="6" height="6" rx="1.500"/><rect x="4" y="14" width="6" height="6" rx="1.500"/><rect x="14" y="14" width="6" height="6" rx="1.500"/>'),
    plugins: svg('<path d="M6 4v6M6 14v6M12 4v2M12 10v10M18 4v9M18 17v3"/><circle cx="6" cy="12" r="2"/><circle cx="12" cy="8" r="2"/><circle cx="18" cy="15" r="2"/>'),
    voice: svg('<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/>'),
    discord: svg('<path d="M4 14a8 8 0 0 1 16 0M4 14v4a2 2 0 0 0 3 0v-3a2 2 0 0 0-3-1M20 14v4a2 2 0 0 1-3 0v-3a2 2 0 0 1 3-1"/>'),
  };
  const make = (tag, props = {}, icon = null) => {
    const el = Object.assign(document.createElement(tag), props);
    if (icon) el.innerHTML = ICON[icon] + el.innerHTML;
    return el;
  };
  const icon = (name, id, label) => { const b = make("button", { id, className: "yb-icon" }, name); b.setAttribute("aria-label", label); return b; };
  // The editor listens on the whole page for keys and touches: what happens here stays here.
  const still = (el) => {
    for (const type of ["keydown", "keyup", "keypress", "paste", "touchstart", "touchend", "touchmove", "pointerdown", "pointerup", "pointermove", "mousedown", "mouseup", "wheel"]) el.addEventListener(type, (e) => e.stopPropagation());
    return el;
  };

  const top = still(make("header", { id: "yc-bar" }));
  const back = make("a", { id: "yc-back", href: "./", className: "yb-icon" }, "back");
  back.setAttribute("aria-label", "Salir");
  const words = make("div", { className: "yb-words" });
  const name = make("b", { id: "yc-name" });
  const status = make("span", { id: "yc-status" });
  words.append(name, status);
  const keep = make("button", { id: "yc-keep", hidden: true, textContent: "Guardar canción" });
  const undo = icon("undo", "yc-undo", "Deshacer");
  const people = icon("people", "yc-people", "Quién está aquí");
  const more = icon("more", "yc-more", "Opciones");
  top.append(back, words, keep, undo, people, more);
  const dock = still(make("nav", { id: "yc-dock" }));
  const add = (what, label, act) => {
    const b = make("button", { id: `yc-${what}` }, what);
    b.append(label);
    b.addEventListener("click", act);
    dock.append(b);
    return b;
  };
  add("track", "Pista", () => ycPanels.open("track"));
  add("beats", "Beats", () => ycPanels.open("beats"));
  add("plugins", "Plugins", () => ycPanels.open("plugins"));
  add("voice", "Voz", () => ycPanels.open("voice"));
  const discord = add("discord", "En vivo", () => {});

  // ---- Who is here ----
  let me = { username: "", photo: null };
  let photos = {}; // username → its photo's id
  let invite = null; // copies the song's link
  function face(guest) {
    const f = make("span", { className: "yb-face", textContent: (guest.name[0] ?? "?").toUpperCase(), title: `@${guest.name}` });
    f.style.setProperty("--c", guest.color);
    const photo = photos[guest.name];
    if (photo) {
      const img = make("img", { src: `api/pictures/${encodeURIComponent(photo)}`, alt: "" });
      img.addEventListener("error", () => img.remove());
      f.append(img);
    }
    return f;
  }
  function faces({ here }) {
    const some = here.length > 1;
    people.classList.toggle("some", some);
    people.innerHTML = some ? "" : ICON.people;
    if (some) people.append(...here.slice(0, 4).map(face));
    if (sheet?.dataset.what === "people") showPeople();
  }
  let sheet = null;
  function closeSheet() {
    sheet?.remove();
    sheet = null;
  }
  // A sheet from below, with its title and a close button; its body to fill.
  function openSheet(title, what) {
    closeSheet();
    sheet = still(make("div", { className: "yb-sheet" }));
    sheet.dataset.what = what;
    sheet.addEventListener("click", (e) => e.target === sheet && closeSheet());
    const box = make("section");
    const head = make("div", { className: "yb-head" });
    const close = icon("close", "", "Cerrar");
    close.addEventListener("click", closeSheet);
    head.append(make("h2", { textContent: title }), close);
    const body = make("div", { className: "yb-body" });
    box.append(head, body);
    sheet.append(box);
    document.body.append(sheet);
    return body;
  }
  const dim = (text) => make("p", { className: "yb-dim", textContent: text });
  const wide = (text, act, main = false, pic = null) => {
    const b = make("button", { className: `yb-wide ${main ? "main" : ""}` }, pic);
    b.append(text);
    b.addEventListener("click", act);
    return b;
  };
  function showPeople() {
    const body = openSheet("Aquí ahora", "people");
    const { here, me: mine, online } = ycLive.status;
    const list = here.length ? here : [{ id: mine, name: me.username, device: "", color: "#6fd3ff" }];
    for (const guest of list) {
      const row = make("div", { className: "yb-row" });
      const text = make("div", { className: "yb-words" });
      const self = guest.id === mine || !here.length;
      text.append(make("b", { textContent: `@${guest.name}` }), make("span", { textContent: self && guest.device ? `${guest.device === "Computadora" ? "Esta" : "Este"} ${guest.device}` : guest.device }));
      const mark = make("i", self ? { textContent: "Tú" } : { className: "dot" });
      mark.style.setProperty("--c", guest.color);
      row.append(face(guest), text, mark);
      body.append(row);
    }
    if (invite) body.append(wide("Copiar enlace para invitar", invite, false, "link"));
    body.append(dim(online || !ycLib.LIVE ? "Cada cambio se guarda solo. La versión nueva se crea cuando sale el último." : "Sin conexión en vivo por ahora: tus cambios se guardan y les llegan cuando vuelva."));
  }
  people.addEventListener("click", showPeople);
  more.addEventListener("click", () => {
    const body = openSheet(name.textContent || "Canción", "more");
    if (invite) body.append(wide("Copiar enlace para invitar", invite, false, "link"));
    const ask = (what) => () => { closeSheet(); ycPanels.act({ do: what }).catch((err) => toast(err.message)); };
    body.append(wide("Exportar", ask("export")), wide("Ajustes", ask("settings")));
    body.append(wide("Salir y ver las versiones", () => { closeSheet(); back.click(); }));
  });

  // ---- Words that go by themselves ----
  let toasts = null;
  let said = 0;
  function toast(text) {
    toasts ??= document.body.appendChild(make("div", { id: "yc-toast" }));
    toasts.textContent = text;
    toasts.classList.add("on");
    clearTimeout(said);
    said = setTimeout(() => toasts.classList.remove("on"), 2600);
  }

  const css = `
    :root { --yb-top: calc(48px + env(safe-area-inset-top)); --yb-low: calc(56px + env(safe-area-inset-bottom)); }
    body #the_canvas_id { position: fixed !important; top: var(--yb-top) !important; left: 0; width: 100% !important; height: calc(100% - var(--yb-top) - var(--yb-low)) !important; }
    #yc-bar, #yc-dock, .yb-sheet, #yc-toast { font: 14px/1.25 Inter, system-ui, -apple-system, sans-serif; color: #f2f4f7; -webkit-user-select: none; user-select: none; box-sizing: border-box; }
    #yc-bar { position: fixed; inset: 0 0 auto; height: var(--yb-top); padding: env(safe-area-inset-top) calc(4px + env(safe-area-inset-right)) 0 calc(4px + env(safe-area-inset-left)); z-index: 10; display: flex; align-items: center; gap: 2px; background: #14171c; }
    #yc-bar button, #yc-bar a, #yc-dock button, .yb-sheet button { font: inherit; color: inherit; border: 0; background: none; touch-action: manipulation; text-decoration: none; }
    .yb-icon { width: 44px; height: 44px; display: grid; place-items: center; padding: 0; flex: none; }
    .yb-words { flex: 1; min-width: 0; } .yb-words b, .yb-words span { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .yb-words b { font-weight: 700; font-size: 15px; }
    #yc-status { font-size: 12px; color: #9aa3b2; min-height: 15px; } #yc-status.ok { color: #4ecb8b; } #yc-status.err { color: #ff9a9a; white-space: normal; max-height: 30px; }
    #yc-bar #yc-keep { background: #e0294a; padding: 9px 14px; border-radius: 20px; font-weight: 700; } #yc-keep[hidden] { display: none; }
    #yc-people.some { width: auto; display: flex; padding: 0 6px 0 14px; } .yb-face { width: 30px; height: 30px; border-radius: 50%; display: inline-grid; place-items: center; overflow: hidden; background: linear-gradient(135deg, #ff4f8d, #7b3ff2); border: 2px solid var(--c); font-weight: 800; font-size: 12px; flex: none; box-sizing: border-box; } #yc-people .yb-face { margin-left: -9px; } .yb-face img { grid-area: 1 / 1; width: 100%; height: 100%; object-fit: cover; }
    #yc-dock { position: fixed; inset: auto 0 0; height: var(--yb-low); padding: 0 env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left); z-index: 10; display: flex; justify-content: space-around; align-items: center; background: #14171c; border-top: 1px solid #262b33; }
    #yc-dock button { display: grid; justify-items: center; gap: 3px; font-size: 11.5px; font-weight: 600; min-width: 58px; min-height: 50px; align-content: center; } #yc-dock .live { color: #8f98ff; }
    .yb-sheet { position: fixed; inset: 0; z-index: 25; background: rgba(0,0,0,.55); display: flex; align-items: flex-end; justify-content: center; touch-action: auto; }
    .yb-sheet > section { width: min(100%, 560px); max-height: calc(92% - env(safe-area-inset-top)); display: flex; flex-direction: column; background: #1b1e24; border-radius: 20px 20px 0 0; padding: 12px 18px calc(18px + env(safe-area-inset-bottom)); box-sizing: border-box; }
    .yb-head { display: flex; align-items: center; justify-content: space-between; flex: none; } .yb-head h2 { font-size: 18px; margin: 0; } .yb-head .yb-icon { margin-right: -10px; } .yb-body { overflow-y: auto; overscroll-behavior: contain; min-height: 0; -webkit-overflow-scrolling: touch; }
    .yb-row { display: flex; align-items: center; gap: 13px; min-height: 66px; } .yb-row .yb-face { width: 44px; height: 44px; font-size: 17px; } .yb-row .yb-words span { color: #9aa3b2; margin-top: 2px; } .yb-row i { font-style: normal; font-weight: 700; color: #ff6f88; } .yb-row i.dot { width: 14px; height: 14px; border-radius: 50%; background: var(--c); }
    .yb-sheet .yb-wide { width: 100%; min-height: 50px; border-radius: 25px; background: #2a2f38; font-weight: 700; font-size: 15px; margin-top: 10px; display: flex; align-items: center; justify-content: center; gap: 9px; } .yb-sheet .yb-wide.main { background: #e0294a; }
    .yb-dim { color: #9aa3b2; font-size: 13.5px; margin: 14px 0 4px; }
    #yc-toast { position: fixed; z-index: 12; left: 50%; bottom: calc(var(--yb-low) + 128px); transform: translateX(-50%); max-width: 86vw; background: #2a2f38; border-radius: 22px; padding: 11px 18px; font-weight: 600; opacity: 0; transition: opacity .2s; pointer-events: none; text-align: center; } #yc-toast.on { opacity: 1; }
    @media (max-height: 520px) { :root { --yb-top: calc(42px + env(safe-area-inset-top)); --yb-low: 0px; } #yc-dock { inset: env(safe-area-inset-top) 150px auto auto; height: 42px; padding: 0; border: 0; background: none; z-index: 11; } #yc-dock button { display: flex; min-width: 0; min-height: 40px; padding: 0 9px; } #yc-dock svg { width: 17px; } #yc-bar .yb-words { max-width: 30vw; margin-right: auto; } #yc-toast { bottom: 90px; } }
    @media (prefers-reduced-motion: reduce) { #yc-toast { transition: none; } }`;
  document.head.append(make("style", { textContent: css }));
  addEventListener("DOMContentLoaded", () => document.body.append(top, dock));
  ycLive.listen(faces);
  undo.addEventListener("click", () => ycPanels.act({ do: "undo" }));

  return {
    toast, openSheet, closeSheet, still, make, wide, dim, icon, back, keep, status, discord, ICON,
    // What the bars say of the song and of who is in it.
    song(title) { name.textContent = title; },
    who(user, faces, copy) {
      [me, photos, invite] = [user, faces, copy];
      people.hidden = !copy && !ycLib.LIVE;
    },
    // No undo or tracks before there is an editor, nor in a song only to look at.
    reading(on) { for (const b of [undo, ...dock.children]) b.disabled = on; },
  };
})();

// What goes in a song, picked on sheets over the studio (src/app/panels.rs): a new track, a plugin's preset, a voice
// preset (`ycPanels`); and the voice presets themselves, which the library shows in their own tab too (`ycVoice`). In
// the web studio and in the Mac app's pane; `start` says how each talks to the editor.
const ycUI = (() => {
  const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt()};`);
  const svg = (d, size = 22) => `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${d}</svg>`;
  const ICON = {
    play: '<svg aria-hidden="true" width="16" height="16" viewBox="0 0 18 18"><path d="M4.500 2l11 7-11 7z" fill="currentColor"/></svg>',
    pause: '<svg aria-hidden="true" width="16" height="16" viewBox="0 0 18 18"><path d="M4 3h3.500v12H4zM10.500 3H14v12h-3.500z" fill="currentColor"/></svg>',
    wait: '<svg class="pn-turn" aria-hidden="true" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M12 3a9 9 0 1 1-9 9"/></svg>',
    plus: svg('<path d="M12 5v14M5 12h14"/>', 20), close: svg('<path d="M6 6l12 12M18 6L6 18"/>'), back: svg('<path d="M15 5l-7 7 7 7"/>'), on: svg('<path d="M9 5l7 7-7 7"/>', 18),
    more: svg('<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="2.600"/>', 20), check: svg('<path d="M5 13l4 4 10-10"/>', 20),
    find: svg('<circle cx="11" cy="11" r="6.500"/><path d="M16 16l4 4"/>', 18), share: svg('<path d="M12 15V4M8 7.500L12 4l4 3.500M5 13v6h14v-6"/>', 18),
    pen: svg('<path d="M4 20l1-4L16.500 4.500l3 3L8 19z"/>'), bin: svg('<path d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"/>'),
    voice: svg('<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/>'),
    audio: svg('<path d="M4 10v4M8 7v10M12 4v16M16 8v8M20 10v4"/>'),
    drums: svg('<rect x="4" y="4" width="6" height="6" rx="1.500"/><rect x="14" y="4" width="6" height="6" rx="1.500"/><rect x="4" y="14" width="6" height="6" rx="1.500"/><rect x="14" y="14" width="6" height="6" rx="1.500"/>'),
    instrument: svg('<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M9 5v14M15 5v14"/>'),
    effects: svg('<path d="M6 4v6M6 14v6M12 4v2M12 10v10M18 4v9M18 17v3"/><circle cx="6" cy="12" r="2"/><circle cx="12" cy="8" r="2"/><circle cx="18" cy="15" r="2"/>'),
  };
  // The editor listens on the whole page for keys and touches: what happens here stays here.
  const still = (el) => {
    for (const type of ["keydown", "keyup", "keypress", "paste", "touchstart", "touchend", "touchmove", "pointerdown", "pointerup", "pointermove", "mousedown", "mouseup", "wheel"]) el.addEventListener(type, (e) => e.stopPropagation());
    return el;
  };
  const open = [];
  // A sheet from below, or the whole page with `tall`. `closed`: it went, by whatever way.
  function sheet(title, { tall = false, closed, under = false } = {}) {
    const root = still(document.createElement("div"));
    root.className = `pn ${tall ? "tall" : ""}`;
    root.innerHTML = `<section role="dialog" aria-modal="true" aria-label="${esc(title)}"><header>${under ? `<button class="pn-ic" data-pn="shut" aria-label="Atrás">${ICON.back}</button>` : ""}<h2>${esc(title)}</h2>${under ? "" : `<button class="pn-ic" data-pn="shut" aria-label="Cerrar">${ICON.close}</button>`}</header><div class="pn-body"></div></section>`;
    const here = {
      root,
      body: root.querySelector(".pn-body"),
      foot: (html) => {
        root.querySelector("footer")?.remove();
        if (html) root.firstElementChild.insertAdjacentHTML("beforeend", `<footer>${html}</footer>`);
      },
      close() {
        const at = open.indexOf(here);
        if (at < 0) return;
        open.splice(at, 1);
        root.remove();
        closed?.();
      },
    };
    root.addEventListener("click", (e) => {
      if (e.target === root || e.target.closest('[data-pn="shut"]')) return here.close();
      const b = e.target.closest("[data-do]");
      if (b) here.on?.(b.dataset.do, b);
    });
    open.push(here);
    document.body.append(root);
    return here;
  }
  addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || !open.length) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    open.at(-1).close();
  }, true);
  const say = (title, sub, tag = "") => `<span class="pn-t"><b>${esc(title)}</b>${sub ? `<small>${esc(sub)}</small>` : ""}${tag}</span>`;
  const row = (what, icon, title, sub = "", more = "") => `<button class="pn-row ${more}" data-do="${what}">${icon}${say(title, sub)}</button>`;
  // A name asked for: null when it was closed.
  const ask = (title, value, label, under = true) => new Promise((ok) => {
    let answer = null;
    const s = sheet(title, { under, closed: () => ok(answer) });
    s.body.innerHTML = `<form><input class="pn-in" maxlength="60" autocomplete="off" value="${esc(value)}"><button class="pn-main">${esc(label)}</button></form>`;
    const input = s.body.querySelector("input");
    s.body.firstElementChild.addEventListener("submit", (e) => {
      e.preventDefault();
      answer = input.value.trim();
      if (answer) s.close();
    });
    input.focus();
    input.select();
  });
  const css = `
    .pn { position: fixed; inset: 0; z-index: 30; background: rgba(0,0,0,.55); display: flex; align-items: flex-end; justify-content: center; font: 15px/1.3 Inter, system-ui, -apple-system, sans-serif; color: #f2f4f7; -webkit-user-select: none; user-select: none; touch-action: auto; }
    .pn > section { width: min(100%, 560px); max-height: calc(92% - env(safe-area-inset-top)); display: flex; flex-direction: column; background: #1b1e24; border-radius: 20px 20px 0 0; box-sizing: border-box; padding-bottom: env(safe-area-inset-bottom); }
    .pn.tall > section { height: calc(100% - 8px - env(safe-area-inset-top)); max-height: none; background: #111317; }
    .pn header { display: flex; align-items: center; gap: 4px; padding: 10px 10px 4px 18px; flex: none; } .pn header h2 { font-size: 18px; margin: 0; flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .pn header .pn-ic:first-child { margin-left: -12px; }
    .pn button, .yv button { font: inherit; color: inherit; border: 0; background: none; padding: 0; touch-action: manipulation; cursor: pointer; } .pn button:disabled { opacity: .45; }
    .pn button:focus-visible, .yv button:focus-visible, .pn input:focus-visible { outline: 2px solid #6fd3ff; outline-offset: 2px; }
    .pn-ic { width: 44px; height: 44px; display: grid; place-items: center; flex: none; }
    .pn-body { overflow-y: auto; overscroll-behavior: contain; -webkit-overflow-scrolling: touch; min-height: 0; padding: 4px 18px 18px; } .pn.tall .pn-body { flex: 1; }
    .pn footer { flex: none; padding: 12px 18px 14px; background: #1b1e24; display: flex; align-items: center; gap: 12px; }
    .pn h3, .yv h3 { font-size: 15.5px; margin: 20px 0 6px; } .pn-dim { color: #9aa3b2; font-size: 14px; margin: 12px 0; }
    .pn-four { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; margin-top: 8px; } .pn .pn-four button { background: #262a32; border-radius: 14px; padding: 14px; text-align: left; display: flex; flex-direction: column; gap: 8px; min-height: 108px; } .pn-four .voice { color: #ff6f88; } .pn-four .audio { color: #ff9a4d; } .pn-four .drums { color: #4ecb8b; } .pn-four .instrument { color: #62a8ff; } .pn-four .pn-t { color: #f2f4f7; }
    .pn-t { flex: 1; min-width: 0; text-align: left; } .pn-t b, .pn-t small { display: block; overflow: hidden; text-overflow: ellipsis; } .pn-row .pn-t b, .pn-row .pn-t small, .pn-item .pn-t b, .pn-item .pn-t small { white-space: nowrap; } .pn-t b { font-weight: 700; } .pn-t small { font-size: 13px; color: #9aa3b2; margin-top: 1px; }
    .pn .pn-row { width: 100%; display: flex; align-items: center; gap: 14px; min-height: 58px; } .pn-row > svg:first-child { width: 22px; flex: none; } .pn-row > svg:last-child { color: #9aa3b2; } .pn-row.red { color: #ff6f88; }
    .pn-item { display: flex; align-items: center; gap: 13px; min-height: 62px; } .pn-item.on { outline: 2px solid #ff6f88; border-radius: 14px; padding: 0 10px; margin: 0 -4px; }
    .pn .pn-pb, .yv .pn-pb { width: 44px; height: 44px; border-radius: 50%; background: #f2f4f7; color: #111317; display: grid; place-items: center; flex: none; } .pn .pn-pb.on, .yv .pn-pb.on { background: #e0294a; color: #fff; }
    .pn .pn-add { width: 44px; height: 44px; border-radius: 50%; background: #262a32; display: grid; place-items: center; flex: none; }
    .pn-tile { width: 44px; height: 44px; border-radius: 11px; display: grid; place-items: center; font-weight: 800; font-size: 18px; color: #fff; background: linear-gradient(135deg, var(--a), var(--b)); flex: none; }
    .pn-find { display: flex; align-items: center; gap: 10px; background: #1f232b; border-radius: 14px; padding: 0 14px; color: #9aa3b2; } .pn-find input { flex: 1; min-width: 0; height: 46px; background: none; border: 0; outline: 0; color: #f2f4f7; font: inherit; font-size: 16px; -webkit-user-select: text; user-select: text; }
    .pn-tiles, .pn-chips { display: flex; gap: 14px; overflow-x: auto; margin: 14px -18px 0; padding: 5px 18px 2px; scrollbar-width: none; flex: none; } .pn-tiles::-webkit-scrollbar, .pn-chips::-webkit-scrollbar { display: none; }
    .pn .pn-tiles button { flex: none; width: 68px; display: grid; justify-items: center; gap: 6px; font-size: 12.5px; font-weight: 600; color: #9aa3b2; } .pn-tiles .pn-tile { width: 58px; height: 58px; border-radius: 14px; font-size: 22px; } .pn-tiles button span:last-child { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .pn-tiles .on { color: #f2f4f7 !important; } .pn-tiles .on .pn-tile { box-shadow: 0 0 0 3px #111317, 0 0 0 5px #f2f4f7; }
    .pn-chips, .yv-chips { gap: 8px; } .pn .pn-chips button, .yv .yv-chips button { flex: none; height: 40px; padding: 0 16px; border-radius: 20px; background: #262a32; font-weight: 600; font-size: 14px; white-space: nowrap; } .pn .pn-chips .on, .yv .yv-chips .on { background: #f2f4f7; color: #111317; }
    .pn-two { display: grid; grid-template-columns: 1fr 1fr; gap: 4px; background: #1b1e25; border-radius: 14px; padding: 4px; margin-bottom: 12px; } .pn .pn-two button { height: 40px; border-radius: 11px; font-weight: 650; text-align: center; color: #9aa3b2; } .pn .pn-two .on { background: #f2f4f7; color: #111317; } .pn-like { flex: none; min-width: 42px; text-align: right; font-size: 15px; font-variant-numeric: tabular-nums; }
    .pn-sheetin .pn-chips { margin-bottom: 8px; }
    .pn .pn-main, .yv .pn-main { background: #e0294a; color: #fff; font-weight: 700; border-radius: 25px; min-height: 48px; padding: 0 22px; } .pn form .pn-main { width: 100%; margin-top: 12px; } .pn .pn-side, .yv .pn-side { background: #2a2f38; font-weight: 700; border-radius: 25px; min-height: 48px; padding: 0 20px; } .pn footer .grow { flex: 1; } .pn .main { background: #e0294a; }
    .pn-in { width: 100%; box-sizing: border-box; height: 50px; border-radius: 14px; border: 0; background: #2a2f38; color: #f2f4f7; font: inherit; font-size: 16px; padding: 0 16px; margin-top: 6px; -webkit-user-select: text; user-select: text; }
    .pn-line { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 52px; } .pn select { appearance: none; -webkit-appearance: none; background: #2a2f38; color: #f2f4f7; border: 0; border-radius: 22px; height: 42px; padding: 0 18px; font: inherit; font-weight: 700; font-size: 16px; max-width: 62%; }
    .pn-turn { animation: pn-turn .8s linear infinite; } @keyframes pn-turn { to { transform: rotate(1turn); } } @media (prefers-reduced-motion: reduce) { .pn-turn { animation-duration: 3s; } }
    .yv { padding: 0 16px 30px; } .yv-chips { display: flex; margin: 4px 0 16px; } .yv-card { background: #1b1e24; border-radius: 16px; padding: 14px; margin-bottom: 12px; } .yv-card .pn-item { min-height: 0; } .yv-two { display: flex; gap: 10px; margin-top: 14px; } .yv .yv-two button { flex: 1; min-height: 44px; display: flex; align-items: center; justify-content: center; gap: 9px; }
    .yv .yv-new { width: 100%; background: #232831; border-radius: 26px; min-height: 52px; font-weight: 700; display: flex; align-items: center; justify-content: center; gap: 9px; } .yv-none { text-align: center; padding: 60px 14px; } .yv-none .pic { width: 76px; height: 76px; border-radius: 14px; background: #232831; color: #ff6f88; display: grid; place-items: center; margin: 0 auto 20px; } .yv-none .pic svg { width: 38px; height: 38px; } .yv-none h3 { font-size: 20px; margin: 0 0 8px; } .yv-none .pn-main { display: inline-flex; align-items: center; gap: 8px; margin-top: 8px; }
    .yv .yv-with { color: #9aa3b2; font-size: 14px; min-height: 44px; text-decoration: underline; text-underline-offset: 3px; }`;
  document.head.append(Object.assign(document.createElement("style"), { textContent: css }));
  return { esc, ICON, sheet, say, row, ask, still, open };
})();

globalThis.ycVoice = (() => {
  const { esc, ICON, sheet, say, row, ask } = ycUI;
  let tools = null; // api, toast, user, use(preset), create(), requests() of the page it is in
  let list = null; // promise of the user's presets
  let home = null; // the tab's element
  let whose = "mine";
  let sounds = { id: null, ready: false };
  let asked = [];
  const load = (again = false) => {
    if (again) list = null;
    list ??= tools.api("voice").then((d) => d.presets);
    list.catch(() => { list = null; });
    return list;
  };
  const pb = (id, label) => `<button class="pn-pb" data-do="play" data-id="${esc(id)}" data-yv="${esc(id)}" aria-label="Oír ${esc(label)}">${ICON.play}</button>`;
  function mark(id, ready = true) {
    sounds = { id, ready };
    for (const b of document.querySelectorAll("[data-yv]")) {
      const on = id !== null && b.dataset.yv === id;
      b.classList.toggle("on", on);
      b.innerHTML = on ? (ready ? ICON.pause : ICON.wait) : ICON.play;
    }
  }
  function stop() {
    if (sounds.id === null) return;
    mark(null);
    ycPlugins.stop();
  }
  // Tried on a voice: an example one, the user's, or one of a song (`ycPlugins.voice`).
  async function play(p) {
    if (sounds.id === p.id) return stop();
    mark(p.id, false);
    last = p;
    try {
      if (await ycPlugins.hear({ id: `voice ${p.id} ${p.updated ?? ""}`, name: p.name, modules: p.modules }) && sounds.id === p.id) mark(p.id);
    } catch (err) {
      if (sounds.id === p.id) mark(null);
      tools.toast(err.message, 4000);
    }
  }
  let last = null;
  function pickVoice() {
    const s = sheet("¿Con qué voz se oye?");
    const { from } = ycPlugins.voice;
    const one = (id, title, sub) => row(id, ICON[id === "made" ? "audio" : id === "mine" ? "voice" : "drums"], title, sub, from === id ? "on" : "");
    s.body.innerHTML = one("mine", "Tu voz", "Grabas 10 segundos") + one("song", "Una canción", "Escoges su pista de voz") + one("made", "Voz de ejemplo", "Hecha por computadora");
    s.on = (what) => {
      s.close();
      stop();
      ({ mine: ycPlugins.voice.record, song: ycPlugins.voice.fromSong, made: ycPlugins.voice.made })[what]();
    };
  }
  // The voice changed (`voiced` of plugins.js).
  function voiced() {
    if (home) draw();
    if (last) play(last);
  }

  // ---- What each preset has ----
  function menu(p, done) {
    const s = sheet(p.name);
    s.body.innerHTML = row("rename", ICON.pen, "Cambiar el nombre") + row("share", ICON.share, "Compartir", "Tu amigo recibe su propia copia") + row("gone", ICON.bin, "Borrar", "Lo puedes recuperar por 30 días", "red");
    s.on = async (what) => {
      s.close();
      try {
        if (what === "share") return await share(p);
        if (what === "rename") {
          const name = await ask("Cambiar el nombre", p.name, "Guardar", false);
          if (!name || name === p.name) return;
          await tools.api(`voice/${encodeURIComponent(p.id)}`, { method: "PATCH", json: { name } });
        } else {
          await tools.api(`voice/${encodeURIComponent(p.id)}`, { method: "DELETE" });
          tools.toast(`${p.name} está en la papelera`);
        }
        stop();
        await load(true);
        done();
      } catch (err) {
        tools.toast(err.message, 4000);
      }
    };
  }
  async function share(p) {
    const who = await ask(`Compartir «${p.name}»`, "", "Enviar", false).then((name) => name?.replace(/^@/, ""));
    if (!who) return;
    await tools.api(`voice/${encodeURIComponent(p.id)}/share`, { json: { username: who } });
    tools.toast(`Enviado a @${who}. Lo ve cuando lo acepte.`, 3500);
  }
  const keep = async ({ name, says, modules }) => {
    await tools.api("voice", { json: { name, says, modules } });
    return load(true);
  };

  // ---- The tab ----
  async function mount(el, given) {
    tools = given;
    ycPlugins.given = { voiced };
    if (home !== el) el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-do]");
      if (b) act(b.dataset.do, b.dataset.id);
    });
    home = el;
    el.className = "yv";
    if (!list) el.innerHTML = '<p class="pn-dim">Abriendo tus presets…</p>';
    const requests = tools.api("requests").then((d) => d.requests.filter((r) => r.type === "voice"), () => []);
    const plugins = ycPlugins.groups.length ? null : tools.api("plugins").then((d) => ycPlugins.read(d, tools), () => {});
    try {
      await load(true);
      asked = await requests;
      await plugins;
      if (home === el) await draw();
    } catch (err) {
      el.innerHTML = `<p class="pn-dim">${esc(err.message)}</p>`;
    }
  }
  const card = (p) => `<div class="yv-card"><div class="pn-item">${pb(p.id, p.name)}${say(p.name, [p.says, p.from && `de @${p.from}`].filter(Boolean).join(" · "))}<button class="pn-ic" data-do="menu" data-id="${esc(p.id)}" aria-label="Opciones de ${esc(p.name)}">${ICON.more}</button></div>
    <div class="yv-two"><button class="pn-main" data-do="use" data-id="${esc(p.id)}">Usar</button><button class="pn-side" data-do="share" data-id="${esc(p.id)}">${ICON.share}Compartir</button></div></div>`;
  async function draw() {
    const all = await load();
    const mine = all.filter((p) => (whose === "mine" ? !p.from : p.from));
    const chips = `<div class="yv-chips"><button data-do="mine" class="${whose === "mine" ? "on" : ""}">Míos</button><button data-do="friends" class="${whose === "friends" ? "on" : ""}">De amigos${asked.length ? ` · ${asked.length}` : ""}</button></div>`;
    const waiting = asked.map((r) => `<div class="yv-card"><div class="pn-item">${ICON.voice}${say(r.name, `@${r.from} te lo comparte`)}</div><div class="yv-two"><button class="pn-main" data-do="yes" data-id="${esc(r.id)}">Aceptar</button><button class="pn-side" data-do="no" data-id="${esc(r.id)}">No, gracias</button></div></div>`).join("");
    const hears = mine.length ? `<button class="yv-with" data-do="with">Se oyen con: ${esc(ycPlugins.voice.says())}</button>` : "";
    const none = whose === "mine"
      ? `<div class="yv-none"><div class="pic">${ICON.voice}</div><h3>Aún no tienes presets de voz</h3><p class="pn-dim">Crea uno con tu voz, o acepta los que te compartan tus amigos.</p><button class="pn-main" data-do="new">${ICON.plus}Crear preset de voz</button></div>`
      : waiting ? "" : '<p class="pn-dim">Aquí salen solo los que aceptes. Los tuyos no los ve nadie hasta que los compartas.</p>';
    home.innerHTML = `${chips}${whose === "friends" ? waiting : ""}${mine.map(card).join("") || none}${whose === "mine" && mine.length ? `<button class="yv-new" data-do="new">${ICON.plus}Crear preset de voz</button>` : ""}${hears}`;
    mark(sounds.id, sounds.ready);
  }
  async function act(what, id) {
    const p = id && (await load()).find((x) => x.id === id);
    if (what === "mine" || what === "friends") { whose = what; return draw(); }
    if (what === "play") return play(p);
    if (what === "menu") return menu(p, draw);
    if (what === "share") return share(p).catch((err) => tools.toast(err.message, 4000));
    if (what === "use") { stop(); return tools.use(p); }
    if (what === "with") return pickVoice();
    if (what === "new") return create();
    try {
      await tools.api(`requests/${encodeURIComponent(id)}`, { method: what === "yes" ? "POST" : "DELETE" });
      asked = asked.filter((r) => r.id !== id);
      if (what === "yes") tools.toast("Ya es tuyo ✓");
      await load(true);
    } catch (err) {
      tools.toast(err.message, 4000);
    }
    draw();
  }
  // A new one: from a base, tried on a voice, or from a track of a song.
  async function create() {
    stop();
    const s = sheet("Crear preset de voz", { closed: stop });
    s.body.innerHTML = `${row("song", ICON.voice, "Desde una canción", "Ajustas los efectos de tu voz y los guardas", "")}<h3>O empieza con una base</h3><p class="pn-dim">Abriendo…</p>`;
    let bases = [];
    s.on = async (what, b) => {
      if (what === "song") { s.close(); return tools.use(null); }
      const p = bases.find((x) => x.id === b.dataset.id);
      if (what === "play") return play(p);
      const name = await ask("¿Cómo se llama?", p.name, "Guardar");
      if (!name) return;
      try {
        await keep({ ...p, name });
        s.close();
        whose = "mine";
        tools.toast(`${name} está en tus presets ✓`);
        if (home) draw();
      } catch (err) {
        tools.toast(err.message, 4000);
      }
    };
    try {
      bases = JSON.parse((await ycBeats.audio.engine()).voice_starts()).map((p, i) => ({ ...p, id: `base ${i}` }));
      s.body.querySelector("p").outerHTML = bases.map((p) => `<div class="pn-item">${pb(p.id, p.name)}${say(p.name, p.about)}<button class="pn-add" data-do="take" data-id="${p.id}" aria-label="Guardar ${esc(p.name)}">${ICON.plus}</button></div>`).join("");
    } catch (err) {
      s.body.querySelector("p").textContent = err.message;
    }
  }
  return { mount, load, menu, keep, stop, set tools(value) { tools = value; }, leave: () => { stop(); home = null; } };
})();

globalThis.ycPanels = (() => {
  const { esc, ICON, sheet, say, row, ask } = ycUI;
  let tools = null; // api, toast, user, act(json), add(preset, channel), beats()
  let state = null; // what the editor last said (`panel_state`)
  let asks = 0;
  const waiting = new Map(); // ask → what takes its answer
  const keep = (key, value) => { try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* full or private */ } };
  const kept = (key, or) => { try { return JSON.parse(localStorage.getItem(key)) ?? or; } catch { return or; } };

  // Asks the editor something and waits for its answer.
  function act(ask) {
    const reply = ++asks;
    return new Promise((ok, no) => {
      const late = setTimeout(() => { waiting.delete(reply); no(new Error("El estudio no respondió. Intenta otra vez.")); }, 8000);
      waiting.set(reply, (answer) => {
        clearTimeout(late);
        if (answer.failed) no(new Error(answer.failed));
        else ok(answer);
      });
      tools.act(JSON.stringify({ ...ask, reply }));
    });
  }
  const doIt = (ask) => act(ask).catch((err) => { tools.toast(err.message, 4000); return null; });
  async function record(sound, plugin, mac) {
    tools.toast(`Grabando el sonido de ${plugin.name} para cuando la Mac esté apagada…`);
    try {
      await tools.recorded(sound, await ycMacWindow.sound(plugin, mac), act);
      tools.toast(`${plugin.name} ya suena en la canción sin la Mac ✓`);
    } catch (err) {
      if (err) tools.toast(`No se grabó el sonido de ${plugin.name}: ${err.message}`, 5000);
    }
  }
  // What the editor says: an answer, or that one of its own buttons opens a panel.
  function told(text) {
    const said = typeof text === "string" ? JSON.parse(text) : text;
    if (said.reply) {
      waiting.get(said.reply)?.(said);
      return waiting.delete(said.reply);
    }
    if (said.window) {
      const { channel, module, ...plugin } = said.window;
      let sound = null; // what the account has no recording of yet
      return ycMacWindow.open({
        ...plugin,
        keep: async (kept) => { sound = (await doIt({ do: "window", channel, module, ...kept }))?.sound ?? null; },
        // Closed: how it was left is recorded there, for when the Mac is off.
        left: (state, mac) => sound && record(sound, { ...plugin, state }, mac),
      });
    }
    if (said.open) open(said.open, said, said.pick);
  }
  async function open(what, said = null, pick = null) {
    closeAll();
    if (what === "beats") return doIt({ do: "beats" });
    try {
      state = said ?? (await act({ do: "state" }));
    } catch (err) {
      return tools.toast(err.message, 4000);
    }
    state.into = Boolean(said?.plugin);
    if (what === "track") track();
    else if (what === "sounds") sounds();
    else if (what === "plugins") plugins(said?.plugin);
    else voice(pick);
  }
  const closeAll = () => { for (const s of [...ycUI.open]) s.close(); };
  const trackOf = (id) => state.tracks.find((t) => t.id === id);

  // ---- The account's plugins ----
  let library = null;
  function groups() {
    library ??= tools.api("plugins").then((data) => ycPlugins.read(data, tools));
    library.catch(() => { library = null; });
    return library;
  }
  const tile = (g) => `<span class="pn-tile" style="--a:${g.color};--b:color-mix(in srgb, ${g.color} 55%, #3a1a5e)">${esc(g.name.replace(/^FabFilter /i, "")[0]?.toUpperCase() ?? "?")}</span>`;
  // They are asked for again the next time.
  const changed = () => { library = null; };
  const recent = () => kept("yc-recent", []);

  // ---- A new track ----
  async function track() {
    const s = sheet("Agregar pista");
    const four = [["voice", "Grabar voz", "Con el micrófono"], ["audio", "Audio", "Un archivo o tus sonidos"], ["drums", "Drums", "Beats listos o vacío"], ["instrument", "Instrumento", "Tus plugins y synths"]];
    s.body.innerHTML = `<div class="pn-four">${four.map(([id, title, sub]) => `<button data-do="${id}"><span class="${id}">${ICON[id]}</span>${say(title, sub)}</button>`).join("")}</div><div class="last"></div>
      <button class="pn-row" data-do="more">${say("Más: efectos, rack y synths básicos")}${ICON.on}</button>`;
    let last = [];
    s.on = (what, b) => {
      if (what === "more") return basics();
      s.close();
      if (what === "instrument") return plugins(null, false);
      if (what === "drums") return drums();
      if (what === "again") return add(last.find((p) => p.id === b.dataset.id));
      doIt({ do: "track", kind: what });
    };
    if (!recent().length) return;
    const all = (await groups().catch(() => [])).flatMap((g) => g.presets);
    last = recent().map((id) => all.find((p) => p.id === id)).filter((p) => p && !p.group.fx).slice(0, 3);
    if (last.length) s.body.querySelector(".last").innerHTML = `<h3>Usados hace poco</h3>${last.map((p) => `<button class="pn-row" data-do="again" data-id="${esc(p.id)}">${tile(p.group)}${say(p.group.name, p.name)}${ICON.plus}</button>`).join("")}`;
  }
  const sounds = () => ycBeats.sounds({ drop: tools.drop, more: ["🎹  Instrumento, audio, voz o beat", track] });
  function drums() {
    const s = sheet("Drums");
    s.body.innerHTML = row("sounds", ICON.audio, "Tus sonidos", "Kicks, snares, 808… uno por uno") + row("beats", ICON.drums, "Beats listos", "Los tuyos y los que vienen, probados sobre tu canción") + row("drums", ICON.plus, "Vacío", "Armas tu propio kit y su ritmo");
    s.on = (what) => {
      s.close();
      if (what === "sounds") return sounds();
      doIt(what === "beats" ? { do: "beats" } : { do: "track", kind: "drums" });
    };
  }
  function basics() {
    const s = sheet("Más pistas", { under: true });
    s.body.innerHTML = `${row("effects", ICON.effects, "Canal de efectos", "Varias pistas comparten sus efectos")}${row("rack", ICON.drums, "Rack", "Varios sonidos en una pista")}<h3>Sintetizadores básicos</h3>${state.synths.map((name, i) => `<button class="pn-row" data-do="synth" data-i="${i}">${ICON.instrument}${say(name)}</button>`).join("")}`;
    s.on = (what, b) => {
      closeAll();
      doIt({ do: "track", kind: what === "synth" ? state.synths[b.dataset.i] : what });
    };
  }

  // ---- Plugins ----
  const PC = "pc", OURS = "ours";
  // What its percent was measured on, as the app says it (`Alike::says`).
  const MEASURED = { setting: "con estos ajustes", knobs: "en promedio al mover sus perillas", recording: "la grabación" };
  const alike = (p) => (p.percent != null && MEASURED[p.measured] ? `igual al real, ${MEASURED[p.measured]}` : "sin medir");
  const kindOf = (p) => (p.fx ? "Efecto" : "Instrumento");
  async function plugins(at = null, fx = null) {
    const s = sheet("Plugins", { tall: true, closed: () => ycPlugins.stop() });
    s.body.innerHTML = '<p class="pn-dim">Abriendo tus plugins…</p>';
    let all;
    try {
      all = [...(await groups())];
    } catch (err) {
      all = [];
      tools.toast(err.message, 4000);
    }
    if (!s.root.isConnected) return;
    // Those of this computer and the ones that come with the app have no presets of the library: each is a row.
    const plain = (key, name, color, list) => list.length && all.push({ key, name, color, plugin: true, kinds: [...new Set(list.map(kindOf))], presets: list.map((p) => ({ ...p, id: p.uid, kind: kindOf(p), says: [p.format, key === PC && mute(p) ? "en el navegador no suena hasta mapearlo" : null].filter(Boolean).join(" · ") })) });
    // An effect of this computer is heard in the browser by its map, once it has one; an instrument, by the recording that
    // the app makes of it while it is used.
    const ending = (name) => ` ${ycPlugins.plain(name).split(/[^a-z0-9]+/).filter(Boolean).join(" ")}`;
    const same = (a, b) => { const [x, y] = [ending(a), ending(b)]; return x.length > 1 && y.length > 1 && (x.endsWith(y) || y.endsWith(x)); };
    const mute = (p) => p.fx && !all.some((g) => !g.plugin && g.fx && (same(p.name, g.name) || same(p.name, g.source ?? g.name)));
    plain(PC, "Tu Mac", "#8f98ff", state.installed);
    plain(OURS, "De YC Studio", "#e0294a", state.ours);
    // On a voice it is an effect that is looked for.
    const voiced = fx ?? trackOf(state.channel)?.kind === "voice";
    all.sort((a, b) => (voiced ? b.fx - a.fx : a.fx - b.fx) || 0);
    if (!all.length) {
      s.body.innerHTML = '<p class="pn-dim">Todavía no tienes plugins. En la app de Mac, abre la Biblioteca y toca Plugins para agregar los tuyos.</p>';
      return;
    }
    // Two tabs: the real ones, of this computer and of the app, and those mapped or recorded, which say how alike they are.
    const last = recent().map((id) => all.find((g) => g.presets.some((p) => p.id === id))).find(Boolean);
    let g = all.find((x) => at && x.name.toLowerCase() === at.toLowerCase()) ?? all.find((x) => at && x.source?.toLowerCase() === at.toLowerCase()) ?? (fx === null && !voiced && !state.installed.length ? last : null);
    let mapped = g ? !g.plugin : kept("yc-mapped", !state.installed.length);
    const inTab = () => all.filter((x) => !x.plugin === mapped);
    if (!inTab().length) mapped = !mapped;
    g ??= inTab()[0];
    const first = (x) => (x.plugin && x.kinds.length > 1 && (voiced || fx === false) ? (voiced ? "Efecto" : "Instrumento") : null);
    let kind = g ? first(g) : null, query = "", shown = 60, picked = null;
    s.body.innerHTML = `<nav class="pn-two" aria-label="Cuáles"><button data-do="tab" data-tab="">Normales</button><button data-do="tab" data-tab="1">Mapeados</button></nav><label class="pn-find">${ICON.find}<input type="search" placeholder="Buscar plugin o preset" autocomplete="off" aria-label="Buscar plugin o preset"></label><div class="base"><nav class="pn-tiles" aria-label="Plugins"></nav><nav class="pn-chips" aria-label="Categorías"></nav></div><div class="rows"></div>`;
    const [rows, input] = [s.body.querySelector(".rows"), s.body.querySelector("input")];
    const words = () => ycPlugins.plain(query).split(/\s+/).filter(Boolean);
    const list = () => {
      const w = words();
      if (!w.length) return (g?.presets ?? []).filter((p) => !kind || p.kind === kind);
      return inTab().flatMap((x) => x.presets.map((p) => [x, p])).filter(([x, p]) => { const t = ycPlugins.plain(`${p.name} ${p.kind} ${x.name}`); return w.every((v) => t.includes(v)); }).map(([, p]) => p);
    };
    const groupOf = (p) => p.group ?? all.find((x) => x.plugin && x.presets.includes(p));
    const find = (id) => all.flatMap((x) => x.presets).find((p) => p.id === id);
    function draw(top = true) {
      const searching = words().length > 0;
      s.body.querySelector(".base").hidden = searching;
      for (const b of s.body.querySelectorAll(".pn-two button")) b.classList.toggle("on", Boolean(b.dataset.tab) === mapped);
      s.body.querySelector(".pn-tiles").innerHTML = inTab().map((x) => `<button data-do="plugin" data-key="${esc(x.key)}" class="${x === g ? "on" : ""}">${tile(x)}<span>${esc(x.name.replace(/^FabFilter /i, ""))}</span></button>`).join("");
      const kinds = (g?.kinds ?? []).filter(Boolean);
      s.body.querySelector(".pn-chips").innerHTML = kinds.length > 1 ? [null, ...kinds].map((k) => `<button data-do="kind" data-kind="${esc(k ?? "")}" class="${k === kind ? "on" : ""}">${esc(k ?? "Todas")}</button>`).join("") : "";
      const found = list();
      rows.innerHTML = found.slice(0, shown).map((p) => {
        const x = groupOf(p);
        const heard = x.plugin || x.fx ? tile(x.plugin ? { ...x, name: p.name } : x) : `<button class="pn-pb" data-do="play" data-id="${esc(p.id)}" data-yp-play="${esc(p.id)}" aria-label="Oír ${esc(p.name)}">${ICON.play}</button>`;
        return `<div class="pn-item">${heard}${say(p.name, [searching && x.name, x.plugin ? searching && p.kind : p.kind || (!searching && x.says), x.plugin ? p.says : alike(p)].filter(Boolean).join(" · ") || p.kind, p.in_song ? '<b class="yp-song">Grabado en canción</b>' : "")}${x.plugin ? "" : `<b class="pn-like">${p.percent != null && MEASURED[p.measured] ? `${p.percent}%` : "—"}</b>`}<button class="pn-add" data-do="add" data-id="${esc(p.id)}" aria-label="Agregar ${esc(p.name)}">${ICON.plus}</button></div>`;
      }).join("") || `<p class="pn-dim">${searching ? "Nada se llama así." : g ? "Este plugin no tiene presets guardados." : mapped ? "Todavía no has mapeado ninguno." : "Los plugins de tu computadora salen en la app de Mac."}</p>`;
      if (top) s.body.scrollTop = 0;
      ycPlugins.remark();
    }
    s.body.addEventListener("scroll", () => {
      if (s.body.scrollTop + s.body.clientHeight > s.body.scrollHeight - 500 && shown < list().length) { shown += 60; draw(false); }
    });
    input.addEventListener("input", () => { query = input.value; shown = 60; draw(); });
    s.on = (what, b) => {
      if (what === "tab") { mapped = Boolean(b.dataset.tab); keep("yc-mapped", mapped); g = inTab()[0]; kind = g ? first(g) : null; shown = 60; return draw(); }
      if (what === "plugin") { g = all.find((x) => x.key === b.dataset.key); kind = first(g); shown = 60; draw(); return s.body.querySelector(".pn-tiles .on")?.scrollIntoView({ block: "nearest", inline: "center" }); }
      if (what === "kind") { kind = b.dataset.kind || null; shown = 60; return draw(); }
      if (what === "take") { s.close(); return add(picked); }
      const p = find(b.dataset.id);
      if (what === "add") { s.close(); return add(p, groupOf(p)); }
      if (b.classList.contains("on")) return ycPlugins.stop();
      picked = p;
      ycPlugins.play(p, state.notes);
      s.foot(`${say(p.name, state.notes?.length ? "Suena con las notas de tu pista" : p.group.name)}<button class="pn-main" data-do="take">Agregar</button>`);
    };
    draw();
    s.body.querySelector(".pn-tiles .on")?.scrollIntoView({ block: "nearest", inline: "center" });
  }
  // Puts `p` in the song: an instrument on a track of its own, an effect on the track selected; both where the studio's
  // rack asked for it.
  async function add(p, g = p?.group) {
    if (!p) return;
    const on = g.fx || p.fx ? trackOf(state.channel) : null;
    try {
      if (g.plugin) await act({ do: "plugin", uid: p.uid, channel: on?.id ?? 0 });
      else {
        keep("yc-recent", [p.id, ...recent().filter((id) => id !== p.id)].slice(0, 12));
        tools.toast(`Poniendo ${p.name}…`);
        await tools.add(p, on?.id ?? 0, act);
      }
      if (on && !state.into) tools.toast(`${p.name} está en «${on.name}» ✓`);
    } catch (err) {
      tools.toast(err.message, 4000);
    }
  }

  // ---- A voice preset for a track ----
  const KEYS = ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
  async function voice(pick = null) {
    const voices = state.tracks.filter((t) => t.kind === "voice");
    let on = voices.find((t) => t.id === state.channel) ?? voices[0];
    if (!on) {
      const s = sheet("Preset de voz");
      s.body.innerHTML = `<p class="pn-dim">Esta canción todavía no tiene una pista de voz.</p>${row("voice", ICON.voice, "Grabar voz", "Con el micrófono")}${row("audio", ICON.audio, "Poner un audio", "Un archivo o tus sonidos")}`;
      s.on = (kind) => { s.close(); doIt({ do: "track", kind }); };
      return;
    }
    // `tried` sounds; `picked` is the one to use, also where there is no audio to try it on.
    let tried = null, picked = null, whose = "mine", used = false;
    const s = sheet(`Preset para «${on.name}»`, { closed: () => { if (tried && !used) tools.act(JSON.stringify({ do: "hush" })); } });
    s.root.firstElementChild.classList.add("pn-sheetin");
    // The song's own key where a voice of it is tuned; else the one last picked.
    let [key, minor] = state.key ?? kept("yc-key", [0, true]);
    let all = [];
    const what = (p) => ({ channel: on.id, name: p.name, modules: p.modules, key, minor });
    const now = () => all.find((p) => p.id === picked) ?? all.find((p) => p.name === on.preset);
    function draw() {
      s.root.querySelector("h2").textContent = `Preset para «${on.name}»`;
      const mine = all.filter((p) => (whose === "mine" ? !p.from : p.from));
      const options = KEYS.flatMap((name, i) => [true, false].map((m) => `<option value="${i},${m}" ${i === key && m === minor ? "selected" : ""}>${name} ${m ? "menor" : "mayor"}</option>`)).join("");
      s.body.innerHTML = `${voices.length > 1 ? `<nav class="pn-chips" aria-label="Pistas">${voices.map((t) => `<button data-do="track" data-id="${t.id}" class="${t === on ? "on" : ""}">${esc(t.name)}</button>`).join("")}</nav>` : ""}
        <div class="pn-line"><span>Tono de la canción</span><select aria-label="Tono de la canción">${options}</select></div>
        <nav class="pn-chips"><button data-do="mine" class="${whose === "mine" ? "on" : ""}">Míos</button><button data-do="friends" class="${whose === "friends" ? "on" : ""}">De amigos</button></nav>
        ${mine.map((p) => `<div class="pn-item ${p === now() ? "on" : ""}" data-do="pick" data-id="${esc(p.id)}"><button class="pn-pb ${p.id === tried ? "on" : ""}" data-do="try" data-id="${esc(p.id)}" aria-label="Oír ${esc(p.name)}">${p.id === tried ? ICON.pause : ICON.play}</button>${say(p.name, p.says)}<button class="pn-ic" data-do="menu" data-id="${esc(p.id)}" aria-label="Opciones de ${esc(p.name)}">${ICON.more}</button></div>`).join("") || `<p class="pn-dim">${whose === "mine" ? "Aún no tienes presets. Guarda los efectos de esta pista con «Guardar el mío», o empieza con una base." : "Aquí salen los que aceptes de tus amigos."}</p>`}
        ${whose === "mine" ? row("base", ICON.plus, "Empezar con una base", "Limpia, Rap, Melódico…") + row("assistant", ICON.pen, "Hacer uno con ChatGPT o Claude") : ""}${on.preset ? row("clear", ICON.bin, "Quitar el preset", on.preset, "red") : ""}`;
      s.body.querySelector("select").addEventListener("change", (e) => {
        const [k, m] = e.target.value.split(",");
        [key, minor] = [Number(k), m === "true"];
        keep("yc-key", [key, minor]);
        const p = all.find((x) => x.id === tried);
        if (p) doIt({ do: "try", ...what(p) });
      });
      s.foot(`<button class="pn-side grow" data-do="keep">Guardar el mío</button><button class="pn-main grow" data-do="use" ${picked ? "" : "disabled"}>Usar este</button>`);
    }
    async function attempt(p) {
      if (tried === p.id) { tried = null; draw(); return doIt({ do: "hush" }); }
      tried = picked = p.id;
      draw();
      const answer = await doIt({ do: "try", ...what(p) });
      if (!answer) { tried = null; return s.root.isConnected && draw(); }
      if (answer.missing?.length) tools.toast(`Te falta ${answer.missing.join(", ")}: suena sin eso`, 4000);
    }
    s.on = async (does, b) => {
      const p = all.find((x) => x.id === b.dataset.id);
      if (does === "track") {
        if (tried) await doIt({ do: "hush" });
        on = voices.find((t) => t.id === Number(b.dataset.id)); tried = picked = null;
        return draw();
      }
      if (does === "mine" || does === "friends") { whose = does; return draw(); }
      if (does === "pick") { picked = p.id; return draw(); }
      if (does === "try") return attempt(p);
      if (does === "menu") return ycVoice.menu(p, async () => { all = await ycVoice.load(); draw(); });
      if (does === "base") return bases(async (base) => { all = [...all.filter((x) => x.id !== base.id), base]; whose = "mine"; await attempt(base); });
      if (does === "assistant") { s.close(); return doIt({ do: "assistant", channel: on.id }); }
      if (does === "clear") { used = true; s.close(); return doIt({ do: "voice", channel: on.id, modules: [] }); }
      if (does === "use") {
        const chosen = all.find((x) => x.id === picked);
        used = true;
        s.close();
        if (await doIt({ do: "voice", ...what(chosen) })) tools.toast(`${chosen.name} está en «${on.name}» ✓`);
        return;
      }
      // Its effects as they are, as a preset of the user's.
      const has = await doIt({ do: "keep", channel: on.id });
      if (!has) return;
      const name = await ask("¿Cómo se llama tu preset?", on.preset ?? on.name, "Guardar");
      if (!name) return;
      try {
        const old = all.find((x) => x.name === name && !x.from && !x.about);
        await ycVoice.keep({ name, ...has });
        // One of the same name was this one before: it can be brought back from the bin.
        if (old) await tools.api(`voice/${encodeURIComponent(old.id)}`, { method: "DELETE" });
        await doIt({ do: "keep", channel: on.id, name });
        [all, on.preset, whose] = [await ycVoice.load(true), name, "mine"];
        tools.toast(`${name} está en tus presets ✓`);
        draw();
      } catch (err) {
        tools.toast(err.message, 4000);
      }
    };
    draw();
    try {
      all = await ycVoice.load();
      // A preset of an instrument's plugin list is what completes one that names a plugin.
      if (s.root.isConnected) draw();
      const first = pick && all.find((p) => p.id === pick);
      if (first) { whose = first.from ? "friends" : "mine"; await attempt(first); }
    } catch (err) {
      tools.toast(err.message, 4000);
    }
  }
  async function bases(done) {
    const s = sheet("Bases", { under: true });
    const list = (await doIt({ do: "starts" }))?.starts ?? [];
    s.body.innerHTML = list.map((p, i) => `<button class="pn-row" data-do="base" data-i="${i}">${ICON.voice}${say(p.name, p.about)}</button>`).join("");
    s.on = (_, b) => {
      s.close();
      const p = list[b.dataset.i];
      done({ ...p, id: `base ${p.name}` });
    };
  }

  return {
    start(given) { tools = given; ycVoice.tools = given; },
    open, told, act: doIt, closeAll, changed,
    get busy() { return ycUI.open.length > 0 || ycBeats.busy(); },
    // Everything changed is handed over to be saved.
    // The first is taken in one frame, saved in the next, and the second answered after that.
    settle: () => act({ do: "save" }).then(() => act({ do: "save" })).catch(() => {}),
  };
})();

// A plugin's own window, from the user's Mac (`ycMacWindow`): the Mac sends what changes of it and what it plays, and
// the fingers go back (src/app/discord/stage.rs, crates/stage/src/wire.rs). It goes over the page; the Mac's own screen
// shows nothing of it.
globalThis.ycMacWindow = (() => {
  const PICTURE = 1, SOUND = 2, SAMPLE = 3;
  const svg = (d) => `<svg aria-hidden="true" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${d}</svg>`;
  const CSS = `#mw { position: fixed; inset: 0; z-index: 60; background: #0f1013; color: #f2f4f7; display: flex; flex-direction: column; font: 16px/1.3 Inter, system-ui, sans-serif; touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none;
      padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left); }
    #mw header { display: flex; align-items: center; gap: 12px; padding: 12px 14px; } #mw header div { flex: 1; min-width: 0; } #mw b { display: block; font-size: 18px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #mw small { color: #9aa3b2; font-size: 13.5px; } #mw small.on { color: #4fd88a; }
    #mw button { font: inherit; color: inherit; border: 0; border-radius: 22px; background: #232730; min-width: 44px; height: 44px; display: grid; place-items: center; padding: 0 11px; }
    #mw .view { flex: 1; min-height: 0; position: relative; overflow: hidden; background: #050608; display: grid; place-items: center; } #mw canvas { transform-origin: 0 0; position: absolute; left: 0; top: 0; }
    #mw .view p { color: #9aa3b2; padding: 24px; text-align: center; margin: 0; }
    #mw form { display: grid; gap: 12px; padding: 24px; width: min(340px, 100%); box-sizing: border-box; } #mw form p { padding: 0; } #mw form input { position: static; opacity: 1; width: 100%; height: 50px; box-sizing: border-box; border-radius: 12px; border: 1px solid #3a404c; background: #16181d; color: #fff; text-align: center; font: 600 20px/1 ui-monospace, monospace; letter-spacing: .12em; text-transform: uppercase; } #mw form button { background: #e0294a; height: 50px; }
    #mw-ask { position: fixed; inset: 0; z-index: 90; background: rgba(0,0,0,.6); display: grid; place-items: center; padding: 24px; font: 16px/1.4 Inter, system-ui, sans-serif; color: #f2f4f7; } #mw-ask > div { background: #1a1d23; border-radius: 20px; padding: 22px; max-width: 340px; display: grid; gap: 10px; } #mw-ask h2 { margin: 0; font-size: 19px; } #mw-ask p { margin: 0 0 8px; color: #b6bdc9; font-size: 15px; } #mw-ask button { font: inherit; font-weight: 700; color: #fff; border: 0; border-radius: 24px; min-height: 48px; background: #e0294a; } #mw-ask button + button { background: #2a2f39; }
    #mw .rec { display: flex; align-items: center; gap: 12px; padding: 12px 14px 2px; } #mw .rec > div { flex: 1; min-width: 0; } #mw .rec b { font-size: 16px; } #mw .rec small { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #mw .rec button { flex: none; padding: 0 18px; background: #e0294a; font-weight: 700; font-size: 15px; white-space: nowrap; } #mw .rec button.there { background: #232730; } #mw .rec button:disabled { opacity: .55; } #mw .rec button.more { display: inline; height: auto; min-width: 0; padding: 2px 0; background: none; font-weight: 400; font-size: 13.5px; text-decoration: underline; color: #9aa3b2; }
    #mw .rec input { position: static; opacity: 1; flex: 1; min-width: 0; width: auto; height: 44px; box-sizing: border-box; border-radius: 12px; border: 1px solid #3a404c; background: #16181d; color: #fff; padding: 0 12px; font: inherit; }
    #mw .keys { height: 120px; display: flex; position: relative; margin: 10px 14px 12px; } #mw .keys i { flex: 1; margin: 0 1px; background: #f2f4f7; border-radius: 0 0 6px 6px; } #mw .keys i.black { position: absolute; top: 0; height: 62%; background: #16181d; margin: 0; } #mw .keys i.on { background: #ff8da0; }
    #mw input { position: absolute; opacity: 0; left: 0; top: 0; width: 1px; height: 1px; font-size: 16px; }
    #mw [hidden] { display: none !important; }
    @media (orientation: landscape) and (max-height: 500px) { #mw { flex-direction: row; } #mw header { flex-direction: column; padding: 10px; } #mw header div { display: none; } #mw .keys { display: none; } #mw .rec { position: absolute; right: 12px; bottom: 12px; padding: 0; } #mw .rec > div { display: none; } }`;
  let root = null, close = () => {};
  const OWNER = "yc-friend-mac-owner"; // whose the shared Mac is, as it says itself
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
  const styled = () => { if (!document.getElementById("mw-css")) document.head.append(Object.assign(document.createElement("style"), { id: "mw-css", textContent: CSS })); };

  // The Mac's sound: each block goes after the last, as far ahead as this network's hiccups ask for, so that they are not
  // heard. At the Mac's own rate: blocks turned into another one by one click where they meet.
  const AHEAD = 0.12, MORE = 0.07, MOST_AHEAD = 0.45;
  function player() {
    const ctx = new (globalThis.AudioContext ?? globalThis.webkitAudioContext)({ latencyHint: "interactive", sampleRate: 48000 });
    let next = 0, ahead = AHEAD, skips = false;
    return {
      wake: () => ctx.state !== "running" && ctx.resume().catch(() => {}),
      play(bytes) {
        const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
        const frames = (bytes.byteLength - 4) >> 2;
        const block = ctx.createBuffer(2, frames, view.getUint32(0, true));
        for (const side of [0, 1]) {
          const to = block.getChannelData(side);
          for (let i = 0; i < frames; i++) to[i] = view.getInt16(4 + i * 4 + side * 2, true) / 32768;
        }
        const now = ctx.currentTime;
        if (next < now + 0.005) {
          // Late in the middle of a sound, and not the first after a silence: from now on further ahead.
          if (next && now - next < 0.4) ahead = Math.min(MOST_AHEAD, ahead + MORE);
          next = Math.ceil((now + ahead) * ctx.sampleRate) / ctx.sampleRate;
          skips = false;
        }
        // Far ahead: a stall let go all at once, which would stay as a delay. One cut, and not one a block.
        if (next > now + ahead + 0.5) skips = true;
        else if (next <= now + ahead) skips = false;
        if (skips) return;
        const from = ctx.createBufferSource();
        from.buffer = block;
        from.connect(ctx.destination);
        from.start(next);
        next += block.duration;
      },
      end: () => ctx.close().catch(() => {}),
    };
  }

  // The short way to the Mac, without the relay (crates/direct): { open, send(text), end() }. `bytes` gets what comes by it.
  // A Mac app from before it says nothing of it, and all goes on through the relay.
  function direct(mac, bytes) {
    const line = { open: false, answered() {}, send() {}, end() {} };
    if (!globalThis.RTCPeerConnection) return line;
    const pc = new RTCPeerConnection({ iceServers: [{ urls: "stun:stun.cloudflare.com:3478" }] });
    const sound = pc.createDataChannel("sound", { maxPacketLifeTime: 250 }), rest = pc.createDataChannel("rest");
    const told = () => { line.open = sound.readyState === "open" && rest.readyState === "open" && pc.connectionState === "connected"; };
    pc.addEventListener("connectionstatechange", told);
    for (const channel of [sound, rest]) {
      channel.binaryType = "arraybuffer";
      channel.addEventListener("message", (e) => bytes(new Uint8Array(e.data)));
      for (const type of ["open", "close"]) channel.addEventListener(type, told);
    }
    line.send = (what) => rest.send(JSON.stringify(what));
    line.answered = (sdp) => pc.setRemoteDescription({ type: "answer", sdp }).catch(() => {});
    line.end = () => { line.open = false; pc.close(); };
    (async () => {
      await pc.setLocalDescription();
      // All its addresses at once; one that takes long is left out.
      await Promise.race([
        new Promise((ok) => { const look = () => pc.iceGatheringState === "complete" && ok(); pc.addEventListener("icegatheringstatechange", look); look(); }),
        new Promise((ok) => setTimeout(ok, 1500)),
      ]);
      if (pc.signalingState !== "closed") mac.send({ direct: pc.localDescription.sdp });
    })().catch(() => {});
    return line;
  }

  const PART = 40 * 1024; // the relay takes no message over 64 KB
  // How long it must be left alone before what was done in it goes to the song, and how long the Mac has to say it.
  const QUIET = 2500, KEEPING = 6000;
  // The longest the Mac is quiet while it records: a plugin may take a good while to load its sounds.
  const LATE = 120_000;
  // The Mac closes the window of a phone that is gone for 30 s (src/app/discord/stage.rs).
  const GONE = 25_000;

  // What opens `plugin` there, or records it: the state first, in parts.
  function ask(mac, what, plugin, state) {
    for (let i = 0; i < state.length; i += PART) mac.send({ part: state.slice(i, i + PART), first: i === 0 });
    mac.send(plugin.id ? { do: what, format: plugin.format, id: plugin.id, name: plugin.name } : { do: what, uid: plugin.uid });
  }

  // The sound a song's `plugin` is in, as the Mac records it: { text, folder, sample, bytes }. Rejected with null when a
  // newer one takes its place.
  let recording = null;
  function sound(plugin, mac) {
    recording?.(null);
    return new Promise((ok, no) => {
      let bytes = [], asked = false, late = 0;
      const end = (act, what) => { clearTimeout(late); leave(); if (recording === drop) recording = null; act(what); };
      const drop = (why) => end(no, why);
      const wait = () => { clearTimeout(late); late = setTimeout(() => drop(Error("La Mac no respondió.")), LATE); };
      let leave = () => {};
      recording = drop;
      wait();
      leave = mac.add({
        here(on) {
          if (!on) return void (asked = false);
          if (asked) return;
          asked = true;
          bytes = [];
          ask(mac, "sound", plugin, plugin.state);
          wait();
        },
        bytes(message) {
          if (message[0] !== SAMPLE) return;
          if (message[1]) bytes = [];
          bytes.push(message.subarray(2));
          wait();
        },
        said({ stage }) {
          const told = stage?.sound;
          if (!told) return;
          if (told.failed != null) return drop(Error(told.failed));
          const all = new Uint8Array(bytes.reduce((n, b) => n + b.length, 0));
          bytes.reduce((at, b) => (all.set(b, at), at + b.length), 0);
          // Cut short on its way.
          if (all.length !== told.size) return drop(Error("Se perdió la conexión."));
          end(ok, { text: told.text, folder: told.folder, sample: told.sample, bytes: all });
        },
        replaced: () => drop(Error("Se conectó otro teléfono.")),
      });
    });
  }

  // What `state` says of the preset its plugin is in: { name, category }; null for a plugin whose state is not known to
  // say it (`PluginRef::preset` in src/song/plugin.rs, `purity_in` in crates/mapper/src/bank.rs).
  const PURITY = "4C584352", HYBRID = ["97FF2B90447FA3BCC58A588BC331712B", "64726248"];
  const BANKS = { 0: "GM Normal", 1: "GM Rhythm", 10: "Motive", 20: "Phrase", 30: "Drum Loop", 40: "Drum", 50: "Piano", 51: "Organ", 52: "Bell & Perc", 53: "Bass Guitar", 54: "Guitar & Plucked", 55: "Strings", 56: "Brass", 57: "Woodwind", 60: "Lead Synth", 61: "Bass Synth", 62: "Fast Synth", 63: "Slow Synth", 64: "Arpeggiator", 100: "GoDam Nostalgia", 101: "Acidwork Bank" };
  const names = (id) => id === PURITY || HYBRID.includes(id);
  function presetIn(id, state) {
    const text = atob(state);
    if (id === PURITY) {
      const name = text.slice(26, 50).split("\0")[0];
      if (!/^[ -~]+$/.test(name) || !name.trim()) return null;
      return { name: name.trim(), category: text.length === 115257 ? (BANKS[text.charCodeAt(114638)] ?? null) : null };
    }
    const name = HYBRID.includes(id) && /\d\d [ -.0-~]{1,45}\/(\d\d [ -.0-~]{1,60})\0/.exec(text)?.[1].trim();
    return name ? { name, category: null } : null;
  }
  // A question over everything; true for yes.
  const sure = (title, text, yes) => new Promise((ok) => {
    styled();
    const over = document.createElement("div");
    over.id = "mw-ask";
    over.innerHTML = `<div role="alertdialog" aria-modal="true" aria-label="${esc(title)}"><h2>${esc(title)}</h2><p>${esc(text)}</p><button>${esc(yes)}</button><button>Ahora no</button></div>`;
    const [go, no] = over.querySelectorAll("button");
    for (const b of [go, no]) b.addEventListener("click", () => { over.remove(); ok(b === go); });
    document.body.append(over);
  });
  // What was recorded with a friend's Mac stays with who recorded it; the friend may be offered it too.
  async function offer(of, what, called) {
    const { library } = globalThis.ycMacPlugins, owner = localStorage.getItem(OWNER);
    if (!owner || !(await sure(`¿Compartir con @${owner}?`, `${called} ya ${what.id ? "está" : "están"} en tu cuenta. Se grabó con su Mac, y si quieres también se lo mandas. Le llega a Solicitudes.`, "Compartir"))) return;
    try {
      const { waiting } = await library.giveBack(owner, of, what);
      library.toast(waiting ? `Enviado ✓ Le llegó a @${owner} en Solicitudes` : `Listo ✓ @${owner} ya lo tiene`, 4000);
    } catch (err) { library.toast(`No se pudo compartir: ${err.message}`, 5000); }
  }
  // The preset that is being recorded for the library, in this window or one from before.
  let saving = null;

  // `plugin`: { uid, name }, or one of a song: { format, id, name, state, keep({ state, params }) }, its state in base64,
  // `keep` is told what it is left at, and `left` at last, with the Mac. Or an installer: { name, begin(anyway), ended },
  // whose window `begin` asks the Mac for (mac-browser.js).
  function open(plugin, mac = null) {
    close();
    styled();
    root = document.createElement("div");
    root.id = "mw";
    root.setAttribute("role", "dialog");
    root.innerHTML = `<header><button data-do="close" aria-label="Cerrar">${svg('<path d="M6 6l12 12M18 6L6 18"/>')}</button><div><b></b><small></small></div><button data-do="whole" aria-label="Ver toda la ventana">${svg('<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>')}</button><button data-do="type" aria-label="Escribir">${svg('<path d="M3 6h18v12H3zM7 10h.01M12 10h.01M17 10h.01M8 14h8"/>')}</button></header><div class="view"><p></p></div><div class="rec" hidden></div><div class="keys" aria-label="Teclado"></div><input autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck="false" aria-label="Escribir en el plugin">`;
    for (const type of ["keydown", "keyup", "keypress", "paste", "touchstart", "touchend", "touchmove", "pointerdown", "pointerup", "pointermove", "mousedown", "mouseup", "wheel"]) root.addEventListener(type, (e) => e.stopPropagation());
    document.body.append(root);
    const here = root;
    const $ = (s) => here.querySelector(s);
    const view = $(".view"), canvas = document.createElement("canvas"), pen = canvas.getContext("2d");
    $("b").textContent = plugin.name;
    const recorded = sound, heard = player();
    let waiting = 0, asked = false, ended = false, shown = 0, away = 0;
    let state = plugin.state ?? "", long = "", touched = false, quiet = 0, closing = 0, kept = null, leave = () => {};
    let zoom = 1, left = 0, top = 0; // of the picture, over the size at which it fits
    const tell = (text, on = false) => { $("small").textContent = text; $("small").className = on ? "on" : ""; };
    const words = (text) => { const p = $(".view p"); if (p) p.textContent = text; tell(text); };
    let line = null, short = false;
    const order = (...orders) => {
      // Not in the middle of a touch or a note: its end could come before its beginning.
      if (!line?.open) short = false;
      else if (!pressed?.down && !sounding.size) short = true;
      if (short) line.send({ window: orders });
      else mac.send({ window: orders });
      if (!orders.some((o) => o.up || o.text || o.wheel)) return;
      if (library) changed();
      if (!plugin.keep) return;
      touched = true;
      clearTimeout(quiet);
      quiet = setTimeout(keep, QUIET);
    };

    // One preset for the library, the one that sounds: recorded by the Mac as it is, and kept from here.
    const library = plugin.keep || plugin.begin || !plugin.uid ? null : globalThis.ycMacPlugins?.library;
    const [format, ...rest] = (plugin.uid ?? "").split(":"), id = rest.join(":").toUpperCase();
    const box = $(".rec");
    let preset = null, there = null, looking = 0, answer = null;
    // Its state, when nothing is held: taking it while it plays could be heard.
    const stateNow = () => new Promise((ok, no) => {
      const ask = () => {
        if (ended) return no(Error("Se cerró la ventana."));
        if (pressed?.down || sounding.size) return setTimeout(ask, 200);
        answer = ok;
        mac.send({ window: ["keep"] });
        setTimeout(() => no(Error("La Mac no respondió.")), 15_000);
      };
      ask();
    });
    function bar(asks = false) {
      if (!library || ended) return;
      box.hidden = false;
      if (saving) { box.innerHTML = `<div><b>${esc(saving)}</b><small>Puedes cerrar la ventana, pero no la página</small></div><button disabled>Grabando…</button>`; return; }
      if (asks) {
        box.innerHTML = `<input maxlength="80" placeholder="Nombre del preset" aria-label="Nombre del preset" autocomplete="off"><button data-do="named">Grabar</button>`;
        return box.querySelector("input").focus();
      }
      box.innerHTML = there
        ? `<div><b>${esc(there.name)}</b><small>Ya lo tienes · <button class="more" data-do="record">Grabar otra vez</button></small></div><button class="there" data-do="see">Ver en Biblioteca</button>`
        : `<div><b>${esc(preset?.name ?? "Preset actual")}</b><small>${esc(preset ? (preset.category ?? plugin.name) : "El que está sonando")}</small></div><button data-do="record">Grabar este preset</button>`;
    }
    function changed() {
      clearTimeout(looking);
      if (names(id)) looking = setTimeout(look, 900);
      else if (there) { there = null; bar(); }
    }
    async function look() {
      try {
        preset = presetIn(id, await stateNow());
        there = preset && library.has(plugin, preset);
      } catch { /* it stays as it was */ }
      if (!box.querySelector("input")) bar();
    }
    async function record(called = null) {
      if (saving) return;
      if (!names(id) && !called) return bar(true);
      saving = called ?? preset?.name ?? plugin.name;
      bar();
      const from = mac;
      let done = null;
      try {
        const now = await stateNow();
        const what = (names(id) && presetIn(id, now)) || { name: called, category: null };
        if (!what.name) { saving = null; return bar(true); }
        saving = what.name;
        bar();
        done = await library.save(plugin, what, await recorded({ format, id: rest.join(":"), name: plugin.name, state: now }, from));
        library.toast(`${done.name} ya está en tu Biblioteca ✓`);
      } catch (err) {
        if (err) library.toast(`No se grabó ${saving}: ${err.message}`, 6000);
      }
      saving = null;
      if (done && from === ycFriendMac) offer(plugin, { id: done.id }, done.name);
      if (ended) return globalThis.ycMacWindow.recorded?.();
      if (!names(id)) { there = done; bar(); } else look();
    }
    // One that began in a window from before ended.
    if (library) globalThis.ycMacWindow.recorded = () => (names(id) ? look() : bar());

    // Not while a finger holds a knob.
    const keep = () => { if (pressed?.down) quiet = setTimeout(keep, QUIET); else { touched = false; mac.send({ window: ["keep"] }); } };
    const fit = () => Math.min(view.clientWidth / canvas.width, view.clientHeight / canvas.height) || 1;
    function place() {
      if (!canvas.width) return;
      const size = fit() * zoom;
      const [w, h] = [canvas.width * size, canvas.height * size];
      const keep = (at, has, room) => (has <= room ? (room - has) / 2 : Math.min(0, Math.max(room - has, at)));
      left = keep(left, w, view.clientWidth);
      top = keep(top, h, view.clientHeight);
      canvas.style.transform = `translate(${left}px, ${top}px) scale(${size})`;
    }
    const resized = new ResizeObserver(place);
    resized.observe(view);

    // One picture at a time, in their order: each is a part of the window over the last.
    let drawing = Promise.resolve();
    const partly = new Map();
    function picture(bytes) {
      const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      const [number, part, of] = [v.getUint32(0, true), v.getUint8(4), v.getUint8(5)];
      // More than one may be on its way: by the relay, and by the short way once it is there.
      if (!partly.has(number)) partly.set(number, []);
      const parts = partly.get(number);
      parts[part] = bytes.subarray(18);
      if (parts.filter(Boolean).length < of) return;
      for (const n of [...partly.keys()]) if (n === number || n < number - 8) partly.delete(n);
      const [x, y, wide, tall, w, h] = [0, 1, 2, 3, 4, 5].map((i) => v.getUint16(6 + i * 2, true));
      const jpeg = new Blob(parts, { type: "image/jpeg" });
      drawing = drawing.then(async () => {
        try {
          const image = await createImageBitmap(jpeg);
          if (canvas.width !== w || canvas.height !== h) {
            // Kept under what comes: a menu that sticks out of the window makes it bigger.
            [canvas.width, canvas.height] = [w, h];
            place();
          }
          pen.drawImage(image, x, y, wide, tall); // a light one is half as large
          image.close();
          if (!shown) { $(".view p")?.remove(); view.append(canvas); place(); tell("Desde tu Mac, en vivo", true); }
          shown = number;
        } catch {}
        order({ seen: number });
      });
    }

    const at = (e) => {
      const box = canvas.getBoundingClientRect();
      const part = (n) => Math.min(1, Math.max(0, n));
      return [part((e.clientX - box.left) / box.width), part((e.clientY - box.top) / box.height)];
    };
    // One finger is the mouse; two move and enlarge the picture, or scroll what is under them when it all shows.
    const fingers = new Map();
    let pressed = null, two = null, moved = null, tick = 0;
    const middle = () => {
      const [a, b] = [...fingers.values()];
      return { x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2, apart: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) };
    };
    const press = () => { if (pressed && !pressed.down) { pressed.down = true; order({ down: pressed.at }); } };
    view.addEventListener("pointerdown", (e) => {
      if (!shown) return;
      e.preventDefault();
      if (fingers.size > 1) return;
      view.setPointerCapture(e.pointerId);
      fingers.set(e.pointerId, e);
      if (fingers.size === 2) {
        if (pressed) { clearTimeout(pressed.timer); if (pressed.down) order({ up: pressed.at }); pressed = null; }
        two = { ...middle(), zoom, left, top, way: null };
        return;
      }
      // A moment, in case it is the first of two.
      pressed = { at: at(e), x: e.clientX, y: e.clientY, down: false, timer: setTimeout(press, e.pointerType === "touch" ? 60 : 0) };
    });
    view.addEventListener("pointermove", (e) => {
      if (!fingers.has(e.pointerId)) return;
      fingers.set(e.pointerId, e);
      if (two && fingers.size === 2) {
        const now = middle();
        const box = view.getBoundingClientRect();
        const pinch = Math.abs(now.apart - two.apart);
        const slid = Math.hypot(now.x - two.x, now.y - two.y);
        two.way ??= pinch > 14 ? "zoom" : slid > 10 ? (zoom > 1.01 ? "zoom" : "wheel") : null;
        if (two.way === "wheel") {
          const [dx, dy] = [now.x - (two.wx ?? two.x), now.y - (two.wy ?? two.y)];
          if (Math.hypot(dx, dy) < 8) return;
          [two.wx, two.wy] = [now.x, now.y];
          order({ wheel: [...at({ clientX: two.x, clientY: two.y }), -dy / 8, -dx / 8] });
        } else if (two.way) {
          zoom = Math.min(6, Math.max(1, (two.zoom * now.apart) / two.apart));
          const grown = zoom / two.zoom;
          left = now.x - box.left - (two.x - box.left - two.left) * grown;
          top = now.y - box.top - (two.y - box.top - two.top) * grown;
          place();
        }
        return;
      }
      if (!pressed) return;
      if (!pressed.down && Math.hypot(e.clientX - pressed.x, e.clientY - pressed.y) > 4) { clearTimeout(pressed.timer); press(); }
      pressed.at = pressed.down ? at(e) : pressed.at;
      if (!pressed.down) return;
      moved = pressed.at;
      // At the Mac's own pace, not the screen's.
      tick ||= setTimeout(() => { tick = 0; if (moved && pressed) order({ drag: moved }); moved = null; }, 25);
    });
    const lift = (e) => {
      if (!fingers.delete(e.pointerId)) return;
      if (two) { if (!fingers.size) two = null; return; }
      if (!pressed) return;
      clearTimeout(pressed.timer);
      press();
      if (moved) order({ drag: moved });
      order({ up: pressed.at });
      pressed = moved = null;
    };
    view.addEventListener("pointerup", lift);
    view.addEventListener("pointercancel", lift);
    view.addEventListener("wheel", (e) => { e.preventDefault(); if (shown) order({ wheel: [...at(e), e.deltaY / 20, e.deltaX / 20] }); }, { passive: false });

    // Ten white keys from C4.
    const keys = $(".keys"), WHITE = 10, black = [1, 3, 6, 8, 10], sounding = new Map();
    for (let key = 60, white = 0; white < WHITE; key++) {
      const is = black.includes(key % 12);
      const el = Object.assign(document.createElement("i"), { className: is ? "black" : "" });
      el.dataset.key = key;
      if (is) el.style.cssText = `left: ${((white - 0.3) * 100) / WHITE}%; width: ${60 / WHITE}%`;
      else white++;
      keys.append(el);
    }
    const hit = (e) => document.elementFromPoint(e.clientX, e.clientY)?.closest?.("#mw .keys i");
    function hold(id, el) {
      const was = sounding.get(id);
      if (was === el) return;
      if (was) { was.classList.remove("on"); order({ note: [Number(was.dataset.key), 0] }); }
      if (el) { el.classList.add("on"); order({ note: [Number(el.dataset.key), 0.8] }); sounding.set(id, el); } else sounding.delete(id);
    }
    keys.addEventListener("pointerdown", (e) => { e.preventDefault(); heard.wake(); keys.setPointerCapture(e.pointerId); hold(e.pointerId, hit(e)); });
    keys.addEventListener("pointermove", (e) => sounding.has(e.pointerId) && hold(e.pointerId, hit(e) ?? sounding.get(e.pointerId)));
    for (const type of ["pointerup", "pointercancel"]) keys.addEventListener(type, (e) => hold(e.pointerId, null));

    const input = $("input");
    input.addEventListener("beforeinput", (e) => {
      e.preventDefault();
      const text = e.inputType.startsWith("delete") ? "\b" : e.inputType === "insertLineBreak" ? "\n" : (e.data ?? e.dataTransfer?.getData("text/plain"));
      if (text) order({ text });
    });
    // Something to delete, or an empty field says nothing of that key.
    input.value = " ";
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); order({ text: "\n" }); } });
    here.addEventListener("click", (e) => {
      const what = e.target.closest("[data-do]")?.dataset.do;
      if (what === "close") leaving();
      if (what === "whole") { zoom = 1; place(); }
      if (what === "type") input.focus();
      if (what === "record") record();
      if (what === "named") { const name = box.querySelector("input").value.trim(); if (name) record(name); }
      if (what === "see") { const p = there; close(); library.see(p); }
    });

    // An iPhone lets sound start only from a finished touch.
    for (const type of ["pointerdown", "pointerup", "click"]) here.addEventListener(type, () => heard.wake(), true);

    // What was done in it goes to the song first.
    function leaving() {
      if (closing || !plugin.keep || !shown || !touched || !mac?.here) return close();
      closing = setTimeout(close, KEEPING);
      clearTimeout(quiet);
      tell("Guardando en la canción…");
      mac.send({ window: ["keep"] });
    }
    const late = (ms, text) => { clearTimeout(waiting); waiting = setTimeout(() => words(text), ms); };
    close = () => {
      if (ended) return;
      ended = true;
      clearTimeout(waiting);
      clearTimeout(tick);
      clearTimeout(quiet);
      clearTimeout(looking);
      clearTimeout(closing);
      resized.disconnect();
      line?.end();
      mac?.send({ do: "window-close" });
      // What is asked for then goes on in the same connection.
      if (kept) kept.then(() => plugin.left?.(state, mac)).finally(leave);
      else leave();
      heard.end();
      here.remove();
      if (root === here) root = null;
    };
    function said(stage) {
      // Too long for one message: in parts, and then that it is whole.
      if (stage.part != null) return void (long += stage.part);
      if (stage.whole) { const whole = long; long = ""; return said(JSON.parse(whole)); }
      if (stage.kept) {
        answer?.(stage.kept.state);
        answer = null;
        if (!plugin.keep) return;
        state = stage.kept.state;
        kept = Promise.resolve(plugin.keep?.(stage.kept));
        if (closing) close();
      } else if (stage.busy) {
        // An installer shows on the Mac's own screen.
        const box = document.createElement("form");
        box.innerHTML = `<p>Alguien está usando la Mac ahora, y esta ventana se abre en su pantalla. Puedes esperar a que termine.</p><button>Abrirla de todos modos</button>`;
        box.addEventListener("submit", (e) => {
          e.preventDefault();
          box.replaceWith(document.createElement("p"));
          words(`Abriendo ${plugin.name} en tu Mac…`);
          plugin.begin(true);
        });
        $(".view p").replaceWith(box);
      } else if (stage.ended) {
        close();
        plugin.ended?.();
      } else if (stage.failed != null) {
        if (closing) return close();
        shown = 0;
        canvas.remove();
        if (!$(".view p")) view.append(document.createElement("p"));
        words(stage.failed || "La Mac no pudo abrir ese plugin.");
      } else if (stage.open) {
        keys.hidden = !stage.open.instrument;
        if (stage.open.instrument && library) { bar(); changed(); }
      }
    }
    const hooks = {
      here(on) {
        if (ended) return;
        if (!on) {
          away ||= Date.now();
          long = "";
          return shown ? tell("Se perdió la conexión. Volviendo…") : undefined;
        }
        line?.end();
        if (mac !== ycFriendMac) line = direct(mac, hooks.bytes);
        const gone = away ? Date.now() - away : 0;
        away = 0;
        // Back from another network: the window is still there.
        if (asked && shown && gone < GONE) return tell("Desde tu Mac, en vivo", true);
        asked = true;
        words(`Abriendo ${plugin.name} en tu Mac…`);
        late(25_000, "Está tardando mucho. Actualiza YC Studio en la Mac y prueba otra vez.");
        if (plugin.begin) plugin.begin(false);
        else ask(mac, "window", plugin, state);
      },
      said(message) {
        if (message.direct) return void line?.answered(message.direct);
        if (ended || !message.stage) return;
        clearTimeout(waiting);
        said(message.stage);
      },
      bytes(message) {
        if (ended) return;
        if (message[0] === PICTURE) picture(message.subarray(1));
        else if (message[0] === SOUND) heard.play(message.subarray(1));
      },
      replaced() { if (!ended) { close(); globalThis.ycMacWindow.replaced?.(); } },
    };
    function begin() {
      // Theirs, or one that is shared with them.
      const macs = [ycMac, ycFriendMac].filter((m) => m.paired);
      if (!mac && macs.length > 1) return which(macs);
      mac ??= macs[0];
      words("Buscando tu Mac…");
      late(8000, "Tu Mac no aparece. Tiene que estar prendida, con YC Studio abierto y sin pausa.");
      leave = mac.add(hooks);
    }
    function which(macs) {
      const box = document.createElement("form");
      box.innerHTML = `<p>¿En qué Mac lo abro?</p><button value="0">Mi Mac</button><button value="1">La Mac que me compartieron</button>`;
      box.addEventListener("submit", (e) => {
        e.preventDefault();
        mac = macs[e.submitter.value];
        box.replaceWith(document.createElement("p"));
        begin();
      });
      $(".view p").replaceWith(box);
    }
    if (mac ? mac.paired : ycMac.paired || ycFriendMac.paired) return begin();
    // The first time in this browser.
    const form = document.createElement("form");
    form.innerHTML = `<p>Para abrir su ventana hace falta tu Mac. Solo la primera vez: en la Mac, abre YC Studio, toca Conectar mi cel y luego Mostrar un código. Si un amigo te comparte la suya, pídele su código. Escríbelo aquí.</p><input placeholder="Código" maxlength="9" autocapitalize="characters" autocomplete="off" aria-label="Código de la Mac"><button>Unir con mi Mac</button>`;
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      try {
        await (mac ?? ycMac).pair(form.querySelector("input").value);
        if (ended) return;
        form.replaceWith(document.createElement("p"));
        begin();
      } catch (err) { form.querySelector("p").textContent = err.message; }
    });
    $(".view p").replaceWith(form);
  }
  return { open, sound, offer, set owner(name) { localStorage.setItem(OWNER, name); }, close: () => close(), get isOpen() { return !!root; } };
})();

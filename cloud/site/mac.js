// The plugins of the user's Mac (`ycMacPlugins`): the categories of a plugin are picked here, and the Mac records their
// presets and puts them in the account, where they stay with the Mac off. The phone reaches the Mac through the relay
// (`ycMac`, yc-lib.js); in the Mac app the page is in it, and asks it directly (`side`).
globalThis.ycMacPlugins = (() => {
  const { esc, ICON, sheet, say } = ycUI;
  const plain = (s) => String(s).normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  const num = (n) => n.toLocaleString("es");
  const CSS = `.mc-cat { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 50px; border-bottom: 1px solid #262a32 !important; text-align: left; font-size: 16px; }
    .mc-cat.in { padding-left: 36px !important; } .mc-cat > span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .mc-cat small { color: #9aa3b2; font-size: 13.5px; flex: none; }
    .mc-cat i { width: 24px; height: 24px; border-radius: 7px; border: 2px solid #687182; box-sizing: border-box; flex: none; display: grid; place-items: center; color: #fff; } .mc-cat i svg { width: 16px; height: 16px; stroke-width: 3; }
    .mc-cat[aria-checked="true"] i, .mc-cat[aria-checked="mixed"] i { background: #e0294a; border-color: #e0294a; } .mc-cat[aria-checked="mixed"] i { background: none; border-color: #f2f4f7; }
    .mc-cat[aria-checked="mixed"] i::after { content: ""; width: 10px; height: 2.5px; background: #f2f4f7; border-radius: 2px; }
    .mc-row { display: flex; align-items: center; } .mc-row .mc-cat { flex: 1; } .mc-open { width: 44px; height: 50px; display: grid; place-items: center; border-bottom: 1px solid #262a32 !important; color: #9aa3b2 !important; } .mc-open.on svg { transform: rotate(90deg); }
    .mc-foot { flex: 1; display: flex; flex-direction: column; gap: 10px; } .mc-foot .grow { flex: none; width: 100%; }
    .mc-bar { height: 6px; border-radius: 3px; background: #262a32; overflow: hidden; margin: 14px 0; } .mc-bar div { height: 100%; background: #e0294a; }`;
  let tools = null; // toast, has(name) → the categories the account has of a plugin, reload()
  let side = null; // the Mac app's own way; the relay without it

  // The Mac's downloads and its browser; the Mac is paired first where it is not.
  const files = () => (ycMac.paired ? ycMacFiles.open() : open(null, false, true));

  // `at`: the plugin to begin with, by its name or its uid; its categories open by themselves, or with `one` its own
  // window, where one preset is picked.
  function open(at = null, one = false, toFiles = false) {
    if (!document.getElementById("mc-css")) document.head.append(Object.assign(document.createElement("style"), { id: "mc-css", textContent: CSS }));
    // Theirs first; the one a friend shares has only windows to open.
    let mac = side ?? (toFiles || ycMac.paired || !ycFriendMac.paired ? ycMac : ycFriendMac);
    const shared = () => mac === ycFriendMac;
    // `lends`: a friend's Mac that records for this account. `lent`: the presets of it that came, by their number.
    let lends = false, asking = null, parts = [], lent = new Map();
    let list = null, recording = null, begun = false, says = "", query = "", asked = null, lone = null, cats = null, late = 0, again = 0;
    const picked = new Set(), opened = new Set();
    const s = sheet("Plugins de tu Mac", { tall: true, closed() {
      clearTimeout(late);
      clearTimeout(again);
      // The list changes once all of a recording is in the account, with this open or not.
      if (!recording || side) mac.close();
    } });
    const title = (text) => { s.root.querySelector("h2").textContent = text; };
    const note = (text) => `<p class="pn-dim">${esc(text)}</p>`;
    const waits = (what) => {
      clearTimeout(late);
      late = setTimeout(() => { says = "Tu Mac no respondió. Actualiza YC Studio en la Mac y prueba otra vez."; asked = cats = null; at = null; draw(); }, what);
    };

    function said(m) {
      if (m.plugins) {
        list = m.plugins;
        lends = shared() && !!m.records && !!tools.library;
        if (shared() && m.owner) ycMacWindow.owner = m.owner;
        clearTimeout(late);
        const p = at && (list.find((x) => x.uid === at) ?? list.find((x) => plain(x.name) === plain(at)) ?? list.find((x) => plain(x.name).startsWith(plain(at))));
        if (at && !p) says = `No encontré «${at}» en tu Mac.`;
        at = null;
        if (p && !recording) return one ? single(p) : shared() && !lends ? windowOf(p) : look(p);
      }
      // It is opening the plugin, which may read many files: asked again until it knows.
      if (m.looking && asked?.uid === m.looking) {
        waits(15000);
        clearTimeout(again);
        again = setTimeout(() => { if (asked?.uid === m.looking && !cats && s.root.isConnected) mac.send({ do: "categories", uid: m.looking }); }, 1200);
        return;
      }
      if (m.lent) return void keep(m.lent);
      if (m.categories && asked?.uid === m.uid) {
        clearTimeout(late);
        cats = m.categories;
      }
      if ("recording" in m) {
        if (begun && recording && !m.recording) {
          // An app from before `sending` says that it ended before the last ones are uploaded.
          says = `Listo: ${num(recording.recorded)} ${recording.recorded === 1 ? "preset" : "presets"} de «${recording.name}». ${recording.sending ? "Ya están en Plugins." : "Salen en Plugins cuando la Mac termine de subirlos."}`;
          if (shared()) {
            says = `Listo: ${num(lent.size)} ${lent.size === 1 ? "preset" : "presets"} de «${recording.name}» en tu cuenta.`;
            if (lent.size && asking) Promise.resolve(tools.reload?.()).then(((of, categories) => () => ycMacWindow.offer(of, { categories }, categories.length === 1 ? `Los presets de ${categories[0]}` : `Los presets de ${categories.length} categorías`))(asking.of, asking.categories));
            [asking, lent] = [null, new Map()];
          }
          tools.reload?.();
          if (!s.root.isConnected && !side) mac.close();
        }
        if (m.recording) { begun = true; clearTimeout(late); asked = cats = null; }
        recording = m.recording;
      }
      if (m.refused != null) {
        clearTimeout(late);
        says = m.refused || "La Mac no pudo abrir ese plugin.";
        lone = asked;
        asked = cats = null;
      }
      draw();
    }
    // A preset that a friend's Mac recorded for this account. It sends the next one when it is told that this one is
    // kept, and the same again when it is told nothing.
    async function keep({ id, name, source, category, identity, files }) {
      const all = new Uint8Array(parts.reduce((n, b) => n + b.length, 0));
      parts.reduce((at, b) => (all.set(b, at), at + b.length), 0);
      parts = [];
      if (all.length !== files.reduce((n, [, size]) => n + size, 0)) return;
      try {
        if (!lent.has(id)) {
          let at = 0;
          const made = tools.library.put({ uid: identity.replace(" ", ":"), name: source }, { name, category, files: files.map(([path, size]) => ({ path, bytes: all.slice(at, (at += size)) })) });
          lent.set(id, made);
          made.catch(() => lent.delete(id));
        }
        await lent.get(id);
        mac.send({ do: "got", id });
      } catch (err) { says = `No se pudo guardar ${name}: ${err.message}`; draw(); }
    }
    // One preset, picked in the plugin's window over the song.
    function single(p) {
      mac.send({ do: "one", uid: p.uid });
      s.close();
    }
    function windowOf(p) {
      s.close();
      ycMacWindow.replaced = () => tools.toast("Se conectó desde otra pestaña u otro teléfono.");
      ycMacWindow.open(p, mac);
    }
    const alone = (p) => (side && p && tools.one?.() ? `<button class="pn-side grow" data-do="single" data-uid="${esc(p.uid)}">Mapear un preset individual</button>` : "");
    // Its own window, on the phone (mac-window.js); in the Mac app it is a click away.
    const windowed = (p) => (side ? "" : `${tools.library ? `<button class="pn-side grow" data-do="window" data-pick="1" data-uid="${esc(p.uid)}">Grabar un preset individual</button>` : ""}<button class="pn-side grow" data-do="window" data-uid="${esc(p.uid)}">Abrir su ventana</button>`);
    function look(p) {
      [asked, cats, says, query, lone] = [p, null, "", "", null];
      picked.clear();
      opened.clear();
      waits(15000);
      mac.send({ do: "categories", uid: p.uid });
      draw();
    }
    const connect = () => {
      mac.open({
        here(on) { if (on) { waits(15000); mac.send({ do: "plugins" }); } else list = null; draw(); },
        said,
        bytes(b) { if (b[0] !== 4) return; if (b[1]) parts = []; parts.push(b.subarray(2)); },
        replaced() { s.close(); tools.toast("Se conectó desde otra pestaña u otro teléfono."); },
      });
      draw();
    };

    function draw() {
      if (!s.root.isConnected) return;
      s.foot("");
      title(shared() ? "Plugins de la Mac de tu amigo" : "Plugins de tu Mac");
      if (!mac.paired) return pairing();
      const told = says ? note(says) : "";
      if (!mac.here) {
        s.body.innerHTML = told + note(shared() ? "Buscando la Mac de tu amigo… Tiene que estar prendida, con YC Studio abierto." : "Buscando tu Mac… Tiene que estar prendida, con YC Studio abierto.");
        if (!side && (shared() || ycFriendMac.paired)) s.foot(`<button class="pn-side grow" data-do="other">${shared() ? "Usar mi Mac" : "Usar la Mac de mi amigo"}</button>`);
        return;
      }
      if (recording) return under(told);
      if (asked) return cats ? categories() : void (s.body.innerHTML = note(`Abriendo «${asked.name}» en la Mac para ver sus categorías…`), s.foot(windowed(asked)));
      if (!list) { s.body.innerHTML = told + note("Pidiendo la lista…"); return; }
      if (!list.length) { s.body.innerHTML = told + note("Tu Mac no tiene instrumentos, o todavía los está buscando.") + (side || shared() ? "" : '<p><button class="pn-side grow" data-do="files">Descargar e instalar en tu Mac</button></p>'); return; }
      s.body.innerHTML = `${told}${lone ? `<p>${alone(lone)}</p>` : ""}${side || shared() ? "" : '<p><button class="pn-side grow" data-do="files">Descargar e instalar en tu Mac</button></p>'}${side ? "" : `<p><button class="pn-side grow" data-do="other">${shared() ? (ycMac.paired ? "Ver los de mi Mac" : "Unir con mi Mac") : ycFriendMac.paired ? "Ver los de la Mac de mi amigo" : "Tengo el código de un amigo"}</button></p>`}${find("Buscar plugin")}<div class="rows"></div>`;
      typed(() => {
        const hits = list.filter((p) => plain(`${p.name} ${p.vendor}`).includes(plain(query)));
        s.body.querySelector(".rows").innerHTML = hits.map((p) => `<button class="pn-row" data-do="look" data-uid="${esc(p.uid)}">${ICON.instrument}${say(p.name, [p.vendor, p.format].filter(Boolean).join(" · "))}${ICON.on}</button>`).join("") || note("Ninguno se llama así.");
      });
    }
    const find = (what) => `<label class="pn-find">${ICON.find}<input type="search" placeholder="${what}" aria-label="${what}" autocomplete="off" value="${esc(query)}"></label>`;
    function typed(show) {
      s.body.querySelector("input").addEventListener("input", (e) => { query = e.target.value; show(); });
      show();
    }
    // What the Mac is recording.
    function under(told) {
      const { name, recorded, count, at: last, stopping, leftOut, failed, sending } = recording;
      if (sending) { s.body.innerHTML = `${told}<h3>Subiendo ${esc(name)}</h3>${note(`Ya se grabaron. ${sending === 1 ? "Falta subir 1 preset" : `Faltan por subir ${num(sending)} presets`} a tu cuenta.`)}`; return; }
      const share = count ? Math.min(100, (100 * (recorded + leftOut + failed)) / count) : 0;
      s.body.innerHTML = `${told}<h3>Mapeando ${esc(name)}</h3><p class="pn-dim">${num(recorded)}${count > recorded ? ` de ${num(count)}` : ""} ${recorded === 1 ? "preset" : "presets"}${last ? ` · ${esc(last)}` : ""}</p><div class="mc-bar" role="progressbar" aria-valuenow="${Math.round(share)}"><div style="width:${share}%"></div></div>${note(shared() ? "Se guardan en tu cuenta. Puedes cerrar este menú, pero deja la página abierta hasta que termine." : "Puedes cerrar esto: la Mac sigue sola y los va subiendo.")}`;
      s.foot(`<button class="pn-side grow" data-do="stop" ${stopping ? "disabled" : ""}>${stopping ? "Deteniendo…" : "Detener"}</button>`);
    }

    // The categories, each in the ones it is in.
    function categories() {
      title(`${asked.name} en ${shared() ? "la Mac de tu amigo" : "tu Mac"}`);
      const has = tools.has?.(asked.name) ?? new Map();
      s.body.innerHTML = `${note("Marca las categorías que quieres. Se agregan al mismo plugin, y lo que ya tienes no se repite.")}${cats.length > 8 ? find("Buscar categoría") : ""}<div class="rows"></div>`;
      const box = s.body.querySelector(".rows");
      const count = (list) => list.every((c) => c.count != null) && list.reduce((n, c) => n + c.count, 0);
      const line = (c, deep) => {
        const got = has.get(plain(c.id)) ?? 0;
        const right = got && (c.count == null || got >= c.count) ? (c.count == null ? `Tienes ${num(got)}` : "Ya la tienes") : got ? `${num(got)} de ${num(c.count)}` : c.count != null ? num(c.count) : "";
        return `<button class="mc-cat ${deep ? "in" : ""}" role="checkbox" aria-checked="${picked.has(c.id)}" data-do="cat" data-id="${esc(c.id)}"><i>${picked.has(c.id) ? ICON.check : ""}</i><span>${esc(c.name)}</span><small>${right}</small></button>`;
      };
      const rows = () => {
        const q = plain(query);
        if (q) { box.innerHTML = cats.filter((c) => plain([...c.within, c.name].join(" ")).includes(q)).map((c) => line(c)).join("") || note("Ninguna se llama así."); return foot(); }
        const seen = new Set();
        box.innerHTML = cats.map((c) => {
          const top = c.within[0];
          if (!top) return cats.some((x) => x.within[0] === c.name) ? (seen.has(c.name) ? "" : folder(c.name)) : line(c);
          return seen.has(top) ? "" : folder(top);
        }).join("");
        function folder(name) {
          seen.add(name);
          const inside = cats.filter((c) => c.within[0] === name || (!c.within.length && c.name === name));
          const on = inside.filter((c) => picked.has(c.id)).length;
          const total = count(inside);
          const own = (c) => ({ ...c, name: c.within.length ? [...c.within.slice(1), c.name].join(" › ") : `${c.name} (sueltos)` });
          return `<div class="mc-row"><button class="mc-cat" role="checkbox" aria-checked="${on === inside.length ? "true" : on ? "mixed" : "false"}" data-do="all" data-id="${esc(name)}"><i>${on === inside.length ? ICON.check : ""}</i><span>${esc(name)}</span><small>${on ? `${on} de ${inside.length}` : total ? num(total) : `${inside.length} adentro`}</small></button><button class="mc-open ${opened.has(name) ? "on" : ""}" data-do="open" data-id="${esc(name)}" aria-expanded="${opened.has(name)}" aria-label="Ver lo que hay en ${esc(name)}">${ICON.on}</button></div>${opened.has(name) ? inside.map((c) => line(own(c), true)).join("") : ""}`;
        }
        foot();
      };
      const foot = () => {
        const n = picked.size;
        s.foot(`<div class="mc-foot"><button class="pn-main grow" data-do="record" ${n ? "" : "disabled"}>${n ? `Mapear ${n} ${n === 1 ? "categoría" : "categorías"}` : "Marca al menos una"}</button>${windowed(asked)}${alone(asked)}</div>`);
      };
      s.rows = rows;
      if (cats.length > 8) typed(rows);
      else rows();
    }
    function pairing() {
      s.body.innerHTML = `${note("Solo la primera vez: en la Mac abre YC Studio, toca Conectar mi cel y luego Mostrar un código. Si un amigo te comparte la suya, pídele su código. Escríbelo aquí.")}<form><input class="pn-in" placeholder="Código" maxlength="9" autocomplete="off" aria-label="Código"><p class="pn-dim err"></p><button class="pn-main">Unir con mi Mac</button></form>`;
      s.body.querySelector("form").addEventListener("submit", async (e) => {
        e.preventDefault();
        const go = s.body.querySelector("form button");
        go.disabled = true;
        try {
          const own = ycMac.paired;
          await mac.pair(s.body.querySelector("input").value);
          // The code says whose Mac it is of.
          if (!side) mac = ycMac.paired && !own ? ycMac : ycFriendMac.paired ? ycFriendMac : ycMac;
          if (toFiles && ycMac.paired) {
            s.close();
            return ycMacFiles.open();
          }
          connect();
        } catch (why) {
          s.body.querySelector(".err").textContent = why.message;
          go.disabled = false;
        }
      });
    }

    s.on = (what, b) => {
      const id = b.dataset.id;
      if (what === "other") {
        mac.close();
        clearTimeout(late);
        [list, recording, asked, cats, says, query] = [null, null, null, null, "", ""];
        mac = shared() ? ycMac : ycFriendMac;
        return mac.paired ? connect() : draw();
      }
      if (what === "files") {
        s.close();
        return ycMacFiles.open();
      }
      if (what === "look") {
        const p = list.find((x) => x.uid === b.dataset.uid);
        return shared() && !lends ? windowOf(p) : look(p);
      }
      if (what === "single") return single(list.find((p) => p.uid === b.dataset.uid));
      if (what === "window") {
        windowOf(list.find((x) => x.uid === b.dataset.uid));
        if (b.dataset.pick) tools.toast("Elige el preset en el plugin y toca Grabar este preset", 6000);
        return;
      }
      if (what === "stop") return mac.send({ do: "stop-recording" });
      if (what === "record") {
        const categories = [...picked];
        const p = asked;
        cats = null;
        says = "";
        waits(60000);
        // A friend's Mac does not know what this account has; the relay takes no message over 64 KB.
        const had = lends ? tools.library.had(p, categories) : [];
        while (JSON.stringify(had).length > 40_000) had.length = Math.floor(had.length / 2);
        if (lends) [asking, lent] = [{ of: p, categories }, new Map()];
        mac.send({ do: "record", uid: p.uid, categories, had });
        return draw();
      }
      if (what === "open") opened.has(id) ? opened.delete(id) : opened.add(id);
      if (what === "cat") picked.has(id) ? picked.delete(id) : picked.add(id);
      if (what === "all") {
        const inside = cats.filter((c) => c.within[0] === id || (!c.within.length && c.name === id));
        const all = inside.every((c) => picked.has(c.id));
        for (const c of inside) all ? picked.delete(c.id) : picked.add(c.id);
      }
      const top = s.body.scrollTop;
      s.rows();
      s.body.scrollTop = top;
    };
    if (mac.paired) connect();
    else draw();
  }

  // The Mac app's own answers to a page that is in it.
  let hooks = null;
  return {
    start(given) { tools = given; },
    open,
    files,
    // What a window needs to keep a preset in the account (mac-window.js); none where there is no library.
    get library() { return tools?.library; },
    // In the Mac app: `send` gives it a message, and what it says comes back in `said`.
    inMac(send) {
      side = { paired: true, get here() { return !!hooks; }, send, open(to) { hooks = to; queueMicrotask(() => hooks?.here(true)); }, close() { hooks = null; } };
    },
    said: (message) => hooks?.said(message),
  };
})();

// What the user does on their own Mac from the phone besides plugins (`ycMacFiles`): its Chrome, hidden, to download;
// what it downloaded, what that holds and who signed it; and its installation (src/app/discord/errands.rs). Only with
// the user's own Mac: the one a friend shares takes none of it.
globalThis.ycMacFiles = (() => {
  const { esc } = ycUI;
  const PAGE = 4, PART = 40 * 1024;
  const svg = (d, size = 22) => `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${d}</svg>`;
  const I = {
    close: '<path d="M6 6l12 12M18 6L6 18"/>', back: '<path d="M15 5l-7 7 7 7"/>', next: '<path d="M9 5l7 7-7 7"/>', again: '<path d="M20 11a8 8 0 1 0-2.3 6.3M20 5v6h-6"/>',
    type: '<path d="M3 6h18v12H3zM7 10h.01M12 10h.01M17 10h.01M8 14h8"/>', down: '<path d="M12 4v11M7 11l5 5 5-5M5 20h14"/>', plus: '<path d="M12 5v14M5 12h14"/>',
    piece: '<path d="M10 4a2 2 0 1 1 4 0v2h4v4h-1.500a2 2 0 1 0 0 4H18v5h-5v-1.500a2 2 0 1 0-4 0V19H5v-5h1.500a2 2 0 1 0 0-4H5V6h5z"/>',
    globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18"/>', link: '<path d="M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1"/>',
    up: '<path d="M12 16V5M7 9l5-5 5 5M5 20h14"/>', box: '<path d="M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8"/>', bin: '<path d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"/>', text: '<path d="M6 3h9l4 4v14H6zM9 12h7M9 16h7"/>',
  };
  const CSS = `#mb { position: fixed; inset: 0; z-index: 55; background: #0f1013; color: #f2f4f7; display: flex; flex-direction: column; font: 16px/1.35 Inter, system-ui, sans-serif; padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left); -webkit-touch-callout: none; }
    #mb [hidden] { display: none !important; }
    #mb button { font: inherit; color: inherit; border: 0; background: none; padding: 0; } #mb button:disabled { opacity: .35; }
    #mb header { display: flex; align-items: center; gap: 10px; padding: 10px 12px; } #mb header > div { flex: 1; min-width: 0; } #mb header b { display: block; font-size: 18px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #mb small, #mb .dim { color: #9aa3b2; font-size: 13.5px; } #mb .dim.tight { color: #ffb35c; } #mb small.on { color: #4fd88a; } #mb small.bad { color: #ffb35c; }
    #mb .round { width: 44px; height: 44px; border-radius: 22px; background: #232730; display: grid; place-items: center; flex: none; }
    #mb .scroll { flex: 1; min-height: 0; overflow-y: auto; padding: 4px 16px 24px; -webkit-overflow-scrolling: touch; }
    #mb .big { display: flex; align-items: center; justify-content: center; gap: 10px; width: 100%; min-height: 52px; border-radius: 14px; background: #e0294a; font-weight: 600; margin: 10px 0; } #mb .big.soft { background: #232730; }
    #mb .pair { display: flex; gap: 10px; } #mb h3 { font-size: 15px; color: #9aa3b2; font-weight: 600; margin: 20px 0 4px; }
    #mb .row { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 60px; border-bottom: 1px solid #262a32; text-align: left; } #mb .row > span { flex: 1; min-width: 0; padding: 8px 0; } #mb .row b { display: block; font-weight: 500; overflow-wrap: anywhere; } #mb .row > svg { color: #9aa3b2; flex: none; }
    #mb .row i { width: 24px; height: 24px; border-radius: 7px; border: 2px solid #687182; box-sizing: border-box; flex: none; display: grid; place-items: center; } #mb .row[aria-checked="true"] i { background: #e0294a; border-color: #e0294a; }
    #mb .bar { height: 5px; border-radius: 3px; background: #262a32; overflow: hidden; margin: 6px 0; } #mb .bar div { height: 100%; background: #e0294a; }
    #mb input.field, #mb textarea { width: 100%; box-sizing: border-box; min-height: 50px; border-radius: 12px; border: 1px solid #3a404c; background: #16181d; color: #fff; font: inherit; padding: 12px; margin: 6px 0; } #mb pre { white-space: pre-wrap; overflow-wrap: anywhere; font: 13.5px/1.5 ui-monospace, monospace; user-select: text; -webkit-user-select: text; -webkit-touch-callout: default; }
    #mb .web { padding: 8px 10px; gap: 8px; } #mb form { margin: 0; } #mb .web form { flex: 1; min-width: 0; } #mb .web input { width: 100%; box-sizing: border-box; height: 44px; border-radius: 22px; border: 0; background: #232730; color: #fff; font: inherit; padding: 0 16px; text-overflow: ellipsis; }
    #mb .view { flex: 1; min-height: 0; position: relative; overflow: hidden; background: #fff; touch-action: none; user-select: none; -webkit-user-select: none; } #mb .view canvas { position: absolute; inset: 0; width: 100%; height: 100%; } #mb .view p { position: absolute; inset: 0; margin: 0; padding: 28px; display: grid; place-items: center; text-align: center; background: #0f1013; color: #9aa3b2; }
    #mb .hint { position: absolute; left: 50%; bottom: 14px; transform: translateX(-50%); display: flex; align-items: center; gap: 8px; background: #e0294a; border-radius: 24px; min-height: 48px; padding: 0 20px; white-space: nowrap; box-shadow: 0 4px 18px #0008; }
    #mb .hint.dark { background: #232730; bottom: 70px; } #mb nav { display: flex; justify-content: space-around; padding: 6px 4px; } #mb nav button { width: 48px; height: 46px; display: grid; place-items: center; position: relative; } #mb nav em { position: absolute; top: 2px; right: 2px; min-width: 18px; height: 18px; border-radius: 9px; background: #e0294a; font-size: 11px; font-style: normal; font-weight: 600; line-height: 18px; text-align: center; }
    #mb .tabs b { border: 2px solid currentColor; border-radius: 6px; min-width: 22px; height: 22px; font-size: 13px; line-height: 22px; text-align: center; } #mb .loading { height: 2px; background: #e0294a; width: 40%; animation: mb 1s infinite alternate ease-in-out; } @keyframes mb { to { transform: translateX(150%); } }
    #mb .typer { position: absolute; opacity: 0; left: 0; top: 0; width: 1px; height: 1px; font-size: 16px; border: 0; padding: 0; }
    #mb .over { position: absolute; inset: 0; background: #0009; display: flex; flex-direction: column; justify-content: flex-end; z-index: 2; } #mb .over > div { background: #16181d; border-radius: 20px 20px 0 0; padding: 18px 16px calc(18px + env(safe-area-inset-bottom)); max-height: 80%; overflow-y: auto; } #mb .over h2 { margin: 0 0 8px; font-size: 18px; overflow-wrap: anywhere; }`;
  const size = (n) => (n >= 1e9 ? `${(n / 1e9).toLocaleString("es", { maximumFractionDigits: 1 })} GB` : n >= 1e6 ? `${Math.round(n / 1e6)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`);
  const MADE = { pkg: "Instalador", app: "Programa", plugin: "Plugin", archive: "Archivo comprimido", image: "Disco .dmg", text: "Texto", windows: "Es para Windows: en tu Mac no sirve" };
  const signed = (item) => (item.signed == null ? "" : !item.signed ? "Sin firma: nadie responde por él" : item.checked ? `Firmado por ${item.by}` : `Firmado por ${item.by}, sin revisión de Apple`);
  let root = null;

  function open() {
    if (root) return;
    const mac = ycMac;
    if (!document.getElementById("mb-css")) document.head.append(Object.assign(document.createElement("style"), { id: "mb-css", textContent: CSS }));
    root = Object.assign(document.createElement("div"), { id: "mb" });
    root.setAttribute("role", "dialog");
    root.setAttribute("aria-label", "Descargas en tu Mac");
    document.body.append(root);
    const here = root;
    const on = { files: [], coming: [], downloads: [], tabs: [], extensions: null, room: null, keep: 0 };
    // Where the user is: the list, the browser, or what a download holds.
    let view = "list", web = null, told = "", bad = "", note = "", looked = null, path = [], picked = new Set(), busy = null, ready = null, upload = null, leave = () => {}, looking = 0;
    const send = (what) => mac.send(what);
    const shelf = (what) => send({ shelf: what });
    const browse = (what) => send({ browse: what });

    const head = (title, back) => `<header><button class="round" data-do="${back}" aria-label="${back === "close" ? "Cerrar" : "Volver"}">${svg(back === "close" ? I.close : I.back)}</button><div><b>${esc(title)}</b><small class="${bad ? "bad" : mac.here ? "on" : ""}">${esc(bad || (mac.here ? told || "Conectado a tu Mac" : "Buscando tu Mac… Tiene que estar prendida, con YC Studio abierto."))}</small></div></header>`;
    const over = (html) => {
      here.querySelector(".over")?.remove();
      const el = Object.assign(document.createElement("div"), { className: "over", innerHTML: `<div>${html}</div>` });
      el.addEventListener("click", (e) => e.target === el && el.remove());
      here.append(el);
      return el;
    };
    const flash = (text) => { told = text; if (view !== "web") draw(); else web.say(text); };

    function draw() {
      if (root !== here || view === "web") return;
      const scroll = here.querySelector(".scroll")?.scrollTop ?? 0;
      const sheet = here.querySelector(".over");
      here.innerHTML = view === "look" ? drawLook() : drawList();
      here.querySelector(".scroll").scrollTop = scroll;
      if (sheet) here.append(sheet);
    }
    const coming = () => [...on.downloads.filter((d) => d.state === "inProgress"), ...on.coming];
    function drawList() {
      const way = coming().map((d) => {
        const part = d.of ? Math.min(100, (100 * d.got) / d.of) : 0;
        const says = d.state === "looking" ? "Buscando quién lo comparte…" : d.state !== "inProgress" ? d.state : `${d.of ? `${Math.floor(part)}% de ${size(d.of)}` : size(d.got)}${d.torrent ? `, ${d.people} compartiendo` : ""}`;
        return `<div class="row"><span><b>${esc(d.name)}</b><div class="bar"><div style="width:${part}%"></div></div><small>${esc(says)}</small></span><button class="round" data-do="cancel" data-id="${esc(d.id)}" aria-label="Cancelar">${svg(I.close, 18)}</button></div>`;
      }).join("");
      const files = on.files.map((f) => `<button class="row" data-do="file" data-name="${esc(f.name)}">${svg(I.box)}<span><b>${esc(f.name)}</b><small>${size(f.size)}</small></span>${svg(I.next, 18)}</button>`).join("");
      // An app from before it told says nothing.
      const tight = on.room !== null && on.room < on.keep * 2;
      const room = on.room === null ? "" : `<p class="dim${tight ? " tight" : ""}">${on.room <= on.keep ? `Tu Mac casi no tiene espacio: quedan ${size(on.room)}. Así no baja nada más. Borra algo ahí y vacía la Papelera.` : `Tu Mac tiene ${size(on.room)} libres.${tight ? " Ya queda poco: se dejan siempre 5 GB sin tocar." : ""}`}</p>`;
      return `${head("Descargas en tu Mac", "close")}<div class="scroll">
        <button class="big" data-do="link" ${mac.here ? "" : "disabled"}>${svg(I.link)}Pegar un link</button>
        <p class="dim">Búscalo en el navegador de tu cel, copia el link de la descarga y pégalo aquí.</p>
        <div class="pair"><button class="big soft" data-do="web" ${mac.here ? "" : "disabled"}>${svg(I.globe)}Navegador</button><button class="big soft" data-do="send" ${mac.here && !upload ? "" : "disabled"}>${svg(I.up)}${upload ? `${upload.done}%` : "Subir un archivo"}</button></div>
        ${mac.here ? room : ""}
        ${way ? `<h3>Bajando</h3>${way}` : ""}${files ? `<h3>En tu Mac</h3>${files}` : mac.here && !way ? '<p class="dim">Lo que bajes sale aquí y queda en tu Mac, en Descargas, YC Studio. Después lo abres, ves qué trae y lo instalas.</p>' : ""}</div>`;
    }
    function drawLook() {
      const { name, at } = path.at(-1);
      const title = at ? at.split("/").pop() : name;
      let html = "";
      if (busy) {
        html = busy.ok ? done() : busy.failed ? `<h3>No se instaló</h3><p>${esc(busy.failed)}</p><button class="big soft" data-do="again">Volver</button>` : `<h3>Instalando en tu Mac</h3><div class="bar"><div style="width:${busy.done ?? 0}%"></div></div><p class="dim">Puedes salir de aquí: la Mac sigue sola.</p>`;
      } else if (!looked) html = '<p class="dim">Viendo qué trae…</p>';
      else if (looked.locked) html = `<p>${looked.wrong ? "Esa no es. " : ""}Ese archivo pide una contraseña. Casi siempre sale en la página de donde lo bajaste.</p><form data-form="locked"><input class="field" name="it" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" aria-label="Contraseña del archivo"><button class="big">Abrir</button></form>`;
      else if (looked.failed) html = `<p>${esc(looked.failed)}</p>`;
      else {
        const plugins = looked.items.filter((i) => i.kind === "plugin");
        const row = (i) => {
          const about = [i.kind === "plugin" ? `Plugin ${i.format}` : MADE[i.kind] ?? "", signed(i)].filter(Boolean).join(". ");
          const check = i.kind === "plugin";
          return `<button class="row" ${check ? `role="checkbox" aria-checked="${picked.has(i.at)}"` : i.kind === "windows" ? "disabled" : ""} data-do="item" data-at="${esc(i.at)}">${check ? `<i>${picked.has(i.at) ? svg('<path d="M5 12l5 5 9-10"/>', 16) : ""}</i>` : svg(i.kind === "text" ? I.text : I.box)}<span><b>${esc(i.name)}</b><small class="${i.signed === false ? "bad" : ""}">${esc(about)}</small></span>${check || i.kind === "windows" ? "" : svg(I.next, 18)}</button>`;
        };
        html = looked.items.map(row).join("") || '<p>No encontré instaladores ni plugins ahí.</p>';
        if (plugins.length) html += `<button class="big" data-do="plugins" ${picked.size ? "" : "disabled"}>Instalar ${picked.size === 1 ? "1 plugin" : `${picked.size} plugins`}</button>`;
      }
      const bin = path.length === 1 && !busy ? `<button class="big soft" data-do="bin">${svg(I.bin)}Mandar a la Papelera de la Mac</button><p class="dim">Sigue ocupando espacio hasta que vacíes la Papelera.</p>` : "";
      return `${head(title, "back")}<div class="scroll">${html}${bin}</div>`;
    }
    function done() {
      if (!ready) return '<h3>Instalado</h3><p class="dim">La Mac está buscando los plugins nuevos…</p>';
      const all = ready.map((p) => `<div class="row"><span><b>${esc(p.name)}</b><small>${esc(p.format)}</small></span><button class="round" data-do="window" data-uid="${esc(p.uid)}" aria-label="Abrir su ventana">${svg(I.next, 18)}</button></div>`).join("");
      return `<h3>Listo</h3>${all ? `<p>Ya está en tu Mac y en YC Studio. Ábrelo para activarlo o cambiar de preset.</p>${all}` : "<p>Se instaló. YC Studio no encontró plugins nuevos: puede ser una versión nueva de uno que ya tenías, o algo que no es un plugin.</p>"}<button class="big soft" data-do="list">Volver a las descargas</button>`;
    }

    function look(password = "") {
      looked = null;
      picked.clear();
      const { name, at } = path.at(-1);
      shelf({ look: { name, at, password } });
      draw();
    }
    const item = (at) => looked.items.find((i) => i.at === at);
    const install = (what) => { busy = { done: 0 }; ready = null; bad = ""; shelf({ install: { name: path[0].name, ...what } }); draw(); };
    // The system's installer, without its window: the password once, and what to leave out.
    let choices = null;
    function packaged(it, wrong = false) {
      const el = over(`<h2>${esc(it.name)}</h2><p class="${it.signed ? "dim" : ""}">${esc(signed(it))}.</p><div class="parts"></div><form data-form="package"><p>${wrong ? "Esa no es la contraseña. Prueba otra vez." : "Para instalarlo, la Mac pide la contraseña con la que entras en ella. Se usa esta vez y no se guarda."}</p><input class="field" name="it" type="password" autocomplete="off" aria-label="Contraseña de la Mac"><button class="big">Instalar</button></form><button class="big soft" data-do="installer" data-at="${esc(it.at)}">Ver la ventana del instalador</button>`);
      el.dataset.at = it.at;
      choices = (all) => {
        el.querySelector(".parts").innerHTML = all.length > 1 ? all.map((c) => `<button type="button" class="row" role="checkbox" aria-checked="${c.on}" data-do="part" data-id="${esc(c.id)}"><i>${svg('<path d="M5 12l5 5 9-10"/>', 16)}</i><span>${esc(c.title)}</span></button>`).join("") : "";
      };
      if (!wrong) shelf({ choices: { name: path[0].name, at: it.at } });
    }
    function installer(at) {
      const it = item(at);
      here.querySelector(".over")?.remove();
      const { name } = path[0];
      ycMacWindow.open({
        name: it.name,
        begin: (anyway) => shelf({ run: { name, at, anyway } }),
        ended() { busy = { ok: true }; ready = null; shelf({ scan: true }); draw(); },
      }, mac);
    }

    // The Mac's Chrome.
    function surf(to = "") {
      view = "web";
      here.innerHTML = `<header class="web"><button class="round" data-do="list" aria-label="Volver a las descargas">${svg(I.close)}</button><form data-form="address"><input name="it" inputmode="url" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" placeholder="Busca o escribe una dirección" aria-label="Dirección"></form></header><div class="loading" hidden></div><div class="view"><p>Abriendo el Chrome de tu Mac, escondido…</p><button class="hint" data-do="type" hidden>${svg(I.type, 20)}Escribir</button><button class="hint dark" data-do="tabs" hidden></button></div><nav><button data-do="wback" aria-label="Atrás">${svg(I.back)}</button><button data-do="wnext" aria-label="Adelante">${svg(I.next)}</button><button data-do="reload" aria-label="Recargar">${svg(I.again)}</button><button data-do="type" aria-label="Escribir">${svg(I.type)}</button><button data-do="extensions" aria-label="Extensiones">${svg(I.piece)}</button><button data-do="list" aria-label="Descargas">${svg(I.down)}<em hidden></em></button><button class="tabs" data-do="tabs" aria-label="Pestañas"><b>1</b></button></nav><input class="typer" autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck="false" aria-label="Escribir en la página">`;
      const $ = (s) => here.querySelector(s);
      const area = $(".view"), canvas = document.createElement("canvas"), pen = canvas.getContext("2d");
      const address = $("header input"), typer = $(".typer");
      let shown = false, partly = null, newest = 0, drawing = Promise.resolve(), many = 0, stuck = 0, sized = "", timer = 0, hide = 0;
      const fit = (force = false) => {
        const now = [Math.round(area.clientWidth), Math.round(area.clientHeight), Math.min(2, devicePixelRatio)];
        if (!force && sized === String(now)) return;
        sized = String(now);
        browse({ size: now, ...(force ? { hello: true } : {}) });
      };
      // The keyboard takes half of the screen: the page is what is left, and its field goes to where it is seen.
      const tall = () => { here.style.height = `${visualViewport.height}px`; here.style.bottom = "auto"; scrollTo(0, 0); clearTimeout(timer); timer = setTimeout(fit, 150); };
      visualViewport.addEventListener("resize", tall);
      const resized = new ResizeObserver(() => { clearTimeout(timer); timer = setTimeout(fit, 150); });
      resized.observe(area);
      const fingers = new Map();
      let moved = 0;
      const points = () => [...fingers].map(([id, p]) => [p.x, p.y, id]);
      const where = (t) => { const box = area.getBoundingClientRect(); return { x: Math.round(t.clientX - box.left), y: Math.round(t.clientY - box.top) }; };
      const touch = (kind) => browse({ touch: [kind, ...points()] });
      let number = 0;
      const ids = new Map();
      area.addEventListener("pointerdown", (e) => {
        if (!shown || e.target.closest("button")) return;
        e.preventDefault();
        area.setPointerCapture(e.pointerId);
        if (!fingers.size) number = 0;
        ids.set(e.pointerId, number);
        fingers.set(number++, where(e));
        touch("start");
      });
      area.addEventListener("pointermove", (e) => {
        if (!ids.has(e.pointerId)) return;
        fingers.set(ids.get(e.pointerId), where(e));
        moved ||= setTimeout(() => { moved = 0; if (fingers.size) touch("move"); }, 30);
      });
      const lift = (e) => {
        if (!ids.has(e.pointerId)) return;
        if (moved) { clearTimeout(moved); moved = 0; touch("move"); }
        fingers.delete(ids.get(e.pointerId));
        ids.delete(e.pointerId);
        touch("end");
      };
      area.addEventListener("pointerup", lift);
      area.addEventListener("pointercancel", lift);
      typer.value = " ";
      typer.addEventListener("beforeinput", (e) => {
        e.preventDefault();
        if (e.inputType.startsWith("delete")) return browse({ key: "Backspace" });
        if (e.inputType === "insertLineBreak") return browse({ key: "Enter" });
        const text = e.data ?? e.dataTransfer?.getData("text/plain");
        if (text) browse({ text });
      });
      typer.addEventListener("keydown", (e) => { const key = { Enter: "Enter", Tab: "Tab", Escape: "Escape" }[e.key]; if (key) { e.preventDefault(); browse({ key }); } });
      typer.addEventListener("focus", () => { $(".hint").hidden = true; });
      web = {
        begin: () => fit(true),
        say(text) {
          const chip = $(".hint.dark");
          chip.textContent = text;
          chip.hidden = false;
          clearTimeout(hide);
          hide = setTimeout(() => { chip.hidden = true; }, 5000);
        },
        failed(text) { shown = false; canvas.remove(); $(".view p")?.remove(); area.insertAdjacentHTML("afterbegin", `<p>${esc(text)}</p>`); },
        said(now) {
          const tab = now.tabs.find((t) => t.id === now.at);
          const old = on.tabs.length;
          Object.assign(on, { tabs: now.tabs, at: now.at, downloads: now.downloads });
          if (document.activeElement !== address) address.value = !tab || tab.url === "about:blank" ? "" : tab.url.replace(/^https?:\/\/(www\.)?/, "");
          $(".loading").hidden = !now.loading;
          // A page that asks whether a person is there asks for ever here: this Chrome is driven by a program, and says so.
          const asks = /^(just a moment|un momento|performing security|attention required)/i.test(tab?.title ?? "");
          if (!asks) clearTimeout(stuck), (stuck = 0);
          else stuck ||= setTimeout(() => over('<h2>Esta página no deja pasar a este navegador</h2><p>Pide comprobar que eres una persona y aquí se queda dando vueltas. Ábrela en el navegador normal de tu cel, copia el link de la descarga y pégalo aquí, o sube el archivo.</p><button class="big" data-do="list">Ir a pegar el link</button>'), 12_000);
          $('[data-do="wback"]').disabled = !now.back;
          $('[data-do="wnext"]').disabled = !now.forward;
          $(".tabs b").textContent = now.tabs.length;
          if (old && now.tabs.length > old && !web.asked) web.say("Se abrió otra pestaña. Toca para verla.");
          web.asked = false;
          const way = coming().length;
          $("nav em").hidden = !way;
          $("nav em").textContent = way;
          if (way > many) web.say("Bajando a tu Mac…");
          many = way;
        },
        typing(yes) { $(".hint").hidden = !yes || document.activeElement === typer; if (!yes) typer.blur(); },
        type: () => typer.focus(),
        picture(bytes) {
          const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
          const [it, part, of] = [v.getUint32(0, true), v.getUint8(4), v.getUint8(5)];
          if (partly?.it !== it) partly = { it, parts: [] };
          partly.parts[part] = bytes.subarray(10);
          if (partly.parts.filter(Boolean).length < of) return;
          const jpeg = new Blob(partly.parts, { type: "image/jpeg" });
          const [w, h] = [v.getUint16(6, true), v.getUint16(8, true)];
          partly = null;
          newest = it;
          browse({ seen: it });
          drawing = drawing.then(async () => {
            if (it !== newest) return;
            try {
              const image = await createImageBitmap(jpeg);
              if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
              pen.drawImage(image, 0, 0);
              image.close();
              if (!shown) { shown = true; $(".view p")?.remove(); area.prepend(canvas); }
            } catch {}
          });
        },
        end() {
          clearTimeout(timer);
          clearTimeout(stuck);
          clearTimeout(hide);
          clearTimeout(moved);
          resized.disconnect();
          visualViewport.removeEventListener("resize", tall);
          here.style.height = here.style.bottom = "";
          browse({ close: true });
          web = null;
        },
      };
      web.begin();
      if (to) browse({ go: to });
      else if (!on.tabs.length) address.focus();
    }
    function tabs() {
      const all = on.tabs.map((t) => `<div class="row"><button style="flex:1;min-width:0;text-align:left;padding:10px 0" data-do="tab" data-id="${esc(t.id)}"><b>${esc(t.title || t.url)}</b><small>${esc(t.url.replace(/^https?:\/\//, "").slice(0, 60))}</small></button><button class="round" data-do="shut" data-id="${esc(t.id)}" aria-label="Cerrar pestaña">${svg(I.close, 18)}</button></div>`).join("");
      over(`<h2>Pestañas</h2>${all}<button class="big soft" data-do="newtab">${svg(I.plus)}Otra pestaña</button>`);
    }
    function extensions() {
      const all = on.extensions === null ? '<p class="dim">Un momento…</p>' : on.extensions.map((x) => `<div class="row"><button style="flex:1;text-align:left;min-height:50px" data-do="popup" data-page="${esc(x.page ?? "")}" ${x.page ? "" : "disabled"}><b>${esc(x.name)}</b><small>${x.page ? "Toca para abrirla" : "Trabaja sola"}</small></button><button class="round" data-do="unplug" data-id="${esc(x.id)}" aria-label="Quitar">${svg(I.bin, 18)}</button></div>`).join("");
      over(`<h2>Extensiones</h2>${all}<form data-form="extension"><p>Para agregar una, como tu VPN o un bloqueador de anuncios, pega su link de la Chrome Web Store.</p><input class="field" name="it" inputmode="url" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="https://chromewebstore.google.com/…" aria-label="Link de la extensión"><button class="big">Agregar</button></form><p class="dim">El VPN cubre lo que haces en este navegador. Los torrents no pasan por él.</p>`).classList.add("ext");
    }
    function magnet(link) {
      const name = new URLSearchParams(link.slice(link.indexOf("?"))).get("dn");
      over(`<h2>${esc(name || "Torrent")}</h2><p>Se baja directo a tu Mac. Ojo: un torrent no pasa por el VPN de tu navegador, así que los demás que lo comparten ven tu conexión.</p><button class="big" data-do="magnet">Bajar</button>`).dataset.link = link;
    }

    // A file of the phone's, a part at a time.
    async function give(file) {
      upload = { done: 0, got: 0 };
      draw();
      let first = true;
      for (let from = 0; (from < file.size || first) && upload; from += PART * 8) {
        const bytes = new Uint8Array(await file.slice(from, from + PART * 8).arrayBuffer());
        for (let i = 0; (i < bytes.length || first) && upload; i += PART - (PART % 3)) {
          const end = Math.min(bytes.length, i + PART - (PART % 3));
          let text = "";
          for (let n = i; n < end; n += 8192) text += String.fromCharCode(...bytes.subarray(n, Math.min(end, n + 8192)));
          shelf({ part: btoa(text), first, last: from + end >= file.size, ...(first ? { name: file.name, size: file.size } : {}) });
          first = false;
        }
        // What the Mac has, not what left: a slow network would hold it all in the phone.
        const sent = Math.min(file.size, from + bytes.length);
        const began = Date.now();
        while (upload && upload.got < sent) {
          if (Date.now() - began > 60_000) { upload = null; bad = "Se cortó la subida. Prueba otra vez."; break; }
          await new Promise((ok) => setTimeout(ok, 40));
        }
        if (upload) { upload.done = Math.round((100 * sent) / Math.max(1, file.size)); draw(); }
      }
      upload = null;
      draw();
    }

    here.addEventListener("submit", (e) => {
      e.preventDefault();
      const form = e.target, it = form.elements.it.value.trim();
      const what = form.dataset.form;
      if (!it) return;
      if (what === "address") { form.elements.it.blur(); browse({ go: it }); }
      if (what === "locked") look(it);
      if (what === "extension") { form.querySelector("p").textContent = "Agregando…"; browse({ add: it }); }
      if (what === "link") { here.querySelector(".over").remove(); if (it.startsWith("magnet:")) { shelf({ magnet: it }); flash("Buscando quién lo comparte…"); } else surf(it); }
      if (what === "says") { browse({ dialog: true, says: it }); here.querySelector(".over").remove(); }
      if (what === "package") {
        const over = here.querySelector(".over");
        const out = [...over.querySelectorAll('.parts [aria-checked="false"]')].map((b) => b.dataset.id);
        const { at } = over.dataset;
        // As typed: a password may begin with a space.
        const password = form.elements.it.value;
        form.reset();
        over.remove();
        install({ at: [at], password, out });
      }
    });
    here.addEventListener("click", (e) => {
      const el = e.target.closest("[data-do]");
      if (!el) return;
      const { id, at, name, uid, page } = el.dataset;
      const done = () => here.querySelector(".over")?.remove();
      ({
        close,
        list() { web?.end(); view = "list"; [looked, busy, path, told, bad] = [null, null, [], "", ""]; done(); shelf({ hello: true }); draw(); },
        back() {
          if (busy) { busy = null; return draw(); }
          path.pop();
          if (!path.length) { view = "list"; draw(); } else look();
        },
        again() { busy = null; draw(); },
        web: () => surf(),
        link: () => over('<h2>Pegar un link</h2><p>De una página, de un archivo o de un torrent (empieza con magnet:).</p><form data-form="link"><input class="field" name="it" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Link"><button class="big">Bajar o abrir</button></form>').querySelector("input").focus(),
        send() { const pick = Object.assign(document.createElement("input"), { type: "file" }); pick.onchange = () => pick.files[0] && give(pick.files[0]); pick.click(); },
        cancel() { if (/^t\d+$/.test(id)) shelf({ stop: id }); else browse({ cancel: id }); },
        file() { view = "look"; path = [{ name, at: "" }]; busy = null; look(); },
        item() {
          const it = item(at);
          if (it.kind === "plugin") { if (!picked.delete(at)) picked.add(at); return draw(); }
          if (it.kind === "text") { over(`<h2>${esc(it.name)}</h2><pre>Un momento…</pre>`); return shelf({ read: { name: path[0].name, at } }); }
          if (it.kind === "pkg") return packaged(it);
          if (it.kind === "app") return over(`<h2>${esc(it.name)}</h2><p>${esc(signed(it))}.</p><p>Es un programa de tu Mac. Lo abro allá y ves y tocas su ventana desde aquí, para poner seriales o lo que pida. Mientras tanto se ve en la pantalla de la Mac.</p><button class="big" data-do="installer" data-at="${esc(at)}">Abrir su ventana</button>`);
          path.push({ name: path[0].name, at });
          look();
        },
        installer: () => installer(at),
        plugins: () => install({ at: [...picked] }),
        part() { el.setAttribute("aria-checked", el.getAttribute("aria-checked") !== "true"); },
        bin() { shelf({ drop: path[0].name }); view = "list"; path = []; draw(); },
        window: () => ycMacWindow.open(ready.find((p) => p.uid === uid), mac),
        wback: () => browse({ back: true }),
        wnext: () => browse({ forward: true }),
        reload: () => browse({ reload: true }),
        type: () => web.type(),
        tabs,
        tab() { browse({ tab: id }); done(); },
        shut() { browse({ shut: id }); el.closest(".row").remove(); },
        newtab() { web.asked = true; browse({ new: "" }); done(); },
        extensions() { on.extensions = null; browse({ extensions: true }); extensions(); },
        popup() { web.asked = true; browse({ new: page }); done(); },
        unplug: () => browse({ remove: id }),
        magnet() { shelf({ magnet: here.querySelector(".over").dataset.link }); done(); flash("Buscando quién lo comparte…"); },
        yes() { browse({ dialog: true }); done(); },
        no() { browse({ dialog: false }); done(); },
      })[el.dataset.do]?.();
    });
    for (const type of ["keydown", "keyup", "keypress", "paste"]) here.addEventListener(type, (e) => e.stopPropagation());

    const hooks = {
      here(is) {
        if (root !== here) return;
        if (is) { shelf({ hello: true }); web?.begin(); } else if (upload) { upload = null; bad = "Se cortó la subida. Prueba otra vez."; }
        if (view === "look" && is && !looked && !busy) look();
        if (view === "web") { if (!is) web.say("Se perdió la conexión. Volviendo…"); } else draw();
      },
      bytes(message) { if (message[0] === PAGE) web?.picture(message.subarray(1)); },
      said({ browse: b, shelf: s }) {
        if (root !== here) return;
        if (b) {
          if (b.tabs) { if (web) web.said(b); else { on.downloads = b.downloads; draw(); } }
          if ("typing" in b) web?.typing(b.typing);
          if (b.failed) { if (web) web.failed(b.failed); else { bad = b.failed; draw(); } }
          if (b.magnet) magnet(b.magnet);
          if (b.extensions) { on.extensions = b.extensions; if (here.querySelector(".ext")) extensions(); }
          if (b.added) flash(`Listo: «${b.added}» ya está en tu navegador.`);
          if (b.refused) { if (here.querySelector(".ext")) here.querySelector(".ext form p").textContent = b.refused; else flash(b.refused); }
          if (b.dialog) {
            const { text, kind, was } = b.dialog;
            over(`<p>${esc(text)}</p>${kind === "prompt" ? `<form data-form="says"><input class="field" name="it" value="${esc(was ?? "")}"><button class="big">Aceptar</button></form>` : '<button class="big" data-do="yes">Aceptar</button>'}${kind === "alert" ? "" : '<button class="big soft" data-do="no">Cancelar</button>'}`);
          }
        }
        if (!s) return;
        if (s.files) { Object.assign(on, { files: s.files, coming: s.coming, room: s.room ?? null, keep: s.keep ?? 0 }); if (view === "list") draw(); }
        if (s.whole) flash(`Ya está en tu Mac: ${s.whole}`);
        if (s.failed) { if (s.upload) upload = null; bad = s.failed; if (web) web.say(s.failed); else draw(); }
        if (s.got && upload) upload.got = s.got;
        if (s.read) { const pre = here.querySelector(".over pre"); if (pre) pre.textContent = s.read.text; }
        if (s.choices) choices?.(s.choices);
        if (s.looked && path.length && s.looked.name === path[0].name && s.looked.at === path.at(-1).at) {
          looked = s.looked;
          // One format of each is enough, and the newest serves best.
          const plugins = (looked.items ?? []).filter((i) => i.kind === "plugin");
          const plain = (i) => i.name.replace(/\.[^.]+$/, "");
          const ORDER = ["VST3", "AU", "CLAP", "VST"];
          for (const name of new Set(plugins.map(plain))) picked.add(ORDER.map((f) => plugins.find((i) => plain(i) === name && i.format === f)).find(Boolean).at);
          draw();
        }
        if (s.installing && busy) {
          const was = s.installing;
          if (was.wrong) { busy = null; draw(); const it = looked.items.find((i) => i.kind === "pkg" && i.at === (last ?? i.at)); if (it) packaged(it, true); } else { busy = { ...busy, ...was }; if (was.at) last = was.at; draw(); }
        }
        if (s.ready) { ready = s.ready; if (view === "look") draw(); }
      },
      replaced() { close(); ycUI.say?.("Se conectó desde otra pestaña u otro teléfono."); },
    };
    let last = null;
    const alive = setInterval(() => document.visibilityState === "visible" && shelf({ here: true }), 10_000);
    const back = () => { if (document.visibilityState === "visible" && mac.here) { shelf({ hello: true }); web?.begin(); } };
    document.addEventListener("visibilitychange", back);
    function close() {
      if (root !== here) return;
      web?.end();
      root = null;
      clearInterval(alive);
      document.removeEventListener("visibilitychange", back);
      upload = null;
      leave();
      here.remove();
    }
    draw();
    leave = mac.add(hooks);
  }
  return { open, get isOpen() { return !!root; } };
})();

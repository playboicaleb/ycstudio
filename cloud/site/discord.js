// `Conectar a Discord` in the web studio. A browser can't join Discord's voice, so the sound goes live to the user's
// Mac (`ycMac` in yc-lib.js), whose bot plays it.
(() => {
  const EVERY_MS = 50;
  // More than this waiting to leave (about 3 s of sound): the network does not keep up, and what is late is dropped.
  const MOST = 512 * 1024;
  let state = { status: "off" }; // what the Mac says of its bot
  let wanted = false; // connected, or trying to be, because the user asked
  let error = "";
  let timer = 0;
  let sheet = null;

  const engine = () => globalThis.wasmBindings;
  const live = () => wanted && ycMac.here && state.status === "live";

  function start() {
    error = "";
    wanted = true;
    state = { status: "connecting" };
    ycMac.open({
      here(on) {
        if (on) {
          state = { status: "connecting" };
          ycMac.send({ do: "start" });
        }
        show();
      },
      said(message) {
        if (!message.status) return;
        state = message;
        if (state.status === "failed" || state.status === "off") {
          wanted = false;
          ycMac.close();
        }
        show();
      },
      replaced() {
        wanted = false;
        error = "Se conectó desde otra pestaña u otro teléfono.";
        show();
      },
    });
    show();
  }

  function stop() {
    ycMac.send({ do: "stop" });
    ycMac.close();
    wanted = false;
    state = { status: "off" };
    show();
  }

  // The studio's sound since the last time, as 16-bit stereo after its rate.
  function pump() {
    const sound = engine()?.live_sound?.();
    if (!sound?.length || !live() || ycMac.waiting > MOST) return;
    ycMac.send(sound);
  }

  function pumping(on) {
    if (on === !!timer) return;
    engine()?.live_sound_on?.(on);
    clearInterval(timer);
    timer = on ? setInterval(pump, EVERY_MS) : 0;
  }

  const line = (text) => Object.assign(document.createElement("p"), { textContent: text });
  function button(text, act, main = false) {
    const el = Object.assign(document.createElement("button"), { textContent: text, className: main ? "main" : "" });
    el.addEventListener("click", act);
    return el;
  }

  async function pair(code) {
    try {
      await ycMac.pair(code);
      start();
    } catch (err) {
      error = err.message;
      show();
    }
  }

  function content() {
    if (!ycMac.paired) {
      const input = Object.assign(document.createElement("input"), { placeholder: "Código", maxLength: 9, autocapitalize: "characters", autocomplete: "off" });
      const go = () => pair(input.value);
      input.addEventListener("keydown", (e) => e.key === "Enter" && go());
      return [
        line("El sonido pasa por tu Mac, que tiene el bot. Solo la primera vez:"),
        line("1. En la Mac, abre YC Studio y toca Conectar a Discord."),
        line("2. Toca Usar desde el navegador y escribe aquí el código que sale."),
        input,
        button("Unir con mi Mac", go, true),
      ];
    }
    const cancel = button("Cancelar", stop);
    if (wanted && !ycMac.here) return [line("Buscando tu Mac… Tiene que estar prendida, con YC Studio abierto."), cancel];
    if (wanted && state.status === "live") {
      return [line(state.says ?? `En vivo en ${state.text}. Tus amigos escuchan lo que suena en el studio.`), button("Desconectar", stop)];
    }
    // A Mac app from before this link says nothing of it.
    const invite = (text) => (state.invite ? [button(text, () => open(state.invite, "_blank", "noopener"))] : []);
    if (wanted && state.status === "choose") {
      const rooms = state.rooms.map((r) => button(r.people ? `${r.name} (${r.people})` : r.name, () => ycMac.send({ do: "join", room: r.id })));
      return [line(rooms.length ? "¿En qué canal de voz se escucha?" : state.nothing ?? "El bot no ve ningún canal de voz."), ...rooms, ...invite("Agregar el bot a otro servidor"), cancel];
    }
    if (wanted && state.status === "noserver") return [line("Falta agregar el bot a tu servidor. Ábrelo, elige el servidor y autoriza; aquí sigue solo."), ...invite("Agregar el bot a mi servidor"), cancel];
    if (wanted) return [line("Conectando…"), cancel];
    const forget = button("Unir con otra Mac", () => {
      stop();
      ycMac.forget();
      show();
    });
    return [...(state.status === "failed" ? [line(state.text)] : []), button("Conectar a Discord", start, true), forget];
  }

  function show() {
    pumping(live());
    const open = document.getElementById("yc-discord");
    if (open) {
      open.textContent = live() ? "● Discord" : "Discord";
      open.classList.toggle("live", live());
    }
    if (!sheet) return;
    // Not under the user's fingers while they type the code.
    const typed = sheet.querySelector("input")?.value;
    const box = sheet.firstChild;
    box.replaceChildren(Object.assign(document.createElement("h3"), { textContent: "Discord" }));
    if (error) box.append(Object.assign(line(error), { className: "err" }));
    box.append(...content(), button("Cerrar", close));
    const input = sheet.querySelector("input");
    if (input && typed) input.value = typed;
  }

  function close() {
    sheet?.remove();
    sheet = null;
    error = "";
  }

  // The editor listens on the whole page for keys and touches: what happens in the sheet stays there.
  function openSheet() {
    close();
    sheet = document.createElement("div");
    sheet.id = "yc-discord-sheet";
    sheet.append(document.createElement("div"));
    for (const type of ["keydown", "keyup", "keypress", "paste", "touchstart", "touchend", "touchmove", "pointerdown", "pointerup", "wheel"]) {
      sheet.addEventListener(type, (e) => e.stopPropagation());
    }
    sheet.addEventListener("click", (e) => e.target === sheet && close());
    document.body.append(sheet);
    show();
  }

  const style = document.createElement("style");
  style.textContent = `
    #yc-discord { color: #fff; background: #3a424c; border: 0; padding: 6px 10px; border-radius: 999px; font: inherit; font-weight: 600; }
    #yc-discord.live { background: #5865f2; }
    #yc-discord-sheet { position: fixed; inset: 0; z-index: 30; display: grid; place-items: center; background: rgba(0, 0, 0, .6);
      font: 15px/1.4 system-ui, -apple-system, sans-serif; color: #e6eaf0; touch-action: auto; }
    #yc-discord-sheet > div { box-sizing: border-box; width: min(360px, calc(100vw - 32px)); max-height: 85vh; overflow: auto;
      padding: 18px; border-radius: 16px; background: #22282f; display: flex; flex-direction: column; gap: 10px; }
    #yc-discord-sheet h3, #yc-discord-sheet p { margin: 0; }
    #yc-discord-sheet .err { color: #ff9a9a; }
    #yc-discord-sheet input { font: 600 20px/1 ui-monospace, monospace; letter-spacing: .12em; text-transform: uppercase; text-align: center;
      padding: 12px; border-radius: 10px; border: 1px solid #4a545f; background: #14181c; color: #fff; }
    #yc-discord-sheet button { font: inherit; padding: 11px; border: 0; border-radius: 10px; background: #3a424c; color: #fff; }
    #yc-discord-sheet button.main { background: #5865f2; font-weight: 600; }`;
  addEventListener("DOMContentLoaded", () => {
    document.head.append(style);
    const open = Object.assign(button("Discord", openSheet), { id: "yc-discord" });
    document.getElementById("yc-status").before(open);
  });
})();

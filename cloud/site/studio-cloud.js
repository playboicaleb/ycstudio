// The editor under the cloud library: `studio.html?song=<id>` opens that song from the cloud, and every save and
// autosave goes back to it (`globalThis.ycstudioCloud`, which the app calls; see src/project_files/web.rs). A song the
// editor saves under another name (Save New, another song opened inside the editor) becomes a new cloud song in the
// same folder.
(() => {
  const params = new URLSearchParams(location.search);
  let songId = params.get("song");
  const folder = params.get("folder");
  let readOnly = false;
  const known = new Map(); // file name in the editor → cloud song id
  let boundName = null; // the editor's file name for `songId`, once known

  // ---- Status pill and the way back to the library ----
  const bar = document.createElement("div");
  bar.id = "yc-bar";
  bar.innerHTML =
    '<a id="yc-back" href="./">‹ Biblioteca</a><span id="yc-status"></span>';
  const style = document.createElement("style");
  // Small, in the bottom-left corner over the keyboard's lowest keys; the status shows for a moment after each change.
  style.textContent = `
    #yc-bar { position: fixed; left: calc(6px + env(safe-area-inset-left)); bottom: calc(6px + env(safe-area-inset-bottom));
      z-index: 10; display: flex; gap: 6px; align-items: center; padding: 3px; border-radius: 999px;
      background: rgba(20, 24, 28, .85); font: 12px/1 system-ui, -apple-system, sans-serif; color: #c7ceda;
      -webkit-user-select: none; user-select: none; white-space: nowrap; }
    #yc-back { color: #fff; text-decoration: none; background: #ff4f6d; padding: 6px 10px; border-radius: 999px; font-weight: 600; }
    #yc-status { padding-right: 6px; max-width: 60vw; overflow: hidden; text-overflow: ellipsis; }
    #yc-status:empty { display: none; }
    #yc-status.err { color: #ff9a9a; }`;
  let statusTimer = 0;
  const setStatus = (text, err = false) => {
    const el = document.getElementById("yc-status");
    if (!el) return;
    el.textContent = text;
    el.className = err ? "err" : "";
    clearTimeout(statusTimer);
    // A done save fades to just the ✓; errors and work under way stay.
    if (!err && text.endsWith("✓")) statusTimer = setTimeout(() => (el.textContent = "✓"), 2500);
  };
  addEventListener("DOMContentLoaded", () => {
    document.head.append(style);
    document.body.append(bar);
    document.getElementById("yc-back").addEventListener("click", async (e) => {
      e.preventDefault();
      setStatus("Guardando…");
      await flush();
      location.href = "./" + (currentFolder ? `?folder=${encodeURIComponent(currentFolder)}` : "");
    });
  });
  let currentFolder = folder;

  async function api(path, init = {}) {
    const res = await fetch(`api/${path}`, { credentials: "same-origin", ...init });
    if (res.status === 401) {
      location.href = "./";
      throw new Error("Inicia sesión");
    }
    if (!res.ok) {
      let msg = `Error ${res.status}`;
      try {
        msg = (await res.json()).error || msg;
      } catch {}
      throw new Error(msg);
    }
    return res;
  }

  // The cloud song a save of the editor's file `name` goes to.
  async function target(name) {
    if (!name) name = boundName;
    if (name && known.has(name)) return known.get(name);
    if (songId && !boundName) {
      if (name) {
        boundName = name;
        known.set(name, songId);
      }
      return songId;
    }
    const res = await api("songs", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: name || "Nueva canción", folder: currentFolder, ext: (name || "").split(".").pop() || "flm" }),
    });
    const { song } = await res.json();
    songId = song.id;
    readOnly = false;
    boundName = name;
    if (name) known.set(name, songId);
    history.replaceState(null, "", `?song=${encodeURIComponent(songId)}`);
    return songId;
  }

  async function upload(name, bytes) {
    if (readOnly) throw new Error("Esta canción es solo para ver: guárdala con otro nombre para tener tu copia");
    const id = await target(name);
    await api(`songs/${encodeURIComponent(id)}/file`, {
      method: "PUT",
      // The editor's untitled names ("New Song (2).flm") keep the name the song has in the library.
      headers: { "content-type": "application/octet-stream", ...(name && !/^New Song( \(\d+\))?\.flm$/.test(name) ? { "x-file-name": encodeURIComponent(name) } : {}) },
      body: bytes,
    });
  }

  // Autosaves one at a time; only the newest waiting one is sent.
  let running = null;
  let waiting = null;
  function queue(job) {
    waiting = job;
    if (!running) running = drain();
    return running;
  }
  async function drain() {
    while (waiting) {
      const { name, bytes } = waiting;
      waiting = null;
      setStatus("Guardando…");
      try {
        await upload(name, bytes);
        setStatus("Guardado en la nube ✓");
      } catch (err) {
        setStatus(`No se guardó: ${err.message}`, true);
      }
    }
    running = null;
  }
  const flush = () => running || Promise.resolve();

  globalThis.ycstudioCloud = {
    // The editor's Save (Ctrl+S, PROJECT Save): resolves once in the cloud.
    async save({ name, bytes }) {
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
      try {
        await upload(name, bytes);
      } catch (err) {
        setStatus(`No se guardó: ${err.message}`, true);
        throw err;
      }
      setStatus("Guardado en la nube ✓");
      return { name };
    },
    // Edits once they settle.
    autosave({ name, bytes }) {
      if (readOnly) return setStatus("Solo lectura: guarda para tener tu copia", true);
      queue({ name, bytes: bytes.slice() });
    },
  };

  addEventListener("beforeunload", (e) => {
    if (running) e.preventDefault();
  });

  // ---- Loading and errors, shown in the pill (a blank editor otherwise says nothing on a phone) ----
  let started = false;
  const t0 = Date.now();
  addEventListener("error", (e) => setStatus(`Error: ${e.message || e.type}`, true));
  addEventListener("unhandledrejection", (e) => setStatus(`Error: ${e.reason?.message || e.reason}`, true));
  const consoleError = console.error;
  console.error = (...args) => {
    if (!started) setStatus(`Error: ${args.map(String).join(" ").slice(0, 140)}`, true);
    consoleError.apply(console, args);
  };
  addEventListener("DOMContentLoaded", () => {
    const tick = () => {
      if (started) return;
      const canvas = document.getElementById("the_canvas_id");
      if (canvas && canvas.width !== 300 && canvas.width > 0) {
        started = true;
        if (/^Cargando/.test(document.getElementById("yc-status")?.textContent || "")) setStatus(songId ? "Listo" : "Nueva canción");
        return;
      }
      const el = document.getElementById("yc-status");
      if (el && !el.classList.contains("err")) setStatus(`Cargando editor… ${Math.round((Date.now() - t0) / 1000)} s`);
      setTimeout(tick, 1000);
    };
    tick();
  });

  // ---- Opening the song: a drop of its file on the editor, once the editor listens ----
  async function open() {
    if (!songId) return;
    try {
      const meta = (await (await api(`songs/${encodeURIComponent(songId)}`)).json()).song;
      readOnly = meta.access === "read";
      currentFolder = meta.access === "own" ? meta.folder_id : currentFolder;
      document.title = `${meta.name} · YC Studio`;
      if (!meta.size) {
        if (started) setStatus(readOnly ? "Solo lectura" : "Nueva canción");
        return;
      }
      const res = await api(`songs/${encodeURIComponent(songId)}/file`);
      const bytes = await res.arrayBuffer();
      const name = `${meta.name}.${meta.ext}`;
      boundName = name;
      known.set(name, songId);
      const file = new File([bytes], name, { type: "application/octet-stream" });
      await editorReady();
      const canvas = document.getElementById("the_canvas_id");
      const drop = () => {
        const dt = new DataTransfer();
        dt.items.add(file);
        for (const type of ["dragenter", "dragover", "drop"]) {
          canvas.dispatchEvent(new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true }));
        }
      };
      drop();
      setStatus(readOnly ? "Solo lectura" : "Guardado en la nube ✓");
    } catch (err) {
      setStatus(`No se abrió: ${err.message}`, true);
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

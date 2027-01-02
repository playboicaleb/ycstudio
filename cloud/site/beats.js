// "Beats": pages of ready-made drums and melodies, by genre and tempo. The library shows them in its Beats tab
// (`ycBeats.mount`) and the editor in a sheet over the song (`ycBeats.studio`), so both pages load this file inline
// (tools/cloud-site.sh). Who may see or change a page is decided by the API (functions/api, "Beats"); this only offers
// what it will accept.
//
// A beat is { name, genre, type, bpm, swing, bars, open, order, label } with either `rows`, drums of one sound each
// ({ name, builtin, sound, level, tone, tip, steps }), or `notes` ([step, steps long, key, velocity]) and the `sound`
// that plays them. A step is 0, or its strength 1 to 3 plus 3 for each hit of a roll past the first.
//
// A beat of several channels is its first one with the others in `layers`, each a beat too (`part`: the first one's own
// name). Notes with `hit`, a key, are a drum played by a sampler: the rack shows them as steps, on that key.
globalThis.ycBeats = (() => {
  // ---- The beats that come with the page ----
  const GENRES = ["Trap", "Reggaetón", "Drill", "Jersey", "R&B", "Afrobeats", "Boom bap", "House"];
  const DRUMS = ["Kick", "Snare", "Clap", "Closed Hat", "Open Hat", "Tom", "Perc", "Crash"];
  const NAMES = { Kick: "808 Kick", "Closed Hat": "Hi-hat", "Open Hat": "Open hat" };
  const COLORS = { Kick: "#ff4a5c", Snare: "#ff8a4c", Clap: "#ffcf4a", "Closed Hat": "#defb48", "Open Hat": "#9eec48", Tom: "#55e05a", Perc: "#3ddc84", Crash: "#3ee6c4" };
  const NOTE_COLOR = "#3ee6c4";
  const LEVEL = 0.8531; // the editor's default pad level
  const ROOT = { id: "beats", name: "Beats", kind: "steps", genres: GENRES };
  const VOLUME = [0, 0.45, 0.72, 1];

  // Rows in the order of DRUMS, two bars each: x full, o medium, - soft, 2 3 4 a roll of that many, . nothing.
  const STEP = { x: 3, o: 2, "-": 1, 2: 5, 3: 8, 4: 11 };
  function drums(name, genre, type, bpm, swing, lines, label = "") {
    const rows = DRUMS.map((builtin, i) => {
      const line = (lines[i] || "").replace(/ /g, "");
      return { name: NAMES[builtin] ?? builtin, builtin, sound: null, level: LEVEL, tone: 0, tip: null, steps: Array.from({ length: 32 }, (_, s) => STEP[line[s]] ?? 0) };
    });
    return { name, genre, type, bpm, swing, bars: 2, open: false, order: 0, label, rows };
  }
  const EIGHTHS = "x-o-x-o-x-o-x-o-";
  const BASE = {
    "base-trap": drums("Trap general", "Trap", "general", 140, 0, ["x..x....x.x..... x.....x...x..x..", "........x....... ........x.......", "........o....... ........o.......", "x.o.x.o.x.o.x.3. x.o.x.o.x.xx2.4.", "......x......... ..............x."]),
    "base-taykeith": drums("Tay Keith", "Trap", "estilo", 120, 0, ["x..x..x...x...x. x..x..x...x..x..", "....x.......x... ....x.......x...", "....o.......o... ....o.......o.o.", "x.xxx.xxx.xxx.2x x.xxx.xxx.xx2x3.", "..............x. ................"]),
    "base-pierre-1": { ...drums("Pi'erre Bourne", "Trap", "estilo", 130, 0.15, ["x.....x...x..... x..x..x...x...x.", "........x....... ........x.......", "", "x.x.x.x.x.x.x.x. x.x.x.x.x.x.xxx.", "..x.......x..... ..x.......x....."]), order: 1 },
    "base-pierre-2": { ...drums("Pi'erre Bourne", "Trap", "estilo", 130, 0.15, ["x.....x...x..... x..x..x...x...x.", "........x....... ........x.......", "", "x.x.x.x.x.x.x.x. x.x.x.x.x.x.xxx.", "..x...x...x...x. ..x...x...x...x."]), order: 2 },
    "base-pierre-3": { ...drums("Pi'erre Bourne", "Trap", "estilo", 130, 0.15, ["x..x..x...x..x.. x..x..x...x..xx.", "........x....... ........x.......", "", "x.x.x.x.x.x.x.x. x.x.x.x.x.x.xxx.", "..x.......x..... ..x.......x....."]), order: 3 },
    "base-reggaeton": drums("Reggaetón general", "Reggaetón", "general", 95, 0, ["x...x...x...x... x...x...x...x...", "...x..x....x..x. ...x..x....x..x.", "", "x.o.x.o.x.o.x.o. x.o.x.o.x.o.x.o.", "", "", "................ ..............oo"]),
    "base-drill": drums("Drill general", "Drill", "general", 142, 0, ["x......x..x..... x..x......x..x..", "........x....... ............x...", "........o....... ............o...", "x..x..x..x..x.x. x..x..x..x..x.3.", "..............x. ................", "", "...o......o..... ...o......o....."]),
    "base-jersey": drums("Jersey general", "Jersey", "general", 138, 0, ["x...x...x..x..x. x...x...x..x..x.", "", "....x.......x... ....x.......x...", "..x...x...x...x. ..x...x...x...x.", "", "", "..........o..o.. ..........o..o.."]),
    "base-rnb": drums("R&B general", "R&B", "general", 85, 0.3, ["x.....x...x..... x..x..x...x.....", "....x.......x... ....x.......x...", "............o... ............o...", "x-o-x-o-x-o-x-o- x-o-x-o-x-o-x-2-", "..............x. ................"]),
    "base-afro": drums("Afrobeats general", "Afrobeats", "general", 104, 0.15, ["x.....x...x..... x.....x...x...x.", "...x..x......x.. ...x..x......x..", "", EIGHTHS + EIGHTHS, "", "", "x..x..x...x.x... x..x..x...x.x..."]),
    "base-boombap": drums("Boom bap general", "Boom bap", "general", 90, 0.4, ["x......x..x..... x..x...x..x.....", "....x.......x... ....x.......x..-", "", "x.x.x.x.x.x.x.x. x.x.x.x.x.x.x.x.", "..............x. ................"]),
    "base-house": drums("House general", "House", "general", 124, 0, ["x...x...x...x... x...x...x...x...", "", "....x.......x... ....x.......x...", "x.-.x.-.x.-.x.-. x.-.x.-.x.-.x.-.", "..x...x...x...x. ..x...x...x...x."]),
  };

  // ---- Little helpers ----
  const enc = encodeURIComponent;
  const clone = (v) => JSON.parse(JSON.stringify(v));
  const el = (tag, cls = "", text = null, onclick = null) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== null) e.textContent = text;
    if (tag === "button") e.type = "button";
    if (onclick) e.addEventListener("click", onclick);
    return e;
  };
  const newId = () => [...crypto.getRandomValues(new Uint8Array(10))].map((b) => b.toString(16).padStart(2, "0")).join("");
  const melody = (b) => Array.isArray(b.notes);
  const parts = (b) => [b, ...(b.layers ?? [])];
  const isHit = (part) => melody(part) && Number.isFinite(part.hit);
  // A beat with no drums in it: its place is a page of notes.
  const tune = (b) => parts(b).every((p) => melody(p) && !isHit(p));
  const kitRows = (b) => parts(b).flatMap((p) => p.rows ?? []);
  const partName = (b, i) => (i ? b.layers[i - 1].name : b.part || b.instrument || b.name);
  const color = (row, i = 0) => COLORS[row.builtin] ?? Object.values(COLORS)[i % 8];
  const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();
  const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  const strength = (v) => (v ? ((v - 1) % 3) + 1 : 0);
  const rolls = (v) => (v ? Math.floor((v - 1) / 3) + 1 : 0);
  // The built-in drum nearest to a sound's name.
  function guess(name) {
    const n = name.toLowerCase();
    const is = (r) => r.test(n);
    if (is(/open|\boh\b/)) return "Open Hat";
    if (is(/hat|\bhh\b|\bch\b/)) return "Closed Hat";
    if (is(/clap|palma/)) return "Clap";
    if (is(/snare|caja|rim|\bsd\b/)) return "Snare";
    if (is(/808|kick|bass|bombo|\bbd\b/)) return "Kick";
    if (is(/tom/)) return "Tom";
    if (is(/crash|cym|ride|plato/)) return "Crash";
    return "Perc";
  }
  const builtinOf = (row) => {
    const last = (row.builtin || "").split("/").pop();
    return DRUMS.includes(last) ? last : guess(`${last} ${row.name}`);
  };

  let asking = 0; // answers waited for, and buttons at work
  async function api(path, method = "GET", json) {
    asking++;
    try {
      const res = await fetch(`api/${path}`, {
        method,
        credentials: "same-origin",
        ...(json === undefined ? {} : { headers: { "content-type": "application/json" }, body: JSON.stringify(json) }),
      });
      const data = await res.json().catch(() => null);
      if (!res.ok) throw new Error(data?.error || `Error ${res.status}`);
      return data;
    } finally {
      asking--;
    }
  }

  // Everything this file shows is inside `.bt`, over the editor too, whose keyboard must not hear what is typed here.
  function shell(cls) {
    style();
    const root = el("div", `bt ${cls}`);
    for (const type of ["keydown", "keyup", "keypress", "input", "paste", "copy", "cut", "pointerdown", "touchstart", "mousedown", "wheel"]) root.addEventListener(type, (e) => e.stopPropagation());
    return root;
  }
  function toast(text, ms = 2800) {
    const t = shell("bt-toast");
    t.textContent = text;
    document.body.append(t);
    setTimeout(() => t.remove(), ms);
  }
  const failed = (err) => toast(/Load failed|Failed to fetch/.test(err.message) ? "Se cortó la conexión. Inténtalo otra vez." : err.message, 4000);
  function sheet(title, build) {
    const bg = shell("bt-bg");
    const box = el("div", "bt-sheet");
    if (title) box.append(el("h3", "", title));
    const close = () => bg.remove();
    bg.addEventListener("click", (e) => e.target === bg && close());
    bg.append(box);
    document.body.append(bg);
    build(box, close);
    return close;
  }
  function item(box, label, action, cls = "") {
    const b = el("button", `bt-item ${cls}`, label, action);
    box.append(b);
    return b;
  }
  function primary(box, label, action, cls = "") {
    const b = el("button", `bt-go ${cls}`, label);
    b.addEventListener("click", async () => {
      if (b.disabled) return;
      b.disabled = true;
      asking++;
      try {
        await action();
      } catch (err) {
        failed(err);
      }
      asking--;
      b.disabled = false;
    });
    box.append(b);
    return b;
  }
  function ask(title, value, ok, { hint = "", label = "Listo" } = {}) {
    sheet(title, (box, close) => {
      const input = el("input", "bt-field");
      input.value = value;
      input.placeholder = hint;
      input.maxLength = 60;
      box.append(input);
      const go = primary(box, label, async () => {
        if (!input.value.trim()) return input.focus();
        await ok(input.value.trim());
        close();
      });
      input.addEventListener("keydown", (e) => e.key === "Enter" && go.click());
      setTimeout(() => input.focus(), 50);
    });
  }
  // One of `options` ([value, label]) as a row of pills.
  function pills(options, value, onpick, cls = "") {
    const row = el("div", `bt-pills ${cls}`);
    for (const [v, label] of options) row.append(el("button", v === value ? "on" : "", label, () => onpick(v)));
    return row;
  }
  function slider(box, label, value, [min, max, step], show, onchange) {
    const line = el("label", "bt-slider");
    const says = el("b", "", show(value));
    const input = el("input");
    Object.assign(input, { type: "range", min, max, step, value });
    input.addEventListener("input", () => {
      says.textContent = show(+input.value);
      onchange(+input.value);
    });
    line.append(el("span", "", label), says, input);
    box.append(line);
  }
  const BULB = '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18h6M10 21.5h4M8.6 14.6A6 6 0 1 1 15.4 14.6c-.7.6-1 1.3-1 2H9.6c0-.7-.3-1.4-1-2z"/></svg>';

  // ---- What the rack shows: a line for each drum and one for each melody ----
  function linesOf(beat) {
    return parts(beat).flatMap((part, at) => {
      if (part.rows) return part.rows.map((row, i) => ({ part, at, row, name: row.name, color: color(row, i), tip: row }));
      const name = partName(beat, at);
      return [{ part, at, name, color: isHit(part) ? COLORS[guess(name)] : NOTE_COLOR, tip: part, melody: !isHit(part) }];
    });
  }
  // The step a note is on: one played a little early is on the next.
  const stepOf = (n) => Math.floor(n[0] + 0.12);
  function stepAt(line, s) {
    if (line.row) return line.row.steps[s] ?? 0;
    const on = line.part.notes.filter((n) => stepOf(n) === s);
    if (!on.length) return 0;
    const vel = Math.max(...on.map((n) => n[3]));
    return (vel < 0.58 ? 1 : vel < 0.86 ? 2 : 3) + 3 * (Math.min(4, on.length) - 1);
  }
  function putStep(line, s, v) {
    if (line.row) return void (line.row.steps[s] = v);
    const { part } = line;
    const was = part.notes.find((n) => stepOf(n) === s);
    part.notes = part.notes.filter((n) => stepOf(n) !== s);
    const n = rolls(v);
    for (let k = 0; k < n; k++) part.notes.push([s + k / n, 1 / n, was?.[2] ?? part.hit, VOLUME[strength(v)]]);
  }

  // ---- Sound: the same steps, swing and rolls the editor plays ----
  let ctx = null;
  let output = null;
  let media = null;
  const safariAudio = /AppleWebKit/.test(navigator.userAgent) && /Version\/[\d.]+.*Safari/.test(navigator.userAgent);
  const buffers = new Map(); // key → promise of an AudioBuffer
  const soundKey = (sound, builtin) => (sound ? sound.hash : `drums/${builtin.toLowerCase().replace(" ", "-")}.wav`);
  function buffer(sound, builtin) {
    const key = soundKey(sound, builtin);
    if (!buffers.has(key)) {
      const bytes = sound ? ycLib.getBlob(sound.hash) : fetch(key).then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error("No se pudo bajar el sonido"))));
      const ready = bytes.then((b) => {
        const data = b instanceof ArrayBuffer ? b : b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength);
        // Old Safari only answers through the callbacks.
        return new Promise((ok, no) => ctx.decodeAudioData(data, ok, () => no(new Error(`No se pudo leer ${sound?.name ?? builtin}`))));
      });
      buffers.set(key, ready);
      ready.catch(() => buffers.delete(key));
    }
    return buffers.get(key);
  }
  async function wake() {
    if (!ctx) {
      ctx = new (window.AudioContext || window.webkitAudioContext)();
      output = ctx.destination;
      if (safariAudio && ctx.createMediaStreamDestination && "srcObject" in HTMLMediaElement.prototype) {
        output = ctx.createMediaStreamDestination();
        media = new Audio();
        media.srcObject = output.stream;
      }
    }
    // Both calls must happen during the tap, before fetching or decoding samples.
    const resume = ctx.state === "running" ? Promise.resolve() : ctx.resume();
    const activeMedia = media;
    const start = activeMedia?.play().catch((err) => {
      if (err.name === "AbortError") throw err;
      // Some Safari configurations block inline streams. Keep the direct route available.
      if (media === activeMedia) {
        activeMedia.srcObject = null;
        media = null;
        output = ctx.destination;
      }
    });
    // iOS may never answer either of them after a call or another app's sound: what is running then is what counts.
    const soon = (promise, ms) => Promise.race([promise, new Promise((ok) => setTimeout(ok, ms))]);
    await soon(resume, 2500);
    if ((await soon(start?.then(() => "ok"), 1500)) !== "ok" && activeMedia && media === activeMedia) {
      activeMedia.srcObject = null;
      media = null;
      output = ctx.destination;
    }
    if (ctx.state !== "running") throw new Error("El audio sigue suspendido. Toca reproducir otra vez.");
  }
  function voiceEnded(v) {
    if (!player.live.delete(v)) return;
    if (!player.beat && !player.live.size) media?.pause();
  }
  const player = { beat: null, timer: 0, seq: 0, on: null, ready: new Map(), queue: [], live: new Set(), hat: [], long: new Map() };
  let engine;
  async function studioEngine() {
    if (globalThis.wasmBindings?.render_beat) return globalThis.wasmBindings;
    if (!globalThis.ycEngineFile) throw Error("Abre la biblioteca web actualizada para escuchar este rack.");
    return engine ??= (async () => {
      const path = globalThis.ycEngineFile;
      const mod = await import(path + ".js");
      const res = await fetch(path + "_bg.wasm.gz");
      if (!res.ok) throw Error("No se pudo cargar Studio");
      let bytes = await res.arrayBuffer();
      if (new Uint8Array(bytes)[0] === 31)
        bytes = await new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
      await mod.default({module_or_path: bytes});
      return mod;
    })().catch(e => { engine = null; throw e; });
  }
  const expression = notes => notes.map(n => [n[4] ?? 127, !!n[5]]);
  const renders = new WeakMap();
  // A plugin that does not run on the web plays the user's copy of it here, else a sound of ours; the rack kept in the
  // beat stays as it is. By its rack's hash: { files: [{ path, bytes }], says }.
  const stood = new Map();
  const words = (name) => name.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  // The same words, or one with its maker's name in front ("FabFilter Twin 2", "Twin 2").
  function samePlugin(a, b) {
    const [short, long] = [words(a), words(b)].sort((x, y) => x.length - y.length);
    return short.length > 0 && short.join(" ") === long.slice(-short.length).join(" ");
  }
  async function copyOf([plugin, ...names]) {
    if (!plugin) return null;
    const mine = (await api("plugins")).plugins.filter((p) => samePlugin(p.source, plugin));
    // A recording of a preset is nearer to it than its knobs (its file is a .flmpst, told by presetHash).
    mine.sort((a, b) => !!a.presetHash - !!b.presetHash);
    const exact = names.map((n) => mine.find((p) => words(p.name).join(" ") === words(n).join(" ")) ?? mine.find((p) => p.track && words(p.track).join(" ") === words(n).join(" "))).find(Boolean);
    const copy = exact ?? mine[0];
    if (!copy) return null;
    const { files } = await api(`plugins/${enc(copy.id)}/files`);
    const got = await Promise.all(files.map(async (f) => ({ path: f.path, bytes: new Uint8Array(await ycLib.getBlob(f.hash)) })));
    return { files: got, says: exact ? `Suena tu copia de ${plugin}` : `Suena otro preset de ${plugin}: ${copy.name}` };
  }
  async function instead(mod, json, rack, b) {
    const key = b.snapshot.hash;
    if (!stood.has(key)) {
      const names = mod.beat_plugin(rack);
      const ours = { files: [], says: `Suena uno parecido: falta ${names[0] || "el sonido original"}` };
      stood.set(key, copyOf(names).then((copy) => copy ?? ours, () => {
        stood.delete(key); // The connection: looked for again the next time.
        return ours;
      }).then((copy) => {
        toast(copy.says, 3500);
        if (stood.has(key)) stood.get(key).says = copy.says;
        return copy;
      }));
    }
    const { files } = await stood.get(key);
    // The layer's name says what sound to put when there is no copy.
    const named = JSON.stringify({ ...JSON.parse(json), name: b.part || b.name });
    // A copy that does not read, or has none of these keys, gives nothing.
    return mod.render_beat_with(named, rack, files.map((f) => f.path), files.map((f) => f.bytes)) ?? mod.render_beat_with(named, rack, [], []);
  }
  // The samples a saved rack plays, which it names by their path in the folder of who kept it: { path: hash }, and those
  // that are nowhere. A beat from before they were kept with it (`samples`) has them looked for in the user's songs.
  const rackFiles = new Map(); // by its rack's hash
  function samplesOf(part) {
    const key = part.snapshot.hash;
    if (part.samples) return Promise.resolve({ have: new Map(part.samples.map((s) => [s.path, s.hash])), lost: [] });
    if (!rackFiles.has(key)) {
      const looked = (async () => {
        const [mod, bytes] = await Promise.all([studioEngine(), ycLib.getBlob(key)]);
        const paths = mod.beat_files?.(bytes) ?? [];
        const { sounds } = paths.length ? await api("beats/found", "POST", { paths }) : { sounds: [] };
        const have = new Map(sounds.map((s) => [s.path, s.hash]));
        return { have, lost: paths.filter((p) => !have.has(p)) };
      })();
      rackFiles.set(key, looked);
      looked.catch(() => rackFiles.delete(key));
    }
    return rackFiles.get(key);
  }
  const standsFor = (part) => (part.snapshot && stood.get(part.snapshot.hash)?.says) || "";
  async function rackAudio(b) {
    const key = playbackKey(b);
    if (renders.get(b)?.key === key) return renders.get(b).audio;
    const json = JSON.stringify({mode:"new", snapshot:"rack-preview", tempo:b.bpm, bars:b.bars,
      notes:b.notes.map(n => n.slice(0,4)), expression:expression(b.notes)});
    const [mod, bytes, { have }] = await Promise.all([studioEngine(), ycLib.getBlob(b.snapshot.hash), samplesOf(b)]);
    const sounds = await ycLib.each([...have.values()], 4, (hash) => ycLib.getBlob(hash));
    let wav = sounds.length && mod.render_beat_sampled ? mod.render_beat_sampled(json, bytes, [...have.keys()], sounds) : mod.render_beat(json, bytes);
    if (!wav?.length) wav = await instead(mod, json, bytes, b);
    if (!wav?.length) throw Error("Este rack no se pudo tocar aquí. Se conserva al guardar.");
    const audio = await ctx.decodeAudioData(wav.slice().buffer);
    if (key === playbackKey(b)) renders.set(b, {key,audio});
    return audio;
  }
  // Whether there is anything to hear in it.
  const heard = new WeakMap();
  function sounds(audio) {
    if (!heard.has(audio)) {
      const sides = Array.from({ length: audio.numberOfChannels }, (_, i) => audio.getChannelData(i));
      heard.set(audio, sides.some((side) => { for (let i = 0; i < side.length; i += 7) if (Math.abs(side[i]) > 0.0005) return true; return false; }));
    }
    return heard.get(audio);
  }
  // What `part` plays with, by key. A track's audio that does not come, or is silent, is made again from its rack; and
  // when that fails too, its notes play a sound like it: a track of the beat is never silent without a word.
  async function gather(part) {
    const ready = new Map();
    if (part.preview || (part.snapshot && melody(part))) {
      if (melody(part) && !part.notes.length) return ready;
      let why;
      try {
        const audio = part.preview && (await buffer(part.preview, "Kick"));
        if (audio && (sounds(audio) || !part.snapshot)) return ready.set(part.preview.hash, audio);
      } catch (err) {
        why = err;
      }
      try {
        if (part.snapshot && melody(part)) {
          const audio = await rackAudio(part);
          if (sounds(audio)) return ready.set(part.preview?.hash ?? part, audio);
        }
      } catch (err) {
        why ??= err;
      }
      ready.poor = why ?? new Error("Ese sonido ya no está");
    }
    const alike = isHit(part) && !part.sound; // a drum whose own sound is not shown to this user
    const wanted = alike ? [[null, guess(part.name)]] : melody(part) ? (part.sound ? [[part.sound, "Kick"]] : []) : part.rows.filter((r) => r.steps.some(Boolean)).map((r) => [r.sound, builtinOf(r)]);
    await Promise.all(wanted.map(async ([s, b]) => {
      const key = soundKey(s, b);
      try {
        ready.set(key, await buffer(s, b));
      } catch (err) {
        if (!s) throw err;
        ready.poor = err;
        ready.set(key, await buffer(null, guess(`${s.name} ${b}`)));
      }
    }));
    return ready;
  }
  // The sounds of every track; those that could not be had are told of, once.
  async function gatherAll(beat) {
    const list = parts(beat);
    const got = await Promise.all(list.map(gather));
    const ready = new Map(got.flatMap((sounds) => [...sounds]));
    const poor = list.filter((_, i) => got[i].poor);
    if (poor.length) toast(`Suena uno parecido en ${poor.slice(0, 3).map((p) => p.part || p.name).join(", ")}${poor.length > 3 ? "…" : ""}: ${/Load failed|Failed to fetch/.test(got[list.indexOf(poor[0])].poor.message) ? "se cortó la conexión" : got[list.indexOf(poor[0])].poor.message}`, 4500);
    return ready;
  }
  function voice(buf, at, gain, rate = 1, stop = 0, from = 0) {
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.playbackRate.value = rate;
    const amp = ctx.createGain();
    amp.gain.value = gain;
    src.connect(amp).connect(output);
    src.start(at, from);
    if (stop) {
      amp.gain.setValueAtTime(gain, stop);
      amp.gain.linearRampToValueAtTime(0, stop + 0.03);
      src.stop(stop + 0.04);
    }
    const v = { src, amp };
    player.live.add(v);
    src.onended = () => voiceEnded(v);
    return v;
  }
  function tone(key, at, len, gain) {
    const osc = ctx.createOscillator();
    osc.type = "sawtooth";
    osc.frequency.value = 440 * 2 ** ((key - 69) / 12);
    const low = ctx.createBiquadFilter();
    low.type = "lowpass";
    low.frequency.value = 1800;
    const amp = ctx.createGain();
    amp.gain.setValueAtTime(0, at);
    amp.gain.linearRampToValueAtTime(gain * 0.25, at + 0.008);
    amp.gain.setValueAtTime(gain * 0.25, at + Math.max(0.01, len - 0.02));
    amp.gain.linearRampToValueAtTime(0, at + len + 0.04);
    osc.connect(low).connect(amp).connect(output);
    osc.start(at);
    osc.stop(at + len + 0.05);
    const v = { src: osc, amp };
    player.live.add(v);
    osc.onended = () => voiceEnded(v);
  }
  const loudness = (level) => Math.min(1.4, (level / LEVEL) ** 2) * 0.8;
  function hit(row, at, vel) {
    const kind = builtinOf(row);
    const buf = player.ready.get(soundKey(row.sound, kind));
    if (!buf) return;
    if (kind === "Closed Hat" || kind === "Open Hat") {
      // An open hat stops at the next hat.
      for (const v of player.hat) {
        v.amp.gain.cancelScheduledValues(at);
        v.amp.gain.setValueAtTime(v.amp.gain.value, at);
        v.amp.gain.linearRampToValueAtTime(0, at + 0.01);
      }
      player.hat = [];
    }
    const v = voice(buf, at, vel * loudness(row.level), 2 ** (row.tone / 12));
    if (kind === "Open Hat") player.hat.push(v);
  }
  // `on(step)` is told of each step as it sounds, and of -1 once it stops.
  async function play(beat, on) {
    stop();
    const seq = ++player.seq;
    player.beat = beat;
    player.on = on;
    try {
      const [, ready] = await Promise.all([wake(), gatherAll(beat)]);
      if (seq !== player.seq) return;
      player.ready = ready;
    } catch (err) {
      if (seq !== player.seq) return;
      stop();
      throw err;
    }
    const ready = player.ready;
    player.queue = [];
    let step = 0;
    let at = ctx.currentTime + 0.08;
    const fill = () => {
      const b = player.beat;
      const len = 60 / b.bpm / 4;
      let late0 = false; // steps were jumped over: a track's long audio goes on from where it would be
      if (at < ctx.currentTime - len) {
        late0 = true;
        const skipped = Math.ceil((ctx.currentTime - at) / len);
        at += skipped * len;
        step += skipped;
      }
      while (at < ctx.currentTime + 0.16) {
        const s = step % (b.bars * 16);
        for (const part of [b, ...(b.layers ?? [])]) {
        if (part.preview || (part.snapshot && melody(part))) {
          const audio = ready.get(part.preview?.hash ?? part);
          const loop = (part.preview && part.previewBars ? part.previewBars : b.bars) * 16;
          const first = s - (s % loop);
          const plays = first === 0 || part.notes?.some((n) => n[0] >= first && n[0] < first + loop);
          if (audio) {
            const old = player.long.get(part);
            if (late0 && old) { try { old.src.stop(); } catch {} }
            if (plays && (s === first || late0)) player.long.set(part, voice(audio, at, 1, 1, 0, ((s - first) * len) % audio.duration));
            continue;
          }
        }
        const late = s % 2 ? part.swing * 0.5 * len : 0;
        if (melody(part)) {
          for (const [from, long, key, vel] of part.notes) {
            if (Math.floor(from) !== s) continue;
            const t = at + (from - s) * len;
            const buf = part.sound && ready.get(soundKey(part.sound, "Kick"));
            const alike = isHit(part) && !buf && ready.get(soundKey(null, guess(part.name)));
            if (alike) voice(alike, t, vel * 0.8);
            else if (buf) voice(buf, t, vel * 0.8, 2 ** ((key - part.root) / 12), t + long * len);
            else tone(key, t, long * len, vel);
          }
        } else {
          for (const r of part.rows) {
            const v = r.steps[s];
            for (let k = 0; k < rolls(v); k++) hit(r, at + late + (k / rolls(v)) * len, VOLUME[strength(v)]);
          }
        }
        }
        player.queue.push([at, s]);
        at += len;
        step++;
        late0 = false;
      }
    };
    fill();
    player.timer = setInterval(fill, 30);
    const draw = () => {
      if (seq !== player.seq) return;
      let now = -1;
      while (player.queue.length && player.queue[0][0] <= ctx.currentTime) now = player.queue.shift()[1];
      if (now >= 0) player.on?.(now);
      requestAnimationFrame(draw);
    };
    draw();
  }
  function stop() {
    player.seq++;
    clearInterval(player.timer);
    for (const v of player.live) {
      try {
        v.src.stop();
      } catch {}
    }
    player.live.clear();
    player.long.clear();
    player.hat = [];
    const on = player.on;
    player.on = null;
    player.beat = null;
    media?.pause();
    on?.(-1);
  }
  // An edit of the beat being played: its new sounds come in when they are here.
  async function refresh(beat) {
    if (!player.beat) return;
    player.beat = beat;
    try {
      const ready = await gatherAll(beat);
      if (player.beat === beat) for (const [k, v] of ready) player.ready.set(k, v);
    } catch (err) {
      failed(err);
    }
  }
  let audition = 0;
  let lastVoice;
  async function taste(sound, builtin, rate = 1) {
    const id = ++audition;
    const seq = player.seq;
    try {
      const [, buf] = await Promise.all([wake(), buffer(sound, builtin)]);
      if (id !== audition || seq !== player.seq) return;
      if (lastVoice && player.live.has(lastVoice)) lastVoice.src.stop();
      lastVoice = voice(buf, ctx.currentTime + 0.01, 0.8, rate);
    } catch (err) {
      failed(err);
    }
  }
  document.addEventListener("visibilitychange", () => document.hidden && player.beat && stop());

  // ---- Previews ----
  function mini(beat, bars = 1) {
    const cells = Math.min(bars, beat.bars) * 16;
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("class", "bt-mini");
    const rect = (x, y, w, h, fill, opacity = 1) => {
      const r = document.createElementNS(ns, "rect");
      for (const [k, v] of Object.entries({ x, y, width: w, height: h, rx: 1.4, fill, opacity })) r.setAttribute(k, v);
      svg.append(r);
    };
    const strip = (notes, y, height, thick) => {
      const keys = notes.map((n) => n[2]);
      const [low, high] = [Math.min(...keys), Math.max(...keys)];
      for (const [at, len, key] of notes) if (at < cells) rect(at * 10, y + ((high - key) / Math.max(1, high - low)) * (height - thick), Math.max(4, Math.min(len, cells - at) * 10 - 2), thick, NOTE_COLOR);
    };
    if (melody(beat) && !isHit(beat) && !beat.layers?.length) {
      svg.setAttribute("viewBox", `0 0 ${cells * 10} 44`);
      rect(0, 0, cells * 10, 44, "#23272f");
      strip(beat.notes, 4, 36, 5);
      return svg;
    }
    // The lines that play most of the beat, at most 4: the drums, and a melody under them.
    const plays = Array.from({ length: cells }, (_, s) => s);
    const lines = linesOf(beat).filter((l) => (l.melody ? l.part.notes.some((n) => n[0] < cells) : plays.some((s) => stepAt(l, s))));
    const rank = (l) => (DRUMS.indexOf(l.row ? builtinOf(l.row) : guess(l.name)) + 9) % 9;
    const tunes = lines.filter((l) => l.melody);
    let drums = lines.filter((l) => !l.melody);
    const room = Math.max(4 - tunes.length, drums.length ? 3 : 0);
    if (drums.length > room) drums = [...drums].sort((a, b) => rank(a) - rank(b)).slice(0, room);
    const rows = [...drums, ...tunes].slice(0, 4);
    while (rows.length < 4) rows.push(null);
    svg.setAttribute("viewBox", `0 0 ${cells * 10 - 2} 50`);
    rows.forEach((l, y) => {
      if (l?.melody) {
        rect(0, y * 13, cells * 10 - 2, 10, "#23272f");
        return strip(l.part.notes, y * 13 + 1, 8, 2.6);
      }
      for (let s = 0; s < cells; s++) {
        const v = l ? stepAt(l, s) : 0;
        rect(s * 10, y * 13, 8, 10, v ? l.color : s % 8 < 4 ? "#2b2f37" : "#3a404a", v ? 0.4 + 0.2 * strength(v) : 1);
      }
    });
    return svg;
  }
  const kitName = (beat) => {
    if (beat.snapshot || beat.preview) return beat.instrument || "Audio de Studio";
    const sounds = melody(beat) ? [beat.sound] : kitRows(beat).map((r) => r.sound);
    if (sounds.some(Boolean)) return "Kit exacto";
    return beat.kept || beat.rows?.some((r) => r.kept) ? "Kit parecido" : "Kit YC";
  };
  const TYPES = { general: "Empieza aquí", replica: "Réplica", estilo: "Estilo" };

  // ---- The library as this page uses it ----
  // A place is one page someone has: the user's own, one shared with them, or their copies.
  let user = "";
  let learn = false;
  let stars = new Set(); // the user's favourites: `beat:owner/page/id` and `sound:hash`
  function flipStar(key) {
    const on = !stars.has(key);
    if (on) stars.add(key);
    else stars.delete(key);
    api("beats/stars", "PUT", { keys: [key], on }).catch((err) => {
      if (on) stars.delete(key);
      else stars.add(key);
      failed(err);
      if (host) render();
    });
  }
  // Those marked while they were kept in this browser alone go to the account.
  async function moveStars() {
    const old = new Map();
    for (const k of Object.keys(localStorage)) {
      const beat = /^yc\.star\.([^.]+)\.([^.]+)\.(.+)$/.exec(k);
      const sound = /^yc\.sound\.([^.]+)\.([0-9a-f]{64})$/.exec(k);
      if (beat) old.set(k, `beat:${beat[1]}/${beat[2]}/${beat[3]}`);
      else if (sound?.[1] === user) old.set(k, `sound:${sound[2]}`);
    }
    if (!old.size) return;
    const keys = [...old.values()];
    for (const key of keys) stars.add(key);
    for (let i = 0; i < keys.length; i += 100) await api("beats/stars", "PUT", { keys: keys.slice(i, i + 100), on: true });
    for (const k of old.keys()) localStorage.removeItem(k);
  }
  let places = [];
  const S = { place: null, genre: null, bpm: 0, stars: false, query: null, edit: false, rack: null };
  async function fetchPlaces() {
    const data = await api("beats");
    user = data.user;
    learn = data.learn;
    stars = new Set(data.stars);
    places = [];
    for (const lib of data.libraries) {
      const pages = lib.pages.some((p) => p.id === "beats") || (!lib.own && lib.page !== "beats") ? lib.pages : [ROOT, ...lib.pages];
      for (const page of [...pages].sort((a, b) => (b.id === "beats") - (a.id === "beats"))) {
        const rows = lib.beats.filter((b) => b.page === page.id);
        if (page.id === "beats") {
          for (const [id, beat] of Object.entries(BASE)) {
            const row = rows.find((r) => r.id === id);
            if (!row) rows.push({ id, page: "beats", data: beat, base: true });
            else row.data ??= beat;
          }
        }
        places.push({
          key: `${lib.own ? "" : lib.owner}/${page.id}`,
          owner: lib.owner,
          own: lib.own,
          can: lib.can,
          page,
          beats: rows.filter((r) => r.data || r.draft),
          shares: (lib.shares ?? []).filter((s) => s.page === page.id),
        });
      }
    }
    if (data.copies.length) places.push({ key: "copies", copies: true, own: true, can: 0, owner: user, page: { id: "copies", name: "Mis copias", genres: [] }, shares: [], beats: data.copies.map(({ id, ...beat }) => ({ id, page: "copies", data: beat })) });
    const rank = (p) => (p.copies ? 2 : p.own ? 0 : 1);
    places.sort((a, b) => rank(a) - rank(b));
    // A guest who has nothing of their own yet starts on what was shared with them.
    const empty = !data.libraries[0].beats.length && !data.libraries[0].pages.length;
    const last = localStorage.ycBeatPlace;
    moveStars().catch(() => {}); // tried again the next time
    S.place = places.find((p) => p.key === (S.place?.key ?? last)) ?? (empty ? places.find((p) => !p.own) : undefined) ?? places[0];
  }
  const placeName = (p) => (p.own ? p.page.name : `@${p.owner} · ${p.page.name}`);
  // What a row shows: its owner, editing or before publishing it, their draft.
  const shown = (row, editing = S.edit) => (editing && row.draft) || row.data || row.draft;
  const visible = (place) => place.beats.filter((r) => !r.removed);
  function genresOf(place) {
    const list = [...(place.page.genres ?? [])];
    for (const r of visible(place)) {
      const g = shown(r).genre;
      if (g && !list.some((x) => same(x, g))) list.push(g);
    }
    return place.copies ? [] : list;
  }
  // The rows of a genre, those of one name together: [[row, …], …], the general one first, then by tempo.
  function groupsOf(place, genre) {
    const groups = new Map();
    for (const r of visible(place)) {
      const b = shown(r);
      if (genre && !same(b.genre, genre)) continue;
      const key = place.copies ? r.id : `${b.genre}/${b.name}`.toLowerCase();
      groups.set(key, [...(groups.get(key) ?? []), r]);
    }
    const list = [...groups.values()];
    for (const g of list) g.sort((a, b) => shown(a).order - shown(b).order);
    const rank = (g) => (shown(g[0]).type === "general" ? 0 : 1);
    return list.sort((a, b) => rank(a) - rank(b) || shown(a[0]).bpm - shown(b[0]).bpm || shown(a[0]).name.localeCompare(shown(b[0]).name, "es"));
  }
  const tens = (bpm) => Math.floor(bpm / 10) * 10;
  // Where two beats of a group differ, by row name.
  function changes(base, beat) {
    if (!beat.rows || !base.rows) return [];
    return beat.rows
      .filter((r) => {
        const was = base.rows.find((x) => same(x.name, r.name));
        return !was || was.steps.join() !== r.steps.join() || was.sound?.hash !== r.sound?.hash || was.tone !== r.tone;
      })
      .map((r) => r.name);
  }
  const may = (place, what) => (place.copies ? false : place.own || Boolean(place.can & { add: 1, change: 2, remove: 4 }[what]));
  const ownerOf = (place) => (place.own ? {} : { owner: place.owner });

  // ---- The tab ----
  let host = null;
  const wide = matchMedia("(min-width: 1000px)");
  async function mount(root) {
    style();
    if (!host) {
      host = root;
      host.classList.add("bt", "bt-page");
      host.replaceChildren(el("p", "bt-dim bt-pad", "Cargando…"));
      wide.addEventListener("change", render);
      addEventListener("beforeunload", (e) => S.rack?.dirty && e.preventDefault());
    }
    await reload();
  }
  async function reload() {
    try {
      await fetchPlaces();
    } catch (err) {
      if (!places.length) host?.replaceChildren(el("p", "bt-dim bt-pad", err.message));
      return failed(err);
    }
    render();
  }
  function go(place, genre = null) {
    stop();
    S.place = place;
    S.genre = genre;
    S.bpm = 0;
    localStorage.ycBeatPlace = place.key;
    if (wide.matches && !genre) S.genre = genresOf(place)[0] ?? null;
    render();
    if (!wide.matches) scrollTo(0, 0);
  }
  function leave() {
    if (S.rack?.dirty) return false;
    closeRack();
    S.genre = null;
    document.body.classList.remove("bt-deep");
    return true;
  }

  function render() {
    if (!host || host.classList.contains("hidden")) return;
    const { place } = S;
    if (wide.matches && !S.genre) S.genre = genresOf(place)[0] ?? null;
    document.body.classList.toggle("bt-deep", !wide.matches && Boolean(S.genre));
    host.classList.toggle("bt-wide", wide.matches);
    const side = el("div", "bt-side");
    const mid = el("div", "bt-mid");
    if (wide.matches) {
      side.append(el("h5", "", "PÁGINAS"));
      for (const p of places) {
        side.append(el("button", p === place && !S.genre ? "on" : p === place ? "at" : "", placeName(p), () => go(p)));
        if (p === place) for (const g of genresOf(p)) side.append(el("button", `sub ${S.genre === g ? "on" : ""}`, g, () => go(p, g)));
      }
      side.append(el("button", "new", "+ Nueva página", newPage));
    } else if (!S.genre && places.length > 1) {
      const row = el("div", "bt-pills bt-places");
      for (const p of places) row.append(el("button", p === place ? "on" : "", placeName(p), () => go(p)));
      mid.append(row);
    }
    if (S.genre || S.query !== null || !genresOf(place).length) cards(mid);
    else genres(mid);
    const kept = host.querySelector(".bt-mid")?.scrollTop;
    const right = el("div", "bt-right");
    host.replaceChildren(...(wide.matches ? [side, mid, right] : [mid]));
    if (wide.matches && kept) mid.scrollTop = kept;
    if (S.rack) drawRack();
    else if (wide.matches) right.append(el("p", "bt-dim bt-pad", "Escoge un beat para verlo aquí."));
  }

  const ICON = {
    look: '<circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/>',
    dots: '<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="2.6"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    back: '<path d="M15 5l-7 7 7 7"/>',
  };
  function icon(name, label, fn) {
    const b = el("button", "bt-ic", null, fn);
    b.innerHTML = `<svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICON[name]}</svg>`;
    b.setAttribute("aria-label", label);
    return b;
  }
  // Who sees it, where that is more than oneself: a page of one's own needs no words.
  function shareLine(box) {
    const { place } = S;
    if (!place.own) return box.append(el("p", "bt-dim bt-who", `Página de @${place.owner}. ${canSay(place.can)}`));
    const who = (waiting) => place.shares.filter((s) => Boolean(s.waiting) === waiting).map((s) => `@${s.username}`).join(", ");
    const lines = [who(false) && `Compartida con ${who(false)}`, who(true) && `Esperando que acepte ${who(true)}`].filter(Boolean);
    if (lines.length) box.append(el("p", "bt-dim bt-who", lines.join(". ")));
  }
  // The search, opened and closed by its button: it looks through the whole page, or the genre that is open.
  function look() {
    S.query = S.query === null ? "" : null;
    S.stars = false;
    render();
    host.querySelector(".bt-search")?.focus();
  }
  // On the phone's first screen the page's own heading has the buttons.
  function heading(box) {
    const { place, genre } = S;
    const first = !wide.matches && !genre;
    if (!first) {
      const head = el("div", "bt-head");
      if (!wide.matches) head.append(icon("back", "Volver", () => { S.query = null; go(place); }));
      head.append(el("h2", "", genre ?? place.page.name));
      if (may(place, "change") && genre) head.append(editorButton());
      head.append(icon("look", "Buscar", look));
      if (may(place, "add")) head.append(icon("plus", "Agregar", addSheet));
      if (wide.matches) head.append(icon("dots", "Opciones de la página", pageMenu));
      box.append(head);
    }
    shareLine(box);
  }
  function addButton(box) {
    if (!may(S.place, "add")) return;
    const b = el("button", "bt-new", null, addSheet);
    b.append(icon("plus", "").firstChild, S.place.page.kind === "notes" ? "Agregar notas" : "Beat nuevo");
    box.append(b);
  }
  const canSay = (can) => {
    const list = [[1, "agregar"], [2, "cambiar"], [4, "quitar"]].filter(([bit]) => can & bit).map(([, s]) => s);
    return list.length ? `Puede ver, ${list.join(" y ").replace(/ y (?=.* y )/, ", ")}` : "Puede ver, tocar e importar";
  };

  function genres(box) {
    const { place } = S;
    heading(box);
    const grid = el("div", "bt-grid");
    for (const g of genresOf(place)) {
      const groups = groupsOf(place, g);
      const card = el("button", "bt-card", null, () => go(place, g));
      const bpms = groups.flat().map((r) => shown(r).bpm);
      const range = !bpms.length ? "Vacío" : Math.min(...bpms) === Math.max(...bpms) ? `${bpms[0]} BPM` : `${Math.min(...bpms)} a ${Math.max(...bpms)} BPM`;
      card.append(mini(groups.length ? shown(groups[0][0]) : { bars: 2, rows: [] }), el("b", "big", g), el("small", "", range));
      grid.append(card);
    }
    box.append(grid);
    addButton(box);
  }

  const starKey = (id) => `beat:${S.place.owner}/${S.place.page.id}/${id}`;
  function cards(box) {
    const { place, genre } = S;
    const groups = groupsOf(place, genre);
    heading(box);
    if (S.query !== null) {
      const search = el("input", "bt-field bt-search");
      search.type = "search";
      search.placeholder = "Buscar por nombre, género o BPM";
      search.value = S.query;
      search.oninput = () => {
        S.query = search.value;
        render();
        const field = host.querySelector(".bt-search");
        field?.focus();
        field?.setSelectionRange(S.query.length, S.query.length);
      };
      box.append(search);
    }
    const bpms = [...new Set(groups.flat().map((r) => tens(shown(r).bpm)))].sort((a, b) => a - b);
    const liked = groups.flat().some((r) => stars.has(starKey(r.id)));
    if (!liked) S.stars = false;
    if (bpms.length > 1 || liked) {
      const chips = [[0, "Todos"], ...(liked ? [["stars", "★ Favoritos"]] : []), ...(bpms.length > 1 ? bpms.map((b) => [b, String(b)]) : [])];
      box.append(pills(chips, S.stars ? "stars" : S.bpm, (b) => {
        S.stars = b === "stars";
        S.bpm = S.stars ? 0 : b;
        render();
      }));
    }
    const seen = groups.map(g=>g.filter(r=>{
      const b = shown(r);
      return (!S.stars || stars.has(starKey(r.id))) && [b.name,b.genre,b.bpm,b.label].join(" ").toLowerCase().includes((S.query||"").toLowerCase().trim());
    })).filter(g=>g.length).filter((g) => !S.bpm || g.some((r) => tens(shown(r).bpm) === S.bpm));
    if (!seen.length) box.append(el("p", "bt-dim bt-pad", S.query || S.stars ? "No hay beats así." : "Aquí no hay nada todavía."));
    for (const g of seen) box.append(row(g));
    if (!wide.matches) addButton(box);
  }

  function editorButton() {
    return el("button", `bt-editor ${S.edit ? "on" : ""}`, "Editor", () => {
      const flip = () => {
        S.edit = !S.edit;
        if (S.rack) openRack(S.rack.group, S.rack.index);
        else render();
      };
      if (S.rack?.dirty) guard(flip);
      else flip();
    });
  }

  function row(group) {
    const b = shown(group[0]);
    const box = el("div", `bt-beat ${S.rack?.group.some((r) => r.id === group[0].id) ? "on" : ""}`);
    box.addEventListener("click", () => openRack(group, 0));
    const text = el("div", "bt-says");
    const more = group.length > 1 ? `${group.length} variaciones` : b.type === "general" || b.type === "replica" ? TYPES[b.type] : "";
    const says = [!S.genre && b.genre, `${b.bpm} BPM`, more, group.some((r) => r.draft) && "Borrador"].filter(Boolean);
    text.append(el("b", "", `${stars.has(starKey(group[0].id)) ? "★ " : ""}${b.name}`), el("small", "", says.join(" · ")));
    const dots = icon("dots", `Opciones de ${b.name}`, (e) => { e.stopPropagation(); beatMenu(S.place, group); });
    dots.classList.add("bt-dots");
    box.append(playButton(() => b), text, mini(b), dots);
    return box;
  }
  // Plays without opening it.
  function playButton(beat) {
    const b = el("button", "bt-play");
    b.setAttribute("aria-label", "Tocar");
    b.addEventListener("click", async (e) => {
      e.stopPropagation();
      if (b.classList.contains("on")) return stop();
      const started = play(beat(), (step) => step < 0 && b.classList.remove("on"));
      b.classList.add("on");
      await started.catch(failed);
    });
    return b;
  }

  // ---- Pages ----
  function newPage() {
    let kind = "notes";
    sheet("Nueva página", (box, close) => {
      const input = el("input", "bt-field");
      input.placeholder = "Nombre, por ejemplo Melodías";
      input.maxLength = 40;
      const quick = el("div", "bt-pills");
      for (const [name, k] of [["Mis drums", "steps"], ["Melodías", "notes"], ["808", "notes"]])
        quick.append(el("button", "", name, () => {
          input.value = name;
          kind = k;
          draw();
        }));
      const what = el("div");
      const draw = () => what.replaceChildren(el("p", "bt-label", "¿Qué lleva?"), pills([["steps", "Drums por pasos"], ["notes", "Notas"]], kind, (k) => { kind = k; draw(); }));
      draw();
      box.append(input, quick, what);
      primary(box, "Crear página", async () => {
        if (!input.value.trim()) return input.focus();
        const id = newId();
        await api(`beats/pages/${id}`, "PUT", { name: input.value.trim(), kind, genres: [] });
        close();
        S.place = { key: `/${id}` };
        S.genre = null;
        closeRack();
        localStorage.ycBeatPlace = S.place.key;
        await reload();
      });
    });
  }
  const savePage = (page, change) => {
    const { id, ...data } = { ...page, ...change };
    return api(`beats/pages/${id}`, "PUT", data);
  };
  function newGenre() {
    ask("Nuevo género", "", async (name) => {
      const list = genresOf(S.place);
      if (list.some((g) => same(g, name))) throw new Error("Ese género ya está");
      await savePage(S.place.page, { genres: [...list, name] });
      S.genre = name;
      await reload();
    }, { hint: "Por ejemplo Plugg" });
  }
  function pageMenu() {
    const { place } = S;
    sheet(placeName(place), (box, close) => {
      const act = (label, fn, cls) => item(box, label, () => { close(); fn(); }, cls);
      if (place.own && !place.copies) {
        act("Compartir esta página", () => shareSheet(place));
        act("Género nuevo", newGenre);
        act("Página nueva", newPage);
        act("Cambiar el nombre", () => ask("Nombre de la página", place.page.name, async (name) => { await savePage(place.page, { name, genres: genresOf(place) }); await reload(); }));
        if (place.page.id !== "beats")
          act("Borrar página", () => sheet(`¿Borrar «${place.page.name}» y sus beats?`, (sh, done) => {
            sh.append(el("p", "bt-dim", "Lo puedes recuperar por 30 días en la Papelera."));
            primary(sh, "Borrar", async () => {
              await api(`beats/pages/${place.page.id}`, "DELETE");
              done();
              S.place = null;
              S.genre = null;
              delete localStorage.ycBeatPlace;
              await reload();
            });
            item(sh, "Cancelar", done);
          }), "danger");
      } else if (!place.copies)
        act("Dejar de ver esta página", async () => {
          try {
            await api("beats/shares", "DELETE", { page: place.page.id, owner: place.owner });
            S.place = null;
            S.genre = null;
            closeRack();
            await reload();
          } catch (err) {
            failed(err);
          }
        }, "danger");
      act(learn ? "Enseñar al asistente: sí" : "Enseñar al asistente: no", learnSheet);
      act("Cerrar", () => {});
    });
  }
  function learnSheet() {
    sheet("Enseñar al asistente", (box, close) => {
      box.append(el("p", "bt-dim", "Guarda los pasos, notas, BPM y consejos de los beats que haces y usas, para entrenar un asistente más adelante. Nunca guarda audio ni voces. Si lo apagas, se borra lo tuyo."));
      primary(box, learn ? "Apagar y borrar lo mío" : "Activar", async () => {
        await api("beats/learn", "PUT", { on: !learn });
        learn = !learn;
        close();
        toast(learn ? "Activado ✓" : "Apagado y borrado ✓");
      });
    });
  }
  function shareSheet(place) {
    // On a page of one's own the guest hears its sounds; on the main one they stay the owner's until said otherwise.
    let can = place.page.id === "beats" ? 0 : 8;
    sheet(`Compartir ${place.page.name}`, (box, close) => {
      const list = el("div");
      const input = el("input", "bt-field");
      input.placeholder = "Usuario, por ejemplo lilsanfo";
      input.autocapitalize = "none";
      input.autocomplete = "off";
      const toggles = el("div");
      const draw = () => {
        list.replaceChildren();
        for (const s of place.shares) {
          const row = el("div", "bt-line");
          const text = el("div");
          text.append(el("b", "", `@${s.username}`), el("small", "", s.waiting ? "Falta que acepte" : canSay(s.can)));
          row.append(
            text,
            el("button", "", "Cambiar", () => { input.value = s.username; can = s.can; draw(); }),
            el("button", "danger", "Quitar", async () => {
              try {
                await api("beats/shares", "DELETE", { page: place.page.id, username: s.username });
                place.shares = place.shares.filter((x) => x !== s);
                draw();
                render();
              } catch (err) {
                failed(err);
              }
            }),
          );
          list.append(row);
        }
        toggles.replaceChildren(el("p", "bt-label", "Además de ver y tocar, puede:"));
        for (const [bit, label] of [[1, "Agregar beats"], [2, "Cambiar los que hay"], [4, "Quitar beats"], [8, "Oír y usar los sonidos exactos"]]) {
          const line = el("button", "bt-switch", label, () => { can ^= bit; draw(); });
          line.append(el("i", can & bit ? "on" : ""));
          toggles.append(line);
        }
        toggles.append(el("p", "bt-dim", "Si quita algo, queda 30 días en tu Papelera."));
      };
      draw();
      box.append(list, input, toggles);
      primary(box, "Compartir", async () => {
        const username = input.value.trim().replace(/^@/, "");
        if (!username) return input.focus();
        if (can & 8) await complete(place, place.beats.filter((r) => !r.base));
        const { waiting } = await api("beats/shares", "POST", { page: place.page.id, username, can });
        close();
        toast(waiting ? `Le llegó a @${username} en Solicitudes ✓` : "Permisos guardados ✓");
        await reload();
      });
    });
  }

  // ---- "+": everything the user has, to put on this page ----
  function addSheet() {
    const { place, genre } = S;
    const kind = place.page.kind;
    const all = [];
    for (const p of places.filter((p) => p.own))
      for (const r of p.beats) {
        const b = r.data ?? r.draft;
        if (r.base && !r.removed) continue; // comes with the page
        if (tune(b) !== (kind === "notes") || (p === place && !r.removed)) continue;
        all.push({ from: p, row: r, beat: b });
      }
    sheet(kind === "notes" ? "Agregar notas" : "Agregar drums", (box, close) => {
      item(box, kind === "notes" ? "＋  Notas nuevas desde cero" : "＋  Beat nuevo desde cero", () => {
        close();
        blank();
      }, "strong");
      const find = el("input", "bt-field");
      find.placeholder = "Buscar en todo lo que tienes";
      const list = el("div", "bt-list");
      const draw = () => {
        const q = find.value.trim().toLowerCase();
        list.replaceChildren();
        for (const it of all.filter((x) => `${x.beat.name} ${x.beat.genre} ${x.from.page.name}`.toLowerCase().includes(q)).slice(0, 100)) {
          const line = el("div", "bt-pick");
          const text = el("div");
          text.append(el("b", "", it.beat.name), el("small", "", [it.from.page.name, it.beat.genre, `${it.beat.bpm} BPM`].filter(Boolean).join(" · ")));
          const put = el("button", "bt-pink", "Agregar", async () => {
            put.disabled = true;
            try {
              const target = { ...ownerOf(place), page: place.page.id };
              // One taken off this page goes back as it was; one from elsewhere comes as another of its own.
              if (it.from === place) await api(`beats/${it.row.id}/restore`, "POST", target);
              else await api(`beats/${newId()}`, "PUT", { ...target, beat: { ...it.beat, genre: genre ?? it.beat.genre, order: Date.now() } });
              put.textContent = "Listo ✓";
              toast(`${it.beat.name} ya está en ${place.page.name} ✓`);
              await reload();
            } catch (err) {
              put.disabled = false;
              failed(err);
            }
          });
          line.append(playButton(() => it.beat), text, put);
          list.append(line);
        }
        if (!list.children.length) list.append(el("p", "bt-dim", all.length ? "Nada con ese nombre." : "Aquí salen todos los que guardes: de tus canciones, tus copias y tus otras páginas."));
      };
      find.addEventListener("input", draw);
      draw();
      box.append(find, list);
    });
  }
  // Beats of one name are shown as versions of one, so a new one needs a name of its own.
  function freeName(place, name, more = (n) => `${name} ${n}`) {
    const taken = (x) => place?.beats.some((r) => [r.data, r.draft].some((b) => b && same(b.name, x)));
    if (!taken(name)) return name;
    let n = 2;
    while (taken(more(n))) n++;
    return more(n);
  }
  // Another of each of `list` ([row, beat as it is shown, whether that is a draft]) on the same page, or in the
  // user's copies when they may not add there.
  // What is done to a beat, or to the several under one name, without opening it.
  function beatMenu(place, group) {
    const b = shown(group[0]);
    sheet(b.name, (box, close) => {
      const act = (label, fn, cls) => item(box, label, async () => { close(); try { await fn(); } catch (err) { failed(err); } }, cls);
      act("Poner en una canción", () => putSheet(clone(b), group[0]));
      const key = starKey(group[0].id);
      act(stars.has(key) ? "Quitar de favoritos" : "Agregar a favoritos", () => { flipStar(key); render(); });
      if (place.copies || may(place, "change")) act("Cambiar el nombre", () => renameSheet(place, group));
      act("Duplicar", () => duplicate(place, group.map((r) => [r, shown(r), shown(r) === r.draft])));
      if (place.own && sharable(group).length) act("Compartir", () => giveSheet(place, group)).append(el("small", "", "Tu amigo recibe también los sonidos"));
      if (place.copies || may(place, "remove")) act("Borrar", () => deleteSheet(place, group), "danger").append(el("small", "", keptWords(place, group)));
      item(box, "Cancelar", close);
    });
  }
  function renameSheet(place, group) {
    ask("Cambiar el nombre", shown(group[0]).name, async (name) => {
      const to = { ...ownerOf(place), page: place.page.id };
      for (const r of group) {
        if (r.base) await api(`beats/${r.id}`, "PUT", { ...to, beat: { ...shown(r), name } });
        else await api(`beats/${r.id}/name`, "PUT", { ...to, name });
      }
      if (S.rack && group.some((r) => r.id === S.rack.row.id)) S.rack.beat.name = name;
      await reload();
    });
  }
  // One that comes with the page is brought back with the +; a guest's removal goes to the owner's bin.
  const keptWords = (place, group) => (group.every((r) => r.base) ? "Lo vuelves a poner con el +" : place.own ? "Lo puedes recuperar por 30 días" : `@${place.owner} lo puede recuperar por 30 días`);
  function deleteSheet(place, group) {
    sheet(`¿Borrar «${shown(group[0]).name}»${group.length > 1 ? ` y sus ${group.length} beats` : ""}?`, (box, close) => {
      box.append(el("p", "bt-dim", `${keptWords(place, group)}.`));
      primary(box, "Borrar", async () => {
        for (const r of group) {
          if (place.copies) await api(`beats/copies/${r.id}`, "DELETE");
          else await api(`beats/${r.id}/remove`, "POST", { ...ownerOf(place), page: place.page.id });
        }
        close();
        if (S.rack && group.some((r) => r.id === S.rack.row.id)) closeRack();
        await reload();
      });
      item(box, "Cancelar", close);
    });
  }
  // Those that come with the page everyone has.
  const sharable = (group) => group.filter((r) => !r.base && r.data);
  function giveSheet(place, group) {
    ask(`Compartir «${shown(group[0]).name}»`, "", async (typed) => {
      const username = typed.replace(/^@/, "");
      await complete(place, sharable(group));
      for (const r of sharable(group)) await api(`beats/${r.id}/share`, "POST", { page: place.page.id, username });
      toast(`Le llegó a @${username} en Solicitudes ✓`, 4000);
    }, { hint: "Usuario, por ejemplo lilsanfo", label: "Compartir" });
  }
  // Racks kept before their samples were get them from the user's songs, so that they sound wherever they go; and each says
  // which plugin and preset it plays, for the friend to get that one too (`givePlugins` in the API).
  async function complete(place, rows) {
    for (const r of rows) {
      const racks = parts(r.data ?? {}).filter((p) => p.snapshot);
      const old = racks.filter((p) => !p.samples);
      const unnamed = racks.filter((p) => !p.plugin);
      if (!(old.length || unnamed.length) || r.draft) continue;
      try {
        let found = 0;
        for (const p of unnamed) {
          const [mod, bytes] = await Promise.all([studioEngine(), ycLib.getBlob(p.snapshot.hash)]);
          const names = mod.beat_plugin(bytes);
          if (names.length) { p.plugin = names; found++; }
        }
        for (const p of old) {
          const { have, lost } = await samplesOf(p);
          if (!lost.length) p.samples = [...have].map(([path, hash]) => ({ path, hash }));
          found += have.size;
        }
        if (!found) continue;
        if (place.copies) await api(`beats/copies/${r.id}`, "PUT", { beat: r.data });
        else await api(`beats/${r.id}`, "PUT", { page: place.page.id, beat: r.data });
      } catch (err) {
        console.error(err); // it still goes, with its audio
      }
    }
  }
  async function duplicate(place, list) {
    place = places.find((p) => p.key === place.key) ?? place; // an open rack holds the page as it was then
    const base = list[0][1].name.replace(/ \(copia( \d+)?\)$/, "").slice(0, 48);
    const here = place.copies || may(place, "add");
    const name = freeName(here ? place : places.find((p) => p.copies), `${base} (copia)`, (n) => `${base} (copia ${n})`);
    let order = Date.now();
    for (const [row, was, draft] of list) {
      const beat = { ...clone(was), name, order: order++, type: was.type === "general" ? "estilo" : was.type };
      if (place.copies || !here) await api(`beats/copies/${newId()}`, "PUT", { source: row.id, beat });
      else await api(`beats/${newId()}`, "PUT", { ...ownerOf(place), page: place.page.id, from: row.id, beat, ...(draft && place.own ? { draft: true } : {}) });
    }
    toast(here ? `Duplicado: ${name} ✓` : `Duplicado en Mis copias: ${name} ✓`, 4000);
    await reload();
  }
  function blank() {
    const { place, genre } = S;
    const notes = place.page.kind === "notes";
    const beat = notes
      ? { name: freeName(place, "Melodía nueva"), genre: genre ?? "", type: "estilo", bpm: 140, swing: 0, bars: 2, open: false, order: Date.now(), label: "", notes: [], sound: null, root: 60, tip: null }
      : { name: freeName(place, "Beat nuevo"), genre: genre ?? "", type: "estilo", bpm: 140, swing: 0, bars: 2, open: false, order: Date.now(), label: "", rows: [] };
    S.edit = true;
    openRack([{ id: newId(), page: place.page.id, data: null, draft: beat, fresh: true }], 0);
    S.rack.dirty = true;
  }

  // ---- The big rack ----
  function openRack(group, index) {
    const place = S.place;
    const row = group[index];
    const allowed = place.own || may(place, "change") || row.fresh;
    const edit = S.edit && allowed && !place.copies;
    stop();
    S.rack = { place, group, index, row, edit, beat: clone(shown(row, edit)), bar: 0, dirty: false, tip: -1, open: null };
    mark(S.rack);
    if (wide.matches) render();
    else drawRack();
  }
  function closeRack() {
    stop();
    S.rack = null;
    document.querySelector(".bt-rack.bt-over:not(.bt-keep, .bt-put)")?.remove();
    document.body.classList.remove("bt-lock");
  }
  // Before leaving a changed beat.
  function guard(then) {
    const { rack } = S;
    if (!rack?.dirty) return then();
    sheet("Cambiaste este beat", (box, close) => {
      if (rack.edit) {
        primary(box, "Guardar en la página", async () => { await saveBeat(false); close(); then(); });
        if (rack.place.own) primary(box, "Dejar en borrador", async () => { await saveBeat(true); close(); then(); }, "gray");
      } else primary(box, "Guardar mi copia", async () => { await saveCopy(); close(); then(); });
      item(box, "Salir sin guardar", () => { rack.dirty = false; close(); then(); }, "danger");
    });
  }
  const playbackKey = b => JSON.stringify([b.notes, b.bpm, b.bars, b.swing, b.sound, b.root, b.rows?.map(r => [r.sound, r.steps, r.tone, r.level])]);
  // What each channel plays, to tell which ones an edit changes.
  const mark = (rack) => {
    for (const p of parts(rack.beat)) p.bpm = rack.beat.bpm;
    rack.keys = new Map(parts(rack.beat).map((p) => [p, playbackKey(p)]));
  };
  let again = 0;
  function touched() {
    const { rack } = S;
    const { beat } = rack;
    let rendered = false;
    for (const part of parts(beat)) {
      part.bpm = beat.bpm;
      const key = playbackKey(part);
      if (rack.keys.get(part) === key) continue;
      rack.keys.set(part, key);
      delete part.preview;
      delete part.previewBars;
      rendered ||= Boolean(part.snapshot) && melody(part);
    }
    rack.dirty = true;
    if (player.beat !== beat) return;
    if (!rendered) return void refresh(beat);
    clearTimeout(again);
    again = setTimeout(() => player.beat === beat && play(beat, player.on).catch(failed), 350);
  }
  // The melody whose notes are open: the only one there is, or the one tapped in the rack.
  function openPart() {
    const { beat, open } = S.rack;
    if (open !== null) return parts(beat)[open] ?? beat;
    return melody(beat) && !isHit(beat) && !beat.layers?.length ? beat : null;
  }
  function openNotes(at) {
    Object.assign(S.rack, { open: at, tip: -1, roll: null });
    drawRack();
  }
  // Takes a whole channel off the beat; the next one is the first when that goes.
  function dropPart(at) {
    const { beat } = S.rack;
    if (at) beat.layers.splice(at - 1, 1);
    else {
      const next = beat.layers.shift();
      const own = ["rows", "notes", "hit", "sound", "root", "tip", "kept", "snapshot", "samples", "plugin", "preview", "previewBars", "instrument", "swing"];
      for (const k of own) delete beat[k];
      for (const k of own) if (next[k] !== undefined) beat[k] = next[k];
      beat.part = next.name;
    }
    if (!beat.layers.length) delete beat.layers;
    Object.assign(S.rack, { open: null, tip: -1 });
    if (player.beat === beat) stop();
    mark(S.rack);
    touched();
    drawRack();
  }

  function drawRack() {
    const { rack } = S;
    const { beat, edit, place, group } = rack;
    let box = host.querySelector(".bt-right");
    if (!wide.matches) {
      box = document.querySelector(".bt-rack.bt-over:not(.bt-keep, .bt-put)") ?? shell("bt-rack bt-over");
      if (!box.isConnected) document.body.append(box);
      document.body.classList.add("bt-lock");
    } else document.querySelector(".bt-rack.bt-over:not(.bt-keep, .bt-put)")?.remove();
    const top = box.querySelector(".bt-body")?.scrollTop ?? 0;
    const head = el("div", "bt-head");
    if (!wide.matches) head.append(el("button", "bt-round", "✕", () => guard(() => { closeRack(); render(); })));
    if (rack.open !== null) head.append(el("button", "bt-back", "‹", () => openNotes(null)));
    head.append(el("h2", "", rack.open !== null ? partName(beat, rack.open) : beat.name));
    if (may(place, "change") || rack.row.fresh) head.append(editorButton());
    if (place.copies || (may(place,"remove") && !rack.row.fresh)) {
      head.append(el("button", "bt-dots word", "Borrar", () => deleteSheet(place, [rack.row])));
    }
    head.append(el("button", "bt-dots", "⋯", rackMenu));
    const body = el("div", "bt-body");
    if (edit) body.append(el("div", "bt-warn", "Estás cambiando el beat que ven todos"));
    if (group.length > 1 || (edit && !rack.row.fresh)) body.append(versions());
    body.append(transport());
    if (openPart()) body.append(roll());
    else body.append(grid());
    if (edit && rack.open === null) body.append(fields());
    const foot = el("div", "bt-foot");
    if (edit) {
      if (place.own) primary(foot, "Dejar en borrador", async () => { await saveBeat(true); toast("Borrador guardado. Solo lo ves tú ✓"); }, "gray");
      primary(foot, "Guardar en la página", async () => { await saveBeat(false); toast("Listo, ya lo ven todos ✓"); });
    } else {
      primary(foot, place.copies ? "Guardar" : "Guardar mi copia", async () => { await saveCopy(); toast("Guardado en Mis copias ✓"); }, "gray");
      primary(foot, "Poner en una canción", async () => putSheet(beat, rack.row));
    }
    box.replaceChildren(head, body, foot);
    body.scrollTop = top;
  }

  function versions() {
    const { group, index, edit, place } = S.rack;
    const row = el("div", "bt-versions");
    const first = shown(group[0], edit);
    group.forEach((r, i) => {
      const b = i === index ? S.rack.beat : shown(r, edit);
      const chip = el("button", i === index ? "on" : "", null, () => i !== index && guard(() => openRack(group, i)));
      chip.append(el("b", "", `Beat ${i + 1}`), el("small", "", b.label || (i ? changes(first, b)[0] || "Igual" : "Base")));
      row.append(chip);
    });
    if (edit && may(place, "add")) {
      const more = el("button", "line", null, () =>
        guard(() => {
          // Another one of the same producer starts as this one, to change what it changes.
          const beat = { ...clone(S.rack.beat), order: Date.now(), label: "" };
          const row = { id: newId(), page: place.page.id, data: null, draft: beat, fresh: true };
          openRack([...group, row], group.length);
          S.rack.dirty = true;
        }),
      );
      more.append(el("b", "", "+ Beat"), el("small", "", "Otro parecido"));
      row.append(more);
    }
    setTimeout(() => row.querySelector(".on")?.scrollIntoView?.({ block: "nearest", inline: "nearest" }));
    return row;
  }

  function transport() {
    const { rack } = S;
    const { beat } = rack;
    const bar = el("div", "bt-transport");
    const button = el("button", `bt-play big ${player.beat === beat ? "on" : ""}`);
    button.setAttribute("aria-label", "Tocar");
    button.addEventListener("click", async () => {
      if (player.beat === rack.beat) return stop();
      const started = play(rack.beat, playhead);
      document.querySelector(".bt-play.big")?.classList.add("on");
      await started.catch(failed);
    });
    const swing = () => `${50 + Math.round(beat.swing * 25)}%`;
    const num = (value, label, action) => {
      const b = el("button", "bt-num", null, action);
      b.append(el("b", "", value), el("small", "", label));
      return b;
    };
    bar.append(
      button,
      num(String(beat.bpm), "BPM", () => sheet("Velocidad", (box) => slider(box, "BPM", beat.bpm, [50, 200, 1], String, (v) => { beat.bpm = v; touched(); redrawTop(); }))),
      num(swing(), "Swing", () => sheet("Swing", (box) => slider(box, "Swing", beat.swing, [0, 1, 0.04], swing, (v) => { for (const p of parts(beat)) p.swing = v; touched(); redrawTop(); }))),
    );
    if (beat.bars > (wide.matches ? 2 : 1)) {
      const bars = el("div", "bt-bars");
      for (let i = 0; i < beat.bars; i++) bars.append(el("button", i === rack.bar ? "on" : "", beat.bars > 2 ? String(i + 1) : `Compás ${i + 1}`, () => { rack.bar = i; drawRack(); }));
      bar.append(bars);
    }
    return bar;
  }
  const redrawTop = () => document.querySelector(".bt-transport")?.replaceWith(transport());
  // The bars on the screen: all of them on a computer, two at most.
  function barsShown() {
    const { beat, bar } = S.rack;
    const count = wide.matches ? Math.min(beat.bars, 2) : 1;
    const from = Math.min(bar, beat.bars - count) * 16;
    return [from, from + count * 16];
  }
  function playhead(step) {
    const box = document.querySelector(".bt-right, .bt-rack.bt-over:not(.bt-keep, .bt-put)");
    if (step < 0) document.querySelector(".bt-play.big")?.classList.remove("on");
    if (!S.rack || !box) return;
    // Playing on, the phone follows the bar.
    if (step >= 0 && step % 16 === 0 && !S.rack.busy && !wide.matches && S.rack.bar !== step / 16 && S.rack.follow !== false) {
      S.rack.bar = step / 16;
      drawRack();
    }
    for (const c of box.querySelectorAll(".now")) c.classList.remove("now");
    for (const c of box.querySelectorAll(`[data-s="${step}"]`)) c.classList.add("now");
  }

  function grid() {
    const { rack } = S;
    const { beat, edit, group, index } = rack;
    const [from, to] = barsShown();
    const box = el("div", "bt-rows");
    const differs = index > 0 ? changes(shown(group[0], edit), beat) : [];
    const lines = linesOf(beat);
    lines.forEach((l, i) => {
      const { row } = l;
      const line = el("div", "bt-row");
      line.style.setProperty("--c", l.color);
      const other = !l.at && differs.includes(l.name);
      const name = el("div", `bt-name ${other ? "diff" : ""} ${l.melody ? "tune" : ""}`);
      const text = el("button", "", null, () => (l.melody ? openNotes(l.at) : lineSheet(l)));
      text.append(el("b", "", l.name));
      const sub = other ? "Cambia aquí" : !row ? (!l.melody && l.part.sound ? ycLib.stem(l.part.sound.name) : "") : row.sound ? ycLib.stem(row.sound.name) : row.kept ? "Parecido" : edit ? "Cambiar" : "";
      if (sub) text.append(el("small", "", sub));
      name.append(text);
      const { tip } = l.tip;
      if (tip || edit) {
        const bulb = el("button", `bt-bulb ${tip ? "" : "plus"} ${rack.tip === i ? "on" : ""}`, tip ? null : "+", () => {
          if (edit) return tipSheet(l.tip, l.name, l.color);
          rack.tip = rack.tip === i ? -1 : i;
          drawRack();
        });
        if (tip) bulb.innerHTML = BULB;
        bulb.setAttribute("aria-label", tip ? "Consejo" : "Agregar consejo");
        name.append(bulb);
      }
      line.append(name, l.melody ? lane(l, from, to, () => openNotes(l.at)) : cells(l, i, from, to));
      box.append(line);
      if (rack.tip === i && tip && !edit) box.append(tipBubble(tip, l.name, l.color));
    });
    const drums = parts(beat).filter((p) => p.rows);
    if (!lines.length) box.append(el("p", "bt-dim bt-pad", "Está vacío. Agrega los sonidos que quieras usar."));
    if (!drums.length || drums.some((p) => p.rows.length < 16)) box.append(el("button", "bt-more", "+ Agregar sonido", () => soundSheet(addRow, { many: true })));
    if (lines.length) box.append(el("p", "bt-dim bt-hint", "Deja apretado un paso para la fuerza y los rolls."));
    steps(box, lines);
    return box;
  }
  // One more drum in the open rack, in its kit or, among melodies alone, in a new one. False when it is full.
  function addRow(sound, builtin) {
    const { beat } = S.rack;
    const drums = parts(beat).filter((p) => p.rows);
    let kit = drums.find((p) => p.rows.length < 16);
    if (!kit && drums.length) return toast("Caben 16 sonidos en un channel rack"), false;
    if (!kit) {
      kit = { name: "Drums", genre: "", type: beat.type, bpm: beat.bpm, swing: beat.swing, bars: beat.bars, open: false, order: 0, label: "", rows: [] };
      (beat.layers ??= []).push(kit);
    }
    const name = sound ? ycLib.stem(sound.name).slice(0, 40) : NAMES[builtin] ?? builtin;
    let free = name;
    for (let n = 2; kit.rows.some((r) => same(r.name, free)); n++) free = `${name.slice(0, 36)} ${n}`;
    kit.rows.push({ name: free, builtin: builtin ?? guess(name), sound, level: LEVEL, tone: 0, tip: null, steps: Array(beat.bars * 16).fill(0) });
    touched();
    drawRack();
  }
  // A drum's steps from `from` to `to`.
  function cells(line, i, from, to) {
    const box = el("div", "bt-cells");
    box.dataset.row = i;
    box.style.setProperty("--n", to - from);
    for (let s = from; s < to; s++) {
      const c = el("i", s % 8 < 4 ? "" : "alt");
      c.dataset.s = s;
      paint(c, stepAt(line, s));
      box.append(c);
    }
    return box;
  }
  // A melody's notes there, small.
  function lane({ part }, from, to, action) {
    const box = el("button", "bt-lane", null, action);
    box.setAttribute("aria-label", "Ver las notas");
    const notes = part.notes.filter((n) => n[0] < to && n[0] + n[1] > from);
    const keys = part.notes.map((n) => n[2]);
    const [low, high] = [Math.min(...keys), Math.max(...keys)];
    const share = (steps) => `${(100 * steps) / (to - from)}%`;
    for (let s = from; s < to; s++) {
      const c = el("s");
      c.dataset.s = s;
      c.style.left = share(s - from);
      c.style.width = share(1);
      box.append(c);
    }
    for (const [at, len, key] of notes) {
      const n = el("i");
      const left = Math.max(at, from);
      Object.assign(n.style, { left: share(left - from), width: share(Math.min(at + len, to) - left), top: `${12 + (68 * (high - key)) / Math.max(1, high - low)}%` });
      box.append(n);
    }
    return box;
  }
  function paint(cell, v) {
    cell.classList.toggle("x", v > 0);
    cell.style.setProperty("--v", 0.35 + 0.217 * strength(v));
    cell.textContent = rolls(v) > 1 ? String(rolls(v)) : "";
  }
  // A tap turns a step on or off, a sideways drag does it to every step it crosses, a long press opens its strength.
  // A vertical drag is the page's scroll (touch-action), which cancels the press.
  function steps(box, lines) {
    let press = null;
    const at = (e) => {
      const c = document.elementFromPoint(e.clientX, e.clientY)?.closest?.(".bt-cells i");
      return c && box.contains(c) ? c : null;
    };
    const set = (c, v) => {
      const line = lines[c.parentNode.dataset.row];
      if (stepAt(line, +c.dataset.s) === v) return;
      putStep(line, +c.dataset.s, v);
      paint(c, v);
      touched();
    };
    box.addEventListener("pointerdown", (e) => {
      const c = at(e);
      if (!c) return;
      const on = stepAt(lines[c.parentNode.dataset.row], +c.dataset.s);
      press = { c, x: e.clientX, y: e.clientY, line: c.parentNode, v: on ? 0 : 3, drag: false };
      S.rack.busy = true;
      press.timer = setTimeout(() => {
        if (!press || press.drag) return;
        const { c } = press;
        end();
        stepSheet(lines[c.parentNode.dataset.row], +c.dataset.s);
      }, 420);
      if (e.pointerType === "touch") c.releasePointerCapture?.(e.pointerId);
    });
    const end = () => {
      clearTimeout(press?.timer);
      press = null;
      if (S.rack) S.rack.busy = false;
    };
    box.addEventListener("pointermove", (e) => {
      if (!press) return;
      if (!press.drag && Math.abs(e.clientX - press.x) > 9) {
        press.drag = true;
        clearTimeout(press.timer);
        set(press.c, press.v);
      }
      const c = press.drag && at(e);
      if (c && c.parentNode === press.line) set(c, press.v);
    });
    box.addEventListener("pointerup", () => {
      if (press && !press.drag) {
        set(press.c, press.v);
        if (press.v && !player.beat) hearLine(lines[press.line.dataset.row]);
      }
      end();
    });
    box.addEventListener("pointercancel", end);
    box.addEventListener("pointerleave", end);
    box.addEventListener("contextmenu", (e) => e.preventDefault());
  }
  function hearLine({ row, part }) {
    if (row) taste(row.sound, builtinOf(row), 2 ** (row.tone / 12));
    else hearKey(part, part.hit);
  }
  function stepSheet(line, s) {
    const set = (power, n) => {
      putStep(line, s, power + 3 * (n - 1));
      touched();
      drawRack();
    };
    sheet(`${line.name} · paso ${(s % 16) + 1}`, (box) => {
      const inner = el("div");
      const draw = () => {
        const v = stepAt(line, s) || 3;
        inner.replaceChildren(
          el("p", "bt-label", "Fuerza"),
          pills([[1, "Suave"], [2, "Media"], [3, "Fuerte"]], strength(v), (p) => { set(p, rolls(v)); draw(); }),
          el("p", "bt-label", "Golpes en este paso"),
          pills([[1, "1"], [2, "2"], [3, "3"], [4, "4"]], rolls(v), (n) => { set(strength(v), n); draw(); }),
        );
      };
      draw();
      box.append(inner);
    });
  }

  function tipBubble(tip, name, c) {
    const box = el("div", "bt-tip");
    box.style.setProperty("--c", c);
    box.append(el("b", "", name), el("p", "", tip.text), el("small", "", `Consejo de @${S.rack.place.owner}${tip.bar ? ` · Compás ${tip.bar}` : ""}`));
    return box;
  }
  function tipSheet(target, name, c) {
    const { beat } = S.rack;
    sheet(`Consejo: ${name}`, (box, close) => {
      box.style.setProperty("--c", c);
      const text = el("textarea", "bt-field");
      text.rows = 3;
      text.maxLength = 1000;
      text.placeholder = "Escribe el truco de este sonido";
      text.value = target.tip?.text ?? "";
      let bar = target.tip?.bar ?? 0;
      const where = el("div");
      const draw = () => where.replaceChildren(pills([[0, "Todo el beat"], ...Array.from({ length: beat.bars }, (_, i) => [i + 1, `Compás ${i + 1}`])], bar, (b) => { bar = b; draw(); }));
      draw();
      box.append(text, where);
      primary(box, "Guardar consejo", () => {
        target.tip = text.value.trim() ? { text: text.value.trim(), bar } : null;
        touched();
        close();
        drawRack();
      });
      if (target.tip) item(box, "Quitar", () => { target.tip = null; touched(); close(); drawRack(); }, "danger");
      setTimeout(() => text.focus(), 50);
    });
  }
  // What a channel kept from a song had to sound as it did there; without it, it plays the sounds picked here.
  function dropRack(part) {
    for (const k of ["snapshot", "samples", "plugin", "preview", "previewBars", "instrument", "kept"]) delete part[k];
  }
  // Another sound for a drum kept from a song as notes (`hit`). When steps say all its notes it becomes a row of the
  // rack, with its volume and tone; off the steps it stays notes, at the time of each.
  function changeHit(part, name, sound, builtin) {
    const strengths = new Map();
    const exact = part.notes.every((n) => {
      const s = Math.floor(n[0] + 0.02);
      const all = part.notes.filter((x) => Math.floor(x[0] + 0.02) === s).sort((a, b) => a[0] - b[0]);
      strengths.set(s, stepAt({ part }, s));
      return n[2] === part.notes[0][2] && all.length <= 4 && all.every((x, k) => Math.abs(x[0] - s - k / all.length) < 0.02);
    });
    dropRack(part);
    if (!exact && sound) {
      // Sounds whole, not as long as the note it was.
      part.notes = part.notes.map((n) => [n[0], Math.max(n[1], 8), ...n.slice(2)]);
      return void Object.assign(part, { sound, root: part.hit });
    }
    const steps = Array.from({ length: S.rack.beat.bars * 16 }, (_, s) => (exact ? strengths.get(s) : stepAt({ part }, s)) ?? 0);
    const { tip } = part;
    for (const k of ["notes", "hit", "sound", "root"]) delete part[k];
    Object.assign(part, { swing: 0, tip: null, rows: [{ name: name.slice(0, 40), builtin: builtin ?? guess(name), sound, level: LEVEL, tone: 0, tip: tip ?? null, steps }] });
  }
  function pickHit(part, name) {
    soundSheet((sound, builtin) => {
      changeHit(part, name, sound, builtin);
      touched();
      openNotes(null);
    }, { sort: sortNamed(name) ?? DRUM_SORT[guess(name)] });
  }
  function lineSheet(line) {
    const { beat, edit } = S.rack;
    const { part, at, row } = line;
    hearLine(line);
    if (!row)
      return sheet(line.name, (box, close) => {
        box.append(el("p", "bt-dim", [part.instrument || "Sonido de la canción", standsFor(part)].filter(Boolean).join(". ")));
        item(box, "🔊  Cambiar el sonido", () => { close(); pickHit(part, line.name); });
        item(box, "🎹  Ver las notas en el piano", () => { close(); openNotes(at); });
        if (edit) item(box, part.tip ? "💡  Cambiar el consejo" : "💡  Agregar un consejo", () => { close(); tipSheet(part, line.name, line.color); });
        item(box, "Vaciar los pasos", () => { part.notes = []; touched(); close(); drawRack(); });
        if (beat.layers?.length) item(box, "Quitar esta fila", () => { close(); dropPart(at); }, "danger");
      });
    sheet(row.name, (box, close) => {
      box.append(el("p", "bt-dim", row.sound ? row.sound.name : row.kept ? "Suena uno parecido: el exacto es de quien hizo la página" : "Sonido de YC Studio"));
      item(box, "🔊  Cambiar el sonido", () => {
        close();
        soundSheet((sound, builtin) => {
          dropRack(part);
          row.sound = sound;
          if (builtin) row.builtin = builtin;
          delete row.kept;
          touched();
          drawRack();
        }, { sort: rowSort(row) });
      });
      slider(box, "Volumen", row.level, [0, 1, 0.01], (v) => `${Math.round(v * 100)}%`, (v) => { row.level = v; touched(); });
      slider(box, "Tono", row.tone, [-12, 12, 1], (v) => (v > 0 ? `+${v}` : String(v)), (v) => { row.tone = v; touched(); });
      item(box, "✏️  Cambiar el nombre", () => {
        close();
        ask("Nombre", row.name, (name) => {
          if (part.rows.some((r) => r !== row && same(r.name, name))) throw new Error("Ya hay uno con ese nombre");
          if (row.kept) row.was ??= row.name;
          row.name = name.slice(0, 40);
          touched();
          drawRack();
        });
      });
      if (edit) item(box, row.tip ? "💡  Cambiar el consejo" : "💡  Agregar un consejo", () => { close(); tipSheet(row, row.name, line.color); });
      item(box, "Vaciar los pasos", () => { row.steps.fill(0); touched(); close(); drawRack(); });
      if (part.rows.length > 1 || !beat.layers?.length) item(box, "Quitar esta fila", () => { part.rows.splice(part.rows.indexOf(row), 1); S.rack.tip = -1; touched(); close(); drawRack(); }, "danger");
      else item(box, "Quitar esta fila", () => { close(); dropPart(at); }, "danger");
    });
  }

  // ---- Picking a sound: the user's and the drums that come with the page, by what they are ----
  // The kinds, in the order they are shown, with other words people look for them by.
  const SORTS = [
    ["kick", "Kicks", "kick bombo"],
    ["808", "808 y bajos", "808 bajo bass sub"],
    ["snare", "Snares", "snare caja redoblante"],
    ["clap", "Claps", "clap palma"],
    ["hat", "Hi-hats", "hi hat hihat hh"],
    ["open", "Open hats", "open hat"],
    ["perc", "Percs", "perc percusion"],
    ["crash", "Crash", "crash plato cymbal"],
    ["tune", "Melodías", "melodia"],
    ["fx", "Voces y FX", "voz vocal fx efecto"],
    ["other", "Otros", ""],
  ];
  const DRUM_SORT = { Kick: "kick", Snare: "snare", Clap: "clap", "Closed Hat": "hat", "Open Hat": "open", Tom: "perc", Perc: "perc", Crash: "crash" };
  // "GoKick1 (Pi'erre).wav" → "go kick 1 pi erre wav"; without accents.
  const plainWords = (text) =>
    text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/([a-z])([A-Z])/g, "$1 $2").replace(/([a-zA-Z])(\d)/g, "$1 $2").replace(/(\d)([a-zA-Z])/g, "$1 $2").toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
  // What a name says the sound is, or null.
  function sortNamed(name) {
    const n = ` ${plainWords(name)} `;
    const is = (r) => r.test(n);
    if (is(/ (tags?|vox|vocals?|voz|voces|chants?|s?fx|risers?|adlibs?) /)) return "fx";
    if (is(/ open | oh /)) return "open";
    if (is(/ (hi ?)?hats? | hhs? | ch /)) return "hat";
    if (is(/ [ck]laps? | palmas? /)) return "clap";
    if (is(/ snares? | snr | sd | cajas? | redoblantes? /)) return "snare";
    if (is(/ kicks? | bombos? | bd /)) return "kick";
    if (is(/ 808\d* | sub | bass | bajos? /)) return "808";
    if (is(/ crash(es)? | cymbals? | ride | platos? /)) return "crash";
    if (is(/ percs? | percu\w* | toms? | rims?(shot)? | shakers? | cong\w+ | bong\w+ | claves? | timbal\w* | guir\w+ | drums? | golpes? | cowbells? | scratch /)) return "perc";
    if (is(/ lead | pads? | melod\w+ | loops? | synths? | piano | keys | guitar\w* | strings? | violin | bells? | plucks? | flute | whistle | chords? | arp /)) return "tune";
    return null;
  }
  // By its own name, else by the nearest folder that says it. A whole song among the sounds is no drum.
  function sortOf(sound) {
    const names = sound.path.split("/").reverse();
    if (sound.size > (/\.(mp3|m4a|aac|ogg|opus)$/i.test(names[0]) ? 1.5e6 : 15e6)) return "other";
    for (const name of names) {
      const sort = sortNamed(name);
      if (sort) return sort;
    }
    return "other";
  }
  const rowSort = (row) => sortNamed(row.name) ?? DRUM_SORT[builtinOf(row)];
  // The user's sounds as the picker lists them: each file once, the ones of a kind together.
  function indexed(sounds) {
    const seen = new Set();
    const rank = new Map(SORTS.map(([id], i) => [id, i]));
    const list = [];
    for (const s of sounds) {
      if (seen.has(s.hash)) continue;
      seen.add(s.hash);
      const dirs = s.path.split("/");
      const name = dirs.pop();
      list.push(listed({ hash: s.hash, name }, null, ycLib.stem(name), dirs.pop() || "Mis sonidos", sortOf(s), s.path));
    }
    return list.sort((a, b) => rank.get(a.sort) - rank.get(b.sort) || a.label.localeCompare(b.label, "es", { numeric: true }));
  }
  function listed(sound, builtin, label, from, sort, path) {
    const words = `${plainWords(path)} ${SORTS.find(([id]) => id === sort)[2]}`;
    return { sound, builtin, label, from, sort, name: plainWords(label), words, joined: words.replace(/ /g, "") };
  }
  const OURS = DRUMS.map((d) => listed(null, d, NAMES[d] ?? d, "YC Studio", DRUM_SORT[d], `YC Studio/${NAMES[d] ?? d}`));
  // Those that have every word looked for, the ones that say it in their own name first.
  function findSounds(list, query) {
    const words = plainWords(query).split(" ").filter(Boolean);
    const whole = words.join("");
    // "hihat" finds "Hi Hat"; a short word joined would find anything.
    const hits = list.filter((s) => words.every((w) => s.words.includes(w)) || (whole.length > 4 && s.joined.includes(whole)));
    const own = (s) => words.every((w) => s.name.includes(w));
    return [...hits.filter(own), ...hits.filter((s) => !own(s))];
  }
  let library = null;
  // `sort` is the kind it opens on; `many` keeps it open, to add several.
  // `more`: what else there is to add, [label, action].
  function soundSheet(onpick, { sort = "all", many = false, more = null } = {}) {
    sheet(many ? "Agregar sonidos" : "Escoge un sonido", (box, close) => {
      const find = el("input", "bt-field");
      find.placeholder = "Buscar en todos tus sonidos";
      const tabs = el("div");
      const list = el("div", "bt-list");
      let most = 100;
      const line = (s) => {
        const row = el("div", "bt-pick");
        const text = el("button", "bt-text", null, () => taste(s.sound, s.builtin ?? "Kick"));
        text.append(el("b", "", s.label), el("small", "", s.from));
        row.append(text);
        if (s.sound) {
          const key = `sound:${s.sound.hash}`;
          const star = el("button", "bt-round", stars.has(key) ? "★" : "☆", () => {
            flipStar(key);
            star.textContent = stars.has(key) ? "★" : "☆";
          });
          star.setAttribute("aria-label", "Favorito");
          row.append(star);
        }
        const use = el("button", "bt-pink", many ? "Agregar" : "Usar", () => {
          if (!many) close();
          if (onpick(s.sound, s.builtin) !== false && many) use.textContent = "Listo ✓";
        });
        row.append(use);
        list.append(row);
      };
      const draw = () => {
        const all = [...(library ?? []), ...OURS];
        const has = new Set(all.map((s) => s.sort));
        if (library && sort !== "all" && sort !== "stars" && !has.has(sort)) sort = "all";
        const q = find.value.trim();
        // A search is of everything, whatever kind was open.
        const picked = q ? null : sort;
        const kept = tabs.firstChild?.scrollLeft;
        tabs.replaceChildren(pills([["all", "Todos"], ["stars", "★ Favoritos"], ...SORTS.filter(([id]) => has.has(id))], picked, (v) => {
          sort = v;
          find.value = "";
          most = 100;
          draw();
          list.scrollTop = 0;
        }, "thin"));
        if (kept === undefined) setTimeout(() => tabs.querySelector(".on")?.scrollIntoView({ block: "nearest", inline: "center" }));
        else tabs.firstChild.scrollLeft = kept;
        list.replaceChildren();
        if (!library) list.append(el("p", "bt-dim", "Cargando tus sonidos…"));
        const hits = q ? findSounds(all, q) : all.filter((s) => sort === "all" || (sort === "stars" ? s.sound && stars.has(`sound:${s.sound.hash}`) : s.sort === sort));
        for (const s of hits.slice(0, most)) line(s);
        if (hits.length > most) item(list, `Ver más (${hits.length - most})`, () => { most += 200; const at = list.scrollTop; draw(); list.scrollTop = at; });
        if (library && !hits.length) list.append(el("p", "bt-dim", q ? "Nada con ese nombre." : "Todavía no tienes favoritos: toca la ☆ de un sonido."));
      };
      find.addEventListener("input", () => { most = 100; draw(); list.scrollTop = 0; });
      box.append(find, tabs, list);
      item(box, "⬆️  Subir un sonido", () => pickFile(async (file) => {
        const sound = await uploadSound(file);
        // Among the user's sounds too, for the next beat.
        await api("sounds", "POST", { ...sound, folder: null });
        close();
        onpick(sound, null);
      }));
      if (more) item(box, more[0], () => { close(); more[1](); });
      if (many) item(box, "Cerrar", close, "strong");
      draw();
      api("sounds/all").then(({ sounds }) => { library = indexed(sounds); if (box.isConnected) draw(); }, failed);
    });
  }
  function pickFile(use) {
    const input = el("input");
    input.type = "file"; // no accept: iPhone greys out audio types it does not know
    input.addEventListener("change", () => input.files[0] && use(input.files[0]).catch(failed));
    input.click();
  }
  async function uploadSound(file) {
    if (!ycLib.AUDIO.includes(ycLib.ext(file.name))) throw new Error("Elige un archivo de audio (WAV, MP3…)");
    if (file.size > 20e6) throw new Error("Ese audio es muy grande para un solo sonido");
    const bytes = new Uint8Array(await file.arrayBuffer());
    return keepSound(file.name, bytes);
  }
  async function keepSound(name, bytes) {
    const hash = await ycLib.sha256(bytes);
    await ycLib.uploadBlobs([{ name, bytes, hash }], (d, t) => d < t && toast(`Subiendo ${Math.floor((100 * d) / t)}%`, 700));
    return { hash, name };
  }

  // ---- Notes: a small piano roll ----
  const LOW = 24;
  const HIGH = 96;
  const KEY = 20; // px
  // One key of a melody's sound.
  function hearKey(part, k) {
    wake().catch(failed);
    if (part.snapshot) {
      const id = ++audition, seq = player.seq;
      wake().then(() => rackAudio({ ...part, bars: 1, notes: [[0, 3, k, 0.8]] })).then((buf) => {
        if (id !== audition || seq !== player.seq) return;
        if (lastVoice && player.live.has(lastVoice)) lastVoice.src.stop();
        lastVoice = voice(buf, ctx.currentTime + 0.01, 1);
      }).catch(failed);
    } else if (part.sound) taste(part.sound, "Kick", 2 ** ((k - part.root) / 12));
    else if (isHit(part)) taste(null, guess(part.name));
    else tone(k, ctx.currentTime + 0.01, 0.3, 0.8);
  }
  function roll() {
    const { rack } = S;
    const { edit } = rack;
    const beat = openPart();
    const bars = rack.beat.bars;
    const [from, to] = barsShown();
    const box = el("div");
    const head = el("div", "bt-sound");
    head.style.setProperty("--c", NOTE_COLOR);
    const pick = el("button", "bt-text", null, () => noteSound());
    pick.append(el("b", "", beat.instrument || (beat.sound ? ycLib.stem(beat.sound.name) : beat.kept ? "Sonido parecido" : "Sonido básico")), el("small", "", standsFor(beat) || "Tócalo para cambiar el sonido"));
    head.append(pick);
    if (beat.tip || edit) {
      const bulb = el("button", `bt-bulb ${beat.tip ? "" : "plus"} ${rack.tip === 0 ? "on" : ""}`, beat.tip ? null : "+", () => {
        if (edit) return tipSheet(beat, beat.name, NOTE_COLOR);
        rack.tip = rack.tip === 0 ? -1 : 0;
        drawRack();
      });
      if (beat.tip) bulb.innerHTML = BULB;
      bulb.setAttribute("aria-label", "Consejo");
      head.append(bulb);
    }
    box.append(head);
    if (rack.tip === 0 && beat.tip && !edit) box.append(tipBubble(beat.tip, beat.name, NOTE_COLOR));
    const view = el("div", "bt-roll");
    const keys = el("div", "bt-keys");
    const area = el("div", "bt-notes");
    area.style.setProperty("--n", to - from);
    for (let k = HIGH; k >= LOW; k--) {
      const black = [1, 3, 6, 8, 10].includes(k % 12);
      const b = el("button", black ? "black" : "", k % 12 === 0 ? `C${k / 12 - 1}` : "", () => hear(k));
      keys.append(b);
      if (black) {
        const shade = el("u");
        shade.style.top = `${(HIGH - k) * KEY}px`;
        area.append(shade);
      }
    }
    area.style.height = keys.style.height = `${(HIGH - LOW + 1) * KEY}px`;
    const hear = (k) => hearKey(beat, k);
    const place = (n) => {
      const e = el("i");
      e.style.cssText = `left:${((n[0] - from) / (to - from)) * 100}%;width:${(n[1] / (to - from)) * 100}%;top:${(HIGH - n[2]) * KEY}px;opacity:${0.4 + 0.6 * n[3]}`;
      e.note = n;
      return e;
    };
    for (const n of beat.notes) if (n[0] < to && n[0] + n[1] > from) area.append(place(n));
    for (let s = from; s < to; s++) {
      const line = el("s");
      line.dataset.s = s;
      line.style.left = `${((s - from) / (to - from)) * 100}%`;
      area.append(line);
    }
    // A tap puts a note or takes it off, a sideways drag gives its length, a long press opens it.
    let press = null;
    const spot = (e) => {
      const r = area.getBoundingClientRect();
      const step = from + Math.floor(((e.clientX - r.left) / r.width) * (to - from));
      return [Math.min(to - 1, Math.max(from, step)), HIGH - Math.floor((e.clientY - r.top) / KEY)];
    };
    const end = () => {
      clearTimeout(press?.timer);
      press = null;
      rack.busy = false;
    };
    area.addEventListener("pointerdown", (e) => {
      const [step, key] = spot(e);
      const old = beat.notes.find((n) => n[2] === key && step >= Math.floor(n[0]) && step < n[0] + n[1]);
      press = { old, step, key, x: e.clientX, note: old };
      rack.busy = true;
      if (e.pointerType === "touch") e.target.releasePointerCapture?.(e.pointerId);
      press.timer = setTimeout(() => {
        const n = press?.old;
        if (!n) return;
        end();
        noteSheet(n);
      }, 420);
    });
    area.addEventListener("pointermove", (e) => {
      if (!press || (!press.drag && Math.abs(e.clientX - press.x) < 9)) return;
      clearTimeout(press.timer);
      if (!press.drag) {
        press.drag = true;
        if (!press.note) {
          beat.notes.push((press.note = [press.step, 1, press.key, 0.8]));
          press.el = area.appendChild(place(press.note));
        } else press.el = [...area.querySelectorAll("i")].find((x) => x.note === press.note);
      }
      press.note[1] = Math.max(1, Math.min(bars * 16, spot(e)[0] + 1) - press.note[0]);
      if (press.el) press.el.style.width = `${(press.note[1] / (to - from)) * 100}%`;
      touched();
    });
    area.addEventListener("pointerup", () => {
      if (press && !press.drag) {
        if (press.old) beat.notes.splice(beat.notes.indexOf(press.old), 1);
        else {
          beat.notes.push([press.step, Math.min(2, bars * 16 - press.step), press.key, 0.8]);
          if (!player.beat) hear(press.key);
        }
        touched();
        rack.roll = view.scrollTop;
        end();
        return drawRack();
      }
      end();
    });
    area.addEventListener("pointercancel", end);
    area.addEventListener("contextmenu", (e) => e.preventDefault());
    view.append(keys, area);
    view.addEventListener("scroll", () => (rack.roll = view.scrollTop));
    box.append(view, el("p", "bt-dim bt-hint", "Toca para poner o quitar una nota. Arrastra de lado para hacerla larga."));
    const mid = beat.notes.length ? beat.notes.reduce((n, x) => n + x[2], 0) / beat.notes.length : 60;
    setTimeout(() => (view.scrollTop = rack.roll ?? (HIGH - mid) * KEY - view.clientHeight / 2));
    return box;
  }
  function noteSheet(n) {
    sheet("Nota", (box, close) => {
      slider(box, "Fuerza", n[3], [0.05, 1, 0.05], (v) => `${Math.round(v * 100)}%`, (v) => { n[3] = v; touched(); });
      primary(box, "Listo", () => { close(); drawRack(); });
      item(box, "Quitar nota", () => {
        const { notes } = openPart();
        notes.splice(notes.indexOf(n), 1);
        touched();
        close();
        drawRack();
      }, "danger");
    });
  }
  const NOTE_NAMES = ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
  const noteName = (k) => `${NOTE_NAMES[k % 12]}${Math.floor(k / 12) - 1}`;
  function noteSound() {
    const beat = openPart();
    sheet("Sonido de las notas", (box, close) => {
      item(box, "🔊  Escoger de mis sonidos", () => {
        close();
        if (isHit(beat)) return pickHit(beat, partName(S.rack.beat, parts(S.rack.beat).indexOf(beat)));
        soundSheet((sound, builtin) => {
          if (builtin) return toast("Ese es un drum. Escoge un 808, un bajo o una nota de tus sonidos.");
          dropRack(beat);
          beat.sound = sound;
          touched();
          drawRack();
        }, { sort: sortNamed(beat.name) ?? "tune" });
      });
      if (beat.sound) {
        slider(box, "Nota del sonido original", beat.root, [24, 84, 1], noteName, (v) => { beat.root = v; touched(); });
        item(box, "Usar el sonido básico", () => { beat.sound = null; touched(); close(); drawRack(); });
      }
      if (isHit(beat)) item(box, "🎹  Es una melodía: dejarla en el piano", () => { delete beat.hit; touched(); close(); drawRack(); });
      else if (beat.notes.length) item(box, "🥁  Es un drum: verlo con pasos", () => {
        beat.hit = mainKey(beat.notes);
        touched();
        close();
        openNotes(null);
      });
      if (S.rack.open !== null && S.rack.beat.layers?.length) item(box, "Quitar del beat", () => { close(); dropPart(S.rack.open); }, "danger");
      item(box, "Cerrar", close);
    });
  }
  const mainKey = (notes) => {
    const times = new Map();
    for (const n of notes) times.set(n[2], (times.get(n[2]) ?? 0) + 1);
    return [...times].sort((a, b) => b[1] - a[1])[0][0];
  };

  // ---- What the owner says of a beat ----
  function fields() {
    const { rack } = S;
    const { beat, place, group } = rack;
    const box = el("div", "bt-fields");
    const field = (label, value, action) => {
      const b = el("button", "", null, action);
      b.append(el("small", "", label), el("b", "", value));
      box.append(b);
    };
    const pick = (title, options, value, set) =>
      sheet(title, (sh, close) => {
        for (const [v, label] of options) item(sh, `${v === value ? "✓  " : "     "}${label}`, () => { close(); set(v); touched(); drawRack(); });
      });
    field("Nombre", beat.name, () =>
      ask("Nombre", beat.name, (name) => {
        beat.name = name;
        // The beats of one producer are together by their name.
        rack.rename = group.length > 1 ? name : null;
        touched();
        drawRack();
      }));
    field("Género", beat.genre || "Ninguno", () =>
      sheet("Género", (sh, close) => {
        for (const g of genresOf(place)) item(sh, `${same(g, beat.genre) ? "✓  " : "     "}${g}`, () => { close(); beat.genre = g; touched(); drawRack(); });
        item(sh, "+  Otro", () => { close(); ask("Género", "", (g) => { beat.genre = g.slice(0, 40); touched(); drawRack(); }); });
      }));
    field("Tipo", { general: "General", replica: "Réplica", estilo: "Estilo" }[beat.type], () => pick("Tipo", [["general", "General: el primero del género"], ["replica", "Réplica: igual al original"], ["estilo", "Estilo: parecido"]], beat.type, (v) => (beat.type = v)));
    if (place.own) field("Kit", beat.open ? "Invitados" : "Solo yo", () => pick("¿Quién oye los sonidos exactos?", [[false, "Solo yo: los demás oyen uno parecido"], [true, "También mis invitados"]], beat.open, (v) => (beat.open = v)));
    if (group.length > 1) field("Qué cambia", beat.label || "Solo", () => ask("¿Qué cambia en este?", beat.label, (v) => { beat.label = v.slice(0, 40); touched(); drawRack(); }, { hint: "Por ejemplo Open hat" }));
    return box;
  }

  function rackMenu() {
    const { rack } = S;
    const { beat, place, row, edit } = rack;
    sheet(beat.name, (box, close) => {
      const act = (label, fn, cls) => item(box, label, async () => {
        close();
        try {
          await fn();
        } catch (err) {
          failed(err);
        }
      }, cls);
      if (kitRows(beat).length) act("🥁  Cambiar todo el kit, mismo ritmo", kitSheet);
      act("↔️  Largo: " + plural(beat.bars, "compás", "compases"), () =>
        sheet("Largo", (sh, done) => sh.append(pills([1, 2, 4, 8, 16, 32].map((n) => [n, plural(n, "compás", "compases")]), beat.bars, (n) => { resize(beat, n); rack.bar = 0; touched(); done(); drawRack(); }))));
      act("⧉  Duplicar", () => duplicate(place, [[row, beat, !row.data || shown(row, edit) === row.draft]]));
      if (edit) act("💾  Guardar mi copia", async () => { await saveCopy(); toast("Guardado en Mis copias ✓"); });
      if (edit && !row.fresh && place.own) act("🕘  Versiones anteriores", () => historySheet(row));
      if (place.own && !place.copies && row.draft && row.data) act("Botar el borrador", async () => { rack.dirty = false; await api(`beats/${row.id}`, "PUT", { page: place.page.id, beat: row.data }); await afterSave(row.id); });
      if (!row.fresh && (place.copies || may(place, "change"))) act("✏️  Cambiar el nombre", () => guard(() => renameSheet(place, [row])));
      if (!row.fresh && place.own && sharable([row]).length) act("👥  Compartir", () => giveSheet(place, [row]));
      if (!row.fresh && (place.copies || may(place, "remove"))) act("Borrar", () => deleteSheet(place, [row]), "danger");
      item(box, "Cerrar", close);
    });
  }
  // Longer, it repeats what there was; with it, the audio of what it plays.
  function resize(beat, bars) {
    const { rack } = S;
    for (const part of parts(beat)) {
      const was = beat.bars * 16;
      const n = bars * 16;
      if (melody(part)) {
        const notes = part.notes.filter((x) => x[0] < was);
        part.notes = [];
        for (let at = 0; at < n; at += was) for (const x of notes) if (x[0] + at < n) part.notes.push([x[0] + at, ...x.slice(1)]);
      } else for (const r of part.rows) r.steps = Array.from({ length: n }, (_, i) => r.steps[i % r.steps.length]);
      const heard = part.previewBars ?? beat.bars;
      if (part.preview && bars > beat.bars && bars % heard === 0) part.previewBars = heard;
      else if (bars !== beat.bars) {
        delete part.preview;
        delete part.previewBars;
      }
    }
    for (const part of parts(beat)) {
      part.bars = bars;
      if (part.preview) rack.keys.set(part, playbackKey(part));
    }
  }
  function kitSheet() {
    const { beat } = S.rack;
    const kits = [];
    for (const p of places) for (const r of visible(p)) {
      const b = shown(r);
      if (kitRows(b).some((x) => x.sound) && !kits.some((k) => k.name === b.name)) kits.push({ name: b.name, where: placeName(p), rows: kitRows(b) });
    }
    sheet("Usar el kit de…", (box, close) => {
      const use = (rows) => {
        for (const r of kitRows(beat)) {
          const from = rows?.find((x) => same(x.name, r.name)) ?? rows?.find((x) => builtinOf(x) === builtinOf(r));
          if (rows && !from?.sound) continue;
          Object.assign(r, { sound: rows ? from.sound : null, tone: from?.tone ?? 0, level: from?.level ?? LEVEL });
          delete r.kept;
        }
        touched();
        close();
        drawRack();
      };
      item(box, "🥁  YC Studio", () => use(null));
      for (const k of kits) item(box, `${k.name} · ${k.where}`, () => use(k.rows));
      if (!kits.length) box.append(el("p", "bt-dim", "Cuando pongas tus sonidos en un beat, su kit sale aquí."));
    });
  }
  async function historySheet(row) {
    const { versions } = await api(`beats/${row.id}/history`);
    sheet("Versiones anteriores", (box, close) => {
      if (!versions.length) box.append(el("p", "bt-dim", "Todavía no hay: salen cuando cambies este beat."));
      for (const v of versions)
        item(box, `${new Date(v.created).toLocaleString("es", { day: "numeric", month: "short", hour: "numeric", minute: "2-digit" })} · @${v.by}`, () => {
          close();
          stop();
          Object.assign(S.rack, { beat: clone(v.beat), bar: 0, open: null });
          mark(S.rack);
          touched();
          drawRack();
          toast("Óyela, y si es la que quieres, toca Guardar en la página", 4500);
        });
    });
  }

  async function saveBeat(draft) {
    const { rack } = S;
    const { place, row, beat, group } = rack;
    const target = { ...ownerOf(place), page: place.page.id };
    await api(`beats/${row.id}`, "PUT", { ...target, beat, ...(draft ? { draft: true } : {}) });
    if (rack.rename)
      for (const r of group.filter((r) => r !== row && !r.fresh)) {
        if (r.data && !draft) await api(`beats/${r.id}`, "PUT", { ...target, beat: { ...r.data, name: rack.rename } });
        if (r.draft || draft) await api(`beats/${r.id}`, "PUT", { ...target, beat: { ...(r.draft ?? r.data), name: rack.rename }, draft: true });
      }
    rack.dirty = false;
    await afterSave(row.id);
  }
  // The rack goes on open on what was saved.
  async function afterSave(id) {
    const { bar, open } = S.rack;
    const playing = player.beat === S.rack.beat;
    await fetchPlaces();
    const group = groupsOf(S.place, null).find((g) => g.some((r) => r.id === id));
    if (!group) closeRack();
    else {
      const index = group.findIndex((r) => r.id === id);
      const row = group[index];
      const edit = S.edit && !S.place.copies;
      S.rack = { place: S.place, group, index, row, edit, beat: clone(shown(row, edit)), bar, dirty: false, tip: -1, open };
      mark(S.rack);
      if (playing) player.beat = S.rack.beat;
      const genre = S.rack.beat.genre;
      if (S.genre && genre && !same(S.genre, genre)) S.genre = genre;
    }
    render();
  }
  async function saveCopy() {
    const { rack } = S;
    const id = rack.place.copies ? rack.row.id : newId();
    await api(`beats/copies/${id}`, "PUT", { source: rack.row.id, beat: rack.beat });
    rack.dirty = false;
    if (rack.place.copies) return afterSave(id);
    await fetchPlaces();
  }

  // ---- To the editor ----
  // What `src/app/beats.rs` reads: a ZIP of beat.json and the samples it plays.
  async function pack(beat, options) {
    const files = new Map();
    const keep = async (sound) => {
      if (!sound) return undefined;
      const ext = ycLib.AUDIO.includes(ycLib.ext(sound.name)) ? ycLib.ext(sound.name) : "wav";
      // Two sounds of one name must not take each other's place in the user's folder.
      const path = `${ycLib.stem(sound.name).replace(/[/\\:*?"<>|\u0000-\u001f]/g, "_").replace(/ \([0-9a-f]{6}\)$/, "")} (${sound.hash.slice(0, 6)}).${ext}`;
      if (!files.has(path)) files.set(path, ycLib.getBlob(sound.hash));
      await files.get(path);
      return path;
    };
    async function channel(beat) {
    // A drum whose own sound is not shown to this user goes as the one that comes with the page.
    if (isHit(beat) && !beat.snapshot && !beat.sound) {
      const line = { part: beat };
      const steps = Array.from({ length: beat.bars * 16 }, (_, s) => stepAt(line, s));
      beat = { ...beat, notes: undefined, rows: [{ name: beat.name, builtin: guess(beat.name), sound: null, level: LEVEL, tone: 0, steps }] };
    }
    const json = { ...options, name: (beat.layers?.length && beat.part) || beat.name, bars: beat.bars, swing: beat.swing };
    if (beat.snapshot) {
      json.snapshot = "rack-" + beat.snapshot.hash + ".flm";
      files.set(json.snapshot, ycLib.getBlob(beat.snapshot.hash));
      // A kit's own sounds go by its rows.
      const { have, lost } = melody(beat) ? await samplesOf(beat) : { have: new Map(), lost: [] };
      json.samples = {};
      for (const [path, hash] of have) {
        json.samples[path] = `samples/${hash}`;
        files.set(json.samples[path], ycLib.getBlob(hash));
      }
      if (lost.length && beat.preview) {
        json.cut = `cut-${beat.preview.hash}.wav`;
        json.bpm = beat.bpm ?? options.bpm;
        files.set(json.cut, ycLib.getBlob(beat.preview.hash));
      }
    }
    if (melody(beat)) Object.assign(json, { notes: beat.notes.map(n => n.slice(0,4)), expression: expression(beat.notes), file: await keep(beat.sound), root: beat.root });
    else
      json.rows = await Promise.all(
        beat.rows.map(async (r) => ({
          name: r.name,
          builtin: r.sound ? builtinOf(r) : r.builtin && !r.builtin.includes("/") ? builtinOf(r) : r.builtin || builtinOf(r),
          file: await keep(r.sound),
          level: r.level,
          tone: r.tone,
          hits: r.steps.flatMap((v, s) => Array.from({ length: rolls(v) }, (_, k) => [s, k / rolls(v), VOLUME[strength(v)]])),
        })),
      );
    return json;
    }
    const json = await channel(beat);
    if (beat.layers?.length) {
      json.layers = [];
      for (const layer of beat.layers) json.layers.push({...await channel(layer), replace:false});
    }
    // One that fails is told of by the loop below, not as an error of nobody's.
    for (const bytes of files.values()) bytes.catch(() => {});
    const entries = [{ path: "beat.json", bytes: new TextEncoder().encode(JSON.stringify(json)) }];
    for (const [path, bytes] of files) entries.push({ path, bytes: await bytes });
    return new File([ycLib.writeZip(entries)], "beat.ycbeat", { type: "application/octet-stream" });
  }
  // ---- Into a song, from the library ----
  // Which song, from what bar, for how long, and whether its drums give way: one screen, here and over the song.
  const LONG = [[4, "4 compases"], [8, "8 compases"], [16, "16 compases"], [0, "Toda la canción"]];
  // Where a beat goes: { from, len, replace }, on `at`; `drums`: whether to ask about those that the song has.
  function placeFields(at, beat, drums, change) {
    const out = [el("p", "bt-label", "¿Dónde?")];
    const where = el("div", "bt-from");
    const move = (by) => { at.from = Math.max(0, Math.min(9998, at.from + by)); change(); };
    const minus = el("button", "", "−", () => move(-1));
    const plus = el("button", "", "+", () => move(1));
    minus.setAttribute("aria-label", "Un compás antes");
    plus.setAttribute("aria-label", "Un compás después");
    where.append(el("span", "", "Empieza en el compás"), minus, el("b", "", String(at.from + 1)), plus);
    // One that is longer than what is asked goes in whole.
    const bars = beat?.bars ?? 1;
    if (at.len && at.len < bars) at.len = bars;
    const long = LONG.some(([n]) => n === at.len) ? LONG : [[at.len, plural(at.len, "compás", "compases")], ...LONG];
    out.push(where, pills(long.filter(([n]) => !n || n >= bars), at.len, (n) => { at.len = n; change(); }));
    if (drums && beat && !tune(beat)) {
      out.push(el("p", "bt-label", "Si la canción ya tiene drums ahí"), pills([[false, "Sumar"], [true, "Reemplazar"]], at.replace, (v) => { at.replace = v; change(); }));
    }
    return out;
  }
  const HANDOVER = "ycBeat";
  // Puts `beat` in the song `song` ({ id, name }; null: a new one) and goes there.
  async function putIn(song, beat, source, at) {
    const options = { mode: "new", at: at.from, len: at.len || (song ? 0 : Math.max(8, beat.bars)), replace: Boolean(song && at.replace && !tune(beat)), ...(song ? {} : { tempo: beat.bpm }) };
    const used = () => api("beats/used", "POST", { beat, source }).catch(() => {});
    stop();
    // The Mac app opens the song itself.
    if (globalThis.ycPane) {
      const file = await pack(beat, options);
      await (song ? ycPane.putBeat(song, file) : ycPane.newSong(ycLib.untitled(), file));
      return void used();
    }
    const id = song?.id ?? (await api("songs", "POST", { name: ycLib.untitled(), folder: null })).song.id;
    sessionStorage.setItem(HANDOVER, JSON.stringify({ song: id, beat, options }));
    used();
    if (S.rack) S.rack.dirty = false;
    location.href = `studio.html?song=${enc(id)}`;
  }
  async function putSheet(beat, row) {
    if (!linesOf(beat).length) throw new Error("Está vacío: agrega un sonido primero");
    const others = !globalThis.ycPane || ycPane.into;
    const { songs } = others ? await api("pick") : { songs: [] };
    let pick = songs[0]?.id ?? "new";
    let find = "";
    let all = false;
    const at = { from: 0, len: Math.max(8, beat.bars), replace: false };
    const bg = shell("bt-rack bt-over bt-put");
    document.body.append(bg);
    const close = () => {
      if (player.beat === beat) stop();
      bg.remove();
    };
    const head = el("div", "bt-head");
    head.append(el("button", "bt-back", "‹", close), el("h2", "", "Poner en una canción"));
    head.firstChild.setAttribute("aria-label", "Volver");
    const what = el("div", "bt-pick");
    const text = el("div");
    text.append(el("b", "", beat.name), el("small", "", `${beat.bpm} BPM · ${plural(beat.bars, "compás", "compases")}`));
    what.append(playButton(() => beat), text, mini(beat));
    const search = el("input", "bt-field");
    search.placeholder = "Buscar canción";
    search.type = "search";
    search.addEventListener("input", () => { find = search.value.trim().toLowerCase(); draw(); });
    const list = el("div", "bt-songs");
    const where = el("div");
    const foot = el("div", "bt-foot");
    const body = el("div", "bt-body");
    const when = (t) => new Date(t).toLocaleDateString("es", { day: "numeric", month: "short" });
    const line = (id, name, sub, letter) => {
      const b = el("button", `bt-pick bt-song ${pick === id ? "on" : ""}`, null, () => { pick = id; draw(); });
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", String(pick === id));
      const words = el("div");
      words.append(el("b", "", name), el("small", "", sub));
      b.append(el("i", "bt-letter", letter), words, el("i", "bt-check round", pick === id ? "✓" : ""));
      return b;
    };
    const draw = () => {
      const found = songs.filter((s) => !find || `${s.name} ${s.folder ?? ""} ${s.owner ?? ""}`.toLowerCase().includes(find));
      const shows = all || find ? found : found.slice(0, 3);
      const rows = shows.map((s) => line(s.id, s.name, [s.owner && `de @${s.owner}`, s.folder, when(s.updated)].filter(Boolean).join(" · "), s.name.trim()[0]?.toUpperCase() ?? "♪"));
      if (!find) rows.unshift(line("new", "Canción nueva", `A ${beat.bpm} BPM, el tempo del beat`, "+"));
      if (found.length > shows.length) rows.push(el("button", "bt-item", `Ver las ${found.length} canciones`, () => { all = true; draw(); }));
      if (!rows.length) rows.push(el("p", "bt-dim", "No hay una canción con ese nombre."));
      list.replaceChildren(...rows);
      const song = songs.find((s) => s.id === pick);
      where.replaceChildren(...(song ? placeFields(at, beat, true, draw) : []));
      foot.replaceChildren();
      const go = primary(foot, song ? `Poner en ${song.name}` : "Hacer una canción con este beat", async () => {
        go.textContent = "Preparando…";
        try {
          await putIn(song, beat, row.id, at);
          if (globalThis.ycPane) close();
        } catch (err) {
          go.textContent = "Intentar otra vez";
          throw err;
        }
      });
      if (song) foot.append(el("p", "bt-dim bt-safe", at.replace ? "Solo se quitan los drums de esos compases." : "Lo que ya tienes en la canción no se toca."));
    };
    draw();
    body.append(what, el("p", "bt-label", "¿En cuál canción?"));
    if (songs.length > 3) body.append(search);
    body.append(list, where);
    bg.append(head, body, foot);
  }
  // The beat the library sent to the song `id`, once: `into` a song that has something, which opens first.
  async function handed(id, into = false) {
    const sent = JSON.parse(sessionStorage.getItem(HANDOVER) ?? "null");
    if (sent?.song !== id) return null;
    return { name: sent.beat.name, done: () => sessionStorage.removeItem(HANDOVER), drop: (drop) => deliver(drop, sent.beat, { ...sent.options, into }) };
  }

  // ---- Over the song ----
  // `state` and `files` are what `src/app/beats.rs` (`export`) says the song plays; `drop` hands a file to the editor.
  const answers = new Map(); // number → who asked the editor for some bars
  let asked = 0;
  const command = (mode, more) => new File([ycLib.writeZip([{ path: "beat.json", bytes: new TextEncoder().encode(JSON.stringify({ mode, ...more })) }])], "beat.ycbeat");
  // What the song plays in `bars` bars from `at` on; its racks and audio too with `sound`, of what is in `picks`.
  function askSong(drop, at, bars, more = {}) {
    const reply = ++asked;
    asking++;
    return new Promise((ok, no) => {
      const timer = setTimeout(() => no(new Error("El Studio no respondió. Inténtalo otra vez.")), 90000);
      answers.set(reply, (answer) => {
        clearTimeout(timer);
        ok(answer);
      });
      drop(command("export", { at, bars, reply, ...more }));
    }).finally(() => {
      answers.delete(reply);
      asking--;
    });
  }
  // Hands `beat` to the editor, and waits until it says that it took it. An app from before it did says nothing.
  async function deliver(drop, beat, options) {
    asking++;
    const reply = ++asked;
    try {
      const file = await pack(beat, { ...options, reply });
      await new Promise((ok, no) => {
        const timer = setTimeout(ok, options.into ? 60000 : 8000);
        answers.set(reply, ({ song }) => {
          clearTimeout(timer);
          if (song.failed) no(new Error(song.failed));
          else ok();
        });
        drop(file);
      });
    } finally {
      answers.delete(reply);
      asking--;
    }
  }
  // The user's sounds for the drums of the song that is open, each a row of its channel rack.
  function sounds({ drop, more }) {
    let turn = Promise.resolve(); // one after the other, in the order they were tapped
    soundSheet((sound, builtin) => {
      const name = sound ? ycLib.stem(sound.name).slice(0, 40) : NAMES[builtin] ?? builtin;
      const row = { name, builtin: builtin ?? guess(name), sound, level: LEVEL, tone: 0, steps: [] };
      turn = turn.then(() => deliver(drop, { name: "Drums", bars: 1, swing: 0, rows: [row] }, { mode: "add" })).catch(failed);
    }, { many: true, more });
  }
  function studio({ state, files, drop }) {
    const song = JSON.parse(state);
    if (song.reply) return void answers.get(song.reply)?.({ song, files });
    sheet("Beats", (box, close) => {
      const big = (title, sub, action, cls) => {
        const b = item(box, "", () => { close(); action(); }, `two ${cls}`);
        b.replaceChildren(el("b", "", title), el("small", "", sub));
      };
      big("Usar un beat listo", "Drums o melodías de tus páginas", () => trySheet(song, drop), "strong");
      big("Guardar de esta canción", "Escoge los drums y melodías, y óyelos antes", () => keepSheet(song, files, drop), "");
    });
  }

  // The beats over the song: one tapped is heard in it, at its tempo, from the bar picked, and `Poner` leaves it there.
  async function trySheet(song, drop) {
    try {
      await fetchPlaces();
    } catch (err) {
      return failed(err);
    }
    let place = S.place;
    let genre = genresOf(place)[0] ?? null;
    let on = null; // { group, index }
    let state = ""; // of it: "wait" while it comes, "on" once it plays, "bad" when it could not
    let why = "";
    let find = "";
    let where = false; // whether the bars show
    const at = { from: song.bar, len: 8, replace: false };
    let turn = 0;
    let coming = Promise.resolve();
    let tried = false; // the song has one on trial
    const cancel = () => {
      turn++;
      if (tried) drop(command("cancel"));
      tried = false;
    };
    const start = () => {
      const mine = ++turn;
      const beat = shown(on.group[on.index], false);
      if (at.len && at.len < beat.bars) at.len = beat.bars;
      state = "wait";
      draw();
      coming = coming.then(async () => {
        if (mine !== turn) return;
        try {
          tried = true;
          await deliver(drop, beat, { mode: "try", at: at.from, len: at.len, replace: at.replace && !tune(beat) });
          if (mine !== turn) return;
          state = "on";
        } catch (err) {
          if (mine !== turn) return;
          [state, why] = ["bad", /Load failed|Failed to fetch/.test(err.message) ? "Se cortó la conexión" : err.message];
        }
        draw();
      });
    };
    const bg = shell("bt-bg bt-clear");
    const box = el("div", "bt-sheet bt-try");
    bg.append(box);
    document.body.append(bg);
    const close = (keep) => {
      if (!keep) cancel();
      bg.remove();
    };
    bg.addEventListener("click", (e) => e.target === bg && close(false));
    const search = el("input", "bt-field");
    search.placeholder = "Buscar beat";
    search.type = "search";
    search.addEventListener("input", () => { find = search.value.trim().toLowerCase(); fill(); });
    const list = el("div", "bt-list");
    const top = el("div");
    const foot = el("div", "bt-tryfoot");
    function fill() {
      const scroll = list.scrollTop;
      list.replaceChildren();
      const groups = find
        ? places.flatMap((p) => groupsOf(p, null)).filter((g) => `${shown(g[0], false).name} ${shown(g[0], false).genre}`.toLowerCase().includes(find))
        : groupsOf(place, genre);
      for (const group of groups) {
        const active = on?.group[0] === group[0] || on?.group.some((r) => r.id === group[0].id);
        const index = active ? on.index : 0;
        const b = shown(group[index], false);
        const line = el("div", `bt-pick bt-tryrow ${active ? "on" : ""}`);
        const button = el("button", `bt-play ${active && state !== "bad" ? "on" : ""} ${active && state === "wait" ? "wait" : ""}`);
        button.setAttribute("aria-label", active ? `Quitar ${b.name}` : `Oír ${b.name}`);
        const text = el("div");
        const says = !active ? (group.length > 1 ? plural(group.length, "beat", "beats") : `Hecho a ${b.bpm} BPM`) : state === "wait" ? "Preparando…" : state === "bad" ? why : "Sonando en tu canción";
        text.append(el("b", "", b.name), el("small", active && state === "bad" ? "bt-bad" : "", says));
        line.append(button, text, mini(b));
        line.addEventListener("click", () => {
          if (active && state !== "bad") {
            on = null;
            cancel();
            return draw();
          }
          on = { group, index };
          start();
        });
        list.append(line);
        if (active) {
          if (group.length > 1) list.append(pills(group.map((r, i) => [i, `Beat ${i + 1}`]), index, (i) => { on.index = i; start(); }, "thin"));
          // Half or double time counts as the same tempo.
          const ratio = song.bpm / b.bpm;
          if (Math.min(...[0.5, 1, 2].map((r) => Math.abs(Math.log2(ratio / r)))) > 0.25) list.append(el("p", "bt-note", `Este se hizo a ${b.bpm} BPM y tu canción va a ${Math.round(song.bpm)}: puede sonar distinto.`));
        }
      }
      if (!list.children.length) list.append(el("p", "bt-dim bt-pad", find ? "No hay un beat con ese nombre." : "Aquí no hay nada todavía."));
      list.scrollTop = scroll;
    }
    const draw = () => {
      if (!bg.isConnected) return;
      const head = el("div", "bt-tryhead");
      head.append(el("h2", "", "Beats"), el("span", "bt-dim", `Al tempo de tu canción, ${Math.round(song.bpm)}`), el("button", "bt-round", "✕", () => close(false)));
      head.lastChild.setAttribute("aria-label", "Cerrar");
      top.replaceChildren(head);
      if (places.length > 1) top.append(pills(places.map((p) => [p, placeName(p)]), place, (p) => { place = p; genre = genresOf(p)[0] ?? null; draw(); }, "thin"));
      const gs = genresOf(place);
      if (gs.length) top.append(pills(gs.map((g) => [g, g]), genre, (g) => { genre = g; draw(); }));
      fill();
      const beat = on && shown(on.group[on.index], false);
      foot.replaceChildren();
      if (beat) {
        const says = `Desde el compás ${at.from + 1}, ${at.len ? plural(at.len, "compás", "compases") : "toda la canción"}${tune(beat) || !song.drums ? "" : at.replace ? ", en vez de tus drums" : ", sumado a tus drums"}`;
        const more = el("button", "bt-where", null, () => { where = !where; draw(); });
        more.setAttribute("aria-expanded", String(where));
        more.append(el("span", "", says), el("b", "", where ? "Listo" : "Cambiar"));
        foot.append(more);
        if (where) foot.append(...placeFields(at, beat, Boolean(song.drums), start).slice(1));
      }
      const put = primary(foot, "Poner en la canción", async () => {
        if (!on) return toast("Toca un beat primero");
        await coming;
        if (state !== "on") throw new Error(why || "Ese beat no entró. Tócalo otra vez.");
        const row = on.group[on.index];
        turn++;
        drop(command("keep"));
        close(true);
        api("beats/used", "POST", { beat: shown(row, false), source: row.id }).catch(() => {});
        toast("Listo ✓ Lo puedes editar en el rack");
      });
      put.classList.toggle("off", !on || state === "bad");
    };
    box.append(top, search, list, foot);
    draw();
  }

  // The song's hits as steps: their swing taken off, and those that share a step as a roll.
  function toSteps(hits, bars) {
    const steps = Array(bars * 16).fill(0);
    const counts = new Map();
    for (const [at, vel] of hits) {
      const s = Math.floor(at + 0.12);
      if (s < 0 || s >= steps.length) continue;
      const c = counts.get(s) ?? { n: 0, vel: 0 };
      counts.set(s, { n: c.n + 1, vel: Math.max(c.vel, vel) });
    }
    for (const [s, { n, vel }] of counts) steps[s] = (vel < 0.58 ? 1 : vel < 0.86 ? 2 : 3) + 3 * (Math.min(4, n) - 1);
    return steps;
  }
  const plainName = (name) => name.replace(/ \([0-9a-f]{6}\)(?=\.[^.]+$|$)/, "");
  const DRUM = /kick|snare|clap|\bsnaps?\b|\brim|\bhats?\b|hi-?hat|\b(hh|oh|ch|sd|bd)\b|perc|crash|\bride\b|cymbal|\btoms?\b|shaker|conga|bongo|tambo/i;
  function fromSong(ch, bpm, bars = 2) {
    const beat = { name: ch.name, genre: "", type: "estilo", bpm, swing: ch.swing ?? 0, bars, open: false, order: Date.now(), label: "" };
    if (ch.snapshot) Object.assign(beat, {snapshotFile: ch.snapshot, previewFile: ch.preview, instrument: ch.instrument, sampleFiles: ch.samples});
    if (ch.notes) {
      const notes = ch.notes.map((n, i) => (ch.expression?.[i] ? [...n, ch.expression[i][0], +ch.expression[i][1]] : n));
      // The editor says when it is a sample on a single key; one that slides or changes key is told by its name.
      const hit = ch.hit ?? (DRUM.test(ch.name) ? mainKey(notes) : null);
      return { ...beat, notes, sound: null, root: 60, tip: null, ...(hit === null ? {} : { hit }) };
    }
    const names = new Set();
    beat.rows = ch.rows.slice(0, 16).map((r) => {
      let name = plainName(r.name).slice(0, 36);
      for (let n = 2; names.has(name.toLowerCase()); n++) name = `${plainName(r.name).slice(0, 36)} ${n}`;
      names.add(name.toLowerCase());
      return { name, builtin: r.builtin || guess(`${r.name} ${r.sample}`), file: r.file, sound: null, level: r.level, tone: r.tone, tip: null, steps: toSteps(r.hits, bars) };
    });
    return beat;
  }

  // The song's channels as the channel rack shows them, each line with a box: the bars, what of them, and how it sounds
  // are picked before anything is kept. The studio itself plays what is picked (`listen`, `src/app/beats.rs`).
  const LENGTHS = [1, 2, 4, 8, 16, 32];
  async function keepSheet(song, files, drop) {
    // An app from before it could be asked for other bars sends two, with their sounds.
    const old = song.total === undefined;
    try {
      await fetchPlaces();
    } catch (err) {
      return failed(err);
    }
    if (old) song.channels.forEach((ch, i) => { ch.id = i; ch.rows?.forEach((r, pad) => (r.pad = pad)); });
    const S0 = { at: song.bar, bars: old ? 2 : song.bars, view: 0, all: true };
    const flipped = new Set(); // the lines that are not as `all` says
    let heard = null; // what plays: "all", or the key of one line
    let found = [];
    let turn = 0;
    const bg = shell("bt-rack bt-over bt-keep");
    document.body.append(bg);

    const keyOf = (l) => (l.row ? `${l.part.id}/${l.row.pad}` : String(l.part.id));
    const lines = () => found.flatMap((part) => linesOf(part));
    const on = (l) => S0.all !== flipped.has(keyOf(l));
    const picks = (some) => {
      const out = new Map();
      for (const l of some) {
        if (!l.row) out.set(l.part.id, null);
        else out.set(l.part.id, [...(out.get(l.part.id) ?? []), l.row.pad]);
      }
      return [...out];
    };
    const read = (from) => {
      song = from;
      found = song.channels.map((ch) => {
        const part = fromSong(ch, song.bpm, S0.bars);
        part.id = ch.id;
        part.rows?.forEach((r, i) => (r.pad = ch.rows[i].pad));
        return part;
      });
      // Drums over melodies, as in the rack that is made of them.
      found.sort((a, b) => Boolean(a.notes && !isHit(a)) - Boolean(b.notes && !isHit(b)));
    };
    read(song);
    const hush = () => {
      if (heard !== null) drop(command("hush"));
      heard = null;
    };
    const listen = () => {
      const some = heard === "all" ? lines().filter(on) : lines().filter((l) => keyOf(l) === heard);
      if (!some.length) return hush();
      drop(command("listen", { at: S0.at, bars: S0.bars, picks: picks(some) }));
    };
    const close = () => {
      hush();
      bg.remove();
    };
    // Other bars: what plays in them comes from the editor.
    const move = async (at, bars) => {
      const mine = ++turn;
      Object.assign(S0, { at: Math.max(0, at), bars: Math.min(32, Math.max(1, bars)) });
      S0.view = Math.min(S0.view, S0.bars - 1);
      draw();
      try {
        const answer = await askSong(drop, S0.at, S0.bars);
        if (mine !== turn || !bg.isConnected) return;
        read(answer.song);
        draw();
        if (heard !== null) listen();
      } catch (err) {
        if (mine === turn) failed(err);
      }
    };
    const header = (title, back) => {
      const head = el("div", "bt-head");
      if (back) head.append(el("button", "bt-back", "‹", back));
      head.append(el("h2", "", title), el("button", "bt-round", "✕", close));
      return head;
    };
    const stepper = (label, value, down, up) => {
      const box = el("div", "bt-from");
      const minus = el("button", "", "−", down);
      const plus = el("button", "", "+", up);
      minus.setAttribute("aria-label", `${label}: menos`);
      plus.setAttribute("aria-label", `${label}: más`);
      box.append(el("span", "", label), minus, el("b", "", String(value)), plus);
      return box;
    };

    // First, what: the rack with its boxes.
    function draw() {
      const all = lines();
      const picked = all.filter(on);
      const body = el("div", "bt-body");
      if (!old) {
        const range = el("div", "bt-range");
        range.append(
          stepper("Desde el compás", S0.at + 1, () => move(S0.at - 1, S0.bars), () => move(S0.at + 1, S0.bars)),
          stepper("Cuántos compases", S0.bars, () => move(S0.at, S0.bars - 1), () => move(S0.at, S0.bars + 1)),
        );
        body.append(range, pills(LENGTHS.map((n) => [n, String(n)]), S0.bars, (n) => move(S0.at, n), "even"));
      } else body.append(el("p", "bt-note", "Actualiza la app de Mac para escoger los compases y oír lo que marcas."));
      const bar = el("div", "bt-transport");
      if (!old) {
        const play = el("button", `bt-play big ${heard === "all" ? "on" : ""}`, null, () => {
          if (heard === "all") hush();
          else if (!picked.length) return toast("Marca algo primero");
          else {
            heard = "all";
            listen();
          }
          draw();
        });
        play.setAttribute("aria-label", "Oír lo marcado");
        bar.append(play);
      }
      const says = el("div", "bt-count");
      says.append(el("b", "", plural(picked.length, "marcado", "marcados")), el("small", "", `de ${all.length}`));
      bar.append(says);
      const every = all.length > 0 && picked.length === all.length;
      bar.append(el("button", "bt-pink", every ? "Quitar todo" : "Marcar todo", () => {
        S0.all = !every;
        flipped.clear();
        if (heard === "all") listen();
        draw();
      }));
      body.append(bar);
      const count = wide.matches && bg.clientWidth >= 900 ? 2 : 1;
      const first = Math.min(S0.view, Math.max(0, S0.bars - count));
      if (S0.bars > count) {
        const tabs = el("div", "bt-bars bt-scroll");
        for (let i = 0; i < S0.bars; i++) tabs.append(el("button", i >= first && i < first + count ? "on" : "", String(S0.at + i + 1), () => { S0.view = i; draw(); }));
        body.append(tabs);
      }
      const rows = el("div", "bt-rows");
      const [from, to] = [first * 16, Math.min(S0.bars, first + count) * 16];
      all.forEach((l, i) => {
        const key = keyOf(l);
        const line = el("div", `bt-row bt-choose ${on(l) ? "on" : ""} ${heard === key ? "alone" : ""}`);
        line.style.setProperty("--c", l.color);
        const flip = () => {
          if (flipped.has(key)) flipped.delete(key);
          else flipped.add(key);
          if (heard === "all") listen();
          draw();
        };
        const box = el("button", "bt-tick", null, flip);
        box.setAttribute("role", "checkbox");
        box.setAttribute("aria-checked", String(on(l)));
        box.setAttribute("aria-label", l.name);
        box.append(el("i", "bt-check", on(l) ? "✓" : ""));
        const name = el("div", "bt-name");
        const text = el("button", "", null, flip);
        text.append(el("b", "", l.name));
        if (l.melody) text.append(el("small", "", "Melodía"));
        name.append(text);
        const alone = () => {
          if (old) return;
          if (heard === key) hush();
          else {
            heard = key;
            listen();
          }
          draw();
        };
        const steps = l.melody ? lane(l, from, to, alone) : cells(l, i, from, to);
        if (!l.melody) steps.addEventListener("click", alone);
        line.append(box, name, steps);
        rows.append(line);
      });
      body.append(rows);
      if (!all.length) body.append(el("p", "bt-dim bt-pad", "Aquí no suena nada. Cambia el compás de arriba."));
      else if (!old) body.append(el("p", "bt-dim bt-hint", "Toca los pasos de una fila para oírla sola."));
      const foot = el("div", "bt-foot");
      const next = primary(foot, "Seguir", () => {
        if (!picked.length) return toast("Marca algo primero");
        hush();
        where(picked);
      });
      next.classList.toggle("off", !picked.length);
      const top = bg.querySelector(".bt-body")?.scrollTop ?? 0;
      const side = bg.querySelector(".bt-scroll")?.scrollLeft ?? 0;
      bg.replaceChildren(header("Escoge qué guardar"), body, foot);
      body.scrollTop = top;
      const tabs = bg.querySelector(".bt-scroll");
      if (tabs) tabs.scrollLeft = side;
    }

    // Then, where: the page, the genre and the name.
    function where(picked) {
      const melodies = picked.every((l) => l.melody);
      const kind = melodies ? "notes" : "steps";
      let page = null;
      let created = null;
      let genre = null;
      const name = el("input", "bt-field");
      name.placeholder = "Nombre";
      name.maxLength = 60;
      name.value = picked.length === 1 ? picked[0].name.slice(0, 60) : "Mi beat";
      const drawWhere = () => {
        const pages = places.filter((p) => p.own && !p.copies && p.page.kind === kind);
        if (!created && !pages.includes(page)) page = pages[0] ?? null;
        if (!page && !created) created = { name: "Melodías", kind };
        const body = el("div", "bt-body");
        body.append(el("p", "bt-dim", `${plural(picked.length, "sonido", "sonidos")}, ${plural(S0.bars, "compás", "compases")} desde el ${S0.at + 1}, a ${Math.round(song.bpm)} BPM`), el("p", "bt-label", "¿En qué página?"));
        const which = pills(pages.map((p) => [p, p.page.name]), created ? null : page, (p) => { page = p; created = null; genre = null; drawWhere(); }, "wrap");
        if (created) which.append(el("button", "on", created.name));
        which.append(el("button", "line", "+ Nueva", () => ask("Nueva página", "", (n) => { created = { name: n.slice(0, 40), kind }; genre = null; drawWhere(); }, { hint: "Por ejemplo Mis drums" })));
        body.append(which);
        const gs = created ? [] : genresOf(page);
        genre ??= gs[0] ?? "";
        const genres = pills([...new Set([...gs, ...(genre ? [genre] : [])])].map((g) => [g, g]), genre, (g) => { genre = g; drawWhere(); }, "wrap");
        genres.append(el("button", "line", "+ Otro", () => ask("Género", "", (g) => { genre = g.slice(0, 40); drawWhere(); })));
        body.append(el("p", "bt-label", "Género"), genres, el("p", "bt-label", "Nombre"), name);
        // One kept before its instrument was, of these same notes: this one can stand beside it.
        const alone = picked.length === 1 && picked[0].part.notes;
        if (alone && page && !created)
          for (const r of visible(page)) {
            const was = shown(r, true);
            if (was.snapshot || was.sound || was.layers?.length || was.bars !== S0.bars || JSON.stringify(was.notes) !== JSON.stringify(alone)) continue;
            body.append(el("button", "bt-pick", `Recuperar como copia de «${was.name}»`, () => {
              name.value = `${was.name.slice(0, 46)} · recuperado`;
              toast("Toca Guardar: se conserva el original.");
            }));
          }
        const lost = picked.filter((l) => l.row && !l.row.file && !song.channels.some((ch) => ch.id === l.part.id && ch.rows.some((x) => x.pad === l.row.pad && x.builtin))).length;
        body.append(el("p", "bt-dim", `Se guarda con sus mismos sonidos. Solo lo ves tú hasta que lo publiques.${lost ? ` ${plural(lost, "sonido viene", "sonidos vienen")} de un paquete y se ${lost === 1 ? "cambia" : "cambian"} por uno parecido.` : ""}`));
        const foot = el("div", "bt-foot");
        primary(foot, "Guardar", async () => {
          if (!name.value.trim()) return name.focus();
          toast("Preparando el sonido…", 4000);
          // Seen before the studio stops to render it.
          await new Promise((ok) => setTimeout(ok, 60));
          const out = await gatherPicked(picked);
          Object.assign(out, { part: out.name.slice(0, 60), name: name.value.trim(), genre });
          let id = page?.page.id;
          if (created) {
            id = newId();
            await api(`beats/pages/${id}`, "PUT", { ...created, genres: genre ? [genre] : [] });
          }
          const beatId = newId();
          await api(`beats/${beatId}`, "PUT", { page: id, beat: out, draft: true });
          api("beats/used", "POST", { beat: out, source: beatId, kind: "song" }).catch(() => {});
          bg.remove();
          toast(`Guardado en ${created?.name ?? page.page.name} ✓ Está en Biblioteca > Beats`, 4500);
        });
        bg.replaceChildren(header("Guardar", draw), body, foot);
      };
      drawWhere();
    }

    // The beat of what is picked, its racks, samples and audio in the cloud.
    async function gatherPicked(picked) {
      let sent = files;
      let chosen;
      if (old) {
        chosen = found.flatMap((part) => {
          const mine = picked.filter((l) => l.part === part);
          if (!mine.length) return [];
          const rows = part.rows && mine.map((l) => l.row);
          const whole = !rows || rows.length === part.rows.length;
          return [{ ...part, ...(rows ? { rows } : {}), ...(whole ? {} : { previewFile: undefined }) }];
        });
      } else {
        const answer = await askSong(drop, S0.at, S0.bars, { sound: true, picks: picks(picked) });
        sent = answer.files;
        read(answer.song);
        chosen = found;
      }
      if (!chosen.length) throw new Error("Ya no suena nada de eso en estos compases");
      const file = (path) => sent.find((f) => f.path === path);
      const list = chosen.map((part) => ({ ...clone(part) }));
      for (const part of list) {
        for (const key of ["snapshot", "preview"]) {
          const path = part[`${key}File`];
          delete part[`${key}File`];
          if (!path) continue;
          if (!file(path)) throw new Error(`No se recibió ${path}`);
          part[key] = await keepSound(path, file(path).bytes);
        }
        // Its rack's samples, without which it is silent in any other song.
        const needs = part.sampleFiles;
        delete part.sampleFiles;
        if (needs && part.snapshot) {
          const list = await Promise.all(needs.filter(file).map(async (path) => ({ path, bytes: file(path).bytes, hash: await ycLib.sha256(file(path).bytes) })));
          if (list.length) await ycLib.uploadBlobs(list, (d, t) => d < t && toast(`Subiendo ${Math.floor((100 * d) / t)}%`, 700));
          part.samples = list.map(({ path, hash }) => ({ path, hash }));
        }
        for (const r of part.rows ?? []) {
          if (r.file && file(r.file)) r.sound = await keepSound(plainName(r.file.split("/").pop()), file(r.file).bytes);
          delete r.file;
          delete r.pad;
        }
        delete part.id;
      }
      const [first, ...layers] = list;
      return layers.length ? { ...first, layers } : first;
    }
    draw();
  }

  // ---- Looks ----
  let styled = false;
  function style() {
    if (styled) return;
    styled = true;
    const css = document.createElement("style");
    css.textContent = CSS;
    document.head.append(css);
  }
  const CSS = `
  .bt, .bt * { box-sizing: border-box; -webkit-tap-highlight-color: transparent; }
  .bt { --pink: #e0294a; --orange: #ff9250; --card: #1b1e25; --cell: #23272f; --dim: #9aa3b2; color: #f2f4f7;
    font: 16px/1.3 system-ui, -apple-system, "Segoe UI", sans-serif; -webkit-user-select: none; user-select: none; }
  .bt button, .bt input, .bt textarea { font: inherit; color: inherit; }
  .bt button { border: 0; background: none; padding: 0; cursor: pointer; text-align: inherit; touch-action: manipulation; }
  .bt input, .bt textarea { -webkit-user-select: text; user-select: text; }
  .bt h2 { margin: 0; font-size: 24px; font-weight: 800; letter-spacing: -.02em; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bt h5 { margin: 18px 0 8px; font-size: 13px; font-weight: 600; color: var(--dim); }
  .bt b { font-weight: 700; } .bt small { color: var(--dim); font-size: 13px; display: block; }
  .bt-dim { color: var(--dim); font-size: 14px; } .bt-pad { padding: 30px 6px; text-align: center; }
  .bt-page { padding: 12px 16px 40px; }
  body.bt-deep header, body.bt-deep .tabs { display: none; }
  body.bt-lock { overflow: hidden; }
  .bt-pills { display: flex; gap: 8px; overflow-x: auto; scrollbar-width: none; padding: 4px 0 10px; flex: none; }
  .bt-pills::-webkit-scrollbar, .bt-versions::-webkit-scrollbar { display: none; }
  .bt-pills.wrap { flex-wrap: wrap; }
  .bt .bt-pills button { flex: none; background: #262a32; color: #c9d0db; border-radius: 999px; padding: 9px 15px; font-size: 14px; font-weight: 600; white-space: nowrap; }
  .bt .bt-pills.thin button { padding: 6px 12px; font-size: 13px; }
  .bt .bt-pills button.on { background: #fff; color: #101114; }
  .bt .bt-pills button.line { background: none; box-shadow: inset 0 0 0 1.5px #4a505c; }
  .bt-who { margin: 0 0 12px; }
  .bt .bt-ic { width: 44px; height: 44px; display: grid; place-items: center; color: #c9d0db; flex: none; } .bt-head .bt-ic:first-child { margin-left: -12px; } .bt-head .bt-ic + .bt-ic { margin-left: -6px; } .bt-head .bt-ic:last-child { margin-right: -10px; }
  .bt .bt-new { display: flex; align-items: center; justify-content: center; gap: 8px; width: 100%; min-height: 50px; margin: 14px 0 6px; border-radius: 99px; background: #232733; font-weight: 700; }
  .bt .bt-pink { background: var(--pink); color: #fff; font-weight: 700; font-size: 14px; border-radius: 999px; padding: 9px 16px; flex: none; }
  .bt .bt-pink:disabled { background: #2d323b; }
  .bt .bt-dots { font-size: 22px; line-height: 1; color: var(--dim); padding: 8px 6px; flex: none; } .bt .bt-dots.word { font-size: 15px; }
  .bt-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .bt .bt-card { position: relative; display: block; background: var(--card); border-radius: 16px; padding: 14px; min-width: 0; cursor: pointer; }
  .bt-card b { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bt-card b.big { font-size: 18px; margin-top: 12px; }
  .bt-card.on { box-shadow: 0 0 0 2px #fff; }
  .bt-item small { display: block; font-size: 13px; color: var(--dim); font-weight: 400; margin-top: 2px; }
  .bt-mini { display: block; width: 100%; }
  .bt-beat { display: grid; grid-template-columns: 46px minmax(0, 1fr) 88px 44px; align-items: center; gap: 12px; min-height: 68px; margin: 0 -10px; padding: 4px 4px 4px 10px; border-radius: 14px; cursor: pointer; } .bt-beat.on { background: var(--card); }
  .bt-says b, .bt-says small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; display: block; } .bt-says small { margin-top: 2px; }
  .bt .bt-beat .bt-play { width: 46px; height: 46px; } .bt-beat .bt-play::before { left: 18px; top: 14px; border-width: 9px 0 9px 14px; } .bt-beat .bt-play.on::before { left: 16px; top: 16px; width: 14px; height: 14px; border: 0; }
  .bt .bt-play { width: 36px; height: 36px; border-radius: 50%; background: #fff; flex: none; position: relative; }
  .bt-play::before { content: ""; position: absolute; left: 14px; top: 11px; border: 7px solid transparent; border-left: 11px solid #101114; border-right: 0; }
  .bt .bt-play.on { background: var(--pink); }
  .bt-play.on::before { left: 12px; top: 12px; width: 12px; height: 12px; border: 0; background: #fff; border-radius: 2px; }
  .bt .bt-play.big { width: 46px; height: 46px; }
  .bt-play.big::before { left: 18px; top: 14px; border-width: 9px 0 9px 14px; } .bt-play.big.on::before { left: 16px; top: 16px; width: 14px; height: 14px; border: 0; }
  .bt-head { display: flex; align-items: center; gap: 10px; margin-bottom: 12px; }
  .bt .bt-round { width: 38px; height: 38px; border-radius: 50%; background: #262a32; text-align: center; font-size: 17px; flex: none; }
  .bt .bt-editor { box-shadow: inset 0 0 0 1.5px #4a505c; border-radius: 999px; padding: 8px 15px; font-size: 14px; font-weight: 600; flex: none; }
  .bt .bt-editor.on { background: var(--orange); color: #1b1108; box-shadow: none; }
  .bt-over { position: fixed; inset: 0; z-index: 25; background: #101114; }
  .bt-rack.bt-over { display: flex; flex-direction: column; padding: calc(12px + env(safe-area-inset-top)) calc(14px + env(safe-area-inset-right)) calc(12px + env(safe-area-inset-bottom)) calc(14px + env(safe-area-inset-left)); }
  .bt-body { flex: 1; min-height: 0; overflow-y: auto; -webkit-overflow-scrolling: touch; touch-action: pan-y; overscroll-behavior: contain; }
  .bt-foot { display: flex; gap: 10px; padding-top: 10px; }
  .bt .bt-go { display: block; width: 100%; background: var(--pink); color: #fff; font-weight: 700; text-align: center; border-radius: 14px; padding: 15px 10px; margin-top: 10px; }
  .bt .bt-go.gray { background: #2d323b; } .bt .bt-go:disabled, .bt .bt-go.off { opacity: .55; } .bt-foot .bt-go { margin: 0; flex: 1; font-size: 15px; }
  .bt-warn { background: #4a2a12; color: #ffcfa8; border-radius: 10px; text-align: center; font-weight: 600; font-size: 14px; padding: 9px; margin-bottom: 10px; }
  .bt-versions { display: flex; gap: 8px; overflow-x: auto; margin-bottom: 12px; scrollbar-width: none; }
  .bt .bt-versions button { background: var(--cell); border-radius: 12px; padding: 9px 13px; min-width: 92px; flex: 1 0 auto; max-width: 160px; }
  .bt-versions b { display: block; font-size: 15px; } .bt .bt-versions .on { background: #fff; color: #101114; } .bt-versions .on small { color: #4b5563; }
  .bt .bt-versions .line { background: none; box-shadow: inset 0 0 0 1.5px #4a505c; }
  .bt-transport { display: flex; align-items: center; gap: 12px; margin-bottom: 12px; }
  .bt .bt-num b { display: block; font-size: 18px; } .bt-num small { font-size: 12px; }
  .bt-bars { margin-left: auto; display: flex; gap: 8px; }
  .bt .bt-bars button { background: var(--cell); border-radius: 10px; padding: 11px 12px; font-size: 14px; font-weight: 700; min-width: 40px; text-align: center; }
  .bt .bt-bars .on { background: var(--orange); color: #1b1108; }
  .bt-row { display: flex; gap: 8px; margin-bottom: 6px; height: 54px; }
  .bt-name { width: 112px; flex: none; background: var(--cell); border-radius: 10px; display: flex; align-items: center; color: var(--c); }
  .bt-name.diff { box-shadow: inset 0 0 0 2px var(--c); }
  .bt .bt-name > button:first-child { flex: 1; min-width: 0; height: 100%; padding: 0 4px 0 9px; }
  .bt-name b { display: block; font-size: 14px; line-height: 1.15; overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow-wrap: anywhere; }
  .bt-name small { font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; margin-top: 2px; }
  .bt .bt-bulb { width: 28px; height: 28px; border-radius: 50%; margin-right: 6px; flex: none; display: grid; place-items: center; color: var(--c); background: color-mix(in srgb, var(--c) 26%, transparent); position: relative; }
  .bt-bulb::after { content: ""; position: absolute; inset: -10px -6px; }
  .bt .bt-bulb.on { background: var(--c); color: #101114; } .bt .bt-bulb.plus { background: none; border: 1.5px dashed #5b6370; color: var(--dim); }
  .bt-name.tune b { text-decoration: underline; text-underline-offset: 3px; }
  .bt .bt-lane { flex: 1; position: relative; overflow: hidden; background: #1a1d23; border-radius: 6px; min-width: 0; }
  .bt-lane s { position: absolute; top: 0; bottom: 0; } .bt-lane s.now { background: rgba(255,255,255,.14); }
  .bt-lane i { position: absolute; height: 5px; border-radius: 2px; background: var(--c); }
  .bt .bt-back { width: 38px; height: 38px; border-radius: 50%; background: #2d323b; font-size: 24px; line-height: 1; text-align: center; flex: none; }
  .bt-range { display: grid; gap: 2px 28px; grid-template-columns: repeat(auto-fit, minmax(250px, 1fr)); } .bt-pills.even button { flex: 1; text-align: center; }
  .bt-count { flex: 1; } .bt-count b, .bt-count small { display: block; }
  .bt-scroll { margin: 0 0 10px; overflow-x: auto; scrollbar-width: none; } .bt .bt-scroll button { flex: none; padding: 7px 10px; min-width: 36px; }
  .bt-choose { opacity: .45; } .bt-choose.on, .bt-choose.alone { opacity: 1; } .bt-choose.alone { box-shadow: 0 0 0 2px var(--orange); border-radius: 10px; }
  .bt .bt-tick { width: 34px; flex: none; display: grid; place-items: center; } .bt-choose.on .bt-check { background: var(--pink); border-color: var(--pink); }
  .bt-choose .bt-name { width: 104px; } .bt-choose .bt-cells { cursor: pointer; }
  .bt-cells { flex: 1; display: grid; grid-template-columns: repeat(var(--n), 1fr); gap: 2px; touch-action: pan-y; }
  .bt-cells i { font-style: normal; background: #2b2f37; border-radius: 4px; display: grid; place-items: end center; font-size: 10px; font-weight: 800; color: #101114; padding-bottom: 3px; }
  .bt-cells i.alt { background: #3a404a; }
  .bt-cells i.x { background: color-mix(in srgb, var(--c) calc(var(--v) * 100%), #2b2f37); }
  .bt-cells i.now { box-shadow: 0 0 0 1.5px #fff; }
  .bt .bt-more { width: 112px; text-align: center; color: var(--dim); font-size: 13px; font-weight: 600; box-shadow: inset 0 0 0 1.5px #343a45; border-radius: 10px; padding: 12px 6px; }
  .bt-hint { margin: 10px 0; font-size: 13px; }
  .bt-tip { background: #262b34; border: 1.5px solid var(--c); border-radius: 14px; padding: 12px 14px; margin: 2px 0 10px; }
  .bt-tip b { color: var(--c); } .bt-tip p { margin: 4px 0 6px; overflow-wrap: anywhere; -webkit-user-select: text; user-select: text; }
  .bt-fields { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; margin: 8px 0; }
  .bt .bt-fields button { background: var(--card); border-radius: 12px; padding: 10px 12px; min-width: 0; } .bt-fields b { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bt-sound { display: flex; align-items: center; background: var(--cell); border-radius: 10px; margin-bottom: 8px; }
  .bt .bt-text { flex: 1; min-width: 0; padding: 9px 12px; } .bt-text b, .bt-text small { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .bt-sound b { color: var(--c); }
  .bt-roll { display: flex; height: min(52vh, 460px); overflow-y: auto; border-radius: 10px; background: #1a1d23; touch-action: pan-y; overscroll-behavior: contain; }
  .bt-keys { width: 44px; flex: none; }
  .bt .bt-keys button { display: block; width: 100%; height: 20px; background: #d6dbe3; color: #101114; font-size: 11px; font-weight: 700; padding-left: 6px; box-shadow: inset 0 -1px #a8afba; } .bt .bt-keys .black { background: #30353e; box-shadow: none; }
  .bt-notes { position: relative; flex: 1; touch-action: pan-y; }
  .bt-notes u { position: absolute; left: 0; right: 0; height: 20px; background: rgba(0,0,0,.28); pointer-events: none; }
  .bt-notes s { position: absolute; top: 0; bottom: 0; width: calc(100% / var(--n)); border-left: 1px solid #2b2f37; pointer-events: none; } .bt-notes s:nth-of-type(4n+1) { border-color: #49505c; }
  .bt-notes s.now { background: rgba(255,255,255,.12); }
  .bt-notes i { position: absolute; height: 18px; margin-top: 1px; background: #3ee6c4; border-radius: 4px; border-right: 3px solid rgba(0,0,0,.35); }
  .bt-bg { position: fixed; inset: 0; background: rgba(0,0,0,.55); z-index: 40; display: flex; align-items: flex-end; justify-content: center; }
  .bt-bg.bt-clear { background: none; z-index: 30; }
  .bt-sheet { width: 100%; max-width: 520px; max-height: 88vh; overflow-y: auto; background: #1f232a; border-radius: 20px 20px 0 0; padding: 14px 16px calc(16px + env(safe-area-inset-bottom)); touch-action: pan-y; overscroll-behavior: contain; }
  .bt-sheet h3 { margin: 2px 2px 10px; font-size: 17px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bt .bt-item { display: block; width: 100%; padding: 13px 4px; border-radius: 10px; overflow: hidden; text-overflow: ellipsis; }
  .bt .bt-item.strong { background: var(--pink); color: #fff; padding: 14px; font-weight: 700; margin-bottom: 8px; border-radius: 14px; } .bt .bt-item.two { padding: 14px; background: #2b3039; border-radius: 14px; margin-bottom: 8px; } .bt .bt-item.two.strong { background: var(--pink); } .bt-item.two.strong small { color: #ffe1e6; } .bt-item.two b { display: block; }
  .bt .danger { color: #ff7a7a; }
  .bt .bt-field { width: 100%; background: #101114; border: 1.5px solid #343a45; border-radius: 12px; padding: 12px; margin: 4px 0 8px; font-size: 16px; resize: none; outline: none; } .bt .bt-field:focus { border-color: var(--orange); }
  .bt-label { color: var(--dim); font-size: 14px; margin: 12px 0 4px; }
  .bt-list { max-height: 48vh; overflow-y: auto; touch-action: pan-y; overscroll-behavior: contain; }
  .bt .bt-pick { display: flex; width: 100%; align-items: center; gap: 12px; background: #15171c; border-radius: 14px; padding: 10px 12px; margin-bottom: 8px; }
  .bt-pick > div { flex: 1; min-width: 0; } .bt-pick b, .bt-pick small { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bt-pick .bt-mini { width: 34%; max-width: 150px; flex: none; } .bt .bt-pick .bt-text { padding: 2px 0; }
  .bt-pick.on { box-shadow: inset 0 0 0 1.5px var(--pink); }
  .bt-put .bt-body { padding-bottom: 12px; } .bt-safe { text-align: center; margin: 0; flex-basis: 100%; } .bt-put .bt-foot { flex-wrap: wrap; }
  .bt-songs { display: grid; gap: 2px; } .bt .bt-songs .bt-pick { margin: 0; background: transparent; min-height: 60px; } .bt .bt-songs .bt-pick.on { background: var(--card); box-shadow: none; }
  .bt-letter { width: 42px; height: 42px; border-radius: 11px; flex: none; display: grid; place-items: center; font-style: normal; font-weight: 800; font-size: 18px; background: linear-gradient(140deg, #2f6f8f, #3a3f6d); }
  .bt-check.round { border-radius: 50%; font-style: normal; font-size: 14px; } .bt-pick.on .bt-check.round { background: var(--pink); border-color: var(--pink); color: #fff; }
  .bt-bad { color: #ff9a9a !important; white-space: normal !important; }
  .bt-play.wait::before { width: 14px; height: 14px; left: 11px; top: 11px; border: 2px solid #fff; border-right-color: transparent; border-radius: 50%; background: none; animation: bt-turn .8s linear infinite; } @keyframes bt-turn { to { transform: rotate(360deg); } }
  .bt .bt-where { display: flex; width: 100%; gap: 10px; align-items: center; padding: 10px 2px 2px; font-size: 14px; color: var(--dim); } .bt-where span { flex: 1; } .bt-where b { color: #fff; }
  .bt-try .bt-list { flex: 1; min-height: 120px; } .bt-try > .bt-field { flex: none; } .bt-tryfoot { flex: none; }
  .bt-check { width: 24px; height: 24px; border-radius: 7px; border: 2px solid #4a505c; display: grid; place-items: center; font: 900 13px/1 system-ui; flex: none; } .on > .bt-check { background: var(--pink); border-color: var(--pink); }
  .bt-note { background: #2b3039; border-radius: 10px; padding: 9px 12px; margin: 0 0 8px; font-size: 14px; }
  .bt-from { display: flex; align-items: center; gap: 12px; color: var(--dim); font-size: 14px; padding: 6px 0 2px; flex: none; } .bt-from span { flex: 1; } .bt-from b { color: #fff; min-width: 20px; text-align: center; } .bt .bt-from button { width: 34px; height: 34px; border-radius: 50%; background: #2d323b; color: #fff; text-align: center; font-size: 18px; }
  .bt-line { display: flex; align-items: center; gap: 14px; padding: 8px 2px; border-bottom: 1px solid #2b3039; } .bt-line > div { flex: 1; min-width: 0; } .bt .bt-line button { font-size: 14px; font-weight: 600; }
  .bt .bt-switch { display: flex; width: 100%; align-items: center; justify-content: space-between; padding: 9px 2px; }
  .bt-switch i { width: 44px; height: 26px; border-radius: 13px; background: #3a3f49; position: relative; flex: none; } .bt-switch i::after { content: ""; position: absolute; left: 3px; top: 3px; width: 20px; height: 20px; border-radius: 50%; background: #fff; transition: left .15s; } .bt-switch i.on { background: #30d158; } .bt-switch i.on::after { left: 21px; }
  .bt-slider { display: grid; grid-template-columns: 1fr auto; padding: 8px 4px; gap: 6px; } .bt-slider input { grid-column: 1 / 3; width: 100%; accent-color: var(--pink); height: 28px; }
  .bt-tryhead { display: flex; align-items: center; gap: 10px; margin-bottom: 8px; } .bt-tryhead h2 { flex: none; } .bt-tryhead span { flex: 1; text-align: right; }
  .bt-try { display: flex; flex-direction: column; box-shadow: 0 -10px 40px rgba(0,0,0,.6); max-height: 72vh; overflow: hidden; } .bt-try .bt-list { max-height: none; flex: 1 1 200px; min-height: 90px; } .bt-try .bt-go { flex: none; } .bt-try .bt-pick { cursor: pointer; } .bt-try .bt-label { margin-top: 6px; }
  .bt-toast { position: fixed; left: 50%; transform: translateX(-50%); bottom: calc(92px + env(safe-area-inset-bottom)); width: max-content; background: #343a45; padding: 11px 16px; border-radius: 12px; font-size: 14px; z-index: 60; max-width: 88vw; text-align: center; pointer-events: none; }
  @media (max-height: 520px) { .bt-try { max-height: 96vh; } .bt-row { height: 40px; } .bt-try .bt-label { display: none; } }
  .bt-wide.bt-page { display: grid; grid-template-columns: 210px minmax(340px, 5fr) minmax(520px, 8fr); gap: 0; padding: 0; height: calc(100vh - 118px); border-top: 0; }
  .bt-side { background: #15171c; padding: 14px 12px; overflow-y: auto; } .bt-side h5 { margin: 4px 10px 8px; }
  .bt .bt-side button { display: block; width: 100%; padding: 10px 12px; border-radius: 10px; font-weight: 600; font-size: 15px; } .bt .bt-side .sub { padding-left: 28px; color: #c9d0db; } .bt .bt-side .on { background: var(--pink); color: #fff; } .bt .bt-side .new { color: var(--dim); margin-top: 14px; }
  .bt-wide .bt-mid { padding: 18px 20px 30px; overflow-y: auto; } .bt-wide .bt-right { border-left: 1px solid #262a32; padding: 18px 20px; display: flex; flex-direction: column; min-height: 0; }
  .bt-wide .bt-name { width: 124px; }
  @media (min-width: 1000px) { .bt-bg:not(.bt-clear) { align-items: center; } .bt-bg:not(.bt-clear) .bt-sheet { border-radius: 20px; } body.bt-tab { padding-bottom: 0; } }
  `;

  const busy = () => asking > 0 || Boolean(document.querySelector(".bt-bg, .bt-keep"));
  // What the Plugins section plays with (plugins.js): the same context, woken by a tap, and the studio's engine.
  const audio = { wake, engine: studioEngine, get ctx() { return ctx; }, get output() { return output; } };
  return { mount, render, look, menu: pageMenu, leave, handed, studio, sounds, stop, busy, pack, toSteps, fromSong, BASE, audio };
})();

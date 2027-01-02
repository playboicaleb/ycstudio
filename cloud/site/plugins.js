// The library's Plugins section: every plugin with its presets, played right there. An instrument has its keyboard and
// goes from one preset to the next with each one sounding; an effect is heard on a voice, with and without it.
//
// A recorded preset (an SFZ and its samples) is played by this file. A mapped one (`.flmpst`, a SoundFont) is rendered
// by the studio's engine (`render_beat_with`, `render_effect` in src/app/beats.rs), as is any audio the browser does not
// read. Inlined in the library's page only (tools/cloud-site.sh).
globalThis.ycPlugins = (() => {
  const enc = encodeURIComponent;
  const esc = (s) => String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt()};`);
  const num = (n) => n.toLocaleString("en-US");
  const icon = {
    play: '<svg width="18" height="18" viewBox="0 0 18 18"><path d="M4 2l12 7-12 7z" fill="currentColor"/></svg>',
    stop: '<svg width="18" height="18"><rect x="3" y="3" width="12" height="12" rx="2" fill="currentColor"/></svg>',
    back: '<svg width="24" height="24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 5l-7 7 7 7"/></svg>',
    plus: '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>',
    bin: '<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"/></svg>',
    share: '<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 15V4M8 7.5l4-4 4 4M6 11v8h12v-8"/></svg>',
    prev: '<svg width="30" height="30" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"><path d="M19 5L9 15l10 10"/></svg>',
    next: '<svg width="30" height="30" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5l10 10-10 10"/></svg>',
    heart: '<svg width="22" height="22" viewBox="0 0 24 24"><path d="M12 21C5 15.5 2 12 2 8a5 5 0 0 1 10-2 5 5 0 0 1 10 2c0 4-3 7.5-10 13z" fill="currentColor"/></svg>',
    more: '<svg width="20" height="20" fill="currentColor"><circle cx="3" cy="10" r="2"/><circle cx="10" cy="10" r="2"/><circle cx="17" cy="10" r="2"/></svg>',
    find: '<svg width="18" height="18" fill="none" stroke="#a3acba" stroke-width="2" stroke-linecap="round"><circle cx="8" cy="8" r="5.5"/><path d="M12 12l4 4"/></svg>',
  };

  let tools; // the library page's: api, toast, sheet, item, confirm, menu(preset), add(), requests, user
  let home; // the section's element
  let view = null; // the open plugin's
  let groups = [];
  let query = "";
  const keep = (key, value) => { try { localStorage.setItem(key, value); } catch { /* full or private */ } };
  const kept = (key) => { try { return localStorage.getItem(key); } catch { return null; } };

  // ---- What the account has ----
  // A module preset's type (its HEAD) and, for a plugin's, the plugin's format and identifier (its PLUG), past the map.
  function about(bytes) {
    const at = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
    const out = { type: 0, id: null, sets: [] };
    for (let i = 0; i + 8 <= bytes.length;) {
      const end = i + 8 + at.getUint32(i + 4, true);
      if (end > bytes.length) break;
      const tag = at.getUint32(i);
      if (tag === 0x48454144) out.type = at.getUint32(i + 8, true); // HEAD
      // PRMS, PLUG and PSTA: where its knobs stand and the plugin's own state.
      if ([0x50524d53, 0x504c5547, 0x50535441].includes(tag)) out.sets.push(bytes.subarray(i, end));
      if (tag === 0x504c5547) { // PLUG
        let pos = i + 8;
        const read = () => {
          if (pos + 2 > end) return "";
          const from = pos + 2;
          pos = from + at.getUint16(pos, true);
          return pos <= end ? new TextDecoder().decode(bytes.subarray(from, pos)) : "";
        };
        const format = read(), id = read();
        if (format && id) out.id = `${format} ${id}`;
      }
      i = end;
    }
    return out;
  }
  const EFFECTS = [1001, 1009]; // a third-party effect's module, our Autotune
  async function identify(presets) {
    await ycLib.each(presets.filter((p) => p.presetHash), 3, async (p) => {
      const key = `ycPreset2:${p.presetHash}`;
      try {
        let known = JSON.parse(kept(key));
        if (!known) {
          const { type, id, sets } = about(await blob(p.presetHash));
          const sum = sets.length ? new Uint8Array(await crypto.subtle.digest("SHA-256", await new Blob(sets).arrayBuffer())) : [];
          known = { type, id, sound: [...sum.slice(0, 12)].map((b) => b.toString(16).padStart(2, "0")).join("") };
          keep(key, JSON.stringify(known));
        }
        p.identity = known.id;
        p.sound = known.sound;
        p.fx = EFFECTS.includes(known.type);
      } catch { /* stays with the instruments of its source */ }
    });
  }
  const KINDS = [["Pads", /pad|atmos|ambien/], ["Bells", /bell|campan|chime|kalimba|music ?box/], ["Bajos", /bass|bajo|808|\bsub\b|reese/], ["Leads", /lead|solo/], ["Plucks", /pluck|harp|pizz/], ["Pianos", /piano|keys|rhodes|\bep\b|wurli|organ/], ["Cuerdas", /string|cuerda|violin|cello/], ["Vientos", /brass|horn|trumpet|flute|flauta/], ["Voces", /vox|voc|choir|coro/], ["Arpegios", /arp|\bseq/]];
  const guessed = (name) => KINDS.find(([, words]) => words.test(name.toLowerCase()))?.[0] ?? "Otros";
  const COLORS = ["#7cc7ff", "#ff9a4d", "#c5a1ff", "#5fe0b5", "#ffd84d", "#ff8fb1", "#9fe06a", "#f2a6ff"];
  const LOOKS = [[/purity/, "keys", 0], [/xpand/, "mixer", 1], [/hybrid|twin|absynth|serum|synth/, "synth", 2], [/tune|melodyne/, "tune", 3], [/pro-?q|\beq/, "eq", 4], [/pro-?ds|de-?ess|vox|comp|cla/, "level", 5]];
  // As `plainPlugin` of the API.
  const plugin = (name) => String(name ?? "").normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/\b(vst ?[23]?i?|clap|au|x64|x86|(32|64) ?-?bits?)\b/g, " ").replace(/[^\p{L}\p{N}]+/gu, "") || String(name ?? "").trim().toLowerCase();
  function group(data) {
    // One plugin is one card: told by its identifier, and by its name for what does not say it (a recording from before).
    const by = new Map();
    for (const p of data.plugins) {
      const name = `${plugin(p.source)}${p.fx ? " fx" : ""}`;
      const [a, b] = [by.get(name), p.identity && by.get(p.identity)];
      const g = a ?? b ?? { key: p.identity ?? name, source: p.source, fx: !!p.fx, presets: [], names: new Map() };
      if (a && b && a !== b) {
        a.presets.push(...b.presets);
        for (const [n, c] of b.names) a.names.set(n, (a.names.get(n) ?? 0) + c);
        for (const [k, x] of by) if (x === b) by.set(k, a);
      }
      by.set(name, g);
      if (p.identity) by.set(p.identity, g);
      g.presets.push(p);
      g.names.set(p.source, (g.names.get(p.source) ?? 0) + 1);
    }
    for (const g of by.values()) g.source = [...g.names].sort((a, b) => b[1] - a[1] || a[0].length - b[0].length)[0][0];
    const left = new Map(data.skipped.map((s) => [s.source.trim().toLowerCase(), s]));
    return [...new Set(by.values())].map((g) => {
      const name = g.source === "Instalado" ? "Instalados" : g.source;
      const look = LOOKS.find(([words]) => words.test(name.toLowerCase()));
      const hue = [...name].reduce((n, c) => n + c.charCodeAt(), 0) % COLORS.length;
      const says = g.fx && { tune: "Afina la voz", eq: "Ecualiza la voz", level: "Controla la voz" }[look?.[1]];
      for (const p of g.presets) p.kind = p.category?.replace(/\s*[/\\]\s*/g, " › ") || (g.fx ? "" : guessed(p.name));
      g.presets.sort((a, b) => (b.name === "General") - (a.name === "General") || (a.kind === "Otros") - (b.kind === "Otros") || a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name, "es", { numeric: true }));
      // What is on the list twice: a map's own sound under two names, and the map of a preset that is recorded. Nothing is
      // deleted: the recording's knobs are the map's.
      g.all = g.presets;
      if (!g.fx) for (const p of g.all.filter((p) => p.presetHash && !p.starred)) {
        const twin = (o) => o !== p && !o.out && o.owner_id === p.owner_id;
        const recorded = g.all.find((o) => twin(o) && !o.presetHash && plain(o.name) === plain(p.name));
        const same = p.sound && g.all.find((o) => twin(o) && o.presetHash && o.sound === p.sound && (p.name === "General" || o.name === p.name));
        if (recorded) recorded.map = p;
        p.out = !!(recorded || same);
      }
      g.presets = g.all.filter((p) => !p.out);
      g.all.forEach((p) => (p.group = g));
      g.presets.forEach((p, i) => (p.i = i));
      return Object.assign(g, { name, says, look: look?.[1] ?? (g.fx ? "level" : "keys"), color: COLORS[look?.[2] ?? hue], skipped: left.get(g.source.trim().toLowerCase()), kinds: [...new Set(g.presets.map((p) => p.kind))] });
    }).sort((a, b) => a.fx - b.fx || b.presets.length - a.presets.length || a.name.localeCompare(b.name));
  }
  const all = () => groups.flatMap((g) => g.presets);
  const presetOf = (id) => all().find((p) => p.id === id);

  const tile = (g) => `<i class="yp-tile" style="--c:${g.color}">${esc(g.name.replace(/^FabFilter /i, "")[0]?.toUpperCase() ?? "?")}</i>`;

  // ---- Files ----
  const SAVED = "yc-plugins"; // the presets saved on this device
  async function blob(hash) {
    try {
      const hit = await (await caches.open(SAVED)).match(`/yc-blob/${hash}`);
      if (hit) return new Uint8Array(await hit.arrayBuffer());
    } catch { /* no Cache storage here */ }
    return new Uint8Array(await ycLib.getBlob(hash));
  }
  const MAIN = /^[^/]+\.(sfz|sf2|flmpst)$/i;
  const listed = new Map(); // preset id → promise of its files, the main one first
  function filesOf(p) {
    if (!listed.has(p.id)) {
      const files = tools.api(`plugins/${enc(p.id)}/files`).then((d) => d.files);
      listed.set(p.id, files);
      files.catch(() => listed.delete(p.id));
    }
    return listed.get(p.id);
  }
  async function bytesOf(p) {
    return Promise.all((await filesOf(p)).map(async (f) => ({ path: f.path, bytes: await blob(f.hash) })));
  }
  // The files of a mapped preset, then the presets of its plugin that may hold the map it only refers to.
  async function mappedFiles(p) {
    const others = p.group.all.filter((o) => o !== p && o.presetHash && o.owner_id === p.owner_id);
    const first = others.filter((o) => o.name === "General");
    const own = await bytesOf(p);
    if (!shares(own[0].bytes)) return own;
    for (const o of [...first, ...others.filter((x) => !first.includes(x))]) {
      const bytes = await blob(o.presetHash);
      if (!shares(bytes)) return [...own, { path: "mapa.flmpst", bytes }];
    }
    return own;
  }
  // `SHARED` in src/plugins/maps.rs.
  const shares = (bytes) => new TextDecoder("latin1").decode(bytes.length > 4e5 ? bytes.subarray(0, 0) : bytes).includes("YCSHARE\0");

  // ---- Playing an instrument ----
  const audio = () => ycBeats.audio;
  let bus = null;
  let live = new Set();
  function out() {
    const { ctx, output } = audio();
    if (bus?.to !== output) {
      const gain = ctx.createGain();
      gain.gain.value = 0.8;
      gain.connect(output);
      bus = { to: output, gain };
    }
    return bus.gain;
  }
  // The sample rate an OGG or a WAV says it has: an SFZ counts its frames in it, and a browser decodes to its own.
  function rateOf(b) {
    const at = new DataView(b.buffer, b.byteOffset, b.length);
    if (at.getUint32(0) === 0x52494646) return at.getUint32(24, true);
    for (let i = 26; i < Math.min(b.length - 16, 120); i++) if (b[i] === 1 && at.getUint32(i + 1) === 0x766f7262) return at.getUint32(i + 12, true);
    return 44100;
  }
  async function decode(bytes) {
    const { ctx } = audio();
    const read = (b) => new Promise((ok, no) => ctx.decodeAudioData(b.slice().buffer, ok, no)); // old Safari's form
    try {
      return await read(bytes);
    } catch {
      const wav = (await audio().engine()).audio_to_wav(bytes);
      if (!wav) throw new Error("No se pudo leer un sonido de este preset");
      return read(wav);
    }
  }
  function regionsOf(text) {
    const levels = { control: {}, global: {}, master: {}, group: {} };
    const out = [];
    for (const [, head, body] of text.replace(/^\s*\/\/.*$/gm, "").matchAll(/<(\w+)>([^<]*)/g)) {
      const said = {};
      for (const [, k, v] of body.matchAll(/([a-z_0-9]+)=(.*?)(?=\s+[a-z_0-9]+=|\s*[\r\n]|\s*$)/gi)) said[k.toLowerCase()] = v.trim();
      if (head === "region") {
        const r = { ...levels.global, ...levels.master, ...levels.group, ...said };
        if (!r.sample) continue;
        const n = (k, or) => (Number.isFinite(parseFloat(r[k])) ? parseFloat(r[k]) : or);
        const key = n("key", null);
        out.push({
          sample: `${levels.control.default_path ?? ""}${r.sample}`.replaceAll("\\", "/"),
          low: n("lokey", key ?? 0), high: n("hikey", key ?? 127), root: n("pitch_keycenter", key ?? 60), tune: n("tune", 0),
          soft: n("lovel", 0), loud: n("hivel", 127), track: n("amp_veltrack", 100) / 100, volume: n("volume", 0), release: n("ampeg_release", 0.05),
          loop: /loop_(continuous|sustain)/.test(r.loop_mode) ? [n("loop_start", 0), n("loop_end", 0)] : null, from: n("offset", 0), to: n("end", 0),
        });
      } else {
        if (head === "global") levels.master = levels.group = {};
        if (head === "master") levels.group = {};
        levels[head] = said;
      }
    }
    return out;
  }
  const players = new Map(); // preset id → promise of its player, the last ones used at the end
  function playerOf(p) {
    const known = players.get(p.id);
    players.delete(p.id);
    const player = known ?? makePlayer(p);
    players.set(p.id, player);
    player.catch(() => players.delete(p.id));
    if (players.size > 10) players.delete(players.keys().next().value);
    return player;
  }
  async function makePlayer(p) {
    const files = await filesOf(p);
    if (!/\.sfz$/i.test(files[0].path)) return enginePlayer(p, files);
    const regions = regionsOf(new TextDecoder().decode(await blob(files[0].hash)));
    const hashes = new Map(files.map((f) => [f.path.toLowerCase(), f.hash]));
    const buffers = new Map();
    const load = (r) => {
      if (!buffers.has(r.sample)) {
        const hash = hashes.get(r.sample.toLowerCase());
        const ready = (hash ? blob(hash) : Promise.reject(new Error("A este preset le falta un sonido"))).then(async (b) => ({ rate: rateOf(b), sound: await decode(b) }));
        ready.then((sound) => Object.assign(ready, { sound }), () => buffers.delete(r.sample));
        buffers.set(r.sample, ready);
      }
      return buffers.get(r.sample);
    };
    const at = (key, vel) => {
      const fits = regions.filter((r) => key >= r.low && key <= r.high);
      return fits.find((r) => vel >= r.soft && vel <= r.loud) ?? fits.at(-1);
    };
    return {
      // Its sounds near the middle first.
      async ready(keys) {
        await Promise.all(keys.map((k) => at(k, 100)).filter(Boolean).map(load));
      },
      rest: () => ycLib.each([...regions].sort((a, b) => Math.abs(a.root - 60) - Math.abs(b.root - 60)), 4, load).catch(() => {}),
      note(key, vel = 100) {
        const r = at(key, vel);
        if (!r) return null;
        const loaded = load(r);
        const play = ({ sound, rate }) => {
          const gain = 10 ** (r.volume / 20) * (1 - r.track + r.track * (vel / 127) ** 2);
          const frame = (n) => n / rate;
          const loop = r.loop && r.loop[1] > r.loop[0] && [frame(r.loop[0]), frame(r.loop[1] + 1)];
          return { sound, gain, loop, release: Math.max(0.02, r.release), speed: 2 ** ((key - r.root + r.tune / 100) / 12), from: frame(r.from), long: r.to ? frame(r.to - r.from) : undefined };
        };
        return loaded.sound ? play(loaded.sound) : loaded.then(play);
      },
    };
  }
  // Instruments that only the engine plays: a rendered sound for each key, a near one until it is made.
  async function enginePlayer(p, list) {
    const mod = await audio().engine();
    const files = p.presetHash ? await mappedFiles(p) : await Promise.all(list.map(async (f) => ({ path: f.path, bytes: await blob(f.hash) })));
    const render = async (notes) => {
      // Steps of an eighth of a second, 16 to a bar.
      const bars = Math.max(2, Math.ceil(Math.max(...notes.map(([at, long]) => at + long)) / 16));
      const json = JSON.stringify({ mode: "new", snapshot: "rack-preview", tempo: 120, bars, notes });
      const wav = mod.render_beat_with(json, new Uint8Array(), files.map((f) => f.path), files.map((f) => f.bytes));
      return wav ? decode(wav) : null;
    };
    const keys = new Map();
    const make = async (key) => {
      if (!keys.has(key)) keys.set(key, render([[0, 22, key, 0.8]]));
      return keys.get(key);
    };
    const play = (sound, speed) => sound && { sound, gain: 1, release: 0.15, speed };
    return {
      ready: async () => {},
      phrase: (notes) => render(notes.map(([at, long, key]) => [at * 8, long * 8, key, 0.8])),
      // One key each time the page is idle, so that nothing waits for them.
      async rest() {
        for (const key of [60, 66, 54, 72, 48, 78]) {
          await new Promise((ok) => setTimeout(ok, 60));
          if (view?.preset !== p) return;
          await make(key);
        }
      },
      async note(key) {
        const near = [0, 1, -1, 2, -2, 3, -3].find((d) => keys.has(key + d));
        if (near) return play(await keys.get(key + near), 2 ** (-near / 12));
        return play(await make(key), 1);
      },
    };
  }
  // Sounds what a player's `note` gave, from `at` for `long` seconds (until `off` without it).
  function sing(what, at, long) {
    const { ctx } = audio();
    const src = ctx.createBufferSource();
    src.buffer = what.sound;
    src.playbackRate.value = what.speed;
    if (what.loop) Object.assign(src, { loop: true, loopStart: what.loop[0], loopEnd: what.loop[1] });
    const amp = ctx.createGain();
    amp.gain.value = what.gain;
    src.connect(amp).connect(out());
    const start = Math.max(at, ctx.currentTime);
    if (what.loop || !what.long) src.start(start, what.from ?? 0);
    else src.start(start, what.from ?? 0, what.long);
    const voice = {
      off(when = ctx.currentTime, release = what.release) {
        amp.gain.setTargetAtTime(0, when, release / 4);
        src.stop(when + release * 1.5);
      },
    };
    src.onended = () => live.delete(voice);
    live.add(voice);
    if (long) voice.off(start + long);
    return voice;
  }
  let turn = 0; // the last thing asked to sound
  function hush() {
    turn++;
    for (const v of live) try { v.off(undefined, 0.04); } catch { /* it had ended */ }
    live = new Set();
    clearTimeout(marked.timer);
    mark(null);
  }
  const marked = { id: null, timer: 0 };
  function mark(id) {
    marked.id = id;
    for (const b of document.querySelectorAll("[data-yp-play]")) {
      const on = id !== null && b.dataset.ypPlay === id;
      if (on !== b.classList.contains("on")) {
        b.classList.toggle("on", on);
        b.innerHTML = on ? icon.stop : icon.play;
      }
    }
  }
  const PHRASES = {
    Acorde: [[0, 1.6, 60], [0, 1.6, 63], [0, 1.6, 67], [0, 1.6, 70]],
    Melodía: [60, 67, 70, 72, 70, 67, 63, 65].map((key, i) => [i * 0.25, i === 7 ? 0.7 : 0.24, key]),
  };
  async function phrase(p, how) {
    hush();
    const mine = turn;
    mark(p.id);
    const low = /baj|bass|808|\bsub/i.test(`${p.kind} ${p.name}`) ? -24 : 0;
    // The song's own notes as they are.
    const notes = Array.isArray(how) ? how : PHRASES[how].map(([at, long, key]) => [at, long, key + low]);
    const ends = Math.max(...notes.map(([at, long]) => at + long));
    try {
      const [, player] = await Promise.all([audio().wake(), playerOf(p)]);
      if (mine !== turn) return;
      let sound;
      if (player.phrase) sound = await player.phrase(notes);
      else await player.ready(notes.map((n) => n[2]));
      if (mine !== turn) return;
      const at = audio().ctx.currentTime + 0.03;
      let played = 0;
      if (sound) sing({ sound, gain: 1, speed: 1, release: 0.1 }, at), played++;
      else if (!player.phrase) for (const [when, long, key] of notes) {
        const what = await player.note(key);
        if (what) sing(what, at + when, long), played++;
      }
      if (!played) throw new Error(`${p.name} no suena aquí todavía`);
      marked.timer = setTimeout(() => mark(null), ends * 1000 + 600);
      if (view?.preset === p) player.rest();
    } catch (err) {
      if (mine !== turn) return;
      mark(null);
      tools.toast(err.message, 4000);
    }
  }

  // ---- The section ----
  const playIt = (p) => `<button class="yp-pb" data-yp-play="${esc(p.id)}" data-yp="play" aria-label="Oír ${esc(p.name)}">${icon.play}</button>`;
  // A preset that the computer recorded of a song that plays it says so for good.
  const songTag = (p) => (p.in_song ? '<b class="yp-song">Grabado en canción</b>' : "");
  const presetRow = (p, away) =>
    `<li style="--c:${p.group.color}" data-id="${esc(p.id)}">${p.group.fx ? tile(p.group) : playIt(p)}<button class="yp-t" data-yp="${away ? "go" : "pick"}" data-id="${esc(p.id)}"><span>${esc(p.name)}</span><small>${esc([away && p.group.name, p.kind, p.owner_id !== tools.user().id && `@${p.owner}`].filter(Boolean).join(" · "))}</small>${songTag(p)}</button><button class="yp-heart ${p.starred ? "on" : ""}" data-yp="star" data-id="${esc(p.id)}" aria-label="Favorito" aria-pressed="${!!p.starred}">${icon.heart}</button>${away ? "" : `<button class="yp-plus" data-yp="use" data-id="${esc(p.id)}" aria-label="Usar ${esc(p.name)} en una canción">${icon.plus}</button>`}</li>`;
  const presetsSay = (g) => `${num(g.presets.length)} ${g.presets.length === 1 ? "preset" : "presets"}`;
  // The categories the plugin itself has them in, the outermost ones; none for one that told nothing of them.
  const topOf = (kind) => kind.split(" › ")[0];
  const tops = (g) => [...new Set(g.presets.filter((p) => p.category).map((p) => topOf(p.kind)))];
  const says = (g, where = "guardadas") => {
    if (g.says) return `${g.says} · ${presetsSay(g)}`;
    const has = tops(g);
    return has.length > 3 ? `${num(has.length)} categorías ${where}` : has.length ? new Intl.ListFormat("es").format(has) : presetsSay(g);
  };
  const mine = (g) => g.all.filter((p) => p.owner_id === tools.user().id);
  const pluginRow = (g) => `<li class="yp-plug"><button class="yp-t" data-yp="open" data-key="${esc(g.key)}">${tile(g)}<div><span>${esc(g.name)}</span><small>${esc(says(g))}</small></div></button><button class="yp-plus" data-yp="about" data-key="${esc(g.key)}" aria-label="Más de ${esc(g.name)}">${icon.more}</button></li>`;
  let shelf = "Todos";
  function draw() {
    const last = presetOf(kept("ycPluginLast"));
    const stars = all().filter((p) => p.starred);
    const shared = groups.filter((g) => mine(g).length < g.all.length);
    const [play, voice] = [groups.filter((g) => !g.fx), groups.filter((g) => g.fx)];
    const shelves = ["Todos", play.length && "Instrumentos", voice.length && "Voz", stars.length && "Favoritos", shared.length && "De amigos"].filter(Boolean);
    if (!shelves.includes(shelf)) shelf = "Todos";
    const on = (name) => shelf === "Todos" || shelf === name;
    const list = (title, rows) => (rows.length ? `<h2>${title}</h2><ul class="yp-rows">${rows.join("")}</ul>` : "");
    home.innerHTML = `<label class="yp-find">${icon.find}<input id="yp-q" type="search" placeholder="Buscar plugin o preset" aria-label="Buscar plugin o preset" autocomplete="off"></label>
      <div id="yp-found"></div><div id="yp-base">
      ${shelves.length > 2 ? `<nav class="yp-chips" aria-label="Cuáles">${shelves.map((x) => `<button class="yp-pill ${x === shelf ? "on" : ""}" data-yp="shelf" data-shelf="${x}">${x}</button>`).join("")}</nav>` : ""}
      <div id="yp-asked"></div>
      ${on("Instrumentos") ? list("Instrumentos", play.map(pluginRow)) : ""}
      ${on("Voz") ? list("Voz y efectos", voice.map(pluginRow)) : ""}
      ${shelf === "Favoritos" ? list("Favoritos", stars.map((p) => presetRow(p, true))) : ""}
      ${shelf === "De amigos" ? list("De amigos", shared.map(pluginRow)) : ""}
      ${groups.length ? "" : '<p class="yp-dim yp-none">Aquí salen los plugins que traigas de tu Mac, con las categorías que escojas.</p>'}
      ${shelf === "Todos" && last ? list("Sigue donde ibas", [presetRow(last, true)]) : ""}
      <button class="yp-more" data-yp="fromMac">${icon.plus} Agregar desde mi Mac</button><button class="yp-link" id="yp-add">Otras formas de agregar</button>
      <div id="yp-mine"></div></div>`;
    const input = home.querySelector("#yp-q");
    input.value = query;
    input.addEventListener("input", () => { query = input.value; search(); });
    home.querySelector("#yp-add").addEventListener("click", tools.add);
    tools.requests(home.querySelector("#yp-asked"), home.querySelector("#yp-mine"));
    search();
    mark(marked.id);
  }
  const plain = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  function search() {
    const words = plain(query).split(/\s+/).filter(Boolean);
    home.querySelector("#yp-base").classList.toggle("hidden", words.length > 0);
    const found = home.querySelector("#yp-found");
    if (!words.length) return found.replaceChildren();
    const hits = all().filter((p) => { const t = plain(`${p.name} ${p.kind} ${p.group.name} ${p.group.look === "tune" ? "autotune" : ""}`); return words.every((w) => t.includes(w)); });
    const named = groups.filter((g) => words.every((w) => plain(g.name).includes(w)));
    found.innerHTML = `${named.length ? `<h2>Plugins</h2><ul class="yp-rows">${named.map(pluginRow).join("")}</ul>` : ""}<h2>${hits.length ? `${num(hits.length)} ${hits.length === 1 ? "preset" : "presets"}` : "Ningún preset se llama así"}</h2><ul class="yp-rows">${hits.slice(0, 60).map((p) => presetRow(p, true)).join("")}</ul>${hits.length > 60 ? '<p class="yp-dim">Salen los primeros 60. Escribe algo más para afinar.</p>' : ""}`;
    mark(marked.id);
  }

  // ---- A plugin ----
  const auto = () => (["Nada", "Acorde", "Melodía"].includes(kept("ycPluginAuto")) ? kept("ycPluginAuto") : "Melodía");
  function open(g, preset = null) {
    hush();
    const last = presetOf(kept("ycPluginLast"));
    const root = document.createElement("div");
    root.className = "yp";
    root.style.setProperty("--c", g.color);
    document.body.append(root);
    document.body.classList.add("yp-open");
    view = { g, root, preset: preset ?? (last?.group === g ? last : g.presets[0]), kind: "Todas", find: "", shown: 60, octave: 4, wet: true };
    root.addEventListener("click", act);
    if (!tools.pane) history.pushState({ yp: 1 }, "");
    if (g.fx) effect();
    else {
      instrument();
      choose(view.preset, !!preset);
    }
  }
  function shut() {
    if (!view) return;
    hush();
    voiceStop();
    down.clear();
    view.root.remove();
    view = null;
    document.body.classList.remove("yp-open");
    ycBeats.stop();
    draw();
  }
  const leave = () => (tools.pane || !history.state?.yp ? shut() : history.back());
  addEventListener("popstate", shut);

  const inKind = (kind) => {
    const of = view.g.presets;
    if (kind === "Todas") return of;
    if (kind === "Favoritos") return of.filter((p) => p.starred);
    return of.filter((p) => p.kind === kind || p.kind.startsWith(`${kind} › `));
  };
  // What the list shows: of the category, what is looked for.
  function shownNow() {
    const words = plain(view.find).split(/\s+/).filter(Boolean);
    return inKind(view.kind).filter((p) => { const t = plain(`${p.name} ${p.kind}`); return words.every((w) => t.includes(w)); });
  }
  function bar() {
    const { preset } = view;
    return `<div class="yp-bar"><button class="yp-ic" data-yp="leave" aria-label="Volver">${icon.back}</button><span></span>${(preset.map ?? preset).presetHash && !tools.pane ? '<button class="yp-pill" data-yp="knobs">Perillas</button>' : ""}<button class="yp-ic" data-yp="menu" aria-label="Más">${icon.more}</button></div>`;
  }
  function head() {
    const { g } = view;
    return `<div class="yp-head">${tile(g)}<div><h1>${esc(g.name)}</h1><small>${esc(says(g, "en tu nube"))}</small></div></div>
      <div class="yp-do"><button class="yp-main" data-yp="use">Usar en una canción</button>${mine(g).length ? `<button class="yp-ic yp-bin yp-give" data-yp="share" aria-label="Compartir ${esc(g.name)}">${icon.share}</button><button class="yp-ic yp-bin" data-yp="remove" aria-label="Borrar ${esc(g.name)}">${icon.bin}</button>` : ""}</div>`;
  }
  const nowBox = () => `<div class="yp-now"><button data-yp="prev" aria-label="Preset anterior">${icon.prev}</button><div aria-live="polite"><h2></h2><p></p><small></small></div><button data-yp="next" aria-label="Preset siguiente">${icon.next}</button></div>`;
  // The categories to pick from, and those in the one that is picked.
  function chips() {
    const { g, kind, root } = view;
    const line = (list, on) => list.map((k) => `<button class="yp-pill ${k === on ? "on" : ""}" data-yp="kind" data-kind="${esc(k)}">${esc(k.split(" › ").at(-1))}</button>`).join("");
    const top = topOf(kind);
    const all = [...new Set(g.kinds.map(topOf))];
    const inside = g.kinds.filter((k) => k.startsWith(`${top} › `));
    const left = g.skipped?.count;
    const [first, second] = root.querySelectorAll(".yp-chips");
    first.innerHTML = line(["Todas", ...(g.presets.some((p) => p.starred) ? ["Favoritos"] : []), ...(all.length > 1 ? all : [])], top) + (left ? `<button class="yp-pill" data-yp="skipped">Fuera ${num(left)}</button>` : "");
    second.innerHTML = line(inside, kind);
    second.classList.toggle("hidden", !inside.length);
    first.querySelector(".on")?.scrollIntoView({ block: "nearest", inline: "center" });
  }
  const KEYS = "ycPluginKeys";
  function instrument() {
    const { g, root } = view;
    root.innerHTML = `<div class="yp-in">${bar()}
      <div class="yp-list">${head()}
      <label class="yp-find">${icon.find}<input type="search" placeholder="Buscar en ${esc(g.name)}" aria-label="Buscar en ${esc(g.name)}" autocomplete="off" value="${esc(view.find)}"></label>
      <nav class="yp-chips" aria-label="Categorías"></nav><nav class="yp-chips in" aria-label="Categorías adentro"></nav>
      <div class="yp-of"><h2></h2><small></small></div><ul class="yp-rows"></ul><p class="yp-dim"></p>
      <button class="yp-more" data-yp="fromMac">${icon.plus} Agregar más categorías</button>${tools.one?.() ? `<button class="yp-more" data-yp="oneFromMac">Mapear un preset individual</button>` : ""}</div>
      <div class="yp-foot">${nowBox()}<div class="yp-tools"><button class="yp-pill" data-yp="keys" aria-expanded="false">Teclado</button><button class="yp-oct" data-yp="down" aria-label="Octava abajo">−</button><span></span><button class="yp-oct" data-yp="up" aria-label="Octava arriba">+</button></div><div class="yp-kb"></div></div></div>`;
    const list = root.querySelector(".yp-list");
    list.addEventListener("scroll", () => {
      if (list.scrollTop + list.clientHeight > list.scrollHeight - 600 && view.shown < shownNow().length) {
        view.shown += 60;
        rows();
      }
    });
    root.querySelector(".yp-find input").addEventListener("input", (e) => { Object.assign(view, { find: e.target.value, shown: 60 }); rows(); });
    keys();
    keyboard();
    chips();
    rows();
    now();
  }
  function keys() {
    const on = kept(KEYS) !== "no";
    view.root.querySelector(".yp-in").classList.toggle("nokeys", !on);
    const b = view.root.querySelector('[data-yp="keys"]');
    b.classList.toggle("on", on);
    b.setAttribute("aria-expanded", String(on));
  }
  function rows() {
    const list = shownNow();
    view.root.querySelector(".yp-list ul").innerHTML = list.slice(0, view.shown).map((p) => presetRow(p)).join("");
    view.root.querySelector(".yp-of h2").textContent = view.kind === "Todas" ? "Todos los presets" : view.kind;
    view.root.querySelector(".yp-of small").textContent = `${num(list.length)} ${list.length === 1 ? "preset" : "presets"}`;
    view.root.querySelector(".yp-list p").textContent = list.length ? "" : view.find ? "Ninguno se llama así." : "Toca el corazón de un preset para tenerlo aquí.";
    mark(marked.id);
    now();
  }
  function now() {
    const { preset, g, root } = view;
    const list = shownNow();
    const at = list.indexOf(preset);
    root.querySelector(".yp-now h2").innerHTML = esc(preset.name) + songTag(preset);
    root.querySelector(".yp-now small").textContent = ycLib.likeness(preset);
    root.querySelector(".yp-now p").textContent = [preset.kind, at < 0 ? presetsSay(g) : `${num(at + 1)} de ${num(list.length)}`].filter(Boolean).join(" · ");
    for (const li of root.querySelectorAll(".yp-list li")) li.classList.toggle("on", li.dataset.id === preset.id);
  }
  function choose(p, sound = true) {
    view.preset = p;
    keep("ycPluginLast", p.id);
    if (view.g.fx) return effect(true);
    const list = shownNow();
    const at = list.indexOf(p);
    if (at >= view.shown) {
      view.shown = at + 30;
      rows();
    } else now();
    const box = view.root.querySelector(".yp-list");
    const li = box.querySelector("li.on");
    if (li) {
      const [a, b] = [li.getBoundingClientRect(), box.getBoundingClientRect()];
      if (a.top < b.top || a.bottom > b.bottom) box.scrollTop += a.top - b.top - b.height / 2 + 28;
    }
    if (sound && auto() !== "Nada") phrase(p, auto());
    else {
      hush();
      playerOf(p).then((player) => view?.preset === p && audio().ctx && player.rest(), () => {});
    }
    // The ones beside it, so that going on does not wait.
    clearTimeout(view.ahead);
    view.ahead = setTimeout(() => {
      for (const near of [list[at + 1], list[at - 1]]) if (near && !near.presetHash && audio().ctx) playerOf(near).then((player) => player.ready([60, 67, 72]), () => {});
    }, 500);
  }
  function step(by) {
    const list = shownNow();
    if (!list.length) return;
    const at = list.indexOf(view.preset);
    choose(list[at < 0 ? 0 : (at + by + list.length) % list.length]);
  }

  // The keyboard: touches slide from key to key, and the computer's A, S, D... play too.
  const down = new Map();
  let lowest = 60;
  function keyboard() {
    const box = view.root.querySelector(".yp-kb");
    const wide = innerWidth >= 860 ? 21 : 10;
    const steps = [0, 2, 4, 5, 7, 9, 11];
    lowest = (view.octave + 1) * 12;
    const key = (i) => lowest + steps[i % 7] + 12 * Math.floor(i / 7);
    view.root.querySelector(".yp-tools span").textContent = `C${view.octave}`;
    let html = "";
    for (let i = 0; i < wide; i++) html += `<div class="w" data-key="${key(i)}">${i % 7 ? "" : `C${view.octave + i / 7}`}</div>`;
    for (let i = 0; i < wide - 1; i++) if (![2, 6].includes(i % 7)) html += `<div class="b" data-key="${key(i) + 1}" style="width:${62 / wide}%;left:${((i + 1) * 100) / wide - 31 / wide}%"></div>`;
    box.innerHTML = html;
    box.dataset.wide = wide;
    const under = (e) => { const k = document.elementFromPoint(e.clientX, e.clientY)?.closest?.(".yp-kb [data-key]"); return k && Number(k.dataset.key); };
    box.onpointerdown = (e) => {
      e.preventDefault();
      box.setPointerCapture(e.pointerId);
      press(e.pointerId, under(e));
    };
    box.onpointermove = (e) => down.has(e.pointerId) && press(e.pointerId, under(e));
    box.onpointerup = box.onpointercancel = (e) => release(e.pointerId);
  }
  function lit(key, on) {
    view?.root.querySelector(`.yp-kb [data-key="${key}"]`)?.classList.toggle("d", on);
  }
  async function press(finger, key) {
    const was = down.get(finger);
    if (was?.key === key) return;
    if (was) release(finger);
    const held = { key, on: true };
    down.set(finger, held);
    if (key == null) return;
    if (marked.id) hush();
    lit(key, true);
    try {
      const woken = audio().ctx?.state === "running" ? null : audio().wake();
      const [, player] = await Promise.all([woken, playerOf(view.preset)]);
      let what = player.note(key);
      if (what?.then) what = await what; // not awaited when it is here: it sounds at once
      if (!held.on || !view) return;
      if (what) held.voice = sing(what, 0);
    } catch (err) {
      tools.toast(err.message, 4000);
    }
  }
  function release(finger) {
    const held = down.get(finger);
    if (!held) return;
    held.on = false;
    held.voice?.off();
    down.delete(finger);
    lit(held.key, false);
  }
  const TYPED = "awsedftgyhujkolp";
  const busy = (e) => !view || e.metaKey || e.ctrlKey || e.altKey || e.target.matches?.("input, textarea, select") || document.querySelector(".sheet-bg");
  addEventListener("keydown", (e) => {
    if (busy(e)) return;
    const by = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key];
    if (by) {
      e.preventDefault();
      return step(by);
    }
    if (e.key === "Escape") return leave();
    const at = TYPED.indexOf(e.key.toLowerCase());
    if (at >= 0 && e.key.length === 1 && !e.repeat && !view.g.fx) press(`k${at}`, lowest + at);
  });
  addEventListener("keyup", (e) => release(`k${TYPED.indexOf(e.key.toLowerCase())}`));
  addEventListener("blur", () => { for (const finger of [...down.keys()]) release(finger); });
  addEventListener("resize", () => {
    const box = view?.root.querySelector(".yp-kb");
    if (box && Number(box.dataset.wide) !== (innerWidth >= 860 ? 21 : 10)) keyboard();
  });

  // ---- An effect, on a voice ----
  const RATE = 44100;
  const voices = { made: null, mine: null, song: null }; // { sound: Float32Array at RATE, wav, says }
  let from = "made";
  let round = null; // what sounds: { dry, wet, sources }
  const through = new Map(); // "preset voice" → promise of { sound, buffer }
  function wavOf(sound) {
    const out = new DataView(new ArrayBuffer(44 + sound.length * 2));
    const text = (at, s) => [...s].forEach((c, i) => out.setUint8(at + i, c.charCodeAt()));
    text(0, "RIFF"); out.setUint32(4, 36 + sound.length * 2, true); text(8, "WAVEfmt "); out.setUint32(16, 16, true);
    out.setUint16(20, 1, true); out.setUint16(22, 1, true); out.setUint32(24, RATE, true); out.setUint32(28, RATE * 2, true);
    out.setUint16(32, 2, true); out.setUint16(34, 16, true); text(36, "data"); out.setUint32(40, sound.length * 2, true);
    sound.forEach((x, i) => out.setInt16(44 + i * 2, Math.max(-1, Math.min(1, x)) * 32767, true));
    return new Uint8Array(out.buffer);
  }
  const offline = (seconds) => new (window.OfflineAudioContext || window.webkitOfflineAudioContext)(1, Math.ceil(seconds * RATE), RATE);
  const rendered = (ctx) => new Promise((ok) => { ctx.oncomplete = (e) => ok(e.renderedBuffer.getChannelData(0)); ctx.startRendering(); });
  // `buffer`'s loudest ten seconds, in mono and at one level.
  async function voiceOf(buffer, says) {
    const long = Math.min(10, buffer.duration);
    const x = buffer.getChannelData(0);
    const block = Math.floor(buffer.sampleRate / 10);
    const loud = [];
    for (let i = 0; i + block <= x.length; i += block) { let s = 0; for (let j = i; j < i + block; j += 4) s += x[j] * x[j]; loud.push(s); }
    const span = Math.floor(long * 10);
    let sum = loud.slice(0, span).reduce((a, b) => a + b, 0), best = [sum, 0];
    for (let i = span; i < loud.length; i++) { sum += loud[i] - loud[i - span]; if (sum > best[0]) best = [sum, i - span + 1]; }
    const ctx = offline(long);
    const src = ctx.createBufferSource();
    src.buffer = buffer;
    src.connect(ctx.destination);
    src.start(0, best[1] / 10);
    const sound = Float32Array.from(await rendered(ctx));
    const peak = sound.reduce((m, v) => Math.max(m, Math.abs(v)), 0);
    if (peak < 0.002) throw new Error("No se oye nada en ese audio");
    for (let i = 0; i < sound.length; i++) sound[i] *= 0.7 / peak;
    return { sound, wav: wavOf(sound), says };
  }
  // A sung line made here, a little out of tune and with its esses, for whoever has no voice at hand.
  async function madeVoice() {
    const line = [[60, -38, 0.5], [63, 45, 0.5], [65, -42, 0.4], [67, 35, 0.9], [65, 48, 0.35], [63, -36, 0.45], [60, 30, 1]];
    const ctx = offline(line.reduce((n, l) => n + l[2], 0.4));
    const hz = (m) => 440 * 2 ** ((m - 69) / 12);
    const voice = ctx.createOscillator(), env = ctx.createGain();
    voice.type = "sawtooth";
    env.gain.value = 0;
    for (const [f, q, a] of [[650, 6, 1], [1080, 9, 0.7], [2600, 10, 0.35]]) {
      const band = ctx.createBiquadFilter(), gain = ctx.createGain();
      band.type = "bandpass"; band.frequency.value = f; band.Q.value = q; gain.gain.value = a * 2;
      voice.connect(band).connect(gain).connect(env);
    }
    env.connect(ctx.destination);
    let t = 0.15;
    line.forEach(([note, off, long], i) => {
      voice.frequency.setTargetAtTime(hz(note - 12 + off / 100), t, 0.05);
      for (let x = 0.2; x < long; x += 0.09) voice.frequency.setTargetAtTime(hz(note - 12 + (off + Math.sin(x * 35) * 22) / 100), t + x, 0.03);
      env.gain.setTargetAtTime(0.8, t + 0.03, 0.02);
      env.gain.setTargetAtTime(0.05, t + long - 0.08, 0.03);
      if (i % 2 === 0) {
        const ess = ctx.createBufferSource(), high = ctx.createBiquadFilter(), gain = ctx.createGain();
        const noise = ctx.createBuffer(1, RATE * 0.14, RATE);
        noise.getChannelData(0).forEach((_, j, a) => { a[j] = (Math.random() * 2 - 1) * Math.sin((Math.PI * j) / a.length); });
        ess.buffer = noise; high.type = "highpass"; high.frequency.value = 5500; gain.gain.value = 0.5;
        ess.connect(high).connect(gain).connect(ctx.destination);
        ess.start(Math.max(0, t - 0.1));
      }
      t += long;
    });
    voice.start();
    return voiceOf(await rendered(ctx).then((x) => { const b = ctx.createBuffer(1, x.length, RATE); b.getChannelData(0).set(x); return b; }), "Voz de ejemplo");
  }
  async function wetOf(p, name) {
    const voice = voices[name] ??= await madeVoice();
    const key = `${p.id} ${name}`;
    if (!through.has(key)) {
      const made = (async () => {
        const [mod, files] = await Promise.all([audio().engine(), p.modules ? mapsOf(p) : mappedFiles(p)]);
        await new Promise((ok) => setTimeout(ok, 30)); // the page draws that it is working first
        const bytes = files.map((f) => f.bytes);
        const wav = p.modules ? mod.render_voice(p.modules, bytes, voice.wav, 0, true) : mod.render_effect(bytes, voice.wav);
        if (!wav) throw new Error(`${p.name} no se puede probar aquí todavía`);
        const buffer = await decode(wav);
        const mono = Float32Array.from(buffer.getChannelData(0));
        return { voice, buffer, sound: mono, rate: buffer.sampleRate };
      })();
      through.set(key, made);
      made.catch(() => through.delete(key));
      if (through.size > 8) through.delete(through.keys().next().value);
    }
    return through.get(key);
  }
  // The maps of the plugins in voice preset `p`, which only names them: the user's own, one for each plugin.
  async function mapsOf(p) {
    if (!p.modules.some((m) => shares(Uint8Array.from(atob(m), (c) => c.charCodeAt(0))))) return [];
    const maps = [];
    for (const g of groups.filter((g) => g.fx)) for (const o of g.presets.filter((o) => o.presetHash)) {
      const bytes = await blob(o.presetHash);
      if (shares(bytes)) continue;
      maps.push({ bytes });
      break;
    }
    return maps;
  }
  // The voice through `p`, over and over: whether it still was the last thing asked.
  async function hear(p) {
    hush();
    voiceStop();
    const mine = turn;
    const [, made] = await Promise.all([audio().wake(), wetOf(p, from)]);
    if (mine !== turn) return false;
    const src = audio().ctx.createBufferSource();
    Object.assign(src, { buffer: made.buffer, loop: true });
    src.connect(out());
    src.start();
    round = { sources: [src] };
    return true;
  }
  function voiceStop() {
    turn++;
    if (round) for (const s of round.sources) try { s.stop(); } catch { /* it had ended */ }
    round = null;
  }
  async function voicePlay() {
    voiceStop();
    const mine = turn, p = view.preset;
    view.working = true;
    effect();
    try {
      const [, made] = await Promise.all([audio().wake(), wetOf(p, from)]);
      if (mine !== turn || view?.preset !== p) return;
      const { ctx } = audio();
      const dry = await decode(made.voice.wav);
      if (mine !== turn || !view) return;
      const at = ctx.currentTime + 0.05, long = Math.min(dry.duration, made.buffer.duration);
      const [plain, wet] = [dry, made.buffer].map((buffer) => {
        const src = ctx.createBufferSource(), gain = ctx.createGain();
        Object.assign(src, { buffer, loop: true, loopEnd: long });
        src.connect(gain).connect(out());
        src.start(at);
        return { src, gain };
      });
      round = { sources: [plain.src, wet.src], plain: plain.gain, wet: wet.gain };
      plain.gain.gain.value = view.wet ? 0 : 1;
      wet.gain.gain.value = view.wet ? 1 : 0;
      view.made = made;
    } catch (err) {
      if (mine !== turn) return;
      tools.toast(err.message, 5000);
    } finally {
      if (mine === turn && view) {
        view.working = false;
        effect();
      }
    }
  }
  // `sound`: another preset was picked, so it plays.
  function effect(sound = false) {
    const { g, root, preset } = view;
    if (sound) view.made = null;
    const source = (id, title, says) => `<button data-yp="voice" data-from="${id}" class="${from === id ? "on" : ""}">${title}<small>${esc(says)}</small></button>`;
    root.innerHTML = `<div class="yp-in fx">${bar()}<div class="yp-fx">${head()}${g.presets.length > 1 ? nowBox() : ""}${picture()}
      <div class="yp-ab"><button data-yp="dry" class="${view.wet ? "" : "on"}">Sin efecto</button><button data-yp="wet" class="${view.wet ? "on" : ""}">Con efecto</button></div>
      <h2>Pruébalo con</h2><div class="yp-from">${source("mine", "Tu voz", voices.mine ? "Tocar para grabar otra" : "Graba 10 segundos")}${source("song", "Una canción", voices.song?.says ?? "Escoge la pista de voz")}${source("made", "Voz de ejemplo", "Hecha por computadora")}</div></div>
      <div class="yp-foot"><div class="yp-tools tall"><button class="yp-pb ${round || view.working ? "on" : ""}" data-yp="sing" aria-label="Oír la voz">${round || view.working ? icon.stop : icon.play}</button><small>${view.working ? "Preparando…" : round ? "Suena en bucle" : "Oír la voz"}</small></div></div></div>`;
    const list = g.presets;
    if (list.length > 1) {
      root.querySelector(".yp-now h2").innerHTML = esc(preset.name) + songTag(preset);
      root.querySelector(".yp-now small").textContent = ycLib.likeness(preset);
      root.querySelector(".yp-now p").textContent = `${num(preset.i + 1)} de ${num(list.length)}`;
    }
    if (sound) voicePlay();
  }

  // ---- What the effect does, measured from the voice that sounds ----
  const line = (points) => points.map(([x, y], i) => `${i && points[i - 1] ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`).join("");
  function picture() {
    const { made, wet, g } = view;
    const svg = (inside) => `<svg class="yp-scr" viewBox="0 0 600 220" preserveAspectRatio="none" role="img" aria-label="Lo que hace el efecto">${inside}</svg>`;
    const stroke = 'fill="none" vector-effect="non-scaling-stroke" stroke-linejoin="round" stroke-linecap="round"';
    if (!made) return `<div class="yp-scr yp-wait"><small>${view.working ? "Preparando la voz…" : "Toca ▶ para oírlo y ver lo que hace"}</small></div>`;
    made.seen ??= { tune: () => pitches(made), eq: () => curve(made), level: () => levels(made) }[g.look === "tune" || g.look === "eq" ? g.look : "level"]();
    return svg(made.seen(wet, stroke));
  }
  function pitches({ voice, sound, rate }) {
    const track = (x, sr) => {
      const skip = Math.max(1, Math.round(sr / 11025)), hz = sr / skip, n = Math.floor(x.length / skip);
      const low = Float32Array.from({ length: n }, (_, i) => { let s = 0; for (let j = 0; j < skip; j++) s += x[i * skip + j]; return s / skip; });
      const out = [];
      for (let at = 0; at + 768 < n; at += Math.round(hz / 50)) {
        let power = 0;
        for (let i = 0; i < 512; i++) power += low[at + i] ** 2;
        let best = [0, 0];
        const [a, b] = [Math.floor(hz / 700), Math.ceil(hz / 75)];
        const like = [];
        for (let lag = a; lag <= b; lag++) {
          let s = 0, e = 0;
          for (let i = 0; i < 512; i++) { s += low[at + i] * low[at + i + lag]; e += low[at + i + lag] ** 2; }
          like[lag] = s / Math.sqrt(power * e || 1);
          if (like[lag] > best[0] * 1.02) best = [like[lag], lag];
        }
        const lag = best[1], [l, m, r] = [like[lag - 1] ?? 0, like[lag], like[lag + 1] ?? 0];
        const fine = lag + (l - r) / (2 * (l - 2 * m + r) || 1);
        out.push(power > 0.05 && best[0] > 0.8 ? 69 + 12 * Math.log2(hz / fine / 440) : null);
      }
      // One frame far from its neighbours is the detector's slip, not the singer's.
      return out.map((v, i) => {
        const near = out.slice(Math.max(0, i - 6), i + 7).filter((n) => n !== null).sort((x, y) => x - y);
        return v === null || Math.abs(v - near[near.length >> 1]) > 5 ? null : v;
      });
    };
    const [a, b] = [track(voice.sound, RATE), track(sound, rate)];
    const known = a.filter((v) => v !== null).sort((x, y) => x - y);
    if (!known.length) return levels({ voice, sound });
    const [low, high] = [known[Math.floor(known.length * 0.03)] - 1.5, known[Math.floor(known.length * 0.97)] + 1.5];
    const y = (v) => 210 - ((Math.max(low, Math.min(high, v)) - low) / (high - low)) * 200;
    const path = (t) => t.map((v, i) => (v === null ? null : [(i / a.length) * 600, y(v)]));
    const draw = (points) => { let d = ""; points.forEach((p, i) => { if (p) d += `${points[i - 1] ? "L" : "M"}${p[0].toFixed(1)} ${p[1].toFixed(1)}`; }); return d; };
    const [plain, tuned] = [draw(path(a)), draw(path(b))];
    let grid = "";
    for (let n = Math.ceil(low); n <= high; n++) grid += `<path d="M0 ${y(n)}H600" stroke="#2b303a" vector-effect="non-scaling-stroke"/>`;
    return (wet, stroke) => `${grid}<path d="${plain}" ${stroke} stroke="${wet ? "#7a8496" : "#fff"}" stroke-width="3"/>${wet ? `<path d="${tuned}" ${stroke} stroke="var(--c)" stroke-width="4"/>` : ""}`;
  }
  // How much louder or softer each part of the sound came out, low to high.
  function curve({ voice, sound, rate }) {
    const N = 2048;
    const bands = (x, sr) => {
      const sum = new Float64Array(48);
      const count = new Float64Array(48);
      for (let at = 0; at + N <= x.length; at += N * 2) {
        const re = Float64Array.from({ length: N }, (_, i) => x[at + i] * (0.5 - 0.5 * Math.cos((2 * Math.PI * i) / N))), im = new Float64Array(N);
        for (let i = 1, j = 0; i < N; i++) { let bit = N >> 1; for (; j & bit; bit >>= 1) j ^= bit; j ^= bit; if (i < j) [re[i], re[j]] = [re[j], re[i]]; }
        for (let len = 2; len <= N; len *= 2) for (let i = 0; i < N; i += len) for (let k = 0; k < len / 2; k++) {
          const w = (-2 * Math.PI * k) / len, c = Math.cos(w), s = Math.sin(w), p = i + k, q = p + len / 2;
          const [a, b] = [re[q] * c - im[q] * s, re[q] * s + im[q] * c];
          re[q] = re[p] - a; im[q] = im[p] - b; re[p] += a; im[p] += b;
        }
        for (let i = 2; i < N / 2; i++) {
          const band = Math.floor((Math.log2((i * sr) / N / 40) / Math.log2(500)) * 48); // 40 Hz to 20 kHz
          if (band >= 0 && band < 48) { sum[band] += re[i] ** 2 + im[i] ** 2; count[band]++; }
        }
      }
      return sum.map((s, i) => (count[i] ? s / count[i] : NaN));
    };
    const [a, b] = [bands(voice.sound, RATE), bands(sound, rate)];
    const top = Math.max(...a.filter((v) => v > 0));
    let last = 0;
    const db = [...a].map((v, i) => (v > top * 1e-7 && b[i] >= 0 ? (last = 10 * Math.log10((b[i] + top * 1e-10) / v)) : last));
    const y = (v) => 110 - (Math.max(-18, Math.min(18, v)) / 18) * 100;
    const path = line(db.map((v, i) => [(i / 47) * 600, y((v + (db[i - 1] ?? v) + (db[i + 1] ?? v)) / 3)]));
    const grid = [-12, -6, 0, 6, 12].map((v) => `<path d="M0 ${y(v)}H600" stroke="#2b303a" vector-effect="non-scaling-stroke"/>`).join("");
    return (wet, stroke) => (wet ? `${grid}<path d="${path}V220H0z" fill="var(--c)" opacity=".18"/><path d="${path}" ${stroke} stroke="var(--c)" stroke-width="4"/>` : `${grid}<path d="M0 110H600" ${stroke} stroke="#fff" stroke-width="4"/>`);
  }
  function levels({ voice, sound }) {
    const bars = (x) => Array.from({ length: 90 }, (_, i) => { let m = 0; for (let j = Math.floor((i * x.length) / 90); j < Math.floor(((i + 1) * x.length) / 90); j++) m = Math.max(m, Math.abs(x[j])); return m; });
    const [a, b] = [bars(voice.sound), bars(sound)];
    const top = Math.max(...a, ...b) || 1;
    const draw = (v, fill) => v.map((h, i) => { const tall = Math.max(2, (h / top) * 200); return `<rect x="${(i * 6.66).toFixed(1)}" y="${(110 - tall / 2).toFixed(1)}" width="4.4" height="${tall.toFixed(1)}" fill="${fill}"/>`; }).join("");
    const [plain, bright, wetBars] = [draw(a, "#444b58"), draw(a, "#fff"), draw(b, "var(--c)")];
    return (wet) => (wet ? plain + wetBars : bright);
  }

  // Ten seconds of the user's voice, as it is: the phone's own clean-up would hide what an effect does.
  function record() {
    voiceStop();
    if (!navigator.mediaDevices?.getUserMedia || !window.MediaRecorder) return tools.toast("Este navegador no deja grabar aquí", 4000);
    let stream, recorder, timer;
    const end = () => {
      clearInterval(timer);
      if (recorder?.state === "recording") recorder.stop();
      else stream?.getTracks().forEach((t) => t.stop());
    };
    tools.sheet("Tu voz", (box, close) => {
      const says = document.createElement("p");
      says.className = "yp-count";
      says.textContent = "…";
      box.append(says);
      let keepIt = false;
      tools.item(box, "Listo", () => { keepIt = true; end(); });
      tools.item(box, "Cancelar", () => { end(); close(); });
      navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false } }).then((s) => {
        stream = s;
        if (!box.isConnected) return end();
        const parts = [];
        recorder = new MediaRecorder(stream);
        recorder.ondataavailable = (e) => parts.push(e.data);
        recorder.onstop = async () => {
          stream.getTracks().forEach((t) => t.stop());
          if (!keepIt || !box.isConnected) return;
          close();
          try {
            await audio().wake();
            voices.mine = await voiceOf(await decode(new Uint8Array(await new Blob(parts).arrayBuffer())), "Tu voz");
            use("mine");
          } catch (err) {
            tools.toast(err.message, 4000);
          }
        };
        recorder.start();
        let left = 10;
        says.textContent = `Canta o habla: ${left}`;
        timer = setInterval(() => {
          left--;
          if (!box.isConnected) return end();
          says.textContent = `Canta o habla: ${left}`;
          if (left <= 0) { keepIt = true; end(); }
        }, 1000);
      }, () => { close(); tools.toast("Falta el permiso del micrófono", 4000); });
    });
  }
  function use(name) {
    from = name;
    for (const key of [...through.keys()]) if (name !== "made" && key.endsWith(` ${name}`)) through.delete(key);
    if (!view) return tools.voiced?.();
    view.made = null;
    voicePlay();
  }
  // The user's songs, folder by folder.
  function songs(title, first, pick, folder = null) {
    tools.api(`library${folder ? `?folder=${enc(folder)}` : ""}`).then((d) => tools.sheet(title, (box, close) => {
      if (!folder) for (const [label, go] of first) tools.item(box, label, () => { close(); go(); });
      const list = document.createElement("div");
      list.className = "pick";
      for (const f of d.folders) tools.item(list, `📁  ${f.name}`, () => { close(); songs(title, first, pick, f.id); });
      for (const s of [...d.songs].sort((a, b) => b.updated - a.updated)) tools.item(list, `🎵  ${s.name}`, () => { close(); pick(s); });
      box.append(list);
      if (folder) tools.item(box, "‹  Atrás", () => { close(); songs(title, first, pick); });
      tools.item(box, "Cancelar", close);
    }), (err) => tools.toast(err.message));
  }
  function fromSong() {
    songs("¿De qué canción?", [], async (song) => {
      try {
        const { sounds } = (await tools.api(`songs/${enc(song.id)}`)).song;
        // Takes first: they are what is sung.
        const takes = sounds.filter((s) => ycLib.AUDIO.includes(ycLib.ext(s.path))).sort((a, b) => /record|graba|voz|vocal|take/i.test(b.path) - /record|graba|voz|vocal|take/i.test(a.path));
        if (!takes.length) return tools.toast("Esa canción no tiene audios guardados", 4000);
        tools.sheet("¿Cuál es la voz?", (box, close) => {
          const list = document.createElement("div");
          list.className = "pick";
          for (const s of takes) tools.item(list, ycLib.stem(ycLib.base(s.path)), async () => {
            close();
            const woken = audio().wake();
            tools.toast("Bajando la voz…");
            try {
              await woken;
              voices.song = await voiceOf(await decode(new Uint8Array(await ycLib.getBlob(s.hash))), song.name);
              use("song");
            } catch (err) {
              tools.toast(err.message, 4000);
            }
          });
          box.append(list);
          tools.item(box, "Cancelar", close);
        });
      } catch (err) {
        tools.toast(err.message);
      }
    });
  }

  // ---- What the buttons do ----
  function useIt(p = view.preset) {
    hush();
    voiceStop();
    if (tools.pane) {
      const go = (fresh, into) => async () => {
        tools.toast("Preparando…", 4000);
        try {
          await tools.pane({ name: p.name, source: p.source, fresh, into, files: p.presetHash ? await mappedFiles(p) : await bytesOf(p) });
        } catch (err) {
          tools.toast(err.message, 4000);
        }
      };
      // In the library no song is open.
      return songs(`Usar ${p.name}`, [["＋  Canción nueva", go(true)]], (s) => go(false, s.id)());
    }
    const go = (id) => { location.href = `studio.html?song=${enc(id)}&plugin=${enc(p.id)}`; };
    songs(`Usar ${p.name}`, [["＋  Canción nueva", async () => {
      try {
        go((await tools.api("songs", { json: { name: p.name, folder: null } })).song.id);
      } catch (err) {
        tools.toast(err.message);
      }
    }]], (s) => go(s.id));
  }
  async function skipped() {
    const { g } = view;
    let list;
    try {
      list = (await tools.api(`plugins/skipped?source=${enc(g.skipped.source)}`)).skipped;
    } catch (err) {
      return tools.toast(err.message);
    }
    list.sort((a, b) => a.name.localeCompare(b.name, "es", { numeric: true }));
    const why = [...new Set(list.map((s) => s.reason).filter(Boolean))].slice(0, 3).join(", ").toLowerCase();
    tools.sheet(`Quedaron fuera ${num(list.length)}`, (box, close) => {
      box.classList.add("yp-out");
      const says = document.createElement("p");
      says.className = "note pad";
      says.textContent = `${why ? `No se grabaron porque son: ${why}. ` : ""}Pide el que quieras: queda apuntado para la próxima grabación en la Mac.`;
      const input = document.createElement("input");
      Object.assign(input, { className: "field", type: "search", placeholder: "Busca por nombre" });
      const rows = document.createElement("ul");
      rows.className = "yp-rows";
      const show = () => {
        const q = plain(input.value);
        const hits = list.filter((s) => plain(`${s.name} ${s.category}`).includes(q));
        rows.innerHTML = hits.slice(0, 100).map((s) => `<li><div class="yp-t"><span>${esc(s.name)}</span><small>${esc(s.category || s.reason)}</small></div><button class="yp-pill ${s.wanted ? "on" : ""}" data-at="${list.indexOf(s)}">${s.wanted ? "Pedido" : "Pedir"}</button></li>`).join("") || '<li class="yp-dim">Nada con ese nombre.</li>';
        if (hits.length > 100) rows.insertAdjacentHTML("beforeend", '<li class="yp-dim">Salen los primeros 100. Busca por nombre para ver el resto.</li>');
      };
      rows.addEventListener("click", async (e) => {
        const b = e.target.closest("[data-at]");
        if (!b) return;
        const s = list[b.dataset.at];
        b.disabled = true;
        try {
          await tools.api("plugins/skipped", { method: "PUT", json: { source: g.skipped.source, category: s.category, name: s.name, wanted: !s.wanted } });
          s.wanted = s.wanted ? 0 : 1;
          b.textContent = s.wanted ? "Pedido" : "Pedir";
          b.classList.toggle("on", !!s.wanted);
        } catch (err) {
          tools.toast(err.message);
        }
        b.disabled = false;
      });
      input.addEventListener("input", show);
      show();
      box.append(says, input, rows);
      tools.item(box, "Cerrar", close);
    });
  }
  async function save(presets) {
    let done = 0, at = Date.now();
    try {
      const store = await caches.open(SAVED);
      await ycLib.each(presets, 2, async (p) => {
        for (const f of await filesOf(p)) if (!(await store.match(`/yc-blob/${f.hash}`))) await store.put(`/yc-blob/${f.hash}`, new Response(await ycLib.getBlob(f.hash)));
        done++;
        if (Date.now() - at > 2500) { at = Date.now(); tools.toast(`Guardando ${num(done)} de ${num(presets.length)}`); }
      });
      tools.toast(`${num(done)} ${done === 1 ? "preset guardado" : "presets guardados"} en este aparato ✓`, 4000);
    } catch (err) {
      tools.toast(err.name === "QuotaExceededError" ? `Este aparato se quedó sin espacio. Se guardaron ${num(done)}.` : err.message, 5000);
    }
  }
  // The plugin's menu, from its page or from the list.
  function menu(g = view.g) {
    const preset = view?.g === g ? view.preset : null;
    tools.sheet(g.name, (box, close) => {
      const stars = g.presets.filter((p) => p.starred);
      if (!g.fx) tools.item(box, "Agregar más categorías", () => { close(); ycMacPlugins.open(g.source); });
      if (!g.fx && tools.one?.()) tools.item(box, "Mapear un preset individual", () => { close(); ycMacPlugins.open(g.source, true); });
      if (preset && !g.fx) tools.item(box, `Al cambiar de preset suena: ${auto().toLowerCase()}`, () => { close(); sounds(); });
      if (mine(g).length) tools.item(box, `Compartir ${g.name}`, () => { close(); share(g).catch((err) => tools.toast(err.message)); });
      for (const who of new Set(g.all.filter((p) => p.owner_id !== tools.user().id).map((p) => p.owner))) tools.item(box, `Quitar lo que me compartió @${who}`, () => { close(); leaveShare(g, who); });
      if (preset) tools.item(box, `Compartir, renombrar o borrar "${preset.name}"`, () => { close(); tools.menu(preset); });
      if (window.caches) {
        if (stars.length) tools.item(box, `Guardar tus favoritos en este aparato (${num(stars.length)})`, () => { close(); save(stars); });
        tools.item(box, `Guardar todos en este aparato (${num(g.presets.length)})`, () => { close(); save(g.presets); });
      }
      if (mine(g).length) tools.item(box, `Borrar ${g.name}`, () => { close(); remove(g); }, true);
      tools.item(box, "Cancelar", close);
    });
  }
  function sounds() {
    tools.sheet("Al cambiar de preset suena", (box, close) => {
      for (const how of ["Melodía", "Acorde", "Nada"]) tools.item(box, `${how === auto() ? "✓  " : ""}${how}`, () => {
        close();
        keep("ycPluginAuto", how);
        if (how === "Nada") hush();
        else phrase(view.preset, how);
      });
      tools.item(box, "Cancelar", close);
    });
  }
  // The names the plugin has in the account, of the presets that `own` says.
  const sourcesOf = (g, own) => [g.source, ...new Set(g.all.filter(own).map((p) => p.source))].filter((s, i, all) => all.indexOf(s) === i);
  function leaveShare(g, who) {
    tools.confirm(`¿Quitar los presets de ${g.name} que te compartió @${who}? Las canciones que ya los usan no cambian.`, "Quitar", async () => {
      await tools.api("plugins/shares", { method: "DELETE", json: { sources: sourcesOf(g, (p) => p.owner === who), from: who } });
      if (view) leave();
      tools.reload();
    });
  }
  // The whole plugin, or categories of it, for a friend: with what is recorded later.
  async function share(g = view.g) {
    const isMine = (p) => p.owner_id === tools.user().id;
    const sources = sourcesOf(g, isMine);
    const { shares, people } = await tools.api(`plugins/shares?sources=${enc(JSON.stringify(sources))}`);
    // A preset's own category, never one guessed by its name.
    const counts = new Map();
    for (const p of g.presets.filter((p) => isMine(p) && p.category)) counts.set(topOf(p.kind), (counts.get(topOf(p.kind)) ?? 0) + 1);
    const picked = new Set();
    tools.sheet(`Compartir ${g.name}`, (box, close) => {
      const body = document.createElement("form");
      body.className = "body yp-share";
      const chips = [...counts].sort((a, b) => a[0].localeCompare(b[0]));
      const total = g.presets.filter(isMine).length;
      body.innerHTML = `<p class="note">Tu amigo lo acepta una vez. También le llega lo que grabes después. Oye tus grabaciones, no usa tu Mac.</p>
        ${shares.map((s) => `<div class="share-row"><span>@${esc(s.username)} · ${esc([s.categories.join(", ") || "todo", s.waiting && "falta que acepte"].filter(Boolean).join(" · "))}</span><button type="button" data-out="${esc(s.username)}">Quitar</button></div>`).join("")}
        <div class="yp-chips"><button type="button" class="yp-pill" data-cat="">Todo (${num(total)})</button>${chips.map(([c, n]) => `<button type="button" class="yp-pill" data-cat="${esc(c)}">${esc(c)} (${num(n)})</button>`).join("")}</div>
        <input class="field" placeholder="Usuario de tu amigo" autocapitalize="none" autocorrect="off" spellcheck="false">
        ${people.length ? `<div class="yp-chips">${people.map((u) => `<button type="button" class="yp-pill" data-who="${esc(u)}">@${esc(u)}</button>`).join("")}</div>` : ""}
        <div class="err"></div><button class="btn"></button>`;
      const field = body.querySelector("input"), err = body.querySelector(".err"), go = body.querySelector(".btn");
      const mark = () => {
        for (const b of body.querySelectorAll("[data-cat]")) b.classList.toggle("on", b.dataset.cat ? picked.has(b.dataset.cat) : !picked.size);
        go.textContent = picked.size ? `Compartir ${picked.size === 1 ? [...picked][0] : `${picked.size} categorías`}` : `Compartir todo ${g.name}`;
      };
      body.addEventListener("click", async (e) => {
        const b = e.target.closest("button[type=button]");
        if (!b) return;
        if (b.dataset.who) field.value = b.dataset.who;
        else if (b.dataset.out) {
          b.disabled = true;
          try {
            await tools.api("plugins/shares", { method: "DELETE", json: { sources, username: b.dataset.out } });
            close();
            share(g);
          } catch (er) { b.disabled = false; err.textContent = er.message; }
        } else {
          const c = b.dataset.cat;
          if (!c) picked.clear();
          else if (!picked.delete(c)) picked.add(c);
          mark();
        }
      });
      body.addEventListener("submit", async (e) => {
        e.preventDefault();
        go.disabled = true;
        try {
          const { waiting } = await tools.api("plugins/shares", { json: { sources, categories: [...picked], username: field.value.trim().replace(/^@/, "") } });
          close();
          tools.toast(waiting ? "Enviado ✓ Le llegó a Solicitudes" : "Listo ✓ Ya lo tiene", 4000);
        } catch (er) { go.disabled = false; err.textContent = er.message; }
      });
      mark();
      box.append(body);
    });
  }
  // The whole plugin, out of the account.
  function remove(g) {
    const own = mine(g);
    const what = own.length === 1 ? "su preset" : `sus ${num(own.length)} presets`;
    tools.confirm(`¿Borrar ${g.name} y ${what} de tu nube? Las canciones que ya lo usan no cambian. Lo puedes recuperar por 30 días en la Papelera.`, `Borrar ${g.name}`, async () => {
      await tools.api("plugins/whole", { method: "DELETE", json: { sources: [...new Set(own.map((p) => p.source))] } });
      if (view) leave();
      tools.toast(`${g.name} se borró`);
      tools.reload();
    });
  }
  async function star(p) {
    p.starred = p.starred ? 0 : 1;
    if (view && !view.g.fx) chips();
    for (const b of document.querySelectorAll('[data-yp="star"]')) if (b.dataset.id === p.id) { b.classList.toggle("on", !!p.starred); b.setAttribute("aria-pressed", String(!!p.starred)); }
    try {
      await tools.api("plugins/stars", { method: "PUT", json: { id: p.id, on: !!p.starred } });
    } catch (err) {
      p.starred = p.starred ? 0 : 1;
      tools.toast(err.message);
    }
  }
  const DO = {
    open: (b) => open(groups.find((g) => g.key === b.dataset.key)),
    go: (b) => { const p = presetOf(b.dataset.id); open(p.group, p); if (p.group.fx) voicePlay(); },
    pick: (b) => choose(presetOf(b.dataset.id)),
    star: (b) => star(presetOf(b.dataset.id)),
    play(b) {
      if (marked.id === b.dataset.ypPlay) return hush();
      const p = presetOf(b.dataset.ypPlay);
      if (view) { view.preset = p; keep("ycPluginLast", p.id); now(); }
      phrase(p, auto() === "Nada" ? "Melodía" : auto());
    },
    leave, skipped,
    menu: () => menu(),
    about: (b) => menu(groups.find((g) => g.key === b.dataset.key)),
    remove: () => remove(view.g),
    share: () => share().catch((err) => tools.toast(err.message)),
    fromMac: () => ycMacPlugins.open(view?.g.source),
    oneFromMac: () => ycMacPlugins.open(view.g.source, true),
    shelf(b) { shelf = b.dataset.shelf; draw(); },
    use: (b) => useIt(b.dataset.id ? presetOf(b.dataset.id) : undefined),
    keys: () => { keep(KEYS, kept(KEYS) === "no" ? "yes" : "no"); keys(); },
    prev: () => step(-1),
    next: () => step(1),
    kind(b) {
      Object.assign(view, { kind: b.dataset.kind, shown: 60 });
      chips();
      rows();
      const list = shownNow();
      if (list.length && !list.includes(view.preset)) choose(list[0]);
    },
    up: () => { view.octave = Math.min(6, view.octave + 1); keyboard(); },
    down: () => { view.octave = Math.max(1, view.octave - 1); keyboard(); },
    knobs: () => { location.href = `studio.html?plugin=${enc((view.preset.map ?? view.preset).id)}`; },
    sing: () => { if (!round && !view.working) return voicePlay(); voiceStop(); view.working = false; effect(); },
    dry: () => side(false),
    wet: () => side(true),
    voice: (b) => (b.dataset.from === "mine" ? record() : b.dataset.from === "song" ? fromSong() : use("made")),
  };
  function side(wet) {
    view.wet = wet;
    if (!round) return view.working ? effect() : voicePlay();
    const at = audio().ctx.currentTime;
    round.plain.gain.setTargetAtTime(wet ? 0 : 1, at, 0.015);
    round.wet.gain.setTargetAtTime(wet ? 1 : 0, at, 0.015);
    effect();
  }
  function act(e) {
    const b = e.target.closest("[data-yp]");
    if (b) DO[b.dataset.yp](b);
  }

  // Shows `data` (GET plugins) in `el`. An open plugin stays open, with what changed.
  async function mount(el, data, given) {
    tools = { ...tools, ...given };
    await identify(data.plugins);
    if (home !== el) el.addEventListener("click", act);
    home = el;
    groups = group(data);
    listed.clear();
    if (view) {
      const g = groups.find((x) => x.key === view.g.key);
      if (!g) return leave();
      Object.assign(view, { g, preset: g.presets.find((p) => p.id === view.preset.id) ?? g.presets[0] });
      if (g.fx) effect();
      else instrument();
    }
    draw();
  }
  const stop = () => {
    hush();
    voiceStop();
    if (view?.g.fx) { view.working = false; effect(); }
  };
  // The account's plugins with no section to show them in: `data` as `mount`'s, with `api`, `toast` and `user`.
  async function read(data, given) {
    tools ??= given;
    await identify(data.plugins);
    return (groups = group(data));
  }
  // The recorded preset the account has of `plugin` ({ uid, name }) by the name and the category of `preset`.
  const ofMac = ({ uid, name }) => groups.find((g) => !g.fx && g.presets.some((p) => p.identity && plain(p.identity) === plain(uid.replace(":", " ")))) ?? groups.find((g) => !g.fx && plugin(g.source) === plugin(name));
  const bare = (category) => plain(category ?? "").replace(/^\d{3} /, "");
  const recorded = (of, { name, category }) => {
    const hits = (ofMac(of)?.all ?? []).filter((p) => !p.presetHash && p.owner_id === tools.user().id && plain(p.name.trim()) === plain(name));
    return hits.find((p) => bare(p.category) === bare(category)) ?? hits.find((p) => !p.category || !category) ?? null;
  };
  // Keeps the recording of `preset` that the Mac sent (`ycMacWindow.sound`): another one of its name never goes over it.
  async function save(of, preset, { text, folder, sample, bytes }) {
    const name = preset.name.replace(/[/\\:*?"<>|\u0000-\u001f\u007f]/g, "_").replace(/^[.\s]+/, "").slice(0, 80).trim() || "Preset";
    const taken = new Set((ofMac(of)?.all ?? []).map((p) => plain(p.name.trim())));
    let called = name;
    // The same name in another category is another preset of the plugin's.
    if (recorded(of, { ...preset, name })) for (let n = 2; taken.has(plain(called)); n++) called = `${name} ${n}`;
    return put(of, { name: called, category: preset.category, files: [{ path: `${called}.sfz`, bytes: new TextEncoder().encode(text.replaceAll(folder, called)) }, { path: `${called}/${sample}`, bytes }] });
  }
  // `preset` ({ name, category, files: [{ path, bytes }] }) in the account: { id, name }.
  async function put(of, { name, category, files }) {
    for (const f of files) f.hash = await ycLib.sha256(f.bytes);
    await ycLib.uploadBlobs(files, () => {});
    const { plugin: made } = await tools.api("plugins", { method: "POST", json: { source: ofMac(of)?.source ?? of.name, name, category, identity: of.uid.replace(":", " "), files: files.map(({ path, hash }) => ({ path, hash })) } });
    return { id: made.id, name };
  }
  // What the account has of those `categories`, as the Mac of a friend is told it: [category, name] each.
  const had = (of, categories) => (ofMac(of)?.all ?? []).filter((p) => p.category && !p.presetHash && p.owner_id === tools.user().id && categories.includes(p.category)).map((p) => [p.category, p.name]);
  // What was recorded with the Mac of `username` offered to them, on top of what they have: one preset, or categories.
  async function giveBack(username, of, { id, categories }) {
    if (id) return tools.api("shares", { json: { type: "sound_folder", id, username } });
    const g = ofMac(of);
    const sources = g ? sourcesOf(g, (p) => p.owner_id === tools.user().id).filter((s) => g.all.some((p) => p.source === s && p.owner_id === tools.user().id)) : [of.name];
    const { shares } = await tools.api(`plugins/shares?sources=${enc(JSON.stringify(sources))}`);
    const has = shares.filter((s) => s.username === username);
    if (has.some((s) => !s.categories.length)) return { waiting: has.some((s) => s.waiting) };
    return tools.api("plugins/shares", { json: { sources, categories: [...new Set([...has.flatMap((s) => s.categories), ...categories.map((c) => c.split("/")[0])])], username } });
  }
  // Goes to a preset of the account's.
  function see({ id }) {
    const p = presetOf(id);
    if (!p) return;
    for (const s of [...(globalThis.ycUI?.open ?? [])]) s.close();
    if (view) leave();
    open(p.group, p);
  }
  return {
    mount, recorded, save, put, had, giveBack, see, stop, leave: () => view && leave(), regionsOf, about,
    // How many presets the account has of each category of a plugin.
    has(name) {
      const of = new Map();
      for (const p of groups.find((g) => plugin(g.source) === plugin(name))?.presets ?? []) if (p.category) of.set(plain(p.category), (of.get(plain(p.category)) ?? 0) + 1);
      return of;
    },
    read, plain, songs, hear, remark: () => mark(marked.id), filesOf: async (p) => (p.presetHash ? mappedFiles(p) : bytesOf(p)),
    get groups() { return groups; },
    set given(value) { tools = { ...tools, ...value }; },
    // An instrument's preset, with a phrase or with `notes` ([when, how long, key], in seconds).
    play: (p, notes) => phrase(p, notes?.length ? notes : "Melodía"),
    // What voice an effect is tried with.
    voice: { get from() { return from; }, says: () => voices[from]?.says ?? "Voz de ejemplo", made: () => use("made"), record, fromSong },
  };
})();

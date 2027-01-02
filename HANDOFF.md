# Task status

**The big update ("update masiva") is developed on the branch `update-masiva` and goes out all at once: do not push it
to `mac-build` or `cloud-library` (both publish by themselves) until the owner's whole list is done.**

Update this file after each task (DONE + commit hash). The full task descriptions are below the list.

0. DONE Two lib tests updated for the ruler zoom buttons (the ruler and its playhead disc now end where the buttons
   start).
1. DONE (b76f23a) Push the ruler zoom fix.
2. DONE (9021d4a) Ad-hoc sign the Mac app and zip it with ditto (still to confirm on the owner's Mac).
3. DONE (2536f72) Cloud library with login as the start screen, saved
   session, autosave that never saves an empty or half-opened song. Left: "Canción desde un beat" entry (task 5).
4. DONE Plugin editor windows attached to the app and sized for Retina (920de30, 5024e8e). Owner says they work.
5. DONE (see git log: "Canción desde un beat") "Canción desde un beat" (web + desktop "+ Nuevo"). Web flow not yet
   tested end to end on an iPhone.
6. DONE (see git log: "Freeze") `src/song/freeze.rs` + `src/app/freeze.rs`: "Congelar (Freeze)" in the desktop track
   menu. Ogg in `My Recordings/Freeze`, own chunk `HDFz` in the .flm. Not yet tried on the owner's Mac with a real
   VST. Plugins on the master are not in the render.
6b. DONE (see git log: "Autotune") `crates/audio/src/autotune.rs`, module 1009: Skatotune's engine in
   `vendor/skatotune`. Not yet compared with the owner's Auto-Tune Pro on a real voice.
7. DONE (see git log: "Mac self-update") `src/app/mac_update.rs` + `YC-Studio-Mac.txt` in the release. Not yet tested
   on a real Mac: check that a build installed in /Applications updates itself to the next run.
9. DONE (2026-12-21, web) Phone recording: louder microphone, takes aligned by the browser's clocks
   (`InputRing::stamp`/`latency`, `recLatencyTrimMs` from Calibrate); Safari's stopped audio resumes; "Importar desde
   un link de Drive" (`driveScan` in the library page, `drive/` in the API). To confirm on the owner's iPhone.
6c. DONE Cloud on each user's Google Drive (`cloud/functions/_google.js`, `cloud/README.md`). Secrets GOOGLE_CLIENT_ID and
   GOOGLE_CLIENT_SECRET are in Cloudflare Pages. `cloud/schema.sql` must be applied to the D1 database before a deploy
   that adds tables (all `CREATE TABLE IF NOT EXISTS`). TODO (owner): fill Google's Branding page with the site,
   /privacidad.html and /terminos.html, then "Publicar app"; until then test users only, reconnecting every 7 days.
   Its files are laid out as the library is (`tidyDrive`: Sonidos, Plugins, Canciones, Beats, Otros), by a server job made
   when the library opens and something moved or changed its name; `drive_chunks.place` is where each one was last put.
6d. DONE Plugins section: an instrument plugin recorded key by key (`src/song/capture.rs`, `src/app/capture.rs`), by itself
   while used or from "Imitar plugin de PC"; "Imitar autotune" on a third-party effect's card (`src/app/imitate.rs`,
   `crates/audio/src/autotune_fit.rs`); "+ Instalar"; requests from friends. No list of known plugins and no licence
   checks: the owner settled that.
6e. DONE Voice presets, one tap (`src/ui/views/rack/voice_presets.rs`).
6h. DONE Mac fixes after the big update: a C++ or Objective-C exception a plugin throws stops that plugin, not the app
   (`vendor/lemon-studio/os-host/src/guard.cpp`; `vendor/vst3-sys` is vendored for its `system-unwind` calls; a bad
   memory access still ends the app). The recent state keeps which cloud song is open, a song is saved before another
   opens, the window's title says whether it is saved, Save goes to the cloud (`src/app/cloud.rs`). Recorded plugins
   wait on disk until uploaded. "Mover al Drive" is a server job (`moveToDrive`, a `drive_imports` row).
6i. DONE Recorded copies are exact and automatic. On the desktop `auto_capture` (src/app/capture.rs) records each
   third-party instrument with notes once per sound (its state and the third-party effects right after it), in
   `Grabados/<plugin>/<channel>.sfz`; `ya-grabados.txt` maps a sound to its copy. The plugin module then carries, in its
   `CSTM`, an `SF2D` of `Grabados/Canciones/<name> <hash>.sfz`: only the samples the song plays (`multisample::only`).
   Where the plugin is not installed the engine plays that (`generators::recorded`), so the phone and friends hear it and
   the Mac keeps the plugin. An .flp opened without the plugin takes the cloud copy of the same plugin recorded on a
   channel of the same name (src/project_files/copies.rs); else a stand-in, as before. A missing third-party effect stays,
   silent, with its state. The Plugins lists show one plugin with its presets inside. Not tested on a real Mac nor with
   FabFilter; FL's saved state (Fruity Wrapper record 53) loaded into the installed VST3 is untested too.
6f. TODO, next update: harmonies and doubler (Quackapella's `quack-dsp`, GPL-3), a copy made of several effects (EQ,
   saturation, doubler in the search), "Buscar parecido": the recorded sound most like an audio, for a .flp whose plugin
   is missing.
6j. TEST, branch `perillas` only: "Mapear perillas (prueba)" in a third-party instrument's card menu
   (`src/plugins/map.rs`) records what each knob does into `Mapas/<plugin>.zip`. Its Mac build goes to the release
   `mac-perillas`, never to `mac-latest`. Next: build the sound on the phone from a map and the song's settings.
   Found while mapping on Caleb's Mac (2026-12-21), fixed on `perillas`, NOT published: an .flp's VST3 plugin was never
   found on a Mac (FL keeps the class id in Windows' byte order and names it `FabFilter Twin 2`, it calls itself
   `Twin 2`), and its state never loaded (FL wraps it in records: 3 component, 2 controller). `host.rs` `windows_id`,
   `own_state`. So published copies recorded from an .flp are of a stand-in or of the plugin's default preset.
   Open: an .flp exported after that keeps our `.vstpreset` state, unwrapped, in FL's record 53.
8. TODO Merge `mac-build` into `cloud-library`, deploy the web, check the site and the Mac download.
6k. TEST, branch `perillas` only, publish when the owner says so: "Plugin Knobs" (`crates/audio/src/mapped.rs`, module
   1010), an instrument that plays a mapped plugin's recorded one-cycle waves through laws measured from its knobs. The
   sound is JSON in the module's `CSTM` (`KNOB` + `mapped::Sound`), so it travels in a `.flmpst` and in songs; never
   commit a commercial plugin's. It comes from the Plugins section (`use_cloud_plugin`), not from the add menus. Twin 2
   against the real plugin: Sine Lead 60%, Whistle 75%, Pad 69%. The laws are Twin 2's; another plugin needs its own.
6l. PUBLISHED 2026-12-22 as the owner asked, before Hybrid 3 and Auto-Tune Pro were mapped on a real Mac: "Mapear perillas" in the card menu of any third-party plugin. The user's Mac moves each knob of the plugin,
   records it and measures the change (`src/plugins/mapping.rs`, several plugins at once, `src/app/imitate.rs`).
   - Instruments: `automap_make.rs` measures, `automap.rs` plays recordings through measured band gains. On settings
     and notes never recorded: Surge XT 75%, Dexed 68% (untouched 52% and 65%).
   - 2026-12-26, correctors again, on 319 takes of the real Auto-Tune Artist: a map's % is now a share (the untouched
     voice is 0). Notes = Direct (`Settings::direct` in `vendor/skatotune`) follows Auto-Tune's own Retune, Humanize,
     Flex-Tune and vibrato laws, so the same numbers sound alike. Not copied: microtonal scales, vibrato amplitude and
     formant, Throat Length only in part.
   - Correctors: `autotune_map.rs` finds which Skatotune knob does what each of theirs does. 91% against a made-up
     corrector; not tried yet with Auto-Tune Pro.
   - 2026-12-26, dynamic equalizers: `crates/audio/src/eq_dynamics.rs`, laws from 79 takes of the real Pro-Q 4 (knee,
     attack, release, each band's detector). The mapper finds the knobs by name and keeps them only if the copy gets
     closer to the plugin with them. 24 random voice takes not used for the laws: 94.8% (82.4% without). Its "Dynamics
     Auto" switch shows the opposite of what it does, so which side is which is heard, not read. Cuts have none.
   - The map is the plugin module's own state (`YCAMAP1` / `YCTUNE1`), so the copy is the same plugin where the real
     one is missing. The song's presets are kept under their channel's names, plus "General".
   - Hybrid 3 on the user's Mac taught two things: it lists 2,080 parameters that only stand for MIDI controllers
     (now `hidden`, `controller_proxies` in os-vst3; moving them muted it, a 0% map), and it crashes in `getState` once
     any of its instances was destroyed, so third-party instances are kept and used again (`KEPT` in `host.rs`). A map
     under 25% is not saved. "Imitar plugin de PC" lists effects too; only correctors can be mapped so far.
   - Its card lists its presets (`src/ui/rack/plugin_card.rs`, `src/app/map_presets.rs`): hear, load, save, delete;
     "General" is fixed. The API's `DELETE plugins` and saving a preset over itself need the site published.
   - An .flp's missing samples come from the cloud library by name, and a window asks when it is not sure
     (`src/project_files/cloud_missing.rs`, `src/app/lost_samples.rs`); of several
     of one name, the one in the folder that holds the most of the song's samples, whatever the song is called.
   Left: a real try on the owner's Mac (Auto-Tune Pro, Hybrid 3), and raising synths toward 90%.
6m. A tap on a plugin in the library (web) opens it to be played: `studio.html?plugin=<id>` with no song
    (`studio-cloud.js`, `trying`: autosaves are held until "Guardar canción"), `use_cloud_plugin` opens the rack over a
    taller keyboard. Knobs (module 1010) presets are listed on their card as a mapped plugin's (`cloud::plugin_of`).
    `metrics::narrow_dpi` fits the transport bar on narrow phones. To see a phone's true layout in Playwright use
    `deviceScaleFactor: 1` (any other sizes the canvas wrong in headless Chromium).
6n. A song saved with the original plugin plays the user's copy where the plugin does not run: `maps::link` (maps of
    instruments and effects, and a map measured more alike replaces the song's own) and `link_copies` (recordings and
    Knobs presets, kept in the plugin module's custom data so the plugin and its state stay in the song). A plugin that
    moves by itself is measured by several takes (`automap_make::Chance`).
6o. DONE The base of the mapping, for any plugin (the owner: no adapting plugin by plugin). `crates/mapper` is its own crate:
    the plugin plays in a process of this program (`--map-plugin`, `child.rs`), over a local socket (`wire.rs`); the
    app's end (`remote.rs`) starts another when it crashes or hangs, and leaves out the knob that did it. Try a change
    in under a minute, without the app: `cargo run --release -p honeydew-mapper --bin ycmap -- [--log] [-j 4] <plugin files>`
    (a display is needed for some: Xvfb). Free test plugins on Ubuntu: `amsynth zynaddsubfx-vst dpf-plugins-vst3`.
    - `automap_make::Manner`: before measuring, the plugin shows which way it can be measured (without restarts, with
      every knob set again, with a note before each take, longer notes for slow sounds: `Map::pace`, last in the bytes).
      A knob put back that is not heard to be back changes the manner, or is left out.
    - A bug of ours cost the most: `os-vst3`'s `idle` handed knob edits over in an empty block, by the clock, which
      DISTRHO's plugins throw away. The released note of a map also came 21 ms late (`automap::Mapped::piece`).
    - Blind, before and after: Nekobi 21% to 90%, ZynAddSubFX 76% to 88%, Kars 58% to 67% (76% alike to itself),
      amsynth 69% to 72%. Surge XT 72%, Dexed 61%. An effect that is no pitch corrector is refused with its reason.
    Next: 6r, then Pro-Q.
6p. The web editor's lag (2026-12-22). Picture: on the web a frame starts cleared to the theme's background and nothing
    fills it again (`app::CLEARED`), and `studio-cloud.js` asks for a WebGL canvas without antialiasing or depth. Sound: it
    is rendered on the page's own thread, 46 ms at a time, so keep an edit short: `generators::knobs` keeps the Knobs'
    wave tables between engines, `sample_cache::builtin` the code-made drums, and the vendored cpal schedules ahead of the
    clock again after a late buffer (before, one hitch made every later buffer overlap).
6q. DONE (5b32989) Channel rack (`src/ui/views/channel_rack.rs`): one window with
   every channel, opened by the grid button of the transport bar. Drum pads are steps, instruments are small notes that
   open the piano roll; mute, volume, mixer number, swing, one or two bars. Checked on an iPhone-sized browser, not on a
   real iPhone or Mac. Later: patterns ("Patrón 1").

6r. DONE A mapped plugin learns (`automap_make::Learner`, 2026-12-22). Several knobs moved at once lost the most (50 to 70%
    alike), and only a recording of that very setting gives it back (95%), so a map keeps whole settings (`automap::Point`)
    and plays from the nearest (`Mapped::choose`).
    - `presets`: the plugin's states in the song, each recorded on the keys its track plays. Mapping a plugin that has its
      copy already trains that copy (`automap_make::train`) from `General`'s state. A preset of amsynth's went from 8% to
      93%, of Dexed's from 35% to 86%, in 2 to 5 s each. `Point::own` is what a preset has that no mapped knob says, and
      `Map::others` the params that only tell presets apart.
    - `practise`: random settings are listened to, the least alike are recorded, and it is all dropped if the blind check
      does not gain. Blind: amsynth 73% to 79%, Surge XT 73% to 77% (81% with 14 MB instead of 6: `MOST_SPARE`).
    - A map is once in a song's file and once among a plugin's presets (`plugins::maps::SHARED`).
    - `ycmap --presets N` tries it. `crates/mapper` has to build on Windows too: `cargo check -p honeydew-mapper --target
      x86_64-pc-windows-gnu` with `g++-mingw-w64-x86-64`.
6s. DONE Equalizers are mapped (`crates/audio/src/eqmap.rs`, 2026-12-22). `make` sends a click through the plugin: an
    equalizer is its curve in dB, and bands add up. Per band (knobs with the same number in their names; the others by
    what they do together): how it is woken (a switch, then pairs of knobs), its switches, the list of its shapes, and a
    table of curves over the rest; a frequency knob slides the curve. A band that does what an earlier one does shares
    its tables (`like`). Solos are left out (`across`). It refuses what is no equalizer: level-dependent, a tail, other
    knobs that change a voice, or under 70% on blind settings. `Equalized` plays it (minimum phase, 128 frames late).
    Bench (`ycmap`, blind): MultiEQ 93%, LSP graphic x16 97%, ZamGEQ31 99%, ZamPhono 99%, 3BandEQ 83%; LSP parametric x8
    63%, so refused (7 modes x 4 slopes per shape). Pro-Q itself is not tested: it needs Caleb's Mac.
    Also: a VST2 plugin only tells the text of where a knob stands, so `mapper::Player::new` turns each to read its
    list. Before that no VST2 plugin's lists were known.
    Next: 6t.
6t. Sources that start silent. On the real Hybrid 3 (Caleb's Mac, 2908577) reaching "13 Soft Sine Pad" by knobs gives 10%:
    the type and wavetable of oscillators at zero volume are dropped as not heard. Knobs have to be listened to again
    with the silent sources turned up.
6u. DONE Beats (2026-12-22). Library tab and editor sheet: `cloud/site/beats.js`; API "Beats" and "Requests" in
    `cloud/functions/api`; the editor's side: `src/app/beats.rs` (a pick comes in as a dropped `.ycbeat`, tried over the
    song before it is kept) and the channel rack's `Beats` button. Whatever is shared, songs and folders
    too, now waits in `share_requests` until the other accepts it (the bell). Needs the new tables of `cloud/schema.sql`.
    The producers' beats are approximations labelled "Estilo": the owner puts the exact files in Editor mode.
    In the Mac app (`src/app/cloud/pane.rs`, `crates/webpane`) both sections are the library's own page in a part of the
    window (WKWebView): it gets the session by script and answers with JSON (`ycPane` in `cloud/site/index.html`). A
    change to the page reaches the Mac app at once: keep `ycPane` working with the apps already out.
    2026-12-26, "Guardar de esta canción": a rack with checkboxes. Tapping Beats sends what plays from the playhead (4 bars,
    no sounds); the page then asks the editor for other bars (`export`, with a `reply` number), plays what is checked
    (`listen`, `hush`: only the engine gets the reduced song, never the song itself) and, on saving, asks again with
    `sound: true`, the only time samples are read and melodies rendered. An app that doesn't send `song.total` knows none
    of this: the page falls back to what it sent. A beat can hold drums and melodies together (`layers`); a melody has no
    steps in the rack, its underlined name opens the piano roll. `hit` marks notes that are one sample on one key (sounds
    from an .flp), shown as steps. Favourites are in `beat_stars`.
6v. DONE Voice preset "PARTYNEXTDOOR" (`voice_presets.rs`), the owner's BandLab preset: Auto-Tune's laws at Retune 5,
    BandLab's compressor, gate and 104 ms delay, and a tone fitted on the owner's own take against BandLab's render of it.
    Checked by numbers only, not by ear.
6w. Compressors, limiters, gates and de-essers are mapped too (`levelmap.rs`, module data `YCLEVEL1`; 2026-12-26), for the
    owner's Waves R-Vox, FabFilter Pro-DS and Waves CLA-76. One law of 26 numbers (threshold, slope, knee, range, a gate,
    times, the part it listens to, split or wide, mix, how much of an ess it takes, look-ahead, left and right, off) is fitted
    to tones and esses at rising levels (`stairs`); each knob is what it moves in the law, in as few numbers as tell it,
    so that knobs add up. A knob that does not is left out and named. `likeness` is the share of what the plugin does on
    a voice (`sung`) at settings not measured, 0 for the untouched voice at the plugin's loudness; under 30% there is no
    map. On Linux: ZaMaximX2 91%, ZamComp 77%, ZamGate 35%. Pro-DS, on takes recorded from the real one: about 85%. Not
    copied: distortion, a de-esser's bell, a look-ahead over 6 ms (the app makes up for no delay). An effect with
    numbered bands is tried as an equalizer first, and one that stands idle is found by turning its knobs. With
    YCMAP_KEEP set to a folder, `ycmap` leaves its takes there. On the real plugins (2026-12-27): Pro-DS 84%
    (accepted), Pro-C 3 38% (refused: its dry gain beside the pressed sound, and its styles; the owner decides whether to
    go on). R-Vox and CLA-76 are not on the owner's Mac.
6x. A bank's presets recorded one after another (`Todos sus presets` / `30 de prueba` beside each instrument in `Mapear o
    grabar plugin`; 2026-12-27). `crates/mapper/src/bank.rs` puts the plugin, in a process of its own, in each preset
    (`Request::Load`: a `.vstpreset` file, or MIDI bank and program), plays 13 keys and cuts them into one SFZ and ONE
    Ogg (`multisample::instrument_in_one`), about 1.5 MB. `src/app/cloud/bank.rs` runs it and uploads each as it is done
    (it waits while 20 are to go up), without a copy in `Grabados`. The owner's rules: everything is recorded but what the
    plugin's own category calls phrases or drums (`left_out`), arpeggios stay, and what was left out is told
    (`POST /api/plugins/skipped`) and recorded once asked for (`wanted`). What became of each is a line in
    `plugin-presets/<uid>.jsonl` beside the session, so a stopped bank goes on. Sources known: VST3 with `.vstpreset`
    files, and SonicCat Purity (MIDI; names from its `.pth` files, its categories' numbers found by asking). Others say so;
    Xpand!2's `.tfx` are not in. Tried on Linux with amsynth (`ycbank <plugin> <folder> --programs 20`, and the ignored
    test in `cloud/bank.rs`). NOT tried on the real Purity, which made no sound on the owner's Mac.
    "Keep only the knobs when they sound alike" is off on purpose (owner, 2026-12-27) until instruments map better.
  Drive clean-up, 2026-12-27: a `sweep-<user>` job in `drive_imports` deletes Drive files that nothing uses (`SWEEP`, `UNUSED`
  in `functions/api`). Nothing starts one: it is put in the database by hand, with the owner's yes to the list.
  It used up D1's free 5 million rows READ a day (2026-12-28), and the cloud refused reads and writes until 00:00 UTC. A query
  counts every row it looks at, not those it returns: anything run per file or per preset must go by an index
  (`EXPLAIN QUERY PLAN`), and whole tables are not counted by hand on the live database. Cloudflare's GraphQL
  `d1QueriesAdaptiveGroups` says what read how much, for free. Rows written: 100,000 a day.
  A web save the cloud refuses (`notSaved` in `site/studio-cloud.js`, 2026-12-28) stays in the browser (IndexedDB
  `yc-unsaved`), is tried again each minute, and opens in place of the cloud's file next time.
  Beats, 2026-12-27: the sound picker (`soundSheet`) lists sounds by kind, told from their names and folders (`sortOf`),
  not by folder; a new beat starts with no rows; `duplicate` copies a beat or melody on its page, or into the user's
  copies when they may not add there (a guest's keeps the sounds they were not shown: `from` in `putBeat`).

Plugins section redone (2026-12-28, branch `menu-plugins`). `cloud/site/plugins.js` lists one card per plugin and plays
   its presets with no song open: ◀ ▶, kinds (`plugins.category`), favourites (`plugin_stars`), a keyboard, and effects on
   a voice with and without. "Quedaron fuera" (`plugin_skipped`) lists what a recorder left out, and `wanted` = 1 is one
   the user asks for. The page's own SFZ sampler honours offset, end, loop_start and loop_end, so a preset may be one
   Ogg. The Mac app shows this page under its own buttons (`src/app/cloud/pane.rs`); a preset used in a song goes to
   `Grabados/<plugin>/<preset>` (`ProjectFiles::keep_preset`). Not tried on a real Mac or iPhone.
   Beats: a rack whose plugin is missing plays its recorded copy, else another preset of that plugin, else a built-in
   sound of its kind (`render_beat_with`, `instead` in `beats.js`), and says so; the saved beat keeps the original.

Likeness percents say what they were measured on (2026-12-28): `plugins.measured` in `cloud/schema.sql`, `Alike` in
   `src/app/capture.rs`, the words in `ycLib.likeness` (web) and `Alike::says` (Mac). `setting`: this very preset against
   the plugin; `knobs`: an effect's average with its knobs moved about; `recording`: a recorded instrument. An effect's is
   the share of what the plugin does (0 = a copy that does nothing), an equalizer's too: Pro-Q 4 is 77%, not the 84% its
   map holds, which counted the 32% that the untouched voice has already. Never give a preset its map's percent. An
   instrument's map gives none: its check moves 1 to 4 knobs and says nothing of real presets (Twin 2: 82% and 31%).
   What was not measured says so. The server drops a preset's percent from apps that don't say what it is of.

`Conectar a Discord` (2026-12-28, Mac app only): `src/app/discord.rs` (the bot: serenity + songbird 0.6.1, which has the
   DAVE encryption Discord requires) and `crates/audio/src/tap.rs` (a copy of the output; the output is unchanged).
   Buttons beside `‹ Biblioteca` and in the library's header. The token is in `discord-bot` beside `cloud-session`,
   mode 0600: never log it, never commit it. The sound of the Beats and Plugins pages (the web pane) is not in the copy.
   Not tried against Discord itself: the cloud container can't reach it (`a_bad_token_says_so` is ignored for that).
   In a browser (no UDP there) the button sends the studio's sound to the Mac app, whose bot plays it:
   `cloud/site/discord.js` and `src/app/live_sound.rs` (16-bit stereo, about 0.6 GB an hour), the relay Worker
   `yc-discord` (`cloud/discord-relay`, a Durable Object a pair; deploy.sh, not deployed by CI) and
   `src/app/discord/bridge.rs`. Paired once by an 8-character code; the key is in `discord-room` on the Mac and in the
   browser's localStorage. No D1. `node cloud/discord-relay/test.mjs` runs all of it but Discord.

Songs in the user's Drive too (2026-12-28): `cloud/functions/_songs.js`, `api/away/` and `drive-songs` in the API, `store`,
   `saveAway`, `comeBack` and `openMeta` in `studio-cloud.js`, `goAway` in `index.html`. Needs the table `drive_songs`
   (`cloud/schema.sql`), created on the live D1 after its reset of 2026-12-29 00:00 UTC; without it songs are not copied.
   The Mac app does the same (`Api::either`, `drive_open`, `drive_save`, `by_drive` in `src/app/cloud/api.rs`): each request
   tries the cloud and then the Drive. "Entrar con mi Google Drive" (web and Mac) gets in signed out; the Mac's comes back
   from the browser to a port of the same computer (`?app=<port>.<secret>`). That way in is no session: it opens the Drive
   only. Its test is ignored: it needs the API with a stand-in for Google. Sound kits, Beats and Plugins need D1. The library looks at how the Drive is laid out every 6 hours
   and not every 10 minutes: that read the rows of the whole library. Never tried on the real Google yet.
`De mi Mac` (2026-12-28): in the web's Plugins, `+ Agregar`, the instruments of the paired Mac; one picked there has its
   presets recorded by the Mac (`record_bank`, 30 or all) and put in the account. `macSheet` in `cloud/site/index.html`,
   `ycMac` in `yc-lib.js` (the connection, shared with Discord), `browser_asks` in `src/app/discord.rs`. The Mac must be
   signed in; recordings wait on its disk while D1 is away.

"Bugs 2" (2026-12-31, branch `bugs-2`, not published until the owner says so; only the first item is live):
   B1 "Usar en una canción": a recorded plugin waits for the song (`CLOUD_INTO`, `use_waits` in `src/project_files`), and
   `studio-cloud.js` saves nothing until the page's song is open (`songOpen`).
   B2, B3 Beats: a rack names its samples by their path in the user's folder, so they are kept with the beat now
   (`samples` in `src/app/beats.rs`, `beats.js`, `cleanBeat`) and put in `My Samples/Beats/<rack>/`. An older beat's are
   looked for in its owner's songs (`beats/found`), else each track plays its sound cut from the beat's audio
   (`cut_sound`). "Poner en una canción" (`putSheet`) picks the song, bar and length; the editor answers whether the beat
   went in (`reply`, `deliver`), and one for a song that is still opening waits for it (`into`). The player falls back
   from a track's audio to its rack to its notes, and says so (`gather`). The Mac's page asks with `?into=1` (`beat_for`
   in `src/app/cloud/pane.rs`), not tried on a Mac.

- **C4, the bin and C9 (on `bugs-2`)**: `cloud/functions/_trash.js`. What is deleted (songs, folders, kits, sounds, plugins,
  beats, beat pages) goes to the table `trash` for 30 days: rows change owner to the user `nobody`, a beat is kept whole.
  Papelera: @usuario > Papelera. A beat's ⋯: put in a song, rename, duplicate, share, delete. `DELETE plugins/whole
  {source}` puts a whole plugin in the bin. A beat (or page) that is accepted gives its sounds to the friend ("Beats de
  @x" in Sonidos), and a `keep-` job copies the files to their own Drive (`drive_copies`, read when the first is away).
  **Before publishing: apply the new tables of `cloud/schema.sql` (`trash`, `voice_presets`, `drive_copies`) to the live D1.**

- **C2, projects and versions (on `bugs-2`)**: `cloud/functions/_projects.js`, `cloud/site/projects.js`: the list, folders, a
  project's page, versions made on leaving and played from there, covers (the user's photo by default), the backup that is
  offered after the app closed without leaving (C2d). New tables: `song_info`, `song_versions`, `pictures`, `user_info`.
- **C2c, live editing (web, on `bugs-2`)**: `src/app/live/session.rs` is the engine (what changed goes as patches), the page's
  `ycLive` (`cloud/site/studio-bar.js`) carries it to the relay `cloud/live-relay/` (its own Worker: `deploy.sh`).
- **C2c, live editing in the Mac app (on `bugs-2`)**: `src/app/cloud/room.rs` is the app's side of the same session: a
  thread with the relay's socket (`YC_LIVE` at build time moves it), the song's own `Wire` for each room, sounds up and
  down by the API. Who is here shows at the foot of the menu; the last one out leaves the version. Tried on Linux, app
  and browser in one song against the local API and relay: changes both ways, named cursors, undo of only one's own,
  and one version whoever leaves last. Not tried on a real Mac.
- **B7/C10/C3, the studio's panels (on `bugs-2`)**: `cloud/site/panels.js` draws "Agregar pista", Plugins (tiles, categories,
  search over all, play with the track's own notes) and "Preset de voz"; `src/app/panels.rs` does what they ask (JSON). In the
  Mac app they open in the pane beside the song (`ycPane.panel`, `Said::act`), from the channel rack's buttons and "+"; only
  tried with a stand-in for the app's side. Voice presets are the account's (`voice_presets`, tab Voz, shared with a yes); the
  built-in ones are only "bases". A recorded plugin shows once in the modules browser (`plugins/cloud.rs`, `family`).
- **B6, one identifier per plugin (on `bugs-2`)**: `plugins.identity` (new D1 column: `ALTER TABLE plugins ADD COLUMN identity
  TEXT` before publishing) is "format id". `pluginCalled` in the API puts a preset in the plugin that has it, else in the one
  of the same plain name; `recordedPreset` keeps one from being there twice; the Mac does not record what the library has.
- **B4, categories of any plugin (on `bugs-2`)**: corrects 6x. `crates/mapper/src/bank.rs` `Source::find` looks, in order, at
  Purity's files, a VST3's `.vstpreset` folder, what the open plugin tells of itself (`os_host::Plugin::own_presets`: VST2
  programs, VST3 program lists, CLAP preset discovery), and files in a folder named after it (`files.rs`), which are only
  taken if loading a few changes its state. It tries the plugin's other installed formats too. Tried on Linux with the real
  amsynth (VST2) and Surge XT (VST3, CLAP). A plugin that tells nothing says so. NOT tried on the owner's Mac: Purity, Hybrid,
  Twin, One, Xpand!2, Absynth. Purity's records are of several sizes, so its names are asked of the plugin.
  The page side is `cloud/site/mac.js` (`ycMacPlugins`); it asks `categories` again while the Mac answers `looking`.
- **The Plugins tab (on `bugs-2`)**: a list of plugins, a page for each with its categories (and those inside them), a bin
  (`DELETE plugins/whole {sources}`, 30 days) and `Agregar más categorías`.
- **Reverbs, delays and saturators are mapped (on `bugs-2`)**: `crates/audio/src/echomap.rs`. A recording of up to 3 s of
  what a click leaves, each knob as gains over 13 times by 8 tones, a scale or shift of its time, and a drive into a curve;
  steps of a list may have their own recording or curve. Played with no latency (`Echoed`). The mapper tries compressor,
  equalizer and this, and keeps the one most alike. Share of what the plugin does to a voice, at settings it was not
  measured at, 0 = doing nothing, free plugins on Linux: ZamDelay 92%, DragonflyPlate 88%, MaFreeverb 83%, DragonflyRoom
  74%, ZamAutoSat 98% (it has no knobs). Times over 2.4 s are not copied. Modulated and endless ones are refused or come out low.
- **Compressors (on `bugs-2`)**: the law has 29 numbers now (`levelmap::LAWS`): `WET` and `DRY` (a dry knob beside the wet
  gain, as Pro-C 2 has) and `LONGER` (a knob for how long it listens). `Map::read` fills in those that older maps lack.
  ZaMaximX2 91%, ZamComp 81%, ZamGate 34%. The LSP compressor, with 40 knobs, is still refused. Real paid plugins were not
  tried since (the owner's Mac was off); Pro-C 3 waits for the owner.
- **Order of the page (on `bugs-2`)**: as in the approved mock-ups. Beats: one title with search and "···" (share, new genre,
  new page, rename), rows instead of cards, favourites as a chip and in the beat's menu, one "+ Beat nuevo". "Crear" with
  icons and a single "Importar". "Solicitudes" is a page with a way back. The accent is `#e0294a` everywhere.

6y2. DONE Quick changes after Bugs 2 (2026-12-31). Songs nobody heard yet are rendered one after another while the library is
   open (`hearAll` in `cloud/site/projects.js`, `GET unheard`, `POST songs/:id/versions {first: true}` for those from before
   there were versions); one where nothing sounds keeps `song_versions.audio = 'silent'` and says so. The play box on
   the playhead stays while playing, with a pause sign (`timeline::PlayheadKnob`). The Mac looks for a new build every 15
   minutes, and the library's page leaves room for its notice.

6y3. DONE The Mac opens a cloud song with 8 sounds at a time and keeps them (`song-sounds` beside the session, 1 GB at most;
   `sounds_of` in `src/app/cloud/api.rs`); the page says how many are here (`ycPane.opening`), and a second press on
   Studio no longer starts the download over, which could leave a song at "Abriendo…" for good.

6y4. DONE Accepting a beat or a page also gives the friend the presets its racks play (`givePlugins` in the API): only those, each
   once, told by the recording's own file or by the names the sharer's page writes on the rack (`plugin`, from `beat_plugin`,
   in `complete` of beats.js). A page gives what it has when it is accepted; beats added later bring none.

6y5. DONE The Plugins panel has two tabs (`plugins` in cloud/site/panels.js): Normales (what this computer has installed, and the
   app's own) and Mapeados, each preset with its percent and what it was measured on. A real effect takes the map of its
   plugin into the song (`carry_maps`), so the browser plays it; one never mapped is silent there, and the row says so.

6y6. DONE The Mac said "No se pudo guardar" for ever once the cloud's song had another date than the one it knew (seen on the
   owner's Mac: it knew 9:02 pm, the cloud had 10:14). `cloud_save` now keeps what is there as a version and saves over it
   when the owner changed it last, and saves a "(copia)" beside it when somebody else did. Test against a local library:
   `a_song_that_changed_in_the_cloud…` (ignored; `YC_API`, `YC_SESSION`). Also: the preset in use is legible on light colours.

6y7. DONE The recorder by itself (`auto_capture`): a track still called by the plugin it had before is renamed to the one it
   has (`name_by_plugin`; the owner got a Hybrid recorded as "Purity"), and a recording that an older copy of that plugin
   plays as well (`same_copy`, within 8 points) is dropped for that copy: Hybrid's state differs each time, so the same
   "13 Soft Sine Pad" was kept four times. The copies made before stay until the owner says.

6y8. DONE In the Mac app's column over a song, the pages the library had open (a project, the bin, a plugin) hide (`.aside`),
   and the notices of a recording stay on one line (`imitating_ui`).

6y9. DONE `‹ Salir` on the Mac stops the song: the library was only drawn over the studio, which played on.

6y10. DONE One preset mapped, and presets that sound when picked. (a) Plugins > a plugin > `Mapear un preset individual` (under
    `Agregar más categorías`, in its `⋯`, under the categories of mac.js, and where a plugin tells of no categories): only in the
    Mac app (`one=1` in the page's address), by `{do:"one", uid}` (`bank::Ask::One` > `imitate`). The strip over the song has
    `Mapear este preset`, which now RECORDS as a category does (`Whose::Picked`), stays for another and ends with `Listo`, back
    in the library; `Mapear sus perillas` is what that button did before. Purity's state says its preset's name (byte 26) and,
    in its 115,257 bytes, its category's number (114,638) and its own (114,640): `mapper::bank::preset_in`; seen in four real
    states. With a category the account replaces the preset of that name. (b) Recorded is not uploaded: the page is told
    `recording.sending` (how many are left) until the last is in the account, and then lists the plugins again, also with its
    sheet closed (`ycPane.changed`). The owner saw 54 of 66 of Bell & Perc for that. (c) The web: a preset picked while it was
    only listed downloaded and did nothing until picked again; it now goes in by itself (`preset_picker::wait_soundfont`,
    `State::coming`). Tried with Surge XT on Linux and the owner's song in Chrome, not on the Mac nor in Safari.

6y11. DONE No more «(sin conexión)» songs. Cause, seen in the live counters (`exceededResources`, 12 in 10 minutes): a save of
    the owner's 3 MB song took more CPU than the free plan gives, most of it D1's bytes as lists of numbers; the error came
    after the database had the save, so the Mac took the cloud for away, saved in the Drive from an older version, and
    `bringIn` made it a song of its own, again and again. (a) `bringIn`: for one's own song the last of the two stays and the
    other goes to its versions (`both`); equal files, nothing. A new song only when it is in the bin (same name) or a
    friend's («(copia)»). (b) `_bytes.js`: song files and sounds' parts go to D1 by `unhex(?)` and come by `hex(data)`,
    about an eighth of the CPU in Node. (c) The Mac (`api::send`) and the studio (`api`) ask twice more when a GET or PUT is
    answered 5xx without JSON, before going to the Drive.

6y12. DONE The live database reached D1's 500 MB (2027-01-01 11:34 UTC); `song_backups` was 219 MB of it: 30 copies of a 3 MB
    song, one per 3 minutes. (a) A song over 200 KB has one per 10 minutes, and its copies go to its owner's Drive as blobs
    (`lighten`): the row stays, its `data` being `yc-blob:<hash>` (`_bytes.js`, no schema change), read by `oneVersion`. One
    moves with each copy made, and one each time `drive-songs` is asked for, so the library open in the web or the Mac empties
    them. (b) Then, two parts at a time, the sounds, versions and beats' files still in `blob_chunks` (`lightenBlobs`); `MINE`,
    so `Mover al Drive` too, now has versions' and beats'. (c) Nothing leaves the database before Google holds the same
    bytes; a copy past the last 30 takes its blob and its Drive files along (`dropBlob`, `UNUSED`).
6y13. DONE Previews recorded with the real plugins, and a studio that downloads through a bad connection (2027-01-01).
    (a) Caleb: the library's preview of a song with plugins should be a recording, not the browser's imitation. While the
    Mac app shows the library, it renders the newest version of each song nothing did this for (`src/app/cloud/hear.rs`,
    `GET unheard?mac=1`) offline with the plugins installed there, and its MP3 takes the browser's place
    (`song_versions.heard`, additive, on the live D1). The browser's never replaces it. A song with a plugin the Mac lacks
    stays as it was; a version the app died in the middle of is not tried twice (`cloud-hearing`, by the session). A
    version made on the phone has the browser's until the Mac app is open. Tried with Surge XT on Linux, two songs on two
    states; not with Purity on a Mac. (b) "TypeError: Load failed" on a blank studio (iPhone): the wasm's download was cut.
    The loader in `index.html` now goes on where it was, 5 times; an error that is still one says so in words.
6y14. DONE The Mac made no previews (Caleb, 2027-01-01, build 103). The app's own list (`Cloud::library`) stays empty while
    the library's page shows it all (`whole_page`), and `hear_frame` took that for the cloud being away. Linux has no page,
    so the trial of 6y13 missed it; now tried with the page's path forced on: nothing before, both songs after.
6y15. DONE The studio apart from the library (Caleb, 2027-01-01). Leaving used to cover the song only. `Cloud::closing`
    (`close_song`): it is hushed, its take ends, it leaves the room, is saved, becomes a version, and the editor is blank;
    whatever waits (`leaving`: another song, `Mapear`) goes after. The same at exit (`close_at_exit`, 12 s at most) and for
    a song replaced in the editor (`detached`). Under the library nothing typed or played reaches the studio (`covered`).
    `Mapear` has a workbench of its own, never a song. The app's own header is gone where the page is the whole library,
    and a cloud that stumbled is looked for again (`look_for_cloud`).
    Web: the way out stops the sound; a closed tab makes the version (`pagehide`); a visit that saved nothing makes none.
    `link_maps` no longer marks the song as changed: looking at a song on a phone made a version of it with stand-ins.
    The browser no longer keeps as a version's audio one that lacks plugins (`lacks_plugins`): the Mac makes it.
    "Se cerró sin salir" is a banner (`waits`) and a sheet before opening, until one of the two is picked.
    503 on recovering (song of 3 MB): versions and big copies are made by the database alone (`ofSong`, `lighten`), and
    their parts go to the Drive one at a time (`lightenBlobs`). Such a blob's name is not the hash of its bytes.
    Songs without a cover take the profile photo; the whole player fits any window; artists and cover on the lock screen.
    The Mac workflow's jobs publish together without leaving a zip and a number that do not match.
    Trial of leaving, mapping and quitting: `leaving_the_studio_closes_the_song` (ignored, needs the API at `YC_API`).
    Tried on Linux (real app with amsynth, web build in Chromium). Not on a real Mac or iPhone.
6y16. DONE The presets a song plays, on the phone (Caleb, 2027-01-01). `hear.rs` records, after the preview of a version, each
    preset its plugins are in that the account has no recording of: key by key, not the song. `capture::key` (the
    plugin's state with what comes after it) tells a sound; `plugins.states` has the keys of each recording, and the
    editor finds it by them (`sounds/` lines, `ProjectFiles::recording_of`), else by the preset's name, and puts it in
    place of a wrong copy a song was saved with. Third-party effects that are on are in the recording, with ours between
    them, and its name says so (` + Pro-Q 4`); the engine skips them then (`capture::within`). `song_versions.heard` 2:
    previewed and recorded. `plugins.in_song`: the label "Grabado en canción", which nothing takes away. An account's old
    map of a whole plugin no longer goes over a recording (`maps::link`). Only Purity tells its preset's name here.
    Tried with Surge XT on Linux, not with Purity on the Mac.
6y17. DONE Covers no longer blink (`dress` keeps the one that shows, and loaded pictures), the whole player's times are apart
    from its bar, and its line says which version plays (2027-01-01). Site only.

6y18. DONE The logo is Caleb's strawberry (`assets/branding/README.md`; Mac `AppIcon.icns`, web, home screen, in-app glyph in
colour) and what people see says "YC Studio" (`APP_NAME`). Data folders keep the name `FOLDER_NAME` = "Honeydew": never change
it. Honeydew's credit and licence stay in the sound credits screen, the README and the notices.

6y19. DONE The studio has no main menu (Caleb: songs open and save in the library). `main_menu::settings_only()`: the menu is its
settings alone, on the web and the desktop. Web: no button, `Exportar` and `Ajustes` in the page's `⋯` (panels' `export`,
`settings`). Mac: a `⋯` where the logo was, with Salir, Exportar, Ajustes and Discord (`studio_options`). The base's own
"new version" notice no longer shows.

The Mac from the phone, first part (published 2027-01-02 with the owner's yes):
   - `crates/stage`: a plugin in a process of its own, its window under the desktop picture (nothing on the screen), the
     picture of what changed and its sound sent out, fingers, wheel, text and notes taken in. `apart.rs` and `mac.rs` keep
     it from the Mac's pointer, Finder, browser, file dialogs and alerts.
   - `src/app/discord/{bridge,stage,friends}.rs`: it goes over the existing relay (`cloud/discord-relay`, unchanged).
     `friends.rs` is "Compartir mi Mac": a room for each friend, who may only list, open and record plugins (`allowed`).
   - Page: `cloud/site/mac-window.js` (window, pairing, which Mac, `sound`), `panels.js` (a rack's arrow), `studio-cloud.js`
     (`recorded`). What a plugin is left at is the song's (`left_at`, `src/app/panels.rs`), reaches who has the song open
     (`merge_channel`, `load_given_states`), and once the window closes the Mac records it in the background
     (`mapper::bank::sound`, one light Ogg) and the page keeps it in the account of whoever asked, known by
     `capture::key`.
   - `src/app/background.rs`: once a phone is paired, an icon by the clock (pause, open at login, quit), a launch agent
     with `--background`, and closing the window only hides it.
   - Checks on GitHub's Macs with open-source plugins: "Stage check" (pictures on `stage-shots-*`) and "Background check"
     (`tools/phone-check.mjs`, pictures on `background-shots`). To confirm on the owner's Mac: Purity, and whether macOS
     asks for the screen recording permission.
   - With it: A cuts at the playhead and Delete deletes (`EditKey::Slice`); the library player's side buttons go to the
     start and the end. A tapped clip has a bar of icons under it (`FloatingRow::show_bar`, `ClipOp`): delete, copy,
     paste, cut, duplicate, snap, edit, and `...` apart. What floats over the playlist steps aside for it (`row.over`), and
     a short clip under it does not take its touches (`row.beside`: egui prefers thin widgets).
   - To see a phone in Chromium at two pixels a point: `--force-device-scale-factor=2 --window-size=390,844` and no
     viewport of Playwright's, whose `deviceScaleFactor: 2` draws the canvas wrong and misplaces every tap.
The Mac from the phone, second part (published with it): downloads and installs, for the user's own phone only.
The straight connection (2027-01-02, `crates/direct`): WebRTC between the phone and the Mac for a plugin's window, its sound and
its touches; the relay carries the offer and the answer (`{direct}`) and goes on with all where the two do not reach each
other, and for friends (each end learns the other's address). In the same Wi-Fi macOS asks for "local network". Tried
against Chromium (`a_page_gets_it`, ignored), and through the bridge; not on a real phone.

One preset from the phone (2027-01-02, `cloud/site/mac-window.js`): under a plugin's window, "Grabar este preset", or "Ver en
Biblioteca" when the account has it. The page asks the window for its state (`keep`), reads the preset's name in it (Purity and
Hybrid; the user names any other), has the Mac record that state (`do: "sound"`) and keeps it with `ycPlugins.save`. "Grabar
otra vez" makes a second one and never goes over the first. Not in the studio, where a song's plugin is recorded by itself.

A friend's own recordings with this Mac (2027-01-02, asked by the user): a friend (`discord/friends.rs`) may pick categories and
presets, which go to THEIR account and never to the Mac's. `Lent` (`app/cloud/bank.rs`) records to a temporary folder with no
account; `Stage::lend` sends each preset (bytes of kind 4, then `lent`), their page keeps it (`keep` in mac.js) and answers
`got`; without it the preset is sent again every 20 s, for 5 minutes. One recording at a time on a Mac. Then the page asks
whether to share it with the Mac's owner (`ycMacWindow.offer`), who gets it in Solicitudes.

Whole plugins shared, and presets twice on the list (2027-01-02). `plugin_shares`: a plugin (each of its `source` names), or an
outermost category of it, for a friend who accepts once (`share_requests`, type `plugin`); what is recorded later is theirs
too (`BY_PLUGIN` in the API). `share()` in plugins.js. The list leaves out a map's own sound under two names (the same PRMS,
PLUG and PSTA: Hybrid's "General" was its "13 Soft Sine Pad") and the map of a preset that is recorded (`p.out`, `p.map`);
nothing is deleted. Hybrid's state says its preset, "05 Soft Pads/13 Soft Sine Pad" (`PluginRef::preset`); Nexus 5's is
encrypted. What a plugin does not tell the app calls "Sonido" and the account numbers, and `plugins.track` keeps the
track's name, by which beats find it.

Room (2027-01-02): what the phone brings leaves the Mac 5 GB (`downloads::KEEP`, `fits`): asked before a torrent, an upload,
   an unpacking or an installation, and watched each second while something comes (`errands.rs`, `weigh`); the phone's page
   shows what is free. Updates: macOS may refuse the app replacing itself ("App Management"), since it has no developer's
   signature: `mac_update.rs` then leaves the old one, opens it, and the notice says what to do. An Apple Developer ID would
   end that, the repeated permissions and the "open anyway" of the first time; the owner knows.
Smoother (2027-01-02): everything for the phone goes on one line, so the sound goes first (`bridge.rs`, `line_up`, a small
   send buffer, no Nagle) and pictures in small parts; while a finger moves something they are light (`Picture::light`,
   `Browser::weigh`) and sharp once still; the page plays as far ahead as the network asks (`player` in mac-window.js).
   Names: "Conectar mi cel" (the code) and "En vivo con amigos" (the Discord bot) are apart, both in sight in Plugins only (`quick`,
   index.html). A page's "not a robot" check knows the hidden Chrome: it is not disguised; the page says so after 12 s and
   "Pegar un link" is the main way. Possible next: real video straight to the phone, for plugins.
   - `crates/browser`: the user's Chrome, hidden (`--headless=new`), with a profile of its own, over DevTools' pipe.
     Extensions of the store are fetched, unpacked and loaded (Chrome's own "add" does nothing there).
   - `crates/downloads`: torrents (librqbit; they do NOT go through the browser's VPN extension, and the page says so), what a
     zip, dmg or pkg holds and who signed it, plugins copied into place, packages installed with `sudo -S`. `start()` picks
     the cryptography of every rustls connection: call it first in any new program, or they panic.
   - `crates/stage/src/outside.rs`: an installer's or macOS's password window, on the Mac's screen, seen and touched from the
     phone. It needs Screen Recording and Accessibility (`missing()`); the ad-hoc signature changes with each build, so
     macOS may ask again after an update.
   - `src/app/discord/errands.rs`: the thread that does it, `{browse}` and `{shelf}` messages; `None` for a friend's key. The
     password passes through the relay, encrypted on the way as all of it, and is neither kept nor logged.
   - Page: `cloud/site/mac-browser.js`, opened from the library's Mac panel ("Descargar e instalar en tu Mac").
   - Checks: "Errands check" (`tools/errands-check.mjs`, pictures on `errands-shots`), "Browser check".
  Beats, 2027-01-02: a row kept from a song as notes can take another sound (`changeHit`), becoming an ordinary row when
  steps say its notes; `beats/found` also looks for an old rack's samples in the user's Sounds, by file name.
  Studio, 2027-01-02: the channel rack's `Agregar sonido` opens the Beats sound picker (`ycBeats.sounds`, panel `sounds`);
  each pick is a `.ycbeat` of mode `add`, a pad more in the song's last drums with room (16), or in new ones.

## Task details

### 5. "Canción desde un beat"
In the web library's "+ Nuevo" sheet (`cloud/site/index.html`), between "Canción nueva" and "Carpeta nueva": pick one
audio file (any of `ycLib.AUDIO`; no `accept` filter on iPhone), ask for the song's name (default: the file name
without extension), upload the audio (`ycLib.uploadBlobs`, with the same progress bar as the zip import), create a new
song that already holds one audio track with that beat as an audio clip at bar 1, and open it. Build it as a ZIP with
a minimal `.flm` plus the audio (see `importZip` and `cloud/site/studio-cloud.js`), or add a hook in
`globalThis.ycstudioCloud` that adds the clip when the song opens with a `beat` parameter, then autosaves. The song
must save to the cloud with its sound (song_sounds). Offer the same in the desktop library's "+ Nuevo"
(`src/app/cloud.rs`, `toolbar_ui`).

### 6. Freeze
Suggested design (simplest that works on the phone with no web changes): "bounce in place".
- Desktop channel menu: "Congelar (Freeze)". Render that one channel with its plugins and inserts to a WAV, bar 1 to
  the song's end: `render::Render` with `RenderSpec { solo: Some(channel), master_effects: false, .. }`, driven like
  `project_files::export::Job` does for stems (`Split::Flp` already renders each channel to a WAV; reuse its encoder
  path). Plugins render offline through `crate::plugins::rendering`. Run it in time slices like the Save dialog's
  render so the UI stays responsive, with a progress overlay.
- Keep the WAV in the user folder (`My Recordings/Freeze/<song> - <channel>.wav`, via `files.keep_saved` or
  `write_user_file`) and add a new AudioClip channel named "<channel> (congelado)" right after the original, with the
  WAV as one clip at bar 1 (see `app/file_drop.rs` `place_clips` / `file_drag::send`). Mute the original channel
  (keep its plugin and state untouched). The cloud save uploads the WAV as a song sound, so the web plays it.
- "Descongelar": remove the frozen channel and unmute the original. "Re-congelar" = both.
- Out of date: store a hash of the original channel's clips + plugin state in the frozen channel's label or a song
  field; show a small "desactualizado" mark when it differs.
- On the web nothing new is needed: the frozen channel is a normal audio channel; the muted plugin channel is
  silent there anyway.
Original request:
Third-party plugins only run on the desktop; the web swaps them out. Add "Freeze" to a channel's menu on desktop:
render the channel with its plugins (and its mixer insert chain if the plugins sit there) to a WAV from bar 1 to the
song's end, with the existing offline render code (see the FLP "Include rendered audio" option in
`src/ui/save_dialog.rs`). Store it in the song as that channel's frozen audio and upload it with the song's sounds.
Where the plugin can't run (the web, or a desktop without it), play the frozen audio in its place at bar 1, with the
channel's volume and pan. Where it can, play the live plugin. Mark frozen channels, offer "Unfreeze" and re-freeze,
and show when a freeze is out of date. Never lose the plugin's own state.

### 7. Self-update on the Mac
On launch (and at most every few hours while open) check the `mac-latest` release (GitHub API
`repos/playboicaleb/ycstudio/releases/tags/mac-latest`; compare the build's commit, embedded at compile time, with the
release's). If newer, download `YC-Studio-Mac.zip` in the background, verify it (size, and a SHA-256 published next to
it in the release; add that to `.github/workflows/mac-app.yml`), unzip to a temp folder, and on the next quit (or a
"Reiniciar para actualizar" notice) replace the running `YC Studio.app` and relaunch. Never touch
`~/Documents/YC Studio`. On any failure keep the current version and retry later.

### 8. Merge and deploy
When everything is green: merge `mac-build` into `cloud-library`, push, rebuild the web site and push `gh-pages`.
Check that https://ycstudio.pages.dev still opens and that the Mac download is the new build.

# Task status

Update this file after each task (DONE + commit hash). The full task descriptions are below the list.

0. TODO Two `cargo test --lib` failures from the ruler zoom buttons (they narrow the ruler/playhead area):
   `app::tests::editor_wiring::the_playlists_playhead_shows_only_over_the_grid_and_fades_in_there` and
   `ui::main_screen::tests::the_time_ruler_and_the_grid_start_t_after_the_column_on_a_background_ruler_row`.
   Decide whether the layout or the test is wrong and fix it, so CI goes green.
1. DONE (b76f23a) Push the ruler zoom fix.
2. DONE (9021d4a) Ad-hoc sign the Mac app and zip it with ditto (still to confirm on the owner's Mac).
3. DONE (2536f72) Cloud library with login as the start screen, saved
   session, autosave that never saves an empty or half-opened song. Left: "Canción desde un beat" entry (task 5).
4. DONE Plugin editor windows attached to the app and sized for Retina (920de30, 5024e8e). Owner says they work.
5. DONE (see git log: "Canción desde un beat") "Canción desde un beat" (web + desktop "+ Nuevo"). Web flow not yet
   tested end to end on an iPhone.
6. TODO Freeze tracks with third-party plugins so the phone can hear them.
7. DONE (see git log: "Mac self-update") `src/app/mac_update.rs` + `YC-Studio-Mac.txt` in the release. Not yet tested
   on a real Mac: check that a build installed in /Applications updates itself to the next run.
8. TODO Merge `mac-build` into `cloud-library`, deploy the web, check the site and the Mac download.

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

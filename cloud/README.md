# YC Studio cloud library

The start screen (Biblioteca), accounts and cloud saving, on Cloudflare Pages with D1.

- `site/index.html`: the library: projects and folders, `+ Nuevo` (song, folder, import of `.flp`/`.flm`/MIDI), sort,
  sharing, the "Compartido conmigo" tab.
- `site/studio-cloud.js`: inlined at the top of the editor's page (`studio.html`). It opens `studio.html?song=<id>`
  by dropping the song's file on the editor, and sets `globalThis.ycstudioCloud`, which the editor calls for every
  save and, once edits settle, every autosave (`src/project_files/web.rs`).
- `functions/api/[[path]].js`: the API (Pages Functions), with D1 bound as `DB`.
- `functions/_google.js`: a user's own Google Drive as the store of their sounds. It needs the secrets `GOOGLE_CLIENT_ID`
  and `GOOGLE_CLIENT_SECRET` in the Pages project; without them sounds stay in D1. The files are laid out in folders as the library is (`tidyDrive`). `node --test cloud/test.mjs` runs the
  API against an SQLite database and a stand-in for Google.
- `functions/_songs.js`: each song's project in its owner's Drive too, copied after every save (`mirror`) and made up for
  when the library opens (`catchUp`). With D1 away (its free reads of the day used up) the routes under `api/away/` open
  and save songs in the Drive alone, by a sealed cookie that only opens the user's own Drive (`readPass`); D1 takes those
  saves in afterwards (`bringIn`), as a song of their own where it has a newer one.
- `import-cron/worker.js`: a Worker of its own, run every minute, that goes on with Google Drive imports while no page is
  open. Without it an import goes on only while the library is open (`BACKGROUND_IMPORTS` in `site/index.html`).
- `site/beats.js`: the library's "Beats" tab and the editor's `Beats` sheet, inlined in both pages; `site/drums/` holds the
  built-in drums it plays (`cargo run -p honeydew-audio --example drum_wavs -- cloud/site/drums`).
- `site/plugins.js`: the library's "Plugins" tab: every recorded preset and effect is tried there, with no song. SFZ
  presets play in the page; mapped ones and effects are rendered by the engine (`render_beat_with`, `render_effect`).
- `schema.sql`: the D1 tables. Everything is private to its owner; a row in `shares` opens one song or one folder
  (and all inside it) to one user, to read or to edit,
  and one in `beat_shares` a page of beats. Until that user accepts, it is a row of `share_requests` and opens nothing.

Build and publish: `tools/web-dist.sh` (or `trunk build --release` + `wasm-opt`), then
`tools/cloud-site.sh dist <gh-pages checkout>` and push the gh-pages branch: the Pages project builds from it with no
build command. Locally: `wrangler pages dev <site> --d1 DB=<database id>` from inside the site folder.

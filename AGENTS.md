# Working on YC Studio (for Codex and other coding agents)

YC Studio is a fork of Honeydew (Rust/egui DAW). Branches: `mac-build` (work happens here), `cloud-library`
(main: web + Cloudflare), `gh-pages` (the built web site served at https://ycstudio.pages.dev).

## Before you start (every session)

1. `git fetch origin && git checkout mac-build && git pull --ff-only`. Someone else (another agent) may have pushed.
2. Read `HANDOFF.md` in this folder: it says which tasks are done and which one is next. Start at the first one not
   marked DONE. Do not redo done work.
3. Check the tools, and install what is missing without asking:
   - Rust: `cargo --version`, else `curl https://sh.rustup.rs -sSf | sh -s -- -y && source "$HOME/.cargo/env"`.
   - macOS: `xcode-select -p`, else `xcode-select --install`. Linux: `sudo apt-get install -y libasound2-dev pkg-config`.
   - Pushing: `git push --dry-run origin mac-build`. If it asks for a username, run `gh auth login --web` then
     `gh auth setup-git` (install `gh` with Homebrew if missing). The owner completes the browser login.
   If something still fails, say exactly which command and error, and stop. Never ask for passwords or tokens in chat.

## While you work

- One commit per task on `mac-build`, pushed right away, so nothing is lost if the session ends.
- After each task, edit `HANDOFF.md`: mark it DONE with the commit hash and one line on what is left, and push that too.
- Keep `cargo fmt --check`, `cargo clippy --lib -- -D warnings` and `cargo test --lib` passing. CI runs clippy with
  `-D warnings`, so run it before pushing.
- After pushing, check the "CI" and "Mac app" workflow runs. macOS runners can wait in the queue for a long time; that
  is not a failure. If a Mac job is cancelled with "not acquired by Runner", re-run it.
- Never delete user songs or sounds, never change the D1 schema destructively (only add tables or columns), never
  touch Cloudflare settings.

## Useful facts

- Web site: `tools/web-dist.sh`, then `tools/cloud-site.sh dist <gh-pages checkout>`, then push `gh-pages`. Other
  sessions push to `gh-pages` too: pull or rebase first.
- Cloud API: `cloud/functions/api/[[path]].js` (Pages Functions + D1). Blobs over 1 MB go up in 1 MB parts.
- Desktop cloud library: `src/app/cloud.rs` (+ `cloud/api.rs`). Mac plugin windows: `src/plugins/window.rs`.
- Mac download (always latest): https://github.com/playboicaleb/ycstudio/releases/download/mac-latest/YC-Studio-Mac.zip

-- The cloud library's D1 database (Cloudflare). Everything is private to its owner unless a row in `shares` says
-- otherwise: a share names one song or one folder (and so everything inside it) and one user.
CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY,
  username TEXT NOT NULL UNIQUE COLLATE NOCASE,
  pass_hash TEXT NOT NULL,
  salt TEXT NOT NULL,
  created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
  token TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS folders (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  parent_id TEXT REFERENCES folders(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS folders_owner ON folders(owner_id, parent_id);
CREATE TABLE IF NOT EXISTS songs (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  folder_id TEXT REFERENCES folders(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  ext TEXT NOT NULL DEFAULT 'flm',
  size INTEGER NOT NULL DEFAULT 0,
  color INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS songs_owner ON songs(owner_id, folder_id);
-- A song's file, in pieces under D1's 2 MB per row.
CREATE TABLE IF NOT EXISTS song_chunks (
  song_id TEXT NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  data BLOB NOT NULL,
  PRIMARY KEY (song_id, idx)
);
-- Earlier files of a song (at most one per few minutes, the last 30), to undo a bad save.
CREATE TABLE IF NOT EXISTS song_backups (
  song_id TEXT NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
  created INTEGER NOT NULL,
  idx INTEGER NOT NULL,
  ext TEXT NOT NULL,
  size INTEGER NOT NULL,
  data BLOB NOT NULL,
  PRIMARY KEY (song_id, created, idx)
);
CREATE TABLE IF NOT EXISTS shares (
  id TEXT PRIMARY KEY,
  item_type TEXT NOT NULL CHECK (item_type IN ('song', 'folder', 'sound', 'sound_folder')),
  item_id TEXT NOT NULL,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  can_edit INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL,
  UNIQUE (item_type, item_id, user_id)
);
CREATE INDEX IF NOT EXISTS shares_user ON shares(user_id);

-- Sound files, stored once by their SHA-256 (hex) and named by it: songs and the sound library point at them.
CREATE TABLE IF NOT EXISTS blobs (
  hash TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  created INTEGER NOT NULL,
  ready INTEGER NOT NULL DEFAULT 1 -- 0 while a big file's parts are still coming
);
CREATE TABLE IF NOT EXISTS blob_chunks (
  hash TEXT NOT NULL REFERENCES blobs(hash) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  data BLOB NOT NULL,
  PRIMARY KEY (hash, idx)
);
-- The sounds a song plays, by their path in the editor's user folder.
CREATE TABLE IF NOT EXISTS song_sounds (
  song_id TEXT NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
  path TEXT NOT NULL,
  hash TEXT NOT NULL REFERENCES blobs(hash),
  PRIMARY KEY (song_id, path)
);
-- Who uses a file: looked at for each blob deleted, by the foreign key too.
CREATE INDEX IF NOT EXISTS song_sounds_hash ON song_sounds(hash);
-- The sound library ("Sonidos"): folders (kits) and sounds, private unless shared.
CREATE TABLE IF NOT EXISTS sound_folders (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  parent_id TEXT REFERENCES sound_folders(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  color INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sound_folders_owner ON sound_folders(owner_id, parent_id);
CREATE TABLE IF NOT EXISTS sounds (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  folder_id TEXT REFERENCES sound_folders(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  hash TEXT NOT NULL REFERENCES blobs(hash),
  size INTEGER NOT NULL,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sounds_owner ON sounds(owner_id, folder_id);
CREATE INDEX IF NOT EXISTS sounds_hash ON sounds(hash);

-- Imports of a Google Drive folder's sounds, which the server copies itself, a part of a file at a time
-- (functions/api, "Google Drive"). `token` lets the background Worker (cloud/import-cron) go on with one.
CREATE TABLE IF NOT EXISTS drive_imports (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  token TEXT NOT NULL,
  name TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'running', -- running, full (no room left), done
  total INTEGER NOT NULL,
  done INTEGER NOT NULL DEFAULT 0,
  skipped INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS drive_imports_owner ON drive_imports(owner_id);
CREATE TABLE IF NOT EXISTS drive_import_items (
  import_id TEXT NOT NULL REFERENCES drive_imports(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  drive_id TEXT NOT NULL,
  resource_key TEXT,
  folder_id TEXT NOT NULL,
  name TEXT NOT NULL,
  status INTEGER NOT NULL DEFAULT 0, -- 0 to do, 1 done, 2 skipped
  part INTEGER NOT NULL DEFAULT 0, -- the next part to copy
  tries INTEGER NOT NULL DEFAULT 0,
  lease INTEGER NOT NULL DEFAULT 0, -- not to be taken before this time
  PRIMARY KEY (import_id, idx)
);
CREATE INDEX IF NOT EXISTS drive_import_items_next ON drive_import_items(import_id, status, lease, idx);

-- A user's own Google Drive as the store of their sounds (functions/_google.js). Tokens are kept encrypted.
CREATE TABLE IF NOT EXISTS google_accounts (
  user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  refresh_token TEXT NOT NULL,
  access_token TEXT NOT NULL,
  expires INTEGER NOT NULL,
  folder_id TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'on', -- on, off (kept to read, new sounds go to D1), full, lost (to connect again)
  created INTEGER NOT NULL,
  tidied INTEGER NOT NULL DEFAULT 0 -- when its files were last compared with the library
);
-- The parts of a blob kept in a Drive; any other part is in blob_chunks.
CREATE TABLE IF NOT EXISTS drive_chunks (
  hash TEXT NOT NULL REFERENCES blobs(hash) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  size INTEGER NOT NULL,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  file_id TEXT NOT NULL,
  place TEXT, -- the folder and name its file was last given there; null for a new one, named by its hash
  PRIMARY KEY (hash, idx)
);
-- The songs copied to their owner's Drive (functions/_songs.js): `version`, the song's `updated` then. It outlives the
-- song, whose files are still to be deleted there. `turn` goes up when a song's sounds change, which `updated` does not tell.
CREATE TABLE IF NOT EXISTS drive_songs (
  song_id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  version INTEGER NOT NULL DEFAULT 0,
  turn INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS drive_songs_user ON drive_songs(user_id);
-- The folders made inside a user's YC Studio folder (`root`). The id is written down before the folder is made.
CREATE TABLE IF NOT EXISTS drive_folders (
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  root TEXT NOT NULL,
  path TEXT NOT NULL,
  id TEXT NOT NULL,
  made INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (user_id, root, path)
);

-- The "Plugins" section: an instrument recorded key by key (src/app/capture.rs) or made from one note. It is a sound
-- folder, with its SFZ and samples as sounds in it, so sharing and deleting it are the folder's; this row marks it.
CREATE TABLE IF NOT EXISTS plugins (
  folder_id TEXT PRIMARY KEY REFERENCES sound_folders(id) ON DELETE CASCADE,
  source TEXT NOT NULL, -- the plugin it was recorded from, or "Desde un audio"
  percent INTEGER, -- how alike it measured to the original; null when that was not measured
  -- What `percent` was measured on: 'setting' (this very preset), 'knobs' (the average with an effect's knobs moved about) or
  -- 'recording' (a recorded instrument). They are not to be compared with one another.
  measured TEXT, -- added 2026-12-28: ALTER TABLE plugins ADD COLUMN measured TEXT
  identity TEXT, -- the plugin's format and id, "VST3 ABCD…" (added 2026-12-31: ALTER TABLE plugins ADD COLUMN identity TEXT)
  category TEXT, -- the plugin's own category of the preset (added 2026-12-28: ALTER TABLE plugins ADD COLUMN category TEXT)
  -- What it is the sound of, with a space between: a plugin's state with the effects after it (`song::capture::key` in the
  -- app), by which a song finds it where the plugin is not (added 2027-01-01: ALTER TABLE plugins ADD COLUMN states TEXT)
  states TEXT,
  in_song INTEGER, -- 1: the app recorded it of a song that plays it (added 2027-01-01: ALTER TABLE plugins ADD COLUMN in_song INTEGER)
  -- The track it was recorded of, which names its files, where the plugin does not tell its preset's name: a beat finds it by
  -- that (added 2027-01-02: ALTER TABLE plugins ADD COLUMN track TEXT)
  track TEXT,
  created INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sounds_folder ON sounds(folder_id);
-- A plugin shared whole (`category` ''), or an outermost category of it: what is recorded later too (added 2027-01-02).
CREATE TABLE IF NOT EXISTS plugin_shares (
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  source TEXT NOT NULL, -- as `plugins.source`
  category TEXT NOT NULL DEFAULT '',
  created INTEGER NOT NULL,
  PRIMARY KEY (user_id, owner_id, source, category)
);
CREATE INDEX IF NOT EXISTS plugin_shares_owner ON plugin_shares(owner_id);
-- A user's favourite presets.
CREATE TABLE IF NOT EXISTS plugin_stars (
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  folder_id TEXT NOT NULL REFERENCES plugins(folder_id) ON DELETE CASCADE,
  created INTEGER NOT NULL,
  PRIMARY KEY (user_id, folder_id)
);
-- The presets a plugin's recording left out; `wanted`: the user asked for this one.
CREATE TABLE IF NOT EXISTS plugin_skipped (
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  source TEXT NOT NULL,
  category TEXT NOT NULL DEFAULT '',
  name TEXT NOT NULL,
  reason TEXT NOT NULL DEFAULT '',
  wanted INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (user_id, source, category, name)
);
-- The names of the instrument plugins on a user's computer, and who may see them to ask for one.
CREATE TABLE IF NOT EXISTS pc_plugins (
  user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  list TEXT NOT NULL, -- JSON: [{ name, vendor }]
  updated INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS pc_viewers (
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (owner_id, user_id)
);
CREATE TABLE IF NOT EXISTS plugin_requests (
  id TEXT PRIMARY KEY,
  from_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  to_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  plugin TEXT NOT NULL,
  note TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'open', -- open, done, no
  created INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS plugin_requests_to ON plugin_requests(to_id, state);

-- What someone wants to share and the other has not answered yet: accepted, it becomes a row of `shares` or
-- `beat_shares`. Nothing shared shows anywhere else until then.
CREATE TABLE IF NOT EXISTS share_requests (
  id TEXT PRIMARY KEY,
  from_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  to_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  item_type TEXT NOT NULL, -- those of `shares`, 'beat_page', 'beat', 'voice' or 'plugin' (its item_id: { sources, categories })
  item_id TEXT NOT NULL,
  can INTEGER NOT NULL DEFAULT 0, -- `can_edit` or `can` of the row it becomes
  created INTEGER NOT NULL,
  UNIQUE (from_id, to_id, item_type, item_id)
);
CREATE INDEX IF NOT EXISTS share_requests_to ON share_requests(to_id);

-- "Beats": each user's pages of ready-made beats and melodies (cloud/site/beats.js). A beat is JSON: what everyone the
-- page is shared with sees is `data`, `draft` is only its owner's until it is published. A row with neither is a
-- built-in beat as it comes. A removed one keeps all, and comes back with `removed` cleared.
CREATE TABLE IF NOT EXISTS beats (
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  id TEXT NOT NULL,
  page TEXT NOT NULL,
  data TEXT,
  draft TEXT,
  removed INTEGER,
  by TEXT, -- username of who last changed or removed it
  updated INTEGER NOT NULL,
  PRIMARY KEY (owner_id, id)
);
-- What a beat was before each change, the last 20.
CREATE TABLE IF NOT EXISTS beat_history (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  beat_id TEXT NOT NULL,
  data TEXT NOT NULL,
  by TEXT,
  created INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS beat_history_beat ON beat_history(owner_id, beat_id, created);
CREATE TABLE IF NOT EXISTS beat_pages (
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  id TEXT NOT NULL,
  data TEXT NOT NULL, -- JSON: { name, kind: "steps" | "notes", genres: [name] }
  created INTEGER NOT NULL,
  PRIMARY KEY (owner_id, id)
);
-- Who sees a page besides its owner, and what else they may do there: `can` adds up 1 add, 2 change, 4 remove,
-- 8 hear and use its exact sounds.
CREATE TABLE IF NOT EXISTS beat_shares (
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  page TEXT NOT NULL,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  can INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (owner_id, page, user_id)
);
CREATE INDEX IF NOT EXISTS beat_shares_user ON beat_shares(user_id);
CREATE TABLE IF NOT EXISTS beat_copies (
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  id TEXT NOT NULL,
  data TEXT NOT NULL,
  updated INTEGER NOT NULL,
  PRIMARY KEY (user_id, id)
);
-- Examples to teach a future assistant with, only from users who said yes: steps, notes, tempo and tips, never audio.
-- Saying no again deletes theirs.
CREATE TABLE IF NOT EXISTS beat_learners (
  user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  since INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS beat_examples (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind TEXT NOT NULL, -- page, copy, studio (put in a song), song (kept from one)
  source TEXT, -- the beat it came from
  data TEXT NOT NULL,
  created INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS beat_examples_user ON beat_examples(user_id, created);

-- What each user marked as a favourite in Beats: `beat:owner/page/id` or `sound:hash`.
CREATE TABLE IF NOT EXISTS beat_stars (
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  key TEXT NOT NULL,
  created INTEGER NOT NULL,
  PRIMARY KEY (user_id, key)
);

-- The bin ("Papelera", functions/_trash.js): what a user deleted, for 30 days. (Added 2026-12-31.)
CREATE TABLE IF NOT EXISTS trash (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind TEXT NOT NULL, -- song, folder, sound, sound_folder, plugin, beat, page or voice
  name TEXT NOT NULL,
  data TEXT NOT NULL, -- JSON: where it was and who it was shared with, or the thing itself
  created INTEGER NOT NULL -- when it was deleted
);
CREATE INDEX IF NOT EXISTS trash_owner ON trash(owner_id, created);
-- The user's voice presets: the effects of a vocal track with their settings. (Added 2026-12-31.)
CREATE TABLE IF NOT EXISTS voice_presets (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  data TEXT NOT NULL,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS voice_presets_owner ON voice_presets(owner_id);

-- Parts of files kept in someone else's Drive that this user has in theirs too: they came with a beat they accepted.
-- (Added 2026-12-31.)
CREATE TABLE IF NOT EXISTS drive_copies (
  hash TEXT NOT NULL REFERENCES blobs(hash) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  file_id TEXT NOT NULL,
  PRIMARY KEY (hash, idx, user_id)
);
CREATE INDEX IF NOT EXISTS drive_copies_user ON drive_copies(user_id);

-- Projects (functions/_projects.js). (Added 2026-12-31.) What a song has besides its file: `edited`, when it was last
-- changed, while no version has that; `by`, who did; `live`, the studio session and revision of the last save; `room`,
-- where those in the studio meet; `link`, the token that lets whoever has it in (`link_can`: to edit).
CREATE TABLE IF NOT EXISTS song_info (
  song_id TEXT PRIMARY KEY REFERENCES songs(id) ON DELETE CASCADE,
  cover TEXT, -- pictures
  edited INTEGER,
  by TEXT, -- username
  live TEXT,
  room TEXT,
  link TEXT,
  link_can INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS song_info_link ON song_info(link);
-- A song as it was each time the last one left the studio. `file` and `audio` are blobs; `sounds`, JSON [{ path, hash }].
CREATE TABLE IF NOT EXISTS song_versions (
  id TEXT PRIMARY KEY,
  song_id TEXT NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
  created INTEGER NOT NULL,
  by TEXT, -- username
  name TEXT,
  ext TEXT NOT NULL,
  size INTEGER NOT NULL,
  file TEXT NOT NULL REFERENCES blobs(hash),
  audio TEXT,
  sounds TEXT NOT NULL,
  heard INTEGER -- 1: the app of a Mac made `audio`; 2: and has recorded the presets its plugins are in (ALTER TABLE song_versions ADD COLUMN heard INTEGER, 2027-01-01)
);
CREATE INDEX IF NOT EXISTS song_versions_song ON song_versions(song_id, created);
CREATE INDEX IF NOT EXISTS song_versions_file ON song_versions(file);
-- Users' photos and songs' covers, small.
CREATE TABLE IF NOT EXISTS pictures (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  type TEXT NOT NULL,
  data BLOB NOT NULL,
  created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS user_info (
  user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  photo TEXT -- pictures
);

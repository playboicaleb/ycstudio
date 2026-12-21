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
CREATE TABLE IF NOT EXISTS shares (
  id TEXT PRIMARY KEY,
  item_type TEXT NOT NULL CHECK (item_type IN ('song', 'folder')),
  item_id TEXT NOT NULL,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  can_edit INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL,
  UNIQUE (item_type, item_id, user_id)
);
CREATE INDEX IF NOT EXISTS shares_user ON shares(user_id);

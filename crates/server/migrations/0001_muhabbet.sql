-- Muhabbet's schema (docs/PROTOCOL.md). Every time is INTEGER milliseconds
-- since the Unix epoch. AUTOINCREMENT makes sure no id is ever reused: a
-- reused id would make read positions and replies point at the wrong message.

CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    recovery_hash TEXT NOT NULL,
    color TEXT NOT NULL,
    avatar TEXT,
    about TEXT NOT NULL DEFAULT '',
    custom_status TEXT NOT NULL DEFAULT '',
    status_pref TEXT NOT NULL DEFAULT 'online',
    created_at INTEGER NOT NULL
);

CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL
);

-- One row per pair, the smaller user id first.
CREATE TABLE friendships (
    a INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    b INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('pending', 'accepted')),
    requester INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (a, b),
    CHECK (a < b)
);

CREATE TABLE convos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('dm', 'group')),
    name TEXT,
    icon TEXT,
    owner_id INTEGER,
    dm_key TEXT UNIQUE,
    last_activity INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE convo_members (
    convo_id INTEGER NOT NULL REFERENCES convos(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    joined_seq INTEGER NOT NULL,
    last_read_id INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (convo_id, user_id)
);

CREATE TABLE messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    convo_id INTEGER NOT NULL REFERENCES convos(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL,
    kind TEXT NOT NULL DEFAULT 'text',
    text TEXT NOT NULL DEFAULT '',
    attachments TEXT NOT NULL DEFAULT '[]',
    reply_to INTEGER,
    edited_at INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE INDEX messages_by_convo ON messages (convo_id, id);

-- Reactions are ordered by rowid, the order they were made in.
CREATE TABLE reactions (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    emoji TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (message_id, user_id, emoji)
);

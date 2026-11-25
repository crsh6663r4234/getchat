CREATE TABLE user_presence_new (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    mode TEXT NOT NULL DEFAULT 'online' CHECK (mode IN ('online', 'idle', 'invisible', 'dnd')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    custom_status TEXT NULL
);
INSERT INTO user_presence_new(user_id, mode, updated_at)
    SELECT user_id, mode, updated_at FROM user_presence;
DROP TABLE user_presence;
ALTER TABLE user_presence_new RENAME TO user_presence;

//! The guard against GhostChat databases, the self-update restart and the
//! database backups.

use super::*;
use crate::startup::serve_standalone;
use sha2::{Digest, Sha256};
use sqlx::migrate::Migrator;

#[tokio::test]
async fn resolve_keeps_a_missing_or_muhabbet_path() {
    let dir = temp_dir("resolve");
    let missing = dir.join("ghostchat.sqlite").to_string_lossy().into_owned();
    assert_eq!(resolve_database_path(&missing), missing);
    assert!(
        !dir.join("ghostchat.sqlite").exists(),
        "nothing was created"
    );

    let muhabbet = dir.join("muhabbet.sqlite").to_string_lossy().into_owned();
    open_database(&muhabbet).await.unwrap().close().await;
    assert_eq!(resolve_database_path(&muhabbet), muhabbet);

    // A file it cannot read is not a GhostChat database either.
    let unreadable = dir.join("notes.sqlite");
    std::fs::write(&unreadable, b"not a database").unwrap();
    let unreadable = unreadable.to_string_lossy().into_owned();
    assert_eq!(resolve_database_path(&unreadable), unreadable);
}

#[tokio::test]
async fn resolve_moves_off_a_ghostchat_database() {
    let dir = temp_dir("resolve");
    let ghostchat = dir.join("ghostchat.sqlite");
    // GhostChat kept its databases in WAL mode.
    let old = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&ghostchat)
                .create_if_missing(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal),
        )
        .await
        .unwrap();
    sqlx::query("CREATE TABLE conversations(id TEXT PRIMARY KEY)")
        .execute(&old)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations(id) VALUES('direct-1')")
        .execute(&old)
        .await
        .unwrap();
    old.close().await;
    let before = Sha256::digest(std::fs::read(&ghostchat).unwrap());

    let resolved = resolve_database_path(&ghostchat.to_string_lossy());

    assert_eq!(resolved, dir.join("muhabbet.sqlite").to_string_lossy());
    assert_eq!(
        Sha256::digest(std::fs::read(&ghostchat).unwrap()),
        before,
        "the GhostChat database must stay byte-identical"
    );
}

#[tokio::test]
async fn standalone_server_releases_its_port_for_a_self_update_and_listens_again() {
    let server = TestServer::start().await;
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let (control, mut signals) = self_update::ServeControl::new();
    let state = server.state().clone();
    let serving = tokio::spawn(async move { serve_standalone(addr, state, &mut signals).await });
    let health = format!("http://{addr}/health");
    let answers = |client: reqwest::Client, url: String| async move {
        client
            .get(url)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    };
    control.listening().await;
    assert!(answers(server.client(), health.clone()).await);
    control.stop().await;
    // The port is free for the new exe.
    drop(tokio::net::TcpListener::bind(addr).await.unwrap());
    assert!(!answers(server.client(), health.clone()).await);
    control.resume().await;
    assert!(answers(server.client(), health.clone()).await);
    serving.abort();
}

/// `0001_a.sql` and `0002_b.sql` in a folder of `dir`. 0002 is the first
/// one-way migration, so a database at 0001 is backed up before it.
async fn two_step_migrator(dir: &Path) -> Migrator {
    let folder = dir.join("migrations");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("0001_a.sql"),
        "CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL);\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("0002_b.sql"),
        "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;\n",
    )
    .unwrap();
    Migrator::new(folder).await.unwrap()
}

/// A database migrated by `migrator` only up to `last_version`, for upgrade
/// tests: seed it, close it, then let `open_database_with` apply the rest.
async fn database_migrated_to(path: &Path, migrator: &Migrator, last_version: i64) -> SqlitePool {
    let migrations: Vec<_> = migrator
        .iter()
        .filter(|migration| migration.version <= last_version)
        .cloned()
        .collect();
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    Migrator {
        migrations: std::borrow::Cow::Owned(migrations),
        ..Migrator::DEFAULT
    }
    .run(&pool)
    .await
    .unwrap();
    pool
}

fn backup_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".bak"))
        .collect();
    names.sort();
    names
}

async fn seed_user(pool: &SqlitePool, name: &str) {
    sqlx::query(
        "INSERT INTO users(name,name_key,recovery_hash,color,created_at) VALUES(?,?,?,?,?)",
    )
    .bind(name)
    .bind(name)
    .bind("verifier")
    .bind("#1971c2")
    .bind(0_i64)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn self_update_backup_replaces_the_previous_one_with_current_data() {
    let dir = temp_dir("backup");
    let path = dir.join("db.sqlite");
    let db = open_database(&path.to_string_lossy()).await.unwrap();
    seed_user(&db, "first").await;
    let written = backup_before_self_update(&db, &path.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(written, Some(dir.join("db.sqlite.pre-update.bak")));
    seed_user(&db, "second").await;
    backup_before_self_update(&db, &path.to_string_lossy())
        .await
        .unwrap();
    db.close().await;
    assert_eq!(backup_files(&dir), vec!["db.sqlite.pre-update.bak"]);
    let backup = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(dir.join("db.sqlite.pre-update.bak"))
                .read_only(true),
        )
        .await
        .unwrap();
    let mut users = sqlx::query_scalar::<_, String>("SELECT name FROM users")
        .fetch_all(&backup)
        .await
        .unwrap();
    users.sort();
    assert_eq!(users, vec!["first".to_string(), "second".to_string()]);
    let memory = open_database(":memory:").await.unwrap();
    assert_eq!(
        backup_before_self_update(&memory, ":memory:").await,
        Ok(None)
    );
}

#[tokio::test]
async fn a_one_way_migration_writes_one_backup_of_the_old_database() {
    let dir = temp_dir("backup");
    let migrator = two_step_migrator(&dir).await;
    let path = dir.join("db.sqlite");
    let old = database_migrated_to(&path, &migrator, 1).await;
    sqlx::query("INSERT INTO notes(text) VALUES('before')")
        .execute(&old)
        .await
        .unwrap();
    old.close().await;

    let db = open_database_with(&path.to_string_lossy(), &migrator)
        .await
        .unwrap();
    db.close().await;
    assert_eq!(backup_files(&dir), vec!["db.sqlite.pre-0002.bak"]);

    // The backup is a plain SQLite database at the old level with the old data.
    let backup = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(dir.join("db.sqlite.pre-0002.bak"))
                .read_only(true),
        )
        .await
        .unwrap();
    let integrity = sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
        .fetch_one(&backup)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    let level = sqlx::query_scalar::<_, i64>("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&backup)
        .await
        .unwrap();
    assert_eq!(level, 1);
    let notes = sqlx::query_scalar::<_, String>("SELECT text FROM notes")
        .fetch_all(&backup)
        .await
        .unwrap();
    assert_eq!(notes, vec!["before".to_string()]);
    let pinned_column = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM pragma_table_info('notes') WHERE name='pinned'",
    )
    .fetch_one(&backup)
    .await
    .unwrap();
    assert_eq!(pinned_column, 0, "the backup must hold the pre-0002 schema");
    backup.close().await;

    // A second start has nothing pending and writes no second backup.
    let again = open_database_with(&path.to_string_lossy(), &migrator)
        .await
        .unwrap();
    again.close().await;
    assert_eq!(backup_files(&dir), vec!["db.sqlite.pre-0002.bak"]);
}

#[tokio::test]
async fn a_fresh_database_gets_no_upgrade_backup() {
    let dir = temp_dir("backup");
    let migrator = two_step_migrator(&dir).await;
    let db = open_database_with(&dir.join("db.sqlite").to_string_lossy(), &migrator)
        .await
        .unwrap();
    db.close().await;
    assert!(backup_files(&dir).is_empty());
}

#[tokio::test]
async fn an_existing_upgrade_backup_is_not_overwritten() {
    let dir = temp_dir("backup");
    let migrator = two_step_migrator(&dir).await;
    let path = dir.join("db.sqlite");
    database_migrated_to(&path, &migrator, 1)
        .await
        .close()
        .await;
    let existing = dir.join("db.sqlite.pre-0002.bak");
    std::fs::write(&existing, b"earlier backup").unwrap();
    open_database_with(&path.to_string_lossy(), &migrator)
        .await
        .unwrap()
        .close()
        .await;
    assert_eq!(std::fs::read(&existing).unwrap(), b"earlier backup");
    assert_eq!(backup_files(&dir), vec!["db.sqlite.pre-0002.bak"]);
}

#[tokio::test]
async fn upgrade_backups_are_rotated_to_the_three_newest_after_a_new_one() {
    for (existing, expected) in [
        // The new backup is always pre-0002 here, so this database's other
        // backups lie on both sides of it. Names that are no version, and
        // the backups of another database, stay.
        (
            vec![
                "db.sqlite.pre-0000.bak",
                "db.sqlite.pre-0001.bak",
                "db.sqlite.pre-0003.bak",
                "db.sqlite.pre-0004.bak",
                "db.sqlite.pre-account-binding.bak",
                "other.sqlite.pre-0001.bak",
            ],
            vec![
                "db.sqlite.pre-0002.bak",
                "db.sqlite.pre-0003.bak",
                "db.sqlite.pre-0004.bak",
                "db.sqlite.pre-account-binding.bak",
                "other.sqlite.pre-0001.bak",
            ],
        ),
        // Newer backups from before a restore: the one just written stays.
        (
            vec![
                "db.sqlite.pre-0003.bak",
                "db.sqlite.pre-0004.bak",
                "db.sqlite.pre-0005.bak",
            ],
            vec![
                "db.sqlite.pre-0002.bak",
                "db.sqlite.pre-0004.bak",
                "db.sqlite.pre-0005.bak",
            ],
        ),
    ] {
        let dir = temp_dir("backup");
        let migrator = two_step_migrator(&dir).await;
        let path = dir.join("db.sqlite");
        database_migrated_to(&path, &migrator, 1)
            .await
            .close()
            .await;
        for name in &existing {
            std::fs::write(dir.join(name), b"older").unwrap();
        }
        open_database_with(&path.to_string_lossy(), &migrator)
            .await
            .unwrap()
            .close()
            .await;
        assert_eq!(backup_files(&dir), expected);
    }
}

#[tokio::test]
async fn an_upgrade_backup_that_cannot_be_written_stops_the_migration() {
    let dir = temp_dir("backup");
    let migrator = two_step_migrator(&dir).await;
    let path = dir.join("db.sqlite");
    database_migrated_to(&path, &migrator, 1)
        .await
        .close()
        .await;
    // A non-empty directory where the backup's temporary file must go.
    std::fs::create_dir_all(dir.join("db.sqlite.pre-0002.bak.tmp/blocker")).unwrap();
    let error = open_database_with(&path.to_string_lossy(), &migrator)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("backup"),
        "the error must name the backup: {error}"
    );
    let old = database_migrated_to(&path, &migrator, 1).await;
    let level = sqlx::query_scalar::<_, i64>("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&old)
        .await
        .unwrap();
    assert_eq!(level, 1, "nothing may be migrated without a backup");
    assert!(backup_files(&dir).is_empty());
}

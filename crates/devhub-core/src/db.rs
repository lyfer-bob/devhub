//! SQLite (`devhub.db` in the app data folder): cache, history and timesheet. Never secrets.
//! The core owns migrations: a `__devhub_migrations` table with each file's tag and SHA-256 hash.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("migration {0} was changed after it was applied")]
    Changed(String),
}

pub struct Db(Mutex<Connection>);

/// The schema, oldest first. Never edit a file once released: add a new one.
pub const MIGRATIONS: &[(&str, &str)] = &[
    ("0000_init", include_str!("../migrations/0000_init.sql")),
    ("0001_repos", include_str!("../migrations/0001_repos.sql")),
    ("0002_api", include_str!("../migrations/0002_api.sql")),
    ("0003_claude", include_str!("../migrations/0003_claude.sql")),
    ("0004_notion", include_str!("../migrations/0004_notion.sql")),
    ("0005_calendar", include_str!("../migrations/0005_calendar.sql")),
    ("0006_dashboard", include_str!("../migrations/0006_dashboard.sql")),
    // 0007 belonged to a removed feature. Databases that ran it keep its tables, unused.
    ("0008_telegram", include_str!("../migrations/0008_telegram.sql")),
    ("0009_board_gen", include_str!("../migrations/0009_board_gen.sql")),
    ("0010_board_gen_sources", include_str!("../migrations/0010_board_gen_sources.sql")),
];

/// `synchronous = NORMAL` is safe with WAL: a power cut can lose the last write, never damage the
/// file. It saves a disk flush on every write.
const PRAGMAS: &str = "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA temp_store = MEMORY; \
     PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 3000;";

fn hash(sql: &str) -> String {
    Sha256::digest(sql.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Applies the migrations not applied yet, each in its own transaction. Idempotent. Returns the
/// tags it ran.
pub fn migrate(c: &mut Connection, migrations: &[(&str, &str)]) -> Result<Vec<String>, DbError> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS __devhub_migrations (
            tag TEXT PRIMARY KEY NOT NULL,
            hash TEXT NOT NULL,
            applied_at TEXT NOT NULL
        )",
    )?;
    let mut applied: Vec<(String, String)> = {
        let mut st = c.prepare("SELECT tag, hash FROM __devhub_migrations")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    // A migration renamed after it ran: same SQL under a tag that no longer exists counts as
    // applied, and the tag is updated.
    for (tag, sql) in migrations {
        if applied.iter().any(|(t, _)| t == tag) {
            continue;
        }
        let h = hash(sql);
        let old = applied.iter().position(|(t, hh)| *hh == h && !migrations.iter().any(|(k, _)| k == t));
        if let Some(i) = old {
            c.execute("UPDATE __devhub_migrations SET tag = ?1 WHERE tag = ?2", (tag, &applied[i].0))?;
            applied[i].0 = tag.to_string();
        }
    }
    let mut ran = vec![];
    for (tag, sql) in migrations {
        let h = hash(sql);
        if let Some((_, prev)) = applied.iter().find(|(t, _)| t == tag) {
            if *prev != h {
                return Err(DbError::Changed(tag.to_string()));
            }
            continue;
        }
        let tx = c.transaction()?;
        for stmt in sql.split("--> statement-breakpoint").map(str::trim).filter(|s| !s.is_empty()) {
            tx.execute_batch(stmt)?;
        }
        tx.execute(
            "INSERT INTO __devhub_migrations (tag, hash, applied_at) VALUES (?1, ?2, ?3)",
            (tag, &h, crate::now_iso_ms()),
        )?;
        tx.commit()?;
        ran.push(tag.to_string());
    }
    Ok(ran)
}

impl Db {
    pub fn open(file: &Path) -> Result<Self, DbError> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut c = Connection::open(file)?;
        c.execute_batch(PRAGMAS)?;
        migrate(&mut c, MIGRATIONS)?;
        Ok(Self(Mutex::new(c)))
    }

    /// Tests: in-memory DB with the full schema.
    pub fn memory() -> Result<Self, DbError> {
        let mut c = Connection::open_in_memory()?;
        c.execute_batch(PRAGMAS)?;
        migrate(&mut c, MIGRATIONS)?;
        Ok(Self(Mutex::new(c)))
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock must not take the whole app down.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A `settings` row (values are JSON text, as Drizzle's `mode: 'json'` writes them).
    pub fn setting(&self, key: &str) -> Result<Option<Value>, DbError> {
        let raw: Option<String> =
            self.conn().prepare_cached("SELECT value FROM settings WHERE key = ?1")?.query_row([key], |r| r.get(0)).optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn delete_setting(&self, key: &str) -> Result<(), DbError> {
        self.conn().execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    /// A string setting (`None` when missing or not a string).
    pub fn setting_str(&self, key: &str) -> Option<String> {
        self.setting(key).ok().flatten().and_then(|v| v.as_str().map(str::to_string))
    }

    pub fn put_setting(&self, key: &str, value: &Value) -> Result<(), DbError> {
        self.conn().execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            (key, value.to_string(), crate::now_iso()),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn migrations_are_idempotent_and_match_the_node_hashes() {
        let mut c = Connection::open_in_memory().unwrap();
        let ran = migrate(&mut c, MIGRATIONS).unwrap();
        assert_eq!(ran.len(), MIGRATIONS.len());
        assert!(migrate(&mut c, MIGRATIONS).unwrap().is_empty());
        // Same hash the old Node runner stored (sha256 of the file).
        let h: String = c.query_row("SELECT hash FROM __devhub_migrations WHERE tag = '0000_init'", [], |r| r.get(0)).unwrap();
        assert_eq!(h, "67f922e99aa6f666cc1514bad910b72cd403b78d618e28d7e113fa8518c878df");
    }

    #[test]
    fn renamed_and_changed_migrations() {
        let mut c = Connection::open_in_memory().unwrap();
        migrate(&mut c, &[("0000_drizzle_name", "CREATE TABLE a (x int);")]).unwrap();
        // Renamed: same SQL, new tag → not run again, tag updated.
        let ran = migrate(&mut c, &[("0000_a", "CREATE TABLE a (x int);"), ("0001_b", "CREATE TABLE b (y int);")]).unwrap();
        assert_eq!(ran, ["0001_b"]);
        let n: i64 = c.query_row("SELECT count(*) FROM __devhub_migrations WHERE tag = '0000_a'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        // Changed after it ran → refuse to start rather than guess.
        let err = migrate(&mut c, &[("0000_a", "CREATE TABLE a (x text);")]).unwrap_err();
        assert!(matches!(err, DbError::Changed(t) if t == "0000_a"));
        // A failing migration rolls back and is not recorded.
        assert!(migrate(&mut c, &[("0000_a", "CREATE TABLE a (x int);"), ("0001_b", "CREATE TABLE b (y int);"), ("0002_bad", "CREATE TABLE c (z int); nope;")]).is_err());
        let n: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'c'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn settings_round_trip_as_json_text() {
        let db = Db::memory().unwrap();
        assert_eq!(db.setting("x").unwrap(), None);
        db.put_setting("x", &json!({ "a": [1, 2] })).unwrap();
        db.put_setting("x", &json!(true)).unwrap();
        assert_eq!(db.setting("x").unwrap(), Some(json!(true)));
        let raw: String = db
            .conn()
            .query_row("SELECT value FROM settings WHERE key='x'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(raw, "true");
    }

    #[test]
    fn opens_a_file_in_a_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        Db::open(&dir.path().join("a/b/devhub.db")).unwrap();
        assert!(dir.path().join("a/b/devhub.db").exists());
    }
}

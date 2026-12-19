//! App state in one SQLite file: instruments, and JSON documents by kind and key
//! (layouts, watchlists, drawings, indicator sets, settings). The schema is versioned
//! with `PRAGMA user_version` and migrated on open.

use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// An instrument the app knows about.
#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    pub source: String,
    pub symbol: String,
    pub exchange: String,
    pub name: String,
    pub utc_offset_secs: i64,
    /// Smallest price step, if known.
    pub tick_size: Option<f64>,
}

/// App-state storage. The default is [`SqliteAppStore`].
pub trait AppStore {
    /// Store a JSON document (replacing one with the same kind and key).
    fn put(&self, kind: &str, key: &str, json: &str) -> Result<()>;
    fn get(&self, kind: &str, key: &str) -> Result<Option<String>>;
    /// Keys and documents of a kind, by key.
    fn list(&self, kind: &str) -> Result<Vec<(String, String)>>;
    fn delete(&self, kind: &str, key: &str) -> Result<()>;
    fn upsert_instrument(&self, i: &Instrument) -> Result<()>;
    fn instruments(&self) -> Result<Vec<Instrument>>;
}

pub struct SqliteAppStore {
    db: Connection,
}

const MIGRATIONS: &[&str] = &[
    // 1: documents and instruments.
    "CREATE TABLE documents (
        kind TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        updated_ms INTEGER NOT NULL,
        PRIMARY KEY (kind, key)
     );
     CREATE TABLE instruments (
        source TEXT NOT NULL,
        symbol TEXT NOT NULL,
        exchange TEXT NOT NULL DEFAULT '',
        name TEXT NOT NULL DEFAULT '',
        utc_offset_secs INTEGER NOT NULL DEFAULT 0,
        tick_size REAL,
        PRIMARY KEY (source, symbol)
     );",
];

impl SqliteAppStore {
    /// Open (or create) the database file and bring its schema up to date.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    /// An in-memory store (tests, previews).
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self> {
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
            let tx = db.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(Self { db })
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.db.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl AppStore for SqliteAppStore {
    fn put(&self, kind: &str, key: &str, json: &str) -> Result<()> {
        // Only valid JSON goes in, so every reader can parse what it gets back.
        serde_json::from_str::<serde_json::Value>(json)?;
        self.db.execute(
            "INSERT INTO documents (kind, key, value, updated_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (kind, key) DO UPDATE SET value = excluded.value, updated_ms = excluded.updated_ms",
            params![kind, key, json, now_ms()],
        )?;
        Ok(())
    }

    fn get(&self, kind: &str, key: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT value FROM documents WHERE kind = ?1 AND key = ?2",
                params![kind, key],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn list(&self, kind: &str) -> Result<Vec<(String, String)>> {
        let mut st = self
            .db
            .prepare("SELECT key, value FROM documents WHERE kind = ?1 ORDER BY key")?;
        let rows = st.query_map(params![kind], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    fn delete(&self, kind: &str, key: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM documents WHERE kind = ?1 AND key = ?2",
            params![kind, key],
        )?;
        Ok(())
    }

    fn upsert_instrument(&self, i: &Instrument) -> Result<()> {
        self.db.execute(
            "INSERT INTO instruments (source, symbol, exchange, name, utc_offset_secs, tick_size)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (source, symbol) DO UPDATE SET exchange = excluded.exchange,
               name = excluded.name, utc_offset_secs = excluded.utc_offset_secs,
               tick_size = excluded.tick_size",
            params![
                i.source,
                i.symbol,
                i.exchange,
                i.name,
                i.utc_offset_secs,
                i.tick_size
            ],
        )?;
        Ok(())
    }

    fn instruments(&self) -> Result<Vec<Instrument>> {
        let mut st = self.db.prepare(
            "SELECT source, symbol, exchange, name, utc_offset_secs, tick_size
             FROM instruments ORDER BY source, symbol",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Instrument {
                source: r.get(0)?,
                symbol: r.get(1)?,
                exchange: r.get(2)?,
                name: r.get(3)?,
                utc_offset_secs: r.get(4)?,
                tick_size: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_and_instruments() {
        let s = SqliteAppStore::in_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as i64);
        s.put("layout", "main", r#"{"panes":2}"#).unwrap();
        s.put("layout", "main", r#"{"panes":3}"#).unwrap();
        s.put("layout", "alt", "{}").unwrap();
        assert!(s.put("layout", "bad", "{not json").is_err());
        assert_eq!(
            s.get("layout", "main").unwrap().as_deref(),
            Some(r#"{"panes":3}"#)
        );
        assert_eq!(s.get("layout", "none").unwrap(), None);
        let keys: Vec<String> = s
            .list("layout")
            .unwrap()
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, vec!["alt", "main"]);
        s.delete("layout", "alt").unwrap();
        assert_eq!(s.list("layout").unwrap().len(), 1);

        let mut i = Instrument {
            source: "kite".into(),
            symbol: "RELIANCE".into(),
            exchange: "NSE".into(),
            name: "Reliance Industries".into(),
            utc_offset_secs: 19_800,
            tick_size: Some(0.05),
        };
        s.upsert_instrument(&i).unwrap();
        i.tick_size = Some(0.1);
        s.upsert_instrument(&i).unwrap();
        assert_eq!(s.instruments().unwrap(), vec![i]);
    }

    #[test]
    fn reopening_a_file_keeps_data_and_does_not_remigrate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite");
        SqliteAppStore::open(&path)
            .unwrap()
            .put("setting", "theme", r#""dark""#)
            .unwrap();
        let s = SqliteAppStore::open(&path).unwrap();
        assert_eq!(
            s.get("setting", "theme").unwrap().as_deref(),
            Some(r#""dark""#)
        );
    }
}

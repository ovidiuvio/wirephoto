//! The index: SQLite in WAL mode (design.md, index). A cache of the disk plus keys and the change log; deleting
//! it costs a rescan, never data.
//!
//! One writer connection behind a mutex (SQLite allows one writer at a time anyway) and a pool of readers.

use std::path::Path;

use parking_lot::Mutex;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{Connection, OptionalExtension, Row, params};
use wirephoto_api::{ChangeType, Kind};

use crate::kind;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS entries (
    rowid        INTEGER PRIMARY KEY,
    id           TEXT NOT NULL UNIQUE,
    library      TEXT NOT NULL,
    parent       INTEGER,
    name         TEXT NOT NULL,
    path         TEXT NOT NULL,
    kind         INTEGER NOT NULL,
    mime         TEXT,
    size         INTEGER NOT NULL DEFAULT 0,
    mtime_ns     INTEGER NOT NULL DEFAULT 0,
    dev          INTEGER NOT NULL DEFAULT 0,
    ino          INTEGER NOT NULL DEFAULT 0,
    sha256       BLOB,
    width        INTEGER,
    height       INTEGER,
    orientation  INTEGER,
    taken        TEXT,
    sort_taken   INTEGER NOT NULL DEFAULT 0,
    duration     REAL,
    media_state  INTEGER NOT NULL DEFAULT 0,
    previewable  INTEGER NOT NULL DEFAULT 0,
    preview_done INTEGER NOT NULL DEFAULT 0,
    trashed_at   INTEGER,
    trash_root   INTEGER,
    orig_parent  INTEGER,
    orig_name    TEXT,
    missing      INTEGER NOT NULL DEFAULT 0,
    -- hashing failed (unreadable, or changed while read): left until the next start, which retries it
    hash_deferred INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS entries_path ON entries(library, path);
CREATE INDEX IF NOT EXISTS entries_parent ON entries(parent, name);
CREATE INDEX IF NOT EXISTS entries_taken ON entries(library, sort_taken);
CREATE INDEX IF NOT EXISTS entries_sha ON entries(sha256);
CREATE INDEX IF NOT EXISTS entries_ino ON entries(library, dev, ino);
CREATE INDEX IF NOT EXISTS entries_size ON entries(library, size);
CREATE INDEX IF NOT EXISTS entries_media ON entries(media_state, kind);
CREATE INDEX IF NOT EXISTS entries_trash ON entries(trash_root);
CREATE INDEX IF NOT EXISTS entries_missing ON entries(library, missing);

CREATE TABLE IF NOT EXISTS changes (
    seq      INTEGER PRIMARY KEY AUTOINCREMENT,
    time     INTEGER NOT NULL,
    type     INTEGER NOT NULL,
    entry    TEXT NOT NULL,
    library  TEXT NOT NULL,
    parent   TEXT
);
CREATE INDEX IF NOT EXISTS changes_library ON changes(library, seq);

CREATE TABLE IF NOT EXISTS audit (
    id       INTEGER PRIMARY KEY,
    time     INTEGER NOT NULL,
    op       TEXT NOT NULL,
    key      TEXT,
    client   TEXT,
    entry    TEXT,
    path     TEXT,
    detail   TEXT NOT NULL,
    status   INTEGER NOT NULL,
    ms       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS audit_time ON audit(time);

CREATE TABLE IF NOT EXISTS keys (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE,
    hash       BLOB NOT NULL UNIQUE,
    scope      TEXT NOT NULL,
    libraries  TEXT,
    origin     TEXT,
    created    INTEGER NOT NULL,
    last_used  INTEGER
);

-- Resumable uploads (tus, /v1/tus): the bytes in the library's .wp-uploads/<id>; once stored, the entry it
-- became (created_entry 0: the folder had those bytes already), kept until expires.
DROP TABLE IF EXISTS uploads;
CREATE TABLE IF NOT EXISTS tus (
    id            TEXT PRIMARY KEY,
    key           TEXT NOT NULL,
    library       TEXT NOT NULL,
    parent        TEXT NOT NULL,
    name          TEXT NOT NULL,
    length        INTEGER NOT NULL,
    sha256        BLOB,
    received      INTEGER NOT NULL DEFAULT 0,
    created       INTEGER NOT NULL,
    expires       INTEGER NOT NULL,
    entry         TEXT,
    created_entry INTEGER
);

CREATE TABLE IF NOT EXISTS meta (
    k  TEXT PRIMARY KEY,
    v  BLOB NOT NULL
);
"#;

/// `media_state`: facts not read yet, read, or nothing to read (not media, or unreadable).
pub const MEDIA_PENDING: i64 = 0;
pub const MEDIA_DONE: i64 = 1;
pub const MEDIA_NONE: i64 = 2;

pub struct Db {
    writer: Mutex<Connection>,
    readers: r2d2::Pool<SqliteConnectionManager>,
}

fn configure(c: &Connection) -> rusqlite::Result<()> {
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.pragma_update(None, "journal_mode", "WAL")?;
    c.pragma_update(None, "synchronous", "NORMAL")?;
    c.pragma_update(None, "foreign_keys", "OFF")?;
    Ok(())
}

/// Names and paths for search (docs/proposal.md, 6.6): an FTS5 index with the trigram tokenizer (substrings of
/// file names), kept in step with `entries` by triggers, filled from it once when created.
const SEARCH: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(
    name, path, content='entries', content_rowid='rowid', tokenize='trigram'
);
CREATE TRIGGER IF NOT EXISTS entries_fts_insert AFTER INSERT ON entries BEGIN
    INSERT INTO entries_fts(rowid, name, path) VALUES (new.rowid, new.name, new.path);
END;
CREATE TRIGGER IF NOT EXISTS entries_fts_delete AFTER DELETE ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, name, path) VALUES ('delete', old.rowid, old.name, old.path);
END;
CREATE TRIGGER IF NOT EXISTS entries_fts_update AFTER UPDATE OF name, path ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, name, path) VALUES ('delete', old.rowid, old.name, old.path);
    INSERT INTO entries_fts(rowid, name, path) VALUES (new.rowid, new.name, new.path);
END;
"#;

/// The preview queue (indexer::preview_pass), in the inode order it is worked in: only the entries still to do,
/// so looking at an empty queue reads nothing instead of the whole table. (The hash queue has `entries_sha`.)
const TODO_INDEXES: &str = r#"
-- The timeline: photos and videos by library and day (docs/proposal.md, 6.5).
CREATE INDEX IF NOT EXISTS entries_day ON entries(library, taken_date, kind)
    WHERE trashed_at IS NULL AND missing = 0;
CREATE INDEX IF NOT EXISTS entries_preview_todo ON entries(dev, ino)
    WHERE previewable = 1 AND preview_done = 0 AND trashed_at IS NULL AND missing = 0;
"#;

/// Columns added to the schema after indexes had been created with it: added to an older index on open.
const ADDED_COLUMNS: &[(&str, &str)] = &[
    ("entries", "hash_deferred INTEGER NOT NULL DEFAULT 0"),
    // Bumped when a file's previews are made again for the same bytes: part of their URLs (`v`), which
    // browsers cache for good.
    ("entries", "preview_gen INTEGER NOT NULL DEFAULT 0"),
    // The photo's average colour, `#rrggbb` ("" when it could not be read): cells are painted in it first.
    ("entries", "color TEXT"),
    // The day the photo was taken on its own clock (the date in its capture time, whatever its offset): the
    // timeline groups by it (docs/proposal.md, 6.5). Computed, so every path that sets `taken` sets it.
    (
        "entries",
        "taken_date TEXT GENERATED ALWAYS AS (substr(taken, 1, 10)) VIRTUAL",
    ),
    // The album an upload joins once stored (docs/proposal.md, 5.1): kept with the upload, so one that finishes
    // after a restart still joins it.
    ("tus", "collection TEXT"),
    // Changes to other things than entries (docs/proposal.md, 6.8): `collections`, `annotations`; NULL: entries.
    ("changes", "topic TEXT"),
];

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Db> {
        Self::open_index(path, None)
    }

    /// `index.db`, its readers with `state.db` attached as `st` (when given): smart albums and searches join files
    /// with their ratings and keywords in one statement (docs/proposal.md, 5.1). Writes never span the two.
    pub fn open_index(path: &Path, state: Option<&Path>) -> anyhow::Result<Db> {
        let writer = Connection::open(path)?;
        configure(&writer)?;
        writer.execute_batch(SCHEMA)?;
        // Columns added since an index was created (CREATE TABLE IF NOT EXISTS leaves an old table alone).
        for (table, column) in ADDED_COLUMNS {
            let name = column.split(' ').next().unwrap_or(column);
            let has: bool = writer.query_row(
                &format!("SELECT COUNT(*) > 0 FROM pragma_table_xinfo('{table}') WHERE name = ?"),
                [name],
                |r| r.get(0),
            )?;
            if !has {
                writer.execute(&format!("ALTER TABLE {table} ADD COLUMN {column}"), [])?;
            }
        }
        writer.execute_batch(TODO_INDEXES)?;
        writer.execute_batch(SEARCH)?;
        let state = state.map(|p| p.to_path_buf());
        let manager = SqliteConnectionManager::file(path).with_init(move |c| {
            c.busy_timeout(std::time::Duration::from_secs(10))?;
            if let Some(st) = &state {
                c.execute(
                    "ATTACH DATABASE ? AS st",
                    [st.to_string_lossy().to_string()],
                )?;
            }
            c.pragma_update(None, "query_only", "ON")
        });
        let readers = r2d2::Pool::builder().max_size(8).build(manager)?;
        Ok(Db {
            writer: Mutex::new(writer),
            readers,
        })
    }

    /// Another database file in the data folder (`state.db`, `audit.db`) with its own schema and the same
    /// connection setup: WAL, one writer, a pool of readers.
    pub fn open_with(path: &Path, schema: &str) -> anyhow::Result<Db> {
        let writer = Connection::open(path)?;
        configure(&writer)?;
        writer.execute_batch(schema)?;
        Self::with_writer(path, writer)
    }

    fn with_writer(path: &Path, writer: Connection) -> anyhow::Result<Db> {
        let manager = SqliteConnectionManager::file(path).with_init(|c| {
            c.busy_timeout(std::time::Duration::from_secs(10))?;
            c.pragma_update(None, "query_only", "ON")
        });
        let readers = r2d2::Pool::builder().max_size(8).build(manager)?;
        Ok(Db {
            writer: Mutex::new(writer),
            readers,
        })
    }

    /// Adds `column` (a column definition) to `table` when an older file lacks it.
    pub fn add_column(&self, table: &str, column: &str) -> anyhow::Result<()> {
        let name = column.split(' ').next().unwrap_or(column);
        let c = self.writer.lock();
        let has: bool = c.query_row(
            &format!("SELECT COUNT(*) > 0 FROM pragma_table_xinfo('{table}') WHERE name = ?"),
            [name],
            |r| r.get(0),
        )?;
        if !has {
            c.execute(&format!("ALTER TABLE {table} ADD COLUMN {column}"), [])?;
        }
        Ok(())
    }

    /// Runs `f` on the writer inside a transaction.
    pub fn write<T>(
        &self,
        f: impl FnOnce(&rusqlite::Transaction) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let mut c = self.writer.lock();
        let tx = c.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> anyhow::Result<T>) -> anyhow::Result<T> {
        let c = self.readers.get()?;
        f(&c)
    }

    pub fn meta_get(&self, k: &str) -> anyhow::Result<Option<Vec<u8>>> {
        self.read(|c| {
            Ok(
                c.query_row("SELECT v FROM meta WHERE k = ?", [k], |r| r.get(0))
                    .optional()?,
            )
        })
    }

    pub fn meta_set(&self, k: &str, v: &[u8]) -> anyhow::Result<()> {
        self.write(|t| {
            t.execute(
                "INSERT INTO meta(k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![k, v],
            )?;
            Ok(())
        })
    }

    pub fn meta_delete(&self, k: &str) -> anyhow::Result<()> {
        self.write(|t| {
            t.execute("DELETE FROM meta WHERE k = ?", [k])?;
            Ok(())
        })
    }
}

/// Fills the search index from `entries` the first time it exists (an index from before search).
pub fn fill_search(db: &Db) -> anyhow::Result<()> {
    if db.meta_get("search_filled")?.is_some() {
        return Ok(());
    }
    db.write(|t| {
        t.execute(
            "INSERT INTO entries_fts(entries_fts) VALUES ('rebuild')",
            [],
        )?;
        Ok(())
    })?;
    db.meta_set("search_filled", b"1")
}

/// An entry as stored, with its parent's ID joined in.
#[derive(Debug, Clone)]
pub struct EntryRow {
    pub rowid: i64,
    pub id: String,
    pub library: String,
    pub parent: Option<i64>,
    pub parent_id: Option<String>,
    pub name: String,
    pub path: String,
    pub kind: Kind,
    pub mime: Option<String>,
    pub size: u64,
    pub mtime_ns: i64,
    pub dev: u64,
    pub ino: u64,
    pub sha256: Option<Vec<u8>>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u8>,
    pub taken: Option<String>,
    pub sort_taken: i64,
    pub duration: Option<f64>,
    pub media_state: i64,
    pub previewable: bool,
    pub trashed_at: Option<i64>,
    pub trash_root: Option<i64>,
    pub orig_parent: Option<i64>,
    pub orig_name: Option<String>,
    pub preview_gen: i64,
    /// `#rrggbb`; `None` until read, `Some("")` when it could not be.
    pub color: Option<String>,
}

pub const ENTRY_COLS: &str = "e.rowid, e.id, e.library, e.parent, p.id, e.name, e.path, e.kind, e.mime, e.size, \
    e.mtime_ns, e.dev, e.ino, e.sha256, e.width, e.height, e.orientation, e.taken, e.sort_taken, e.duration, \
    e.media_state, e.previewable, e.trashed_at, e.trash_root, e.orig_parent, e.orig_name, e.preview_gen, e.color";

/// How many columns [`ENTRY_COLS`] has: a query that selects more after them reads those from here on.
pub const ENTRY_COL_COUNT: usize = 28;

pub const ENTRY_FROM: &str = "entries e LEFT JOIN entries p ON p.rowid = e.parent";

impl EntryRow {
    pub fn from_row(r: &Row) -> rusqlite::Result<EntryRow> {
        Ok(EntryRow {
            rowid: r.get(0)?,
            id: r.get(1)?,
            library: r.get(2)?,
            parent: r.get(3)?,
            parent_id: r.get(4)?,
            name: r.get(5)?,
            path: r.get(6)?,
            kind: kind::from_i64(r.get(7)?),
            mime: r.get(8)?,
            size: r.get::<_, i64>(9)? as u64,
            mtime_ns: r.get(10)?,
            dev: r.get::<_, i64>(11)? as u64,
            ino: r.get::<_, i64>(12)? as u64,
            sha256: r.get(13)?,
            width: r.get(14)?,
            height: r.get(15)?,
            orientation: r.get(16)?,
            taken: r.get(17)?,
            sort_taken: r.get(18)?,
            duration: r.get(19)?,
            media_state: r.get(20)?,
            previewable: r.get::<_, i64>(21)? != 0,
            trashed_at: r.get(22)?,
            trash_root: r.get(23)?,
            orig_parent: r.get(24)?,
            orig_name: r.get(25)?,
            preview_gen: r.get(26)?,
            color: r.get(27)?,
        })
    }

    pub fn etag(&self) -> String {
        if self.kind == Kind::Folder {
            crate::util::folder_etag(&self.library, &self.path)
        } else {
            crate::util::file_etag(self.size, self.mtime_ns, self.ino)
        }
    }

    /// The version of the file's previews (their URLs' `v`): its etag, and how many times they were made again.
    pub fn preview_version(&self) -> String {
        match self.preview_gen {
            0 => self.etag(),
            n => format!("{}.{n}", self.etag()),
        }
    }

    pub fn is_trashed(&self) -> bool {
        self.trashed_at.is_some()
    }
}

pub fn entry_by_id(c: &Connection, id: &str) -> rusqlite::Result<Option<EntryRow>> {
    c.query_row(
        &format!("SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.id = ?"),
        [id],
        EntryRow::from_row,
    )
    .optional()
}

pub fn entry_by_rowid(c: &Connection, rowid: i64) -> rusqlite::Result<Option<EntryRow>> {
    c.query_row(
        &format!("SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.rowid = ?"),
        [rowid],
        EntryRow::from_row,
    )
    .optional()
}

pub fn entry_by_path(
    c: &Connection,
    library: &str,
    path: &str,
) -> rusqlite::Result<Option<EntryRow>> {
    c.query_row(
        &format!("SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.library = ? AND e.path = ?"),
        params![library, path],
        EntryRow::from_row,
    )
    .optional()
}

/// Direct children of a folder (live and trashed alike).
pub fn children(c: &Connection, parent: i64) -> rusqlite::Result<Vec<EntryRow>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.parent = ?"
    ))?;
    let rows = st.query_map([parent], EntryRow::from_row)?;
    rows.collect()
}

/// Every entry strictly below `path` in a library.
pub fn descendants(c: &Connection, library: &str, path: &str) -> rusqlite::Result<Vec<EntryRow>> {
    let prefix = if path.is_empty() {
        String::new()
    } else {
        format!("{path}/")
    };
    let mut st = c.prepare_cached(&format!(
        "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.library = ?1 AND e.path != '' AND substr(e.path, 1, length(?2)) = ?2 AND e.path != ?3"
    ))?;
    let rows = st.query_map(params![library, prefix, path], EntryRow::from_row)?;
    rows.collect()
}

pub fn counts(c: &Connection, folder: i64) -> rusqlite::Result<(u64, u64)> {
    c.query_row(
        "SELECT COALESCE(SUM(kind = 0), 0), COALESCE(SUM(kind != 0), 0) FROM entries WHERE parent = ? AND trashed_at IS NULL AND missing = 0",
        [folder],
        |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
    )
}

/// A new entry's columns.
pub struct NewEntry<'a> {
    pub library: &'a str,
    pub parent: Option<i64>,
    pub name: &'a str,
    pub path: &'a str,
    pub kind: Kind,
    pub mime: Option<&'a str>,
    pub size: u64,
    pub mtime_ns: i64,
    pub dev: u64,
    pub ino: u64,
}

pub fn insert_entry(t: &Connection, e: &NewEntry) -> rusqlite::Result<(i64, String)> {
    let id = crate::util::random_id("ent_");
    let media_state = match e.kind {
        Kind::Image | Kind::Raw | Kind::Video => MEDIA_PENDING,
        _ => MEDIA_NONE,
    };
    t.execute(
        "INSERT INTO entries (id, library, parent, name, path, kind, mime, size, mtime_ns, dev, ino, sort_taken, media_state)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            id,
            e.library,
            e.parent,
            e.name,
            e.path,
            kind::to_i64(e.kind),
            e.mime,
            e.size as i64,
            e.mtime_ns,
            e.dev as i64,
            e.ino as i64,
            e.mtime_ns.div_euclid(1_000_000_000),
            media_state
        ],
    )?;
    Ok((t.last_insert_rowid(), id))
}

/// Records new bytes for a file: stats change, facts and hash must be read again.
pub fn update_file_stat(
    t: &Connection,
    rowid: i64,
    size: u64,
    mtime_ns: i64,
    dev: u64,
    ino: u64,
) -> rusqlite::Result<()> {
    t.execute(
        "UPDATE entries SET size = ?, mtime_ns = ?, dev = ?, ino = ?, sha256 = NULL, hash_deferred = 0, sort_taken = ?,
             media_state = CASE WHEN kind IN (1, 2, 3) THEN 0 ELSE 2 END, previewable = 0, preview_done = 0,
             width = NULL, height = NULL, orientation = NULL, taken = NULL, duration = NULL
         WHERE rowid = ?",
        params![size as i64, mtime_ns, dev as i64, ino as i64, mtime_ns.div_euclid(1_000_000_000), rowid],
    )?;
    Ok(())
}

/// Moves an entry (and everything below it) to a new parent, name and path.
pub fn move_entry(
    t: &Connection,
    row: &EntryRow,
    new_parent: Option<i64>,
    new_name: &str,
    new_path: &str,
) -> rusqlite::Result<()> {
    t.execute(
        "UPDATE entries SET parent = ?, name = ?, path = ? WHERE rowid = ?",
        params![new_parent, new_name, new_path, row.rowid],
    )?;
    if row.kind == Kind::Folder {
        let old_prefix = format!("{}/", row.path);
        let new_prefix = format!("{new_path}/");
        t.execute(
            "UPDATE entries SET path = ?1 || substr(path, length(?2) + 1)
             WHERE library = ?3 AND substr(path, 1, length(?2)) = ?2",
            params![new_prefix, old_prefix, row.library],
        )?;
    }
    Ok(())
}

/// Deletes an entry and everything below it, recording a `deleted` change for each.
pub fn delete_tree(t: &Connection, row: &EntryRow) -> rusqlite::Result<Vec<String>> {
    let mut gone = descendants(t, &row.library, &row.path)?;
    gone.push(row.clone());
    for e in &gone {
        t.execute("DELETE FROM entries WHERE rowid = ?", [e.rowid])?;
        record_change(
            t,
            ChangeType::Deleted,
            &e.id,
            &e.library,
            e.parent_id.as_deref(),
        )?;
    }
    Ok(gone.into_iter().map(|e| e.id).collect())
}

pub fn record_change(
    t: &Connection,
    kind: ChangeType,
    entry: &str,
    library: &str,
    parent: Option<&str>,
) -> rusqlite::Result<i64> {
    let ty = match kind {
        ChangeType::Created => 0,
        ChangeType::Updated => 1,
        ChangeType::Deleted => 2,
    };
    t.execute(
        "INSERT INTO changes (time, type, entry, library, parent) VALUES (?, ?, ?, ?, ?)",
        params![crate::util::now_secs(), ty, entry, library, parent],
    )?;
    Ok(t.last_insert_rowid())
}

/// A change to a collection or an entry's annotations, in the same sequence as entries' changes: `id` is the
/// collection's or the entry's.
pub fn record_topic(
    t: &Connection,
    topic: &str,
    kind: ChangeType,
    id: &str,
    library: &str,
) -> rusqlite::Result<i64> {
    let ty = match kind {
        ChangeType::Created => 0,
        ChangeType::Updated => 1,
        ChangeType::Deleted => 2,
    };
    t.execute(
        "INSERT INTO changes (time, type, entry, library, topic) VALUES (?, ?, ?, ?, ?)",
        params![crate::util::now_secs(), ty, id, library, topic],
    )?;
    Ok(t.last_insert_rowid())
}

pub fn change_type(v: i64) -> ChangeType {
    match v {
        0 => ChangeType::Created,
        1 => ChangeType::Updated,
        _ => ChangeType::Deleted,
    }
}

/// The last sequence number handed out (kept by SQLite even after old changes are pruned).
pub fn current_seq(c: &Connection) -> rusqlite::Result<i64> {
    // sqlite_sequence only exists once a change has been recorded.
    match c.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name = 'changes'",
        [],
        |r| r.get(0),
    ) {
        Ok(v) => Ok(v),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(0),
        Err(rusqlite::Error::SqliteFailure(_, Some(m))) if m.contains("no such table") => Ok(0),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod migration_tests {
    #[test]
    fn an_older_index_gains_new_columns() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("index.db");
        // The schema as it was before `hash_deferred`.
        let old = super::SCHEMA.replace(
            ",\n    -- hashing failed (unreadable, or changed while read): left until the next start, which retries it\n    hash_deferred INTEGER NOT NULL DEFAULT 0",
            "",
        );
        assert_ne!(old, super::SCHEMA);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(&old)
            .unwrap();
        let db = super::Db::open(&path).unwrap();
        let has: bool = db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) > 0 FROM pragma_table_info('entries') WHERE name = 'hash_deferred'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert!(has);
        drop(db);
        super::Db::open(&path).unwrap(); // and opening again is fine
    }
}

//! `state.db`: what cannot be rebuilt from the disk (docs/proposal.md, 5.1). The server secret, people and their
//! sessions, keys, settings, and who owns and sees each library. Losing `index.db` costs a rescan; losing this
//! costs data, so it is backed up (`backup`).
//!
//! On its first open it takes the secret and the keys over from `index.db`, where they lived before, so every key
//! and every signed URL apps hold keeps working. The old rows stay where they were for a downgrade, and a key
//! revoked here is deleted there too (`auth::Keys::revoke`), so a downgrade cannot bring it back.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::db::Db;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    k  TEXT PRIMARY KEY,
    v  BLOB NOT NULL
);

-- Actions that touch index.db and state.db: written first, finished, deleted; finished at start if a crash left one.
CREATE TABLE IF NOT EXISTS pending (
    id      INTEGER PRIMARY KEY,
    kind    TEXT NOT NULL,
    args    TEXT NOT NULL,
    created INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    id        TEXT PRIMARY KEY,
    name      TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display   TEXT NOT NULL,
    role      TEXT NOT NULL,              -- owner | admin | member
    password  TEXT,                       -- argon2id PHC string; NULL: invited, not signed up yet
    personal  TEXT,                       -- their personal library (lib_…)
    upload_to TEXT,                       -- folder uploads go to by default; NULL: their personal library
    quota     INTEGER,                    -- bytes they may store in all; NULL: no limit
    epoch     INTEGER NOT NULL DEFAULT 0, -- in user-signed URLs; bumped to make them all stop working
    accent    TEXT,
    created   INTEGER NOT NULL,
    disabled  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sessions (
    hash      BLOB PRIMARY KEY,           -- SHA-256 of the cookie value
    user      TEXT NOT NULL,
    created   INTEGER NOT NULL,
    last_seen INTEGER NOT NULL,
    expires   INTEGER NOT NULL,
    agent     TEXT,
    address   TEXT
);
CREATE INDEX IF NOT EXISTS sessions_user ON sessions(user);

CREATE TABLE IF NOT EXISTS invites (
    hash    BLOB PRIMARY KEY,
    user    TEXT NOT NULL,
    expires INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS keys (
    id          TEXT PRIMARY KEY,         -- key_… (as before, so signed URLs survive)
    name        TEXT NOT NULL UNIQUE,
    owner       TEXT,                     -- usr_…; NULL: the server's owner (keys from before accounts)
    hash        BLOB NOT NULL UNIQUE,
    scope       TEXT NOT NULL,            -- read | write, as apps read it in GET /v1
    scopes      TEXT NOT NULL DEFAULT '', -- more grants: annotate, share, upload, admin:read, admin
    libraries   TEXT,                     -- NULL: all its owner may use
    collections TEXT,                     -- NULL: not limited to collections
    upload_to   TEXT,                     -- the one folder an upload-only key writes into
    folders     INTEGER NOT NULL DEFAULT 0, -- 1: albums shown as folders
    origin      TEXT,
    created     INTEGER NOT NULL,
    expires     INTEGER,
    last_used   INTEGER,
    last_client TEXT,
    disabled    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS key_usage (
    key      TEXT NOT NULL,
    day      INTEGER NOT NULL,
    requests INTEGER NOT NULL,
    errors   INTEGER NOT NULL,
    bytes    INTEGER NOT NULL,
    PRIMARY KEY (key, day)
);

CREATE TABLE IF NOT EXISTS settings (
    k       TEXT PRIMARY KEY,
    v       TEXT NOT NULL,                -- JSON
    updated INTEGER NOT NULL,
    by      TEXT
);

-- Every library's owner and visibility, and the config of those added over HTTP.
CREATE TABLE IF NOT EXISTS libraries (
    id              TEXT PRIMARY KEY,     -- lib_…
    config          TEXT,                 -- JSON LibraryConfig; NULL: defined by [[library]] in wirephoto.toml
    owner           TEXT,                 -- usr_…; NULL: the server's owner
    visibility      TEXT NOT NULL DEFAULT 'everyone', -- everyone | people | private
    everyone_access TEXT NOT NULL DEFAULT 'read',     -- with `everyone`: read | write for members
    personal        INTEGER NOT NULL DEFAULT 0,
    quota           INTEGER,
    created         INTEGER NOT NULL,
    detached        INTEGER NOT NULL DEFAULT 0
);

-- Who else may use a library shared with some people.
CREATE TABLE IF NOT EXISTS library_access (
    library TEXT NOT NULL,
    user    TEXT NOT NULL,
    access  TEXT NOT NULL,                -- read | write
    PRIMARY KEY (library, user)
);
CREATE INDEX IF NOT EXISTS library_access_user ON library_access(user);

-- Who put a file into a library they do not own: it counts against their quota.
CREATE TABLE IF NOT EXISTS stored_by (
    entry  TEXT PRIMARY KEY,
    user   TEXT NOT NULL,
    size   INTEGER NOT NULL,
    name   TEXT NOT NULL,
    sha256 BLOB
);
CREATE INDEX IF NOT EXISTS stored_by_user ON stored_by(user);
"#;

/// Opens `state.db` in the data folder, taking over the secret and keys from `index.db` on the first open.
pub fn open(data: &Path) -> anyhow::Result<Db> {
    let db = Db::open_with(&data.join("state.db"), SCHEMA)?;
    if db.meta_get("taken_over")?.is_none() {
        take_over(&db, &data.join("index.db"))?;
        db.meta_set("taken_over", b"1")?;
    }
    Ok(db)
}

/// Copies the secret and the keys from an `index.db` written by an earlier version.
fn take_over(state: &Db, index: &Path) -> anyhow::Result<()> {
    if !index.exists() {
        return Ok(());
    }
    let old = Connection::open_with_flags(index, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let has = |table: &str| -> rusqlite::Result<bool> {
        old.query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?",
            [table],
            |r| r.get(0),
        )
    };
    if has("meta")? {
        let secret: Option<Vec<u8>> = old
            .query_row("SELECT v FROM meta WHERE k = 'secret'", [], |r| r.get(0))
            .optional()?;
        if let Some(s) = secret {
            state.meta_set("secret", &s)?;
        }
    }
    if has("keys")? {
        let mut st = old.prepare(
            "SELECT id, name, hash, scope, libraries, origin, created, last_used FROM keys",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let n = rows.len();
        state.write(|t| {
            for (id, name, hash, scope, libs, origin, created, last_used) in rows {
                t.execute(
                    "INSERT OR IGNORE INTO keys (id, name, hash, scope, libraries, origin, created, last_used)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    params![id, name, hash, scope, libs, origin, created, last_used],
                )?;
            }
            Ok(())
        })?;
        if n > 0 {
            tracing::info!("state.db: took over {n} keys and the server secret from index.db");
        }
    }
    Ok(())
}

/// Copies `state.db` to `<data>/backups/state-<date>.db` (`VACUUM INTO`: consistent while the server runs), and
/// keeps the newest `keep`. Returns the file written.
pub fn backup(data: &Path, keep: usize) -> anyhow::Result<std::path::PathBuf> {
    let dir = data.join("backups");
    std::fs::create_dir_all(&dir)?;
    let name = format!("state-{}.db", chrono::Utc::now().format("%Y-%m-%dT%H%M%S"));
    let path = dir.join(&name);
    // Its own connection: `VACUUM INTO` cannot run in a transaction, and the pool's readers are query-only.
    let c = Connection::open(data.join("state.db"))?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.execute("VACUUM INTO ?", [path.to_string_lossy().to_string()])?;
    let mut olds: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("state-") && n.ends_with(".db"))
        })
        .collect();
    olds.sort();
    while olds.len() > keep.max(1) {
        let p = olds.remove(0);
        let _ = std::fs::remove_file(p);
    }
    Ok(path)
}

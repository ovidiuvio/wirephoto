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

-- Albums, smart albums and sets (docs/proposal.md, 4 and 6.2): references to files, never copies.
CREATE TABLE IF NOT EXISTS collections (
    id          TEXT PRIMARY KEY,           -- col_…
    kind        TEXT NOT NULL,              -- album | smart | set
    parent      TEXT,                       -- a set, or NULL at the top
    owner       TEXT NOT NULL,              -- usr_…
    name        TEXT NOT NULL,
    description TEXT,
    rules       TEXT,                       -- smart: the query
    sort        TEXT NOT NULL DEFAULT 'taken', -- taken | -taken | name | custom
    cover       TEXT,                       -- entry ID; NULL: the first item
    cover_focus TEXT,
    landing     TEXT,                       -- folder entry ID uploads into it land in
    created     INTEGER NOT NULL,
    updated     INTEGER NOT NULL,
    trashed_at  INTEGER
);
CREATE INDEX IF NOT EXISTS collections_owner ON collections(owner);

CREATE TABLE IF NOT EXISTS collection_items (
    collection TEXT NOT NULL,
    entry      TEXT NOT NULL,
    size       INTEGER NOT NULL,            -- anchors for re-attaching: size and name, then SHA-256
    name       TEXT NOT NULL,
    sha256     BLOB,
    position   REAL NOT NULL,               -- custom order; a move rewrites one row
    caption    TEXT,
    added_by   TEXT,
    added_at   INTEGER NOT NULL,
    PRIMARY KEY (collection, entry)
);
CREATE INDEX IF NOT EXISTS collection_items_entry ON collection_items(entry);

-- Ratings, flags, labels, titles, captions: shared by everyone who sees the photo (docs/proposal.md, 6.3).
CREATE TABLE IF NOT EXISTS annotations (
    entry   TEXT PRIMARY KEY,
    size    INTEGER NOT NULL,
    name    TEXT NOT NULL,
    sha256  BLOB,
    rating  INTEGER NOT NULL DEFAULT 0,     -- 0..5; 0 is unrated
    flag    INTEGER NOT NULL DEFAULT 0,     -- 1 pick, -1 reject, 0 none
    label   TEXT,
    title   TEXT,
    caption TEXT,
    times   TEXT NOT NULL DEFAULT '{}',     -- JSON: when each field last changed
    etag    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS annotations_rating ON annotations(rating);

CREATE TABLE IF NOT EXISTS keywords (
    id     INTEGER PRIMARY KEY,
    parent INTEGER,
    name   TEXT NOT NULL,
    UNIQUE (parent, name)
);
CREATE TABLE IF NOT EXISTS entry_keywords (
    entry   TEXT NOT NULL,
    keyword INTEGER NOT NULL,
    PRIMARY KEY (entry, keyword)
);
CREATE INDEX IF NOT EXISTS entry_keywords_keyword ON entry_keywords(keyword);

CREATE TABLE IF NOT EXISTS favourites (
    user  TEXT NOT NULL,
    entry TEXT NOT NULL,
    added INTEGER NOT NULL,
    PRIMARY KEY (user, entry)
);
CREATE INDEX IF NOT EXISTS favourites_entry ON favourites(entry);

-- Shares (docs/proposal.md, 6.7 and 7.4): a collection or folder for people with a role, and/or by a link.
CREATE TABLE IF NOT EXISTS shares (
    id           TEXT PRIMARY KEY,           -- shr_…
    target       TEXT NOT NULL,              -- col_… or a folder's ent_…
    created_by   TEXT NOT NULL,              -- usr_…
    title        TEXT,                       -- what guests see; NULL: the album's name
    token_hash   BLOB UNIQUE,                -- links only
    password     TEXT,                       -- argon2id; NULL: none
    epoch        INTEGER NOT NULL DEFAULT 0, -- bumped on a new password or link: old URLs stop working
    expires      INTEGER,
    allow        TEXT NOT NULL DEFAULT '',   -- comma list: originals, zip, dates, captions
    max_preview  INTEGER NOT NULL DEFAULT 2560,
    upload_quota INTEGER,
    uploaded     INTEGER NOT NULL DEFAULT 0,
    created      INTEGER NOT NULL,
    revoked      INTEGER
);
CREATE INDEX IF NOT EXISTS shares_target ON shares(target);

CREATE TABLE IF NOT EXISTS share_members (
    share TEXT NOT NULL,
    user  TEXT NOT NULL,
    role  TEXT NOT NULL,                     -- viewer | contributor | editor
    PRIMARY KEY (share, user)
);
CREATE INDEX IF NOT EXISTS share_members_user ON share_members(user);

CREATE TABLE IF NOT EXISTS share_usage (
    share     TEXT NOT NULL,
    day       INTEGER NOT NULL,              -- days since 1970
    views     INTEGER NOT NULL DEFAULT 0,
    downloads INTEGER NOT NULL DEFAULT 0,
    uploads   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (share, day)
);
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

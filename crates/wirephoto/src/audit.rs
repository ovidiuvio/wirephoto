//! The audit trail: every change made through the API (uploads, folders, copies, moves, deletes, restores), every
//! refused request, every key created or revoked, and what the server deletes itself (the trash it empties).
//! Each is a line in the log (`wirephoto::audit`) and a row in `audit.db`, kept `[log] audit_days`
//! (`wirephoto audit` lists them). Plain requests are the access log's (`wirephoto::access`), not this.
//!
//! `audit.db` is a file of its own (docs/proposal.md, 5.1): it is a record of what people did, not a cache of the
//! disk, and it is kept out of `state.db` so that backups of that stay small. Rows written to `index.db` by an
//! earlier version are moved over on the first open.

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};

use rusqlite::{Connection, OpenFlags, params};

use crate::app::App;
use crate::db::Db;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    k  TEXT PRIMARY KEY,
    v  BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS audit (
    id       INTEGER PRIMARY KEY,
    time     INTEGER NOT NULL,
    op       TEXT NOT NULL,
    key      TEXT,
    user     TEXT,
    client   TEXT,
    entry    TEXT,
    path     TEXT,
    detail   TEXT NOT NULL,
    status   INTEGER NOT NULL,
    ms       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS audit_time ON audit(time);
"#;

/// Opens `audit.db` in the data folder, moving the rows an earlier version kept in `index.db` on the first open.
pub fn open(data: &std::path::Path) -> anyhow::Result<Db> {
    let db = Db::open_with(&data.join("audit.db"), SCHEMA)?;
    if db.meta_get("taken_over")?.is_none() {
        let index = data.join("index.db");
        if index.exists() {
            let old = Connection::open_with_flags(&index, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let has: bool = old.query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'audit'",
                [],
                |r| r.get(0),
            )?;
            if has {
                let mut st = old.prepare(
                    "SELECT time, op, key, client, entry, path, detail, status, ms FROM audit ORDER BY id",
                )?;
                let rows = st
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, String>(6)?,
                            r.get::<_, i64>(7)?,
                            r.get::<_, i64>(8)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                db.write(|t| {
                    for r in rows {
                        t.execute(
                            "INSERT INTO audit (time, op, key, client, entry, path, detail, status, ms)
                             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                            params![r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8],
                        )?;
                    }
                    Ok(())
                })?;
            }
        }
        db.meta_set("taken_over", b"1")?;
    }
    Ok(db)
}

/// Who is asking, set for every request by the access log and filled in by authentication: what the audit
/// trail records as the actor.
#[derive(Clone, Debug, Default)]
pub struct RequestInfo {
    /// The client's address: the connection's, or the one a trusted proxy names (`[http] trusted_proxies`).
    pub client: Option<IpAddr>,
    /// The request came through a trusted proxy (its `X-Forwarded-Proto` is believed).
    pub via_proxy: bool,
    /// The key's name, once authenticated.
    pub key: Arc<OnceLock<String>>,
    /// The signed-in person's name, once authenticated (with a session, or as a key's owner).
    pub user: Arc<OnceLock<String>>,
}

impl RequestInfo {
    pub fn key_name(&self) -> Option<&str> {
        self.key.get().map(String::as_str)
    }

    pub fn user_name(&self) -> Option<&str> {
        self.user.get().map(String::as_str)
    }

    /// Who, for the access log: the key, else the person.
    pub fn who(&self) -> Option<&str> {
        self.key_name().or_else(|| self.user_name())
    }
}

/// One audited operation.
#[derive(Debug, Default)]
pub struct Event<'a> {
    /// `upload`, `create-folder`, `copy`, `move`, `delete`, `restore`, `denied`, `key-create`, `key-revoke`,
    /// `purge`.
    pub op: &'a str,
    pub key: Option<&'a str>,
    pub user: Option<&'a str>,
    pub client: Option<String>,
    pub entry: Option<&'a str>,
    pub path: Option<&'a str>,
    pub detail: String,
    pub status: u16,
    pub ms: u64,
}

impl<'a> Event<'a> {
    pub fn new(op: &'a str, detail: impl Into<String>) -> Self {
        Event {
            op,
            detail: detail.into(),
            status: 200,
            ..Default::default()
        }
    }

    /// The actor, from the request.
    pub fn by(mut self, info: Option<&'a RequestInfo>, key: Option<&'a str>) -> Self {
        self.key = key.or_else(|| info.and_then(|i| i.key_name()));
        self.user = info.and_then(|i| i.user_name());
        self.client = info.and_then(|i| i.client).map(|ip| ip.to_string());
        self
    }

    pub fn entry(mut self, id: &'a str, path: &'a str) -> Self {
        self.entry = Some(id);
        self.path = Some(path);
        self
    }

    pub fn status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }

    pub fn took(mut self, started: std::time::Instant) -> Self {
        self.ms = started.elapsed().as_millis() as u64;
        self
    }
}

/// Logs and stores an event. Never fails the operation it describes (a write error is logged).
pub fn record(app: &App, e: Event) {
    record_in(&app.audit, e)
}

/// The same, with only `audit.db` at hand (the `keys` command).
pub fn record_in(db: &Db, e: Event) {
    tracing::info!(
        target: "wirephoto::audit",
        op = e.op,
        key = e.key.unwrap_or("-"),
        user = e.user.unwrap_or("-"),
        client = e.client.as_deref().unwrap_or("-"),
        path = e.path.unwrap_or("-"),
        status = e.status,
        ms = e.ms,
        "{}",
        e.detail
    );
    let res = db.write(|t| {
        t.execute(
            "INSERT INTO audit (time, op, key, user, client, entry, path, detail, status, ms) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![crate::util::now_secs(), e.op, e.key, e.user, e.client, e.entry, e.path, e.detail, e.status, e.ms as i64],
        )?;
        Ok(())
    });
    if let Err(err) = res {
        tracing::warn!("audit trail not written: {err:#}");
    }
}

/// Drops rows older than `days` (0 keeps everything).
pub fn prune(app: &App, days: u32) -> anyhow::Result<usize> {
    if days == 0 {
        return Ok(0);
    }
    let cutoff = crate::util::now_secs() - days as i64 * 86400;
    app.audit
        .write(|t| Ok(t.execute("DELETE FROM audit WHERE time < ?", [cutoff])?))
}

/// A stored event, for `wirephoto audit`.
#[derive(Debug, serde::Serialize)]
pub struct Row {
    pub time: i64,
    pub op: String,
    pub key: Option<String>,
    pub user: Option<String>,
    pub client: Option<String>,
    pub path: Option<String>,
    pub detail: String,
    pub status: u16,
    pub ms: u64,
}

/// Events since `since` (unix seconds), newest last, optionally of one key or op.
pub fn list(
    db: &Db,
    since: i64,
    key: Option<&str>,
    op: Option<&str>,
    limit: usize,
) -> anyhow::Result<Vec<Row>> {
    db.read(|c| {
        let mut st = c.prepare(
            "SELECT time, op, key, user, client, path, detail, status, ms FROM audit
             WHERE time >= ?1 AND (?2 IS NULL OR key = ?2 OR user = ?2) AND (?3 IS NULL OR op = ?3)
             ORDER BY id DESC LIMIT ?4",
        )?;
        let mut rows = st
            .query_map(params![since, key, op, limit as i64], |r| {
                Ok(Row {
                    time: r.get(0)?,
                    op: r.get(1)?,
                    key: r.get(2)?,
                    user: r.get(3)?,
                    client: r.get(4)?,
                    path: r.get(5)?,
                    detail: r.get(6)?,
                    status: r.get::<_, i64>(7)? as u16,
                    ms: r.get::<_, i64>(8)? as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.reverse();
        Ok(rows)
    })
}

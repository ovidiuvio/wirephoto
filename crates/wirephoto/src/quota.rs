//! Storage quotas (docs/proposal.md, 6.14).
//!
//! | Quota | Counts |
//! |---|---|
//! | A person's (`users.quota`) | Everything in the libraries they own, plus every file they put into a library someone else owns (`stored_by`). Not their trash: members cannot empty it |
//! | A library's (`libraries.quota`) | Every file in it, its trash included (the trash takes the disk until it is emptied) |
//!
//! A write that would go over either is refused before the file is published, with `507 quota-exceeded` and the
//! numbers. Bytes still arriving in unfinished tus uploads are counted as reserved, so parallel uploads that fit
//! alone cannot overflow together. Whatever the quotas, nothing is written into a disk with less than the
//! free-space floor left (2% of the disk or 5 GB, whichever is less).
//!
//! Reading, renaming, moving within a library, trashing and restoring are never refused: a person over quota
//! can always tidy up. Files added on disk by other means are counted but cannot be stopped.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rusqlite::params;

use crate::app::{App, Library};
use crate::db::EntryRow;
use crate::http::error::{ApiError, ApiResult};
use crate::principal::Principal;
use crate::status::human;

/// A library's usage: bytes in files, bytes in its trash, files.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibUsage {
    pub bytes: u64,
    pub trash_bytes: u64,
    pub files: u64,
}

/// Library usage, recomputed when the index changed and at most every few seconds.
#[derive(Default)]
pub struct UsageCache {
    libs: parking_lot::Mutex<HashMap<String, (u64, Instant, LibUsage)>>,
}

const STALE_OK: Duration = Duration::from_secs(5);

pub fn library_usage(app: &App, lib: &str) -> anyhow::Result<LibUsage> {
    let writes = app.writes();
    if let Some((w, at, u)) = app.usage_cache.libs.lock().get(lib)
        && (*w == writes || at.elapsed() < STALE_OK)
    {
        return Ok(*u);
    }
    let u = app.db.read(|c| {
        Ok(c.query_row(
            "SELECT COALESCE(SUM(CASE WHEN trashed_at IS NULL THEN size END), 0),
                    COALESCE(SUM(CASE WHEN trashed_at IS NOT NULL THEN size END), 0),
                    COALESCE(SUM(trashed_at IS NULL), 0)
             FROM entries WHERE library = ? AND kind != 0 AND missing = 0",
            [lib],
            |r| {
                Ok(LibUsage {
                    bytes: r.get::<_, i64>(0)? as u64,
                    trash_bytes: r.get::<_, i64>(1)? as u64,
                    files: r.get::<_, i64>(2)? as u64,
                })
            },
        )?)
    })?;
    app.usage_cache
        .libs
        .lock()
        .insert(lib.to_string(), (writes, Instant::now(), u));
    Ok(u)
}

/// Bytes a person uses: their own libraries' files (not trash), and what they put into others'.
pub fn person_usage(app: &App, user: &str, owner_role: bool) -> anyhow::Result<u64> {
    let metas = app.lib_meta.read().clone();
    let mut total = 0u64;
    for lib in app.libraries() {
        let owner = metas.get(&lib.api_id).and_then(|m| m.owner.clone());
        let mine = match owner {
            Some(o) => o == user,
            None => owner_role,
        };
        if mine {
            total += library_usage(app, &lib.api_id)?.bytes;
        }
    }
    // Files they put into others' libraries, still there and not in the trash.
    let ids: Vec<String> = app.state.read(|c| {
        let mut st = c.prepare("SELECT entry FROM stored_by WHERE user = ?")?;
        let rows = st
            .query_map([user], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })?;
    for chunk in ids.chunks(500) {
        let n: i64 = app.db.read(|c| {
            let sql = format!(
                "SELECT COALESCE(SUM(size), 0) FROM entries WHERE id IN ({}) AND trashed_at IS NULL AND missing = 0",
                vec!["?"; chunk.len()].join(",")
            );
            Ok(c.query_row(&sql, rusqlite::params_from_iter(chunk.iter()), |r| r.get(0))?)
        })?;
        total += n as u64;
    }
    Ok(total)
}

/// Bytes reserved by uploads still arriving: into a library, or by anyone acting for a person.
fn reserved(app: &App, lib: Option<&str>, uploader_ids: &[String]) -> anyhow::Result<u64> {
    app.db.read(|c| {
        let mut total: i64 = 0;
        if let Some(lib) = lib {
            total += c.query_row(
                "SELECT COALESCE(SUM(length - received), 0) FROM tus WHERE entry IS NULL AND library = ? AND expires > ?",
                params![lib, crate::util::now_secs()],
                |r| r.get::<_, i64>(0),
            )?;
        }
        for id in uploader_ids {
            total += c.query_row(
                "SELECT COALESCE(SUM(length - received), 0) FROM tus WHERE entry IS NULL AND key = ? AND expires > ?",
                params![id, crate::util::now_secs()],
                |r| r.get::<_, i64>(0),
            )?;
        }
        Ok(total.max(0) as u64)
    })
}

/// The free-space floor of a disk: 2% of it or 5 GB, whichever is less.
fn floor(total: u64) -> u64 {
    (total / 50).min(5 << 30)
}

/// Refuses a write of `bytes` into `lib` that would take `p`'s person, or the library, over its quota, or the
/// disk under its free-space floor. `reserved_already`: bytes of this write already counted as reserved (a tus
/// upload finishing), not to be counted twice.
pub fn check(
    app: &App,
    p: &Principal,
    lib: &Library,
    bytes: u64,
    reserved_already: u64,
) -> ApiResult<()> {
    // The disk first: it is the hard limit.
    if let Some((free, total)) = crate::resources::disk(&lib.fs.root) {
        let need = bytes.saturating_sub(reserved_already);
        if free < floor(total) + need {
            return Err(ApiError::quota(format!(
                "the disk {} is nearly full: {} free, and wirephoto keeps {} free",
                lib.fs.root.display(),
                human(free),
                human(floor(total))
            )));
        }
    }
    let meta = app.lib_meta.read().get(&lib.api_id).cloned();
    if let Some(q) = meta.as_ref().and_then(|m| m.quota) {
        let u = library_usage(app, &lib.api_id)?;
        let used = u.bytes
            + u.trash_bytes
            + reserved(app, Some(&lib.api_id), &[])?.saturating_sub(reserved_already);
        if used + bytes > q as u64 {
            return Err(ApiError::quota(format!(
                "{}: {} of {} used; this needs {}",
                lib.cfg().name,
                human(used),
                human(q as u64),
                human(bytes)
            )));
        }
    }
    if let Some(u) = &p.user
        && let Some(q) = u.quota
    {
        let mut ids = vec![u.id.clone()];
        ids.extend(
            crate::auth::Keys::list(&app.state)?
                .into_iter()
                .filter(|k| k.owner.as_deref() == Some(&u.id))
                .map(|k| k.id),
        );
        let used = person_usage(app, &u.id, u.role == crate::accounts::Role::Owner)?
            + reserved(app, None, &ids)?.saturating_sub(reserved_already);
        if used + bytes > q as u64 {
            return Err(ApiError::quota(format!(
                "{}: {} of {} used; this needs {}",
                u.display,
                human(used),
                human(q as u64),
                human(bytes)
            )));
        }
    }
    Ok(())
}

/// Records that `p`'s person put `row` into a library they do not own: it counts against their quota.
pub fn stored(app: &App, p: &Principal, lib: &Library, row: &EntryRow) {
    let Some(user) = p.person.id.clone() else {
        return;
    };
    let owner = app
        .lib_meta
        .read()
        .get(&lib.api_id)
        .and_then(|m| m.owner.clone());
    let theirs = match owner {
        Some(o) => o == user,
        None => p.person.role == crate::accounts::Role::Owner,
    };
    if theirs {
        return;
    }
    let _ = app.state.write(|t| {
        t.execute(
            "INSERT OR REPLACE INTO stored_by (entry, user, size, name, sha256) VALUES (?, ?, ?, ?, ?)",
            params![row.id, user, row.size as i64, row.name, row.sha256],
        )?;
        Ok(())
    });
}

/// A library's usage for the API, with its quota.
pub fn usage_json(app: &App, lib: &str) -> Option<wirephoto_api::Usage> {
    let u = library_usage(app, lib).ok()?;
    let quota = app
        .lib_meta
        .read()
        .get(lib)
        .and_then(|m| m.quota)
        .map(|q| q as u64);
    Some(wirephoto_api::Usage {
        bytes: u.bytes,
        trash_bytes: u.trash_bytes,
        files: u.files,
        quota,
    })
}

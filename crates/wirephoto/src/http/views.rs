//! Views across a library that the web UI and apps need (docs/proposal.md, 6.5 and 6.12):
//!
//! | | |
//! |---|---|
//! | `GET /v1/timeline?scope=…` | Days with photos, their counts and mean shape, for laying out a timeline before listing it |
//! | `POST /v1/uploads/target` | The folder an upload lands in: a folder given, or the person's default |

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Query, State};
use rusqlite::types::Value;
use serde::Deserialize;
use serde_json::{Value as J, json};
use wirephoto_api::Kind;

use super::auth::Caller;
use super::entries::load;
use super::error::{ApiError, ApiResult};
use crate::app::App;
use crate::principal::Principal;
use crate::{db, kind};

#[derive(Deserialize)]
pub struct TimelineQuery {
    /// `all`, `library:<id>`, `folder:<entry id>` (recursive), `mine` (the caller's own libraries) or `shared`.
    scope: Option<String>,
}

/// Grouped counts are cached per scope and caller's libraries, recomputed when the index changed and at most
/// every few seconds: a first index changes it constantly, and a timeline that lags by seconds is fine.
#[derive(Default)]
pub struct TimelineCache {
    map: parking_lot::Mutex<HashMap<String, (u64, Instant, J)>>,
}

const STALE_OK: Duration = Duration::from_secs(5);

pub async fn timeline(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<TimelineQuery>,
) -> ApiResult<Json<J>> {
    let a = app.clone();
    let v =
        tokio::task::spawn_blocking(move || compute(&a, &p, q.scope.as_deref().unwrap_or("all")))
            .await??;
    Ok(Json(v))
}

fn photo_kinds() -> [i64; 3] {
    [
        kind::to_i64(Kind::Image),
        kind::to_i64(Kind::Raw),
        kind::to_i64(Kind::Video),
    ]
}

/// The libraries and path prefix a scope covers, for this caller.
fn scope_filter(app: &App, p: &Principal, scope: &str) -> ApiResult<(Vec<String>, Option<String>)> {
    let readable = |pred: &dyn Fn(&str) -> bool| -> Vec<String> {
        app.libraries()
            .iter()
            .map(|l| l.api_id.clone())
            .filter(|l| p.may_use(l) && pred(l))
            .collect()
    };
    let metas = app.lib_meta.read().clone();
    let mine = |l: &str| {
        let owner = metas.get(l).and_then(|m| m.owner.clone());
        match (&p.person.id, owner) {
            (Some(me), Some(o)) => *me == o,
            // The server owner's libraries have no owner recorded.
            (_, None) => p.person.role == crate::accounts::Role::Owner,
            _ => false,
        }
    };
    Ok(match scope.split_once(':') {
        None if scope == "all" => (readable(&|_| true), None),
        None if scope == "mine" => (readable(&|l| mine(l)), None),
        None if scope == "shared" => (readable(&|l| !mine(l)), None),
        Some(("library", id)) => {
            if !p.may_use(id) || app.library(id).is_none() {
                return Err(ApiError::not_found());
            }
            (vec![id.to_string()], None)
        }
        Some(("folder", id)) => {
            let row = app.db.read(|c| Ok(load(c, p, id)))??;
            if row.kind != Kind::Folder {
                return Err(ApiError::invalid("not a folder"));
            }
            let prefix = (!row.path.is_empty()).then(|| format!("{}/", row.path));
            (vec![row.library], prefix)
        }
        _ => return Err(ApiError::invalid(format!("unknown scope {scope:?}"))),
    })
}

fn compute(app: &App, p: &Principal, scope: &str) -> ApiResult<J> {
    let (libs, prefix) = scope_filter(app, p, scope)?;
    let cache_key = format!(
        "{scope}|{}|{}",
        libs.join(","),
        prefix.as_deref().unwrap_or("")
    );
    let writes = app.writes();
    if let Some((w, at, v)) = app.timeline_cache.map.lock().get(&cache_key)
        && (*w == writes || at.elapsed() < STALE_OK)
    {
        return Ok(v.clone());
    }
    if libs.is_empty() {
        return Ok(json!({"buckets": [], "undated": 0, "unread": 0}));
    }
    let mut wh = vec![
        format!("e.library IN ({})", vec!["?"; libs.len()].join(",")),
        "e.trashed_at IS NULL".to_string(),
        "e.missing = 0".to_string(),
        format!(
            "e.kind IN ({})",
            photo_kinds().map(|k| k.to_string()).join(",")
        ),
    ];
    let mut args: Vec<Value> = libs.iter().cloned().map(Value::Text).collect();
    if let Some(pre) = &prefix {
        wh.push("substr(e.path, 1, ?) = ?".into());
        args.push(Value::Integer(pre.len() as i64));
        args.push(Value::Text(pre.clone()));
    }
    let wh = wh.join(" AND ");
    let v = app.db.read(|c| {
        let mut st = c.prepare(&format!(
            "SELECT e.taken_date, COUNT(*), AVG(CASE WHEN e.height > 0 THEN CAST(e.width AS REAL) / e.height END)
             FROM entries e WHERE {wh} AND e.taken_date IS NOT NULL
             GROUP BY e.taken_date ORDER BY e.taken_date DESC"
        ))?;
        let buckets = st
            .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                let aspect: Option<f64> = r.get(2)?;
                Ok(json!({
                    "day": r.get::<_, String>(0)?,
                    "count": r.get::<_, i64>(1)?,
                    "aspect": (aspect.unwrap_or(1.5) * 100.0).round() / 100.0,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let (undated, unread): (i64, i64) = c.query_row(
            &format!(
                "SELECT COALESCE(SUM(e.media_state = {done} AND e.taken IS NULL), 0),
                        COALESCE(SUM(e.media_state = {pending}), 0)
                 FROM entries e WHERE {wh}",
                done = db::MEDIA_DONE,
                pending = db::MEDIA_PENDING
            ),
            rusqlite::params_from_iter(args.iter()),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(json!({"buckets": buckets, "undated": undated, "unread": unread}))
    })?;
    app.timeline_cache
        .map
        .lock()
        .insert(cache_key, (writes, Instant::now(), v.clone()));
    Ok(v)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetQuery {
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    collection: Option<String>,
}

/// `POST /v1/uploads/target`: where an upload lands (docs/proposal.md, 6.12), decided before the first byte so
/// every client lands uploads in the same place.
pub async fn upload_target(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Json(q): Json<TargetQuery>,
) -> ApiResult<Json<J>> {
    if let Some(f) = p.upload_only() {
        // Its one folder, and nothing about it.
        return Ok(Json(json!({"folder": f})));
    }
    let a = app.clone();
    let row = tokio::task::spawn_blocking(move || -> ApiResult<db::EntryRow> {
        if let Some(c) = q.collection {
            return crate::collections::landing(&a, &p, &c);
        }
        match q.folder {
            Some(id) => {
                let row = a.db.read(|c| Ok(load(c, &p, &id)))??;
                if row.kind != Kind::Folder || row.is_trashed() {
                    return Err(ApiError::invalid("not a folder"));
                }
                crate::write::writable(&a, &p, &row)?;
                Ok(row)
            }
            None => default_target(&a, &p),
        }
    })
    .await??;
    Ok(Json(json!({
        "folder": row.id,
        "library": row.library,
        "path": format!("/{}", row.path),
    })))
}

/// Where someone's uploads go when they say nothing: their chosen folder, else `Uploads/<today>` in their
/// personal library, else in the first library they may write.
pub fn default_target(app: &Arc<App>, p: &Principal) -> ApiResult<db::EntryRow> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    upload_folder(app, p, &[], &[&today])
}

/// A folder (made where missing) in the caller's upload folder: `chosen` under the folder they chose in their
/// settings, else `names` under `Uploads` in their personal library, else in the first library they may write.
pub fn upload_folder(
    app: &Arc<App>,
    p: &Principal,
    chosen: &[&str],
    names: &[&str],
) -> ApiResult<db::EntryRow> {
    if let Some(id) = p.user.as_ref().and_then(|u| u.upload_to.clone())
        && let Ok(row) = app.db.read(|c| Ok(load(c, p, &id)))?
        && row.kind == Kind::Folder
        && !row.is_trashed()
        && crate::write::writable(app, p, &row).is_ok()
    {
        return crate::write::ensure_folders(app, p, &row, chosen);
    }
    let (lib, p) = match crate::people::personal_library(app, p)? {
        // Made just now, perhaps: the caller's access is worked out again to include it.
        Some(l) => {
            let user = match &p.user {
                Some(u) => crate::accounts::by_id(&app.state, &u.id)?,
                None => None,
            };
            (l, app.principal(p.key.clone(), user)?)
        }
        None => (
            app.libraries()
                .iter()
                .find(|l| p.may_write(&l.api_id) && !l.cfg().read_only && !l.is_offline())
                .cloned()
                .ok_or_else(|| ApiError::forbidden("there is no library you may upload into"))?,
            p.clone(),
        ),
    };
    let root_id = lib.root_id.read().clone();
    let root = app.db.read(|c| Ok(load(c, &p, &root_id)))??;
    let mut all = vec!["Uploads"];
    all.extend_from_slice(names);
    crate::write::ensure_folders(app, &p, &root, &all)
}

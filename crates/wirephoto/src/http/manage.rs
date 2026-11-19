//! Sessions, the people directory, library storage and rescans, and `state.db` backups (docs/proposal.md, 6.10,
//! 7.3 and 9.8).
//!
//! | | |
//! |---|---|
//! | `GET /auth/sessions` · `DELETE /auth/sessions/{id}` · `POST /auth/sessions/end-others` | One's own sign-ins |
//! | `GET, DELETE /v1/admin/users/{id}/sessions` | Someone's sign-ins; end them all |
//! | `GET /v1/people` | Everyone with an account, for choosing whom to share with |
//! | `GET /v1/admin/libraries/{id}/storage` · `POST …/rescan` | What a library holds; look at its disk again |
//! | `GET, POST /v1/admin/backups` · `GET …/{name}` | `state.db` backups: list, make one now, download |

use std::sync::Arc;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::params;
use serde_json::{Value as J, json};

use super::admin::{reader, writer};
use super::auth::{Caller, cookie};
use super::error::{ApiError, ApiResult};
use crate::accounts::{self, SESSION_COOKIE};
use crate::app::App;
use crate::audit::{self, Event, RequestInfo};
use crate::principal::Principal;
use crate::util;

async fn run<T: Send + 'static>(f: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await?
}

/// A session's ID as the API shows it: part of its hash (the cookie itself is never shown).
fn session_id(hash: &[u8]) -> String {
    util::b64url(&hash[..hash.len().min(12)])
}

/// A session as stored: hash, created, last seen, browser, address.
type SessionRow = (Vec<u8>, i64, i64, Option<String>, Option<String>);

fn sessions_of(app: &App, user: &str, current: Option<&[u8]>) -> anyhow::Result<Vec<J>> {
    let now = util::now_secs();
    let rows: Vec<SessionRow> = app.state.read(|c| {
        let mut st = c.prepare(
            "SELECT hash, created, last_seen, agent, address FROM sessions WHERE user = ? AND expires > ?
             ORDER BY last_seen DESC",
        )?;
        let rows = st
            .query_map(params![user, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    })?;
    let t = |s: i64| util::rfc3339_ns(s.saturating_mul(1_000_000_000));
    Ok(rows
        .into_iter()
        .map(|(hash, created, seen, agent, address)| {
            json!({
                "id": session_id(&hash),
                "created": t(created),
                "lastSeen": t(seen),
                "agent": agent,
                "address": address,
                "current": current == Some(hash.as_slice()),
            })
        })
        .collect())
}

fn end_matching(app: &App, user: &str, keep: impl Fn(&[u8]) -> bool) -> anyhow::Result<usize> {
    app.state.write(|t| {
        let hashes: Vec<Vec<u8>> = {
            let mut st = t.prepare("SELECT hash FROM sessions WHERE user = ?")?;
            st.query_map([user], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        let mut n = 0;
        for h in hashes {
            if !keep(&h) {
                n += t.execute("DELETE FROM sessions WHERE hash = ?", [&h])?;
            }
        }
        Ok(n)
    })
}

/// The signed-in person and the hash of the session they came with (sessions are managed from a session).
fn me(p: &Principal, headers: &HeaderMap) -> ApiResult<(String, Option<Vec<u8>>)> {
    let u = p
        .user
        .as_ref()
        .filter(|_| p.key.is_none())
        .ok_or_else(|| ApiError::forbidden("sign-ins are managed from a signed-in session"))?;
    Ok((
        u.id.clone(),
        cookie(headers, SESSION_COOKIE).map(accounts::token_hash),
    ))
}

/// `GET /auth/sessions`.
pub async fn my_sessions(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    headers: HeaderMap,
) -> ApiResult<Json<J>> {
    let (user, current) = me(&p, &headers)?;
    run(move || {
        Ok(Json(
            json!({"items": sessions_of(&app, &user, current.as_deref())?}),
        ))
    })
    .await
}

/// `DELETE /auth/sessions/{id}`: signs one device out.
pub async fn end_my_session(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let (user, _) = me(&p, &headers)?;
    run(move || {
        let n = end_matching(&app, &user, |h| session_id(h) != id)?;
        if n == 0 {
            return Err(ApiError::not_found());
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// `POST /auth/sessions/end-others`: signs out everywhere but here.
pub async fn end_other_sessions(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    headers: HeaderMap,
) -> ApiResult<Json<J>> {
    let (user, current) = me(&p, &headers)?;
    run(move || {
        let n = end_matching(&app, &user, |h| current.as_deref() == Some(h))?;
        Ok(Json(json!({"ended": n})))
    })
    .await
}

/// `GET /v1/admin/users/{id}/sessions`.
pub async fn user_sessions(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<J>> {
    reader(&app, &p)?;
    run(move || {
        accounts::by_id(&app.state, &id)?.ok_or_else(ApiError::not_found)?;
        Ok(Json(json!({"items": sessions_of(&app, &id, None)?})))
    })
    .await
}

/// `DELETE /v1/admin/users/{id}/sessions`: signs them out everywhere (their keys keep working).
pub async fn end_user_sessions(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
) -> ApiResult<Json<J>> {
    writer(&app, &p)?;
    run(move || {
        let u = accounts::by_id(&app.state, &id)?.ok_or_else(ApiError::not_found)?;
        if u.role == accounts::Role::Owner && !p.owner_session() {
            return Err(ApiError::forbidden("only the owner signs the owner out"));
        }
        let n = end_matching(&app, &id, |_| false)?;
        audit::record(
            &app,
            Event::new(
                "sessions-end",
                format!("signed {} out everywhere ({n})", u.name),
            )
            .by(info.as_ref().map(|i| &i.0), Some(&p.name)),
        );
        Ok(Json(json!({"ended": n})))
    })
    .await
}

/// `GET /v1/people`: who can be shared with. Anyone signed in (or acting for someone) sees the names of the
/// accounts on the server, as in a family address book; nothing about their libraries or photos.
pub async fn people(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    if p.person.id.is_none() || p.upload_only().is_some() {
        return Err(ApiError::forbidden("people are listed for people"));
    }
    run(move || {
        let items: Vec<J> = accounts::list(&app.state)?
            .into_iter()
            .filter(|u| !u.disabled)
            .map(|u| json!({"id": u.id, "name": u.name, "display": u.display}))
            .collect();
        Ok(Json(json!({"items": items})))
    })
    .await
}

/// `GET /v1/admin/libraries/{id}/storage`: counts and bytes by kind and by year, the largest folders, the trash.
/// Totals only: a private library's photos are not listed here (admins see sizes, not contents).
pub async fn storage(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<J>> {
    reader(&app, &p)?;
    run(move || {
        let lib = app.library_any(&id).ok_or_else(ApiError::not_found)?;
        let private = !p.may_use(&lib.api_id);
        let v = app.db.read(|c| {
            let by_kind: Vec<J> = {
                let mut st = c.prepare(
                    "SELECT kind, COUNT(*), COALESCE(SUM(size), 0) FROM entries
                     WHERE library = ? AND kind != 0 AND trashed_at IS NULL AND missing = 0 GROUP BY kind ORDER BY 3 DESC",
                )?;
                st.query_map([&lib.api_id], |r| {
                    let k = crate::kind::from_i64(r.get::<_, i64>(0)?);
                    Ok(json!({"kind": k, "files": r.get::<_, i64>(1)?, "bytes": r.get::<_, i64>(2)?}))
                })?
                .collect::<Result<_, _>>()?
            };
            let by_year: Vec<J> = {
                let mut st = c.prepare(
                    "SELECT COALESCE(substr(taken_date, 1, 4), 'undated') AS y, COUNT(*), COALESCE(SUM(size), 0) FROM entries
                     WHERE library = ? AND kind != 0 AND trashed_at IS NULL AND missing = 0 GROUP BY y ORDER BY y DESC",
                )?;
                st.query_map([&lib.api_id], |r| {
                    Ok(json!({"year": r.get::<_, String>(0)?, "files": r.get::<_, i64>(1)?, "bytes": r.get::<_, i64>(2)?}))
                })?
                .collect::<Result<_, _>>()?
            };
            // Largest top-level and second-level folders, by the files under them.
            let largest: Vec<J> = {
                let mut st = c.prepare(
                    "SELECT f.id, f.path, COUNT(e.rowid), COALESCE(SUM(e.size), 0)
                     FROM entries f JOIN entries e ON e.library = f.library AND substr(e.path, 1, length(f.path) + 1) = f.path || '/'
                     WHERE f.library = ?1 AND f.kind = 0 AND f.path != '' AND f.trashed_at IS NULL AND f.missing = 0
                       AND instr(substr(f.path, instr(f.path, '/') + 1), '/') = 0
                       AND e.kind != 0 AND e.trashed_at IS NULL AND e.missing = 0
                     GROUP BY f.rowid ORDER BY 4 DESC LIMIT 12",
                )?;
                st.query_map([&lib.api_id], |r| {
                    Ok(json!({"id": r.get::<_, String>(0)?, "path": format!("/{}", r.get::<_, String>(1)?),
                              "files": r.get::<_, i64>(2)?, "bytes": r.get::<_, i64>(3)?}))
                })?
                .collect::<Result<_, _>>()?
            };
            let trash: (i64, i64) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM entries
                 WHERE library = ? AND kind != 0 AND trashed_at IS NOT NULL AND missing = 0",
                [&lib.api_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok(json!({
                "byKind": by_kind,
                "byYear": by_year,
                // Folder names in someone's private library are theirs: not shown to admins.
                "largestFolders": if private { J::Array(vec![]) } else { J::Array(largest) },
                "trash": {"files": trash.0, "bytes": trash.1},
            }))
        })?;
        Ok(Json(v))
    })
    .await
}

/// `POST /v1/admin/libraries/{id}/rescan`: reads the library's folders again now, in the background (`202`).
pub async fn rescan(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    writer(&app, &p)?;
    let lib = app.library(&id).ok_or_else(ApiError::not_found)?;
    if let Some(why) = lib.offline() {
        return Err(ApiError::storage_unavailable(why));
    }
    let a = app.clone();
    let name = p.name.clone();
    tokio::task::spawn_blocking(move || {
        audit::record(
            &a,
            Event::new("rescan", format!("rescan of {}", lib.cfg().name))
                .by(info.as_ref().map(|i| &i.0), Some(&name)),
        );
        if let Err(e) = crate::indexer::scan(&a, &lib) {
            tracing::warn!(library = %lib.api_id, "rescan: {e:#}");
        }
        a.work.notify_one();
    });
    Ok(StatusCode::ACCEPTED)
}

/// How many `state.db` backups are kept.
pub const KEEP_BACKUPS: usize = 14;

fn backups_dir(app: &App) -> std::path::PathBuf {
    app.config.data.join("backups")
}

fn list_backups(app: &App) -> anyhow::Result<Vec<J>> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(backups_dir(app)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.starts_with("state-") && name.ends_with(".db")) {
                continue;
            }
            let meta = e.metadata()?;
            let created = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0);
            out.push(
                json!({"name": name, "size": meta.len(), "created": util::rfc3339_ns(created)}),
            );
        }
    }
    out.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
    Ok(out)
}

pub async fn backups(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    reader(&app, &p)?;
    run(move || {
        Ok(Json(
            json!({"items": list_backups(&app)?, "keep": KEEP_BACKUPS}),
        ))
    })
    .await
}

pub async fn make_backup(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
) -> ApiResult<Response> {
    writer(&app, &p)?;
    run(move || {
        let path = crate::state::backup(&app.config.data, KEEP_BACKUPS)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        audit::record(
            &app,
            Event::new("backup", format!("state.db backed up as {name}"))
                .by(info.as_ref().map(|i| &i.0), Some(&p.name)),
        );
        let item = list_backups(&app)?
            .into_iter()
            .find(|b| b["name"] == name.as_str())
            .unwrap_or(json!({"name": name}));
        let mut r = Json(item).into_response();
        *r.status_mut() = StatusCode::CREATED;
        Ok(r)
    })
    .await
}

/// `GET /v1/admin/backups/{name}`: the file. It holds every account's password hash and the server secret, so
/// only the owner, signed in, may download it.
pub async fn download_backup(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> ApiResult<Response> {
    reader(&app, &p)?;
    if !p.owner_session() {
        return Err(ApiError::forbidden(
            "a backup holds the server's secret and every password hash: only the owner, signed in, downloads it",
        ));
    }
    if !(name.starts_with("state-") && name.ends_with(".db")) || name.contains(['/', '\\']) {
        return Err(ApiError::not_found());
    }
    let path = backups_dir(&app).join(&name);
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    let len = file.metadata().await?.len();
    let mut r = Response::new(Body::from_stream(tokio_util::io::ReaderStream::new(file)));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.sqlite3"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r)
}

/// The nightly backup (and one at start when there is none from today).
pub fn nightly(app: &App) {
    let today = chrono::Utc::now().format("state-%Y-%m-%d").to_string();
    let have = list_backups(app)
        .unwrap_or_default()
        .iter()
        .any(|b| b["name"].as_str().is_some_and(|n| n.starts_with(&today)));
    if !have {
        match crate::state::backup(&app.config.data, KEEP_BACKUPS) {
            Ok(p) => tracing::info!("state.db backed up to {}", p.display()),
            Err(e) => tracing::warn!("backing up state.db: {e:#}"),
        }
    }
}

//! Managing the server over HTTP (docs/proposal.md, 6.10): `/v1/admin/*`, for owners and admins (a session) or
//! keys with `admin` (`admin:read` for what only reads). `[admin] enabled = false` turns all of it off.
//!
//! People manage their own keys at `/v1/keys`: the same shape, limited to keys they own.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wirephoto_api::Scope;

use super::auth::Caller;
use super::error::{ApiError, ApiResult};
use crate::accounts;
use crate::app::App;
use crate::audit::{self, Event, RequestInfo};
use crate::auth::{KeyRow, Keys, NewKey, normalize_origin, scope_str};
use crate::principal::Principal;

fn enabled(app: &App) -> ApiResult<()> {
    if app.config.admin.enabled {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

pub(crate) fn reader(app: &App, p: &Principal) -> ApiResult<()> {
    enabled(app)?;
    if p.admin_read() {
        Ok(())
    } else {
        Err(ApiError::forbidden("only owners and admins may see this"))
    }
}

pub(crate) fn writer(app: &App, p: &Principal) -> ApiResult<()> {
    enabled(app)?;
    if p.admin_write() {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "only owners and admins may change this",
        ))
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> ApiResult<T> {
    Ok(tokio::task::spawn_blocking(f).await??)
}

/// `GET /v1/admin/status`: what `wirephoto status --json` prints, gathered in the server, at most every 2 s.
pub async fn status(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<Value>> {
    reader(&app, &p)?;
    if let Some((at, v)) = app.status_cache.lock().as_ref()
        && at.elapsed() < Duration::from_secs(2)
    {
        return Ok(Json(v.clone()));
    }
    let a = app.clone();
    let v = blocking(move || {
        let Some(raw) = a.db.meta_get("status")? else {
            return Ok(json!({"starting": true}));
        };
        let s: crate::indexer::Snapshot = serde_json::from_slice(&raw)?;
        let live = crate::status::gather(&a.config, &a.db, &a.state, &s, true);
        Ok(serde_json::from_str(&crate::status::json(&s, &live))?)
    })
    .await?;
    *app.status_cache.lock() = Some((Instant::now(), v.clone()));
    Ok(Json(v))
}

/// A key as the API shows it: never its secret.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyJson {
    id: String,
    name: String,
    scope: Scope,
    scopes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    libraries: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_name: Option<String>,
    created: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_used: Option<i64>,
    disabled: bool,
    album_folders: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    upload_to: Option<String>,
}

fn key_json(k: KeyRow, names: &std::collections::HashMap<String, String>) -> KeyJson {
    KeyJson {
        owner_name: k.owner.as_ref().and_then(|o| names.get(o).cloned()),
        id: k.id,
        name: k.name,
        scope: k.scope,
        scopes: k.scopes,
        libraries: k.libraries,
        origin: k.origin,
        owner: k.owner,
        created: k.created,
        expires: k.expires,
        last_used: k.last_used,
        disabled: k.disabled,
        album_folders: k.folders,
        upload_to: k.upload_to,
    }
}

fn user_names(app: &App) -> anyhow::Result<std::collections::HashMap<String, String>> {
    Ok(accounts::list(&app.state)?
        .into_iter()
        .map(|u| (u.id, u.display))
        .collect())
}

/// Whose keys a list shows: everyone's (admins at `/v1/admin/keys`), or the caller's (`/v1/keys`).
fn mine(p: &Principal, k: &KeyRow) -> bool {
    match (&p.user, &k.owner) {
        (Some(u), Some(o)) => &u.id == o,
        // Keys without an owner are the server owner's.
        (Some(u), None) => u.role == accounts::Role::Owner,
        (None, _) => false,
    }
}

pub async fn admin_keys(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<Value>> {
    reader(&app, &p)?;
    let a = app.clone();
    let keys = blocking(move || {
        let names = user_names(&a)?;
        Ok(Keys::list(&a.state)?
            .into_iter()
            .map(|k| key_json(k, &names))
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(json!({"items": keys})))
}

pub async fn my_keys(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<Value>> {
    if p.user.is_none() || p.key.is_some() {
        return Err(ApiError::forbidden(
            "keys are managed from a signed-in session",
        ));
    }
    let a = app.clone();
    let keys = blocking(move || {
        let names = user_names(&a)?;
        Ok(Keys::list(&a.state)?
            .into_iter()
            .filter(|k| mine(&p, k))
            .map(|k| key_json(k, &names))
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(json!({"items": keys})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CreateKey {
    name: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    libraries: Option<Vec<String>>,
    #[serde(default)]
    origin: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    expires: Option<i64>,
    #[serde(default)]
    album_folders: bool,
    /// Admins only: whose key it is (default: the caller).
    #[serde(default)]
    owner: Option<String>,
    /// An upload-only key: the one folder it writes into (it reads nothing).
    #[serde(default)]
    upload_to: Option<String>,
}

const GRANTS: &[&str] = &["annotate", "share", "upload", "admin:read", "admin"];

async fn create_key(
    app: Arc<App>,
    p: Principal,
    info: Option<RequestInfo>,
    req: CreateKey,
    as_admin: bool,
) -> ApiResult<Json<Value>> {
    let name = req.name.trim().to_string();
    if name.is_empty() || name.len() > 64 {
        return Err(ApiError::invalid(
            "a key needs a name of 1 to 64 characters",
        ));
    }
    for g in &req.scopes {
        if !GRANTS.contains(&g.as_str()) {
            return Err(ApiError::invalid(format!("no grant called {g:?}")));
        }
    }
    let wants_admin = req.scopes.iter().any(|g| g.starts_with("admin"));
    let me = p
        .user
        .clone()
        .ok_or_else(|| ApiError::forbidden("keys are made by people"))?;
    if wants_admin && !me.role.manages() {
        return Err(ApiError::forbidden(
            "only owners and admins may make admin keys",
        ));
    }
    let owner = match req.owner {
        Some(o) if as_admin => o,
        Some(_) => {
            return Err(ApiError::forbidden(
                "only admins make keys for someone else",
            ));
        }
        None => me.id.clone(),
    };
    let origin = match req.origin.as_deref().filter(|o| !o.trim().is_empty()) {
        Some(o) => Some(normalize_origin(o).ok_or_else(|| {
            ApiError::invalid(format!(
                "not an origin: {o:?} (like https://lith.example.com)"
            ))
        })?),
        None => None,
    };
    if let Some(libs) = &req.libraries {
        for l in libs {
            if !p.may_use(l) {
                return Err(ApiError::invalid(format!("no library {l:?} you may use")));
            }
        }
    }
    let mut scopes = req.scopes;
    let mut scope = req.scope.or(Some(Scope::Read));
    if let Some(folder) = &req.upload_to {
        // Upload-only: read scope with the upload grant; the caller must be able to write the folder.
        let (a, pp, f) = (app.clone(), p.clone(), folder.clone());
        blocking(move || {
            let row = a.db.read(|c| Ok(super::entries::load(c, &pp, &f)))?;
            Ok(row.map_err(anyhow::Error::from).and_then(|row| {
                if row.kind != wirephoto_api::Kind::Folder {
                    anyhow::bail!(ApiError::invalid("uploadTo is a folder"));
                }
                crate::write::writable(&a, &pp, &row).map_err(anyhow::Error::from)?;
                Ok(())
            }))
        })
        .await??;
        if !scopes.iter().any(|s| s == "upload") {
            scopes.push("upload".into());
        }
        scope = Some(Scope::Read);
    }
    let a = app.clone();
    let nk = NewKey {
        scope,
        libraries: req.libraries,
        origin,
        owner: Some(owner),
        scopes,
        expires: req.expires,
        folders: req.album_folders,
        upload_to: req.upload_to,
    };
    let nm = name.clone();
    let (k, token) = blocking(move || {
        if Keys::list(&a.state)?.iter().any(|k| k.name == nm) {
            return Ok(None);
        }
        Ok(Some(Keys::create_with(&a.state, &nm, nk)?))
    })
    .await?
    .ok_or_else(|| ApiError::conflict(format!("a key called {name:?} exists already")))?;
    audit::record(
        &app,
        Event::new(
            "key-create",
            format!(
                "created key {} ({}{})",
                k.name,
                scope_str(k.scope),
                if k.scopes.is_empty() {
                    String::new()
                } else {
                    format!(" + {}", k.scopes.join(", "))
                }
            ),
        )
        .by(info.as_ref(), None),
    );
    let names = user_names(&app).unwrap_or_default();
    Ok(Json(json!({"key": key_json(k, &names), "token": token})))
}

pub async fn admin_create_key(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Json(req): Json<CreateKey>,
) -> ApiResult<Json<Value>> {
    writer(&app, &p)?;
    create_key(app, p, info.map(|i| i.0), req, true).await
}

pub async fn my_create_key(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Json(req): Json<CreateKey>,
) -> ApiResult<Json<Value>> {
    if p.key.is_some() {
        return Err(ApiError::forbidden(
            "keys are made from a signed-in session",
        ));
    }
    create_key(app, p, info.map(|i| i.0), req, false).await
}

async fn revoke(
    app: Arc<App>,
    p: Principal,
    info: Option<RequestInfo>,
    id: String,
    any: bool,
) -> ApiResult<axum::http::StatusCode> {
    let a = app.clone();
    let pp = p.clone();
    let name = blocking(move || {
        let Some(k) = Keys::by_id(&a.state, &id)? else {
            return Ok(None);
        };
        if !any && !mine(&pp, &k) {
            return Ok(None);
        }
        Keys::revoke(&a.state, Some(&a.db), &k.id)?;
        Ok(Some(k.name))
    })
    .await?
    .ok_or_else(ApiError::not_found)?;
    *app.origins.write() = (Instant::now() - Duration::from_secs(3600), Vec::new());
    audit::record(
        &app,
        Event::new("key-revoke", format!("revoked key {name}")).by(info.as_ref(), None),
    );
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn admin_revoke_key(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    writer(&app, &p)?;
    revoke(app, p, info.map(|i| i.0), id, true).await
}

pub async fn my_revoke_key(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    if p.key.is_some() {
        return Err(ApiError::forbidden(
            "keys are managed from a signed-in session",
        ));
    }
    revoke(app, p, info.map(|i| i.0), id, false).await
}

#[derive(Deserialize)]
pub struct AuditQuery {
    /// Seconds back (default a day).
    since: Option<i64>,
    who: Option<String>,
    op: Option<String>,
    limit: Option<usize>,
}

pub async fn audit_trail(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    reader(&app, &p)?;
    let a = app.clone();
    let rows = blocking(move || {
        let since = crate::util::now_secs() - q.since.unwrap_or(86400);
        audit::list(
            &a.audit,
            since,
            q.who.as_deref(),
            q.op.as_deref(),
            q.limit.unwrap_or(500).min(5000),
        )
    })
    .await?;
    Ok(Json(json!({"items": rows})))
}

/// `GET /v1/admin/libraries`: every library, other people's private ones too, as metadata only (owner, size,
/// health): admins manage them, they do not browse them (docs/proposal.md, 7.2).
pub async fn admin_libraries(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
) -> ApiResult<Json<Value>> {
    reader(&app, &p)?;
    let a = app.clone();
    let names = blocking(move || user_names(&a)).await?;
    let metas = app.lib_meta.read().clone();
    let items: Vec<Value> = app
        .libraries()
        .iter()
        .map(|l| {
            let meta = metas
                .get(&l.api_id)
                .cloned()
                .unwrap_or_else(|| crate::principal::LibMeta::everyone(&l.api_id));
            let mut v =
                serde_json::to_value(super::library_json(&app, l, Some(&p), &metas, &names))
                    .unwrap_or_default();
            v["path"] = json!(l.cfg().path.display().to_string());
            v["browsable"] = json!(p.may_use(&l.api_id));
            v["everyoneAccess"] = json!(meta.everyone_access.as_str());
            v["people"] = json!(
                meta.people
                    .iter()
                    .map(|(u, a)| json!({
                        "id": u, "name": names.get(u), "access": a.as_str()
                    }))
                    .collect::<Vec<_>>()
            );
            v
        })
        .collect();
    Ok(Json(json!({"items": items})))
}

/// `GET /v1/admin/users`.
pub async fn admin_users(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<Value>> {
    reader(&app, &p)?;
    let a = app.clone();
    let users = blocking(move || accounts::list(&a.state)).await?;
    let items: Vec<Value> = users
        .iter()
        .map(|u| {
            json!({
                "id": u.id, "name": u.name, "display": u.display, "role": u.role.as_str(),
                "personal": u.personal, "quota": u.quota, "created": u.created,
                "disabled": u.disabled, "invited": !u.has_password,
            })
        })
        .collect();
    Ok(Json(json!({"items": items})))
}

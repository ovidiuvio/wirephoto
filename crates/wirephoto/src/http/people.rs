//! People, their libraries and storage over HTTP (docs/proposal.md, 6.10, 6.12 and 6.14).
//!
//! | | |
//! |---|---|
//! | `POST /v1/admin/users` | `{name, display?, role?, password?, quota?}`: a person; without a password, an invitation link |
//! | `PATCH, DELETE /v1/admin/users/{id}` | Change role, name, quota, disabled; remove (`?handTo=` for their library) |
//! | `POST /v1/admin/users/{id}/invite` | A new invitation link |
//! | `GET, POST /auth/invite/{token}` | Who an invitation is for; accept it with a password (signs in) |
//! | `PATCH /auth/me` | One's own name, accent, upload folder, password |
//! | `GET, PUT /v1/libraries/{id}/access` | Who sees a library: everyone, some people, or its owner only |
//! | `POST /v1/admin/libraries`, `PATCH, DELETE …/{id}` | Add a library, change it, detach it |
//! | `GET /v1/admin/folders?path=` | Folders the server can see, for the library picker |
//! | `GET /v1/admin/usage` | Every person's and library's usage against its quota |

use std::path::PathBuf;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

use super::account::user_info;
use super::auth::Caller;
use super::error::{ApiError, ApiResult};
use crate::accounts::{self, Role};
use crate::app::App;
use crate::audit::{self, Event, RequestInfo};
use crate::libraries::{self, NewLibrary};
use crate::people;
use crate::principal::{Access, Principal, Visibility};

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> ApiResult<T> {
    Ok(tokio::task::spawn_blocking(f).await??)
}

fn admin(app: &App, p: &Principal) -> ApiResult<()> {
    if !app.config.admin.enabled {
        return Err(ApiError::not_found());
    }
    if p.admin_write() {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "only owners and admins may change this",
        ))
    }
}

fn info(i: &Option<axum::Extension<RequestInfo>>) -> Option<&RequestInfo> {
    i.as_ref().map(|i| &i.0)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPerson {
    name: String,
    #[serde(default)]
    display: Option<String>,
    #[serde(default)]
    role: Option<Role>,
    #[serde(default)]
    password: Option<String>,
    /// Bytes; omitted: `[users] default_quota`.
    #[serde(default)]
    quota: Option<i64>,
}

pub async fn create_user(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Json(req): Json<NewPerson>,
) -> ApiResult<Json<Value>> {
    admin(&app, &p)?;
    let role = req.role.unwrap_or(Role::Member);
    if role == Role::Owner {
        return Err(ApiError::invalid("there is one owner"));
    }
    if role == Role::Admin && p.user.as_ref().is_none_or(|u| u.role != Role::Owner) {
        return Err(ApiError::forbidden("only the owner makes admins"));
    }
    if !accounts::valid_name(&req.name) {
        return Err(ApiError::invalid(
            "a name is 1 to 32 letters, digits, dots, dashes or underscores",
        ));
    }
    if let Some(pw) = &req.password
        && pw.chars().count() < accounts::MIN_PASSWORD
    {
        return Err(ApiError::invalid(format!(
            "a password is at least {} characters",
            accounts::MIN_PASSWORD
        )));
    }
    let a = app.clone();
    let name = req.name.clone();
    let (u, token) = blocking(move || {
        if accounts::by_name(&a.state, &req.name)?.is_some() {
            return Ok(None);
        }
        let display = req
            .display
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| req.name.clone());
        let u = accounts::create(
            &a.state,
            &req.name,
            display.trim(),
            role,
            req.password.as_deref(),
        )?;
        let quota = req.quota.or(a.live().users.default_quota.map(|q| q as i64));
        if quota.is_some() {
            a.state.write(|t| {
                t.execute(
                    "UPDATE users SET quota = ? WHERE id = ?",
                    params![quota, u.id],
                )?;
                Ok(())
            })?;
        }
        let token = match req.password {
            Some(_) => None,
            None => Some(people::invite(&a, &u.id)?),
        };
        Ok(Some((
            accounts::by_id(&a.state, &u.id)?.unwrap_or(u),
            token,
        )))
    })
    .await?
    .ok_or_else(|| ApiError::conflict(format!("someone is called {name:?} already")))?;
    audit::record(
        &app,
        Event::new("user-create", format!("{} ({})", u.name, u.role.as_str())).by(info(&i), None),
    );
    Ok(Json(json!({
        "user": user_info(&u),
        "invite": token.map(|t| format!("/invite/{t}")),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonChange {
    #[serde(default)]
    display: Option<String>,
    #[serde(default)]
    role: Option<Role>,
    /// Bytes; `null` removes the quota (send `"quota": null`).
    #[serde(default, deserialize_with = "some_null")]
    quota: Option<Option<i64>>,
    #[serde(default)]
    disabled: Option<bool>,
}

/// `"x": null` as `Some(None)`, absent as `None`.
fn some_null<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

pub async fn update_user(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
    Json(req): Json<PersonChange>,
) -> ApiResult<Json<Value>> {
    admin(&app, &p)?;
    let a = app.clone();
    let me = p.user.clone();
    let u = blocking(move || {
        let Some(u) = accounts::by_id(&a.state, &id)? else {
            return Ok(Err(ApiError::not_found()));
        };
        let i_am_owner = me.as_ref().is_some_and(|m| m.role == Role::Owner);
        if u.role == Role::Owner && !i_am_owner {
            return Ok(Err(ApiError::forbidden("only the owner changes the owner")));
        }
        if u.role == Role::Admin && !i_am_owner {
            return Ok(Err(ApiError::forbidden("only the owner changes admins")));
        }
        if let Some(r) = req.role {
            if r == Role::Owner || u.role == Role::Owner {
                return Ok(Err(ApiError::invalid("there is one owner")));
            }
            if !i_am_owner {
                return Ok(Err(ApiError::forbidden("only the owner changes roles")));
            }
        }
        a.state.write(|t| {
            if let Some(d) = req.display.as_deref().filter(|d| !d.trim().is_empty()) {
                t.execute(
                    "UPDATE users SET display = ? WHERE id = ?",
                    params![d.trim(), u.id],
                )?;
            }
            if let Some(r) = req.role {
                t.execute(
                    "UPDATE users SET role = ? WHERE id = ?",
                    params![r.as_str(), u.id],
                )?;
            }
            if let Some(q) = req.quota {
                t.execute("UPDATE users SET quota = ? WHERE id = ?", params![q, u.id])?;
            }
            if let Some(d) = req.disabled {
                t.execute(
                    "UPDATE users SET disabled = ?, epoch = epoch + ? WHERE id = ?",
                    params![d as i64, d as i64, u.id],
                )?;
                if d {
                    t.execute("DELETE FROM sessions WHERE user = ?", [&u.id])?;
                }
            }
            Ok(())
        })?;
        Ok(Ok(accounts::by_id(&a.state, &u.id)?.unwrap_or(u)))
    })
    .await??;
    audit::record(
        &app,
        Event::new("user-change", u.name.clone()).by(info(&i), None),
    );
    Ok(Json(
        json!({"user": user_info(&u), "quota": u.quota, "disabled": u.disabled}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveQuery {
    hand_to: Option<String>,
}

pub async fn remove_user(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
    Query(q): Query<RemoveQuery>,
) -> ApiResult<axum::http::StatusCode> {
    admin(&app, &p)?;
    let a = app.clone();
    let me = p.user.clone();
    let name = blocking(move || {
        let Some(u) = accounts::by_id(&a.state, &id)? else {
            return Ok(Err(ApiError::not_found()));
        };
        if u.role == Role::Owner {
            return Ok(Err(ApiError::forbidden("the owner cannot be removed")));
        }
        if u.role == Role::Admin && me.as_ref().is_none_or(|m| m.role != Role::Owner) {
            return Ok(Err(ApiError::forbidden("only the owner removes admins")));
        }
        if let Some(to) = &q.hand_to
            && accounts::by_id(&a.state, to)?.is_none()
        {
            return Ok(Err(ApiError::invalid("handTo is not a person here")));
        }
        people::remove(&a, &u, q.hand_to.as_deref())?;
        Ok(Ok(u.name))
    })
    .await??;
    audit::record(&app, Event::new("user-remove", name).by(info(&i), None));
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn reinvite(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    admin(&app, &p)?;
    let a = app.clone();
    let token = blocking(move || {
        if accounts::by_id(&a.state, &id)?.is_none() {
            return Ok(None);
        }
        Ok(Some(people::invite(&a, &id)?))
    })
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"invite": format!("/invite/{token}")})))
}

pub async fn invite_info(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
) -> ApiResult<Json<Value>> {
    let a = app.clone();
    let u = blocking(move || people::invited(&a, &token))
        .await?
        .ok_or_else(|| {
            ApiError::not_found().detail("this invitation is not valid, or has been used")
        })?;
    Ok(Json(json!({"name": u.name, "display": u.display})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accept {
    password: String,
}

pub async fn accept_invite(
    State(app): State<Arc<App>>,
    i: Option<axum::Extension<RequestInfo>>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(req): Json<Accept>,
) -> ApiResult<Response> {
    if req.password.chars().count() < accounts::MIN_PASSWORD {
        return Err(ApiError::invalid(format!(
            "a password is at least {} characters",
            accounts::MIN_PASSWORD
        )));
    }
    let a = app.clone();
    let addr = info(&i).and_then(|i| i.client).map(|c| c.to_string());
    let (u, session) = blocking(move || {
        let Some(u) = people::accept(&a, &token, &req.password)? else {
            return Ok(None);
        };
        let s = accounts::new_session(&a.state, &u.id, None, addr.as_deref())?;
        Ok(Some((u, s)))
    })
    .await?
    .ok_or_else(|| {
        ApiError::not_found().detail("this invitation is not valid, or has been used")
    })?;
    audit::record(
        &app,
        Event::new("invite-accepted", u.name.clone()).by(info(&i), None),
    );
    Ok(super::account::signed_in_response(
        &app,
        &headers,
        info(&i),
        &u,
        &session,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MeChange {
    #[serde(default)]
    display: Option<String>,
    #[serde(default)]
    accent: Option<String>,
    /// A folder's entry ID; `null` goes back to the personal library.
    #[serde(default, deserialize_with = "some_null")]
    upload_to: Option<Option<String>>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    current: Option<String>,
}

pub async fn update_me(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Json(req): Json<MeChange>,
) -> ApiResult<Json<Value>> {
    let u = p
        .user
        .clone()
        .filter(|_| p.key.is_none())
        .ok_or_else(|| ApiError::forbidden("an account is changed from a signed-in session"))?;
    if let Some(pw) = &req.password {
        if pw.chars().count() < accounts::MIN_PASSWORD {
            return Err(ApiError::invalid(format!(
                "a password is at least {} characters",
                accounts::MIN_PASSWORD
            )));
        }
        let a = app.clone();
        let (name, current) = (u.name.clone(), req.current.clone().unwrap_or_default());
        let ok =
            blocking(move || Ok(accounts::sign_in(&a.state, &name, &current)?.is_some())).await?;
        if !ok {
            return Err(ApiError::forbidden("the current password is not right"));
        }
    }
    if let Some(Some(f)) = &req.upload_to {
        let a = app.clone();
        let (pp, f) = (p.clone(), f.clone());
        blocking(move || {
            let row = a.db.read(|c| Ok(super::entries::load(c, &pp, &f)))?;
            Ok(row.and_then(|r| crate::write::writable(&a, &pp, &r).map(|_| ())))
        })
        .await??;
    }
    let a = app.clone();
    let user = blocking(move || {
        a.state.write(|t| {
            if let Some(d) = req.display.as_deref().filter(|d| !d.trim().is_empty()) {
                t.execute(
                    "UPDATE users SET display = ? WHERE id = ?",
                    params![d.trim(), u.id],
                )?;
            }
            if let Some(ac) = &req.accent {
                t.execute(
                    "UPDATE users SET accent = ? WHERE id = ?",
                    params![ac, u.id],
                )?;
            }
            if let Some(f) = &req.upload_to {
                t.execute(
                    "UPDATE users SET upload_to = ? WHERE id = ?",
                    params![f, u.id],
                )?;
            }
            Ok(())
        })?;
        if let Some(pw) = &req.password {
            accounts::set_password(&a.state, &u.id, pw)?;
        }
        accounts::by_id(&a.state, &u.id)
    })
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"user": user_info(&user)})))
}

fn access_json(app: &App, lib: &str) -> anyhow::Result<Value> {
    let meta = app
        .lib_meta
        .read()
        .get(lib)
        .cloned()
        .unwrap_or_else(|| crate::principal::LibMeta::everyone(lib));
    let names: std::collections::HashMap<String, String> = accounts::list(&app.state)?
        .into_iter()
        .map(|u| (u.id, u.display))
        .collect();
    let owner = meta.owner.clone().or_else(|| app.owner_id());
    Ok(json!({
        "library": lib,
        "owner": owner.as_ref().map(|o| json!({"id": o, "name": names.get(o)})),
        "visibility": meta.visibility.as_str(),
        "everyoneAccess": meta.everyone_access.as_str(),
        "personal": meta.personal,
        "quota": meta.quota,
        "people": meta.people.iter().map(|(u, a)| json!({"id": u, "name": names.get(u), "access": a.as_str()})).collect::<Vec<_>>(),
    }))
}

pub async fn get_access(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if app.library(&id).is_none() || !(p.may_use(&id) || p.admin_read()) {
        return Err(ApiError::not_found());
    }
    let a = app.clone();
    Ok(Json(blocking(move || access_json(&a, &id)).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AccessChange {
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    everyone_access: Option<String>,
    /// The whole list, replacing it: `[{id, access}]`.
    #[serde(default)]
    people: Option<Vec<PersonAccess>>,
    /// Admins only, for libraries that are not someone else's private one.
    #[serde(default)]
    owner: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonAccess {
    id: String,
    access: String,
}

pub async fn put_access(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
    Json(req): Json<AccessChange>,
) -> ApiResult<Json<Value>> {
    if app.library(&id).is_none() {
        return Err(ApiError::not_found());
    }
    if !people::may_manage(&app, &p, &id) {
        return Err(if p.may_use(&id) {
            ApiError::forbidden("only the library's owner, or an admin, says who sees it")
        } else {
            ApiError::not_found()
        });
    }
    if req.owner.is_some() && !p.admin_write() {
        return Err(ApiError::forbidden(
            "only admins hand a library to someone else",
        ));
    }
    let vis = req
        .visibility
        .as_deref()
        .map(|v| match v {
            "everyone" | "people" | "private" => Ok(Visibility::parse(v)),
            _ => Err(ApiError::invalid(
                "visibility is everyone, people or private",
            )),
        })
        .transpose()?;
    let ea = req
        .everyone_access
        .as_deref()
        .map(|v| match v {
            "read" | "write" => Ok(Access::parse(v)),
            _ => Err(ApiError::invalid("everyoneAccess is read or write")),
        })
        .transpose()?;
    let a = app.clone();
    let lib = id.clone();
    let v = blocking(move || {
        a.state.write(|t| {
            if let Some(v) = vis {
                t.execute(
                    "UPDATE libraries SET visibility = ? WHERE id = ?",
                    params![v.as_str(), lib],
                )?;
            }
            if let Some(e) = ea {
                t.execute(
                    "UPDATE libraries SET everyone_access = ? WHERE id = ?",
                    params![e.as_str(), lib],
                )?;
            }
            if let Some(o) = &req.owner {
                t.execute(
                    "UPDATE libraries SET owner = ? WHERE id = ?",
                    params![o, lib],
                )?;
            }
            if let Some(people) = &req.people {
                t.execute("DELETE FROM library_access WHERE library = ?", [&lib])?;
                for pa in people {
                    t.execute(
                        "INSERT INTO library_access (library, user, access) VALUES (?, ?, ?)",
                        params![lib, pa.id, Access::parse(&pa.access).as_str()],
                    )?;
                }
            }
            Ok(())
        })?;
        a.reload_lib_meta()?;
        access_json(&a, &lib)
    })
    .await?;
    audit::record(
        &app,
        Event::new("library-access", format!("{id}: {}", v["visibility"])).by(info(&i), None),
    );
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AddLibrary {
    id: String,
    name: String,
    path: PathBuf,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    trash_days: Option<u32>,
    #[serde(default)]
    watch: Option<crate::config::WatchMode>,
    #[serde(default)]
    poll_seconds: Option<u64>,
    #[serde(default)]
    visibility: Option<String>,
    /// A person to make it theirs (their private library, for example); omitted: the server's owner.
    #[serde(default)]
    owner: Option<String>,
}

pub async fn add_library(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Json(req): Json<AddLibrary>,
) -> ApiResult<Json<Value>> {
    admin(&app, &p)?;
    let a = app.clone();
    let pp = p.clone();
    let lib = blocking(move || {
        Ok(libraries::add(
            &a,
            NewLibrary {
                id: req.id,
                name: req.name,
                path: req.path,
                read_only: req.read_only,
                trash_days: req.trash_days.unwrap_or(30),
                watch: req.watch.unwrap_or_default(),
                poll_seconds: req.poll_seconds.unwrap_or(60),
                owner: req.owner,
                visibility: Visibility::parse(req.visibility.as_deref().unwrap_or("everyone")),
                personal: false,
            },
        ))
    })
    .await??;
    audit::record(
        &app,
        Event::new(
            "library-add",
            format!("{} at {}", lib.api_id, lib.cfg().path.display()),
        )
        .by(info(&i), None),
    );
    let _ = pp;
    let names = std::collections::HashMap::new();
    let metas = app.lib_meta.read().clone();
    Ok(Json(
        serde_json::to_value(super::library_json(&app, &lib, None, &metas, &names))
            .unwrap_or_default(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LibraryChange {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    trash_days: Option<u32>,
    #[serde(default)]
    read_only: Option<bool>,
    /// Bytes; `null` removes it.
    #[serde(default, deserialize_with = "some_null")]
    quota: Option<Option<i64>>,
}

pub async fn update_library(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
    Json(req): Json<LibraryChange>,
) -> ApiResult<Json<Value>> {
    admin(&app, &p)?;
    let lib = app.library(&id).ok_or_else(ApiError::not_found)?;
    let a = app.clone();
    let l = lib.clone();
    blocking(move || {
        if let Some(q) = req.quota {
            a.state.write(|t| {
                t.execute(
                    "UPDATE libraries SET quota = ? WHERE id = ?",
                    params![q, l.api_id],
                )?;
                Ok(())
            })?;
            a.reload_lib_meta()?;
        }
        if req.name.is_some() || req.trash_days.is_some() || req.read_only.is_some() {
            return Ok(
                libraries::update(&a, &l, req.name, req.trash_days, req.read_only).map(|_| ()),
            );
        }
        Ok(Ok(()))
    })
    .await??;
    audit::record(
        &app,
        Event::new("library-change", id.clone()).by(info(&i), None),
    );
    let names = std::collections::HashMap::new();
    let metas = app.lib_meta.read().clone();
    Ok(Json(
        serde_json::to_value(super::library_json(&app, &lib, None, &metas, &names))
            .unwrap_or_default(),
    ))
}

pub async fn detach_library(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    i: Option<axum::Extension<RequestInfo>>,
    Path(id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    admin(&app, &p)?;
    let lib = app.library(&id).ok_or_else(ApiError::not_found)?;
    let a = app.clone();
    blocking(move || libraries::detach(&a, &lib)).await?;
    audit::record(&app, Event::new("library-detach", id).by(info(&i), None));
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct FoldersQuery {
    path: Option<String>,
}

/// Folders the server can see, for the library picker: the mount points first (`/proc/self/mountinfo` on
/// Linux; `/` elsewhere), then the folders below one. Names only, never files.
pub async fn folders(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<FoldersQuery>,
) -> ApiResult<Json<Value>> {
    admin(&app, &p)?;
    let v = blocking(move || {
        let Some(path) = q.path.filter(|p| !p.is_empty()) else {
            return Ok(json!({"mounts": mounts()}));
        };
        let dir = PathBuf::from(&path);
        let mut items = vec![];
        for e in std::fs::read_dir(&dir)?.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if !ft.is_dir() || name.starts_with('.') || name.starts_with('@') || name.starts_with('#') {
                continue;
            }
            items.push(json!({"name": name, "path": e.path().display().to_string()}));
        }
        items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        let (free, total) = crate::resources::disk(&dir).unwrap_or((0, 0));
        let read_only = std::fs::metadata(&dir).map(|m| m.permissions().readonly()).unwrap_or(false);
        Ok(json!({"path": path, "folders": items, "free": free, "total": total, "readOnly": read_only}))
    })
    .await?;
    Ok(Json(v))
}

/// Mount points worth offering: bind mounts and volumes, not the system's own.
fn mounts() -> Vec<Value> {
    let skip = [
        "/proc", "/sys", "/dev", "/etc", "/run", "/tmp", "/usr", "/var", "/boot",
    ];
    let mut out = vec![];
    if let Ok(info) = std::fs::read_to_string("/proc/self/mountinfo") {
        for line in info.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            let (Some(point), Some(opts)) = (f.get(4), f.get(5)) else {
                continue;
            };
            if *point == "/"
                || skip
                    .iter()
                    .any(|s| point == s || point.starts_with(&format!("{s}/")))
            {
                continue;
            }
            let fs = f
                .iter()
                .position(|x| *x == "-")
                .and_then(|i| f.get(i + 1))
                .copied()
                .unwrap_or("");
            let (free, total) =
                crate::resources::disk(std::path::Path::new(point)).unwrap_or((0, 0));
            out.push(json!({
                "path": point, "filesystem": fs, "readOnly": opts.split(',').any(|o| o == "ro"),
                "free": free, "total": total,
            }));
        }
    }
    if out.is_empty() {
        out.push(json!({"path": "/", "filesystem": "", "readOnly": false}));
    }
    out
}

pub async fn usage(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<Value>> {
    if !p.admin_read() {
        return Err(ApiError::forbidden("only owners and admins may see this"));
    }
    let a = app.clone();
    let v = blocking(move || {
        let libs: Vec<Value> = a
            .libraries()
            .iter()
            .map(|l| json!({"id": l.api_id, "name": l.cfg().name, "usage": crate::quota::usage_json(&a, &l.api_id)}))
            .collect();
        let people: Vec<Value> = accounts::list(&a.state)?
            .iter()
            .map(|u| {
                let used = crate::quota::person_usage(&a, &u.id, u.role == Role::Owner).unwrap_or(0);
                json!({"id": u.id, "name": u.display, "bytes": used, "quota": u.quota})
            })
            .collect();
        Ok(json!({"libraries": libs, "people": people}))
    })
    .await?;
    Ok(Json(v))
}

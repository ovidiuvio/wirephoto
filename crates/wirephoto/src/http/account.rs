//! Signing in (docs/proposal.md, 6.10 and 7.3): `/auth/*`, for the web UI. Apps use keys, not these.
//!
//! | | |
//! |---|---|
//! | `GET /auth/state` | Whether the server still needs its owner (the setup page), and who is signed in |
//! | `POST /auth/setup` | `{code, name, display?, password}`: the owner, with the code from the log; signs in |
//! | `POST /auth/login` | `{name, password}`: signs in |
//! | `POST /auth/logout` | Signs out of this session |
//! | `GET /auth/me` | The signed-in person |
//!
//! The session is the `wp_session` cookie: `HttpOnly`, `SameSite=Lax`, and `Secure` whenever the request came
//! over HTTPS (directly, or as a trusted proxy says), so that sign-in also works on a plain-HTTP LAN.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use wirephoto_api::UserInfo;

use super::auth::{Caller, MaybeCaller, cookie};
use super::error::{ApiError, ApiResult};
use crate::accounts::{self, Role, SESSION_COOKIE, UserRow};
use crate::app::App;
use crate::audit::{self, Event, RequestInfo};

pub fn user_info(u: &UserRow) -> UserInfo {
    UserInfo {
        id: u.id.clone(),
        name: u.name.clone(),
        display: u.display.clone(),
        role: u.role.as_str().into(),
        accent: u.accent.clone(),
        personal: u.personal.clone(),
    }
}

/// Whether the request reached the server over HTTPS: its own TLS, or a trusted proxy that says so.
pub fn https(app: &App, headers: &HeaderMap, info: Option<&RequestInfo>) -> bool {
    app.config.tls.is_some()
        || (info.is_some_and(|i| i.via_proxy)
            && headers
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|p| p.eq_ignore_ascii_case("https")))
}

fn session_cookie(token: &str, secure: bool, max_age: i64) -> HeaderValue {
    let mut c =
        format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}");
    if secure {
        c.push_str("; Secure");
    }
    HeaderValue::from_str(&c).expect("a valid cookie")
}

pub fn signed_in_response(
    app: &App,
    headers: &HeaderMap,
    info: Option<&RequestInfo>,
    user: &UserRow,
    token: &str,
) -> Response {
    let secure = https(app, headers, info);
    let mut r = Json(json!({
        "user": user_info(user),
        // Over plain HTTP the session travels unencrypted: the UI says so (docs/proposal.md, 7.3).
        "secure": secure,
    }))
    .into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(token, secure, accounts::SESSION_DAYS * 86400),
    );
    r
}

fn agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(200).collect())
}

pub async fn state(
    State(app): State<Arc<App>>,
    MaybeCaller(p): MaybeCaller,
) -> ApiResult<Json<serde_json::Value>> {
    let a = app.clone();
    let owner = tokio::task::spawn_blocking(move || accounts::owner(&a.state)).await??;
    Ok(Json(json!({
        "name": "wirephoto",
        "version": crate::version(),
        "ui": app.config.ui.enabled,
        "setup": app.config.ui.enabled && owner.is_none(),
        "user": p.as_ref().and_then(|p| p.user.as_ref()).map(user_info),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    code: String,
    name: String,
    #[serde(default)]
    display: Option<String>,
    password: String,
}

fn check_new(name: &str, password: &str) -> ApiResult<()> {
    if !accounts::valid_name(name) {
        return Err(ApiError::invalid(
            "a name is 1 to 32 letters, digits, dots, dashes or underscores",
        ));
    }
    if password.chars().count() < accounts::MIN_PASSWORD {
        return Err(ApiError::invalid(format!(
            "a password is at least {} characters",
            accounts::MIN_PASSWORD
        )));
    }
    Ok(())
}

pub async fn setup(
    State(app): State<Arc<App>>,
    info: Option<axum::Extension<RequestInfo>>,
    headers: HeaderMap,
    Json(req): Json<Setup>,
) -> ApiResult<Response> {
    if !app.config.ui.enabled {
        return Err(ApiError::not_found());
    }
    check_new(&req.name, &req.password)?;
    let ip = info.as_ref().and_then(|i| i.0.client);
    if let Some(w) = app.throttle.wait(ip) {
        return Err(ApiError::too_many(w));
    }
    let a = app.clone();
    let ag = agent(&headers);
    let address = ip.map(|i| i.to_string());
    let done = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<(UserRow, String)>> {
        if accounts::owner(&a.state)?.is_some() || !accounts::setup_code_ok(&a.state, &req.code)? {
            return Ok(None);
        }
        let display = req
            .display
            .clone()
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| req.name.clone());
        let u = accounts::create(
            &a.state,
            &req.name,
            display.trim(),
            Role::Owner,
            Some(&req.password),
        )?;
        a.state.meta_delete("setup_code")?;
        let token = accounts::new_session(&a.state, &u.id, ag.as_deref(), address.as_deref())?;
        Ok(Some((u, token)))
    })
    .await??;
    let Some((user, token)) = done else {
        app.throttle.failed(ip);
        return Err(ApiError::forbidden(
            "that setup code is not the one in the server's log, or the server is set up already",
        ));
    };
    app.throttle.succeeded(ip);
    let i = info.as_ref().map(|i| &i.0);
    let _ = i.map(|i| i.user.set(user.name.clone()));
    audit::record(
        &app,
        Event::new("setup", format!("{} is the owner", user.name)).by(i, None),
    );
    Ok(signed_in_response(&app, &headers, i, &user, &token))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    name: String,
    password: String,
}

pub async fn login(
    State(app): State<Arc<App>>,
    info: Option<axum::Extension<RequestInfo>>,
    headers: HeaderMap,
    Json(req): Json<Login>,
) -> ApiResult<Response> {
    if !app.config.ui.enabled {
        return Err(ApiError::not_found());
    }
    let ip = info.as_ref().and_then(|i| i.0.client);
    if let Some(w) = app.throttle.wait(ip) {
        return Err(ApiError::too_many(w));
    }
    let a = app.clone();
    let ag = agent(&headers);
    let address = ip.map(|i| i.to_string());
    let name = req.name.clone();
    let done = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<(UserRow, String)>> {
        let Some(u) = accounts::sign_in(&a.state, &req.name, &req.password)? else {
            return Ok(None);
        };
        let token = accounts::new_session(&a.state, &u.id, ag.as_deref(), address.as_deref())?;
        Ok(Some((u, token)))
    })
    .await??;
    let i = info.as_ref().map(|i| &i.0);
    let Some((user, token)) = done else {
        app.throttle.failed(ip);
        audit::record(
            &app,
            Event::new("sign-in-failed", format!("as {name}"))
                .by(i, None)
                .status(401),
        );
        return Err(ApiError::unauthenticated().detail("that name and password do not match"));
    };
    app.throttle.succeeded(ip);
    let _ = i.map(|i| i.user.set(user.name.clone()));
    audit::record(&app, Event::new("sign-in", user.name.clone()).by(i, None));
    Ok(signed_in_response(&app, &headers, i, &user, &token))
}

pub async fn logout(
    State(app): State<Arc<App>>,
    info: Option<axum::Extension<RequestInfo>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if let Some(t) = cookie(&headers, SESSION_COOKIE).map(String::from) {
        let a = app.clone();
        tokio::task::spawn_blocking(move || accounts::end_session(&a.state, &t)).await??;
    }
    let secure = https(&app, &headers, info.as_ref().map(|i| &i.0));
    let mut r = axum::http::StatusCode::NO_CONTENT.into_response();
    r.headers_mut()
        .insert(header::SET_COOKIE, session_cookie("", secure, 0));
    Ok(r)
}

pub async fn me(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
) -> ApiResult<Json<serde_json::Value>> {
    let u = p.user.clone().ok_or_else(ApiError::not_found)?;
    let a = app.clone();
    let uu = u.clone();
    let used = tokio::task::spawn_blocking(move || {
        crate::quota::person_usage(&a, &uu.id, uu.role == Role::Owner)
    })
    .await??;
    Ok(Json(json!({
        "user": user_info(&u),
        "libraries": p.readable(),
        "usage": {"bytes": used, "quota": u.quota},
        "uploadTo": u.upload_to,
    })))
}

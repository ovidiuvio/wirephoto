//! Running the server from the UI (docs/proposal.md, 6.10 and 8): settings, restart, pausing background work,
//! the HTTPS certificate.
//!
//! | | |
//! |---|---|
//! | `GET, PATCH /v1/admin/settings` | Every setting with its value, source and when it applies; change some |
//! | `GET /v1/admin/settings/export` | The effective configuration as a `wirephoto.toml` |
//! | `POST /v1/admin/restart` | Stops cleanly; the container's restart policy starts it again |
//! | `POST /v1/admin/pause`, `/resume` | Background work (reading, previews, hashing) |
//! | `GET, PUT /v1/admin/tls` | The certificate's subject and validity; a new one, reloaded in place |

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value as J, json};

use super::admin::{reader, writer};
use super::auth::Caller;
use super::error::{ApiError, ApiResult};
use crate::app::App;
use crate::audit::{self, Event, RequestInfo};

async fn run<T: Send + 'static>(f: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await?
}

pub async fn settings(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    reader(&app, &p)?;
    run(move || Ok(Json(crate::settings::list(&app)?))).await
}

pub async fn update_settings(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Json(m): Json<Map<String, J>>,
) -> ApiResult<Json<J>> {
    writer(&app, &p)?;
    run(move || {
        let v = crate::settings::update(&app, &p.name, &m)?;
        let keys: Vec<&String> = m.keys().collect();
        audit::record(
            &app,
            Event::new(
                "settings",
                format!(
                    "changed {}",
                    keys.iter()
                        .map(|k| k.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
            .by(info.as_ref().map(|i| &i.0), Some(&p.name)),
        );
        Ok(Json(v))
    })
    .await
}

pub async fn export_settings(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
) -> ApiResult<Response> {
    reader(&app, &p)?;
    let text = run(move || crate::settings::export(&app)).await?;
    let mut r = text.into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/toml; charset=utf-8"),
    );
    r.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"wirephoto.toml\""),
    );
    Ok(r)
}

/// `POST /v1/admin/restart`: answers, then stops taking requests, lets those in flight finish, and exits; Docker's
/// `restart: unless-stopped` starts it again (the UI shows "Restarting…" and reconnects).
pub async fn restart(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
) -> ApiResult<StatusCode> {
    writer(&app, &p)?;
    if !app.config.admin.restart {
        return Err(ApiError::conflict(
            "this server is not run under a restart policy ([admin] restart = false): restart it by hand",
        ));
    }
    let a = app.clone();
    let name = p.name.clone();
    tokio::task::spawn_blocking(move || {
        audit::record(
            &a,
            Event::new("restart", "restart asked for").by(info.as_ref().map(|i| &i.0), Some(&name)),
        )
    })
    .await?;
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        app.restart.notify_one();
    });
    Ok(StatusCode::ACCEPTED)
}

async fn set_paused(
    app: Arc<App>,
    p: crate::principal::Principal,
    paused: bool,
) -> ApiResult<Json<J>> {
    writer(&app, &p)?;
    run(move || {
        crate::indexer::set_paused(&app.db, paused)?;
        app.work.notify_waiters();
        Ok(Json(json!({"paused": paused})))
    })
    .await
}

pub async fn pause(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    set_paused(app, p, true).await
}

pub async fn resume(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    set_paused(app, p, false).await
}

/// `GET /v1/admin/tls`.
pub async fn tls(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    reader(&app, &p)?;
    let Some(t) = app.config.tls.clone() else {
        return Ok(Json(json!({"enabled": false})));
    };
    let pem = tokio::fs::read(&t.cert).await.unwrap_or_default();
    let info = crate::tlsinfo::describe(&pem);
    Ok(Json(json!({
        "enabled": true,
        "cert": t.cert,
        "subject": info.as_ref().map(|i| &i.subject),
        "issuer": info.as_ref().map(|i| &i.issuer),
        "notBefore": info.as_ref().map(|i| &i.not_before),
        "notAfter": info.as_ref().map(|i| &i.not_after),
        "reloadable": app.tls.get().is_some(),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCert {
    /// PEM: the certificate chain.
    cert: String,
    /// PEM: its private key.
    key: String,
}

/// `PUT /v1/admin/tls`: a new certificate and key, checked, written over the configured files (the old ones kept
/// as `.bak`), and reloaded in place: no restart, no dropped connections.
pub async fn put_tls(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<RequestInfo>>,
    Json(n): Json<NewCert>,
) -> ApiResult<Json<J>> {
    writer(&app, &p)?;
    let Some(t) = app.config.tls.clone() else {
        return Err(ApiError::conflict(
            "HTTPS is off: turn it on with [tls] in wirephoto.toml (a wrong answer would lock the browser out)",
        ));
    };
    let Some(rustls) = app.tls.get() else {
        return Err(ApiError::conflict(
            "the certificate cannot be reloaded in this process",
        ));
    };
    let described = crate::tlsinfo::describe(n.cert.as_bytes())
        .ok_or_else(|| ApiError::invalid("cert is not a PEM certificate"))?;
    // rustls checks the pair before anything is written.
    axum_server::tls_rustls::RustlsConfig::from_pem(
        n.cert.clone().into_bytes(),
        n.key.clone().into_bytes(),
    )
    .await
    .map_err(|e| ApiError::invalid(format!("the certificate and key do not work together: {e}")))?;
    for (path, body) in [(&t.cert, &n.cert), (&t.key, &n.key)] {
        let _ = tokio::fs::copy(path, path.with_extension("bak")).await;
        tokio::fs::write(path, body)
            .await
            .map_err(|e| ApiError::forbidden(format!("cannot write {}: {e}", path.display())))?;
    }
    rustls
        .reload_from_pem(n.cert.into_bytes(), n.key.into_bytes())
        .await
        .map_err(|e| ApiError::invalid(format!("reloading: {e}")))?;
    let a = app.clone();
    let name = p.name.clone();
    let subject = described.subject.clone();
    tokio::task::spawn_blocking(move || {
        audit::record(
            &a,
            Event::new("tls", format!("new certificate for {subject}"))
                .by(info.as_ref().map(|i| &i.0), Some(&name)),
        )
    })
    .await?;
    Ok(Json(
        json!({"subject": described.subject, "notAfter": described.not_after}),
    ))
}

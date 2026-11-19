//! Who is calling: an API key (`Authorization: Bearer`), a signed-in person (the `wp_session` cookie, from the
//! web UI on this server's own origin), or the `sig` of a URL the server handed out (bytes and previews only).
//! Each becomes a [`Principal`] (docs/proposal.md, 7.1).
//!
//! - A key tied to an origin is refused from any other browser origin, as before.
//! - A session is honoured only on this server's own origin: a request with the cookie that changes anything
//!   must carry `X-Wirephoto` (which a cross-site form cannot send) and an `Origin` that is this server's
//!   (`Host`) or one in `[http] origins`.
//! - `/v1/batch` hands its sub-requests the principal it resolved, so a batch works with a session too and no
//!   header inside a batch can stand in for credentials.

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::{HeaderMap, Method, header, request::Parts};

use super::error::ApiError;
use crate::accounts::{self, SESSION_COOKIE};
use crate::app::App;
use crate::auth::{KeyRow, Keys, Signer, normalize_origin};
use crate::principal::Principal;

/// A caller with a valid key or session.
pub struct Caller(pub Principal);

impl Caller {
    pub fn require_write(&self) -> Result<(), ApiError> {
        if self.0.is_write() {
            Ok(())
        } else {
            Err(ApiError::forbidden("this key is read-only"))
        }
    }

    pub fn require_library(&self, library: &str) -> Result<(), ApiError> {
        if self.0.may_use(library) {
            Ok(())
        } else {
            Err(ApiError::not_found())
        }
    }
}

/// The principal `/v1/batch` resolved, handed to its sub-requests.
#[derive(Clone)]
pub struct Resolved(pub Arc<Principal>);

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = v.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == name).then_some(v)
        })
}

fn check_origin(headers: &HeaderMap, key: &KeyRow) -> Result<(), ApiError> {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return Ok(());
    };
    match (&key.origin, normalize_origin(origin)) {
        (Some(allowed), Some(o)) if *allowed == o => Ok(()),
        (None, _) => Err(ApiError::forbidden("this key is for scripts, not browsers")),
        _ => Err(ApiError::forbidden("this key belongs to another origin")),
    }
}

/// The host a request was sent to: its `Host` header (HTTP/1.1), or its `:authority` (HTTP/2, which every
/// browser speaks over HTTPS and which has no `Host` header).
pub fn request_host(headers: &axum::http::HeaderMap, uri: &axum::http::Uri) -> String {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| uri.authority().map(|a| a.as_str().to_string()))
        .unwrap_or_default()
}

/// A session request from this server's own pages: `Origin` (when sent) is this server or one of
/// `[http] origins`, and anything that changes state carries `X-Wirephoto`.
fn check_session_request(app: &App, parts: &Parts) -> Result<(), ApiError> {
    let host = request_host(&parts.headers, &parts.uri);
    let host = host.as_str();
    if let Some(origin) = parts
        .headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        let o = normalize_origin(origin).unwrap_or_default();
        let same = o
            .split_once("://")
            .is_some_and(|(_, h)| h.eq_ignore_ascii_case(host));
        let listed = app
            .live()
            .http
            .origins
            .iter()
            .filter_map(|x| normalize_origin(x))
            .any(|x| x == o);
        if !same && !listed {
            return Err(ApiError::forbidden(
                "a session is only accepted from this server's own pages",
            ));
        }
    }
    let safe = matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && !parts.headers.contains_key("x-wirephoto") {
        return Err(ApiError::forbidden(
            "requests that change something need the X-Wirephoto header",
        ));
    }
    Ok(())
}

/// Tells the access log and the audit trail who this is.
fn note(parts: &Parts, p: &Principal) {
    if let Some(info) = parts.extensions.get::<crate::audit::RequestInfo>() {
        if let Some(k) = &p.key {
            let _ = info.key.set(k.name.clone());
        }
        if let Some(u) = &p.user {
            let _ = info.user.set(u.name.clone());
        }
    }
}

fn client(parts: &Parts) -> Option<String> {
    parts
        .extensions
        .get::<crate::audit::RequestInfo>()
        .and_then(|i| i.client)
        .map(|c| c.to_string())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    Ok(tokio::task::spawn_blocking(f).await??)
}

/// The principal for a key: live, its owner enabled.
async fn key_principal(
    app: &Arc<App>,
    key: KeyRow,
    client: Option<String>,
) -> Result<Principal, ApiError> {
    if !key.live() {
        return Err(ApiError::unauthenticated());
    }
    let a = app.clone();
    blocking(move || {
        Keys::touch(&a.state, &key, client.as_deref());
        let user = match &key.owner {
            Some(id) => match accounts::by_id(&a.state, id)? {
                Some(u) if !u.disabled => Some(u),
                // The key's owner was removed or disabled: the key goes with them.
                _ => return Ok(None),
            },
            None => None,
        };
        Ok(Some(a.principal(Some(key), user)?))
    })
    .await?
    .ok_or_else(ApiError::unauthenticated)
}

async fn by_token(
    app: &Arc<App>,
    token: String,
    client: Option<String>,
) -> Result<Principal, ApiError> {
    let a = app.clone();
    let key = blocking(move || Keys::by_token(&a.state, &token))
        .await?
        .ok_or_else(ApiError::unauthenticated)?;
    key_principal(app, key, client).await
}

/// The principal for a session cookie, if it is valid.
async fn by_session(app: &Arc<App>, token: String) -> Result<Option<Principal>, ApiError> {
    if !app.config.ui.enabled {
        return Ok(None);
    }
    let a = app.clone();
    blocking(move || {
        let Some(s) = accounts::session(&a.state, &token)? else {
            return Ok(None);
        };
        match accounts::by_id(&a.state, &s.user)? {
            Some(u) if !u.disabled => Ok(Some(a.principal(None, Some(u))?)),
            _ => Ok(None),
        }
    })
    .await
}

/// A key or a session from the request's headers; `None` when it carries neither.
async fn from_headers(app: &Arc<App>, parts: &Parts) -> Result<Option<Principal>, ApiError> {
    if let Some(Resolved(p)) = parts.extensions.get::<Resolved>() {
        return Ok(Some((**p).clone()));
    }
    if let Some(t) = bearer(&parts.headers) {
        let p = by_token(app, t.to_string(), client(parts)).await?;
        if let Some(k) = &p.key {
            check_origin(&parts.headers, k)?;
        }
        note(parts, &p);
        return Ok(Some(p));
    }
    if let Some(t) = cookie(&parts.headers, SESSION_COOKIE)
        && let Some(p) = by_session(app, t.to_string()).await?
    {
        check_session_request(app, parts)?;
        note(parts, &p);
        return Ok(Some(p));
    }
    Ok(None)
}

impl FromRequestParts<Arc<App>> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        from_headers(app, parts)
            .await?
            .map(Caller)
            .ok_or_else(ApiError::unauthenticated)
    }
}

/// An optional caller, for `GET /v1`.
pub struct MaybeCaller(pub Option<Principal>);

impl FromRequestParts<Arc<App>> for MaybeCaller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        Ok(MaybeCaller(from_headers(app, parts).await?))
    }
}

/// A caller of a byte endpoint (`/v1/entries/{id}/content`, `/preview/...`): a key header, a session, or a `sig`
/// valid for that entry.
pub struct ByteCaller(pub Principal);

impl FromRequestParts<Arc<App>> for ByteCaller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        let sig = parts
            .uri
            .query()
            .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("sig=")))
            .map(|s| {
                percent_encoding::percent_decode_str(s)
                    .decode_utf8_lossy()
                    .to_string()
            });
        // A signed URL is what an <img> sends; headers win when there are any.
        if (sig.is_none() || bearer(&parts.headers).is_some())
            && let Some(p) = from_headers(app, parts).await?
        {
            return Ok(ByteCaller(p));
        }
        let sig = sig.ok_or_else(ApiError::unauthenticated)?;
        let entry = parts
            .uri
            .path()
            .strip_prefix("/v1/entries/")
            .and_then(|r| r.split('/').next())
            .unwrap_or("")
            .to_string();
        let p = match app
            .keys
            .verify(&sig, &entry)
            .ok_or_else(ApiError::unauthenticated)?
        {
            Signer::Key(key_id) => {
                let a = app.clone();
                let key = blocking(move || Keys::by_id(&a.state, &key_id))
                    .await?
                    .ok_or_else(ApiError::unauthenticated)?;
                if parts.headers.contains_key(header::ORIGIN) {
                    check_origin(&parts.headers, &key)?;
                }
                key_principal(app, key, client(parts)).await?
            }
            Signer::User { user_id, mac } => {
                let a = app.clone();
                let (keys_ok, p) = blocking(move || {
                    let Some(u) = accounts::by_id(&a.state, &user_id)? else {
                        return Ok((false, None));
                    };
                    if u.disabled || !a.keys.verify_user(&u.id, u.epoch, &entry, &mac) {
                        return Ok((false, None));
                    }
                    Ok((true, Some(a.principal(None, Some(u))?)))
                })
                .await?;
                match (keys_ok, p) {
                    (true, Some(p)) => p,
                    _ => return Err(ApiError::unauthenticated()),
                }
            }
        };
        note(parts, &p);
        Ok(ByteCaller(p))
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;

    #[test]
    fn the_host_comes_from_the_authority_under_http2() {
        // HTTP/2 (every browser over HTTPS) has no Host header: the session check must still know the host.
        let uri: axum::http::Uri = "https://photos.local:8443/v1/keys".parse().unwrap();
        assert_eq!(
            request_host(&axum::http::HeaderMap::new(), &uri),
            "photos.local:8443"
        );
        let mut h = axum::http::HeaderMap::new();
        h.insert(header::HOST, "nas:8443".parse().unwrap());
        let path: axum::http::Uri = "/v1/keys".parse().unwrap();
        assert_eq!(request_host(&h, &path), "nas:8443");
    }
}

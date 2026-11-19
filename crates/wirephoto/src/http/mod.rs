//! The HTTP API (docs/api.md).

pub mod account;
pub mod admin;
pub mod albumfolders;
pub mod auth;
pub mod batch;
pub mod bytes;
pub mod changes;
pub mod entries;
pub mod error;
pub mod manage;
pub mod organise;
pub mod people;
pub mod server;
pub mod sharing;
pub mod ui;
pub mod views;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, Method, header};
use axum::routing::{get, post, put};
use axum::{Router, middleware};
use tower_http::cors::{AllowOrigin, CorsLayer};
use wirephoto_api::{KeyInfo, Library, Limits, PreviewInfo, ServerInfo, Watch};

use crate::app::App;
use crate::auth::Keys;
use crate::preview;
use auth::{Caller, MaybeCaller};
use error::ApiResult;

async fn server_info(State(app): State<Arc<App>>, MaybeCaller(p): MaybeCaller) -> Json<ServerInfo> {
    Json(ServerInfo {
        name: "wirephoto".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        previews: PreviewInfo {
            sizes: preview::SIZES.to_vec(),
        },
        limits: Limits {
            page_size: entries::PAGE_MAX,
            batch: batch::MAX_BATCH as u32,
            previews: bytes::MAX_PREVIEWS as u32,
        },
        uploads: wirephoto_api::UploadsInfo {
            tus: "/v1/tus".into(),
        },
        key: p.as_ref().and_then(|p| p.key.as_ref()).map(|k| KeyInfo {
            name: k.name.clone(),
            scope: k.scope,
            scopes: k.scopes.clone(),
            libraries: k.libraries.clone(),
        }),
        features: Some(wirephoto_api::Features {
            accounts: app.config.ui.enabled,
            admin: app.config.admin.enabled,
            ui: app.config.ui.enabled,
            album_folders: p.as_ref().is_some_and(|p| p.album_folders()),
            collections: true,
            annotations: true,
            timeline: true,
            search: true,
            shares: true,
        }),
        user: p
            .as_ref()
            .and_then(|p| p.user.as_ref())
            .map(account::user_info),
    })
}

/// A library as `who` sees it: with its owner, visibility and what `who` may do (docs/proposal.md, 6.12).
pub fn library_json(
    app: &App,
    lib: &crate::app::Library,
    who: Option<&crate::principal::Principal>,
    metas: &std::collections::HashMap<String, crate::principal::LibMeta>,
    names: &std::collections::HashMap<String, String>,
) -> Library {
    let meta = metas.get(&lib.api_id);
    // No owner recorded: a library of the server's owner.
    let owner = meta
        .and_then(|m| m.owner.clone())
        .or_else(|| app.owner_id());
    Library {
        id: lib.api_id.clone(),
        name: lib.cfg().name.clone(),
        root: lib.root_id.read().clone(),
        read_only: lib.cfg().read_only,
        trash_days: lib.cfg().trash_days,
        indexing: lib.status.get(),
        watch: if lib.live.load(std::sync::atomic::Ordering::Relaxed) {
            Watch::Live
        } else {
            Watch::Polling
        },
        offline: lib.offline(),
        owner: owner.map(|id| wirephoto_api::Owner {
            name: names.get(&id).cloned().unwrap_or_default(),
            id,
        }),
        visibility: meta.map(|m| m.visibility.as_str().to_string()),
        access: who
            .and_then(|w| w.access(&lib.api_id))
            .map(|a| a.as_str().to_string()),
        personal: meta.is_some_and(|m| m.personal),
        usage: crate::quota::usage_json(app, &lib.api_id),
        is_virtual: false,
    }
}

fn names(app: &App) -> std::collections::HashMap<String, String> {
    crate::accounts::list(&app.state)
        .map(|l| l.into_iter().map(|u| (u.id, u.display)).collect())
        .unwrap_or_default()
}

async fn libraries(State(app): State<Arc<App>>, Caller(p): Caller) -> Json<Vec<Library>> {
    let a = app.clone();
    let names = tokio::task::spawn_blocking(move || names(&a))
        .await
        .unwrap_or_default();
    let metas = app.lib_meta.read().clone();
    let mut libs: Vec<Library> = app
        .libraries()
        .iter()
        .filter(|l| p.may_use(&l.api_id))
        .map(|l| library_json(&app, l, Some(&p), &metas, &names))
        .collect();
    // Albums as folders, for keys that opted in (docs/proposal.md, 6.4).
    libs.extend(albumfolders::library(&app, &p));
    Json(libs)
}

async fn library(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> ApiResult<Json<Library>> {
    if id == albumfolders::LIBRARY
        && let Some(l) = albumfolders::library(&app, &p)
    {
        return Ok(Json(l));
    }
    let lib = app
        .library(&id)
        .filter(|l| p.may_use(&l.api_id))
        .ok_or_else(error::ApiError::not_found)?
        .clone();
    let a = app.clone();
    let names = tokio::task::spawn_blocking(move || names(&a))
        .await
        .unwrap_or_default();
    let metas = app.lib_meta.read().clone();
    Ok(Json(library_json(&app, &lib, Some(&p), &metas, &names)))
}

async fn healthz() -> &'static str {
    "ok"
}

/// Origins holding a key, re-read at most every few seconds (keys are managed by another process).
async fn origin_allowed(app: Arc<App>, origin: HeaderValue) -> bool {
    let Some(origin) = origin.to_str().ok().and_then(crate::auth::normalize_origin) else {
        return false;
    };
    {
        let cache = app.origins.read();
        if cache.0.elapsed() < Duration::from_secs(5) {
            return cache.1.contains(&origin);
        }
    }
    let a = app.clone();
    let fresh = tokio::task::spawn_blocking(move || Keys::origins(&a.state))
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    let ok = fresh.contains(&origin);
    *app.origins.write() = (Instant::now(), fresh);
    ok
}

fn cors(app: Arc<App>) -> CorsLayer {
    let h = |s: &'static str| HeaderName::from_static(s);
    CorsLayer::new()
        .allow_origin(AllowOrigin::async_predicate(move |origin, _parts| {
            origin_allowed(app.clone(), origin)
        }))
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::IF_MATCH,
            header::IF_NONE_MATCH,
            header::IF_RANGE,
            header::RANGE,
            header::CONTENT_RANGE,
            header::ACCEPT,
            h("content-digest"),
            h("last-event-id"),
            // tus (/v1/tus)
            h("tus-resumable"),
            h("upload-length"),
            h("upload-offset"),
            h("upload-metadata"),
            h("upload-checksum"),
            h("upload-concat"),
            h("upload-defer-length"),
            h("x-http-method-override"),
            h("x-requested-with"),
        ])
        .expose_headers([
            header::ETAG,
            header::LOCATION,
            header::CONTENT_RANGE,
            header::CONTENT_LENGTH,
            h("server-timing"),
            h("repr-digest"),
            // tus (/v1/tus)
            h("upload-offset"),
            h("upload-length"),
            h("upload-expires"),
            h("tus-resumable"),
            h("tus-version"),
            h("tus-extension"),
            h("tus-max-size"),
            h("tus-checksum-algorithm"),
            h("wirephoto-entry"),
            h("wirephoto-entry-name"),
            h("wirephoto-stored"),
        ])
        .max_age(Duration::from_secs(7200))
        .allow_private_network(true)
}

/// The access log: one line per request (`wirephoto::access`, `[log] access`), with how long the response took
/// to start (a long download or stream goes on after), its size when known, the key and the client. Refused
/// requests (401, 403) also go to the audit trail. A URL's signature is never written down.
async fn access_log(
    State(app): State<Arc<App>>,
    mut req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    let started = Instant::now();
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0.ip());
    let (client, via_proxy) = client_ip(&app.live().http.trusted_proxies, peer, req.headers());
    let info = crate::audit::RequestInfo {
        client,
        via_proxy,
        ..Default::default()
    };
    req.extensions_mut().insert(info.clone());
    let method = req.method().clone();
    let path = redacted(req.uri());
    let bytes_in = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    // Requests come first: background work slows down while the API is in use. Health checks and the live
    // changes stream (an app keeps it open) do not count.
    // Reading the server's status (an open Overview, a Prometheus scrape) does not count either: watching
    // must not hold back what is watched.
    let counts = !(path == "/healthz"
        || path.starts_with("/v1/changes")
        || path.starts_with("/v1/admin/status")
        || path.starts_with("/v1/admin/metrics"));
    if counts {
        app.api_active();
    }
    let res = next.run(req).await;
    if counts {
        app.api_active();
    }
    let status = res.status().as_u16();
    let ms = started.elapsed().as_millis() as u64;
    // A whole body knows its length; a stream (batches, live changes) does not yet.
    let bytes = res
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| axum::body::HttpBody::size_hint(res.body()).exact());
    app.metrics.request(
        crate::metrics::kind_of(method.as_str(), &path),
        status,
        bytes,
        bytes_in,
        ms,
    );
    if app.live().log.access {
        let size = bytes.map(human_bytes).unwrap_or_else(|| "-".into());
        tracing::info!(
            target: "wirephoto::access",
            "{method} {path} {status} {ms} ms {size} key={} client={}",
            info.who().unwrap_or("-"),
            client.map(|c| c.to_string()).unwrap_or_else(|| "-".into())
        );
    }
    if status == 401 || status == 403 {
        let app = app.clone();
        let detail = format!("{method} {path}");
        let info2 = info.clone();
        tokio::task::spawn_blocking(move || {
            crate::audit::record(
                &app,
                crate::audit::Event::new("denied", detail)
                    .by(Some(&info2), None)
                    .status(status),
            )
        });
    }
    res
}

/// The client's address: the connection's, or, when the connection comes from a trusted proxy, the last address in
/// `X-Forwarded-For` that is not one of the proxies (docs/proposal.md, 7.3). Also whether a proxy was involved.
pub fn client_ip(
    trusted: &[std::net::IpAddr],
    peer: Option<std::net::IpAddr>,
    headers: &axum::http::HeaderMap,
) -> (Option<std::net::IpAddr>, bool) {
    let Some(p) = peer else { return (None, false) };
    if !trusted.contains(&p) {
        return (Some(p), false);
    }
    let forwarded = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|a| a.trim().parse::<std::net::IpAddr>().ok())
        .collect::<Vec<_>>();
    let real = forwarded
        .iter()
        .rev()
        .find(|a| !trusted.contains(a))
        .copied();
    (real.or(Some(p)), true)
}

/// The request's path and query, with any `sig` replaced: a signature in a log is a key to that file.
fn redacted(uri: &axum::http::Uri) -> String {
    match uri.query() {
        None => uri.path().to_string(),
        Some(q) => {
            let q: Vec<String> = q
                .split('&')
                .map(|kv| {
                    if kv.starts_with("sig=") {
                        "sig=…".to_string()
                    } else {
                        kv.to_string()
                    }
                })
                .collect();
            format!("{}?{}", uri.path(), q.join("&"))
        }
    }
}

fn human_bytes(b: u64) -> String {
    match b {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

async fn cross_origin_headers(
    req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    // Lets apps on other origins read Server-Timing in their own performance tools.
    h.insert(
        HeaderName::from_static("timing-allow-origin"),
        HeaderValue::from_static("*"),
    );
    // Lets a cross-origin isolated page (COEP require-corp) show previews in <img> by their signed URLs; the
    // signature, not the embedding origin, is what guards them.
    // The UI's own pages set `same-origin` and keep it.
    if !h.contains_key("cross-origin-resource-policy") {
        h.insert(
            HeaderName::from_static("cross-origin-resource-policy"),
            HeaderValue::from_static("cross-origin"),
        );
    }
    r
}

/// What is not a route: the API's `404`, or, for everything else, the web UI.
async fn fallback(State(app): State<Arc<App>>, uri: axum::http::Uri) -> axum::response::Response {
    use axum::response::IntoResponse;
    let p = uri.path();
    let api = p == "/v1" || p.starts_with("/v1/") || p.starts_with("/auth/") || p == "/healthz";
    if api || !app.config.ui.enabled {
        return error::ApiError::not_found().into_response();
    }
    ui::serve(uri).await
}

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/healthz", get(healthz))
        .route("/v1", get(server_info))
        .route("/v1/libraries", get(libraries))
        .route("/v1/libraries/{id}", get(library))
        .route(
            "/v1/entries",
            get(entries::list_entries).post(crate::write::post_entry),
        )
        .route(
            "/v1/entries/{id}",
            get(entries::get_entry)
                .patch(crate::write::patch_entry)
                .delete(crate::write::delete_entry),
        )
        .route(
            "/v1/entries/{id}/content",
            get(bytes::get_content).put(crate::write::put_content),
        )
        .route("/v1/entries/{id}/preview/{file}", get(bytes::get_preview))
        .route(
            "/v1/entries/{folder}/children/{name}",
            put(crate::write::put_child),
        )
        .route("/v1/previews", post(bytes::post_previews))
        .merge(
            Router::new()
                .route(
                    "/v1/tus",
                    post(crate::tus::create).options(crate::tus::options),
                )
                .route(
                    "/v1/tus/{id}",
                    axum::routing::head(crate::tus::head)
                        .patch(crate::tus::patch)
                        .post(crate::tus::patch_override)
                        .get(crate::tus::outcome)
                        .delete(crate::tus::terminate),
                )
                .route_layer(middleware::from_fn(crate::tus::resumable)),
        )
        // Organising (docs/proposal.md, 6.2, 6.3, 6.6 and 6.13).
        .route(
            "/v1/collections",
            get(organise::list).post(organise::create),
        )
        .route("/v1/collections/holding", post(organise::holding))
        .route(
            "/v1/collections/{id}",
            get(organise::get)
                .patch(organise::update)
                .delete(organise::delete),
        )
        .route(
            "/v1/collections/{id}/items",
            get(organise::items)
                .post(organise::add_items)
                .patch(organise::patch_items)
                .delete(organise::remove_items),
        )
        .route("/v1/entries/{id}/collections", get(organise::of_entry))
        .route(
            "/v1/entries/{id}/annotations",
            axum::routing::patch(organise::annotate_one),
        )
        .route("/v1/annotations", post(organise::annotate_many))
        .route("/v1/keywords", get(organise::keywords))
        .route(
            "/v1/keywords/{id}",
            axum::routing::patch(organise::update_keyword),
        )
        .route("/v1/search", get(entries::search))
        .route("/v1/search/suggest", get(organise::suggest))
        .route("/v1/duplicates", get(organise::duplicates))
        .route("/v1/duplicates/keep", post(organise::keep))
        // Shares (docs/proposal.md, 6.7): with people, and by link for guests.
        .route("/v1/shares", get(sharing::list).post(sharing::create))
        .route(
            "/v1/shares/{id}",
            axum::routing::patch(sharing::update).delete(sharing::revoke),
        )
        .route("/v1/shared", get(sharing::shared))
        .route("/s/{token}", get(sharing::guest_page))
        .route("/v1/s/{token}", get(sharing::guest_info))
        .route("/v1/s/{token}/unlock", post(sharing::unlock))
        .route("/v1/s/{token}/items", get(sharing::guest_items))
        .route(
            "/v1/s/{token}/items/{si}/preview/{file}",
            get(sharing::guest_preview),
        )
        .route(
            "/v1/s/{token}/items/{si}/content",
            get(sharing::guest_content),
        )
        .route("/v1/s/{token}/zip", get(sharing::guest_zip))
        .route("/v1/timeline", get(views::timeline))
        .route("/v1/uploads/target", post(views::upload_target))
        .route("/v1/batch", post(batch::post_batch))
        .route("/v1/changes", get(changes::get_changes))
        // Signing in (the web UI) and each person's own keys.
        .route("/auth/state", get(account::state))
        .route("/auth/setup", post(account::setup))
        .route("/auth/login", post(account::login))
        .route("/auth/logout", post(account::logout))
        .route("/auth/me", get(account::me).patch(people::update_me))
        .route(
            "/auth/invite/{token}",
            get(people::invite_info).post(people::accept_invite),
        )
        .route(
            "/v1/libraries/{id}/access",
            get(people::get_access).put(people::put_access),
        )
        .route("/v1/keys", get(admin::my_keys).post(admin::my_create_key))
        .route("/v1/keys/{id}", axum::routing::delete(admin::my_revoke_key))
        // Managing the server (docs/proposal.md, 6.10).
        .route("/v1/admin/status", get(admin::status))
        .route(
            "/v1/admin/keys",
            get(admin::admin_keys).post(admin::admin_create_key),
        )
        .route(
            "/v1/admin/keys/{id}",
            axum::routing::delete(admin::admin_revoke_key),
        )
        .route("/v1/admin/audit", get(admin::audit_trail))
        .route("/auth/sessions", get(manage::my_sessions))
        .route(
            "/auth/sessions/end-others",
            post(manage::end_other_sessions),
        )
        .route(
            "/auth/sessions/{id}",
            axum::routing::delete(manage::end_my_session),
        )
        .route(
            "/v1/admin/users/{id}/sessions",
            get(manage::user_sessions).delete(manage::end_user_sessions),
        )
        .route("/v1/people", get(manage::people))
        .route("/v1/admin/libraries/{id}/storage", get(manage::storage))
        .route("/v1/admin/libraries/{id}/rescan", post(manage::rescan))
        .route(
            "/v1/admin/backups",
            get(manage::backups).post(manage::make_backup),
        )
        .route("/v1/admin/backups/{name}", get(manage::download_backup))
        .route(
            "/v1/admin/settings",
            get(server::settings).patch(server::update_settings),
        )
        .route("/v1/admin/settings/export", get(server::export_settings))
        .route("/v1/admin/restart", post(server::restart))
        .route("/v1/admin/pause", post(server::pause))
        .route("/v1/admin/resume", post(server::resume))
        .route("/v1/admin/tls", get(server::tls).put(server::put_tls))
        .route(
            "/v1/admin/libraries",
            get(admin::admin_libraries).post(people::add_library),
        )
        .route(
            "/v1/admin/libraries/{id}",
            axum::routing::patch(people::update_library).delete(people::detach_library),
        )
        .route("/v1/admin/folders", get(people::folders))
        .route("/v1/admin/usage", get(people::usage))
        .route(
            "/v1/admin/users",
            get(admin::admin_users).post(people::create_user),
        )
        .route(
            "/v1/admin/users/{id}",
            axum::routing::patch(people::update_user).delete(people::remove_user),
        )
        .route("/v1/admin/users/{id}/invite", post(people::reinvite))
        .fallback(fallback)
        .with_state(app.clone());
    let _ = app.router.set(api.clone());
    api.layer(middleware::from_fn(cross_origin_headers))
        .layer(middleware::from_fn_with_state(app.clone(), access_log))
        .layer(cors(app))
        .layer(middleware::from_fn(crate::tus::discovery))
        // Failures are in the access log; tower-http would log every 504 not-cached as an error.
        .layer(tower_http::trace::TraceLayer::new_for_http().on_failure(()))
}

//! Running the server from the UI (docs/proposal.md, 8): settings in layers, restart, pause, the certificate.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use wirephoto::accounts::{self, Role};
use wirephoto::app::App;
use wirephoto::auth::{Keys, NewKey};
use wirephoto_api::Scope;

struct T {
    dir: tempfile::TempDir,
    app: Arc<App>,
    router: Router,
    admin: String,
    member: String,
}

const TOML: &str = "[http]\norigins = ['https://photos.example.org']\n[log]\naudit_days = 30\n";

fn config(dir: &std::path::Path) -> wirephoto::config::Config {
    let text = format!(
        "data = {:?}\n[decode]\nprogram = {:?}\n{TOML}",
        dir.join("data"),
        env!("CARGO_BIN_EXE_wirephoto"),
    );
    let mut c: wirephoto::config::Config = toml::from_str(&text).unwrap();
    c.file_keys = wirephoto::config::file_keys(&text.parse().unwrap());
    c
}

async fn setup() -> T {
    let dir = tempfile::tempdir().unwrap();
    let (app, router) = wirephoto::build(config(dir.path())).unwrap();
    let owner = accounts::create(
        &app.state,
        "ana",
        "Ana",
        Role::Owner,
        Some("a long password"),
    )
    .unwrap();
    let bob = accounts::create(
        &app.state,
        "bob",
        "Bob",
        Role::Member,
        Some("a long password"),
    )
    .unwrap();
    let key = |owner: &str, scopes: Vec<String>| {
        Keys::create_with(
            &app.state,
            &format!("k{owner}{}", scopes.len()),
            NewKey {
                scope: Some(Scope::Write),
                owner: Some(owner.into()),
                scopes,
                ..Default::default()
            },
        )
        .unwrap()
        .1
    };
    T {
        admin: key(&owner.id, vec!["admin".into()]),
        member: key(&bob.id, vec![]),
        dir,
        app,
        router,
    }
}

impl T {
    async fn call(
        &self,
        method: &str,
        uri: &str,
        key: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {key}"));
        let body = match body {
            Some(v) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let r = self
            .router
            .clone()
            .oneshot(b.body(body).unwrap())
            .await
            .unwrap();
        let s = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        (
            s,
            serde_json::from_slice(&bytes)
                .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into())),
        )
    }
}

fn item<'a>(v: &'a Value, key: &str) -> &'a Value {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == key)
        .unwrap()
}

#[tokio::test]
async fn settings_come_from_the_file_the_ui_or_the_defaults() {
    let t = setup().await;
    let (s, v) = t.call("GET", "/v1/admin/settings", &t.admin, None).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(item(&v, "http.origins")["source"], "toml");
    assert_eq!(item(&v, "log.audit_days")["value"], 30);
    assert_eq!(item(&v, "public_url")["source"], "default");
    assert_eq!(item(&v, "data")["applies"], "file-only");
    // Members see none of it.
    let (s, _) = t.call("GET", "/v1/admin/settings", &t.member, None).await;
    assert_eq!(s, 403);

    // A live setting applies at once; a restart one waits for a restart.
    let (s, v) = t
        .call(
            "PATCH",
            "/v1/admin/settings",
            &t.admin,
            Some(json!({"public_url": "https://photos.example.org", "users.default_quota": "2GB", "cache.memory": "64MB"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(item(&v, "public_url")["source"], "ui");
    assert_eq!(item(&v, "users.default_quota")["value"], 2u64 << 30);
    assert_eq!(t.app.live().users.default_quota, Some(2 << 30));
    assert_eq!(item(&v, "cache.memory")["pending"], true);
    assert_eq!(v["restartNeeded"], true);
    // A new person gets the new default quota.
    let (s, u) = t
        .call(
            "POST",
            "/v1/admin/users",
            &t.admin,
            Some(json!({"name": "cleo", "password": "a long password"})),
        )
        .await;
    assert_eq!(s, 200, "{u}");
    let cleo = accounts::by_name(&t.app.state, "cleo").unwrap().unwrap();
    assert_eq!(cleo.quota, Some(2 << 30));

    // What the file sets, and what only the file may set, is refused here.
    let (s, v) = t
        .call(
            "PATCH",
            "/v1/admin/settings",
            &t.admin,
            Some(json!({"http.origins": []})),
        )
        .await;
    assert_eq!(s, 403, "{v}");
    assert!(v["detail"].as_str().unwrap().contains("wirephoto.toml"));
    let (s, _) = t
        .call(
            "PATCH",
            "/v1/admin/settings",
            &t.admin,
            Some(json!({"listen": "0.0.0.0:1"})),
        )
        .await;
    assert_eq!(s, 403);
    let (s, _) = t
        .call(
            "PATCH",
            "/v1/admin/settings",
            &t.admin,
            Some(json!({"decode.gpu": "sometimes"})),
        )
        .await;
    assert_eq!(s, 400);
    let (s, _) = t
        .call(
            "PATCH",
            "/v1/admin/settings",
            &t.admin,
            Some(json!({"no.such": 1})),
        )
        .await;
    assert_eq!(s, 400);

    // The export reads as a config; null goes back to the default.
    let (s, text) = t
        .call("GET", "/v1/admin/settings/export", &t.admin, None)
        .await;
    assert_eq!(s, 200);
    let text = text.as_str().unwrap().to_string();
    let back: wirephoto::config::Config = toml::from_str(&text).unwrap();
    assert_eq!(
        back.public_url.as_deref(),
        Some("https://photos.example.org")
    );
    let (_, v) = t
        .call(
            "PATCH",
            "/v1/admin/settings",
            &t.admin,
            Some(json!({"public_url": null})),
        )
        .await;
    assert_eq!(item(&v, "public_url")["source"], "default");

    // Saved settings come back at the next start, under the file.
    let next = wirephoto::settings::layer(config(t.dir.path()), &t.app.state).unwrap();
    assert_eq!(next.users.default_quota, Some(2 << 30));
    assert_eq!(next.cache.memory, 64 << 20);
    assert_eq!(next.http.origins, ["https://photos.example.org"]);
}

#[tokio::test]
async fn restart_pause_and_the_certificate() {
    let t = setup().await;
    let (s, _) = t.call("POST", "/v1/admin/restart", &t.member, None).await;
    assert_eq!(s, 403);
    let notified = {
        let app = t.app.clone();
        tokio::spawn(async move { app.restart.notified().await })
    };
    let (s, _) = t.call("POST", "/v1/admin/restart", &t.admin, None).await;
    assert_eq!(s, 202);
    tokio::time::timeout(std::time::Duration::from_secs(2), notified)
        .await
        .unwrap()
        .unwrap();

    let (s, v) = t.call("POST", "/v1/admin/pause", &t.admin, None).await;
    assert_eq!((s.as_u16(), v["paused"].as_bool()), (200, Some(true)));
    assert!(wirephoto::indexer::paused(&t.app));
    t.call("POST", "/v1/admin/resume", &t.admin, None).await;
    assert!(!wirephoto::indexer::paused(&t.app));

    let (s, v) = t.call("GET", "/v1/admin/tls", &t.admin, None).await;
    assert_eq!((s.as_u16(), v["enabled"].as_bool()), (200, Some(false)));
    let (s, _) = t
        .call(
            "PUT",
            "/v1/admin/tls",
            &t.admin,
            Some(json!({"cert": "x", "key": "y"})),
        )
        .await;
    assert_eq!(s, 409, "HTTPS is turned on in the file, not here");
}

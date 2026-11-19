//! Accounts, sessions and the admin API (docs/proposal.md, 6.10, 7 and 11.1), end to end over the real router.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use wirephoto::app::App;
use wirephoto::auth::Keys;
use wirephoto::preview::render::{Encoder, Rgb, encode};
use wirephoto_api::Scope;

struct T {
    _dir: tempfile::TempDir,
    app: Arc<App>,
    router: Router,
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&self.body)))
    }
    fn cookie(&self) -> Option<String> {
        self.headers
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|c| c.split(';').next())
            .map(String::from)
    }
}

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let px = vec![128u8; (w * h * 3) as usize];
    encode(&Rgb { w, h, px }, Encoder::Turbo).unwrap()
}

fn config(data: &std::path::Path, lib: &std::path::Path, extra: &str) -> wirephoto::config::Config {
    toml::from_str(&format!(
        "data = {:?}\n[decode]\nprogram = {:?}\n[[library]]\nid = 'nas'\nname = 'NAS'\npath = {:?}\nwatch = 'poll'\npoll_seconds = 3600\n{extra}",
        data,
        env!("CARGO_BIN_EXE_wirephoto"),
        lib
    ))
    .unwrap()
}

async fn start(dir: tempfile::TempDir, extra: &str) -> T {
    let lib = dir.path().join("photos");
    std::fs::create_dir_all(lib.join("2026")).unwrap();
    std::fs::write(lib.join("2026/a.jpg"), jpeg(64, 48)).unwrap();
    let (app, router) = wirephoto::build(config(&dir.path().join("data"), &lib, extra)).unwrap();
    let (a, l) = (app.clone(), app.libraries()[0].clone());
    tokio::task::spawn_blocking(move || wirephoto::indexer::scan(&a, &l))
        .await
        .unwrap()
        .unwrap();
    T {
        _dir: dir,
        app,
        router,
    }
}

async fn setup() -> T {
    start(tempfile::tempdir().unwrap(), "").await
}

impl T {
    async fn send(&self, req: Request<Body>) -> Res {
        let r = self.router.clone().oneshot(req).await.unwrap();
        let status = r.status();
        let headers = r.headers().clone();
        let body = r.into_body().collect().await.unwrap().to_bytes().to_vec();
        Res {
            status,
            headers,
            body,
        }
    }

    async fn call(&self, method: &str, uri: &str, auth: &Auth, body: Option<Value>) -> Res {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "nas.local:8443");
        match auth {
            Auth::None => {}
            Auth::Key(k) => b = b.header(header::AUTHORIZATION, format!("Bearer {k}")),
            Auth::Session(c) => {
                b = b
                    .header(header::COOKIE, c.as_str())
                    .header(header::ORIGIN, "https://nas.local:8443")
                    .header("x-wirephoto", "1")
            }
            Auth::Bare(c) => b = b.header(header::COOKIE, c.as_str()),
        }
        let body = match body {
            Some(v) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        self.send(b.body(body).unwrap()).await
    }

    /// The owner, set up through the setup page; returns their session cookie.
    async fn owner(&self) -> String {
        let code = wirephoto::accounts::new_setup_code(&self.app.state).unwrap();
        let r = self
            .call(
                "POST",
                "/auth/setup",
                &Auth::None,
                Some(json!({"code": code, "name": "ovidiu", "password": "a long password"})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        r.cookie().expect("a session cookie")
    }
}

enum Auth {
    None,
    Key(String),
    /// A session from this server's own pages (Origin and X-Wirephoto).
    Session(String),
    /// The cookie alone, as a cross-site form would send it.
    Bare(String),
}

#[tokio::test]
async fn an_upgrade_keeps_every_key_and_signed_url() {
    // An index.db as an earlier version left it: the secret and a key in it, no state.db.
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let token = "wp_oldtokenoldtokenoldtokenoldtokenoldtoken";
    let secret = [7u8; 32];
    {
        let c = rusqlite::Connection::open(data.join("index.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE meta (k TEXT PRIMARY KEY, v BLOB NOT NULL);
             CREATE TABLE keys (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, hash BLOB NOT NULL UNIQUE,
                 scope TEXT NOT NULL, libraries TEXT, origin TEXT, created INTEGER NOT NULL, last_used INTEGER);
             CREATE TABLE audit (id INTEGER PRIMARY KEY, time INTEGER NOT NULL, op TEXT NOT NULL, key TEXT,
                 client TEXT, entry TEXT, path TEXT, detail TEXT NOT NULL, status INTEGER NOT NULL, ms INTEGER NOT NULL);",
        )
        .unwrap();
        c.execute("INSERT INTO meta VALUES ('secret', ?)", [secret.to_vec()])
            .unwrap();
        use sha2::Digest;
        c.execute(
            "INSERT INTO keys VALUES ('key_old1', 'lith', ?, 'write', NULL, NULL, 1, NULL)",
            [sha2::Sha256::digest(token.as_bytes()).to_vec()],
        )
        .unwrap();
        c.execute(
            "INSERT INTO audit (time, op, key, detail, status, ms) VALUES (1, 'key-create', 'lith', 'old', 200, 0)",
            [],
        )
        .unwrap();
    }
    let t = start(dir, "").await;
    let key = Auth::Key(token.into());
    let r = t.call("GET", "/v1", &key, None).await;
    assert_eq!(r.json()["key"]["name"], "lith");
    // An existing key keeps doing exactly what it did: write, every library.
    assert_eq!(r.json()["key"]["scope"], "write");
    let r = t.call("GET", "/v1/libraries", &key, None).await;
    assert_eq!(r.json().as_array().unwrap().len(), 1);
    // Signed URLs made with the old secret still verify: same secret, same MAC input.
    let e = t
        .call(
            "GET",
            "/v1/entries?library=lib_nas&path=/2026/a.jpg",
            &key,
            None,
        )
        .await
        .json()["items"][0]
        .clone();
    let content = e["urls"]["content"].as_str().unwrap().to_string();
    let r = t.call("GET", &content, &Auth::None, None).await;
    assert_eq!(r.status, 200);
    // The audit trail came over.
    let rows = wirephoto::audit::list(&t.app.audit, 0, None, None, 10).unwrap();
    assert!(rows.iter().any(|r| r.detail == "old"));
    // Revoking deletes the old copy too, so a downgrade cannot bring it back.
    assert!(Keys::revoke(&t.app.state, Some(&t.app.db), "lith").unwrap());
    let left: i64 = t
        .app
        .db
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM keys", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn setup_needs_the_code_from_the_log_and_happens_once() {
    let t = setup().await;
    let r = t.call("GET", "/auth/state", &Auth::None, None).await;
    assert_eq!(r.json()["setup"], true);
    let r = t
        .call(
            "POST",
            "/auth/setup",
            &Auth::None,
            Some(json!({"code": "guess", "name": "mallory", "password": "a long password"})),
        )
        .await;
    assert_eq!(r.status, 403);
    let cookie = t.owner().await;
    assert!(cookie.starts_with("wp_session="));
    let r = t
        .call("GET", "/auth/state", &Auth::Session(cookie.clone()), None)
        .await;
    assert_eq!(r.json()["setup"], false);
    assert_eq!(r.json()["user"]["role"], "owner");
    // Once there is an owner, no code makes another.
    let code = wirephoto::accounts::new_setup_code(&t.app.state).unwrap();
    let r = t
        .call(
            "POST",
            "/auth/setup",
            &Auth::None,
            Some(json!({"code": code, "name": "second", "password": "a long password"})),
        )
        .await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn sessions_work_from_the_servers_own_pages_only() {
    let t = setup().await;
    let cookie = t.owner().await;
    let s = Auth::Session(cookie.clone());
    let r = t.call("GET", "/v1/libraries", &s, None).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()[0]["access"], "write");
    // Entries listed for a session carry URLs signed for the person, which work in an <img>.
    let e = t
        .call(
            "GET",
            "/v1/entries?library=lib_nas&path=/2026/a.jpg",
            &s,
            None,
        )
        .await
        .json()["items"][0]
        .clone();
    let content = e["urls"]["content"].as_str().unwrap();
    assert!(content.contains("sig=u."), "{content}");
    assert_eq!(t.call("GET", content, &Auth::None, None).await.status, 200);
    // A change without X-Wirephoto (what a cross-site form sends) is refused.
    let root = t.app.libraries()[0].root_id.read().clone();
    let r = t
        .call(
            "POST",
            "/v1/entries",
            &Auth::Bare(cookie.clone()),
            Some(json!({"parent": root, "name": "x", "kind": "folder"})),
        )
        .await;
    assert_eq!(r.status, 403);
    // From another origin, refused even with the header.
    let r = t
        .send(
            Request::builder()
                .method("POST")
                .uri("/v1/entries")
                .header(header::HOST, "nas.local:8443")
                .header(header::COOKIE, &cookie)
                .header(header::ORIGIN, "https://evil.example")
                .header("x-wirephoto", "1")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"parent": root, "name": "x", "kind": "folder"}).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(r.status, 403);
    // From the server's own pages, it works.
    let r = t
        .call(
            "POST",
            "/v1/entries",
            &s,
            Some(json!({"parent": root, "name": "From the UI", "kind": "folder"})),
        )
        .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    // Signing out ends the session.
    assert_eq!(t.call("POST", "/auth/logout", &s, None).await.status, 204);
    assert_eq!(t.call("GET", "/v1/libraries", &s, None).await.status, 401);
}

#[tokio::test]
async fn sign_in_waits_after_five_failures_from_an_address() {
    let t = setup().await;
    let _ = t.owner().await;
    let login = |pw: &str| {
        Request::builder()
            .method("POST")
            .uri("/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [10, 0, 0, 9],
                5000,
            ))))
            .body(Body::from(
                json!({"name": "ovidiu", "password": pw}).to_string(),
            ))
            .unwrap()
    };
    for _ in 0..5 {
        assert_eq!(t.send(login("nope")).await.status, 401);
    }
    let r = t.send(login("a long password")).await;
    assert_eq!(r.status, 429, "even the right password waits");
}

#[tokio::test]
async fn a_batch_cannot_borrow_credentials() {
    let t = setup().await;
    let cookie = t.owner().await;
    let (_, read) = Keys::create(&t.app.state, "viewer", Scope::Read, None, None).unwrap();
    let root = t.app.libraries()[0].root_id.read().clone();
    // A read key's batch, with the owner's cookie and the CSRF header smuggled into the sub-request.
    let r = t
        .call(
            "POST",
            "/v1/batch",
            &Auth::Key(read),
            Some(json!({"requests": [{
                "method": "POST", "path": "/v1/entries",
                "headers": {"cookie": cookie, "x-wirephoto": "1"},
                "body": {"parent": root, "name": "sneaky", "kind": "folder"}
            }]})),
        )
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["responses"][0]["status"], 403, "{}", r.json());
    // A session's batch works: the principal is handed over, not re-read from headers.
    let r = t
        .call(
            "POST",
            "/v1/batch",
            &Auth::Session(cookie),
            Some(json!({"requests": [{"method": "GET", "path": "/v1/entries?library=lib_nas&kind=folder"}]})),
        )
        .await;
    assert_eq!(r.json()["responses"][0]["status"], 200, "{}", r.json());
}

#[tokio::test]
async fn admin_endpoints_are_for_owners_and_admin_keys() {
    let t = setup().await;
    let cookie = t.owner().await;
    let s = Auth::Session(cookie);
    // Keys made in the UI belong to whoever made them; the token is shown once.
    let r = t
        .call(
            "POST",
            "/v1/keys",
            &s,
            Some(json!({"name": "lith", "scope": "write", "origin": "https://lith.example.com", "albumFolders": true})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let token = r.json()["token"].as_str().unwrap().to_string();
    let id = r.json()["key"]["id"].as_str().unwrap().to_string();
    let r = t.call("GET", "/v1/keys", &s, None).await;
    assert_eq!(r.json()["items"].as_array().unwrap().len(), 1);
    // A plain key may not read the server's state…
    let k = Auth::Key(token.clone());
    let r = t
        .send(
            Request::builder()
                .uri("/v1/admin/keys")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ORIGIN, "https://lith.example.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(r.status, 403);
    let _ = k;
    // …an admin:read key may.
    let r = t
        .call(
            "POST",
            "/v1/admin/keys",
            &s,
            Some(json!({"name": "monitoring", "scope": "read", "scopes": ["admin:read"]})),
        )
        .await;
    let mon = Auth::Key(r.json()["token"].as_str().unwrap().into());
    assert_eq!(
        t.call("GET", "/v1/admin/keys", &mon, None).await.status,
        200
    );
    assert_eq!(
        t.call("GET", "/v1/admin/audit", &mon, None).await.status,
        200
    );
    assert_eq!(
        t.call("GET", "/v1/admin/libraries", &mon, None)
            .await
            .status,
        200
    );
    // …but not change it.
    let r = t
        .call(
            "POST",
            "/v1/admin/keys",
            &mon,
            Some(json!({"name": "escalate"})),
        )
        .await;
    assert_eq!(r.status, 403);
    // GET /v1 says what the key is and what the server offers.
    let r = t
        .send(
            Request::builder()
                .uri("/v1")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(r.json()["key"]["scope"], "write");
    assert_eq!(r.json()["features"]["albumFolders"], true);
    assert_eq!(r.json()["user"]["name"], "ovidiu");
    // Revoking from the UI.
    let r = t.call("DELETE", &format!("/v1/keys/{id}"), &s, None).await;
    assert_eq!(r.status, 204);
    let r = t.call("GET", "/v1", &Auth::Key(token), None).await;
    assert!(r.json()["key"].is_null());
    // The audit trail says who.
    let r = t
        .call("GET", "/v1/admin/audit?op=key-revoke", &s, None)
        .await;
    assert_eq!(r.json()["items"][0]["user"], "ovidiu");
}

#[tokio::test]
async fn the_ui_is_served_and_the_api_is_not_shadowed() {
    let t = setup().await;
    let r = t.call("GET", "/settings/keys", &Auth::None, None).await;
    assert_eq!(r.status, 200);
    assert!(r.headers.get(header::CONTENT_SECURITY_POLICY).is_some());
    let r = t.call("GET", "/v1/nothing-here", &Auth::None, None).await;
    assert_eq!(r.status, 404);
    assert_eq!(r.json()["code"], "not-found");
    // With the UI off, the API is all there is.
    let t = start(tempfile::tempdir().unwrap(), "[ui]\nenabled = false\n").await;
    assert_eq!(
        t.call("GET", "/settings", &Auth::None, None).await.status,
        404
    );
    assert_eq!(
        t.call("GET", "/auth/state", &Auth::None, None).await.json()["setup"],
        false
    );
}

#[test]
fn the_client_behind_a_trusted_proxy() {
    use wirephoto::http::client_ip;
    let proxy: std::net::IpAddr = "10.0.0.1".parse().unwrap();
    let mut h = axum::http::HeaderMap::new();
    h.insert("x-forwarded-for", "203.0.113.5, 10.0.0.1".parse().unwrap());
    assert_eq!(
        client_ip(&[proxy], Some(proxy), &h),
        (Some("203.0.113.5".parse().unwrap()), true)
    );
    // Not trusted: the header is ignored, whatever it says.
    assert_eq!(client_ip(&[], Some(proxy), &h), (Some(proxy), false));
}

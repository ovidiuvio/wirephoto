//! Shares (docs/proposal.md, 6.7 and 7.4): albums shared with people, and links for guests.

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
use wirephoto::preview::render::{Encoder, Rgb, encode};
use wirephoto_api::Scope;

#[allow(dead_code)]
struct T {
    _dir: tempfile::TempDir,
    app: Arc<App>,
    router: Router,
    /// Ana's write key (she owns the server).
    key: String,
    /// Ana's read-only key.
    reader: String,
    /// Ana's key that shows albums as folders.
    folders: String,
    /// Bob's write key (a member).
    bob: String,
    ids: std::collections::HashMap<String, String>,
}

/// A JPEG with EXIF DateTimeOriginal `taken` ("2026:10:12 09:14:03").
fn jpeg_taken(w: u32, h: u32, rgb: [u8; 3], taken: &str) -> Vec<u8> {
    let mut px = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..w * h {
        px.extend(rgb);
    }
    let plain = encode(&Rgb { w, h, px }, Encoder::Turbo).unwrap();
    let mut tiff: Vec<u8> = b"II*\0".to_vec();
    tiff.extend(8u32.to_le_bytes());
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x8769u16.to_le_bytes());
    tiff.extend(4u16.to_le_bytes());
    tiff.extend(1u32.to_le_bytes());
    tiff.extend(26u32.to_le_bytes());
    tiff.extend(0u32.to_le_bytes());
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x9003u16.to_le_bytes());
    tiff.extend(2u16.to_le_bytes());
    tiff.extend(20u32.to_le_bytes());
    tiff.extend(44u32.to_le_bytes());
    tiff.extend(0u32.to_le_bytes());
    tiff.extend(taken.as_bytes());
    tiff.push(0);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&plain[2..]);
    out
}

async fn setup() -> T {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("photos");
    let private = dir.path().join("bobs");
    std::fs::create_dir_all(lib.join("2026/Lisbon")).unwrap();
    std::fs::create_dir_all(lib.join("2026/Porto")).unwrap();
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(
        lib.join("2026/Lisbon/a.jpg"),
        jpeg_taken(300, 200, [200, 40, 40], "2026:10:12 09:14:03"),
    )
    .unwrap();
    std::fs::write(
        lib.join("2026/Lisbon/b.jpg"),
        jpeg_taken(200, 300, [40, 40, 200], "2026:10:12 18:00:00"),
    )
    .unwrap();
    std::fs::write(
        lib.join("2026/Porto/c.jpg"),
        jpeg_taken(300, 200, [40, 200, 40], "2026:10:15 10:00:00"),
    )
    .unwrap();
    std::fs::write(
        private.join("secret-lisbon.jpg"),
        jpeg_taken(64, 64, [9, 9, 9], "2026:10:12 10:00:00"),
    )
    .unwrap();
    let config: wirephoto::config::Config = toml::from_str(&format!(
        "data = {:?}\n[decode]\nprogram = {:?}\n\
         [[library]]\nid = 'nas'\nname = 'NAS'\npath = {:?}\nwatch = 'poll'\npoll_seconds = 3600\n\
         [[library]]\nid = 'bob'\nname = 'Bob'\npath = {:?}\nwatch = 'poll'\npoll_seconds = 3600\n",
        dir.path().join("data"),
        env!("CARGO_BIN_EXE_wirephoto"),
        lib,
        private
    ))
    .unwrap();
    let (app, router) = wirephoto::build(config).unwrap();
    for l in app.libraries() {
        let a = app.clone();
        tokio::task::spawn_blocking(move || wirephoto::indexer::scan(&a, &l))
            .await
            .unwrap()
            .unwrap();
    }
    wirephoto::indexer::settle(&app).await.unwrap();
    let ana = accounts::create(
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
    // Bob's library is private to him.
    app.state
        .write(|t| {
            t.execute(
                "UPDATE libraries SET owner = ?, visibility = 'private' WHERE id = 'lib_bob'",
                [&bob.id],
            )?;
            // Ana's library is hers alone: Bob sees her photos only through what she shares.
            t.execute(
                "UPDATE libraries SET owner = ?, visibility = 'private' WHERE id = 'lib_nas'",
                [&ana.id],
            )?;
            Ok(())
        })
        .unwrap();
    app.reload_lib_meta().unwrap();
    let key = |name: &str, owner: &str, scope: Scope, folders: bool| {
        Keys::create_with(
            &app.state,
            name,
            NewKey {
                scope: Some(scope),
                owner: Some(owner.to_string()),
                folders,
                // Sharing is a grant of its own.
                scopes: if scope == Scope::Write {
                    vec!["share".into()]
                } else {
                    vec![]
                },
                ..Default::default()
            },
        )
        .unwrap()
        .1
    };
    let t = T {
        key: key("ui", &ana.id, Scope::Write, false),
        reader: key("reader", &ana.id, Scope::Read, false),
        folders: key("lith", &ana.id, Scope::Write, true),
        bob: key("bobs", &bob.id, Scope::Write, false),
        _dir: dir,
        app,
        router,
        ids: Default::default(),
    };
    let mut ids = std::collections::HashMap::new();
    for (lib, path) in [
        ("lib_nas", "/2026/Lisbon/a.jpg"),
        ("lib_nas", "/2026/Lisbon/b.jpg"),
        ("lib_nas", "/2026/Porto/c.jpg"),
        ("lib_nas", "/2026/Lisbon"),
        ("lib_bob", "/secret-lisbon.jpg"),
    ] {
        let v = t
            .get_as(
                &t.key_for(lib),
                &format!("/v1/entries?library={lib}&path={path}"),
            )
            .await;
        let name = path.rsplit('/').next().unwrap().to_string();
        ids.insert(name, v["items"][0]["id"].as_str().unwrap().to_string());
    }
    T { ids, ..t }
}

impl T {
    fn key_for(&self, lib: &str) -> String {
        if lib == "lib_bob" {
            self.bob.clone()
        } else {
            self.key.clone()
        }
    }
    fn id(&self, name: &str) -> String {
        self.ids[name].clone()
    }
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
        let status = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
    async fn get_as(&self, key: &str, uri: &str) -> Value {
        let (s, v) = self.call("GET", uri, key, None).await;
        assert_eq!(s, 200, "{uri}: {v}");
        v
    }
    async fn get(&self, uri: &str) -> Value {
        self.get_as(&self.key, uri).await
    }
    /// A request with no key: a guest holding a link.
    async fn guest(
        &self,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> axum::response::Response {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        let body = match body {
            Some(v) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        self.router
            .clone()
            .oneshot(b.body(body).unwrap())
            .await
            .unwrap()
    }
    async fn ok(&self, method: &str, uri: &str, body: Value) -> Value {
        let (s, v) = self.call(method, uri, &self.key, Some(body)).await;
        assert!(s.is_success(), "{method} {uri}: {s} {v}");
        v
    }
}

fn names(v: &Value) -> Vec<String> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_string())
        .collect()
}

async fn json_of(r: axum::response::Response) -> (StatusCode, Value) {
    let s = r.status();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

#[tokio::test]
async fn an_album_shared_with_a_person_shows_them_its_photos_and_nothing_else() {
    let t = setup().await;
    let (a, b, c) = (t.id("a.jpg"), t.id("b.jpg"), t.id("c.jpg"));
    let bob_id = accounts::by_name(&t.app.state, "bob").unwrap().unwrap().id;
    // Bob cannot read Ana's library.
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{a}"), &t.bob, None)
        .await;
    assert_eq!(s, 404);
    let album = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Lisbon", "items": [a, b]}),
        )
        .await;
    let album = album["id"].as_str().unwrap().to_string();
    let share = t
        .ok(
            "POST",
            "/v1/shares",
            json!({"target": album, "members": [{"user": "bob", "role": "viewer"}]}),
        )
        .await;
    assert_eq!(share["members"][0]["user"], bob_id);
    assert!(share["url"].is_null(), "no link was asked for");

    let v = t.get_as(&t.bob, "/v1/shared").await;
    assert_eq!(v["items"][0]["id"], album);
    assert_eq!(v["items"][0]["role"], "viewer");
    let card = t.get_as(&t.bob, &format!("/v1/collections/{album}")).await;
    assert_eq!(
        (card["role"].as_str(), card["mine"].as_bool()),
        (Some("viewer"), Some(false))
    );
    assert_eq!(v["items"][0]["count"], 2, "counted as Ana sees it");
    assert_eq!(v["items"][0]["sharedBy"]["name"], "Ana");
    assert!(
        t.get_as(&t.bob, "/v1/collections").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == album)
    );
    let items = t
        .get_as(&t.bob, &format!("/v1/collections/{album}/items"))
        .await;
    assert_eq!(names(&items), ["a.jpg", "b.jpg"]);
    // Its photos open for Bob, signed for him; the one not in the album does not.
    t.get_as(&t.bob, &format!("/v1/entries/{a}")).await;
    let preview = items["items"][0]["urls"]["preview"]
        .as_str()
        .unwrap()
        .replace("{size}", "160");
    let r = t
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(&preview)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), 200, "{preview}");
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{c}"), &t.bob, None)
        .await;
    assert_eq!(s, 404);
    // A viewer changes nothing; a contributor adds their own photos; neither rates Ana's.
    let mine = t.id("secret-lisbon.jpg");
    let (s, _) = t
        .call(
            "POST",
            &format!("/v1/collections/{album}/items"),
            &t.bob,
            Some(json!({"ids": [mine]})),
        )
        .await;
    assert_eq!(s, 403);
    let sid = share["id"].as_str().unwrap();
    t.ok(
        "PATCH",
        &format!("/v1/shares/{sid}"),
        json!({"members": [{"user": "bob", "role": "contributor"}]}),
    )
    .await;
    let (s, v) = t
        .call(
            "POST",
            &format!("/v1/collections/{album}/items"),
            &t.bob,
            Some(json!({"ids": [mine]})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{a}/annotations"),
            &t.bob,
            Some(json!({"rating": 1})),
        )
        .await;
    assert_eq!(s, 403);
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/collections/{album}"),
            &t.bob,
            Some(json!({"name": "Mine"})),
        )
        .await;
    assert_eq!(s, 403, "renaming is for editors");
    // A photo taken out of the album, or a revoked share, closes the door again.
    t.ok(
        "DELETE",
        &format!("/v1/collections/{album}/items"),
        json!({"ids": [b]}),
    )
    .await;
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{b}"), &t.bob, None)
        .await;
    assert_eq!(s, 404);
    let (s, _) = t
        .call("DELETE", &format!("/v1/shares/{sid}"), &t.key, None)
        .await;
    assert_eq!(s, 204);
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{a}"), &t.bob, None)
        .await;
    assert_eq!(s, 404);
    assert!(
        t.get_as(&t.bob, "/v1/shared").await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Folders go to people through library access; smart albums by link.
    let (s, _) = t
        .call(
            "POST",
            "/v1/shares",
            &t.key,
            Some(json!({"target": t.id("Lisbon"), "members": [{"user": "bob", "role": "viewer"}]})),
        )
        .await;
    assert_eq!(s, 400);
    // Only its owner (or an editor) shares an album.
    let (s, _) = t
        .call(
            "POST",
            "/v1/shares",
            &t.bob,
            Some(json!({"target": album, "link": {}})),
        )
        .await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn a_link_shows_guests_only_what_it_names() {
    let t = setup().await;
    let (a, b, c) = (t.id("a.jpg"), t.id("b.jpg"), t.id("c.jpg"));
    let album = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Lisbon 2026", "items": [a, b]}),
        )
        .await;
    let album = album["id"].as_str().unwrap().to_string();
    t.ok(
        "PATCH",
        &format!("/v1/collections/{album}/items"),
        json!({"id": b, "caption": "Sunset"}),
    )
    .await;
    let share = t
        .ok(
            "POST",
            "/v1/shares",
            json!({"target": album, "link": {"password": "tram 28", "allow": ["zip", "originals", "captions"], "maxPreview": 1280}}),
        )
        .await;
    let url = share["url"].as_str().unwrap().to_string();
    let token = url.trim_start_matches("/s/").to_string();
    assert_eq!(token.len(), 22);
    assert_eq!(share["link"]["password"], true);

    // Locked: nothing but that a password is needed, and no Open Graph tags.
    let (s, v) = json_of(t.guest("GET", &format!("/v1/s/{token}"), None, None).await).await;
    assert_eq!((s.as_u16(), v["locked"].as_bool()), (200, Some(true)));
    assert!(v.get("title").is_none());
    let r = t.guest("GET", &url, None, None).await;
    assert_eq!(r.status(), 200);
    let page =
        String::from_utf8(r.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(!page.contains("og:title"));
    let (s, v) = json_of(
        t.guest("GET", &format!("/v1/s/{token}/items"), None, None)
            .await,
    )
    .await;
    assert_eq!(
        (s.as_u16(), v["code"].as_str()),
        (401, Some("password-required"))
    );
    let (s, _) = json_of(
        t.guest(
            "POST",
            &format!("/v1/s/{token}/unlock"),
            None,
            Some(json!({"password": "nope"})),
        )
        .await,
    )
    .await;
    assert_eq!(s, 401);
    let r = t
        .guest(
            "POST",
            &format!("/v1/s/{token}/unlock"),
            None,
            Some(json!({"password": "tram 28"})),
        )
        .await;
    assert_eq!(r.status(), 204);
    let cookie = r.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let (s, v) = json_of(
        t.guest("GET", &format!("/v1/s/{token}"), Some(&cookie), None)
            .await,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(v["title"], "Lisbon 2026");
    assert_eq!(v["count"], 2);
    assert!(
        v["cover"]["focus"].is_null(),
        "no cover chosen: no focal point"
    );
    t.ok(
        "PATCH",
        &format!("/v1/collections/{album}"),
        json!({"cover": b, "coverFocus": "0.25,0.75"}),
    )
    .await;
    let (_, v) = json_of(
        t.guest("GET", &format!("/v1/s/{token}"), Some(&cookie), None)
            .await,
    )
    .await;
    assert_eq!(v["cover"]["focus"], "0.25,0.75");
    let (_, items) = json_of(
        t.guest("GET", &format!("/v1/s/{token}/items"), Some(&cookie), None)
            .await,
    )
    .await;
    let list = items["items"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["caption"], "Sunset");
    assert!(list[0].get("taken").is_none(), "dates were not allowed");
    // Nothing a guest holds names an entry, a path or a library.
    let text = items.to_string();
    for secret in [&a, &b, "2026/Lisbon", "lib_nas", "Ana"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    // Bytes, signed for the share, up to its largest preview.
    let preview = list[0]["preview"].as_str().unwrap();
    let r = t
        .guest("GET", &preview.replace("{size}", "640"), None, None)
        .await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "image/jpeg");
    let r = t
        .guest("GET", &preview.replace("{size}", "2560"), None, None)
        .await;
    assert_eq!(r.status(), 404, "beyond maxPreview");
    let content = list[0]["content"].as_str().unwrap();
    let r = t.guest("GET", content, None, None).await;
    assert_eq!(r.status(), 200);
    // A made-up or altered item ID, or a missing signature, is not found.
    let si = list[0]["id"].as_str().unwrap();
    let mut forged = si.to_string();
    forged.replace_range(5..6, if &si[5..6] == "A" { "B" } else { "A" });
    let r = t
        .guest("GET", &content.replace(si, &forged), None, None)
        .await;
    assert_eq!(r.status(), 404);
    let r = t
        .guest("GET", content.split('?').next().unwrap(), None, None)
        .await;
    assert_eq!(r.status(), 404);
    // c is not in the album: no si for it works, and its entry ID is useless to a guest.
    let r = t
        .guest("GET", &format!("/v1/entries/{c}"), None, None)
        .await;
    assert_eq!(r.status(), 401);

    // The zip: every photo, stored, with its length known.
    let r = t
        .guest("GET", &format!("/v1/s/{token}/zip"), Some(&cookie), None)
        .await;
    assert_eq!(r.status(), 200);
    let len: usize = r.headers()[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let zip = r.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(zip.len(), len);
    assert_eq!(&zip[..4], b"PK\x03\x04");
    let eocd = &zip[zip.len() - 22..];
    assert_eq!(&eocd[..4], b"PK\x05\x06");
    assert_eq!(u16::from_le_bytes([eocd[10], eocd[11]]), 2);

    // Taking a photo out of the album closes its URLs; a new password closes every URL handed out.
    t.ok(
        "DELETE",
        &format!("/v1/collections/{album}/items"),
        json!({"ids": [a]}),
    )
    .await;
    let r = t.guest("GET", content, None, None).await;
    assert_eq!(r.status(), 404);
    let sid = share["id"].as_str().unwrap();
    t.ok(
        "PATCH",
        &format!("/v1/shares/{sid}"),
        json!({"link": {"password": "new one"}}),
    )
    .await;
    let second = list[1]["preview"]
        .as_str()
        .unwrap()
        .replace("{size}", "640");
    let r = t.guest("GET", &second, None, None).await;
    assert_eq!(r.status(), 404, "a new password retires the old URLs");
    let (s, _) = json_of(
        t.guest("GET", &format!("/v1/s/{token}/items"), Some(&cookie), None)
            .await,
    )
    .await;
    assert_eq!(s, 401, "and the old unlock");

    // Usage is counted for the owner; revoking ends the link.
    let v = t.get(&format!("/v1/shares?target={album}")).await;
    assert!(v["items"][0]["usage"]["views"].as_i64().unwrap() >= 1);
    assert!(v["items"][0]["usage"]["downloads"].as_i64().unwrap() >= 2);
    t.call("DELETE", &format!("/v1/shares/{sid}"), &t.key, None)
        .await;
    let (s, _) = json_of(t.guest("GET", &format!("/v1/s/{token}"), None, None).await).await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn a_folder_link_without_a_password_unfurls() {
    let t = setup().await;
    let share = t
        .ok(
            "POST",
            "/v1/shares",
            json!({"target": t.id("Lisbon"), "link": {"title": "Lisbon, October"}}),
        )
        .await;
    let url = share["url"].as_str().unwrap().to_string();
    let token = url.trim_start_matches("/s/");
    let (s, v) = json_of(t.guest("GET", &format!("/v1/s/{token}"), None, None).await).await;
    assert_eq!(s, 200);
    assert_eq!(v["title"], "Lisbon, October");
    assert_eq!(v["count"], 2);
    let (_, items) = json_of(
        t.guest("GET", &format!("/v1/s/{token}/items?limit=1"), None, None)
            .await,
    )
    .await;
    assert_eq!(items["items"].as_array().unwrap().len(), 1);
    assert!(
        items["items"][0].get("content").is_none(),
        "originals were not allowed"
    );
    let next = items["next"].as_str().unwrap();
    let (_, more) = json_of(
        t.guest(
            "GET",
            &format!("/v1/s/{token}/items?limit=1&cursor={next}"),
            None,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(more["items"].as_array().unwrap().len(), 1);
    assert!(more["next"].is_null());
    let r = t
        .guest("GET", &format!("/v1/s/{token}/zip"), None, None)
        .await;
    assert_eq!(r.status(), 403);
    let page = t.guest("GET", &url, None, None).await;
    let page = String::from_utf8(
        page.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        page.contains("og:title\" content=\"Lisbon, October\""),
        "{page}"
    );
    assert!(page.contains("og:image"));
    // Read-only keys and keys without the share grant cannot share.
    let (s, _) = t
        .call(
            "POST",
            "/v1/shares",
            &t.reader,
            Some(json!({"target": t.id("Lisbon"), "link": {}})),
        )
        .await;
    assert_eq!(s, 403);
}

#[tokio::test]
async fn a_smart_album_shared_with_a_person_reaches_its_matches_only() {
    let t = setup().await;
    let (a, b, c) = (t.id("a.jpg"), t.id("b.jpg"), t.id("c.jpg"));
    t.ok(
        "POST",
        "/v1/annotations",
        json!({"ids": [a, c], "set": {"rating": 5}}),
    )
    .await;
    let smart = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "smart", "name": "Best", "rules": "rating:5"}),
        )
        .await;
    let smart = smart["id"].as_str().unwrap().to_string();
    t.ok(
        "POST",
        "/v1/shares",
        json!({"target": smart, "members": [{"user": "bob", "role": "viewer"}]}),
    )
    .await;
    let v = t
        .get_as(&t.bob, &format!("/v1/collections/{smart}/items?sort=name"))
        .await;
    assert_eq!(names(&v), ["a.jpg", "c.jpg"]);
    t.get_as(&t.bob, &format!("/v1/entries/{a}")).await;
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{b}"), &t.bob, None)
        .await;
    assert_eq!(s, 404, "not a match: not reached");
    // Bob cannot widen it: the rules are Ana's.
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/collections/{smart}"),
            &t.bob,
            Some(json!({"rules": "kind:image"})),
        )
        .await;
    assert_eq!(s, 403);
    // A match that stops matching is out of reach again.
    t.ok(
        "PATCH",
        &format!("/v1/entries/{c}/annotations"),
        json!({"rating": 1}),
    )
    .await;
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{c}"), &t.bob, None)
        .await;
    assert_eq!(s, 404);
}

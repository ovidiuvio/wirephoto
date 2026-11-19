//! Organising (docs/proposal.md, 6.2, 6.3, 6.4, 6.6 and 6.13): albums, smart albums, ratings and keywords,
//! search, duplicates, and albums shown as folders.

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
    async fn ok_as(&self, key: &str, method: &str, uri: &str, body: Value) -> Value {
        let (s, v) = self.call(method, uri, key, Some(body)).await;
        assert!(s.is_success(), "{method} {uri}: {s} {v}");
        v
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

#[tokio::test]
async fn albums_hold_references_in_their_own_order() {
    let t = setup().await;
    let (a, b, c) = (t.id("a.jpg"), t.id("b.jpg"), t.id("c.jpg"));
    // A new album from a selection: one call.
    let lisbon = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Lisbon", "items": [a, b]}),
        )
        .await;
    let lisbon = lisbon["id"].as_str().unwrap().to_string();
    let best = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Best"}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    // A photo in two albums.
    let v = t
        .ok(
            "POST",
            &format!("/v1/collections/{best}/items"),
            json!({"ids": [a, c]}),
        )
        .await;
    assert_eq!(v["added"], 2);
    let v = t
        .ok(
            "POST",
            &format!("/v1/collections/{best}/items"),
            json!({"ids": [a]}),
        )
        .await;
    assert_eq!(
        (v["added"].as_i64(), v["already"].as_i64()),
        (Some(0), Some(1)),
        "idempotent"
    );
    let v = t.get(&format!("/v1/entries/{a}/collections")).await;
    let mut held: Vec<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    held.sort();
    assert_eq!(held, ["Best", "Lisbon"]);

    let list = t.get("/v1/collections").await;
    let card = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == lisbon)
        .unwrap()
        .clone();
    assert_eq!(card["count"], 2);
    assert_eq!(card["mine"], true);
    assert_eq!(card["owner"]["name"], "Ana");
    assert_eq!(card["cover"]["id"], a, "the first item is the cover");

    // Custom order: c goes in before a, then b moves to the front.
    t.ok(
        "POST",
        &format!("/v1/collections/{lisbon}/items"),
        json!({"ids": [c], "before": a}),
    )
    .await;
    assert_eq!(
        names(&t.get(&format!("/v1/collections/{lisbon}/items")).await),
        ["c.jpg", "a.jpg", "b.jpg"]
    );
    t.ok(
        "PATCH",
        &format!("/v1/collections/{lisbon}/items"),
        json!({"ids": [b], "before": c}),
    )
    .await;
    let v = t.get(&format!("/v1/collections/{lisbon}/items")).await;
    assert_eq!(names(&v), ["b.jpg", "c.jpg", "a.jpg"]);
    assert!(v["items"][0]["item"]["position"].is_number());
    // Another order on request.
    assert_eq!(
        names(
            &t.get(&format!("/v1/collections/{lisbon}/items?sort=name"))
                .await
        ),
        ["a.jpg", "b.jpg", "c.jpg"]
    );
    t.ok(
        "PATCH",
        &format!("/v1/collections/{lisbon}/items"),
        json!({"id": a, "caption": "Alfama"}),
    )
    .await;
    let v = t.get(&format!("/v1/collections/{lisbon}/items")).await;
    assert_eq!(v["items"][2]["item"]["caption"], "Alfama");

    // The picker's ticks, and the badge.
    let v = t
        .ok("POST", "/v1/collections/holding", json!({"ids": [a, b]}))
        .await;
    let by: std::collections::HashMap<&str, i64> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["name"].as_str().unwrap(), h["count"].as_i64().unwrap()))
        .collect();
    assert_eq!(by["Lisbon"], 2);
    assert_eq!(by["Best"], 1);
    let best_held = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["name"] == "Best")
        .unwrap();
    assert_eq!(best_held["entries"], json!([a]), "which of them it holds");
    // Several albums at once, in one batch.
    let more = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "More"}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = t
        .ok(
            "POST",
            "/v1/batch",
            json!({"requests": [
                {"method": "POST", "path": format!("/v1/collections/{more}/items"), "body": {"ids": [b]}},
                {"method": "POST", "path": format!("/v1/collections/{best}/items"), "body": {"ids": [b]}},
            ]}),
        )
        .await;
    let statuses: Vec<i64> = v["responses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_i64().unwrap())
        .collect();
    assert_eq!(statuses, [200, 200], "{v}");
    assert_eq!(t.get(&format!("/v1/collections/{more}")).await["count"], 1);
    let v = t.get(&format!("/v1/entries/{a}?include=albums")).await;
    assert_eq!(v["albums"], 2);

    // Removing never touches the file.
    let v = t
        .ok(
            "DELETE",
            &format!("/v1/collections/{lisbon}/items"),
            json!({"ids": [a]}),
        )
        .await;
    assert_eq!(v["removed"], 1);
    t.get(&format!("/v1/entries/{a}")).await;
    assert_eq!(
        names(&t.get(&format!("/v1/collections/{lisbon}/items")).await),
        ["b.jpg", "c.jpg"]
    );

    // Set a cover; the album to the album trash and back.
    let v = t
        .ok(
            "PATCH",
            &format!("/v1/collections/{lisbon}"),
            json!({"cover": c, "name": "Lisboa"}),
        )
        .await;
    assert_eq!(v["cover"]["id"], c);
    assert_eq!(v["name"], "Lisboa");
    let (s, _) = t
        .call("DELETE", &format!("/v1/collections/{lisbon}"), &t.key, None)
        .await;
    assert_eq!(s, 204);
    assert!(
        t.get("/v1/collections").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != lisbon)
    );
    let v = t.get("/v1/collections?trashed=true").await;
    assert_eq!(v["items"][0]["id"], lisbon);
    t.ok(
        "PATCH",
        &format!("/v1/collections/{lisbon}"),
        json!({"trashed": false}),
    )
    .await;
    assert_eq!(
        t.get(&format!("/v1/collections/{lisbon}")).await["count"],
        2
    );

    // A read-only key reads albums, and changes nothing.
    t.get_as(&t.reader, &format!("/v1/collections/{lisbon}/items"))
        .await;
    let (s, _) = t
        .call(
            "POST",
            &format!("/v1/collections/{lisbon}/items"),
            &t.reader,
            Some(json!({"ids": [a]})),
        )
        .await;
    assert_eq!(s, 403);
    // Someone else's album is not there at all.
    let (s, _) = t
        .call("GET", &format!("/v1/collections/{lisbon}"), &t.bob, None)
        .await;
    assert_eq!(s, 404);
    assert!(
        t.get_as(&t.bob, "/v1/collections").await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Folders are not album items.
    let (s, _) = t
        .call(
            "POST",
            &format!("/v1/collections/{lisbon}/items"),
            &t.key,
            Some(json!({"ids": [t.id("Lisbon")]})),
        )
        .await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn annotations_change_field_by_field() {
    let t = setup().await;
    let (a, b, c) = (t.id("a.jpg"), t.id("b.jpg"), t.id("c.jpg"));
    t.ok(
        "PATCH",
        &format!("/v1/entries/{a}/annotations"),
        json!({"rating": 4}),
    )
    .await;
    // Another client sets the label: the rating stays.
    let v = t
        .ok(
            "PATCH",
            &format!("/v1/entries/{a}/annotations"),
            json!({"label": "Green", "keywords": {"add": [["Travel", "Portugal", "Lisbon"]]}}),
        )
        .await;
    assert_eq!(v["rating"], 4);
    assert_eq!(v["label"], "green", "standard labels in lower case");
    assert_eq!(v["keywords"], json!([["Travel", "Portugal", "Lisbon"]]));
    assert!(v["times"]["rating"].is_string() && v["times"]["label"].is_string());
    // If-Match against a stale etag is refused.
    let mut req = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/entries/{a}/annotations"))
        .header(header::AUTHORIZATION, format!("Bearer {}", t.key))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::IF_MATCH, "\"stale\"");
    let r = t
        .router
        .clone()
        .oneshot(
            req.body(Body::from(json!({"rating": 1}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), 412);
    req = Request::builder();
    let _ = req;

    // A selection at once.
    let v = t
        .ok(
            "POST",
            "/v1/annotations",
            json!({"ids": [b, c], "set": {"rating": 2, "flag": "pick"}}),
        )
        .await;
    assert_eq!(v["updated"], 2);
    let v = t
        .get(&format!(
            "/v1/entries?parent={}&include=annotations",
            t.id("Lisbon")
        ))
        .await;
    let a_entry = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == a)
        .unwrap();
    assert_eq!(a_entry["annotations"]["rating"], 4);
    assert_eq!(a_entry["annotations"]["favourite"], false);

    // Filters on listings.
    let v = t.get("/v1/entries?all=true&rating=%3E%3D3").await;
    assert_eq!(names(&v), ["a.jpg"]);
    let v = t.get("/v1/entries?all=true&flag=pick&sort=name").await;
    assert_eq!(names(&v), ["b.jpg", "c.jpg"]);
    let v = t.get("/v1/entries?all=true&keyword=Portugal").await;
    assert_eq!(names(&v), ["a.jpg"], "a keyword includes those under it");

    // Favourites are each person's own, and need only read access.
    t.ok(
        "PATCH",
        &format!("/v1/entries/{c}/annotations"),
        json!({"favourite": true}),
    )
    .await;
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{b}/annotations"),
            &t.reader,
            Some(json!({"favourite": true})),
        )
        .await;
    assert!(s.is_success(), "{s}");
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{b}/annotations"),
            &t.reader,
            Some(json!({"rating": 5})),
        )
        .await;
    assert_eq!(s, 403, "ratings are shared: reading is not enough");
    let v = t.get("/v1/entries?all=true&favourite=true&sort=name").await;
    assert_eq!(names(&v), ["b.jpg", "c.jpg"]);
    assert!(
        names(
            &t.get_as(&t.bob, "/v1/entries?all=true&favourite=true")
                .await
        )
        .is_empty()
    );

    // The keyword tree, with counts of what the caller sees.
    let v = t.get("/v1/keywords").await;
    let names_counts: Vec<(String, i64)> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                k["name"].as_str().unwrap().to_string(),
                k["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert!(names_counts.contains(&("Lisbon".into(), 1)), "{v}");
    assert!(names_counts.contains(&("Travel".into(), 0)), "{v}");
    // A keyword on Bob's private photo is not shown to Ana.
    t.call(
        "PATCH",
        &format!("/v1/entries/{}/annotations", t.id("secret-lisbon.jpg")),
        &t.bob,
        Some(json!({"keywords": [["Surprise"]]})),
    )
    .await;
    assert!(!t.get("/v1/keywords").await.to_string().contains("Surprise"));
    assert!(
        t.get_as(&t.bob, "/v1/keywords")
            .await
            .to_string()
            .contains("Surprise")
    );
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{}/annotations", t.id("secret-lisbon.jpg")),
            &t.key,
            Some(json!({"rating": 1})),
        )
        .await;
    assert_eq!(s, 404, "private through every door");
    // Unknown fields and bad values are refused.
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{a}/annotations"),
            &t.key,
            Some(json!({"stars": 3})),
        )
        .await;
    assert_eq!(s, 400);
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{a}/annotations"),
            &t.key,
            Some(json!({"rating": 6})),
        )
        .await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn smart_albums_and_search_stay_within_what_the_caller_reads() {
    let t = setup().await;
    let (a, b) = (t.id("a.jpg"), t.id("b.jpg"));
    t.ok(
        "POST",
        "/v1/annotations",
        json!({"ids": [a, b], "set": {"rating": 5}}),
    )
    .await;
    // Bob rates his own private photo 5 as well.
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{}/annotations", t.id("secret-lisbon.jpg")),
            &t.bob,
            Some(json!({"rating": 5})),
        )
        .await;
    assert!(s.is_success());
    let smart = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "smart", "name": "Five stars", "rules": "rating:5 taken:2026-10"}),
        )
        .await;
    assert_eq!(smart["count"], 2, "{smart}");
    let id = smart["id"].as_str().unwrap();
    let v = t.get(&format!("/v1/collections/{id}/items")).await;
    assert_eq!(names(&v), ["b.jpg", "a.jpg"], "newest first");
    let (s, v) = t
        .call(
            "POST",
            &format!("/v1/collections/{id}/items"),
            &t.key,
            Some(json!({"ids": [a]})),
        )
        .await;
    assert_eq!(
        (s.as_u16(), v["code"].as_str()),
        (409, Some("smart-collection"))
    );
    let (s, _) = t
        .call(
            "POST",
            "/v1/collections",
            &t.key,
            Some(json!({"kind": "smart", "name": "x", "rules": "colour:red"})),
        )
        .await;
    assert_eq!(s, 400, "rules are checked when saved");

    // Search: bare words match names and paths; Bob's "secret-lisbon.jpg" never shows for Ana.
    let v = t.get("/v1/search?q=lisbon").await;
    let mut n = names(&v);
    n.sort();
    assert_eq!(n, ["Lisbon", "a.jpg", "b.jpg"], "{v}");
    assert_eq!(v["partial"], false);
    let v = t.get_as(&t.bob, "/v1/search?q=lisbon").await;
    assert!(names(&v).contains(&"secret-lisbon.jpg".to_string()));
    assert_eq!(
        names(&t.get("/v1/search?q=taken:2026-10-15").await),
        ["c.jpg"]
    );
    assert_eq!(
        names(
            &t.get("/v1/search?q=rating:5%20-taken:2026-10-12%20kind:image")
                .await
        )
        .len(),
        0
    );
    assert_eq!(
        names(&t.get("/v1/search?q=porto%20kind:image").await),
        ["c.jpg"]
    );
    let (s, _) = t
        .call("GET", "/v1/search?q=camera:X-T5", &t.key, None)
        .await;
    assert_eq!(s, 400);
    // in: an album, noalbum:.
    t.ok(
        "POST",
        "/v1/collections",
        json!({"kind": "album", "name": "Best of 2026", "items": [a]}),
    )
    .await;
    assert_eq!(
        names(&t.get("/v1/search?q=in:%22Best%20of%202026%22").await),
        ["a.jpg"]
    );
    let mut n = names(&t.get("/v1/search?q=noalbum:yes%20kind:image").await);
    n.sort();
    assert_eq!(n, ["b.jpg", "c.jpg"]);
    // Suggestions.
    let v = t.get("/v1/search/suggest?q=lis").await;
    assert!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["type"] == "folder" && s["name"] == "Lisbon"),
        "{v}"
    );
    let v = t.get("/v1/search/suggest?q=best").await;
    assert_eq!(v["items"][0]["query"], "in:\"Best of 2026\"");
}

#[tokio::test]
async fn keeping_one_duplicate_moves_what_was_said_about_the_others() {
    let t = setup().await;
    let a = t.id("a.jpg");
    let porto_folder =
        t.get("/v1/entries?library=lib_nas&path=/2026/Porto").await["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
    let copy = t
        .ok(
            "POST",
            "/v1/entries",
            json!({"parent": porto_folder, "copyOf": a}),
        )
        .await;
    let copy = copy["id"].as_str().unwrap().to_string();
    wirephoto::indexer::settle(&t.app).await.unwrap();
    let album = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Trip", "items": [copy]}),
        )
        .await;
    t.ok(
        "PATCH",
        &format!("/v1/entries/{copy}/annotations"),
        json!({"rating": 3, "keywords": [["Sea"]]}),
    )
    .await;
    let v = t.get("/v1/duplicates").await;
    assert_eq!(v["groups"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["groups"][0]["count"], 2);
    assert!(v["total"]["wasted"].as_i64().unwrap() > 0);
    // Only within what the caller reads: none in Bob's own library, and Ana cannot ask about it.
    assert!(
        t.get_as(&t.bob, "/v1/duplicates?library=lib_bob").await["groups"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let (s, _) = t
        .call("GET", "/v1/duplicates?library=lib_bob", &t.key, None)
        .await;
    assert_eq!(s, 404);
    let v = t
        .ok(
            "POST",
            "/v1/duplicates/keep",
            json!({"keep": a, "trash": [copy]}),
        )
        .await;
    assert_eq!(v["trashed"], 1);
    let items = t
        .get(&format!(
            "/v1/collections/{}/items?include=annotations",
            album["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(
        items["items"][0]["id"], a,
        "the album now holds the one kept"
    );
    assert_eq!(items["items"][0]["annotations"]["rating"], 3);
    assert_eq!(
        items["items"][0]["annotations"]["keywords"],
        json!([["Sea"]])
    );
    assert!(
        t.get("/v1/duplicates").await["groups"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn albums_appear_as_folders_only_to_keys_that_ask() {
    let t = setup().await;
    let a = t.id("a.jpg");
    let album = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Lisbon 2026", "items": [a]}),
        )
        .await;
    let album = album["id"].as_str().unwrap().to_string();
    let smart = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "smart", "name": "All", "rules": "kind:image"}),
        )
        .await;
    let smart = smart["id"].as_str().unwrap().to_string();

    // Not for an ordinary key.
    let libs = t.get("/v1/libraries").await;
    assert!(
        libs.as_array()
            .unwrap()
            .iter()
            .all(|l| l["id"] != "lib_collections")
    );
    let (s, _) = t
        .call("GET", &format!("/v1/entries/{album}"), &t.key, None)
        .await;
    assert_eq!(s, 404);

    let libs = t.get_as(&t.folders, "/v1/libraries").await;
    let virt = libs
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "lib_collections")
        .unwrap();
    assert_eq!(virt["root"], "col_root");
    assert_eq!(virt["virtual"], true);
    let v = t
        .get_as(&t.folders, "/v1/entries?parent=col_root&sort=name")
        .await;
    let mut n = names(&v);
    n.sort();
    assert_eq!(n, ["All", "By date", "Lisbon 2026"]);
    // The By date tree: years, months, days, then the day's real photos.
    let v = t.get_as(&t.folders, "/v1/entries?parent=col_date").await;
    assert_eq!(v["items"][0]["id"], "col_date_2026");
    let v = t
        .get_as(&t.folders, "/v1/entries?parent=col_date_2026")
        .await;
    assert_eq!(v["items"][0]["id"], "col_date_2026-10");
    let v = t
        .get_as(&t.folders, "/v1/entries?parent=col_date_2026-10")
        .await;
    let days: Vec<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(days, ["2026-10-15", "2026-10-12"]);
    assert_eq!(v["items"][1]["counts"]["files"], 2);
    let v = t
        .get_as(&t.folders, "/v1/entries?parent=col_date_2026-10-12")
        .await;
    assert_eq!(names(&v), ["a.jpg", "b.jpg"]);
    let day = t
        .get_as(&t.folders, "/v1/entries/col_date_2026-10-12")
        .await;
    assert_eq!(day["path"], "/By date/2026/2026-10/2026-10-12");
    let (s, v) = t
        .call(
            "POST",
            "/v1/entries",
            &t.folders,
            Some(json!({"parent": "col_date_2026", "copyOf": a})),
        )
        .await;
    assert_eq!(
        (s.as_u16(), v["code"].as_str()),
        (409, Some("read-only-collection"))
    );
    let v = t
        .get_as(&t.folders, "/v1/entries?parent=col_root&sort=name")
        .await;
    assert!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] == "folder" && e["virtual"] == true)
    );
    // The album's children are the real entries.
    let v = t
        .get_as(&t.folders, &format!("/v1/entries?parent={album}&sort=name"))
        .await;
    assert_eq!(v["items"][0]["id"], a);
    assert_eq!(v["items"][0]["library"], "lib_nas");

    // A file put into the album lands in its landing folder and joins it.
    let bytes = jpeg_taken(80, 60, [1, 2, 3], "2026:10:13 12:00:00");
    let r = t
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/v1/entries/{album}/children/new.jpg"))
                .header(header::AUTHORIZATION, format!("Bearer {}", t.folders))
                .body(Body::from(bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    let v = t.get(&format!("/v1/collections/{album}")).await;
    assert_eq!(v["count"], 2);
    let landing = v["landing"].as_str().unwrap().to_string();
    let folder = t.get(&format!("/v1/entries/{landing}")).await;
    assert_eq!(folder["path"], "/Uploads/Lisbon 2026", "{folder}");
    // copyOf adds; no copy is made.
    let c = t.id("c.jpg");
    let (s, v) = t
        .call(
            "POST",
            "/v1/entries",
            &t.folders,
            Some(json!({"parent": album, "copyOf": c})),
        )
        .await;
    assert_eq!(s, 201, "{v}");
    assert_eq!(v["id"], c);
    assert_eq!(t.get(&format!("/v1/collections/{album}")).await["count"], 3);
    // New folder at the root: an album. Rename, trash, restore.
    let (s, v) = t
        .call(
            "POST",
            "/v1/entries",
            &t.folders,
            Some(json!({"parent": "col_root", "kind": "folder", "name": "Porto"})),
        )
        .await;
    assert_eq!(s, 201, "{v}");
    let porto = v["id"].as_str().unwrap().to_string();
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{porto}"),
            &t.folders,
            Some(json!({"name": "Porto 2026"})),
        )
        .await;
    assert_eq!((s.as_u16(), v["name"].as_str()), (200, Some("Porto 2026")));
    let (s, _) = t
        .call("DELETE", &format!("/v1/entries/{porto}"), &t.folders, None)
        .await;
    assert_eq!(s, 204);
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/v1/entries/{porto}"),
            &t.folders,
            Some(json!({"trashed": false})),
        )
        .await;
    assert_eq!(s, 200);
    // A smart album is read-only.
    let (s, v) = t
        .call(
            "POST",
            "/v1/entries",
            &t.folders,
            Some(json!({"parent": smart, "copyOf": c})),
        )
        .await;
    assert_eq!(
        (s.as_u16(), v["code"].as_str()),
        (409, Some("read-only-collection"))
    );
    // Dedup lookups through lib_collections search every library the key reads.
    let sha = t.get(&format!("/v1/entries/{a}")).await["sha256"]
        .as_str()
        .map(str::to_string);
    if let Some(sha) = sha {
        let v = t
            .get_as(
                &t.folders,
                &format!("/v1/entries?library=lib_collections&sha256={sha}"),
            )
            .await;
        assert_eq!(v["items"][0]["id"], a);
    }
    // Upload targets for an album.
    let v = t
        .ok("POST", "/v1/uploads/target", json!({"collection": album}))
        .await;
    assert_eq!(v["folder"], landing);
}

#[tokio::test]
async fn album_and_rating_changes_come_to_those_who_ask_and_may_see() {
    let t = setup().await;
    let a = t.id("a.jpg");
    let since = t.get("/v1/changes").await["next"].as_i64().unwrap();
    let album = t
        .ok(
            "POST",
            "/v1/collections",
            json!({"kind": "album", "name": "Trip", "items": [a]}),
        )
        .await;
    t.ok(
        "PATCH",
        &format!("/v1/entries/{a}/annotations"),
        json!({"rating": 5}),
    )
    .await;
    // Not asked for: gaps in seq only.
    let v = t.get(&format!("/v1/changes?since={since}")).await;
    assert!(v["changes"].as_array().unwrap().is_empty(), "{v}");
    let v = t
        .get(&format!(
            "/v1/changes?since={since}&topics=entries,collections,annotations"
        ))
        .await;
    let ch = v["changes"].as_array().unwrap();
    assert_eq!(ch.len(), 2, "{v}");
    assert_eq!(ch[0]["topic"], "collections");
    assert_eq!(ch[0]["type"], "created");
    assert_eq!(ch[0]["object"]["id"], album["id"]);
    assert_eq!(ch[1]["topic"], "annotations");
    assert_eq!(ch[1]["object"]["entry"], a);
    assert_eq!(ch[1]["object"]["rating"], 5);
    // Bob reads the library, so he sees the rating, but not Ana's album.
    let v = t
        .get_as(
            &t.bob,
            &format!("/v1/changes?since={since}&topics=collections,annotations"),
        )
        .await;
    let topics: Vec<&str> = v["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["topic"].as_str().unwrap())
        .collect();
    assert_eq!(topics, ["annotations"]);
    let (s, _) = t
        .call("GET", "/v1/changes?topics=photos", &t.key, None)
        .await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn an_upload_only_key_writes_into_its_folder_and_learns_nothing() {
    let t = setup().await;
    let porto = t.get("/v1/entries?library=lib_nas&path=/2026/Porto").await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // As the UI's "Phone uploader" makes it (keys are made from a session: here, directly).
    let ana = accounts::by_name(&t.app.state, "ana").unwrap().unwrap();
    let (_, phone) = Keys::create_with(
        &t.app.state,
        "phone",
        NewKey {
            scope: Some(Scope::Read),
            owner: Some(ana.id),
            scopes: vec!["upload".into()],
            upload_to: Some(porto.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    // It reads nothing.
    assert!(
        t.get_as(&phone, "/v1/libraries")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
    for uri in [
        format!("/v1/entries/{}", t.id("a.jpg")),
        format!("/v1/entries?parent={porto}"),
    ] {
        let (s, _) = t.call("GET", &uri, &phone, None).await;
        assert_eq!(s, 404, "{uri}");
    }
    let v = t
        .ok_as(&phone, "POST", "/v1/uploads/target", json!({}))
        .await;
    assert_eq!(v["folder"], porto);
    assert!(v.get("path").is_none());
    // It stores, and is told only that.
    let put = |name: &str, folder: &str, bytes: Vec<u8>| {
        Request::builder()
            .method("PUT")
            .uri(format!("/v1/entries/{folder}/children/{name}"))
            .header(header::AUTHORIZATION, format!("Bearer {phone}"))
            .body(Body::from(bytes))
            .unwrap()
    };
    let bytes = jpeg_taken(40, 30, [5, 6, 7], "2026:11:01 08:00:00");
    for (want, status) in [("created", 201), ("existed", 200)] {
        let r = t
            .router
            .clone()
            .oneshot(put("p.jpg", &porto, bytes.clone()))
            .await
            .unwrap();
        assert_eq!(r.status(), status);
        assert!(r.headers().get(header::LOCATION).is_none());
        let v: Value =
            serde_json::from_slice(&r.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(v, json!({"stored": want}));
    }
    // The owner sees it, stored as the key.
    let v = t
        .get(&format!("/v1/entries?parent={porto}&sort=name"))
        .await;
    assert_eq!(names(&v), ["c.jpg", "p.jpg"]);
    // Anywhere else is not found.
    let r = t
        .router
        .clone()
        .oneshot(put("q.jpg", &t.id("Lisbon"), bytes.clone()))
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    // tus too: the outcome names no entry.
    let b64 = |s: &str| {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(s)
    };
    let other = jpeg_taken(40, 30, [9, 9, 9], "2026:11:01 09:00:00");
    let r = t
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/tus")
                .header(header::AUTHORIZATION, format!("Bearer {phone}"))
                .header("tus-resumable", "1.0.0")
                .header("upload-length", other.len())
                .header(
                    "upload-metadata",
                    format!("parent {},filename {}", b64(&porto), b64("t.jpg")),
                )
                .header(header::CONTENT_TYPE, "application/offset+octet-stream")
                .body(Body::from(other))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    assert_eq!(r.headers()["wirephoto-stored"], "created");
    assert!(r.headers().get("wirephoto-entry").is_none());
}

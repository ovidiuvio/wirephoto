//! The photo views (docs/proposal.md, 6.5, 6.12 and 6.13): the timeline index, listing a day, photo colours and
//! where uploads land.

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
    key: String,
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
    // IFD0: one entry, the Exif IFD at 26.
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x8769u16.to_le_bytes());
    tiff.extend(4u16.to_le_bytes());
    tiff.extend(1u32.to_le_bytes());
    tiff.extend(26u32.to_le_bytes());
    tiff.extend(0u32.to_le_bytes());
    // Exif IFD: DateTimeOriginal at 44.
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
    std::fs::create_dir_all(lib.join("2026/Lisbon")).unwrap();
    std::fs::create_dir_all(lib.join("2026/Porto")).unwrap();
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
        lib.join("2026/undated.jpg"),
        encode(
            &Rgb {
                w: 64,
                h: 64,
                px: vec![90; 64 * 64 * 3],
            },
            Encoder::Turbo,
        )
        .unwrap(),
    )
    .unwrap();
    let config: wirephoto::config::Config = toml::from_str(&format!(
        "data = {:?}\n[decode]\nprogram = {:?}\n[[library]]\nid = 'nas'\nname = 'NAS'\npath = {:?}\nwatch = 'poll'\npoll_seconds = 3600\n",
        dir.path().join("data"),
        env!("CARGO_BIN_EXE_wirephoto"),
        lib
    ))
    .unwrap();
    let (app, router) = wirephoto::build(config).unwrap();
    let (a, l) = (app.clone(), app.libraries()[0].clone());
    tokio::task::spawn_blocking(move || wirephoto::indexer::scan(&a, &l))
        .await
        .unwrap()
        .unwrap();
    wirephoto::indexer::settle(&app).await.unwrap();
    let (_, key) = Keys::create(&app.state, "ui", Scope::Write, None, None).unwrap();
    T {
        _dir: dir,
        app,
        router,
        key,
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
        let status = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
    async fn get(&self, uri: &str) -> Value {
        let (s, v) = self.call("GET", uri, &self.key, None).await;
        assert_eq!(s, 200, "{uri}: {v}");
        v
    }
}

#[tokio::test]
async fn the_timeline_groups_by_the_photos_own_day() {
    let t = setup().await;
    let v = t.get("/v1/timeline?scope=all").await;
    let b = v["buckets"].as_array().unwrap();
    assert_eq!(b.len(), 2, "{v}");
    assert_eq!(b[0]["day"], "2026-10-15", "newest first");
    assert_eq!(b[0]["count"], 1);
    assert_eq!(b[1]["day"], "2026-10-12");
    assert_eq!(b[1]["count"], 2);
    // A landscape and a portrait: the mean of 1.5 and 0.67.
    let aspect = b[1]["aspect"].as_f64().unwrap();
    assert!((aspect - 1.08).abs() < 0.01, "{aspect}");
    assert_eq!(v["undated"], 1);
    assert_eq!(v["unread"], 0);
    // One folder, recursively.
    let porto = t.get("/v1/entries?library=lib_nas&path=/2026/Porto").await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = t.get(&format!("/v1/timeline?scope=folder:{porto}")).await;
    assert_eq!(v["buckets"].as_array().unwrap().len(), 1);
    assert_eq!(v["buckets"][0]["day"], "2026-10-15");
    // The photos of one day, across everything the caller may read.
    let v = t
        .get("/v1/entries?all=true&takenOn=2026-10-12&kind=image,raw,video&sort=-taken")
        .await;
    let names: Vec<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["b.jpg", "a.jpg"]);
    let (s, _) = t
        .call(
            "GET",
            "/v1/entries?all=true&takenOn=12-10-2026",
            &t.key,
            None,
        )
        .await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn every_photo_gets_its_average_colour() {
    let t = setup().await;
    let v = t
        .get("/v1/entries?library=lib_nas&path=/2026/Lisbon/a.jpg")
        .await;
    let c = v["items"][0]["media"]["color"].as_str().expect("a colour");
    let r = u8::from_str_radix(&c[1..3], 16).unwrap();
    let g = u8::from_str_radix(&c[3..5], 16).unwrap();
    assert!(c.starts_with('#') && c.len() == 7, "{c}");
    assert!(r > 150 && g < 90, "a red photo is red: {c}");
}

#[tokio::test]
async fn uploads_land_where_the_server_says() {
    let t = setup().await;
    // Nowhere in particular: Uploads/<today> in the first library the caller may write, made on the way.
    let (s, v) = t
        .call("POST", "/v1/uploads/target", &t.key, Some(json!({})))
        .await;
    assert_eq!(s, 200, "{v}");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert_eq!(v["path"], format!("/Uploads/{today}"));
    // Asked again, the same folder: not a second one.
    let (_, again) = t
        .call("POST", "/v1/uploads/target", &t.key, Some(json!({})))
        .await;
    assert_eq!(again["folder"], v["folder"]);
    // A folder given: that folder.
    let porto =
        t.get("/v1/entries?library=lib_nas&path=/2026/Porto").await["items"][0]["id"].clone();
    let (_, v) = t
        .call(
            "POST",
            "/v1/uploads/target",
            &t.key,
            Some(json!({"folder": porto})),
        )
        .await;
    assert_eq!(v["path"], "/2026/Porto");
    // A read key may not upload anywhere.
    let (_, ro) = Keys::create(&t.app.state, "viewer", Scope::Read, None, None).unwrap();
    let (s, _) = t
        .call(
            "POST",
            "/v1/uploads/target",
            &ro,
            Some(json!({"folder": porto})),
        )
        .await;
    assert_eq!(s, 403);
}

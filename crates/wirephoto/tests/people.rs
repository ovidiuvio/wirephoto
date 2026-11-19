//! Several people, each with their own space (docs/proposal.md, 6.12, 6.14 and 7.2): personal libraries made on
//! a first upload, private through every door, shared with chosen people; invitations; quotas; adding and
//! detaching libraries while the server runs.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use wirephoto::app::App;
use wirephoto::preview::render::{Encoder, Rgb, encode};

struct T {
    dir: tempfile::TempDir,
    app: Arc<App>,
    router: Router,
}

fn jpeg(w: u32, h: u32, shade: u8) -> Vec<u8> {
    encode(
        &Rgb {
            w,
            h,
            px: vec![shade; (w * h * 3) as usize],
        },
        Encoder::Turbo,
    )
    .unwrap()
}

async fn setup() -> T {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("family");
    std::fs::create_dir_all(lib.join("2026")).unwrap();
    std::fs::write(lib.join("2026/a.jpg"), jpeg(64, 48, 100)).unwrap();
    std::fs::create_dir_all(dir.path().join("people")).unwrap();
    let config: wirephoto::config::Config = toml::from_str(&format!(
        "data = {:?}\n[decode]\nprogram = {:?}\n[users]\npersonal_root = {:?}\n[[library]]\nid = 'family'\nname = 'Family'\npath = {:?}\nwatch = 'poll'\npoll_seconds = 3600\n",
        dir.path().join("data"),
        env!("CARGO_BIN_EXE_wirephoto"),
        dir.path().join("people"),
        lib
    ))
    .unwrap();
    let (app, router) = wirephoto::build(config).unwrap();
    let (a, l) = (app.clone(), app.libraries()[0].clone());
    tokio::task::spawn_blocking(move || wirephoto::indexer::scan(&a, &l))
        .await
        .unwrap()
        .unwrap();
    T { dir, app, router }
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn cookie(&self) -> String {
        self.headers
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|c| c.split(';').next())
            .map(String::from)
            .expect("a session cookie")
    }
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

    fn req(&self, method: &str, uri: &str, cookie: &str) -> axum::http::request::Builder {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "nas.local")
            .header(header::ORIGIN, "http://nas.local")
            .header("x-wirephoto", "1");
        if !cookie.is_empty() {
            b = b.header(header::COOKIE, cookie);
        }
        b
    }

    async fn call(&self, method: &str, uri: &str, cookie: &str, body: Option<Value>) -> Res {
        let mut b = self.req(method, uri, cookie);
        let body = match body {
            Some(v) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        self.send(b.body(body).unwrap()).await
    }

    async fn put(&self, folder: &str, name: &str, cookie: &str, bytes: Vec<u8>) -> Res {
        self.send(
            self.req(
                "PUT",
                &format!("/v1/entries/{folder}/children/{name}"),
                cookie,
            )
            .body(Body::from(bytes))
            .unwrap(),
        )
        .await
    }

    async fn owner(&self) -> String {
        let code = wirephoto::accounts::new_setup_code(&self.app.state).unwrap();
        let r = self
            .call(
                "POST",
                "/auth/setup",
                "",
                Some(json!({"code": code, "name": "ovidiu", "password": "a long password"})),
            )
            .await;
        assert_eq!(r.status, 200);
        r.cookie()
    }

    /// A member made by the owner, signed in.
    async fn member(&self, owner: &str, name: &str) -> String {
        let r = self
            .call(
                "POST",
                "/v1/admin/users",
                owner,
                Some(json!({"name": name, "password": "a long password"})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        let r = self
            .call(
                "POST",
                "/auth/login",
                "",
                Some(json!({"name": name, "password": "a long password"})),
            )
            .await;
        assert_eq!(r.status, 200);
        r.cookie()
    }

    /// Uploads a photo where the server says, returning the entry.
    async fn upload(&self, cookie: &str, name: &str, shade: u8) -> Value {
        let target = self
            .call("POST", "/v1/uploads/target", cookie, Some(json!({})))
            .await;
        assert_eq!(
            target.status,
            200,
            "{}",
            String::from_utf8_lossy(&target.body)
        );
        let folder = target.json()["folder"].as_str().unwrap().to_string();
        let r = self.put(&folder, name, cookie, jpeg(80, 60, shade)).await;
        assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
        r.json()
    }

    async fn libraries(&self, cookie: &str) -> Vec<String> {
        self.call("GET", "/v1/libraries", cookie, None)
            .await
            .json()
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_string())
            .collect()
    }
}

#[tokio::test]
async fn a_private_library_is_private_through_every_door() {
    let t = setup().await;
    let owner = t.owner().await;
    let ana = t.member(&owner, "ana").await;
    let bob = t.member(&owner, "bob").await;
    // Ana's first upload makes her personal library, private and hers.
    let photo = t.upload(&ana, "secret.jpg", 30).await;
    let id = photo["id"].as_str().unwrap().to_string();
    assert_eq!(photo["library"], "lib_p-ana");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert_eq!(photo["path"], format!("/Uploads/{today}/secret.jpg"));
    assert!(
        t.dir
            .path()
            .join(format!("people/ana/Uploads/{today}/secret.jpg"))
            .exists()
    );
    let libs = t.libraries(&ana).await;
    assert!(libs.contains(&"lib_p-ana".into()) && libs.contains(&"lib_family".into()));
    let mine = t
        .call("GET", "/v1/libraries/lib_p-ana", &ana, None)
        .await
        .json();
    assert_eq!(mine["visibility"], "private");
    assert_eq!(mine["personal"], true);
    assert_eq!(mine["access"], "write");
    // Neither Bob nor the owner sees any of it.
    let sha = photo["sha256"].as_str().unwrap().to_string();
    for who in [&bob, &owner] {
        assert!(!t.libraries(who).await.contains(&"lib_p-ana".into()));
        assert_eq!(
            t.call("GET", &format!("/v1/entries/{id}"), who, None)
                .await
                .status,
            404
        );
        assert_eq!(
            t.call("GET", "/v1/entries?library=lib_p-ana", who, None)
                .await
                .status,
            404
        );
        let all = t
            .call(
                "GET",
                &format!("/v1/entries?all=true&sha256={sha}"),
                who,
                None,
            )
            .await
            .json();
        assert_eq!(
            all["items"].as_array().unwrap().len(),
            0,
            "no hash lookup across"
        );
        let r = t
            .call("GET", &format!("/v1/entries/{id}/content"), who, None)
            .await;
        assert_eq!(r.status, 404);
        let tl = t
            .call("GET", "/v1/timeline?scope=all", who, None)
            .await
            .json();
        assert_eq!(tl["undated"], 0, "{tl}");
    }
    // Bob cannot even see who it is shared with; admins see that much (metadata, never photos).
    assert_eq!(
        t.call("GET", "/v1/libraries/lib_p-ana/access", &bob, None)
            .await
            .status,
        404
    );
    assert_eq!(
        t.call("GET", "/v1/libraries/lib_p-ana/access", &owner, None)
            .await
            .status,
        200
    );
    // The owner sees that it exists, not what is in it.
    let admin = t
        .call("GET", "/v1/admin/libraries", &owner, None)
        .await
        .json();
    let row = admin["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "lib_p-ana")
        .unwrap()
        .clone();
    assert_eq!(row["browsable"], false);
    // An admin cannot open someone's private library by changing who sees it.
    let r = t
        .call(
            "PUT",
            "/v1/libraries/lib_p-ana/access",
            &owner,
            Some(json!({"visibility": "everyone"})),
        )
        .await;
    assert_eq!(r.status, 404);
    // Bob uploads the same bytes: stored again, not "already there" (that would say Ana has them).
    let target = t
        .call("POST", "/v1/uploads/target", &bob, Some(json!({})))
        .await
        .json();
    let r = t
        .put(
            target["folder"].as_str().unwrap(),
            "same.jpg",
            &bob,
            jpeg(80, 60, 30),
        )
        .await;
    assert_eq!(r.status, 201, "stored, not reported as there");
    assert_eq!(r.json()["library"], "lib_p-bob");
    // Ana shares her library with Bob, reading only.
    let r = t
        .call(
            "PUT",
            "/v1/libraries/lib_p-ana/access",
            &ana,
            Some(json!({"visibility": "people", "people": [{"id": bob_id(&t).await, "access": "read"}]})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(
        t.call("GET", &format!("/v1/entries/{id}"), &bob, None)
            .await
            .status,
        200
    );
    let root = t
        .call("GET", "/v1/libraries/lib_p-ana", &bob, None)
        .await
        .json()["root"]
        .clone();
    let r = t
        .call(
            "POST",
            "/v1/entries",
            &bob,
            Some(json!({"parent": root, "name": "x", "kind": "folder"})),
        )
        .await;
    assert_eq!(r.status, 403, "read only");
    // Still not the owner's.
    assert_eq!(
        t.call("GET", &format!("/v1/entries/{id}"), &owner, None)
            .await
            .status,
        404
    );
}

async fn bob_id(t: &T) -> String {
    t.app
        .state
        .read(|c| Ok(c.query_row("SELECT id FROM users WHERE name = 'bob'", [], |r| r.get(0))?))
        .unwrap()
}

#[tokio::test]
async fn members_read_the_shared_library_unless_allowed_more() {
    let t = setup().await;
    let owner = t.owner().await;
    let ana = t.member(&owner, "ana").await;
    let root = t
        .call("GET", "/v1/libraries/lib_family", &ana, None)
        .await
        .json()["root"]
        .clone();
    assert_eq!(
        t.call("GET", "/v1/libraries/lib_family", &ana, None)
            .await
            .json()["access"],
        "read"
    );
    let mk = json!({"parent": root, "name": "Ana's", "kind": "folder"});
    assert_eq!(
        t.call("POST", "/v1/entries", &ana, Some(mk.clone()))
            .await
            .status,
        403
    );
    let r = t
        .call(
            "PUT",
            "/v1/libraries/lib_family/access",
            &owner,
            Some(json!({"everyoneAccess": "write"})),
        )
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        t.call("POST", "/v1/entries", &ana, Some(mk)).await.status,
        201
    );
    // A member may not say who sees a library that is not theirs.
    let r = t
        .call(
            "PUT",
            "/v1/libraries/lib_family/access",
            &ana,
            Some(json!({"visibility": "private"})),
        )
        .await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn an_invitation_signs_in_once() {
    let t = setup().await;
    let owner = t.owner().await;
    let r = t
        .call(
            "POST",
            "/v1/admin/users",
            &owner,
            Some(json!({"name": "maria", "display": "Maria"})),
        )
        .await;
    let link = r.json()["invite"].as_str().unwrap().to_string();
    let token = link.trim_start_matches("/invite/");
    let r = t
        .call("GET", &format!("/auth/invite/{token}"), "", None)
        .await;
    assert_eq!(r.json()["display"], "Maria");
    let r = t
        .call(
            "POST",
            &format!("/auth/invite/{token}"),
            "",
            Some(json!({"password": "a long password"})),
        )
        .await;
    assert_eq!(r.status, 200);
    let maria = r.cookie();
    assert_eq!(
        t.call("GET", "/auth/me", &maria, None).await.json()["user"]["name"],
        "maria"
    );
    let r = t
        .call(
            "POST",
            &format!("/auth/invite/{token}"),
            "",
            Some(json!({"password": "another one here"})),
        )
        .await;
    assert_eq!(r.status, 404, "used once");
}

#[tokio::test]
async fn quotas_refuse_before_the_bytes_are_kept() {
    let t = setup().await;
    let owner = t.owner().await;
    let ana = t.member(&owner, "ana").await;
    let first = t.upload(&ana, "one.jpg", 10).await;
    let size = first["size"].as_u64().unwrap();
    // Room for nothing more.
    let ana_id: String = t
        .app
        .state
        .read(|c| Ok(c.query_row("SELECT id FROM users WHERE name = 'ana'", [], |r| r.get(0))?))
        .unwrap();
    let r = t
        .call(
            "PATCH",
            &format!("/v1/admin/users/{ana_id}"),
            &owner,
            Some(json!({"quota": size + 10})),
        )
        .await;
    assert_eq!(r.status, 200);
    let folder = first["parent"].as_str().unwrap().to_string();
    let r = t.put(&folder, "two.jpg", &ana, jpeg(80, 60, 200)).await;
    assert_eq!(r.status, 507);
    assert_eq!(r.json()["code"], "quota-exceeded");
    assert!(
        r.json()["detail"].as_str().unwrap().contains("ana"),
        "{}",
        r.json()
    );
    let two = t
        .dir
        .path()
        .join("people/ana")
        .join(first["path"].as_str().unwrap().trim_start_matches('/'))
        .with_file_name("two.jpg");
    assert!(!two.exists(), "nothing kept");
    // The same bytes again cost nothing: "already there" is not refused.
    let r = t.put(&folder, "again.jpg", &ana, jpeg(80, 60, 10)).await;
    assert_eq!(r.status, 200);
    // Usage says so.
    let me = t.call("GET", "/auth/me", &ana, None).await.json();
    assert_eq!(me["usage"]["bytes"].as_u64().unwrap(), size);
    // A library quota too, whoever writes.
    let r = t
        .call(
            "PATCH",
            "/v1/admin/libraries/lib_family",
            &owner,
            Some(json!({"quota": 1})),
        )
        .await;
    assert_eq!(r.status, 200);
    let root = t
        .call("GET", "/v1/libraries/lib_family", &owner, None)
        .await
        .json()["root"]
        .as_str()
        .unwrap()
        .to_string();
    let r = t.put(&root, "big.jpg", &owner, jpeg(80, 60, 99)).await;
    assert_eq!(r.status, 507);
    assert!(r.json()["detail"].as_str().unwrap().contains("Family"));
}

#[tokio::test]
async fn people_leave_without_anything_deleted() {
    let t = setup().await;
    let owner = t.owner().await;
    let bob = t.member(&owner, "bob").await;
    t.upload(&bob, "b.jpg", 70).await;
    let r = t
        .call(
            "POST",
            "/v1/keys",
            &bob,
            Some(json!({"name": "bobs-lith", "scope": "write"})),
        )
        .await;
    let token = r.json()["token"].as_str().unwrap().to_string();
    let id = bob_id(&t).await;
    let r = t
        .call("DELETE", &format!("/v1/admin/users/{id}"), &owner, None)
        .await;
    assert_eq!(r.status, 204);
    // His session and key no longer work; his library is detached, its files where they were.
    assert_eq!(t.call("GET", "/v1/libraries", &bob, None).await.status, 401);
    let r = t
        .send(
            Request::builder()
                .uri("/v1/libraries")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(r.status, 401);
    assert!(t.app.library("lib_p-bob").is_none());
    assert!(t.dir.path().join("people/bob/Uploads").exists());
    // The owner cannot be removed.
    let oid = t.app.owner_id().unwrap();
    assert_eq!(
        t.call("DELETE", &format!("/v1/admin/users/{oid}"), &owner, None)
            .await
            .status,
        403
    );
}

#[tokio::test]
async fn libraries_are_added_and_detached_while_running() {
    let t = setup().await;
    let owner = t.owner().await;
    let path = t.dir.path().join("archive");
    std::fs::create_dir_all(path.join("1998")).unwrap();
    std::fs::write(path.join("1998/x.jpg"), jpeg(40, 30, 120)).unwrap();
    let r = t
        .call(
            "POST",
            "/v1/admin/libraries",
            &owner,
            Some(json!({"id": "archive", "name": "Archive", "path": path})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // Indexed in the background: wait for its root.
    for _ in 0..200 {
        if !t
            .app
            .library("lib_archive")
            .unwrap()
            .root_id
            .read()
            .is_empty()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(t.libraries(&owner).await.contains(&"lib_archive".into()));
    // Inside another library: refused.
    let r = t
        .call(
            "POST",
            "/v1/admin/libraries",
            &owner,
            Some(json!({"id": "nested", "name": "Nested", "path": path.join("1998")})),
        )
        .await;
    assert_eq!(r.status, 409);
    // Renamed in place, then detached: gone from the API, the folder untouched.
    let r = t
        .call(
            "PATCH",
            "/v1/admin/libraries/lib_archive",
            &owner,
            Some(json!({"name": "Old archive"})),
        )
        .await;
    assert_eq!(r.json()["name"], "Old archive");
    assert_eq!(
        t.call("DELETE", "/v1/admin/libraries/lib_archive", &owner, None)
            .await
            .status,
        204
    );
    assert!(!t.libraries(&owner).await.contains(&"lib_archive".into()));
    assert!(path.join("1998/x.jpg").exists());
    // wirephoto.toml's libraries are changed there, not here.
    let r = t
        .call(
            "PATCH",
            "/v1/admin/libraries/lib_family",
            &owner,
            Some(json!({"name": "x"})),
        )
        .await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn an_upload_only_key_is_made_for_a_folder_its_maker_may_write() {
    let t = setup().await;
    let owner = t.owner().await;
    let lib = t.libraries(&owner).await[0].clone();
    let root = t
        .call("GET", &format!("/v1/libraries/{lib}"), &owner, None)
        .await
        .json()["root"]
        .as_str()
        .unwrap()
        .to_string();
    let r = t
        .call(
            "POST",
            "/v1/keys",
            &owner,
            Some(json!({"name": "phone", "scope": "write", "uploadTo": root})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let k = &r.json()["key"];
    assert_eq!(k["scope"], "read", "upload-only keys read nothing");
    assert_eq!(k["uploadTo"], root);
    assert!(
        k["scopes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "upload")
    );
    // A member who may only read that library cannot point a key at it.
    let bob = t.member(&owner, "bob").await;
    let r = t
        .call(
            "POST",
            "/v1/keys",
            &bob,
            Some(json!({"name": "bobs-phone", "uploadTo": root})),
        )
        .await;
    assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
}

#[tokio::test]
async fn sessions_people_storage_and_backups() {
    let t = setup().await;
    let owner = t.owner().await;
    // A second sign-in from elsewhere.
    let r = t
        .call(
            "POST",
            "/auth/login",
            "",
            Some(json!({"name": "ovidiu", "password": "a long password"})),
        )
        .await;
    let other = r.cookie();
    let v = t.call("GET", "/auth/sessions", &owner, None).await.json();
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{v}");
    assert_eq!(items.iter().filter(|s| s["current"] == true).count(), 1);
    let r = t
        .call("POST", "/auth/sessions/end-others", &owner, Some(json!({})))
        .await;
    assert_eq!(r.json()["ended"], 1);
    assert_eq!(
        t.call("GET", "/auth/me", &other, None).await.status,
        401,
        "signed out there"
    );
    assert_eq!(
        t.call("GET", "/auth/me", &owner, None).await.status,
        200,
        "still signed in here"
    );

    // People, for sharing; an admin signs someone out everywhere.
    let bob = t.member(&owner, "bob").await;
    let v = t.call("GET", "/v1/people", &bob, None).await.json();
    let names: Vec<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"ovidiu") && names.contains(&"bob"), "{v}");
    let bob_id = t.call("GET", "/auth/me", &bob, None).await.json()["user"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = t
        .call(
            "GET",
            &format!("/v1/admin/users/{bob_id}/sessions"),
            &owner,
            None,
        )
        .await
        .json();
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/users/{bob_id}/sessions"),
            &bob,
            None
        )
        .await
        .status,
        403
    );
    let r = t
        .call(
            "DELETE",
            &format!("/v1/admin/users/{bob_id}/sessions"),
            &owner,
            None,
        )
        .await;
    assert_eq!(r.json()["ended"], 1);
    assert_eq!(t.call("GET", "/auth/me", &bob, None).await.status, 401);

    // A library's storage, and a rescan.
    let lib = t.libraries(&owner).await[0].clone();
    let v = t
        .call(
            "GET",
            &format!("/v1/admin/libraries/{lib}/storage"),
            &owner,
            None,
        )
        .await
        .json();
    assert!(
        v["byKind"].is_array() && v["byYear"].is_array() && v["trash"]["files"].is_number(),
        "{v}"
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/libraries/{lib}/rescan"),
            &owner,
            Some(json!({}))
        )
        .await
        .status,
        202
    );

    // Backups: made now, listed, downloaded by the owner.
    let r = t
        .call("POST", "/v1/admin/backups", &owner, Some(json!({})))
        .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let name = r.json()["name"].as_str().unwrap().to_string();
    let v = t
        .call("GET", "/v1/admin/backups", &owner, None)
        .await
        .json();
    assert_eq!(v["items"][0]["name"], name);
    let r = t
        .call("GET", &format!("/v1/admin/backups/{name}"), &owner, None)
        .await;
    assert_eq!(r.status, 200);
    assert!(r.body.starts_with(b"SQLite format 3"));
    assert_eq!(
        t.call("GET", "/v1/admin/backups/..%2Fstate.db", &owner, None)
            .await
            .status,
        404
    );
}

//! Shares over HTTP (docs/proposal.md, 6.7 and 7.4).
//!
//! | | |
//! |---|---|
//! | `GET, POST /v1/shares` | Shares the caller made or may manage; make one (`{target, members?, link?}`) |
//! | `PATCH, DELETE /v1/shares/{id}` | Change members and link options; revoke |
//! | `GET /v1/shared` | Collections shared with the caller |
//! | `GET /s/{token}` | The guest page (the UI, with Open Graph tags) |
//! | `GET /v1/s/{token}` | What the link shows: title, count, cover, what is allowed, whether a password is needed |
//! | `POST /v1/s/{token}/unlock` | `{password}`: a cookie for this share, 7 days |
//! | `GET /v1/s/{token}/items` | Items, paged, with share-scoped IDs (`si_…`) and URLs |
//! | `GET /v1/s/{token}/items/{si}/preview/{size}.jpg`, `…/content` | Bytes, signed for the share |
//! | `GET /v1/s/{token}/zip` | Everything as a zip, streamed (when allowed) |
//!
//! Guests never see an entry ID, path, folder, library or person: nothing they hold can be tried elsewhere.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::types::Value;
use serde::Deserialize;
use serde_json::{Value as J, json};
use wirephoto_api::Kind;

use super::auth::{Caller, cookie};
use super::entries::{decode_cursor, encode_cursor};
use super::error::{ApiError, ApiResult};
use crate::app::App;
use crate::audit::RequestInfo;
use crate::collections::{self, ColKind};
use crate::db::{self, ENTRY_COLS, ENTRY_FROM, EntryRow};
use crate::principal::Principal;
use crate::shares::{self, Share, Target};
use crate::{kind, util};

async fn run<T: Send + 'static>(f: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await?
}

#[derive(Deserialize, Default)]
pub struct ListQuery {
    target: Option<String>,
}

pub async fn list(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<J>> {
    run(move || {
        let items = shares::list(&app, &p, q.target.as_deref())?
            .iter()
            .map(|s| shares::to_json(&app, s))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Json(json!({"items": items})))
    })
    .await
}

fn with_url(app: &App, s: &Share, token: Option<String>) -> ApiResult<J> {
    let mut v = shares::to_json(app, s)?;
    if let Some(t) = token {
        // Shown once: only its hash is kept.
        v["url"] = json!(format!("/s/{t}"));
    }
    Ok(v)
}

pub async fn create(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Json(n): Json<shares::NewShare>,
) -> ApiResult<Response> {
    run(move || {
        let (s, token) = shares::create(&app, &p, n)?;
        let mut r = Json(with_url(&app, &s, token)?).into_response();
        *r.status_mut() = StatusCode::CREATED;
        Ok(r)
    })
    .await
}

pub async fn update(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(ch): Json<shares::ShareChange>,
) -> ApiResult<Json<J>> {
    run(move || {
        let (s, token) = shares::update(&app, &p, &id, ch)?;
        Ok(Json(with_url(&app, &s, token)?))
    })
    .await
}

pub async fn revoke(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    run(move || {
        shares::revoke(&app, &p, &id)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// `GET /v1/shared`: collections shared with the caller, with their role and who shared them.
pub async fn shared(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    run(move || {
        let list = shares::shared_with(&app, &p)?;
        let names: std::collections::HashMap<String, String> = crate::accounts::list(&app.state)?
            .into_iter()
            .map(|u| (u.id, u.display))
            .collect();
        let mut items = Vec::new();
        for (c, role, by) in list {
            let mut v = collections::to_json(&app, &p, std::slice::from_ref(&c))?
                .pop()
                .unwrap_or(J::Null);
            v["role"] = json!(role.as_str());
            v["sharedBy"] = json!({"id": by, "name": names.get(&by)});
            items.push(v);
        }
        Ok(Json(json!({"items": items})))
    })
    .await
}

// ---- Guests ----

/// A link opened: the share, and the person whose eyes it sees through.
struct Opened {
    share: Share,
    creator: Principal,
    token: String,
}

fn unlock_cookie_name(s: &Share) -> String {
    format!("wp_share_{}", s.id.trim_start_matches("shr_"))
}

fn unlocked(app: &App, s: &Share, headers: &HeaderMap) -> bool {
    s.password.is_none()
        || cookie(headers, &unlock_cookie_name(s)).is_some_and(|v| {
            app.keys
                .check_mac(&["share-unlock", &s.id, &s.epoch.to_string()], v)
        })
}

fn open(app: &App, token: &str) -> ApiResult<Opened> {
    let share = shares::by_token(app, token)?
        .ok_or_else(|| ApiError::not_found().detail("this link has expired or was turned off"))?;
    let creator = shares::creator(app, &share)?;
    Ok(Opened {
        share,
        creator,
        token: token.to_string(),
    })
}

fn open_unlocked(app: &App, token: &str, headers: &HeaderMap) -> ApiResult<Opened> {
    let o = open(app, token)?;
    if !unlocked(app, &o.share, headers) {
        return Err(ApiError::unauthenticated()
            .code("password-required")
            .detail("this link needs its password"));
    }
    Ok(o)
}

/// What a share reaches, as SQL over `e`: the photos and videos of its album, set, smart album or folder, in
/// what its creator may read.
struct Scope {
    from: String,
    wh: Vec<String>,
    args: Vec<Value>,
    order: &'static str,
    desc: bool,
    caption: &'static str,
    title: String,
    cover: Option<String>,
    /// The cover's focal point, `x,y` in 0–1.
    focus: Option<String>,
}

fn scope(app: &App, o: &Opened) -> ApiResult<Scope> {
    let libs = o.creator.readable();
    if libs.is_empty() {
        return Err(ApiError::not_found());
    }
    let mut wh = vec![
        format!("e.library IN ({})", vec!["?"; libs.len()].join(",")),
        "e.trashed_at IS NULL AND e.missing = 0".to_string(),
        format!(
            "e.kind IN ({}, {}, {})",
            kind::to_i64(Kind::Image),
            kind::to_i64(Kind::Raw),
            kind::to_i64(Kind::Video)
        ),
    ];
    let mut args: Vec<Value> = Vec::new();
    let mut from = ENTRY_FROM.to_string();
    let mut order = "e.sort_taken";
    let mut desc = false;
    let mut caption = "NULL";
    let (title, cover) = match shares::target(app, &o.share, &o.creator)? {
        Target::Collection(c) => {
            match c.kind {
                ColKind::Album => {
                    from = format!(
                        "{ENTRY_FROM} JOIN st.collection_items ci ON ci.entry = e.id AND ci.collection = ?"
                    );
                    args.push(c.id.clone().into());
                    order = "ci.position";
                    caption = "ci.caption";
                }
                ColKind::Set => {
                    wh.push(
                        "e.id IN (SELECT entry FROM st.collection_items WHERE collection IN \
                         (SELECT id FROM st.collections WHERE parent = ? AND kind = 'album' AND trashed_at IS NULL))"
                            .into(),
                    );
                }
                ColKind::Smart => {
                    desc = true;
                }
            }
            args.extend(libs.iter().cloned().map(Value::Text));
            if c.kind == ColKind::Set {
                args.push(c.id.clone().into());
            }
            if c.kind == ColKind::Smart {
                let f = collections::smart_filter(app, &o.creator, &c, &libs)?;
                wh.extend(f.wh);
                args.extend(f.args);
            }
            (c.name.clone(), (c.cover.clone(), c.cover_focus.clone()))
        }
        Target::Folder(row) => {
            args.extend(libs.iter().cloned().map(Value::Text));
            wh.push("e.library = ?".into());
            args.push(row.library.clone().into());
            if !row.path.is_empty() {
                let pre = format!("{}/", row.path);
                wh.push("substr(e.path, 1, ?) = ?".into());
                args.push((pre.len() as i64).into());
                args.push(pre.into());
            }
            (row.name.clone(), (None, None))
        }
    };
    let (cover, focus) = cover;
    Ok(Scope {
        from,
        wh,
        args,
        order,
        desc,
        caption,
        title: o.share.title.clone().unwrap_or(title),
        cover,
        focus,
    })
}

/// A share-scoped item ID: the entry's row number, masked per share, with a MAC so none can be made up.
fn si_of(app: &App, share: &str, rowid: i64) -> String {
    let mask = mask(app, share);
    let body = util::b64url(&((rowid as u64) ^ mask).to_le_bytes());
    let tag = app.keys.mac_of(&["si", share, &rowid.to_string()]);
    format!("si_{body}{}", &tag[..10])
}

fn mask(app: &App, share: &str) -> u64 {
    let m = util::b64url_decode(&app.keys.mac_of(&["si-mask", share])).unwrap_or_default();
    let mut b = [0u8; 8];
    for (i, x) in m.iter().take(8).enumerate() {
        b[i] = *x;
    }
    u64::from_le_bytes(b)
}

fn rowid_of(app: &App, share: &str, si: &str) -> Option<i64> {
    let s = si.strip_prefix("si_")?;
    if s.len() != 21 {
        return None;
    }
    let (body, tag) = s.split_at(11);
    let bytes: [u8; 8] = util::b64url_decode(body)?.try_into().ok()?;
    let rowid = (u64::from_le_bytes(bytes) ^ mask(app, share)) as i64;
    let want = app.keys.mac_of(&["si", share, &rowid.to_string()]);
    (want[..10] == *tag).then_some(rowid)
}

fn sig(app: &App, s: &Share, si: &str) -> String {
    app.keys.mac_of(&["share", &s.id, &s.epoch.to_string(), si])
}

/// The entry an `si` names, if the share still reaches it.
fn item(app: &App, o: &Opened, si: &str, sig_given: Option<&str>) -> ApiResult<EntryRow> {
    let ok = sig_given.is_some_and(|g| {
        app.keys
            .check_mac(&["share", &o.share.id, &o.share.epoch.to_string(), si], g)
    });
    if !ok {
        return Err(ApiError::not_found());
    }
    let rowid = rowid_of(app, &o.share.id, si).ok_or_else(ApiError::not_found)?;
    let sc = scope(app, o)?;
    let mut args = sc.args.clone();
    args.push(rowid.into());
    let sql = format!(
        "SELECT {ENTRY_COLS} FROM {} WHERE {} AND e.rowid = ? LIMIT 1",
        sc.from,
        sc.wh.join(" AND ")
    );
    app.db
        .read(|c| {
            Ok(rusqlite::OptionalExtension::optional(c.query_row(
                &sql,
                rusqlite::params_from_iter(args.iter()),
                EntryRow::from_row,
            ))?)
        })?
        .ok_or_else(ApiError::not_found)
}

fn item_json(app: &App, o: &Opened, row: &EntryRow, caption: Option<String>) -> J {
    let s = &o.share;
    let si = si_of(app, &s.id, row.rowid);
    let sg = sig(app, s, &si);
    let base = format!("/v1/s/{}/items/{si}", o.token);
    let mut v = json!({
        "id": si,
        "kind": row.kind,
        "width": row.width,
        "height": row.height,
        "orientation": row.orientation,
        "color": row.color.clone().filter(|c| !c.is_empty()),
        "duration": row.duration,
        "preview": row.previewable.then(|| format!("{base}/preview/{{size}}.jpg?v={}&sig={sg}", row.preview_version())),
    });
    if s.allows("dates") {
        v["taken"] = json!(row.taken);
    }
    if s.allows("captions") {
        v["caption"] = json!(caption);
    }
    if s.allows("originals") {
        v["name"] = json!(row.name);
        v["size"] = json!(row.size);
        v["content"] = json!(format!("{base}/content?sig={sg}"));
    }
    v
}

/// `GET /v1/s/{token}`.
pub async fn guest_info(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<J>> {
    run(move || {
        let o = open(&app, &token)?;
        if !unlocked(&app, &o.share, &headers) {
            return Ok(Json(json!({"password": true, "locked": true})));
        }
        let sc = scope(&app, &o)?;
        let count: i64 = app.db.read(|c| {
            Ok(c.query_row(
                &format!(
                    "SELECT COUNT(*) FROM {} WHERE {}",
                    sc.from,
                    sc.wh.join(" AND ")
                ),
                rusqlite::params_from_iter(sc.args.iter()),
                |r| r.get(0),
            )?)
        })?;
        let cover = cover(&app, &o, &sc)?;
        shares::count(&app, &o.share.id, "view");
        let s = &o.share;
        Ok(Json(json!({
            "title": sc.title,
            "count": count,
            "cover": cover,
            "allow": s.allow,
            "maxPreview": s.max_preview,
            "expires": s.expires.map(|e| util::rfc3339_ns(e.saturating_mul(1_000_000_000))),
            "password": s.password.is_some(),
            "locked": false,
        })))
    })
    .await
}

fn cover(app: &App, o: &Opened, sc: &Scope) -> ApiResult<Option<J>> {
    let mut args = sc.args.clone();
    let mut pick = String::from("(e.rowid < 0)");
    if let Some(cv) = &sc.cover {
        pick = "(e.id = ?)".into();
        args.push(cv.clone().into());
    }
    let row = app.db.read(|c| {
        Ok(rusqlite::OptionalExtension::optional(c.query_row(
            &format!(
                "SELECT {ENTRY_COLS} FROM {} WHERE {} AND e.previewable = 1 ORDER BY {pick} DESC, {} {} LIMIT 1",
                sc.from,
                sc.wh.join(" AND "),
                sc.order,
                if sc.desc { "DESC" } else { "ASC" }
            ),
            rusqlite::params_from_iter(args.iter()),
            EntryRow::from_row,
        ))?)
    })?;
    Ok(row.map(|r| {
        let mut v = item_json(app, o, &r, None);
        // The focal point is the album's chosen cover's: it does not apply to a first item standing in for it.
        if sc.cover.as_deref() == Some(r.id.as_str()) {
            v["focus"] = json!(sc.focus);
        }
        v
    }))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ItemsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
}

/// `GET /v1/s/{token}/items`.
pub async fn guest_items(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    Query(q): Query<ItemsQuery>,
    headers: HeaderMap,
) -> ApiResult<Json<J>> {
    run(move || {
        let o = open_unlocked(&app, &token, &headers)?;
        let sc = scope(&app, &o)?;
        let limit = q.limit.unwrap_or(100).clamp(1, 500);
        let mut wh = sc.wh.clone();
        let mut args = sc.args.clone();
        if let Some(c) = &q.cursor {
            let (v, rowid) = decode_cursor(c).ok_or_else(|| ApiError::invalid("bad cursor"))?;
            wh.push(format!("({}, e.rowid) {} (?, ?)", sc.order, if sc.desc { "<" } else { ">" }));
            args.push(v);
            args.push(rowid.into());
        }
        let dir = if sc.desc { "DESC" } else { "ASC" };
        let sql = format!(
            "SELECT {ENTRY_COLS}, {order}, COALESCE({cap}, (SELECT a.caption FROM st.annotations a WHERE a.entry = e.id))
             FROM {from} WHERE {wh} ORDER BY {order} {dir}, e.rowid {dir} LIMIT {n}",
            order = sc.order,
            cap = sc.caption,
            from = sc.from,
            wh = wh.join(" AND "),
            n = limit + 1
        );
        let mut rows: Vec<(EntryRow, Value, Option<String>)> = app.db.read(|c| {
            let mut st = c.prepare(&sql)?;
            let rows = st
                .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                    Ok((
                        EntryRow::from_row(r)?,
                        r.get::<_, Value>(db::ENTRY_COL_COUNT)?,
                        r.get::<_, Option<String>>(db::ENTRY_COL_COUNT + 1)?,
                    ))
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })?;
        let next = if rows.len() > limit as usize {
            rows.truncate(limit as usize);
            rows.last().map(|(r, v, _)| encode_cursor(v, r.rowid))
        } else {
            None
        };
        let items: Vec<J> = rows
            .into_iter()
            .map(|(r, _, cap)| item_json(&app, &o, &r, cap))
            .collect();
        Ok(Json(json!({"items": items, "next": next})))
    })
    .await
}

#[derive(Deserialize, Default)]
pub struct SigQuery {
    sig: Option<String>,
    v: Option<String>,
}

/// `GET /v1/s/{token}/items/{si}/preview/{size}.jpg`: up to the share's largest preview.
pub async fn guest_preview(
    State(app): State<Arc<App>>,
    Path((token, si, file)): Path<(String, String, String)>,
    Query(q): Query<SigQuery>,
) -> ApiResult<Response> {
    let size = super::bytes::parse_size(&file)?;
    let a = app.clone();
    let sg = q.sig.clone();
    let row = run(move || {
        let o = open(&a, &token)?;
        if size > o.share.max_preview {
            return Err(ApiError::not_found().detail(format!(
                "previews here are up to {} px",
                o.share.max_preview
            )));
        }
        item(&a, &o, &si, sg.as_deref())
    })
    .await?;
    if !row.previewable {
        return Err(ApiError::unsupported_media());
    }
    let immutable = q.v.as_deref() == Some(row.preview_version().as_str());
    super::bytes::send_preview(&app, &row, size, false, immutable).await
}

/// `GET /v1/s/{token}/items/{si}/content`: the original, when the share allows originals.
pub async fn guest_content(
    State(app): State<Arc<App>>,
    Path((token, si)): Path<(String, String)>,
    Query(q): Query<SigQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let a = app.clone();
    let sg = q.sig.clone();
    let ranged = headers.contains_key(header::RANGE);
    let row = run(move || {
        let o = open(&a, &token)?;
        if !o.share.allows("originals") {
            return Err(ApiError::forbidden("this link shows previews only"));
        }
        let row = item(&a, &o, &si, sg.as_deref())?;
        if !ranged {
            shares::count(&a, &o.share.id, "download");
        }
        Ok(row)
    })
    .await?;
    // Ranges pass through, so a shared video can be scrubbed.
    let mut r = super::bytes::send_content(&app, &row, &headers).await?;
    let name = percent_encoding::utf8_percent_encode(&row.name, percent_encoding::NON_ALPHANUMERIC)
        .to_string();
    if let Ok(v) = HeaderValue::from_str(&format!("inline; filename*=UTF-8''{name}")) {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unlock {
    password: String,
}

/// `POST /v1/s/{token}/unlock`: `{password}` → a cookie for this share. Throttled per address, as sign-in is.
pub async fn unlock(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    info: Option<axum::Extension<RequestInfo>>,
    headers: HeaderMap,
    Json(b): Json<Unlock>,
) -> ApiResult<Response> {
    let ip = info.as_ref().and_then(|i| i.client);
    if let Some(wait) = app.throttle.wait(ip) {
        return Err(ApiError::too_many(wait));
    }
    let a = app.clone();
    let o = run(move || open(&a, &token)).await?;
    let Some(hash) = o.share.password.clone() else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let ok =
        tokio::task::spawn_blocking(move || crate::accounts::check_password(&hash, &b.password))
            .await?;
    if !ok {
        app.throttle.failed(ip);
        return Err(ApiError::unauthenticated().detail("that is not the link's password"));
    }
    app.throttle.succeeded(ip);
    let mac = app
        .keys
        .mac_of(&["share-unlock", &o.share.id, &o.share.epoch.to_string()]);
    let secure = if super::account::https(&app, &headers, info.as_ref().map(|i| &i.0)) {
        "; Secure"
    } else {
        ""
    };
    let c = format!(
        "{}={mac}; Path=/; HttpOnly; SameSite=Lax; Max-Age=604800{secure}",
        unlock_cookie_name(&o.share)
    );
    let mut r = StatusCode::NO_CONTENT.into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&c).map_err(|_| ApiError::internal())?,
    );
    Ok(r)
}

/// Zips in progress, one per share and address.
static ZIPPING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

struct Slot(String);

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut z) = ZIPPING.lock()
            && let Some(set) = z.as_mut()
        {
            set.remove(&self.0);
        }
    }
}

/// `GET /v1/s/{token}/zip`: everything, stored, streamed; one at a time per share and address.
pub async fn guest_zip(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    info: Option<axum::Extension<RequestInfo>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let a = app.clone();
    let (o, rows, title) = run(move || {
        let o = open_unlocked(&a, &token, &headers)?;
        if !o.share.allows("zip") {
            return Err(ApiError::forbidden(
                "this link does not offer a download of everything",
            ));
        }
        let sc = scope(&a, &o)?;
        let dir = if sc.desc { "DESC" } else { "ASC" };
        let rows: Vec<EntryRow> = a.db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {ENTRY_COLS} FROM {} WHERE {} ORDER BY {} {dir}, e.rowid {dir} LIMIT 20000",
                sc.from,
                sc.wh.join(" AND "),
                sc.order
            ))?;
            let rows = st
                .query_map(
                    rusqlite::params_from_iter(sc.args.iter()),
                    EntryRow::from_row,
                )?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })?;
        let title = sc.title.clone();
        Ok((o, rows, title))
    })
    .await?;
    let who = format!(
        "{}|{}",
        o.share.id,
        info.as_ref()
            .and_then(|i| i.client)
            .map(|i| i.to_string())
            .unwrap_or_default()
    );
    {
        let mut z = ZIPPING.lock().map_err(|_| ApiError::internal())?;
        let set = z.get_or_insert_with(HashSet::new);
        if !set.insert(who.clone()) {
            return Err(ApiError::too_many(std::time::Duration::from_secs(30))
                .detail("a download of this album is already running from here"));
        }
    }
    let slot = Slot(who);
    shares::count(&app, &o.share.id, "download");
    let names = crate::zipstream::unique_names(rows.iter().map(|r| r.name.clone()));
    let mut files = Vec::new();
    for (r, name) in rows.iter().zip(names) {
        let Some(lib) = app.library(&r.library) else {
            continue;
        };
        files.push(crate::zipstream::ZipFile {
            name,
            lib,
            path: r.path.clone(),
            size: r.size,
            mtime_ns: r.mtime_ns,
        });
    }
    let len = crate::zipstream::length(&files);
    let file_name: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let disp = format!(
        "attachment; filename*=UTF-8''{}.zip",
        percent_encoding::utf8_percent_encode(file_name.trim(), percent_encoding::NON_ALPHANUMERIC)
    );
    let mut r = Response::new(crate::zipstream::stream(files, slot));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    if let Ok(v) = HeaderValue::from_str(&disp) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `GET /s/{token}`: the UI's page, with Open Graph tags when the link is open (none behind a password).
pub async fn guest_page(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> Response {
    let a = app.clone();
    let host = super::auth::request_host(&headers, &uri);
    let head = tokio::task::spawn_blocking(move || -> ApiResult<String> {
        let o = open(&a, &token)?;
        if o.share.password.is_some() {
            return Ok("<meta name=\"robots\" content=\"noindex\">".into());
        }
        let sc = scope(&a, &o)?;
        let base = a
            .live()
            .public_url
            .clone()
            .unwrap_or_else(|| format!("{}://{host}", if a.config.tls.is_some() { "https" } else { "http" }));
        let base = base.trim_end_matches('/');
        let mut head = format!(
            "<meta name=\"robots\" content=\"noindex\"><meta property=\"og:type\" content=\"website\">\
             <meta property=\"og:title\" content=\"{}\">",
            escape(&sc.title)
        );
        if let Some(c) = cover(&a, &o, &sc)?
            && let Some(p) = c["preview"].as_str()
        {
            let url = format!("{base}{}", p.replace("{size}", &o.share.max_preview.min(1280).to_string()));
            head.push_str(&format!("<meta property=\"og:image\" content=\"{}\">", escape(&url)));
        }
        Ok(head)
    })
    .await;
    let head = match head {
        Ok(Ok(h)) => h,
        _ => "<meta name=\"robots\" content=\"noindex\">".into(),
    };
    super::ui::page_with_head(&head)
}

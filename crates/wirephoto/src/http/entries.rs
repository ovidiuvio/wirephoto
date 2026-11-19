//! Reading entries: one, or a page of a list (api.md section 4).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use rusqlite::types::Value;
use serde::Deserialize;
use wirephoto_api::{Counts, Entry, Kind, Media, Page, Urls};

use super::auth::Caller;
use super::error::{ApiError, ApiResult};
use crate::app::App;
use crate::db::{self, ENTRY_COLS, ENTRY_FROM, EntryRow};
use crate::principal::Principal;
use crate::{kind, util};

pub const PAGE_DEFAULT: u32 = 200;
pub const PAGE_MAX: u32 = 1000;

/// An entry as the API shows it to `key`.
pub fn to_api(
    app: &App,
    c: &rusqlite::Connection,
    row: &EntryRow,
    key: &Principal,
) -> rusqlite::Result<Entry> {
    let is_file = row.kind != Kind::Folder;
    let media = if matches!(row.kind, Kind::Image | Kind::Raw | Kind::Video)
        && row.media_state == db::MEDIA_DONE
    {
        let m = Media {
            width: row.width,
            height: row.height,
            orientation: row.orientation,
            taken: row.taken.clone(),
            duration: row.duration,
            color: row.color.clone().filter(|c| !c.is_empty()),
        };
        (m.width.is_some() || m.taken.is_some() || m.duration.is_some()).then_some(m)
    } else {
        None
    };
    let urls = is_file.then(|| {
        let sig = key.sign(&app.keys, &row.id);
        Urls {
            content: Some(format!("/v1/entries/{}/content?sig={sig}", row.id)),
            preview: row.previewable.then(|| {
                format!(
                    "/v1/entries/{}/preview/{{size}}.jpg?v={}&sig={sig}",
                    row.id,
                    row.preview_version()
                )
            }),
        }
    });
    let counts = if is_file {
        None
    } else {
        Some(db::counts(c, row.rowid)?).map(|(folders, files)| Counts { folders, files })
    };
    Ok(Entry {
        id: row.id.clone(),
        library: row.library.clone(),
        parent: row.parent_id.clone(),
        kind: row.kind,
        name: row.name.clone(),
        path: format!("/{}", row.path),
        mime: if is_file { row.mime.clone() } else { None },
        size: is_file.then_some(row.size),
        modified: util::rfc3339_ns(row.mtime_ns),
        etag: row.etag(),
        sha256: row.sha256.as_ref().map(hex::encode),
        media,
        trashed: row.is_trashed().then_some(true),
        urls,
        counts,
        is_virtual: None,
        annotations: None,
        albums: None,
        item: None,
    })
}

pub fn etag_header(etag: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("\"{etag}\"")).unwrap_or(HeaderValue::from_static("\"\""))
}

/// An entry response with its `ETag`.
pub fn entry_response(e: Entry) -> Response {
    let tag = etag_header(&e.etag);
    let mut r = Json(e).into_response();
    r.headers_mut().insert(header::ETAG, tag);
    r
}

/// The entry, if it exists and the key may see its library.
pub fn load(c: &rusqlite::Connection, key: &Principal, id: &str) -> ApiResult<EntryRow> {
    let row = db::entry_by_id(c, id)?.ok_or_else(ApiError::not_found)?;
    if !key.may_use(&row.library) {
        // An album shared with them reaches it, whatever library holds it (docs/proposal.md, 4 and 6.7).
        if let Some(me) = &key.person.id
            && key.key.as_ref().is_none_or(|k| k.libraries.is_none())
            && crate::shares::reaches(c, me, &row.id)?
        {
            return Ok(row);
        }
        // Or a smart album shared with them matches it, as its owner sees it.
        for sm in &key.smart {
            let mut args = vec![rusqlite::types::Value::Text(row.id.clone())];
            args.extend(sm.args.iter().cloned());
            let hit = rusqlite::OptionalExtension::optional(c.query_row(
                &format!("SELECT 1 FROM entries e WHERE e.id = ? AND {}", sm.sql),
                rusqlite::params_from_iter(args.iter()),
                |_| Ok(()),
            ))?;
            if hit.is_some() {
                return Ok(row);
            }
        }
        return Err(ApiError::not_found());
    }
    Ok(row)
}

pub async fn get_entry(
    State(app): State<Arc<App>>,
    Caller(key): Caller,
    Path(id): Path<String>,
    Query(q): Query<IncludeQuery>,
) -> ApiResult<Response> {
    let a = app.clone();
    let e = tokio::task::spawn_blocking(move || -> ApiResult<Entry> {
        if crate::http::albumfolders::is_virtual(&id) {
            return crate::http::albumfolders::get(&a, &key, &id);
        }
        let mut e =
            a.db.read(|c| Ok(load(c, &key, &id).and_then(|row| Ok(to_api(&a, c, &row, &key)?))))
                .map_err(ApiError::from)??;
        decorate(&a, &key, std::slice::from_mut(&mut e), q.include.as_deref())?;
        Ok(e)
    })
    .await??;
    Ok(entry_response(e))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListQuery {
    parent: Option<String>,
    recursive: Option<bool>,
    library: Option<String>,
    /// Every library the caller may read (the timeline's "Everything").
    all: Option<bool>,
    /// Photos taken on this day, on their own clock (`YYYY-MM-DD`; docs/proposal.md, 6.5); `none`: those with
    /// no capture time (the timeline's undated group).
    taken_on: Option<String>,
    path: Option<String>,
    kind: Option<String>,
    taken_after: Option<String>,
    taken_before: Option<String>,
    sha256: Option<String>,
    size: Option<u64>,
    duplicates: Option<bool>,
    trashed: Option<bool>,
    sort: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
    /// `annotations`, `albums` (comma-separated): extra fields (docs/proposal.md, 6.3 and 6.13).
    include: Option<String>,
    /// The query language (6.6) and the annotation filters (6.3).
    q: Option<String>,
    rating: Option<String>,
    flag: Option<String>,
    label: Option<String>,
    keyword: Option<String>,
    favourite: Option<bool>,
    /// Searches stop here and answer with what they have (6.6).
    #[serde(skip)]
    deadline: Option<std::time::Instant>,
}

impl ListQuery {
    fn filters(&self) -> crate::search::Filters {
        crate::search::Filters {
            q: self.q.clone(),
            rating: self.rating.clone(),
            flag: self.flag.clone(),
            label: self.label.clone(),
            keyword: self.keyword.clone(),
            favourite: self.favourite,
        }
    }
}

/// Adds what `include` asks for: `annotations`, `albums`.
pub fn decorate(
    app: &App,
    p: &Principal,
    entries: &mut [Entry],
    include: Option<&str>,
) -> ApiResult<()> {
    let Some(inc) = include else { return Ok(()) };
    let wants: Vec<&str> = inc
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    for w in &wants {
        if !matches!(*w, "annotations" | "albums") {
            return Err(ApiError::invalid(format!(
                "include takes annotations, albums; not {w}"
            )));
        }
    }
    let ids: Vec<String> = entries
        .iter()
        .filter(|e| e.kind != Kind::Folder && e.is_virtual.is_none())
        .map(|e| e.id.clone())
        .collect();
    if wants.contains(&"annotations") {
        let mut a = crate::annotations::for_entries(app, p, &ids)?;
        for e in entries.iter_mut() {
            e.annotations = a.remove(&e.id);
        }
    }
    if wants.contains(&"albums") {
        let n = crate::collections::album_counts(app, p, &ids)?;
        for e in entries.iter_mut() {
            if e.kind != Kind::Folder {
                e.albums = Some(n.get(&e.id).copied().unwrap_or(0));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
pub struct IncludeQuery {
    include: Option<String>,
}

fn parse_time(s: &str) -> ApiResult<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .map_err(|_| ApiError::invalid(format!("not an RFC 3339 time: {s}")))
}

fn parse_sha(s: &str) -> ApiResult<Vec<u8>> {
    hex::decode(s)
        .ok()
        .filter(|b| b.len() == 32)
        .ok_or_else(|| ApiError::invalid("sha256 is 64 hex characters"))
}

pub async fn list_entries(
    State(app): State<Arc<App>>,
    Caller(key): Caller,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Page<Entry>>> {
    let a = app.clone();
    let page = tokio::task::spawn_blocking(move || {
        if let Some(page) = crate::http::albumfolders::list(
            &a,
            &key,
            &q.parent,
            &q.library,
            q.sha256.as_deref(),
            q.size,
            q.sort.as_deref(),
            q.limit,
            q.cursor.as_deref(),
        )? {
            return Ok(page);
        }
        let include = q.include.clone();
        let mut page = list(&a, &key, q)?;
        decorate(&a, &key, &mut page.items, include.as_deref())?;
        Ok::<_, ApiError>(page)
    })
    .await??;
    Ok(Json(page))
}

fn list(app: &Arc<App>, key: &Principal, q: ListQuery) -> ApiResult<Page<Entry>> {
    let limit = q.limit.unwrap_or(PAGE_DEFAULT);
    if !(1..=PAGE_MAX).contains(&limit) {
        return Err(ApiError::invalid(format!("limit is 1 to {PAGE_MAX}")));
    }
    let mut wh: Vec<String> = vec!["e.missing = 0".into()];
    let mut args: Vec<Value> = Vec::new();

    // Scope: exactly one of parent / library / all.
    if q.all.unwrap_or(false) {
        if q.parent.is_some() || q.library.is_some() {
            return Err(ApiError::invalid(
                "give exactly one of parent, library or all",
            ));
        }
        let libs: Vec<String> = app
            .libraries()
            .iter()
            .filter(|l| key.may_use(&l.api_id))
            .map(|l| l.api_id.clone())
            .collect();
        if libs.is_empty() {
            return Ok(Page {
                items: vec![],
                next: None,
            });
        }
        wh.push(format!(
            "e.library IN ({})",
            vec!["?"; libs.len()].join(",")
        ));
        args.extend(libs.into_iter().map(Value::Text));
    } else {
        match (&q.parent, &q.library) {
            (Some(pid), None) => {
                let parent = app.db.read(|c| Ok(load(c, key, pid)))??;
                if parent.kind != Kind::Folder {
                    return Err(ApiError::invalid("parent is not a folder"));
                }
                if q.recursive.unwrap_or(false) {
                    wh.push("e.library = ?".into());
                    args.push(Value::Text(parent.library.clone()));
                    if parent.path.is_empty() {
                        wh.push("e.path != ''".into());
                    } else {
                        wh.push("substr(e.path, 1, ?) = ?".into());
                        let prefix = format!("{}/", parent.path);
                        args.push(Value::Integer(prefix.len() as i64));
                        args.push(Value::Text(prefix));
                    }
                } else {
                    wh.push("e.parent = ?".into());
                    args.push(Value::Integer(parent.rowid));
                }
            }
            (None, Some(lib)) => {
                if app.library(lib).is_none() || !key.may_use(lib) {
                    return Err(ApiError::not_found());
                }
                wh.push("e.library = ?".into());
                args.push(Value::Text(lib.clone()));
                if let Some(p) = &q.path {
                    wh.push("e.path = ?".into());
                    args.push(Value::Text(
                        p.trim_start_matches('/').trim_end_matches('/').to_string(),
                    ));
                }
            }
            _ => {
                return Err(ApiError::invalid(
                    "give exactly one of parent, library or all",
                ));
            }
        }
    }
    {
        let readable = key.readable();
        let f = q.filters().compile(app, key, &readable)?;
        if f.trashed && !q.trashed.unwrap_or(false) {
            // trashed:yes in q lists what is in the trash, as trashed=true does.
            wh.extend(f.wh);
            args.extend(f.args);
            return list_rest(app, key, q, wh, args, true);
        }
        wh.extend(f.wh);
        args.extend(f.args);
    }
    list_rest(app, key, q, wh, args, false)
}

fn list_rest(
    app: &Arc<App>,
    key: &Principal,
    q: ListQuery,
    mut wh: Vec<String>,
    mut args: Vec<Value>,
    in_trash: bool,
) -> ApiResult<Page<Entry>> {
    let limit = q.limit.unwrap_or(PAGE_DEFAULT);
    if q.taken_on.as_deref() == Some("none") {
        // The timeline's "No date" group: photos read, with no capture time.
        wh.push(format!(
            "e.taken IS NULL AND e.media_state = {}",
            db::MEDIA_DONE
        ));
    } else if let Some(day) = &q.taken_on {
        let ok = day.len() == 10 && chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok();
        if !ok {
            return Err(ApiError::invalid(format!(
                "takenOn is a day, like 2026-10-12, not {day:?}"
            )));
        }
        wh.push("e.taken_date = ?".into());
        args.push(Value::Text(day.clone()));
    }
    if q.path.is_some() && q.library.is_none() {
        return Err(ApiError::invalid("path needs library"));
    }
    if in_trash {
        // Anything in the trash the query matched.
    } else if q.trashed.unwrap_or(false) {
        wh.push("e.trash_root = e.rowid".into());
    } else {
        wh.push("e.trashed_at IS NULL".into());
    }
    if let Some(k) = &q.kind {
        let kinds = k
            .split(',')
            .map(|s| {
                kind::parse(s.trim()).ok_or_else(|| ApiError::invalid(format!("unknown kind {s}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        wh.push(format!("e.kind IN ({})", vec!["?"; kinds.len()].join(",")));
        args.extend(kinds.into_iter().map(|k| Value::Integer(kind::to_i64(k))));
    }
    if let Some(t) = &q.taken_after {
        wh.push("e.sort_taken >= ?".into());
        args.push(Value::Integer(parse_time(t)?));
    }
    if let Some(t) = &q.taken_before {
        wh.push("e.sort_taken < ?".into());
        args.push(Value::Integer(parse_time(t)?));
    }
    if let Some(s) = &q.sha256 {
        let sha = parse_sha(s)?;
        // Files of the given size not hashed yet are hashed now, so a lookup never misses them.
        if let (Some(size), Some(lib)) = (q.size, &q.library) {
            hash_candidates(app, lib, size)?;
        }
        wh.push("e.sha256 = ?".into());
        args.push(Value::Blob(sha));
    }
    // A lookup by hash answers "the server has these bytes": only with files on disk as indexed.
    let lookup = q.sha256.is_some();
    let duplicates = q.duplicates.unwrap_or(false);
    if duplicates {
        wh.push(
            "e.sha256 IN (SELECT sha256 FROM entries d WHERE d.library = e.library AND d.sha256 IS NOT NULL \
             AND d.trashed_at IS NULL AND d.missing = 0 GROUP BY d.sha256 HAVING COUNT(*) > 1)"
                .into(),
        );
    }

    // Order and keyset paging.
    let (expr, desc) = if duplicates {
        ("hex(e.sha256)", false)
    } else {
        let s = q.sort.as_deref().unwrap_or("name");
        let (name, desc) = s.strip_prefix('-').map(|n| (n, true)).unwrap_or((s, false));
        let expr = match name {
            "name" => "e.name",
            "taken" => "e.sort_taken",
            "modified" => "e.mtime_ns",
            "size" => "e.size",
            _ => return Err(ApiError::invalid(format!("unknown sort {name}"))),
        };
        (expr, desc)
    };
    if let Some(cur) = &q.cursor {
        let (v, rowid) = decode_cursor(cur).ok_or_else(|| ApiError::invalid("bad cursor"))?;
        wh.push(format!(
            "({expr}, e.rowid) {} (?, ?)",
            if desc { "<" } else { ">" }
        ));
        args.push(v);
        args.push(Value::Integer(rowid));
    }
    let dir = if desc { "DESC" } else { "ASC" };
    let sql = format!(
        "SELECT {ENTRY_COLS}, {expr} FROM {ENTRY_FROM} WHERE {} ORDER BY {expr} {dir}, e.rowid {dir} LIMIT {}",
        wh.join(" AND "),
        limit + 1
    );
    let deadline = q.deadline;
    app.db
        .read(|c| {
            if let Some(d) = deadline {
                c.progress_handler(10_000, Some(move || std::time::Instant::now() > d))?;
            }
            let mut st = c.prepare(&sql)?;
            let mut rows: Vec<(EntryRow, Value)> = Vec::new();
            let mut partial = false;
            for r in st.query_map(rusqlite::params_from_iter(args.iter()), |r| {
                Ok((
                    EntryRow::from_row(r)?,
                    r.get::<_, Value>(db::ENTRY_COL_COUNT)?,
                ))
            })? {
                match r {
                    Ok(row) => rows.push(row),
                    Err(rusqlite::Error::SqliteFailure(e, _))
                        if e.code == rusqlite::ErrorCode::OperationInterrupted =>
                    {
                        partial = true;
                        break;
                    }
                    Err(e) => {
                        let _ = c.progress_handler(0, None::<fn() -> bool>);
                        return Err(e.into());
                    }
                }
            }
            if deadline.is_some() {
                c.progress_handler(0, None::<fn() -> bool>)?;
            }
            PARTIAL.set(partial);
            if lookup {
                rows.retain(|(r, _)| {
                    let Some(lib) = app.library(&r.library) else {
                        return false;
                    };
                    let there = crate::indexer::on_disk(&lib, r);
                    if !there {
                        crate::indexer::forget_later(app, &lib, &r.path);
                    }
                    there
                });
            }
            let next = if rows.len() > limit as usize {
                rows.truncate(limit as usize);
                rows.last().map(|(r, v)| encode_cursor(v, r.rowid))
            } else {
                None
            };
            let items = rows
                .iter()
                .map(|(r, _)| to_api(app, c, r, key))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Page { items, next })
        })
        .map_err(ApiError::from)
}

/// Hashes up to 64 unhashed files of `size` in a library (dedup lookups).
fn hash_candidates(app: &App, library: &str, size: u64) -> ApiResult<()> {
    let rows: Vec<EntryRow> = app.db.read(|c| {
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.library = ? AND e.size = ? AND e.sha256 IS NULL AND e.kind != 0 \
             AND e.trashed_at IS NULL AND e.missing = 0 LIMIT 64"
        ))?;
        let rows = st.query_map(rusqlite::params![library, size as i64], EntryRow::from_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })?;
    for row in &rows {
        if let Err(e) = crate::indexer::hash_entry(app, row) {
            tracing::debug!(entry = %row.id, "hash failed: {e:#}");
        }
    }
    Ok(())
}

thread_local! {
    /// Whether the last listing on this thread stopped at its deadline (a search, 6.6).
    static PARTIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchQuery {
    q: String,
    sort: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
    include: Option<String>,
}

/// How long a search may run before it answers with what it has.
const SEARCH_TIME: std::time::Duration = std::time::Duration::from_secs(2);

/// `GET /v1/search?q=…`: entries matching the query language across every library the caller may read, newest
/// first; `partial: true` when it ran out of time (docs/proposal.md, 6.6).
pub async fn search(
    State(app): State<Arc<App>>,
    Caller(key): Caller,
    Query(s): Query<SearchQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let a = app.clone();
    let v = tokio::task::spawn_blocking(move || -> ApiResult<serde_json::Value> {
        let q = ListQuery {
            all: Some(true),
            q: Some(s.q),
            sort: Some(s.sort.unwrap_or_else(|| "-taken".into())),
            limit: s.limit,
            cursor: s.cursor,
            deadline: Some(std::time::Instant::now() + SEARCH_TIME),
            ..Default::default()
        };
        PARTIAL.set(false);
        let mut page = list(&a, &key, q)?;
        let partial = PARTIAL.get();
        decorate(&a, &key, &mut page.items, s.include.as_deref())?;
        Ok(serde_json::json!({"items": page.items, "next": page.next, "partial": partial}))
    })
    .await??;
    Ok(Json(v))
}

pub(crate) fn encode_cursor(v: &Value, rowid: i64) -> String {
    let jv = match v {
        Value::Integer(i) => serde_json::json!(i),
        Value::Text(s) => serde_json::json!(s),
        Value::Real(f) => serde_json::json!(f),
        _ => serde_json::Value::Null,
    };
    util::b64url(serde_json::json!([jv, rowid]).to_string().as_bytes())
}

pub(crate) fn decode_cursor(s: &str) -> Option<(Value, i64)> {
    let v: serde_json::Value = serde_json::from_slice(&util::b64url_decode(s)?).ok()?;
    let arr = v.as_array()?;
    let rowid = arr.get(1)?.as_i64()?;
    let val = match arr.first()? {
        serde_json::Value::Number(n) if n.is_i64() => Value::Integer(n.as_i64()?),
        serde_json::Value::Number(n) => Value::Real(n.as_f64()?),
        serde_json::Value::String(s) => Value::Text(s.clone()),
        _ => return None,
    };
    Some((val, rowid))
}

/// The value of an `If-Match` / `If-None-Match` header without quotes or a weak marker.
pub fn header_tag(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    let v = headers.get(name)?.to_str().ok()?.trim();
    Some(v.trim_start_matches("W/").trim_matches('"').to_string())
}

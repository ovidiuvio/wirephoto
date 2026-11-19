//! Organising over HTTP: collections, annotations, keywords, suggestions and duplicates (docs/proposal.md, 6.2,
//! 6.3, 6.6 and 6.13).
//!
//! | | |
//! |---|---|
//! | `GET, POST /v1/collections` | The caller's collections (`?parent=`, `?trashed=true`, `?all=true` for admins); make one (with `items`) |
//! | `GET, PATCH, DELETE /v1/collections/{id}` | One; change it; to the album trash |
//! | `GET, POST, PATCH, DELETE /v1/collections/{id}/items` | Items, paged; add; reorder or caption; remove |
//! | `POST /v1/collections/holding` | Per album, how many of `ids` it holds |
//! | `GET /v1/entries/{id}/collections` | The albums that hold an entry |
//! | `PATCH /v1/entries/{id}/annotations` · `POST /v1/annotations` | Annotate one, or a selection |
//! | `GET /v1/keywords` · `PATCH /v1/keywords/{id}` | The keyword tree; rename or move one |
//! | `GET /v1/search/suggest?q=` | Completions for the command palette |
//! | `GET /v1/duplicates` · `POST /v1/duplicates/keep` | Files with the same bytes; keep one, trash the others |

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::params;
use rusqlite::types::Value;
use serde::Deserialize;
use serde_json::{Map, Value as J, json};
use wirephoto_api::Kind;

use super::auth::Caller;
use super::entries::{decorate, header_tag, load, to_api};
use super::error::{ApiError, ApiResult};
use crate::app::App;
use crate::collections::{self, ItemsQuery, NewCol};
use crate::db::{ENTRY_COLS, ENTRY_FROM, EntryRow};
use crate::principal::Principal;
use crate::{annotations, util};

async fn run<T: Send + 'static>(f: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await?
}

fn one(app: &App, p: &Principal, c: &collections::Col) -> ApiResult<J> {
    Ok(collections::to_json(app, p, std::slice::from_ref(c))?
        .pop()
        .unwrap_or(J::Null))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListCollections {
    parent: Option<String>,
    trashed: Option<bool>,
    all: Option<bool>,
    kind: Option<String>,
}

/// `GET /v1/collections`: the caller's collections and those shared with them, as a flat list with `parent`
/// (the client builds the tree).
pub async fn list(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<ListCollections>,
) -> ApiResult<Json<J>> {
    run(move || {
        let trashed = q.trashed.unwrap_or(false);
        let cols: Vec<collections::Col> = if trashed {
            // The album trash: what the caller may restore.
            let all = app.state.read(|c| {
                let mut st = c.prepare(
                    "SELECT id FROM collections WHERE trashed_at IS NOT NULL ORDER BY trashed_at DESC",
                )?;
                let ids: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
                Ok(ids)
            })?;
            all.iter()
                .filter_map(|id| collections::get(&app, id).ok().flatten())
                .filter(|c| collections::may_edit(&app, &p, c))
                .collect()
        } else {
            collections::mine(&app, &p, q.all.unwrap_or(false))?
        };
        let cols: Vec<_> = cols
            .into_iter()
            .filter(|c| q.parent.as_ref().is_none_or(|par| c.parent.as_deref() == Some(par.as_str())))
            .filter(|c| q.kind.as_ref().is_none_or(|k| c.kind.as_str() == k))
            .collect();
        Ok(Json(json!({"items": collections::to_json(&app, &p, &cols)?})))
    })
    .await
}

/// `POST /v1/collections`.
pub async fn create(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Json(n): Json<NewCol>,
) -> ApiResult<Response> {
    run(move || {
        let c = collections::create(&app, &p, n)?;
        let mut r = Json(one(&app, &p, &c)?).into_response();
        *r.status_mut() = StatusCode::CREATED;
        r.headers_mut().insert(
            header::LOCATION,
            format!("/v1/collections/{}", c.id).parse().unwrap(),
        );
        Ok(r)
    })
    .await
}

pub async fn get(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<J>> {
    run(move || {
        let c = collections::visible(&app, &p, &id)?;
        Ok(Json(one(&app, &p, &c)?))
    })
    .await
}

pub async fn update(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(m): Json<Map<String, J>>,
) -> ApiResult<Json<J>> {
    run(move || {
        let c = collections::update(&app, &p, &id, &m)?;
        Ok(Json(one(&app, &p, &c)?))
    })
    .await
}

pub async fn delete(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    run(move || {
        collections::trash(&app, &p, &id)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// `GET /v1/collections/{id}/items`.
pub async fn items(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Query(q): Query<ItemsQuery>,
) -> ApiResult<Json<J>> {
    run(move || {
        let c = collections::visible(&app, &p, &id)?;
        let (items, next) = collections::items(&app, &p, &c, &q)?;
        Ok(Json(json!({"items": items, "next": next})))
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemsBody {
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    before: Option<String>,
    /// `PATCH` with one `id` and a `caption`.
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    caption: Option<String>,
}

/// `POST /v1/collections/{id}/items`: `{ids, before?}`, idempotent.
pub async fn add_items(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<ItemsBody>,
) -> ApiResult<Json<J>> {
    run(move || {
        let c = collections::editable(&app, &p, &id)?;
        let (added, already) = collections::add_items(&app, &p, &c, &b.ids, b.before.as_deref())?;
        Ok(Json(json!({"added": added, "already": already})))
    })
    .await
}

/// `PATCH /v1/collections/{id}/items`: `{ids, before}` moves them; `{id, caption}` captions one.
pub async fn patch_items(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<ItemsBody>,
) -> ApiResult<StatusCode> {
    run(move || {
        let c = collections::editable(&app, &p, &id)?;
        match (b.id, b.ids.is_empty()) {
            (Some(item), true) => collections::caption_item(&app, &c, &item, b.caption)?,
            (None, false) => collections::move_items(&app, &c, &b.ids, b.before.as_deref())?,
            _ => {
                return Err(ApiError::invalid(
                    "give {ids, before} to move items, or {id, caption} to caption one",
                ));
            }
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// `DELETE /v1/collections/{id}/items`: `{ids}`; the files are untouched.
pub async fn remove_items(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<ItemsBody>,
) -> ApiResult<Json<J>> {
    run(move || {
        let c = collections::editable(&app, &p, &id)?;
        let n = collections::remove_items(&app, &c, &b.ids)?;
        Ok(Json(json!({"removed": n})))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ids {
    ids: Vec<String>,
}

/// `POST /v1/collections/holding`: `{ids}` → per album, how many of them it holds.
pub async fn holding(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Json(b): Json<Ids>,
) -> ApiResult<Json<J>> {
    run(move || {
        Ok(Json(
            json!({"items": collections::holding(&app, &p, &b.ids)?}),
        ))
    })
    .await
}

/// `GET /v1/entries/{id}/collections`.
pub async fn of_entry(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<J>> {
    run(move || {
        app.db.read(|c| Ok(load(c, &p, &id)))??;
        let cols = collections::of_entry(&app, &p, &id)?;
        Ok(Json(
            json!({"items": collections::to_json(&app, &p, &cols)?}),
        ))
    })
    .await
}

/// `PATCH /v1/entries/{id}/annotations`: only the fields named; `If-Match` optional.
pub async fn annotate_one(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(m): Json<Map<String, J>>,
) -> ApiResult<Response> {
    run(move || {
        let change = annotations::parse_change(&m)?;
        let row = app.db.read(|c| Ok(load(c, &p, &id)))??;
        if row.kind == Kind::Folder {
            return Err(ApiError::invalid("folders are not annotated"));
        }
        let want = header_tag(&headers, header::IF_MATCH);
        annotations::apply(
            &app,
            &p,
            std::slice::from_ref(&row),
            &change,
            want.as_deref(),
        )?;
        let a = annotations::for_entries(&app, &p, std::slice::from_ref(&row.id))?
            .remove(&row.id)
            .unwrap_or(J::Null);
        let tag = a["etag"].as_str().unwrap_or("").to_string();
        let mut r = Json(a).into_response();
        if let Ok(v) = format!("\"{tag}\"").parse() {
            r.headers_mut().insert(header::ETAG, v);
        }
        Ok(r)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotateMany {
    ids: Vec<String>,
    set: Map<String, J>,
}

/// `POST /v1/annotations`: `{ids, set}` for a selection, all or none.
pub async fn annotate_many(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Json(b): Json<AnnotateMany>,
) -> ApiResult<Json<J>> {
    run(move || {
        if b.ids.len() > annotations::MAX_IDS {
            return Err(ApiError::invalid(format!(
                "at most {} ids",
                annotations::MAX_IDS
            )));
        }
        let change = annotations::parse_change(&b.set)?;
        let rows = app.db.read(|c| {
            let mut rows = Vec::new();
            for id in &b.ids {
                match load(c, &p, id) {
                    Ok(r) if r.kind != Kind::Folder => rows.push(r),
                    Ok(_) => return Ok(Err(ApiError::invalid("folders are not annotated"))),
                    Err(e) => return Ok(Err(e.detail(format!("{id}: not found")))),
                }
            }
            Ok(Ok(rows))
        })??;
        annotations::apply(&app, &p, &rows, &change, None)?;
        Ok(Json(json!({"updated": rows.len()})))
    })
    .await
}

/// `GET /v1/keywords`.
pub async fn keywords(State(app): State<Arc<App>>, Caller(p): Caller) -> ApiResult<Json<J>> {
    run(move || Ok(Json(annotations::tree(&app, &p)?))).await
}

/// `PATCH /v1/keywords/{id}`: `{name?, parent?}`. Keywords are everyone's, so this is for owners and admins.
pub async fn update_keyword(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Path(id): Path<i64>,
    Json(m): Json<Map<String, J>>,
) -> ApiResult<StatusCode> {
    run(move || {
        if !p.admin_write() {
            return Err(ApiError::forbidden(
                "keywords are shared by everyone: an owner or admin renames them",
            ));
        }
        let name = match m.get("name") {
            None => None,
            Some(J::String(s)) => Some(s.clone()),
            _ => return Err(ApiError::invalid("name is a string")),
        };
        let parent = match m.get("parent") {
            None => None,
            Some(J::Null) => Some(None),
            Some(J::Number(n)) => Some(n.as_i64()),
            _ => return Err(ApiError::invalid("parent is a keyword ID or null")),
        };
        annotations::update_keyword(&app, id, name, parent)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[derive(Deserialize)]
pub struct SuggestQuery {
    q: String,
}

/// `GET /v1/search/suggest?q=`: folders, albums, keywords and days matching what was typed, for the command
/// palette. Small tables only, never a scan of every file.
pub async fn suggest(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<SuggestQuery>,
) -> ApiResult<Json<J>> {
    run(move || {
        let text = q.q.trim().to_lowercase();
        let mut out: Vec<J> = Vec::new();
        if text.is_empty() {
            return Ok(Json(json!({"items": out})));
        }
        // Albums.
        for c in collections::mine(&app, &p, false)? {
            if c.name.to_lowercase().contains(&text) {
                out.push(json!({"type": c.kind.as_str(), "id": c.id, "name": c.name,
                                "query": format!("in:\"{}\"", c.name)}));
            }
            if out.len() >= 8 {
                break;
            }
        }
        // Folders, by name, in libraries the caller may read.
        let libs = p.readable();
        if !libs.is_empty() && text.chars().count() >= 2 {
            let folders: Vec<EntryRow> = app.db.read(|c| {
                let mut args: Vec<Value> = libs.iter().cloned().map(Value::Text).collect();
                args.push(format!("%{}%", text.replace(['%', '_'], "")).into());
                let mut st = c.prepare(&format!(
                    "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.library IN ({}) AND e.kind = 0 AND e.trashed_at IS NULL
                     AND e.missing = 0 AND lower(e.name) LIKE ? ORDER BY length(e.path) LIMIT 8",
                    vec!["?"; libs.len()].join(",")
                ))?;
                let rows = st
                    .query_map(rusqlite::params_from_iter(args.iter()), EntryRow::from_row)?
                    .collect::<Result<_, _>>()?;
                Ok(rows)
            })?;
            for f in folders {
                out.push(json!({"type": "folder", "id": f.id, "name": f.name, "library": f.library,
                                "path": format!("/{}", f.path), "query": format!("under:{}", f.id)}));
            }
        }
        // Keywords in use on photos the caller sees.
        if let Some(items) = annotations::tree(&app, &p)?["items"].as_array() {
            for k in items {
                let name = k["name"].as_str().unwrap_or("");
                if name.to_lowercase().contains(&text) {
                    out.push(json!({"type": "keyword", "id": k["id"], "name": name, "count": k["count"],
                                    "query": format!("keyword:\"{name}\"")}));
                }
            }
        }
        // A year or a month.
        if text.len() >= 4 && text.chars().all(|c| c.is_ascii_digit() || c == '-') {
            out.push(json!({"type": "date", "name": text, "query": format!("taken:{text}")}));
        }
        out.truncate(24);
        Ok(Json(json!({"items": out})))
    })
    .await
}

/// A group of duplicates: SHA-256, files, size.
type Group = (Vec<u8>, i64, i64);

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DupQuery {
    library: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
    include: Option<String>,
}

/// `GET /v1/duplicates`: groups of files with the same bytes, within what the caller may read, largest waste
/// first within each page of hashes. Each group: `sha256`, `size`, `count`, `wasted`, `items`.
pub async fn duplicates(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    Query(q): Query<DupQuery>,
) -> ApiResult<Json<J>> {
    run(move || {
        let libs: Vec<String> = match &q.library {
            Some(l) if p.may_use(l) => vec![l.clone()],
            Some(_) => return Err(ApiError::not_found()),
            None => p.readable(),
        };
        if libs.is_empty() {
            return Ok(Json(json!({"groups": [], "next": null})));
        }
        let limit = q.limit.unwrap_or(50).clamp(1, 200);
        let marks = vec!["?"; libs.len()].join(",");
        let mut args: Vec<Value> = libs.iter().cloned().map(Value::Text).collect();
        let mut after = String::new();
        if let Some(c) = &q.cursor {
            let sha = hex::decode(c).map_err(|_| ApiError::invalid("bad cursor"))?;
            after = " AND sha256 > ?".into();
            args.push(sha.into());
        }
        let (groups, total): (Vec<Group>, (i64, i64)) = app.db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT sha256, COUNT(*), MAX(size) FROM entries WHERE library IN ({marks}) AND sha256 IS NOT NULL
                 AND trashed_at IS NULL AND missing = 0 AND kind != 0{after} GROUP BY sha256 HAVING COUNT(*) > 1
                 ORDER BY sha256 LIMIT {}",
                limit + 1
            ))?;
            let g = st
                .query_map(rusqlite::params_from_iter(args.iter()), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let total = c.query_row(
                &format!(
                    "SELECT COUNT(*), COALESCE(SUM(w), 0) FROM (SELECT (COUNT(*) - 1) * MAX(size) AS w FROM entries
                     WHERE library IN ({marks}) AND sha256 IS NOT NULL AND trashed_at IS NULL AND missing = 0 AND kind != 0
                     GROUP BY sha256 HAVING COUNT(*) > 1)"
                ),
                rusqlite::params_from_iter(libs.iter()),
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok((g, total))
        })?;
        let mut groups = groups;
        let next = if groups.len() > limit as usize {
            groups.truncate(limit as usize);
            groups.last().map(|g| hex::encode(&g.0))
        } else {
            None
        };
        let mut out = Vec::new();
        for (sha, count, size) in groups {
            let mut items = app.db.read(|c| {
                let mut a: Vec<Value> = vec![sha.clone().into()];
                a.extend(libs.iter().cloned().map(Value::Text));
                let mut st = c.prepare(&format!(
                    "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.sha256 = ? AND e.library IN ({marks})
                     AND e.trashed_at IS NULL AND e.missing = 0 ORDER BY e.mtime_ns"
                ))?;
                let rows: Vec<EntryRow> = st
                    .query_map(rusqlite::params_from_iter(a.iter()), EntryRow::from_row)?
                    .collect::<Result<_, _>>()?;
                let mut v = Vec::new();
                for r in &rows {
                    v.push(to_api(&app, c, r, &p)?);
                }
                Ok(v)
            })?;
            decorate(&app, &p, &mut items, Some(q.include.as_deref().unwrap_or("annotations,albums")))?;
            out.push(json!({"sha256": hex::encode(&sha), "size": size, "count": count,
                            "wasted": (count - 1) * size, "items": items}));
        }
        Ok(Json(json!({"groups": out, "next": next, "total": {"groups": total.0, "wasted": total.1}})))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keep {
    keep: String,
    trash: Vec<String>,
}

/// `POST /v1/duplicates/keep`: `{keep, trash}`: the copies go to the trash, and what was said about them (album
/// memberships, keywords, a rating where the kept one has none, favourites) moves to the kept one, so nothing
/// is lost by tidying. Every copy must have the same bytes as the kept one.
pub async fn keep(
    State(app): State<Arc<App>>,
    Caller(p): Caller,
    info: Option<axum::Extension<crate::audit::RequestInfo>>,
    Json(b): Json<Keep>,
) -> ApiResult<Json<J>> {
    run(move || {
        let (keep, copies) = app.db.read(|c| {
            let keep = match load(c, &p, &b.keep) {
                Ok(r) => r,
                Err(e) => return Ok(Err(e)),
            };
            let mut copies = Vec::new();
            for id in &b.trash {
                match load(c, &p, id) {
                    Ok(r) => copies.push(r),
                    Err(e) => return Ok(Err(e.detail(format!("{id}: not found")))),
                }
            }
            Ok(Ok((keep, copies)))
        })??;
        if keep.sha256.is_none()
            || copies
                .iter()
                .any(|c| c.sha256 != keep.sha256 || c.id == keep.id)
        {
            return Err(ApiError::invalid(
                "every copy must have the same bytes as the one kept",
            ));
        }
        let mut libs = HashMap::new();
        for c in &copies {
            libs.insert(c.id.clone(), crate::write::writable(&app, &p, c)?);
        }
        // A pending action first: the moves and the trashing finish even if the server stops halfway (5.1).
        let args = json!({"keep": keep.id, "trash": b.trash}).to_string();
        let pending = app.state.write(|t| {
            t.execute(
                "INSERT INTO pending (kind, args, created) VALUES ('keep-duplicate', ?, ?)",
                params![args, util::now_secs()],
            )?;
            Ok(t.last_insert_rowid())
        })?;
        move_references(&app, &keep, &copies)?;
        let mut trashed = 0;
        for c in &copies {
            if c.is_trashed() {
                continue;
            }
            crate::write::trash_entry(&app, &libs[&c.id], c)?;
            trashed += 1;
            crate::audit::record(
                &app,
                crate::audit::Event::new(
                    "delete",
                    format!("{} moved to the trash: a copy of {}", c.path, keep.path),
                )
                .by(info.as_ref().map(|i| &i.0), Some(&p.name))
                .entry(&c.id, &c.path),
            );
        }
        app.state.write(|t| {
            t.execute("DELETE FROM pending WHERE id = ?", [pending])?;
            Ok(())
        })?;
        app.changed();
        Ok(Json(json!({"kept": keep.id, "trashed": trashed})))
    })
    .await
}

/// Album items, keywords, favourites and annotations of `copies` move to `keep` (repeatable).
pub fn move_references(app: &App, keep: &EntryRow, copies: &[EntryRow]) -> anyhow::Result<()> {
    app.state.write(|t| {
        for c in copies {
            t.execute(
                "INSERT OR IGNORE INTO collection_items (collection, entry, size, name, sha256, position, caption, added_by, added_at)
                 SELECT collection, ?, ?, ?, ?, position, caption, added_by, added_at FROM collection_items WHERE entry = ?",
                params![keep.id, keep.size as i64, keep.name, keep.sha256, c.id],
            )?;
            t.execute("DELETE FROM collection_items WHERE entry = ?", [&c.id])?;
            t.execute(
                "INSERT OR IGNORE INTO entry_keywords (entry, keyword) SELECT ?, keyword FROM entry_keywords WHERE entry = ?",
                params![keep.id, c.id],
            )?;
            t.execute(
                "INSERT OR IGNORE INTO favourites (user, entry, added) SELECT user, ?, added FROM favourites WHERE entry = ?",
                params![keep.id, c.id],
            )?;
            // A rating, flag, label, title or caption the kept one lacks.
            t.execute(
                "INSERT OR IGNORE INTO annotations (entry, size, name, sha256, rating, flag, label, title, caption, times, etag)
                 SELECT ?, ?, ?, ?, rating, flag, label, title, caption, times, etag FROM annotations WHERE entry = ?",
                params![keep.id, keep.size as i64, keep.name, keep.sha256, c.id],
            )?;
            t.execute(
                "UPDATE annotations SET
                    rating = CASE WHEN rating = 0 THEN (SELECT rating FROM annotations WHERE entry = ?2) ELSE rating END,
                    flag = CASE WHEN flag = 0 THEN (SELECT flag FROM annotations WHERE entry = ?2) ELSE flag END,
                    label = COALESCE(label, (SELECT label FROM annotations WHERE entry = ?2)),
                    title = COALESCE(title, (SELECT title FROM annotations WHERE entry = ?2)),
                    caption = COALESCE(caption, (SELECT caption FROM annotations WHERE entry = ?2))
                 WHERE entry = ?1 AND EXISTS (SELECT 1 FROM annotations WHERE entry = ?2)",
                params![keep.id, c.id],
            )?;
        }
        Ok(())
    })
}

/// Finishes `keep-duplicate` actions a stop left halfway (at start).
pub fn finish_pending(app: &App) -> anyhow::Result<()> {
    let rows: Vec<(i64, String)> = app.state.read(|c| {
        let mut st = c.prepare("SELECT id, args FROM pending WHERE kind = 'keep-duplicate'")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    })?;
    for (id, args) in rows {
        let v: J = serde_json::from_str(&args).unwrap_or(J::Null);
        let keep = v["keep"].as_str().unwrap_or("").to_string();
        let ids: Vec<String> = v["trash"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let (k, copies) = app.db.read(|c| {
            let k = crate::db::entry_by_id(c, &keep)?;
            let mut copies = Vec::new();
            for i in &ids {
                if let Some(r) = crate::db::entry_by_id(c, i)? {
                    copies.push(r);
                }
            }
            Ok((k, copies))
        })?;
        if let Some(k) = k {
            move_references(app, &k, &copies)?;
            for c in &copies {
                if !c.is_trashed()
                    && let Some(lib) = app.library(&c.library)
                {
                    let _ = crate::write::trash_entry(app, &lib, c);
                }
            }
        }
        app.state.write(|t| {
            t.execute("DELETE FROM pending WHERE id = ?", [id])?;
            Ok(())
        })?;
    }
    Ok(())
}

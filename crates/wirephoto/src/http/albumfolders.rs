//! Albums as folders, for keys that opt in (docs/proposal.md, 6.4).
//!
//! Collections appear in the entry API as a library of their own, `lib_collections`, whose root `col_root` holds
//! the caller's sets, albums and smart albums as folder entries (`virtual: true`). An album's children are the
//! **real** entries, unchanged, in the album's order, so a client that opens, previews or downloads them needs
//! nothing new. Writes keep the meanings an app expects of a folder:
//!
//! | On a virtual folder | Does |
//! |---|---|
//! | `PUT …/children/{name}`, tus with that parent | Stores into the album's landing folder and adds it |
//! | `POST /v1/entries` `{parent, kind: folder, name}` | A new album in that set |
//! | `POST /v1/entries` `{parent, copyOf}` | Adds the entry (no copy is made) |
//! | `PATCH` `name` / `parent` / `trashed: false` | Renames, moves, restores |
//! | `DELETE` | To the album trash |
//! | On a smart album | `409 read-only-collection` |

use std::sync::Arc;

use rusqlite::params;
use wirephoto_api::{Counts, Entry, Kind, Library, Page, Watch};

use super::entries::{PAGE_DEFAULT, load, to_api};
use super::error::{ApiError, ApiResult};
use crate::app::App;
use crate::collections::{self, Col, ColKind, ItemsQuery};
use crate::db::{ENTRY_COLS, ENTRY_FROM, EntryRow};
use crate::principal::Principal;
use crate::util;

pub const LIBRARY: &str = "lib_collections";
pub const ROOT: &str = "col_root";
/// The By date tree: `col_date` › `col_date_2026` › `col_date_2026-10` › `col_date_2026-10-12`.
pub const BY_DATE: &str = "col_date";

pub fn is_virtual(id: &str) -> bool {
    id.starts_with("col_")
}

/// `lib_collections` in `GET /v1/libraries`, for keys that opted in.
pub fn library(app: &App, p: &Principal) -> Option<Library> {
    if !p.album_folders() {
        return None;
    }
    let _ = app;
    Some(Library {
        id: LIBRARY.into(),
        name: "Albums".into(),
        root: ROOT.into(),
        read_only: !p.is_write(),
        trash_days: collections::TRASH_DAYS as u32,
        indexing: None,
        watch: Watch::Live,
        offline: None,
        owner: None,
        visibility: None,
        access: Some(if p.is_write() { "write" } else { "read" }.into()),
        personal: false,
        usage: None,
        is_virtual: true,
    })
}

fn check(p: &Principal) -> ApiResult<()> {
    if p.album_folders() {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

fn path_of(app: &App, c: &Col) -> ApiResult<String> {
    let mut names = vec![c.name.clone()];
    let mut cur = c.parent.clone();
    let mut guard = 0;
    while let Some(pid) = cur {
        let Some(p) = collections::get(app, &pid)? else {
            break;
        };
        names.push(p.name.clone());
        cur = p.parent;
        guard += 1;
        if guard > 32 {
            break;
        }
    }
    names.reverse();
    Ok(format!("/{}", names.join("/")))
}

fn folder(app: &App, p: &Principal, c: &Col) -> ApiResult<Entry> {
    let counts = collections::counts(app, p, std::slice::from_ref(c))?;
    let n = counts.get(&c.id).copied().unwrap_or(0) as u64;
    let (folders, files) = if c.kind == ColKind::Set {
        (n, 0)
    } else {
        (0, n)
    };
    Ok(Entry {
        id: c.id.clone(),
        library: LIBRARY.into(),
        parent: Some(c.parent.clone().unwrap_or_else(|| ROOT.into())),
        kind: Kind::Folder,
        name: c.name.clone(),
        path: path_of(app, c)?,
        mime: None,
        size: None,
        modified: util::rfc3339_ns(c.updated.saturating_mul(1_000_000_000)),
        etag: format!("c{}-{}", c.updated, n),
        sha256: None,
        media: None,
        trashed: c.trashed_at.map(|_| true),
        urls: None,
        counts: Some(Counts { folders, files }),
        is_virtual: Some(true),
        annotations: None,
        albums: None,
        item: None,
    })
}

fn root(app: &App, p: &Principal) -> ApiResult<Entry> {
    let n = collections::mine(app, p, false)?
        .iter()
        .filter(|c| c.parent.is_none())
        .count() as u64;
    Ok(Entry {
        id: ROOT.into(),
        library: LIBRARY.into(),
        parent: None,
        kind: Kind::Folder,
        name: "Albums".into(),
        path: "/".into(),
        mime: None,
        size: None,
        modified: util::rfc3339_ns(0),
        etag: format!("r{n}"),
        sha256: None,
        media: None,
        trashed: None,
        urls: None,
        counts: Some(Counts {
            folders: n,
            files: 0,
        }),
        is_virtual: Some(true),
        annotations: None,
        albums: None,
        item: None,
    })
}

/// The period a By date folder stands for: `""` (the tree's top), `2026`, `2026-10` or `2026-10-12`.
fn date_of(id: &str) -> Option<&str> {
    if id == BY_DATE {
        return Some("");
    }
    let d = id.strip_prefix("col_date_")?;
    let ok = match d.len() {
        4 => d.chars().all(|c| c.is_ascii_digit()),
        7 => chrono::NaiveDate::parse_from_str(&format!("{d}-01"), "%Y-%m-%d").is_ok(),
        10 => chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok(),
        _ => false,
    };
    ok.then_some(d)
}

fn photo_kinds() -> String {
    format!(
        "{}, {}, {}",
        crate::kind::to_i64(Kind::Image),
        crate::kind::to_i64(Kind::Raw),
        crate::kind::to_i64(Kind::Video)
    )
}

/// Days, months or years under `period`, with their counts, in what the caller may read.
fn periods(app: &App, p: &Principal, period: &str) -> ApiResult<Vec<(String, u64)>> {
    let libs = p.readable();
    if libs.is_empty() {
        return Ok(vec![]);
    }
    let len = match period.len() {
        0 => 4,
        4 => 7,
        _ => 10,
    };
    let mut args: Vec<rusqlite::types::Value> =
        libs.into_iter().map(rusqlite::types::Value::Text).collect();
    args.push((period.len() as i64).into());
    args.push(period.to_string().into());
    let sql = format!(
        "SELECT substr(e.taken_date, 1, {len}) AS d, COUNT(*) FROM entries e WHERE e.library IN ({}) AND e.trashed_at IS NULL
         AND e.missing = 0 AND e.kind IN ({}) AND e.taken_date IS NOT NULL AND substr(e.taken_date, 1, ?) = ?
         GROUP BY d ORDER BY d DESC",
        vec!["?"; args.len() - 2].join(","),
        photo_kinds()
    );
    Ok(app.db.read(|c| {
        let mut st = c.prepare(&sql)?;
        let rows = st
            .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    })?)
}

fn date_folder(id: &str, parent: &str, name: &str, path: &str, folders: u64, files: u64) -> Entry {
    Entry {
        id: id.into(),
        library: LIBRARY.into(),
        parent: Some(parent.into()),
        kind: Kind::Folder,
        name: name.into(),
        path: path.into(),
        mime: None,
        size: None,
        modified: util::rfc3339_ns(0),
        etag: format!("d{folders}-{files}"),
        sha256: None,
        media: None,
        trashed: None,
        urls: None,
        counts: Some(Counts { folders, files }),
        is_virtual: Some(true),
        annotations: None,
        albums: None,
        item: None,
    }
}

fn date_parent(period: &str) -> String {
    match period.len() {
        0 => ROOT.into(),
        4 => BY_DATE.into(),
        _ => format!("col_date_{}", &period[..period.len() - 3]),
    }
}

fn date_entry(app: &App, p: &Principal, period: &str) -> ApiResult<Entry> {
    let id = if period.is_empty() {
        BY_DATE.to_string()
    } else {
        format!("col_date_{period}")
    };
    let path = if period.is_empty() {
        "/By date".to_string()
    } else {
        let mut parts = vec!["/By date".to_string(), period[..4].to_string()];
        if period.len() >= 7 {
            parts.push(period[..7].to_string());
        }
        if period.len() == 10 {
            parts.push(period.to_string());
        }
        parts.join("/")
    };
    let name = if period.is_empty() { "By date" } else { period };
    let (folders, files) = if period.len() == 10 {
        (0, periods(app, p, period)?.first().map_or(0, |x| x.1))
    } else {
        (periods(app, p, period)?.len() as u64, 0)
    };
    Ok(date_folder(
        &id,
        &date_parent(period),
        name,
        &path,
        folders,
        files,
    ))
}

/// `GET /v1/entries/col_…`.
pub fn get(app: &App, p: &Principal, id: &str) -> ApiResult<Entry> {
    check(p)?;
    if id == ROOT {
        return root(app, p);
    }
    if let Some(period) = date_of(id) {
        return date_entry(app, p, period);
    }
    let c = collections::visible(app, p, id)?;
    folder(app, p, &c)
}

/// `GET /v1/entries` on `lib_collections` or a virtual parent; `None` when the listing is not about them.
#[allow(clippy::too_many_arguments)]
pub fn list(
    app: &Arc<App>,
    p: &Principal,
    parent: &Option<String>,
    library: &Option<String>,
    sha256: Option<&str>,
    size: Option<u64>,
    sort: Option<&str>,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> ApiResult<Option<Page<Entry>>> {
    let parent = match (parent, library) {
        (Some(pid), None) if is_virtual(pid) => pid.clone(),
        (None, Some(l)) if l == LIBRARY => {
            check(p)?;
            if let Some(sha) = sha256 {
                return Ok(Some(lookup(app, p, sha, size)?));
            }
            ROOT.to_string()
        }
        _ => return Ok(None),
    };
    check(p)?;
    let children = |of: Option<&str>| -> ApiResult<Page<Entry>> {
        let items = collections::mine(app, p, false)?
            .iter()
            .filter(|c| c.parent.as_deref() == of)
            .map(|c| folder(app, p, c))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, next: None })
    };
    if parent == ROOT {
        let mut page = children(None)?;
        page.items.insert(0, date_entry(app, p, "")?);
        return Ok(Some(page));
    }
    if let Some(period) = date_of(&parent) {
        if period.len() < 10 {
            let items = periods(app, p, period)?
                .into_iter()
                .map(|(d, n)| {
                    let id = format!("col_date_{d}");
                    let path = format!("{}/{d}", date_entry_path(period));
                    // A year or month counts the photos under it, as a day does.
                    date_folder(&id, &parent, &d, &path, 0, n)
                })
                .collect();
            return Ok(Some(Page { items, next: None }));
        }
        return Ok(Some(day_items(app, p, period, sort, limit, cursor)?));
    }
    let c = collections::visible(app, p, &parent)?;
    if c.kind == ColKind::Set {
        return Ok(Some(children(Some(&c.id))?));
    }
    let q = ItemsQuery {
        sort: sort.filter(|s| *s != "position").map(str::to_string),
        limit: Some(limit.unwrap_or(PAGE_DEFAULT)),
        cursor: cursor.map(str::to_string),
        ..Default::default()
    };
    let (mut items, next) = collections::items(app, p, &c, &q)?;
    for e in &mut items {
        e.item = None;
    }
    Ok(Some(Page { items, next }))
}

fn date_entry_path(period: &str) -> String {
    let mut parts = vec!["/By date".to_string()];
    if period.len() >= 4 {
        parts.push(period[..4].to_string());
    }
    if period.len() >= 7 {
        parts.push(period[..7].to_string());
    }
    parts.join("/")
}

/// A day's photos in the By date tree: the real entries, as `GET /v1/entries?all=true&takenOn=` lists them.
fn day_items(
    app: &App,
    p: &Principal,
    day: &str,
    sort: Option<&str>,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> ApiResult<Page<Entry>> {
    let libs = p.readable();
    if libs.is_empty() {
        return Ok(Page {
            items: vec![],
            next: None,
        });
    }
    let limit = limit
        .unwrap_or(PAGE_DEFAULT)
        .clamp(1, super::entries::PAGE_MAX);
    let s = sort.unwrap_or("taken");
    let (name, desc) = s.strip_prefix('-').map(|n| (n, true)).unwrap_or((s, false));
    let expr = match name {
        "name" => "e.name",
        "size" => "e.size",
        "modified" => "e.mtime_ns",
        _ => "e.sort_taken",
    };
    let mut args: Vec<rusqlite::types::Value> =
        libs.into_iter().map(rusqlite::types::Value::Text).collect();
    let mut wh = vec![
        format!("e.library IN ({})", vec!["?"; args.len()].join(",")),
        "e.trashed_at IS NULL AND e.missing = 0".to_string(),
        format!("e.kind IN ({})", photo_kinds()),
        "e.taken_date = ?".to_string(),
    ];
    args.push(day.to_string().into());
    if let Some(c) = cursor {
        let (v, rowid) =
            super::entries::decode_cursor(c).ok_or_else(|| ApiError::invalid("bad cursor"))?;
        wh.push(format!(
            "({expr}, e.rowid) {} (?, ?)",
            if desc { "<" } else { ">" }
        ));
        args.push(v);
        args.push(rowid.into());
    }
    let dir = if desc { "DESC" } else { "ASC" };
    let sql = format!(
        "SELECT {ENTRY_COLS}, {expr} FROM {ENTRY_FROM} WHERE {} ORDER BY {expr} {dir}, e.rowid {dir} LIMIT {}",
        wh.join(" AND "),
        limit + 1
    );
    app.db
        .read(|c| {
            let mut st = c.prepare(&sql)?;
            let mut rows: Vec<(EntryRow, rusqlite::types::Value)> = st
                .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                    Ok((EntryRow::from_row(r)?, r.get(crate::db::ENTRY_COL_COUNT)?))
                })?
                .collect::<Result<_, _>>()?;
            let next = if rows.len() > limit as usize {
                rows.truncate(limit as usize);
                rows.last()
                    .map(|(r, v)| super::entries::encode_cursor(v, r.rowid))
            } else {
                None
            };
            let items = rows
                .iter()
                .map(|(r, _)| to_api(app, c, r, p))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Page { items, next })
        })
        .map_err(ApiError::from)
}

/// The clients' upload dedup asks `lib_collections` for a hash: it is looked up across every library the caller
/// may read, so the file is found and "copied" in (added) instead of uploaded.
fn lookup(app: &App, p: &Principal, sha: &str, size: Option<u64>) -> ApiResult<Page<Entry>> {
    let sha = hex::decode(sha)
        .ok()
        .filter(|b| b.len() == 32)
        .ok_or_else(|| ApiError::invalid("sha256 is 64 hex characters"))?;
    let libs = p.readable();
    if libs.is_empty() {
        return Ok(Page {
            items: vec![],
            next: None,
        });
    }
    let mut args: Vec<rusqlite::types::Value> = vec![sha.into()];
    let mut sql = format!(
        "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE e.sha256 = ? AND e.trashed_at IS NULL AND e.missing = 0 AND e.library IN ({})",
        vec!["?"; libs.len()].join(",")
    );
    args.extend(libs.into_iter().map(rusqlite::types::Value::Text));
    if let Some(s) = size {
        sql.push_str(" AND e.size = ?");
        args.push((s as i64).into());
    }
    sql.push_str(" LIMIT 20");
    let items = app.db.read(|c| {
        let mut st = c.prepare(&sql)?;
        let rows: Vec<EntryRow> = st
            .query_map(rusqlite::params_from_iter(args.iter()), EntryRow::from_row)?
            .collect::<Result<_, _>>()?;
        let mut out = Vec::new();
        for r in rows {
            if let Some(lib) = app.library(&r.library)
                && crate::indexer::on_disk(&lib, &r)
            {
                out.push(to_api(app, c, &r, p)?);
            }
        }
        Ok(out)
    })?;
    Ok(Page { items, next: None })
}

fn writable_album(app: &App, p: &Principal, id: &str) -> ApiResult<Col> {
    check(p)?;
    if date_of(id).is_some() {
        return Err(ApiError::conflict(
            "the By date folders show photos by the day they were taken: nothing can be put in them",
        )
        .code("read-only-collection"));
    }
    if id == ROOT {
        return Err(
            ApiError::conflict("the Albums folder holds albums: make one with New folder")
                .code("read-only-collection"),
        );
    }
    let c = collections::editable(app, p, id)?;
    match c.kind {
        ColKind::Album => Ok(c),
        ColKind::Smart => Err(ApiError::conflict(format!(
            "{} is a smart album: its photos are the ones its rules match, so nothing can be added or removed here",
            c.name
        ))
        .code("read-only-collection")),
        ColKind::Set => Err(ApiError::conflict(format!(
            "{} is a set of albums: photos go into one of its albums",
            c.name
        ))
        .code("read-only-collection")),
    }
}

/// Where a file put into a virtual folder lands: the album's landing folder (and the album to add it to).
pub fn upload_parent(app: &Arc<App>, p: &Principal, id: &str) -> ApiResult<(EntryRow, Col)> {
    let c = writable_album(app, p, id)?;
    let row = collections::landing(app, p, &c.id)?;
    Ok((row, c))
}

/// Adds a stored file to the album it was put into (idempotent).
pub fn added(app: &App, p: &Principal, col: &str, entry: &str) {
    match collections::visible(app, p, col) {
        Ok(c) => {
            if let Err(e) = collections::add_items(app, p, &c, &[entry.to_string()], None) {
                tracing::warn!(collection = %col, "adding an upload: {}", e.detail.unwrap_or_default());
            }
        }
        Err(_) => tracing::warn!(collection = %col, "an upload's album is gone"),
    }
}

/// `POST /v1/entries` with a virtual parent: a new album in a set (`kind: folder`), or an entry added (`copyOf`).
pub fn create(
    app: &App,
    p: &Principal,
    parent: &str,
    name: Option<String>,
    kind: Option<Kind>,
    copy_of: Option<String>,
) -> ApiResult<Entry> {
    check(p)?;
    if date_of(parent).is_some() {
        return Err(ApiError::conflict(
            "the By date folders show photos by the day they were taken: nothing can be put in them",
        )
        .code("read-only-collection"));
    }
    match (copy_of, kind) {
        (Some(src), _) => {
            let c = writable_album(app, p, parent)?;
            collections::add_items(app, p, &c, std::slice::from_ref(&src), None)?;
            let row = app.db.read(|cn| Ok(load(cn, p, &src)))??;
            Ok(app.db.read(|cn| Ok(to_api(app, cn, &row, p)?))?)
        }
        (None, Some(Kind::Folder)) => {
            let set = if parent == ROOT {
                None
            } else {
                let s = collections::editable(app, p, parent)?;
                if s.kind != ColKind::Set {
                    return Err(ApiError::conflict(format!(
                        "{} is an album: albums go at the top or in a set",
                        s.name
                    ))
                    .code("read-only-collection"));
                }
                Some(s.id)
            };
            let c = collections::create(
                app,
                p,
                collections::NewCol {
                    kind: "album".into(),
                    name: name.ok_or_else(|| ApiError::invalid("a new folder needs a name"))?,
                    parent: set,
                    ..Default::default()
                },
            )?;
            folder(app, p, &c)
        }
        _ => Err(ApiError::invalid(
            "give kind: \"folder\" with a name, or copyOf",
        )),
    }
}

/// `PATCH /v1/entries/col_…`: rename, move into a set, restore.
pub fn patch(
    app: &Arc<App>,
    p: &Principal,
    id: &str,
    m: &serde_json::Map<String, serde_json::Value>,
) -> ApiResult<Entry> {
    check(p)?;
    if date_of(id).is_some() {
        return Err(ApiError::conflict("the By date folders cannot be changed")
            .code("read-only-collection"));
    }
    if id == ROOT {
        return Err(
            ApiError::conflict("the Albums folder cannot be changed").code("read-only-collection")
        );
    }
    let mut change = serde_json::Map::new();
    for (k, v) in m {
        match k.as_str() {
            "name" | "trashed" => {
                change.insert(k.clone(), v.clone());
            }
            "parent" => {
                let to = match v.as_str() {
                    Some(ROOT) => serde_json::Value::Null,
                    Some(s) if is_virtual(s) => v.clone(),
                    _ => {
                        return Err(ApiError::conflict(
                            "albums move between sets of albums, not into folders of a library",
                        )
                        .code("read-only-collection"));
                    }
                };
                change.insert("parent".into(), to);
            }
            _ => return Err(ApiError::invalid(format!("{k} is not writable"))),
        }
    }
    let c = collections::update(app, p, id, &change)?;
    folder(app, p, &c)
}

/// `DELETE /v1/entries/col_…`: to the album trash.
pub fn delete(app: &App, p: &Principal, id: &str) -> ApiResult<()> {
    check(p)?;
    if date_of(id).is_some() {
        return Err(ApiError::conflict("the By date folders cannot be changed")
            .code("read-only-collection"));
    }
    if id == ROOT {
        return Err(
            ApiError::conflict("the Albums folder cannot be deleted").code("read-only-collection")
        );
    }
    collections::trash(app, p, id)
}

/// Remembers which album an upload is for, in its tus row, so an upload that finishes after a restart still
/// joins it (docs/proposal.md, 5.1).
pub fn remember_upload(app: &App, tus: &str, col: &str) -> ApiResult<()> {
    app.db.write(|t| {
        t.execute(
            "UPDATE tus SET collection = ? WHERE id = ?",
            params![col, tus],
        )?;
        Ok(())
    })?;
    Ok(())
}

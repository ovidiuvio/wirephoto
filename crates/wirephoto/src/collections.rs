//! Albums, smart albums and sets (docs/proposal.md, 4 and 6.2).
//!
//! A collection holds **references** to files, never copies, so a photo can be in any number of albums.
//! Removing an item never touches the file. A smart album is a saved query, evaluated within what the person
//! looking at it may read, and only its owner changes its rules. A deleted collection goes to the album trash
//! for [`TRASH_DAYS`], like files.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rusqlite::types::Value;
use rusqlite::{OptionalExtension, Row, params};
use serde_json::{Map, Value as J, json};
use wirephoto_api::{ChangeType, Kind};

use crate::accounts::Role;
use crate::app::App;
use crate::db::{self, ENTRY_COLS, ENTRY_FROM, EntryRow};
use crate::http::entries::{decode_cursor, encode_cursor, load, to_api};
use crate::http::error::{ApiError, ApiResult};
use crate::principal::Principal;
use crate::search;
use crate::util;

/// Records a change to a collection in the change log (`topics=collections`, docs/proposal.md 6.8) and wakes
/// the live streams.
pub fn note(app: &App, kind: ChangeType, id: &str) {
    if let Err(e) = app.db.write(|t| {
        db::record_topic(t, "collections", kind, id, "")?;
        Ok(())
    }) {
        tracing::warn!("recording a collection change: {e:#}");
    }
    app.changed();
}

/// Days a deleted collection stays in the album trash.
pub const TRASH_DAYS: i64 = 30;

/// Most items one request adds, moves or removes.
pub const MAX_IDS: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColKind {
    Album,
    Smart,
    Set,
}

impl ColKind {
    pub fn parse(s: &str) -> Option<ColKind> {
        match s {
            "album" => Some(ColKind::Album),
            "smart" => Some(ColKind::Smart),
            "set" => Some(ColKind::Set),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ColKind::Album => "album",
            ColKind::Smart => "smart",
            ColKind::Set => "set",
        }
    }
}

/// A collection as stored.
#[derive(Debug, Clone)]
pub struct Col {
    pub id: String,
    pub kind: ColKind,
    pub parent: Option<String>,
    pub owner: String,
    pub name: String,
    pub description: Option<String>,
    pub rules: Option<String>,
    pub sort: String,
    pub cover: Option<String>,
    pub cover_focus: Option<String>,
    pub landing: Option<String>,
    pub created: i64,
    pub updated: i64,
    pub trashed_at: Option<i64>,
}

const COLS: &str = "id, kind, parent, owner, name, description, rules, sort, cover, cover_focus, landing, created, updated, trashed_at";

fn from_row(r: &Row) -> rusqlite::Result<Col> {
    Ok(Col {
        id: r.get(0)?,
        kind: ColKind::parse(&r.get::<_, String>(1)?).unwrap_or(ColKind::Album),
        parent: r.get(2)?,
        owner: r.get(3)?,
        name: r.get(4)?,
        description: r.get(5)?,
        rules: r.get(6)?,
        sort: r.get(7)?,
        cover: r.get(8)?,
        cover_focus: r.get(9)?,
        landing: r.get(10)?,
        created: r.get(11)?,
        updated: r.get(12)?,
        trashed_at: r.get(13)?,
    })
}

pub fn get(app: &App, id: &str) -> anyhow::Result<Option<Col>> {
    app.state.read(|c| {
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM collections WHERE id = ?"),
            [id],
            from_row,
        )
        .optional()?)
    })
}

fn all(app: &App) -> anyhow::Result<Vec<Col>> {
    app.state.read(|c| {
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM collections ORDER BY name COLLATE NOCASE"
        ))?;
        let rows = st.query_map([], from_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    })
}

/// Whose collections new ones are: the person (the key's owner), `""` before there is an owner.
pub fn me(p: &Principal) -> String {
    p.person.id.clone().unwrap_or_default()
}

/// The caller's own collection (one made before setup belongs to the server's owner).
pub fn is_mine(p: &Principal, c: &Col) -> bool {
    let me = me(p);
    (!me.is_empty() && c.owner == me) || (c.owner.is_empty() && p.person.role == Role::Owner)
}

/// Owner and admins see every collection (docs/proposal.md, 7.2), and items only within what they may read.
fn manager_reads(p: &Principal) -> bool {
    p.person.role.manages() && (p.key.is_none() || p.admin_read())
}

fn manager_writes(p: &Principal) -> bool {
    p.person.role.manages() && (p.key.is_none() || p.admin_write())
}

/// What a share gives the caller on a collection (filled in by shares).
fn shared_role(app: &App, p: &Principal, c: &Col) -> Option<crate::shares::Role> {
    crate::shares::role_for(app, p, &c.id, c.parent.as_deref())
}

pub fn may_see(app: &App, p: &Principal, c: &Col) -> bool {
    is_mine(p, c) || manager_reads(p) || shared_role(app, p, c).is_some()
}

/// May change it: name, items, cover. Rules are its owner's only ([`may_change_rules`]).
pub fn may_edit(app: &App, p: &Principal, c: &Col) -> bool {
    p.is_write()
        && (is_mine(p, c)
            || manager_writes(p)
            || shared_role(app, p, c) == Some(crate::shares::Role::Editor))
}

pub fn may_change_rules(p: &Principal, c: &Col) -> bool {
    p.is_write() && is_mine(p, c)
}

/// Whose eyes a collection's photos are seen through: the caller's own, or, for a collection shared with them,
/// its owner's (a share reaches what it names, and only what its owner may read).
pub fn viewer(app: &App, p: &Principal, c: &Col) -> ApiResult<Principal> {
    if is_mine(p, c) || manager_reads(p) || shared_role(app, p, c).is_none() {
        return Ok(p.clone());
    }
    let owner = if c.owner.is_empty() {
        crate::accounts::owner(&app.state)?
    } else {
        crate::accounts::by_id(&app.state, &c.owner)?
    };
    match owner.filter(|u| !u.disabled) {
        Some(u) => Ok(app.principal(None, Some(u))?),
        None => Err(ApiError::not_found().detail("the person who made this is gone")),
    }
}

/// The collection, if the caller may see it.
pub fn visible(app: &App, p: &Principal, id: &str) -> ApiResult<Col> {
    let c = get(app, id)?.ok_or_else(ApiError::not_found)?;
    if !may_see(app, p, &c) {
        return Err(ApiError::not_found());
    }
    Ok(c)
}

/// The collection, if the caller may change it.
pub fn editable(app: &App, p: &Principal, id: &str) -> ApiResult<Col> {
    let c = visible(app, p, id)?;
    if !may_edit(app, p, &c) {
        return Err(ApiError::forbidden(if p.is_write() {
            "you may view this collection, not change it"
        } else {
            "this key is read-only"
        }));
    }
    Ok(c)
}

/// The collection, if the caller may add to it: those who may change it, and contributors of a share.
pub fn addable(app: &App, p: &Principal, id: &str) -> ApiResult<Col> {
    let c = visible(app, p, id)?;
    if may_edit(app, p, &c)
        || (p.is_write() && shared_role(app, p, &c) == Some(crate::shares::Role::Contributor))
    {
        return Ok(c);
    }
    Err(ApiError::forbidden(if p.is_write() {
        "you may view this collection, not add to it"
    } else {
        "this key is read-only"
    }))
}

/// The caller's collections, not in the trash: their own and those shared with them (the gallery's Albums).
/// `everyone`: every collection, for an owner or admin managing them.
pub fn mine(app: &App, p: &Principal, everyone: bool) -> anyhow::Result<Vec<Col>> {
    Ok(all(app)?
        .into_iter()
        .filter(|c| c.trashed_at.is_none())
        .filter(|c| {
            is_mine(p, c) || shared_role(app, p, c).is_some() || (everyone && manager_reads(p))
        })
        .collect())
}

/// The album IDs an `in:` term means: an album or a set (every album under it) by ID or name.
pub fn resolve_for_query(app: &App, p: &Principal, v: &str) -> ApiResult<Vec<String>> {
    let cols = mine(app, p, false)?;
    let hits: Vec<&Col> = cols
        .iter()
        .filter(|c| c.id == v || c.name.eq_ignore_ascii_case(v))
        .collect();
    let mut out = Vec::new();
    let mut frontier: Vec<String> = Vec::new();
    for c in hits {
        match c.kind {
            ColKind::Album => out.push(c.id.clone()),
            ColKind::Set => frontier.push(c.id.clone()),
            ColKind::Smart => {
                return Err(ApiError::invalid(
                    "in: takes albums and sets; a smart album's rules can be written into the query instead",
                ));
            }
        }
    }
    let mut seen = HashSet::new();
    while let Some(set) = frontier.pop() {
        if !seen.insert(set.clone()) {
            continue;
        }
        for c in cols.iter().filter(|c| c.parent.as_deref() == Some(&set)) {
            match c.kind {
                ColKind::Album => out.push(c.id.clone()),
                ColKind::Set => frontier.push(c.id.clone()),
                ColKind::Smart => {}
            }
        }
    }
    Ok(out)
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// A smart album's rules, compiled for the caller.
pub(crate) fn smart_filter(
    app: &App,
    p: &Principal,
    c: &Col,
    libs: &[String],
) -> ApiResult<search::Compiled> {
    let terms = search::parse(c.rules.as_deref().unwrap_or(""))?;
    search::compile(app, p, &terms, libs)
}

/// How many items the caller sees in each collection: album items in libraries they may read and not in the
/// trash; smart albums' matches; a set's albums.
pub fn counts(app: &App, p: &Principal, cols: &[Col]) -> ApiResult<HashMap<String, i64>> {
    let mut out = HashMap::new();
    let mut own = Vec::new();
    for c in cols {
        if through_share(app, p, c) {
            let v = viewer(app, p, c)?;
            out.extend(counts_as(app, &v, std::slice::from_ref(c))?);
        } else {
            own.push(c.clone());
        }
    }
    out.extend(counts_as(app, p, &own)?);
    Ok(out)
}

/// Seen only through a share: the caller would not see it otherwise.
fn through_share(app: &App, p: &Principal, c: &Col) -> bool {
    !is_mine(p, c) && !manager_reads(p) && shared_role(app, p, c).is_some()
}

fn counts_as(app: &App, p: &Principal, cols: &[Col]) -> anyhow::Result<HashMap<String, i64>> {
    let libs = p.readable();
    let mut out = HashMap::new();
    let albums: Vec<&str> = cols
        .iter()
        .filter(|c| c.kind == ColKind::Album)
        .map(|c| c.id.as_str())
        .collect();
    if !albums.is_empty() && !libs.is_empty() {
        app.db.read(|cn| {
            let mut args: Vec<Value> = albums.iter().map(|s| Value::Text(s.to_string())).collect();
            args.extend(libs.iter().cloned().map(Value::Text));
            let mut st = cn.prepare(&format!(
                "SELECT ci.collection, COUNT(*) FROM st.collection_items ci JOIN entries e ON e.id = ci.entry
                 WHERE ci.collection IN ({}) AND e.library IN ({}) AND e.trashed_at IS NULL AND e.missing = 0
                 GROUP BY ci.collection",
                marks(albums.len()),
                marks(libs.len())
            ))?;
            for r in st.query_map(rusqlite::params_from_iter(args.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })? {
                let (id, n) = r?;
                out.insert(id, n);
            }
            Ok(())
        })?;
    }
    for c in cols {
        match c.kind {
            ColKind::Album => {
                out.entry(c.id.clone()).or_insert(0);
            }
            ColKind::Set => {
                let n = app.state.read(|cn| {
                    Ok(cn.query_row(
                        "SELECT COUNT(*) FROM collections WHERE parent = ? AND trashed_at IS NULL",
                        [&c.id],
                        |r| r.get::<_, i64>(0),
                    )?)
                })?;
                out.insert(c.id.clone(), n);
            }
            ColKind::Smart => {
                let n = smart_count(app, p, c, &libs).unwrap_or(0);
                out.insert(c.id.clone(), n);
            }
        }
    }
    Ok(out)
}

/// Smart album counts, cached per album and reader's libraries until the index or annotations change (and at
/// most every few seconds while they do), never computed twice for one state.
#[derive(Default)]
pub struct CountCache {
    map: parking_lot::Mutex<HashMap<String, (u64, std::time::Instant, i64)>>,
}

fn smart_count(app: &App, p: &Principal, c: &Col, libs: &[String]) -> ApiResult<i64> {
    if libs.is_empty() {
        return Ok(0);
    }
    let key = format!("{}|{}|{}|{}", c.id, c.updated, me(p), libs.join(","));
    let writes = app.writes();
    if let Some((w, at, n)) = app.collection_counts.map.lock().get(&key)
        && (*w == writes || at.elapsed() < std::time::Duration::from_secs(5))
    {
        return Ok(*n);
    }
    let f = smart_filter(app, p, c, libs)?;
    let mut wh = vec![
        format!("e.library IN ({})", marks(libs.len())),
        "e.missing = 0".to_string(),
        format!("e.kind != {}", crate::kind::to_i64(Kind::Folder)),
    ];
    if !f.trashed {
        wh.push("e.trashed_at IS NULL".into());
    }
    let mut args: Vec<Value> = libs.iter().cloned().map(Value::Text).collect();
    wh.extend(f.wh);
    args.extend(f.args);
    let n = app.db.read(|cn| {
        Ok(cn.query_row(
            &format!("SELECT COUNT(*) FROM entries e WHERE {}", wh.join(" AND ")),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get::<_, i64>(0),
        )?)
    })?;
    app.collection_counts
        .map
        .lock()
        .insert(key, (writes, std::time::Instant::now(), n));
    Ok(n)
}

/// The entry shown on a collection's card: its cover when the caller may read it, else its first item.
fn cover_row(app: &App, p: &Principal, c: &Col, libs: &[String]) -> ApiResult<Option<EntryRow>> {
    if libs.is_empty() || c.kind == ColKind::Set {
        return Ok(None);
    }
    if let Some(id) = &c.cover
        && let Ok(row) = app.db.read(|cn| Ok(load(cn, p, id)))?
        && !row.is_trashed()
    {
        return Ok(Some(row));
    }
    let mut args: Vec<Value> = vec![];
    let sql = match c.kind {
        ColKind::Album => {
            args.push(c.id.clone().into());
            args.extend(libs.iter().cloned().map(Value::Text));
            format!(
                "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} JOIN st.collection_items ci ON ci.entry = e.id
                 WHERE ci.collection = ? AND e.library IN ({}) AND e.trashed_at IS NULL AND e.missing = 0
                 AND e.previewable = 1 ORDER BY ci.position LIMIT 1",
                marks(libs.len())
            )
        }
        _ => {
            let f = smart_filter(app, p, c, libs)?;
            args.extend(libs.iter().cloned().map(Value::Text));
            let mut wh = vec![
                format!("e.library IN ({})", marks(libs.len())),
                "e.trashed_at IS NULL AND e.missing = 0 AND e.previewable = 1".to_string(),
            ];
            wh.extend(f.wh);
            args.extend(f.args);
            format!(
                "SELECT {ENTRY_COLS} FROM {ENTRY_FROM} WHERE {} ORDER BY e.sort_taken DESC LIMIT 1",
                wh.join(" AND ")
            )
        }
    };
    Ok(app.db.read(|cn| {
        Ok(cn
            .query_row(
                &sql,
                rusqlite::params_from_iter(args.iter()),
                EntryRow::from_row,
            )
            .optional()?)
    })?)
}

fn time(secs: i64) -> String {
    util::rfc3339_ns(secs.saturating_mul(1_000_000_000))
}

/// Collections as the API shows them.
pub fn to_json(app: &App, p: &Principal, cols: &[Col]) -> ApiResult<Vec<J>> {
    let counts = counts(app, p, cols)?;
    let names: HashMap<String, String> = crate::accounts::list(&app.state)?
        .into_iter()
        .map(|u| (u.id, u.display))
        .collect();
    let owner_id = app.owner_id().unwrap_or_default();
    let shared: HashSet<String> = crate::shares::shared_targets(app)?;
    let mut out = Vec::new();
    for c in cols {
        let v = viewer(app, p, c)?;
        let cover = match cover_row(app, &v, c, &v.readable())? {
            Some(row) => {
                let e = app.db.read(|cn| Ok(to_api(app, cn, &row, p)?))?;
                Some(json!({
                    "id": e.id,
                    "preview": e.urls.and_then(|u| u.preview),
                    "color": e.media.and_then(|m| m.color),
                    "focus": c.cover_focus,
                }))
            }
            None => None,
        };
        let owner = if c.owner.is_empty() {
            owner_id.clone()
        } else {
            c.owner.clone()
        };
        let access = if may_edit(app, p, c) { "edit" } else { "view" };
        out.push(json!({
            "id": c.id,
            "kind": c.kind.as_str(),
            "parent": c.parent,
            "owner": {"id": owner, "name": names.get(&owner).cloned().unwrap_or_default()},
            "mine": is_mine(p, c),
            // Through a share: viewer, contributor or editor.
            "role": shared_role(app, p, c).map(|r| r.as_str()),
            "access": access,
            "name": c.name,
            "description": c.description,
            "rules": c.rules,
            "sort": c.sort,
            "cover": cover,
            "landing": c.landing,
            "count": counts.get(&c.id).copied().unwrap_or(0),
            "shared": shared.contains(&c.id),
            "created": time(c.created),
            "updated": time(c.updated),
            "trashed": c.trashed_at.map(time),
        }));
    }
    Ok(out)
}

fn clean_name(s: &str) -> ApiResult<String> {
    let n = s.trim();
    if n.is_empty() || n.chars().count() > 200 {
        return Err(ApiError::invalid("a name is 1 to 200 characters"));
    }
    Ok(n.to_string())
}

fn check_sort(s: &str, kind: ColKind) -> ApiResult<()> {
    let ok = matches!(
        s,
        "taken" | "-taken" | "name" | "-name" | "added" | "-added"
    ) || (s == "custom" && kind == ColKind::Album);
    if !ok {
        return Err(ApiError::invalid(
            "sort is taken, -taken, name, -name, added, -added, or custom (albums)",
        ));
    }
    Ok(())
}

/// A parent for a collection: a set the caller may change, never the collection itself or one inside it.
fn check_parent(app: &App, p: &Principal, parent: &str, moving: Option<&str>) -> ApiResult<()> {
    let set = editable(app, p, parent)?;
    if set.kind != ColKind::Set {
        return Err(ApiError::invalid("a parent is a set"));
    }
    if let Some(me) = moving {
        let mut cur = Some(set);
        while let Some(c) = cur {
            if c.id == me {
                return Err(ApiError::invalid("a set cannot go inside itself"));
            }
            cur = match c.parent {
                Some(pid) => get(app, &pid)?,
                None => None,
            };
        }
    }
    Ok(())
}

/// What a new collection is made of.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCol {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub rules: Option<String>,
    #[serde(default)]
    pub sort: Option<String>,
    /// Items to start an album with: one call, so it never exists empty (6.13).
    #[serde(default)]
    pub items: Vec<String>,
}

/// Makes a collection.
pub fn create(app: &App, p: &Principal, n: NewCol) -> ApiResult<Col> {
    if !p.is_write() {
        return Err(ApiError::forbidden("this key is read-only"));
    }
    if p.person.id.is_none() && p.person.role != Role::Owner {
        return Err(ApiError::forbidden("collections belong to a person"));
    }
    let kind =
        ColKind::parse(&n.kind).ok_or_else(|| ApiError::invalid("kind is album, smart or set"))?;
    let name = clean_name(&n.name)?;
    let sort = n.sort.unwrap_or_else(|| {
        if kind == ColKind::Album {
            "custom"
        } else {
            "-taken"
        }
        .into()
    });
    check_sort(&sort, kind)?;
    if let Some(parent) = &n.parent {
        check_parent(app, p, parent, None)?;
    }
    let rules = match kind {
        ColKind::Smart => {
            let r = n.rules.unwrap_or_default();
            let terms = search::parse(&r)?;
            if terms.is_empty() {
                return Err(ApiError::invalid(
                    "a smart album needs rules: a query like rating:>=4 taken:2026",
                ));
            }
            search::compile(app, p, &terms, &p.readable())?;
            Some(r)
        }
        _ if n.rules.is_some() => return Err(ApiError::invalid("only smart albums have rules")),
        _ => None,
    };
    if kind != ColKind::Album && !n.items.is_empty() {
        return Err(ApiError::invalid("only albums hold items"));
    }
    let rows = item_rows(app, p, &n.items)?;
    let id = util::random_id("col_");
    let now = util::now_secs();
    let owner = me(p);
    app.state.write(|t| {
        t.execute(
            "INSERT INTO collections (id, kind, parent, owner, name, description, rules, sort, created, updated)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, kind.as_str(), n.parent, owner, name, n.description, rules, sort, now, now],
        )?;
        insert_items(t, &id, &rows, None, &p.id, now)?;
        Ok(())
    })?;
    note(app, ChangeType::Created, &id);
    get(app, &id)?.ok_or_else(ApiError::internal)
}

/// Entries the caller may read, as files to put in an album (folders cannot be).
fn item_rows(app: &App, p: &Principal, ids: &[String]) -> ApiResult<Vec<EntryRow>> {
    if ids.len() > MAX_IDS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_IDS} items at once"
        )));
    }
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    app.db.read(|c| {
        for id in ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            let row = match load(c, p, id) {
                Ok(r) => r,
                Err(e) => return Ok(Err(e.detail(format!("{id}: not found")))),
            };
            if row.kind == Kind::Folder {
                return Ok(Err(ApiError::invalid(format!(
                    "{} is a folder: albums hold files",
                    row.name
                ))));
            }
            rows.push(row);
        }
        Ok(Ok(()))
    })??;
    Ok(rows)
}

/// Adds rows not there yet, before `before` (an item) or at the end. Returns how many were added.
fn insert_items(
    t: &rusqlite::Connection,
    col: &str,
    rows: &[EntryRow],
    before: Option<&str>,
    by: &str,
    now: i64,
) -> rusqlite::Result<usize> {
    let mut fresh: Vec<&EntryRow> = Vec::new();
    for r in rows {
        let there: bool = t
            .query_row(
                "SELECT 1 FROM collection_items WHERE collection = ? AND entry = ?",
                params![col, r.id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !there {
            fresh.push(r);
        }
    }
    if fresh.is_empty() {
        return Ok(0);
    }
    let positions = slots(t, col, before, fresh.len())?;
    for (r, pos) in fresh.iter().zip(positions) {
        t.execute(
            "INSERT INTO collection_items (collection, entry, size, name, sha256, position, added_by, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![col, r.id, r.size as i64, r.name, r.sha256, pos, by, now],
        )?;
    }
    t.execute(
        "UPDATE collections SET updated = ? WHERE id = ?",
        params![now, col],
    )?;
    Ok(fresh.len())
}

/// `n` positions, in order, before the item `before` (after the one ahead of it), or after the last.
fn slots(
    t: &rusqlite::Connection,
    col: &str,
    before: Option<&str>,
    n: usize,
) -> rusqlite::Result<Vec<f64>> {
    let at: Option<f64> = match before {
        Some(b) => t
            .query_row(
                "SELECT position FROM collection_items WHERE collection = ? AND entry = ?",
                params![col, b],
                |r| r.get(0),
            )
            .optional()?,
        None => None,
    };
    Ok(match at {
        Some(hi) => {
            let lo: f64 = t
                .query_row(
                    "SELECT MAX(position) FROM collection_items WHERE collection = ? AND position < ?",
                    params![col, hi],
                    |r| r.get::<_, Option<f64>>(0),
                )?
                .unwrap_or(hi - 1.0);
            let step = (hi - lo) / (n as f64 + 1.0);
            (1..=n).map(|i| lo + step * i as f64).collect()
        }
        None => {
            let max: f64 = t
                .query_row(
                    "SELECT MAX(position) FROM collection_items WHERE collection = ?",
                    [col],
                    |r| r.get::<_, Option<f64>>(0),
                )?
                .unwrap_or(0.0);
            (1..=n).map(|i| max + i as f64).collect()
        }
    })
}

/// Adds entries to an album (idempotent). Returns (added, already there).
pub fn add_items(
    app: &App,
    p: &Principal,
    c: &Col,
    ids: &[String],
    before: Option<&str>,
) -> ApiResult<(usize, usize)> {
    match c.kind {
        ColKind::Album => {}
        ColKind::Smart => {
            return Err(ApiError::conflict(
                "a smart album's items are its rules' matches: change the rules instead",
            )
            .code("smart-collection"));
        }
        ColKind::Set => return Err(ApiError::invalid("a set holds albums, not photos")),
    }
    let rows = item_rows(app, p, ids)?;
    let n = rows.len();
    let added = app.state.write(|t| {
        Ok(insert_items(
            t,
            &c.id,
            &rows,
            before,
            &p.id,
            util::now_secs(),
        )?)
    })?;
    note(app, ChangeType::Updated, &c.id);
    Ok((added, n - added))
}

/// Moves items before `before`, or to the end. Turns the album to custom order.
pub fn move_items(app: &App, c: &Col, ids: &[String], before: Option<&str>) -> ApiResult<()> {
    if c.kind != ColKind::Album {
        return Err(
            ApiError::conflict("only an album has an order of its own").code("smart-collection")
        );
    }
    if ids.len() > MAX_IDS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_IDS} items at once"
        )));
    }
    if before.is_some_and(|b| ids.iter().any(|i| i == b)) {
        return Err(ApiError::invalid("before is one of the items moved"));
    }
    app.state.write(|t| {
        let positions = slots(t, &c.id, before, ids.len())?;
        for (id, pos) in ids.iter().zip(positions) {
            t.execute(
                "UPDATE collection_items SET position = ? WHERE collection = ? AND entry = ?",
                params![pos, c.id, id],
            )?;
        }
        t.execute(
            "UPDATE collections SET sort = 'custom', updated = ? WHERE id = ?",
            params![util::now_secs(), c.id],
        )?;
        Ok(())
    })?;
    note(app, ChangeType::Updated, &c.id);
    Ok(())
}

pub fn caption_item(app: &App, c: &Col, id: &str, caption: Option<String>) -> ApiResult<()> {
    let n = app.state.write(|t| {
        Ok(t.execute(
            "UPDATE collection_items SET caption = ? WHERE collection = ? AND entry = ?",
            params![caption.filter(|s| !s.trim().is_empty()), c.id, id],
        )?)
    })?;
    if n == 0 {
        return Err(ApiError::not_found().detail("not in this album"));
    }
    note(app, ChangeType::Updated, &c.id);
    Ok(())
}

/// Takes items out of an album (the files are untouched). Returns how many were in it.
pub fn remove_items(app: &App, c: &Col, ids: &[String]) -> ApiResult<usize> {
    if c.kind != ColKind::Album {
        return Err(
            ApiError::conflict("a smart album's items are its rules' matches")
                .code("smart-collection"),
        );
    }
    if ids.len() > MAX_IDS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_IDS} items at once"
        )));
    }
    let n = app.state.write(|t| {
        let mut n = 0;
        for id in ids {
            n += t.execute(
                "DELETE FROM collection_items WHERE collection = ? AND entry = ?",
                params![c.id, id],
            )?;
        }
        if n > 0 {
            t.execute(
                "UPDATE collections SET updated = ?, cover = CASE WHEN cover IN (SELECT value FROM json_each(?)) THEN NULL ELSE cover END WHERE id = ?",
                params![util::now_secs(), serde_json::to_string(ids)?, c.id],
            )?;
        }
        Ok(n)
    })?;
    note(app, ChangeType::Updated, &c.id);
    Ok(n)
}

/// `PATCH /v1/collections/{id}`: name, description, rules (its owner only), sort, cover, coverFocus, landing,
/// parent, `trashed: false` (restore).
pub fn update(app: &Arc<App>, p: &Principal, id: &str, m: &Map<String, J>) -> ApiResult<Col> {
    let c = editable(app, p, id)?;
    let s = |k: &str| -> ApiResult<Option<Option<String>>> {
        match m.get(k) {
            None => Ok(None),
            Some(J::Null) => Ok(Some(None)),
            Some(J::String(s)) => Ok(Some(Some(s.clone()))),
            _ => Err(ApiError::invalid(format!("{k} is a string or null"))),
        }
    };
    for k in m.keys() {
        if !matches!(
            k.as_str(),
            "name"
                | "description"
                | "rules"
                | "sort"
                | "cover"
                | "coverFocus"
                | "landing"
                | "parent"
                | "trashed"
        ) {
            return Err(ApiError::invalid(format!("{k} is not writable")));
        }
    }
    let mut sets: Vec<(&str, Value)> = Vec::new();
    if let Some(n) = s("name")? {
        sets.push(("name", clean_name(&n.unwrap_or_default())?.into()));
    }
    if let Some(d) = s("description")? {
        sets.push(("description", d.filter(|d| !d.trim().is_empty()).into()));
    }
    if let Some(r) = s("rules")? {
        if c.kind != ColKind::Smart {
            return Err(ApiError::invalid("only smart albums have rules"));
        }
        if !may_change_rules(p, &c) {
            return Err(ApiError::forbidden(
                "only its owner changes a smart album's rules, so sharing one never widens what anyone sees",
            ));
        }
        let r = r.unwrap_or_default();
        let terms = search::parse(&r)?;
        if terms.is_empty() {
            return Err(ApiError::invalid("a smart album needs rules"));
        }
        search::compile(app, p, &terms, &p.readable())?;
        sets.push(("rules", r.into()));
    }
    if let Some(so) = s("sort")? {
        let so = so.unwrap_or_else(|| "-taken".into());
        check_sort(&so, c.kind)?;
        sets.push(("sort", so.into()));
    }
    if let Some(cv) = s("cover")? {
        if let Some(e) = &cv {
            let row = app.db.read(|cn| Ok(load(cn, p, e)))??;
            if row.kind == Kind::Folder {
                return Err(ApiError::invalid("a cover is a photo"));
            }
        }
        sets.push(("cover", cv.into()));
    }
    if let Some(f) = s("coverFocus")? {
        sets.push(("cover_focus", f.into()));
    }
    if let Some(l) = s("landing")? {
        if let Some(e) = &l {
            let row = app.db.read(|cn| Ok(load(cn, p, e)))??;
            if row.kind != Kind::Folder || row.is_trashed() {
                return Err(ApiError::invalid("a landing folder is a folder"));
            }
            crate::write::writable(app, p, &row)?;
        }
        sets.push(("landing", l.into()));
    }
    if let Some(par) = s("parent")? {
        if let Some(pp) = &par {
            check_parent(app, p, pp, Some(&c.id))?;
        }
        sets.push(("parent", par.into()));
    }
    match m.get("trashed") {
        None => {}
        Some(J::Bool(false)) => sets.push(("trashed_at", Value::Null)),
        Some(J::Bool(true)) => sets.push(("trashed_at", util::now_secs().into())),
        _ => return Err(ApiError::invalid("trashed is true or false")),
    }
    if !sets.is_empty() {
        let now = util::now_secs();
        app.state.write(|t| {
            for (col, v) in &sets {
                t.execute(
                    &format!("UPDATE collections SET {col} = ? WHERE id = ?"),
                    params![v, c.id],
                )?;
            }
            t.execute(
                "UPDATE collections SET updated = ? WHERE id = ?",
                params![now, c.id],
            )?;
            Ok(())
        })?;
        note(app, ChangeType::Updated, &c.id);
    }
    get(app, &c.id)?.ok_or_else(ApiError::not_found)
}

/// To the album trash (a set takes what is in it along).
pub fn trash(app: &App, p: &Principal, id: &str) -> ApiResult<()> {
    let c = editable(app, p, id)?;
    if c.trashed_at.is_some() {
        return Err(ApiError::conflict(
            "already in the album trash; restore it with PATCH {\"trashed\": false}",
        ));
    }
    app.state.write(|t| {
        t.execute(
            "UPDATE collections SET trashed_at = ? WHERE id = ?",
            params![util::now_secs(), c.id],
        )?;
        Ok(())
    })?;
    note(app, ChangeType::Deleted, &c.id);
    Ok(())
}

/// Deletes for good what has been in the album trash longer than [`TRASH_DAYS`].
pub fn purge(app: &App) -> anyhow::Result<usize> {
    let cutoff = util::now_secs() - TRASH_DAYS * 86400;
    app.state.write(|t| {
        let ids: Vec<String> = {
            let mut st = t.prepare(
                "SELECT id FROM collections WHERE trashed_at IS NOT NULL AND trashed_at < ?",
            )?;
            st.query_map([cutoff], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        for id in &ids {
            t.execute("DELETE FROM collection_items WHERE collection = ?", [id])?;
            t.execute(
                "UPDATE collections SET parent = NULL WHERE parent = ?",
                [id],
            )?;
            t.execute("DELETE FROM collections WHERE id = ?", [id])?;
        }
        Ok(ids.len())
    })
}

/// For each of the caller's albums that holds any of `ids`, how many (the picker's ticks, 6.13).
pub fn holding(app: &App, p: &Principal, ids: &[String]) -> ApiResult<Vec<J>> {
    if ids.len() > MAX_IDS {
        return Err(ApiError::invalid(format!("at most {MAX_IDS} ids")));
    }
    let mine: HashMap<String, Col> = mine(app, p, false)?
        .into_iter()
        .filter(|c| c.kind == ColKind::Album)
        .map(|c| (c.id.clone(), c))
        .collect();
    let pairs: Vec<(String, String)> = app.state.read(|c| {
        let mut out = Vec::new();
        for chunk in ids.chunks(500) {
            let mut st = c.prepare(&format!(
                "SELECT collection, entry FROM collection_items WHERE entry IN ({})",
                marks(chunk.len())
            ))?;
            for r in st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                Ok((r.get(0)?, r.get(1)?))
            })? {
                out.push(r?);
            }
        }
        Ok(out)
    })?;
    let mut by: HashMap<String, Vec<String>> = HashMap::new();
    for (c, e) in pairs {
        by.entry(c).or_default().push(e);
    }
    // Per album: how many of the ids it holds, and which (so an Undo can put back exactly what it held).
    let mut out: Vec<J> = by
        .into_iter()
        .filter_map(|(id, held)| {
            mine.get(&id).map(|c| {
                json!({"id": id, "name": c.name, "count": held.len(), "of": ids.len(), "entries": held})
            })
        })
        .collect();
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(out)
}

/// The albums the caller can see that hold the entry (the viewer's info panel).
pub fn of_entry(app: &App, p: &Principal, entry: &str) -> ApiResult<Vec<Col>> {
    let holders: HashSet<String> = app.state.read(|c| {
        let mut st = c.prepare("SELECT collection FROM collection_items WHERE entry = ?")?;
        let rows = st
            .query_map([entry], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    })?;
    Ok(mine(app, p, false)?
        .into_iter()
        .filter(|c| holders.contains(&c.id))
        .collect())
}

/// For each entry, how many of the caller's albums hold it (`include=albums`).
pub fn album_counts(
    app: &App,
    p: &Principal,
    ids: &[String],
) -> anyhow::Result<HashMap<String, u32>> {
    let visible: HashSet<String> = mine(app, p, false)?
        .into_iter()
        .filter(|c| c.kind == ColKind::Album)
        .map(|c| c.id)
        .collect();
    let mut out = HashMap::new();
    if visible.is_empty() {
        return Ok(out);
    }
    app.state.read(|c| {
        for chunk in ids.chunks(500) {
            let mut st = c.prepare(&format!(
                "SELECT entry, collection FROM collection_items WHERE entry IN ({})",
                marks(chunk.len())
            ))?;
            for r in st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (e, col) = r?;
                if visible.contains(&col) {
                    *out.entry(e).or_insert(0) += 1;
                }
            }
        }
        Ok(())
    })?;
    Ok(out)
}

/// What `GET /v1/collections/{id}/items` takes: order, paging, and the filters of `/v1/entries`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemsQuery {
    pub sort: Option<String>,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub include: Option<String>,
    pub trashed: Option<bool>,
    pub q: Option<String>,
    pub rating: Option<String>,
    pub flag: Option<String>,
    pub label: Option<String>,
    pub keyword: Option<String>,
    pub favourite: Option<bool>,
}

impl ItemsQuery {
    pub fn filters(&self) -> search::Filters {
        search::Filters {
            q: self.q.clone(),
            rating: self.rating.clone(),
            flag: self.flag.clone(),
            label: self.label.clone(),
            keyword: self.keyword.clone(),
            favourite: self.favourite,
        }
    }
}

/// A page of a collection's items, as entries with `item` (albums), within what the caller may read.
pub fn items(
    app: &App,
    p: &Principal,
    c: &Col,
    q: &ItemsQuery,
) -> ApiResult<(Vec<wirephoto_api::Entry>, Option<String>)> {
    if c.kind == ColKind::Set {
        return Err(ApiError::invalid(
            "a set holds albums: list them with GET /v1/collections?parent=",
        ));
    }
    let limit = q.limit.unwrap_or(crate::http::entries::PAGE_DEFAULT);
    if !(1..=crate::http::entries::PAGE_MAX).contains(&limit) {
        return Err(ApiError::invalid(format!(
            "limit is 1 to {}",
            crate::http::entries::PAGE_MAX
        )));
    }
    // A collection shared with the caller shows what its owner may read (and the caller then reaches those
    // photos through the share).
    let v = viewer(app, p, c)?;
    let libs = v.readable();
    if libs.is_empty() {
        return Ok((vec![], None));
    }
    let album = c.kind == ColKind::Album;
    let sort = q.sort.clone().unwrap_or_else(|| c.sort.clone());
    let (name, desc) = sort
        .strip_prefix('-')
        .map(|n| (n, true))
        .unwrap_or((sort.as_str(), false));
    let expr = match name {
        "custom" | "position" if album => "ci.position",
        "custom" | "position" => "e.sort_taken",
        "taken" => "e.sort_taken",
        "name" => "e.name",
        "added" if album => "ci.added_at",
        "added" => "e.sort_taken",
        "modified" => "e.mtime_ns",
        "size" => "e.size",
        _ => return Err(ApiError::invalid(format!("unknown sort {name}"))),
    };
    let desc = desc || (!album && matches!(name, "custom" | "position"));
    let mut wh: Vec<String> = vec![
        format!("e.library IN ({})", marks(libs.len())),
        "e.missing = 0".into(),
        format!("e.kind != {}", crate::kind::to_i64(Kind::Folder)),
    ];
    let mut args: Vec<Value> = Vec::new();
    let from = if album {
        args.push(c.id.clone().into());
        format!("{ENTRY_FROM} JOIN st.collection_items ci ON ci.entry = e.id AND ci.collection = ?")
    } else {
        ENTRY_FROM.to_string()
    };
    args.extend(libs.iter().cloned().map(Value::Text));
    let mut trashed = q.trashed.unwrap_or(false);
    if c.kind == ColKind::Smart {
        let f = smart_filter(app, &v, c, &libs)?;
        trashed |= f.trashed;
        wh.extend(f.wh);
        args.extend(f.args);
    }
    let f = q.filters().compile(app, p, &libs)?;
    trashed |= f.trashed;
    wh.extend(f.wh);
    args.extend(f.args);
    if !trashed {
        wh.push("e.trashed_at IS NULL".into());
    }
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
    let item_cols = if album {
        "ci.position, ci.caption, ci.added_by, ci.added_at"
    } else {
        "NULL, NULL, NULL, NULL"
    };
    let sql = format!(
        "SELECT {ENTRY_COLS}, {expr}, {item_cols} FROM {from} WHERE {} ORDER BY {expr} {dir}, e.rowid {dir} LIMIT {}",
        wh.join(" AND "),
        limit + 1
    );
    let (mut entries, next) = app.db.read(|cn| {
        let mut st = cn.prepare(&sql)?;
        let mut rows: Vec<(EntryRow, Value, Option<J>)> = st
            .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                let n = db::ENTRY_COL_COUNT;
                let item = match r.get::<_, Option<f64>>(n + 1)? {
                    Some(pos) => Some(json!({
                        "position": pos,
                        "caption": r.get::<_, Option<String>>(n + 2)?,
                        "addedBy": r.get::<_, Option<String>>(n + 3)?,
                        "addedAt": r.get::<_, Option<i64>>(n + 4)?.map(time),
                    })),
                    None => None,
                };
                Ok((EntryRow::from_row(r)?, r.get::<_, Value>(n)?, item))
            })?
            .collect::<Result<_, _>>()?;
        let next = if rows.len() > limit as usize {
            rows.truncate(limit as usize);
            rows.last().map(|(r, v, _)| encode_cursor(v, r.rowid))
        } else {
            None
        };
        let mut out = Vec::with_capacity(rows.len());
        for (r, _, item) in rows {
            let mut e = to_api(app, cn, &r, p)?;
            e.item = item;
            out.push(e);
        }
        Ok((out, next))
    })?;
    crate::http::entries::decorate(app, p, &mut entries, q.include.as_deref())?;
    Ok((entries, next))
}

fn folder_name(album: &str) -> String {
    let n: String = album
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let n = n.trim_start_matches('.').trim().to_string();
    if crate::fsx::valid_name(&n) {
        n
    } else {
        "Album".to_string()
    }
}

/// The folder uploads into an album land in (UI 1.9): its landing folder if the uploader may write it, else, when
/// it has none, a folder named after the album in the uploader's upload folder, made now and kept as the album's
/// landing folder (so renaming the album later does not move uploads). `409 no-landing-folder` otherwise.
pub fn landing(app: &Arc<App>, p: &Principal, collection: &str) -> ApiResult<EntryRow> {
    let c = addable(app, p, collection)?;
    if c.kind != ColKind::Album {
        return Err(ApiError::conflict(format!(
            "{} is a {}: uploads go into albums",
            c.name,
            if c.kind == ColKind::Smart {
                "smart album"
            } else {
                "set"
            }
        ))
        .code("read-only-collection"));
    }
    if let Some(l) = &c.landing {
        let row = app.db.read(|cn| Ok(load(cn, p, l)));
        return match row {
            Ok(Ok(row)) if row.kind == Kind::Folder && !row.is_trashed() && crate::write::writable(app, p, &row).is_ok() => Ok(row),
            _ => Err(ApiError::conflict(format!(
                "uploads into {} go to its landing folder, which you may not write or which is gone: ask its owner to pick another (Album › Landing folder)",
                c.name
            ))
            .code("no-landing-folder")),
        };
    }
    let folder = folder_name(&c.name);
    let row = crate::http::views::upload_folder(app, p, &[&folder], &[&folder]).map_err(|e| {
        if e.status.as_u16() == 403 {
            ApiError::conflict(format!(
                "{} has no landing folder and you have no upload folder: pick a landing folder for it (Album › Landing folder)",
                c.name
            ))
            .code("no-landing-folder")
        } else {
            e
        }
    })?;
    app.state.write(|t| {
        t.execute(
            "UPDATE collections SET landing = ? WHERE id = ? AND landing IS NULL",
            params![row.id, c.id],
        )?;
        Ok(())
    })?;
    Ok(row)
}

/// A reference whose entry is gone: its key column, entry, size, name, SHA-256.
type Lost = (String, String, i64, String, Option<Vec<u8>>);

/// Re-attaches references whose entry is gone (a move between libraries, a rebuilt index) to a file that matches
/// them, by SHA-256 and size, else by size and name when only one file matches (docs/proposal.md, 5.3). Cheap
/// when nothing is lost: one query per table.
pub fn reattach(app: &App) -> anyhow::Result<usize> {
    let mut fixed = 0;
    for (table, key) in [("collection_items", "collection"), ("annotations", "entry")] {
        let lost: Vec<Lost> = app.db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT s.{key}, s.entry, s.size, s.name, s.sha256 FROM st.{table} s
                 WHERE NOT EXISTS (SELECT 1 FROM entries e WHERE e.id = s.entry) LIMIT 500"
            ))?;
            let rows = st
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })?;
        for (k, old, size, name, sha) in lost {
            let found: Option<String> = app.db.read(|c| {
                if let Some(sha) = &sha {
                    let mut st = c.prepare(
                        "SELECT id FROM entries WHERE sha256 = ? AND size = ? AND missing = 0 LIMIT 2",
                    )?;
                    let ids: Vec<String> = st.query_map(params![sha, size], |r| r.get(0))?.collect::<Result<_, _>>()?;
                    if let Some(first) = ids.first() {
                        return Ok(Some(first.clone()));
                    }
                }
                let mut st =
                    c.prepare("SELECT id FROM entries WHERE size = ? AND name = ? AND missing = 0 AND kind != 0 LIMIT 2")?;
                let ids: Vec<String> = st.query_map(params![size, name], |r| r.get(0))?.collect::<Result<_, _>>()?;
                Ok((ids.len() == 1).then(|| ids[0].clone()))
            })?;
            if let Some(new) = found {
                app.state.write(|t| {
                    let sql = if table == "annotations" {
                        "UPDATE OR IGNORE annotations SET entry = ? WHERE entry = ?".to_string()
                    } else {
                        format!(
                            "UPDATE OR IGNORE {table} SET entry = ? WHERE entry = ? AND {key} = ?"
                        )
                    };
                    if table == "annotations" {
                        t.execute(&sql, params![new, old])?;
                    } else {
                        t.execute(&sql, params![new, old, k])?;
                    }
                    if table == "annotations" {
                        t.execute(
                            "UPDATE OR IGNORE entry_keywords SET entry = ? WHERE entry = ?",
                            params![new, old],
                        )?;
                        t.execute(
                            "UPDATE OR IGNORE favourites SET entry = ? WHERE entry = ?",
                            params![new, old],
                        )?;
                    }
                    Ok(())
                })?;
                fixed += 1;
            }
        }
    }
    Ok(fixed)
}

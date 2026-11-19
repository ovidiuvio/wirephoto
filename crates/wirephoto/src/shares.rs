//! Shares (docs/proposal.md, 6.7 and 7.4): a collection or a folder for someone else.
//!
//! - **With people**: members with a role on an album or a set of albums (viewer, contributor, editor). They see
//!   it in their Albums, and its photos even when they cannot read the library holding them: a share reaches
//!   exactly what it names, and nothing else (invariant 4). Folders are given to people through their library's
//!   access instead (6.12), and a smart album by link (its matches are worked out as its owner's).
//! - **By link**: `/s/<token>` for anyone holding it, optionally with a password and an expiry, previews up to a
//!   size, originals and the zip only when allowed. Guests see share-scoped item IDs (`si_…`) and nothing about
//!   paths, folders, libraries or people.

use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value as J, json};
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::collections::{self, ColKind};
use crate::http::entries::load;
use crate::http::error::{ApiError, ApiResult};
use crate::principal::Principal;
use crate::util;

/// What a member of a share may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Viewer,
    Contributor,
    Editor,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "viewer" => Some(Role::Viewer),
            "contributor" => Some(Role::Contributor),
            "editor" => Some(Role::Editor),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Contributor => "contributor",
            Role::Editor => "editor",
        }
    }
}

/// What a link allows besides looking.
pub const ALLOWS: [&str; 4] = ["originals", "zip", "dates", "captions"];

/// A share as stored.
#[derive(Debug, Clone)]
pub struct Share {
    pub id: String,
    pub target: String,
    pub created_by: String,
    pub title: Option<String>,
    pub link: bool,
    pub password: Option<String>,
    pub epoch: i64,
    pub expires: Option<i64>,
    pub allow: Vec<String>,
    pub max_preview: u32,
    pub created: i64,
    pub revoked: Option<i64>,
}

const COLS: &str = "id, target, created_by, title, token_hash IS NOT NULL, password, epoch, expires, allow, max_preview, created, revoked";

fn from_row(r: &Row) -> rusqlite::Result<Share> {
    Ok(Share {
        id: r.get(0)?,
        target: r.get(1)?,
        created_by: r.get(2)?,
        title: r.get(3)?,
        link: r.get(4)?,
        password: r.get(5)?,
        epoch: r.get(6)?,
        expires: r.get(7)?,
        allow: r
            .get::<_, String>(8)?
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        max_preview: r.get::<_, i64>(9)? as u32,
        created: r.get(10)?,
        revoked: r.get(11)?,
    })
}

impl Share {
    pub fn live(&self) -> bool {
        self.revoked.is_none() && self.expires.is_none_or(|e| e > util::now_secs())
    }

    pub fn allows(&self, what: &str) -> bool {
        self.allow.iter().any(|a| a == what)
    }
}

pub fn get(app: &App, id: &str) -> anyhow::Result<Option<Share>> {
    app.state.read(|c| {
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM shares WHERE id = ?"),
            [id],
            from_row,
        )
        .optional()?)
    })
}

fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// The live share a link token opens.
pub fn by_token(app: &App, token: &str) -> anyhow::Result<Option<Share>> {
    if token.len() > 64 {
        return Ok(None);
    }
    let s: Option<Share> = app.state.read(|c| {
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM shares WHERE token_hash = ?"),
            [token_hash(token)],
            from_row,
        )
        .optional()?)
    })?;
    Ok(s.filter(Share::live))
}

/// The caller's highest role on a collection through shares of it or of the set holding it.
pub fn role_for(app: &App, p: &Principal, collection: &str, parent: Option<&str>) -> Option<Role> {
    let me = p.person.id.as_ref()?;
    let now = util::now_secs();
    app.state
        .read(|c| {
            let mut st = c.prepare(
                "SELECT m.role FROM share_members m JOIN shares s ON s.id = m.share
                 WHERE m.user = ? AND s.target IN (?, ?) AND s.revoked IS NULL AND (s.expires IS NULL OR s.expires > ?)",
            )?;
            let roles: Vec<String> = st
                .query_map(params![me, collection, parent.unwrap_or(collection), now], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            Ok(roles.iter().filter_map(|r| Role::parse(r)).max())
        })
        .ok()
        .flatten()
}

/// Collections and folders with a live share.
pub fn shared_targets(app: &App) -> anyhow::Result<HashSet<String>> {
    let now = util::now_secs();
    app.state.read(|c| {
        let mut st = c.prepare(
            "SELECT DISTINCT target FROM shares WHERE revoked IS NULL AND (expires IS NULL OR expires > ?)",
        )?;
        let rows = st.query_map([now], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(rows)
    })
}

/// Whether a person reaches an entry through an album (or a set of albums) shared with them: what `load` asks
/// when the library itself is not theirs to read. `c` is an index reader (with `state.db` attached).
pub fn reaches(c: &Connection, user: &str, entry: &str) -> rusqlite::Result<bool> {
    Ok(c
        .query_row(
            "SELECT 1 FROM st.share_members m JOIN st.shares s ON s.id = m.share
             JOIN st.collections col ON (col.id = s.target OR col.parent = s.target)
                  AND col.trashed_at IS NULL AND col.kind = 'album'
             JOIN st.collection_items ci ON ci.collection = col.id
             WHERE m.user = ? AND ci.entry = ? AND s.revoked IS NULL AND (s.expires IS NULL OR s.expires > ?)
             LIMIT 1",
            params![user, entry, util::now_secs()],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// What a share's target is.
pub enum Target {
    Collection(collections::Col),
    Folder(crate::db::EntryRow),
}

/// The person who made the share, as a principal: guests and members see what they may read (and no more).
pub fn creator(app: &App, s: &Share) -> ApiResult<Principal> {
    let u = crate::accounts::by_id(&app.state, &s.created_by)?
        .filter(|u| !u.disabled)
        .ok_or_else(|| ApiError::not_found().detail("the person who shared this is gone"))?;
    Ok(app.principal(None, Some(u))?)
}

pub fn target(app: &App, s: &Share, as_: &Principal) -> ApiResult<Target> {
    if s.target.starts_with("col_") {
        let c = collections::get(app, &s.target)?
            .filter(|c| c.trashed_at.is_none())
            .ok_or_else(ApiError::not_found)?;
        Ok(Target::Collection(c))
    } else {
        let row = app.db.read(|c| Ok(load(c, as_, &s.target)))??;
        if row.is_trashed() {
            return Err(ApiError::not_found());
        }
        Ok(Target::Folder(row))
    }
}

/// Who may share `target`: its owner or an editor (collections), or someone who may write the folder's library;
/// keys need the `share` grant.
fn may_share(app: &App, p: &Principal, target: &str) -> ApiResult<()> {
    if let Some(k) = &p.key
        && !k.has("share")
    {
        return Err(ApiError::forbidden(
            "this key may not share (it needs the share grant)",
        ));
    }
    if p.person.id.is_none() {
        return Err(ApiError::forbidden("shares are made by a person"));
    }
    if target.starts_with("col_") {
        let c = collections::visible(app, p, target)?;
        if !(collections::is_mine(p, &c)
            || role_for(app, p, &c.id, c.parent.as_deref()) == Some(Role::Editor)
            || p.admin_write())
        {
            return Err(ApiError::forbidden(
                "only its owner and editors share a collection",
            ));
        }
    } else {
        let row = app.db.read(|c| Ok(load(c, p, target)))??;
        if row.kind != wirephoto_api::Kind::Folder {
            return Err(ApiError::invalid("a share is of a collection or a folder"));
        }
        if !p.may_write(&row.library) && !p.admin_write() {
            return Err(ApiError::forbidden(
                "folders are shared by those who may write their library",
            ));
        }
    }
    Ok(())
}

/// Who may change or revoke a share: who made it, or who may share its target now.
fn may_manage(app: &App, p: &Principal, s: &Share) -> bool {
    p.person.id.as_deref() == Some(s.created_by.as_str())
        || p.admin_write()
        || may_share(app, p, &s.target).is_ok()
}

/// Link options: `{expires, password, allow, maxPreview, title}`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkOptions {
    /// RFC 3339, or null for never.
    #[serde(default)]
    pub expires: Option<Option<String>>,
    #[serde(default)]
    pub password: Option<Option<String>>,
    #[serde(default)]
    pub allow: Option<Vec<String>>,
    #[serde(default)]
    pub max_preview: Option<u32>,
    #[serde(default)]
    pub title: Option<Option<String>>,
    /// A new link: the old one stops working.
    #[serde(default)]
    pub renew: bool,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub user: String,
    pub role: String,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewShare {
    pub target: String,
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub link: Option<LinkOptions>,
}

fn parse_expires(v: &Option<String>) -> ApiResult<Option<i64>> {
    match v {
        None => Ok(None),
        Some(s) => {
            let t = chrono::DateTime::parse_from_rfc3339(s)
                .map_err(|_| ApiError::invalid("expires is an RFC 3339 time, or null"))?
                .timestamp();
            if t <= util::now_secs() {
                return Err(ApiError::invalid("expires is in the past"));
            }
            Ok(Some(t))
        }
    }
}

fn check_members(app: &App, s_target: &str, members: &[Member]) -> ApiResult<Vec<(String, Role)>> {
    let mut out = Vec::new();
    if members.is_empty() {
        return Ok(out);
    }
    if !s_target.starts_with("col_") {
        return Err(ApiError::invalid(
            "folders are given to people through their library's access (Libraries › Access); share a folder by link",
        ));
    }
    if let Some(c) = collections::get(app, s_target)?
        && c.kind == ColKind::Smart
    {
        return Err(ApiError::invalid(
            "a smart album is shared by link; to share its photos with people, make an album of them",
        ));
    }
    for m in members {
        let role = Role::parse(&m.role)
            .ok_or_else(|| ApiError::invalid("role is viewer, contributor or editor"))?;
        let u = crate::accounts::by_id(&app.state, &m.user)?
            .or(crate::accounts::by_name(&app.state, &m.user)?)
            .ok_or_else(|| ApiError::invalid(format!("no such person: {}", m.user)))?;
        out.push((u.id, role));
    }
    Ok(out)
}

/// Makes a share. Returns it, and the link's token when one was made (shown once).
pub fn create(app: &App, p: &Principal, n: NewShare) -> ApiResult<(Share, Option<String>)> {
    may_share(app, p, &n.target)?;
    let members = check_members(app, &n.target, &n.members)?;
    if members.is_empty() && n.link.is_none() {
        return Err(ApiError::invalid(
            "share with people (members), by link (link), or both",
        ));
    }
    let id = util::random_id("shr_");
    let now = util::now_secs();
    let me = p.person.id.clone().unwrap_or_default();
    app.state.write(|t| {
        t.execute(
            "INSERT INTO shares (id, target, created_by, created) VALUES (?, ?, ?, ?)",
            params![id, n.target, me, now],
        )?;
        for (u, r) in &members {
            t.execute(
                "INSERT OR REPLACE INTO share_members (share, user, role) VALUES (?, ?, ?)",
                params![id, u, r.as_str()],
            )?;
        }
        Ok(())
    })?;
    let token = match n.link {
        Some(l) => set_link(app, &id, LinkOptions { renew: true, ..l })?,
        None => None,
    };
    note(app, &id);
    Ok((get(app, &id)?.ok_or_else(ApiError::internal)?, token))
}

/// Applies link options; a new token when `renew` (or there was none).
fn set_link(app: &App, id: &str, l: LinkOptions) -> ApiResult<Option<String>> {
    let mut sets: Vec<(&str, Value)> = Vec::new();
    if let Some(e) = &l.expires {
        sets.push(("expires", parse_expires(e)?.into()));
    }
    let mut bump = false;
    if let Some(pw) = &l.password {
        match pw.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(pw) => {
                if pw.chars().count() < 4 {
                    return Err(ApiError::invalid(
                        "a link password is at least 4 characters",
                    ));
                }
                sets.push(("password", crate::accounts::hash_password(pw)?.into()));
            }
            None => sets.push(("password", Value::Null)),
        }
        bump = true;
    }
    if let Some(a) = &l.allow {
        for x in a {
            if !ALLOWS.contains(&x.as_str()) {
                return Err(ApiError::invalid(format!(
                    "allow takes {}",
                    ALLOWS.join(", ")
                )));
            }
        }
        sets.push(("allow", a.join(",").into()));
    }
    if let Some(m) = l.max_preview {
        if !crate::preview::valid_size(m) {
            return Err(ApiError::invalid(format!(
                "maxPreview is one of {:?}",
                crate::preview::SIZES
            )));
        }
        sets.push(("max_preview", (m as i64).into()));
    }
    if let Some(t) = &l.title {
        sets.push(("title", t.clone().filter(|s| !s.trim().is_empty()).into()));
    }
    let has_token: bool = app.state.read(|c| {
        Ok(c.query_row(
            "SELECT token_hash IS NOT NULL FROM shares WHERE id = ?",
            [id],
            |r| r.get(0),
        )?)
    })?;
    let token = (l.renew || !has_token).then(|| util::b64url(&util::random_bytes::<16>()));
    if let Some(tk) = &token {
        sets.push(("token_hash", token_hash(tk).into()));
        bump = true;
    }
    app.state.write(|t| {
        for (col, v) in &sets {
            t.execute(
                &format!("UPDATE shares SET {col} = ? WHERE id = ?"),
                params![v, id],
            )?;
        }
        if bump {
            t.execute("UPDATE shares SET epoch = epoch + 1 WHERE id = ?", [id])?;
        }
        Ok(())
    })?;
    Ok(token)
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareChange {
    #[serde(default)]
    pub members: Option<Vec<Member>>,
    /// Link options; `null` removes the link.
    #[serde(default)]
    pub link: Option<Option<LinkOptions>>,
}

pub fn update(
    app: &App,
    p: &Principal,
    id: &str,
    ch: ShareChange,
) -> ApiResult<(Share, Option<String>)> {
    let s = get(app, id)?
        .filter(|s| s.revoked.is_none())
        .ok_or_else(ApiError::not_found)?;
    if !may_manage(app, p, &s) {
        return Err(ApiError::not_found());
    }
    if let Some(m) = &ch.members {
        let members = check_members(app, &s.target, m)?;
        app.state.write(|t| {
            t.execute("DELETE FROM share_members WHERE share = ?", [id])?;
            for (u, r) in &members {
                t.execute(
                    "INSERT INTO share_members (share, user, role) VALUES (?, ?, ?)",
                    params![id, u, r.as_str()],
                )?;
            }
            Ok(())
        })?;
    }
    let token = match ch.link {
        None => None,
        Some(None) => {
            app.state.write(|t| {
                t.execute(
                    "UPDATE shares SET token_hash = NULL, password = NULL, epoch = epoch + 1 WHERE id = ?",
                    [id],
                )?;
                Ok(())
            })?;
            None
        }
        Some(Some(l)) => set_link(app, id, l)?,
    };
    note(app, id);
    Ok((get(app, id)?.ok_or_else(ApiError::not_found)?, token))
}

/// Revokes a share: members lose it, the link and every URL handed out stop working.
pub fn revoke(app: &App, p: &Principal, id: &str) -> ApiResult<()> {
    let s = get(app, id)?
        .filter(|s| s.revoked.is_none())
        .ok_or_else(ApiError::not_found)?;
    if !may_manage(app, p, &s) {
        return Err(ApiError::not_found());
    }
    app.state.write(|t| {
        t.execute(
            "UPDATE shares SET revoked = ?, epoch = epoch + 1 WHERE id = ?",
            params![util::now_secs(), id],
        )?;
        Ok(())
    })?;
    note(app, id);
    Ok(())
}

/// A share changed: its collection's members see it come or go (`topics=collections`).
fn note(app: &App, share: &str) {
    match get(app, share) {
        Ok(Some(s)) if s.target.starts_with("col_") => {
            collections::note(app, wirephoto_api::ChangeType::Updated, &s.target)
        }
        _ => app.changed(),
    }
}

/// Shares the caller made or may manage (`target`: of one thing).
pub fn list(app: &App, p: &Principal, target: Option<&str>) -> ApiResult<Vec<Share>> {
    let all: Vec<Share> = app.state.read(|c| {
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM shares WHERE revoked IS NULL ORDER BY created DESC"
        ))?;
        let rows = st.query_map([], from_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    })?;
    Ok(all
        .into_iter()
        .filter(|s| target.is_none_or(|t| s.target == t))
        .filter(|s| may_manage(app, p, s))
        .collect())
}

fn day() -> i64 {
    util::now_secs() / 86400
}

/// Counts a guest's view, download or upload.
pub fn count(app: &App, share: &str, what: &str) {
    let col = match what {
        "view" => "views",
        "download" => "downloads",
        _ => "uploads",
    };
    let _ = app.state.write(|t| {
        t.execute(
            &format!(
                "INSERT INTO share_usage (share, day, {col}) VALUES (?, ?, 1)
                 ON CONFLICT(share, day) DO UPDATE SET {col} = {col} + 1"
            ),
            params![share, day()],
        )?;
        Ok(())
    });
}

/// A share as the API shows it to whoever manages it.
pub fn to_json(app: &App, s: &Share) -> ApiResult<J> {
    let members: Vec<J> = app.state.read(|c| {
        let mut st = c.prepare(
            "SELECT m.user, m.role, u.display, u.name FROM share_members m LEFT JOIN users u ON u.id = m.user
             WHERE m.share = ? ORDER BY u.display",
        )?;
        let rows = st
            .query_map([&s.id], |r| {
                Ok(json!({"user": r.get::<_, String>(0)?, "role": r.get::<_, String>(1)?,
                          "display": r.get::<_, Option<String>>(2)?, "name": r.get::<_, Option<String>>(3)?}))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    })?;
    let usage: (i64, i64, i64) = app.state.read(|c| {
        Ok(c.query_row(
            "SELECT COALESCE(SUM(views), 0), COALESCE(SUM(downloads), 0), COALESCE(SUM(uploads), 0)
             FROM share_usage WHERE share = ?",
            [&s.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    })?;
    let t = |secs: i64| util::rfc3339_ns(secs.saturating_mul(1_000_000_000));
    Ok(json!({
        "id": s.id,
        "target": s.target,
        "createdBy": s.created_by,
        "members": members,
        "link": s.link.then(|| json!({
            "title": s.title,
            "password": s.password.is_some(),
            "expires": s.expires.map(t),
            "allow": s.allow,
            "maxPreview": s.max_preview,
        })),
        "created": t(s.created),
        "usage": {"views": usage.0, "downloads": usage.1, "uploads": usage.2},
    }))
}

/// Collections shared with the caller (`GET /v1/shared`), with who shared them and the role.
pub fn shared_with(app: &App, p: &Principal) -> ApiResult<Vec<(collections::Col, Role, String)>> {
    let Some(me) = &p.person.id else {
        return Ok(vec![]);
    };
    let now = util::now_secs();
    let rows: Vec<(String, String, String)> = app.state.read(|c| {
        let mut st = c.prepare(
            "SELECT s.target, m.role, s.created_by FROM share_members m JOIN shares s ON s.id = m.share
             WHERE m.user = ? AND s.revoked IS NULL AND (s.expires IS NULL OR s.expires > ?)",
        )?;
        let rows = st
            .query_map(params![me, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    })?;
    let mut best: HashMap<String, (Role, String)> = HashMap::new();
    for (t, r, by) in rows {
        let role = Role::parse(&r).unwrap_or(Role::Viewer);
        let e = best.entry(t).or_insert((role, by.clone()));
        if role > e.0 {
            *e = (role, by);
        }
    }
    let mut out = Vec::new();
    for (t, (role, by)) in best {
        if let Some(c) = collections::get(app, &t)?
            && c.trashed_at.is_none()
        {
            out.push((c, role, by));
        }
    }
    out.sort_by_key(|a| a.0.name.to_lowercase());
    Ok(out)
}

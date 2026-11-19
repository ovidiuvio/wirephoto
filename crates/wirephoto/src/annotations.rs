//! Ratings, flags, labels, keywords, titles, captions and favourites (docs/proposal.md, 6.3).
//!
//! They belong to the **file** (its entry), are kept in `state.db` with the file's size, name and SHA-256 so they
//! follow it through a rebuilt index (5.3), and are shared by everyone who sees the photo, except favourites,
//! which are each person's own. A change names only the fields it changes; fields are independent, so a rating
//! from the web UI and a label from lithmakase made at the same moment both stay.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value as J, json};

use crate::app::App;
use crate::db::EntryRow;
use crate::http::error::{ApiError, ApiResult};
use crate::principal::Principal;
use crate::util;

/// The five standard colour labels, matched without regard to case (lithmakase writes `Green`).
pub const LABELS: [&str; 5] = ["red", "yellow", "green", "blue", "purple"];

/// Most entries one request may annotate.
pub const MAX_IDS: usize = 1000;

/// Whether `p` may change the shared annotations of a file in `library`: those who may write the library, and
/// keys with the `annotate` grant within what their owner may read. Reading alone is not enough.
pub fn may_annotate(p: &Principal, library: &str) -> bool {
    p.may_use(library)
        && (p.may_write(library) || p.key.as_ref().is_some_and(|k| k.has("annotate")))
}

/// A label as stored: a standard one in lower case, anything else as given.
pub fn normalize_label(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_lowercase();
    Some(if LABELS.contains(&lower.as_str()) {
        lower
    } else {
        t.to_string()
    })
}

/// A flag from `1`, `-1`, `0` or `pick`, `reject`, `none`.
pub fn parse_flag(v: &str) -> Option<i64> {
    match v.trim().to_lowercase().as_str() {
        "1" | "pick" | "picked" => Some(1),
        "-1" | "reject" | "rejected" => Some(-1),
        "0" | "none" | "" => Some(0),
        _ => None,
    }
}

/// Keywords as paths of names.
#[derive(Debug, Clone)]
pub enum Keywords {
    /// The whole list.
    Set(Vec<Vec<String>>),
    /// Added and removed (these commute, so two people editing at once both get their way).
    Edit {
        add: Vec<Vec<String>>,
        remove: Vec<Vec<String>>,
    },
}

/// What a change sets: only the fields named.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub rating: Option<i64>,
    pub flag: Option<i64>,
    pub label: Option<Option<String>>,
    pub title: Option<Option<String>>,
    pub caption: Option<Option<String>>,
    pub keywords: Option<Keywords>,
    pub favourite: Option<bool>,
}

impl Change {
    /// Changes the shared annotations (anything but the favourite).
    pub fn shared(&self) -> bool {
        self.rating.is_some()
            || self.flag.is_some()
            || self.label.is_some()
            || self.title.is_some()
            || self.caption.is_some()
            || self.keywords.is_some()
    }
}

fn text(v: &J, field: &str) -> ApiResult<Option<String>> {
    match v {
        J::Null => Ok(None),
        J::String(s) => Ok(Some(s.trim().to_string()).filter(|s| !s.is_empty())),
        _ => Err(ApiError::invalid(format!("{field} is a string or null"))),
    }
}

fn paths(v: &J) -> ApiResult<Vec<Vec<String>>> {
    let bad = || {
        ApiError::invalid("keywords are paths of names: [[\"Travel\", \"Portugal\"], [\"Family\"]]")
    };
    let arr = v.as_array().ok_or_else(bad)?;
    let mut out = Vec::new();
    for p in arr {
        let path: Vec<String> = match p {
            // A single name is a one-level path.
            J::String(s) => vec![s.clone()],
            J::Array(a) => a
                .iter()
                .map(|n| n.as_str().map(|s| s.trim().to_string()).ok_or_else(bad))
                .collect::<Result<_, _>>()?,
            _ => return Err(bad()),
        };
        if path.is_empty() || path.iter().any(|n| n.is_empty() || n.len() > 200) || path.len() > 16
        {
            return Err(bad());
        }
        out.push(path);
    }
    Ok(out)
}

/// Reads a change from a JSON object; unknown fields are refused.
pub fn parse_change(m: &Map<String, J>) -> ApiResult<Change> {
    let mut c = Change::default();
    for (k, v) in m {
        match k.as_str() {
            "rating" => {
                let r = v
                    .as_i64()
                    .or_else(|| v.is_null().then_some(0))
                    .filter(|r| (0..=5).contains(r))
                    .ok_or_else(|| ApiError::invalid("rating is 0 (unrated) to 5"))?;
                c.rating = Some(r);
            }
            "flag" => {
                let f = match v {
                    J::Null => Some(0),
                    J::Number(n) => n.as_i64().filter(|f| (-1..=1).contains(f)),
                    J::String(s) => parse_flag(s),
                    _ => None,
                }
                .ok_or_else(|| ApiError::invalid("flag is 1 (pick), -1 (reject) or 0"))?;
                c.flag = Some(f);
            }
            "label" => c.label = Some(text(v, "label")?.and_then(|s| normalize_label(&s))),
            "title" => c.title = Some(text(v, "title")?),
            "caption" => c.caption = Some(text(v, "caption")?),
            "favourite" | "favorite" => {
                c.favourite = Some(
                    v.as_bool()
                        .ok_or_else(|| ApiError::invalid("favourite is true or false"))?,
                )
            }
            "keywords" => {
                c.keywords = Some(match v {
                    J::Array(_) => Keywords::Set(paths(v)?),
                    J::Object(o) => {
                        for k in o.keys() {
                            if k != "add" && k != "remove" {
                                return Err(ApiError::invalid(
                                    "keywords is a list, or {add, remove}",
                                ));
                            }
                        }
                        Keywords::Edit {
                            add: o.get("add").map(paths).transpose()?.unwrap_or_default(),
                            remove: o.get("remove").map(paths).transpose()?.unwrap_or_default(),
                        }
                    }
                    _ => return Err(ApiError::invalid("keywords is a list, or {add, remove}")),
                })
            }
            _ => return Err(ApiError::invalid(format!("{k} is not an annotation"))),
        }
    }
    Ok(c)
}

/// Every keyword's path, by ID.
pub fn keyword_paths(c: &Connection) -> rusqlite::Result<HashMap<i64, Vec<String>>> {
    let mut st = c.prepare("SELECT id, parent, name FROM keywords")?;
    let rows: Vec<(i64, Option<i64>, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let by_id: HashMap<i64, (Option<i64>, String)> =
        rows.into_iter().map(|(id, p, n)| (id, (p, n))).collect();
    let mut out = HashMap::new();
    for id in by_id.keys() {
        let mut path = Vec::new();
        let mut cur = Some(*id);
        let mut guard = 0;
        while let Some(i) = cur {
            let Some((p, n)) = by_id.get(&i) else { break };
            path.push(n.clone());
            cur = *p;
            guard += 1;
            if guard > 32 {
                break;
            }
        }
        path.reverse();
        out.insert(*id, path);
    }
    Ok(out)
}

/// The keyword at `path`, made where missing.
fn ensure_keyword(t: &Connection, path: &[String]) -> rusqlite::Result<i64> {
    let mut parent: Option<i64> = None;
    for name in path {
        let found: Option<i64> = t
            .query_row(
                "SELECT id FROM keywords WHERE parent IS ? AND name = ?",
                params![parent, name],
                |r| r.get(0),
            )
            .optional()?;
        parent = Some(match found {
            Some(id) => id,
            None => {
                t.execute(
                    "INSERT INTO keywords (parent, name) VALUES (?, ?)",
                    params![parent, name],
                )?;
                t.last_insert_rowid()
            }
        });
    }
    Ok(parent.unwrap_or(0))
}

fn find_keyword(t: &Connection, path: &[String]) -> rusqlite::Result<Option<i64>> {
    let mut parent: Option<i64> = None;
    for name in path {
        let found: Option<i64> = t
            .query_row(
                "SELECT id FROM keywords WHERE parent IS ? AND name = ?",
                params![parent, name],
                |r| r.get(0),
            )
            .optional()?;
        match found {
            Some(id) => parent = Some(id),
            None => return Ok(None),
        }
    }
    Ok(parent)
}

/// A keyword and every keyword under it.
pub fn with_descendants(c: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<i64>> {
    let mut out: Vec<i64> = ids.to_vec();
    let mut seen: HashSet<i64> = ids.iter().copied().collect();
    let mut frontier = ids.to_vec();
    let mut st = c.prepare("SELECT id FROM keywords WHERE parent = ?")?;
    while let Some(k) = frontier.pop() {
        let kids: Vec<i64> = st.query_map([k], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for kid in kids {
            if seen.insert(kid) {
                out.push(kid);
                frontier.push(kid);
            }
        }
    }
    Ok(out)
}

/// Keywords whose path ends with `suffix` (`Lisbon` finds `Travel/Portugal/Lisbon`), with every keyword under
/// them: what `keyword:` matches.
pub fn matching_keywords(c: &Connection, suffix: &[String]) -> rusqlite::Result<Vec<i64>> {
    let all = keyword_paths(c)?;
    let lower: Vec<String> = suffix.iter().map(|s| s.to_lowercase()).collect();
    let roots: Vec<i64> = all
        .iter()
        .filter(|(_, p)| {
            p.len() >= lower.len()
                && p[p.len() - lower.len()..]
                    .iter()
                    .zip(&lower)
                    .all(|(a, b)| a.to_lowercase() == *b)
        })
        .map(|(id, _)| *id)
        .collect();
    with_descendants(c, &roots)
}

/// Annotations of entries as the API shows them (6.3), for `p` (whose favourites they are).
pub fn for_entries(app: &App, p: &Principal, ids: &[String]) -> anyhow::Result<HashMap<String, J>> {
    let mut out: HashMap<String, J> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let me = p.person.id.clone().unwrap_or_default();
    app.state.read(|c| {
        let paths = keyword_paths(c)?;
        for chunk in ids.chunks(500) {
            let marks = vec!["?"; chunk.len()].join(",");
            let mut st = c.prepare(&format!(
                "SELECT entry, rating, flag, label, title, caption, times, etag FROM annotations WHERE entry IN ({marks})"
            ))?;
            let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                let times: String = r.get(6)?;
                Ok((
                    r.get::<_, String>(0)?,
                    json!({
                        "rating": r.get::<_, i64>(1)?,
                        "flag": r.get::<_, i64>(2)?,
                        "label": r.get::<_, Option<String>>(3)?,
                        "title": r.get::<_, Option<String>>(4)?,
                        "caption": r.get::<_, Option<String>>(5)?,
                        "times": serde_json::from_str::<J>(&times).unwrap_or(json!({})),
                        "etag": r.get::<_, String>(7)?,
                    }),
                ))
            })?;
            for row in rows {
                let (id, v) = row?;
                out.insert(id, v);
            }
            let mut st = c.prepare(&format!(
                "SELECT entry, keyword FROM entry_keywords WHERE entry IN ({marks})"
            ))?;
            let mut kws: HashMap<String, Vec<Vec<String>>> = HashMap::new();
            let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (id, k) = row?;
                if let Some(p) = paths.get(&k) {
                    kws.entry(id).or_default().push(p.clone());
                }
            }
            let mut favs: HashSet<String> = HashSet::new();
            if !me.is_empty() {
                let mut st = c.prepare(&format!(
                    "SELECT entry FROM favourites WHERE user = ? AND entry IN ({marks})"
                ))?;
                let mut args: Vec<rusqlite::types::Value> = vec![me.clone().into()];
                args.extend(chunk.iter().map(|s| s.clone().into()));
                let rows = st.query_map(rusqlite::params_from_iter(args.iter()), |r| r.get::<_, String>(0))?;
                for r in rows {
                    favs.insert(r?);
                }
            }
            for id in chunk {
                let v = out.entry(id.clone()).or_insert_with(|| {
                    json!({"rating": 0, "flag": 0, "label": null, "title": null, "caption": null,
                           "times": {}, "etag": ""})
                });
                let mut k = kws.remove(id).unwrap_or_default();
                k.sort();
                v["keywords"] = json!(k);
                v["favourite"] = json!(favs.contains(id));
            }
        }
        Ok(())
    })?;
    Ok(out)
}

/// The current etag of an entry's annotations ("" when it has none).
pub fn etag(app: &App, entry: &str) -> anyhow::Result<String> {
    app.state.read(|c| {
        Ok(c.query_row(
            "SELECT etag FROM annotations WHERE entry = ?",
            [entry],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default())
    })
}

/// Applies `change` to `rows`, all or none: each must be one `p` may annotate (or, for a favourite only, read).
/// `if_match`: refuse when the entry's annotations changed since the caller read them (one entry only).
pub fn apply(
    app: &App,
    p: &Principal,
    rows: &[EntryRow],
    change: &Change,
    if_match: Option<&str>,
) -> ApiResult<()> {
    if rows.len() > MAX_IDS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_IDS} entries at once"
        )));
    }
    // The rows were loaded for `p`: readable, or reached through an album shared with them.
    for r in rows {
        if change.shared() && !may_annotate(p, &r.library) {
            return Err(ApiError::forbidden(
                "rating, labels and keywords are shared by everyone who sees the photo: changing them needs write access to its library",
            ));
        }
    }
    let me = p.person.id.clone();
    if change.favourite.is_some() && me.is_none() {
        return Err(ApiError::forbidden(
            "favourites belong to a person: sign in first",
        ));
    }
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let added = util::now_secs();
    let tag = util::b64url(&util::random_bytes::<6>());
    let conflict = app.state.write(|t| {
        if let (Some(want), [r]) = (if_match, rows) {
            let current: String = t
                .query_row("SELECT etag FROM annotations WHERE entry = ?", [&r.id], |x| x.get(0))
                .optional()?
                .unwrap_or_default();
            if want != "*" && want != current {
                return Ok(Some(current));
            }
        }
        for r in rows {
            if change.shared() {
                t.execute(
                    "INSERT INTO annotations (entry, size, name, sha256, etag) VALUES (?, ?, ?, ?, ?)
                     ON CONFLICT(entry) DO UPDATE SET size = excluded.size, name = excluded.name,
                        sha256 = COALESCE(excluded.sha256, sha256)",
                    params![r.id, r.size as i64, r.name, r.sha256, tag],
                )?;
                let times: String = t.query_row(
                    "SELECT times FROM annotations WHERE entry = ?",
                    [&r.id],
                    |x| x.get(0),
                )?;
                let mut times: Map<String, J> = serde_json::from_str(&times).unwrap_or_default();
                let mut set = |col: &str, v: rusqlite::types::Value| -> rusqlite::Result<()> {
                    t.execute(
                        &format!("UPDATE annotations SET {col} = ? WHERE entry = ?"),
                        params![v, r.id],
                    )?;
                    times.insert(col.to_string(), json!(now));
                    Ok(())
                };
                if let Some(v) = change.rating {
                    set("rating", v.into())?;
                }
                if let Some(v) = change.flag {
                    set("flag", v.into())?;
                }
                if let Some(v) = &change.label {
                    set("label", v.clone().into())?;
                }
                if let Some(v) = &change.title {
                    set("title", v.clone().into())?;
                }
                if let Some(v) = &change.caption {
                    set("caption", v.clone().into())?;
                }
                if let Some(k) = &change.keywords {
                    let (add, remove, clear) = match k {
                        Keywords::Set(all) => (all.clone(), vec![], true),
                        Keywords::Edit { add, remove } => (add.clone(), remove.clone(), false),
                    };
                    if clear {
                        t.execute("DELETE FROM entry_keywords WHERE entry = ?", [&r.id])?;
                    }
                    for path in &add {
                        let k = ensure_keyword(t, path)?;
                        t.execute(
                            "INSERT OR IGNORE INTO entry_keywords (entry, keyword) VALUES (?, ?)",
                            params![r.id, k],
                        )?;
                    }
                    for path in &remove {
                        if let Some(k) = find_keyword(t, path)? {
                            t.execute(
                                "DELETE FROM entry_keywords WHERE entry = ? AND keyword = ?",
                                params![r.id, k],
                            )?;
                        }
                    }
                    times.insert("keywords".into(), json!(now));
                }
                t.execute(
                    "UPDATE annotations SET times = ?, etag = ? WHERE entry = ?",
                    params![J::Object(times).to_string(), tag, r.id],
                )?;
            }
            if let (Some(fav), Some(me)) = (change.favourite, &me) {
                if fav {
                    t.execute(
                        "INSERT OR IGNORE INTO favourites (user, entry, added) VALUES (?, ?, ?)",
                        params![me, r.id, added],
                    )?;
                } else {
                    t.execute(
                        "DELETE FROM favourites WHERE user = ? AND entry = ?",
                        params![me, r.id],
                    )?;
                }
            }
        }
        Ok(None)
    })?;
    if let Some(current) = conflict {
        return Err(ApiError::version_mismatch(format!(
            "the annotations changed since you read them (now {current:?})"
        )));
    }
    if change.shared() {
        let _ = app.db.write(|t| {
            for r in rows {
                crate::db::record_topic(
                    t,
                    "annotations",
                    wirephoto_api::ChangeType::Updated,
                    &r.id,
                    &r.library,
                )?;
            }
            Ok(())
        });
    }
    app.changed();
    Ok(())
}

/// `GET /v1/keywords`: the hierarchy, with how many photos the caller can see carry each (and nothing used only
/// on photos they cannot see: a keyword's name can say a lot, invariant 6).
pub fn tree(app: &App, p: &Principal) -> anyhow::Result<J> {
    let libs = p.readable();
    let counts: HashMap<i64, i64> = if libs.is_empty() {
        HashMap::new()
    } else {
        app.db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT k.keyword, COUNT(*) FROM st.entry_keywords k JOIN entries e ON e.id = k.entry
                 WHERE e.library IN ({}) AND e.trashed_at IS NULL AND e.missing = 0 GROUP BY k.keyword",
                vec!["?"; libs.len()].join(",")
            ))?;
            let rows = st
                .query_map(rusqlite::params_from_iter(libs.iter()), |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })?
    };
    let (parents, names): (HashMap<i64, Option<i64>>, HashMap<i64, String>) =
        app.state.read(|c| {
            let mut st = c.prepare("SELECT id, parent, name FROM keywords")?;
            let mut parents = HashMap::new();
            let mut names = HashMap::new();
            for r in st.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (id, p, n) = r?;
                parents.insert(id, p);
                names.insert(id, n);
            }
            Ok((parents, names))
        })?;
    // Shown: keywords in use on a photo the caller sees, and their ancestors.
    let mut shown: HashSet<i64> = HashSet::new();
    for k in counts.keys() {
        let mut cur = Some(*k);
        while let Some(i) = cur {
            if !shown.insert(i) {
                break;
            }
            cur = parents.get(&i).copied().flatten();
        }
    }
    let mut items: Vec<J> = shown
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "parent": parents.get(id).copied().flatten(),
                "name": names.get(id),
                "count": counts.get(id).copied().unwrap_or(0),
            })
        })
        .collect();
    items.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });
    Ok(json!({"items": items}))
}

/// `PATCH /v1/keywords/{id}`: rename it, or move it under another (`parent`, null for the top). Every entry with
/// it follows. A keyword of the same name already there is merged into.
pub fn update_keyword(
    app: &App,
    id: i64,
    name: Option<String>,
    parent: Option<Option<i64>>,
) -> ApiResult<()> {
    app.state
        .write(|t| {
            let (cur_parent, cur_name): (Option<i64>, String) = t
                .query_row("SELECT parent, name FROM keywords WHERE id = ?", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?
                .ok_or_else(|| anyhow::Error::from(ApiError::not_found()))?;
            let new_parent = parent.unwrap_or(cur_parent);
            let new_name = name.unwrap_or(cur_name);
            if new_name.trim().is_empty() {
                return Err(ApiError::invalid("a keyword needs a name").into());
            }
            // Not under itself.
            let mut cur = new_parent;
            while let Some(c) = cur {
                if c == id {
                    return Err(ApiError::invalid("a keyword cannot go under itself").into());
                }
                cur = t
                    .query_row("SELECT parent FROM keywords WHERE id = ?", [c], |r| r.get(0))
                    .optional()?
                    .flatten();
            }
            let twin: Option<i64> = t
                .query_row(
                    "SELECT id FROM keywords WHERE parent IS ? AND name = ? AND id != ?",
                    params![new_parent, new_name.trim(), id],
                    |r| r.get(0),
                )
                .optional()?;
            match twin {
                Some(other) => {
                    t.execute(
                        "INSERT OR IGNORE INTO entry_keywords (entry, keyword) SELECT entry, ? FROM entry_keywords WHERE keyword = ?",
                        params![other, id],
                    )?;
                    t.execute("DELETE FROM entry_keywords WHERE keyword = ?", [id])?;
                    t.execute("UPDATE keywords SET parent = ? WHERE parent = ?", params![other, id])?;
                    t.execute("DELETE FROM keywords WHERE id = ?", [id])?;
                }
                None => {
                    t.execute(
                        "UPDATE keywords SET parent = ?, name = ? WHERE id = ?",
                        params![new_parent, new_name.trim(), id],
                    )?;
                }
            }
            Ok(())
        })
        .map_err(ApiError::from)?;
    app.changed();
    Ok(())
}

//! The query language of search and smart albums (docs/proposal.md, 6.6): one parser, one compiler to SQL over
//! `entries e` (index.db, with state.db attached as `st`), always within the libraries the caller may read.
//!
//! ```text
//! lisbon rating:>=4 kind:raw taken:2026-10 keyword:Travel/Portugal in:"Best of 2025" -flag:reject
//! ```

use rusqlite::types::Value;

use crate::app::App;
use crate::http::error::{ApiError, ApiResult};
use crate::kind;
use crate::principal::Principal;

/// One term: `-` or not, the field (`""` for bare words), the value.
#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    pub not: bool,
    pub field: String,
    pub value: String,
}

/// Splits a query into terms; quotes keep spaces in a value (`in:"Best of 2025"`).
pub fn parse(q: &str) -> ApiResult<Vec<Term>> {
    let mut terms = Vec::new();
    let chars: Vec<char> = q.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let mut not = false;
        if chars[i] == '-' && i + 1 < chars.len() && !chars[i + 1].is_whitespace() {
            not = true;
            i += 1;
        }
        let mut field = String::new();
        let mut value = String::new();
        let mut cur = String::new();
        let mut quoted = false;
        while i < chars.len() && (quoted || !chars[i].is_whitespace()) {
            let ch = chars[i];
            if ch == '"' {
                quoted = !quoted;
            } else if ch == ':' && !quoted && field.is_empty() && !cur.is_empty() {
                field = std::mem::take(&mut cur).to_lowercase();
            } else {
                cur.push(ch);
            }
            i += 1;
        }
        if quoted {
            return Err(ApiError::invalid("a quote is not closed"));
        }
        value.push_str(&cur);
        if value.is_empty() && field.is_empty() {
            continue;
        }
        terms.push(Term { not, field, value });
    }
    if terms.len() > 32 {
        return Err(ApiError::invalid("at most 32 terms"));
    }
    Ok(terms)
}

/// SQL conditions over `e`, with their arguments in order.
#[derive(Debug, Default)]
pub struct Compiled {
    pub wh: Vec<String>,
    pub args: Vec<Value>,
    /// The query asks for the trash (`trashed:yes`): the caller leaves out its usual `trashed_at IS NULL`.
    pub trashed: bool,
}

impl Compiled {
    fn push(&mut self, not: bool, sql: String, args: Vec<Value>) {
        self.wh.push(if not {
            format!("NOT COALESCE(({sql}), 0)")
        } else {
            format!("({sql})")
        });
        self.args.extend(args);
    }
}

fn yes(v: &str) -> ApiResult<bool> {
    match v.to_lowercase().as_str() {
        "" | "yes" | "true" | "1" => Ok(true),
        "no" | "false" | "0" => Ok(false),
        _ => Err(ApiError::invalid(format!("{v:?} is not yes or no"))),
    }
}

/// `4`, `>=4`, `<=2`, `>3`, `<3`, `=0`.
fn comparison(v: &str) -> ApiResult<(&'static str, i64)> {
    let (op, n) = if let Some(n) = v.strip_prefix(">=") {
        (">=", n)
    } else if let Some(n) = v.strip_prefix("<=") {
        ("<=", n)
    } else if let Some(n) = v.strip_prefix('>') {
        (">", n)
    } else if let Some(n) = v.strip_prefix('<') {
        ("<", n)
    } else if let Some(n) = v.strip_prefix('=') {
        ("=", n)
    } else {
        ("=", v)
    };
    let n: i64 = n.trim().parse().map_err(|_| {
        ApiError::invalid(format!("{v:?} is not a number or a comparison like >=4"))
    })?;
    Ok((op, n))
}

fn day_prefix(s: &str) -> ApiResult<String> {
    let ok = match s.len() {
        4 => s.chars().all(|c| c.is_ascii_digit()),
        7 => chrono::NaiveDate::parse_from_str(&format!("{s}-01"), "%Y-%m-%d").is_ok(),
        10 => chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok(),
        _ => false,
    };
    if !ok {
        return Err(ApiError::invalid(format!(
            "{s:?} is not a year, month or day like 2026, 2026-10 or 2026-10-12"
        )));
    }
    Ok(s.to_string())
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

fn fts_phrase(word: &str) -> String {
    format!("\"{}\"", word.replace('"', "\"\""))
}

/// Compiles terms for `p`. `readable`: the libraries searched (always within what `p` may read).
pub fn compile(
    app: &App,
    p: &Principal,
    terms: &[Term],
    readable: &[String],
) -> ApiResult<Compiled> {
    let mut c = Compiled::default();
    let me = p.person.id.clone().unwrap_or_default();
    for t in terms {
        let v = t.value.trim();
        match t.field.as_str() {
            "" => {
                let word = v.to_lowercase();
                let names = if word.chars().count() >= 3 {
                    "e.rowid IN (SELECT rowid FROM entries_fts WHERE entries_fts MATCH ?)"
                        .to_string()
                } else {
                    "instr(lower(e.name), ?) > 0".to_string()
                };
                let first: Value = if word.chars().count() >= 3 {
                    fts_phrase(&word).into()
                } else {
                    word.clone().into()
                };
                let like: Value = format!("%{}%", word.replace(['%', '_'], "")).into();
                c.push(
                    t.not,
                    format!(
                        "{names} OR EXISTS (SELECT 1 FROM st.annotations a WHERE a.entry = e.id AND \
                         (lower(a.title) LIKE ? OR lower(a.caption) LIKE ?)) OR EXISTS (SELECT 1 FROM \
                         st.entry_keywords ek JOIN st.keywords k ON k.id = ek.keyword WHERE ek.entry = e.id \
                         AND lower(k.name) LIKE ?)"
                    ),
                    vec![first, like.clone(), like.clone(), like],
                );
            }
            "kind" => {
                let kinds = v
                    .split(',')
                    .map(|s| {
                        kind::parse(s.trim())
                            .ok_or_else(|| ApiError::invalid(format!("unknown kind {s}")))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                c.push(
                    t.not,
                    format!("e.kind IN ({})", marks(kinds.len())),
                    kinds
                        .into_iter()
                        .map(|k| Value::Integer(kind::to_i64(k)))
                        .collect(),
                );
            }
            "ext" => {
                let exts: Vec<String> = v
                    .split(',')
                    .map(|s| s.trim().trim_start_matches('.').to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                let sql = exts
                    .iter()
                    .map(|_| "lower(e.name) LIKE ?")
                    .collect::<Vec<_>>()
                    .join(" OR ");
                c.push(
                    t.not,
                    sql,
                    exts.into_iter()
                        .map(|x| Value::Text(format!("%.{x}")))
                        .collect(),
                );
            }
            "taken" => {
                let lower = v.to_lowercase();
                if lower == "onthisday" {
                    c.push(
                        t.not,
                        "substr(e.taken_date, 6, 5) = strftime('%m-%d', 'now', 'localtime')".into(),
                        vec![],
                    );
                } else if let Some(n) = lower.strip_prefix("last") {
                    let n = n.trim_start_matches(':');
                    let (num, unit) =
                        n.split_at(n.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(n.len()));
                    let num: i64 = num
                        .parse()
                        .map_err(|_| ApiError::invalid("taken:last30d, last12m or last2y"))?;
                    let modifier = match unit {
                        "d" | "" => format!("-{num} days"),
                        "w" => format!("-{} days", num * 7),
                        "m" => format!("-{num} months"),
                        "y" => format!("-{num} years"),
                        _ => return Err(ApiError::invalid("taken:last30d, last12m or last2y")),
                    };
                    c.push(
                        t.not,
                        "e.taken_date >= date('now', 'localtime', ?)".into(),
                        vec![modifier.into()],
                    );
                } else if let Some((a, b)) = v.split_once("..") {
                    let (a, b) = (day_prefix(a)?, day_prefix(b)?);
                    c.push(
                        t.not,
                        "e.taken_date >= ? AND substr(e.taken_date, 1, ?) <= ?".into(),
                        vec![a.into(), (b.len() as i64).into(), b.into()],
                    );
                } else {
                    let d = day_prefix(v)?;
                    c.push(
                        t.not,
                        "substr(e.taken_date, 1, ?) = ?".into(),
                        vec![(d.len() as i64).into(), d.into()],
                    );
                }
            }
            "rating" => {
                let (op, n) = comparison(v)?;
                c.push(
                    t.not,
                    format!("COALESCE((SELECT a.rating FROM st.annotations a WHERE a.entry = e.id), 0) {op} ?"),
                    vec![n.into()],
                );
            }
            "flag" => {
                let f = crate::annotations::parse_flag(v)
                    .ok_or_else(|| ApiError::invalid("flag:pick, flag:reject or flag:none"))?;
                c.push(
                    t.not,
                    "COALESCE((SELECT a.flag FROM st.annotations a WHERE a.entry = e.id), 0) = ?"
                        .into(),
                    vec![f.into()],
                );
            }
            "label" => {
                if v.eq_ignore_ascii_case("none") || v.is_empty() {
                    c.push(
                        t.not,
                        "(SELECT a.label FROM st.annotations a WHERE a.entry = e.id) IS NULL"
                            .into(),
                        vec![],
                    );
                } else {
                    c.push(
                        t.not,
                        "EXISTS (SELECT 1 FROM st.annotations a WHERE a.entry = e.id AND lower(a.label) = lower(?))".into(),
                        vec![v.to_string().into()],
                    );
                }
            }
            "keyword" | "kw" => {
                let path: Vec<String> = v
                    .split('/')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let ids = app
                    .state
                    .read(|c| Ok(crate::annotations::matching_keywords(c, &path)?))?;
                if ids.is_empty() {
                    c.push(t.not, "0".into(), vec![]);
                } else {
                    c.push(
                        t.not,
                        format!(
                            "EXISTS (SELECT 1 FROM st.entry_keywords ek WHERE ek.entry = e.id AND ek.keyword IN ({}))",
                            marks(ids.len())
                        ),
                        ids.into_iter().map(Value::Integer).collect(),
                    );
                }
            }
            "fav" | "favourite" | "favorite" => {
                let sql =
                    "EXISTS (SELECT 1 FROM st.favourites f WHERE f.entry = e.id AND f.user = ?)"
                        .to_string();
                let not = t.not ^ !yes(v)?;
                c.push(not, sql, vec![me.clone().into()]);
            }
            "in" => {
                let ids = crate::collections::resolve_for_query(app, p, v)?;
                if ids.is_empty() {
                    c.push(t.not, "0".into(), vec![]);
                } else {
                    c.push(
                        t.not,
                        format!(
                            "EXISTS (SELECT 1 FROM st.collection_items ci WHERE ci.entry = e.id AND ci.collection IN ({}))",
                            marks(ids.len())
                        ),
                        ids.into_iter().map(Value::Text).collect(),
                    );
                }
            }
            "under" => {
                if v.starts_with("ent_") {
                    let row = app
                        .db
                        .read(|cn| Ok(crate::http::entries::load(cn, p, v)))??;
                    if row.path.is_empty() {
                        c.push(t.not, "e.library = ?".into(), vec![row.library.into()]);
                    } else {
                        let pre = format!("{}/", row.path);
                        c.push(
                            t.not,
                            "e.library = ? AND substr(e.path, 1, ?) = ?".into(),
                            vec![row.library.into(), (pre.len() as i64).into(), pre.into()],
                        );
                    }
                } else {
                    let path = v.trim_matches('/');
                    let pre = format!("{path}/");
                    c.push(
                        t.not,
                        "substr(e.path, 1, ?) = ?".into(),
                        vec![(pre.len() as i64).into(), pre.into()],
                    );
                }
            }
            "lib" | "library" => {
                let lib = app
                    .libraries()
                    .into_iter()
                    .find(|l| {
                        l.api_id == v || l.cfg().name.eq_ignore_ascii_case(v) || l.cfg().id == v
                    })
                    .filter(|l| p.may_use(&l.api_id));
                match lib {
                    Some(l) => c.push(t.not, "e.library = ?".into(), vec![l.api_id.clone().into()]),
                    None => c.push(t.not, "0".into(), vec![]),
                }
            }
            "dup" | "duplicate" => {
                let not = t.not ^ !yes(v)?;
                if readable.is_empty() {
                    c.push(not, "0".into(), vec![]);
                } else {
                    c.push(
                        not,
                        format!(
                            "e.sha256 IN (SELECT d.sha256 FROM entries d WHERE d.sha256 IS NOT NULL AND \
                             d.trashed_at IS NULL AND d.missing = 0 AND d.library IN ({}) GROUP BY d.sha256 \
                             HAVING COUNT(*) > 1)",
                            marks(readable.len())
                        ),
                        readable.iter().cloned().map(Value::Text).collect(),
                    );
                }
            }
            "noalbum" => {
                let not = t.not ^ !yes(v)?;
                c.push(
                    not,
                    "NOT EXISTS (SELECT 1 FROM st.collection_items ci JOIN st.collections col ON col.id = ci.collection \
                     WHERE ci.entry = e.id AND col.trashed_at IS NULL AND col.owner = ?)"
                        .into(),
                    vec![me.clone().into()],
                );
            }
            "trashed" => {
                if yes(v)? != t.not {
                    c.trashed = true;
                    c.wh.push("e.trashed_at IS NOT NULL".into());
                }
            }
            "camera" | "lens" | "iso" | "orientation" => {
                return Err(ApiError::invalid(format!(
                    "{}: is not searchable yet (it needs the EXIF facts of section 9.6)",
                    t.field
                )));
            }
            other => {
                return Err(ApiError::invalid(format!(
                    "unknown term {other}: (try kind:, taken:, rating:, flag:, label:, keyword:, fav:, in:, under:, lib:, dup:, noalbum:, trashed:)"
                )));
            }
        }
    }
    Ok(c)
}

/// The annotation filters of `/v1/entries` and `/v1/collections/{id}/items` (6.3): the same as the terms.
#[derive(Debug, Default, Clone)]
pub struct Filters {
    pub q: Option<String>,
    pub rating: Option<String>,
    pub flag: Option<String>,
    pub label: Option<String>,
    pub keyword: Option<String>,
    pub favourite: Option<bool>,
}

impl Filters {
    pub fn terms(&self) -> ApiResult<Vec<Term>> {
        let mut terms = match &self.q {
            Some(q) => parse(q)?,
            None => vec![],
        };
        let mut add = |field: &str, v: &Option<String>| {
            if let Some(v) = v {
                terms.push(Term {
                    not: false,
                    field: field.into(),
                    value: v.clone(),
                });
            }
        };
        add("rating", &self.rating);
        add("flag", &self.flag);
        add("label", &self.label);
        add("keyword", &self.keyword);
        add(
            "fav",
            &self
                .favourite
                .map(|f| if f { "yes" } else { "no" }.to_string()),
        );
        Ok(terms)
    }

    pub fn compile(&self, app: &App, p: &Principal, libs: &[String]) -> ApiResult<Compiled> {
        compile(app, p, &self.terms()?, libs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(not: bool, field: &str, value: &str) -> Term {
        Term {
            not,
            field: field.into(),
            value: value.into(),
        }
    }

    #[test]
    fn parses_the_example() {
        let q = r#"lisbon rating:>=4 kind:raw taken:2026-10 keyword:Travel/Portugal in:"Best of 2025" -flag:reject"#;
        assert_eq!(
            parse(q).unwrap(),
            vec![
                t(false, "", "lisbon"),
                t(false, "rating", ">=4"),
                t(false, "kind", "raw"),
                t(false, "taken", "2026-10"),
                t(false, "keyword", "Travel/Portugal"),
                t(false, "in", "Best of 2025"),
                t(true, "flag", "reject"),
            ]
        );
    }

    #[test]
    fn quotes_and_dashes() {
        assert_eq!(
            parse(r#""two words" - x"#).unwrap(),
            vec![
                t(false, "", "two words"),
                t(false, "", "-"),
                t(false, "", "x")
            ]
        );
        assert_eq!(parse("a-b").unwrap(), vec![t(false, "", "a-b")]);
        assert!(parse(r#"in:"open"#).is_err());
        assert_eq!(
            parse("taken:12:30").unwrap(),
            vec![t(false, "taken", "12:30")]
        );
    }

    #[test]
    fn comparisons() {
        assert_eq!(comparison(">=4").unwrap(), (">=", 4));
        assert_eq!(comparison("3").unwrap(), ("=", 3));
        assert!(comparison("lots").is_err());
        assert!(day_prefix("2026-13").is_err());
        assert!(day_prefix("2026-02-28").is_ok());
    }
}

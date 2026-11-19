//! Settings in three layers (docs/proposal.md, 8.1 and 8.2): `wirephoto.toml` wins where it sets a value (shown
//! locked in the UI), then what was set in the UI (`settings` in `state.db`), then the defaults.
//!
//! Some apply at once (the live config every request reads), some at the next start (shown as waiting for a
//! restart), and some are file-only: their wrong value leaves no way back but editing a file (`data`, `listen`,
//! TLS on or off, turning the UI or admin off).

use std::sync::Arc;

use rusqlite::params;
use serde_json::{Map, Value as J, json};

use crate::app::App;
use crate::config::Config;
use crate::db::Db;
use crate::http::error::{ApiError, ApiResult};
use crate::util;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    Live,
    Restart,
    FileOnly,
}

impl Applies {
    fn as_str(self) -> &'static str {
        match self {
            Applies::Live => "live",
            Applies::Restart => "restart",
            Applies::FileOnly => "file-only",
        }
    }
}

/// A setting the UI shows.
pub struct Setting {
    pub key: &'static str,
    pub applies: Applies,
    /// text | bool | int | size | list | path | choice
    pub kind: &'static str,
    pub choices: &'static [&'static str],
    pub help: &'static str,
}

const fn s(key: &'static str, applies: Applies, kind: &'static str, help: &'static str) -> Setting {
    Setting {
        key,
        applies,
        kind,
        choices: &[],
        help,
    }
}

pub static SETTINGS: &[Setting] = &[
    s(
        "public_url",
        Applies::Live,
        "text",
        "What apps and share links reach the server at, e.g. https://photos.example.org",
    ),
    s(
        "http.origins",
        Applies::Live,
        "list",
        "Other origins the web UI is opened at (a LAN address, a Tailscale name)",
    ),
    s(
        "http.trusted_proxies",
        Applies::Live,
        "list",
        "Reverse proxies whose X-Forwarded-For is believed",
    ),
    s(
        "users.personal_root",
        Applies::Live,
        "path",
        "Where each person's own library goes: <folder>/<name>",
    ),
    s(
        "users.default_quota",
        Applies::Live,
        "size",
        "A new person's storage quota, e.g. 500GB; empty: no limit",
    ),
    s(
        "background.yield_seconds",
        Applies::Live,
        "int",
        "Background work pauses while the API is in use, resuming after this many quiet seconds",
    ),
    s(
        "log.access",
        Applies::Live,
        "bool",
        "One log line per API request",
    ),
    s(
        "log.audit_days",
        Applies::Live,
        "int",
        "Days the audit trail is kept",
    ),
    s(
        "cache.pregenerate",
        Applies::Live,
        "bool",
        "Make the 640 px preview of every photo ahead of time",
    ),
    s(
        "cache.max_size",
        Applies::Restart,
        "size",
        "Preview cache on disk, e.g. 50GB",
    ),
    s(
        "cache.memory",
        Applies::Restart,
        "size",
        "Preview cache in memory, e.g. 256MB",
    ),
    s(
        "decode.workers",
        Applies::Restart,
        "int",
        "Previews rendered at once; 0: one per CPU",
    ),
    Setting {
        key: "decode.gpu",
        applies: Applies::Restart,
        kind: "choice",
        choices: &["off", "on"],
        help: "Decode on the GPU (VA-API on Linux, VideoToolbox on macOS) when it works",
    },
    s(
        "decode.gpu_device",
        Applies::Restart,
        "text",
        "The GPU's render node, e.g. /dev/dri/renderD128",
    ),
    Setting {
        key: "decode.heic",
        applies: Applies::Restart,
        kind: "choice",
        choices: &["auto", "libheif"],
        help: "HEIC through ffmpeg (faster), or libheif only",
    },
    s(
        "decode.ffmpeg",
        Applies::Restart,
        "path",
        "ffmpeg for video posters; default: found on PATH",
    ),
    s(
        "log.file",
        Applies::Restart,
        "bool",
        "Also write the log to files in the data folder",
    ),
    s(
        "log.keep_days",
        Applies::Restart,
        "int",
        "Days of log files kept",
    ),
    s(
        "data",
        Applies::FileOnly,
        "path",
        "The data folder: it holds this very database",
    ),
    s(
        "listen",
        Applies::FileOnly,
        "text",
        "The address and port served (in a container, Docker maps the port)",
    ),
    s(
        "tls",
        Applies::FileOnly,
        "text",
        "HTTPS on or off: the wrong answer leaves the browser unable to reach the server",
    ),
    s(
        "ui.enabled",
        Applies::FileOnly,
        "bool",
        "The web UI and sign-in",
    ),
    s(
        "admin.enabled",
        Applies::FileOnly,
        "bool",
        "Managing the server over HTTP",
    ),
    s(
        "admin.restart",
        Applies::FileOnly,
        "bool",
        "Whether Restart is offered (only under a restart policy)",
    ),
];

fn find(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.key == key)
}

fn pointer(key: &str) -> String {
    format!("/{}", key.replace('.', "/"))
}

fn get_path(v: &J, key: &str) -> J {
    v.pointer(&pointer(key)).cloned().unwrap_or(J::Null)
}

fn set_path(v: &mut J, key: &str, value: J) {
    let mut cur = v;
    let parts: Vec<&str> = key.split('.').collect();
    for (i, part) in parts.iter().enumerate() {
        if !cur.is_object() {
            *cur = J::Object(Map::new());
        }
        let obj = cur.as_object_mut().unwrap();
        if i + 1 == parts.len() {
            if value.is_null() {
                obj.remove(*part);
            } else {
                obj.insert(part.to_string(), value);
            }
            return;
        }
        cur = obj
            .entry(part.to_string())
            .or_insert_with(|| J::Object(Map::new()));
    }
}

/// Nulls removed: a missing key is a default, which `null` is not to every field's reader.
fn strip_nulls(v: &mut J) {
    match v {
        J::Object(m) => {
            m.retain(|_, x| !x.is_null());
            for x in m.values_mut() {
                strip_nulls(x);
            }
        }
        J::Array(a) => a.iter_mut().for_each(strip_nulls),
        _ => {}
    }
}

/// A value as typed in the UI, made into what the config reads (sizes as text like "50GB" are kept as text).
fn normalize(s: &Setting, v: J) -> Result<J, String> {
    if v.is_null() {
        return Ok(J::Null);
    }
    Ok(match s.kind {
        "bool" => J::Bool(v.as_bool().ok_or("true or false")?),
        "int" => json!(
            v.as_u64()
                .or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))
                .ok_or("a whole number")?
        ),
        "size" => match &v {
            J::Number(_) => v,
            J::String(t) if t.trim().is_empty() => J::Null,
            J::String(t) => json!(crate::config::parse_size(t)?),
            _ => return Err("a size such as 50GB".into()),
        },
        "list" => match &v {
            J::Array(a) => J::Array(
                a.iter()
                    .filter(|x| x.as_str().is_some_and(|t| !t.trim().is_empty()))
                    .cloned()
                    .collect(),
            ),
            J::String(t) => json!(
                t.split([',', '\n'])
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
            ),
            _ => return Err("a list".into()),
        },
        "choice" => {
            let t = v.as_str().ok_or("one of the choices")?;
            if !s.choices.contains(&t) {
                return Err(format!("one of {}", s.choices.join(", ")));
            }
            v
        }
        _ => match &v {
            J::String(t) if t.trim().is_empty() => J::Null,
            J::String(_) => v,
            _ => return Err("text".into()),
        },
    })
}

/// A config with `changes` (dotted keys) applied, checked by reading it back as a config.
fn with(config: &Config, changes: &[(String, J)]) -> Result<Config, String> {
    let mut v = serde_json::to_value(config).map_err(|e| e.to_string())?;
    for (k, val) in changes {
        set_path(&mut v, k, val.clone());
    }
    strip_nulls(&mut v);
    let mut c: Config = serde_json::from_value(v).map_err(|e| e.to_string())?;
    c.file_keys = config.file_keys.clone();
    Ok(c)
}

/// What the UI set, from `state.db`.
pub fn stored(state: &Db) -> anyhow::Result<Vec<(String, J)>> {
    state.read(|c| {
        let mut st = c.prepare("SELECT k, v FROM settings ORDER BY k")?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(k, v)| (k, serde_json::from_str(&v).unwrap_or(J::Null)))
            .collect())
    })
}

/// The config the server runs with: the file's, with what the UI set wherever the file is silent. A stored
/// value that no longer reads (from an older version) is skipped with a warning, never fatal.
pub fn layer(config: Config, state: &Db) -> anyhow::Result<Config> {
    let mut out = config;
    for (k, v) in stored(state)? {
        let Some(s) = find(&k) else { continue };
        if s.applies == Applies::FileOnly || out.file_keys.contains(&k) {
            continue;
        }
        match with(&out, &[(k.clone(), v)]) {
            Ok(c) => out = c,
            Err(e) => tracing::warn!(setting = %k, "a setting saved in the UI is ignored: {e}"),
        }
    }
    Ok(out)
}

fn source(app: &App, key: &str, stored: &[(String, J)]) -> &'static str {
    if app.config.file_keys.contains(key)
        || (key == "tls" && app.config.tls.is_some() && app.config.file_keys.contains("tls"))
    {
        "toml"
    } else if stored.iter().any(|(k, _)| k == key) {
        "ui"
    } else {
        "default"
    }
}

/// `GET /v1/admin/settings`: every setting with its value, default, source and when it applies.
pub fn list(app: &App) -> ApiResult<J> {
    let live = serde_json::to_value(&*app.live()).map_err(anyhow::Error::from)?;
    let started = serde_json::to_value(&app.config).map_err(anyhow::Error::from)?;
    let defaults = serde_json::to_value(toml::from_str::<Config>("").map_err(anyhow::Error::from)?)
        .map_err(anyhow::Error::from)?;
    let stored = stored(&app.state)?;
    let mut pending = false;
    let items: Vec<J> = SETTINGS
        .iter()
        .map(|s| {
            let value = if s.key == "tls" {
                json!(app.config.tls.is_some())
            } else {
                get_path(&live, s.key)
            };
            // A restart setting changed since the start waits for one.
            let waiting = s.applies == Applies::Restart && get_path(&started, s.key) != value;
            pending |= waiting;
            json!({
                "key": s.key,
                "value": value,
                "default": if s.key == "tls" { json!(false) } else { get_path(&defaults, s.key) },
                "source": source(app, s.key, &stored),
                "applies": s.applies.as_str(),
                "kind": s.kind,
                "choices": s.choices,
                "help": s.help,
                "pending": waiting,
            })
        })
        .collect();
    Ok(json!({"items": items, "restartNeeded": pending, "restart": app.config.admin.restart}))
}

/// `PATCH /v1/admin/settings`: `{key: value}`, `null` going back to the default. All or none.
pub fn update(app: &App, by: &str, changes: &Map<String, J>) -> ApiResult<J> {
    let mut norm = Vec::new();
    for (k, v) in changes {
        let s = find(k).ok_or_else(|| ApiError::invalid(format!("there is no setting {k}")))?;
        if s.applies == Applies::FileOnly {
            return Err(ApiError::forbidden(format!(
                "{k} is set in wirephoto.toml only: a wrong value here could leave no way back"
            )));
        }
        if app.config.file_keys.contains(k.as_str()) {
            return Err(ApiError::forbidden(format!(
                "{k} is set in wirephoto.toml: remove it there to manage it here"
            )));
        }
        let v = normalize(s, v.clone()).map_err(|e| ApiError::invalid(format!("{k}: {e}")))?;
        norm.push((k.clone(), v));
    }
    let live = with(&app.live(), &norm).map_err(ApiError::invalid)?;
    if let Some(root) = &live.users.personal_root
        && !root.is_absolute()
    {
        return Err(ApiError::invalid(
            "users.personal_root must be an absolute path",
        ));
    }
    let now = util::now_secs();
    app.state.write(|t| {
        for (k, v) in &norm {
            if v.is_null() {
                t.execute("DELETE FROM settings WHERE k = ?", [k])?;
            } else {
                t.execute(
                    "INSERT INTO settings (k, v, updated, by) VALUES (?, ?, ?, ?)
                     ON CONFLICT(k) DO UPDATE SET v = excluded.v, updated = excluded.updated, by = excluded.by",
                    params![k, v.to_string(), now, by],
                )?;
            }
        }
        Ok(())
    })?;
    *app.live_config.write() = Arc::new(live);
    list(app)
}

/// The effective configuration as a `wirephoto.toml`, libraries added in the UI included.
pub fn export(app: &App) -> ApiResult<String> {
    let mut c = (*app.live()).clone();
    c.libraries = app.libraries().iter().map(|l| l.cfg()).collect();
    let text = toml::to_string_pretty(&c).map_err(anyhow::Error::from)?;
    Ok(format!(
        "# wirephoto.toml, exported {} (settings from the file, the UI and the defaults)\n\n{text}",
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_layer_and_read_back() {
        let base: Config = toml::from_str("[http]\norigins = ['https://a']").unwrap();
        let c = with(
            &base,
            &[
                ("users.default_quota".into(), json!(1u64 << 30)),
                ("decode.gpu".into(), json!("on")),
                ("public_url".into(), json!("https://p")),
            ],
        )
        .unwrap();
        assert_eq!(c.users.default_quota, Some(1 << 30));
        assert_eq!(c.decode.gpu, crate::config::GpuMode::On);
        assert_eq!(c.http.origins, ["https://a"]);
        let back = with(&c, &[("public_url".into(), J::Null)]).unwrap();
        assert_eq!(back.public_url, None);
        assert!(with(&c, &[("decode.gpu".into(), json!("maybe"))]).is_err());
        let s = find("users.default_quota").unwrap();
        assert_eq!(normalize(s, json!("2GB")).unwrap(), json!(2u64 << 30));
        assert_eq!(normalize(s, json!("")).unwrap(), J::Null);
        let l = find("http.origins").unwrap();
        assert_eq!(
            normalize(l, json!("https://a, https://b")).unwrap(),
            json!(["https://a", "https://b"])
        );
    }

    #[test]
    fn the_file_keys_are_known() {
        let raw: toml::Table = "data = '/d'\n[http]\norigins = []\n[tls]\ncert='a'\nkey='b'\n[[library]]\nid='x'\nname='X'\npath='/x'"
            .parse()
            .unwrap();
        let keys: Vec<String> = crate::config::file_keys(&raw).into_iter().collect();
        assert_eq!(keys, ["data", "http.origins", "tls"]);
    }
}

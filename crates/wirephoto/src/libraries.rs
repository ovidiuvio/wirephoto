//! Libraries added, changed and detached while the server runs (docs/proposal.md, 6.12 and 9.2).
//!
//! `[[library]]` blocks in `wirephoto.toml` are read at start, as always. Libraries added over HTTP (an admin's
//! "Add library", or a person's personal library made on their first upload) are kept in `state.db` with their
//! config and come back at every start. The registry only ever grows: detaching flags a library and takes it
//! offline (its entries are kept, so attaching the same path again is instant), and the same `Library` object,
//! with its write lock, serves it again if it is attached once more.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::params;

use crate::app::{App, Library};
use crate::config::{LibraryConfig, WatchMode};
use crate::db::Db;
use crate::http::error::{ApiError, ApiResult};
use crate::principal::Visibility;

/// The configs of libraries added over HTTP and not detached, to serve at start.
pub fn saved(state: &Db) -> anyhow::Result<Vec<LibraryConfig>> {
    state.read(|c| {
        let mut st =
            c.prepare("SELECT config FROM libraries WHERE config IS NOT NULL AND detached = 0 ORDER BY created")?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|j| match serde_json::from_str::<LibraryConfig>(&j) {
                Ok(c) => Some(c),
                Err(e) => {
                    tracing::warn!("a library in state.db could not be read: {e}");
                    None
                }
            })
            .collect())
    })
}

/// A `Library` for `cfg`: its storage opened, or offline when it cannot be (a share not mounted yet).
pub fn open(cfg: &LibraryConfig) -> Library {
    match crate::fsx::LibFs::open(&cfg.path) {
        Ok(fs) => Library::new(cfg.clone(), fs, None),
        Err(e) => {
            let why = format!("cannot open {}: {e}", cfg.path.display());
            tracing::warn!(library = %cfg.api_id(), "offline until it can be opened: {why}");
            Library::new(cfg.clone(), crate::fsx::LibFs::closed(&cfg.path), Some(why))
        }
    }
}

/// Serves a library from now on: registered, its root known if indexed before, indexing started.
pub fn attach(app: &Arc<App>, cfg: LibraryConfig) -> anyhow::Result<Arc<Library>> {
    if let Some(lib) = app.library_any(&cfg.api_id()) {
        // Attached again: the same object, so its write lock is still the only one for its folders.
        if lib.is_detached() {
            lib.detached
                .store(false, std::sync::atomic::Ordering::Relaxed);
            lib.set_online();
        }
        return Ok(lib);
    }
    let lib = Arc::new(open(&cfg));
    if let Some(r) = app
        .db
        .read(|c| Ok(crate::db::entry_by_path(c, &lib.api_id, "")?))?
    {
        *lib.root_id.write() = r.id;
    }
    app.libraries_all.write().push(lib.clone());
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        h.spawn(crate::indexer::run_library(app.clone(), lib.clone()));
    }
    Ok(lib)
}

/// Stops serving a library: flagged and offline; its index entries and everything that refers to them stay.
pub fn detach(app: &App, lib: &Library) -> anyhow::Result<()> {
    lib.detached
        .store(true, std::sync::atomic::Ordering::Relaxed);
    lib.set_offline("detached".into());
    app.state.write(|t| {
        t.execute(
            "UPDATE libraries SET detached = 1 WHERE id = ?",
            [&lib.api_id],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// A library ID's short part: letters, digits, `-`, `_`, 1–40 characters.
pub fn valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Checks a new library's folder: a folder that exists, not inside or around another library (a file would be
/// two entries, with two IDs).
pub fn check_path(app: &App, path: &Path) -> ApiResult<()> {
    if !path.is_absolute() {
        return Err(ApiError::invalid(
            "the path must be absolute (as the container sees it)",
        ));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| ApiError::invalid(format!("{} cannot be read: {e}", path.display())))?;
    if !meta.is_dir() {
        return Err(ApiError::invalid(format!(
            "{} is not a folder",
            path.display()
        )));
    }
    let new = canonical(path);
    for lib in app.libraries_all.read().iter() {
        let other = canonical(&lib.cfg().path);
        if new.starts_with(&other) || other.starts_with(&new) {
            return Err(ApiError::conflict(format!(
                "{} is inside or around the library {}",
                path.display(),
                lib.cfg().name
            )));
        }
    }
    Ok(())
}

/// What an admin sets when adding a library.
#[derive(Debug, Clone)]
pub struct NewLibrary {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub read_only: bool,
    pub trash_days: u32,
    pub watch: WatchMode,
    pub poll_seconds: u64,
    pub owner: Option<String>,
    pub visibility: Visibility,
    pub personal: bool,
}

/// Adds a library: checked, saved in `state.db`, served, indexing started.
pub fn add(app: &Arc<App>, n: NewLibrary) -> ApiResult<Arc<Library>> {
    if !valid_id(&n.id) {
        return Err(ApiError::invalid(
            "an ID is 1 to 40 letters, digits, dashes or underscores",
        ));
    }
    let cfg = LibraryConfig {
        id: n.id.clone(),
        name: n.name.trim().to_string(),
        path: n.path.clone(),
        read_only: n.read_only,
        trash_days: n.trash_days,
        watch: n.watch,
        poll_seconds: n.poll_seconds.max(10),
        ignore: crate::config::default_ignore(),
    };
    if cfg.name.is_empty() {
        return Err(ApiError::invalid("a library needs a name"));
    }
    let api_id = cfg.api_id();
    if let Some(existing) = app.library_any(&api_id) {
        if !existing.is_detached() || canonical(&existing.cfg().path) != canonical(&n.path) {
            return Err(ApiError::conflict(format!(
                "there is a library {api_id} already"
            )));
        }
    } else {
        check_path(app, &n.path)?;
    }
    let json = serde_json::to_string(&cfg).map_err(anyhow::Error::from)?;
    let now = crate::util::now_secs();
    app.state.write(|t| {
        t.execute(
            "INSERT INTO libraries (id, config, owner, visibility, personal, created) VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET config = excluded.config, detached = 0",
            params![api_id, json, n.owner, n.visibility.as_str(), n.personal as i64, now],
        )?;
        Ok(())
    })?;
    app.reload_lib_meta()?;
    Ok(attach(app, cfg)?)
}

/// Changes what can change in place: name, trash days, poll interval (watch mode and read-only restart its
/// watcher: they apply from its next start). Only for libraries added over HTTP; `wirephoto.toml`'s are locked.
pub fn update(
    app: &App,
    lib: &Library,
    name: Option<String>,
    trash_days: Option<u32>,
    read_only: Option<bool>,
) -> ApiResult<LibraryConfig> {
    let json: Option<String> = app.state.read(|c| {
        Ok(rusqlite::OptionalExtension::optional(c.query_row(
            "SELECT config FROM libraries WHERE id = ?",
            [&lib.api_id],
            |r| r.get::<_, Option<String>>(0),
        ))?
        .flatten())
    })?;
    let Some(json) = json else {
        return Err(ApiError::forbidden(
            "this library is defined in wirephoto.toml: change it there",
        ));
    };
    let mut cfg: LibraryConfig = serde_json::from_str(&json).map_err(anyhow::Error::from)?;
    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
        cfg.name = n.trim().to_string();
    }
    if let Some(d) = trash_days {
        cfg.trash_days = d;
    }
    if let Some(r) = read_only {
        cfg.read_only = r;
    }
    let json = serde_json::to_string(&cfg).map_err(anyhow::Error::from)?;
    app.state.write(|t| {
        t.execute(
            "UPDATE libraries SET config = ? WHERE id = ?",
            params![json, lib.api_id],
        )?;
        Ok(())
    })?;
    lib.set_cfg(cfg.clone());
    Ok(cfg)
}

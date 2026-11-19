//! The running server's shared state.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use parking_lot::RwLock;
use tokio::sync::{Mutex, Notify, watch};
use wirephoto_api::{Indexing, IndexingState};

use crate::auth::Keys;
use crate::config::{Config, LibraryConfig};
use crate::db::Db;
use crate::fsx::LibFs;
use crate::preview::Previews;

pub struct Library {
    /// Its config: from `wirephoto.toml`, or `state.db` for one added over HTTP (changed in place: [`Self::cfg`]).
    cfg: RwLock<LibraryConfig>,
    pub api_id: String,
    pub fs: Arc<LibFs>,
    /// The root folder's entry ID, once indexed.
    pub root_id: RwLock<String>,
    /// Serialises changes to the library's folders: API writes and the indexer's per-folder updates.
    pub lock: Mutex<()>,
    pub status: IndexStatus,
    pub live: AtomicBool,
    /// How changes on disk are noticed, and why (`wirephoto status`).
    pub watch_note: RwLock<String>,
    /// Folders with a watch of their own (Linux).
    pub watched: AtomicU64,
    /// The last full scan.
    pub last_scan: RwLock<Option<ScanInfo>>,
    /// Why the library's storage is offline (`None`: it is online). Offline, the index is kept as it was and
    /// what needs the disk answers `503 storage-unavailable` (indexer::check_storage).
    pub storage: watch::Sender<Option<String>>,
    /// Deletions a pass found and did not make: too many at once to be anything but storage that went away.
    pub held: RwLock<Option<Held>>,
    /// Detached over HTTP: no longer served; its tasks stop. Attached again, the same object is used.
    pub detached: AtomicBool,
}

/// Entries a pass found gone and kept: more than half the library at once (indexer::finalize).
#[derive(Debug, Clone, Default)]
pub struct Held {
    /// Entries that would have been deleted, of the library's.
    pub entries: u64,
    pub of: u64,
    /// The folders they were in (row, path), listed again to see whether they are back.
    pub folders: Vec<(i64, String)>,
    /// Unix seconds, when first held.
    pub since: i64,
}

impl Library {
    /// A library as configured, its storage opened (or offline when it cannot be: the reason).
    pub fn new(cfg: LibraryConfig, fs: LibFs, offline: Option<String>) -> Library {
        Library {
            api_id: cfg.api_id(),
            cfg: RwLock::new(cfg),
            fs: Arc::new(fs),
            root_id: RwLock::new(String::new()),
            lock: Mutex::new(()),
            status: IndexStatus::default(),
            live: false.into(),
            watch_note: RwLock::new(String::new()),
            watched: Default::default(),
            last_scan: RwLock::new(None),
            storage: watch::channel(offline).0,
            held: RwLock::new(None),
            detached: false.into(),
        }
    }

    /// Why the library's storage is offline, or `None` when it is online.
    pub fn offline(&self) -> Option<String> {
        self.storage.borrow().clone()
    }

    /// The library's config as it is now.
    pub fn cfg(&self) -> LibraryConfig {
        self.cfg.read().clone()
    }

    /// Applies a changed config (name, trash days, read-only, poll interval).
    pub fn set_cfg(&self, cfg: LibraryConfig) {
        *self.cfg.write() = cfg;
    }

    pub fn is_detached(&self) -> bool {
        self.detached.load(Ordering::Relaxed)
    }

    pub fn is_offline(&self) -> bool {
        self.storage.borrow().is_some()
    }

    /// Takes the library offline: its root is let go of (so a share can be unmounted) and every disk access
    /// fails with `fsx::Offline` until [`Self::set_online`]. Logged once, as a warning.
    pub fn set_offline(&self, why: String) {
        self.fs.close();
        self.live.store(false, Ordering::Relaxed);
        let changed = self.storage.send_if_modified(|s| {
            let changed = s.as_deref() != Some(why.as_str());
            *s = Some(why.clone());
            changed
        });
        if changed {
            tracing::warn!(library = %self.api_id, "offline, its index kept as it was: {why}");
        }
    }

    pub fn set_online(&self) {
        if self.storage.send_if_modified(|s| s.take().is_some()) {
            tracing::info!(library = %self.api_id, path = %self.fs.root.display(), "online again");
        }
    }
}

/// A full scan of a library: when it started (unix seconds), how long it took, how many entries it listed.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanInfo {
    pub at: i64,
    pub secs: f64,
    pub entries: u64,
}

/// Indexing progress, for `GET /v1/libraries`.
#[derive(Default)]
pub struct IndexStatus {
    /// 0 idle, 1 scanning, 2 reading, 3 hashing
    state: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
}

impl IndexStatus {
    pub fn set(&self, state: Option<IndexingState>, done: u64, total: u64) {
        let s = match state {
            None => 0,
            Some(IndexingState::Scanning) => 1,
            Some(IndexingState::Reading) => 2,
            Some(IndexingState::Hashing) => 3,
        };
        self.state.store(s, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    pub fn bump(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn get(&self) -> Option<Indexing> {
        let state = match self.state.load(Ordering::Relaxed) {
            1 => IndexingState::Scanning,
            2 => IndexingState::Reading,
            3 => IndexingState::Hashing,
            _ => return None,
        };
        Some(Indexing {
            state,
            done: self.done.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
        })
    }
}

pub struct App {
    pub config: Config,
    /// `index.db`: a cache of the disk; deleting it costs a rescan.
    pub db: Arc<Db>,
    /// `state.db`: people, keys, settings, who sees each library; data that cannot be rebuilt.
    pub state: Arc<Db>,
    /// `audit.db`: the audit trail.
    pub audit: Arc<Db>,
    /// Every library's owner and visibility, from `state.db` (reloaded when they change).
    pub lib_meta: RwLock<std::collections::HashMap<String, crate::principal::LibMeta>>,
    /// Failed sign-ins per address.
    pub throttle: crate::accounts::Throttle,
    /// `/v1/admin/status`, gathered at most every 2 s however many people are watching.
    pub status_cache: parking_lot::Mutex<Option<(std::time::Instant, serde_json::Value)>>,
    /// `/v1/timeline`'s grouped counts, per scope.
    pub timeline_cache: crate::http::views::TimelineCache,
    /// The settings that apply at once, as changed in the UI since the start (settings.rs); `config` is what the
    /// server started with.
    pub live_config: RwLock<Arc<Config>>,
    /// `POST /v1/admin/restart`: the server stops cleanly and its restart policy starts it again.
    pub restart: Notify,
    /// The HTTPS certificate in use, reloaded in place when a new one is uploaded.
    pub tls: std::sync::OnceLock<axum_server::tls_rustls::RustlsConfig>,
    /// Smart albums' counts (collections.rs).
    pub collection_counts: crate::collections::CountCache,
    /// Library usage for quotas and the UI.
    pub usage_cache: crate::quota::UsageCache,
    /// Every library served, in the order added: only ever added to, so a library keeps one `Library` (and one
    /// write lock) for the life of the process; a detached one is flagged, not removed (docs/proposal.md, 9.2).
    pub libraries_all: RwLock<Vec<Arc<Library>>>,
    pub previews: Arc<Previews>,
    pub keys: Keys,
    /// The latest change sequence number; live change streams wait on it.
    pub seq: watch::Sender<i64>,
    /// Wakes the background passes (media facts, hashes, pre-generation) early.
    pub work: Notify,
    /// The API router without its outer layers, for `/v1/batch` to run requests through.
    pub router: std::sync::OnceLock<axum::Router>,
    /// The CORS allow-list (origins holding a key) and when it was read.
    pub origins: RwLock<(std::time::Instant, Vec<String>)>,
    /// When the API last had a request (unix ms): background work waits until it has been idle a while.
    pub api_activity: std::sync::atomic::AtomicI64,
    /// Background work is waiting for the API to go idle (for the progress log and `wirephoto status`).
    pub yielding: std::sync::atomic::AtomicBool,
    /// Index writes so far ([`App::write`]): progress is counted again only after one.
    pub writes: AtomicU64,
    /// Requests, uploads and changes on disk since start (`wirephoto status`).
    pub metrics: crate::metrics::Metrics,
    /// `ffmpeg -version`'s first line, or "not found"; how HEIC is decoded (`wirephoto status`).
    pub ffmpeg: String,
    pub heic_route: String,
}

impl App {
    /// A request came in, or a response went out.
    pub fn api_active(&self) {
        self.api_activity.store(
            crate::util::now_millis(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Whether the API had a request within the quiet period (`[background] yield_seconds`).
    pub fn api_busy(&self) -> bool {
        let quiet = self.live().background.yield_seconds as i64 * 1000;
        quiet > 0
            && crate::util::now_millis()
                - self.api_activity.load(std::sync::atomic::Ordering::Relaxed)
                < quiet
    }

    /// Waits until the API has been idle for the quiet period: requests come first.
    pub async fn yield_to_requests(&self) {
        use std::sync::atomic::Ordering;
        if !self.api_busy() {
            return;
        }
        self.yielding.store(true, Ordering::Relaxed);
        while self.api_busy() {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        self.yielding.store(false, Ordering::Relaxed);
    }
}

impl App {
    /// The libraries served (not detached).
    pub fn libraries(&self) -> Vec<Arc<Library>> {
        self.libraries_all
            .read()
            .iter()
            .filter(|l| !l.is_detached())
            .cloned()
            .collect()
    }

    pub fn library(&self, api_id: &str) -> Option<Arc<Library>> {
        self.libraries_all
            .read()
            .iter()
            .find(|l| l.api_id == api_id && !l.is_detached())
            .cloned()
    }

    /// A library by ID whether detached or not (to attach it again).
    pub fn library_any(&self, api_id: &str) -> Option<Arc<Library>> {
        self.libraries_all
            .read()
            .iter()
            .find(|l| l.api_id == api_id)
            .cloned()
    }

    /// The server's owner, once there is one.
    pub fn owner_id(&self) -> Option<String> {
        crate::accounts::owner(&self.state)
            .ok()
            .flatten()
            .map(|u| u.id)
    }

    /// The API IDs of every library served.
    pub fn library_ids(&self) -> Vec<String> {
        self.libraries().iter().map(|l| l.api_id.clone()).collect()
    }

    /// Reads every library's owner and visibility again (after they change).
    pub fn reload_lib_meta(&self) -> anyhow::Result<()> {
        *self.lib_meta.write() = crate::principal::load_meta(&self.state)?;
        Ok(())
    }

    /// Who is calling, and what they may do with each library.
    pub fn principal(
        &self,
        key: Option<crate::auth::KeyRow>,
        user: Option<crate::accounts::UserRow>,
    ) -> anyhow::Result<crate::principal::Principal> {
        let owner = if user.is_none() && key.as_ref().is_some_and(|k| k.owner.is_none()) {
            crate::accounts::owner(&self.state)?
        } else {
            None
        };
        let mut p = {
            let metas = self.lib_meta.read();
            crate::principal::Principal::new(&metas, &self.library_ids(), key, user, owner.as_ref())
        };
        if p.upload_only().is_none() && p.key.as_ref().is_none_or(|k| k.libraries.is_none()) {
            p.smart = self.smart_reach(&p)?;
        }
        Ok(p)
    }

    /// The smart albums shared with `p`'s person, compiled as their owners see them (docs/proposal.md, 7.2:
    /// through a share a smart album shows what its owner may read, intersected with its rules).
    fn smart_reach(
        &self,
        p: &crate::principal::Principal,
    ) -> anyhow::Result<Vec<crate::principal::SmartReach>> {
        let Some(me) = p.person.id.clone() else {
            return Ok(vec![]);
        };
        let now = crate::util::now_secs();
        let shared: Vec<(String, String, String)> = self.state.read(|c| {
            let mut st = c.prepare(
                "SELECT DISTINCT col.id, col.owner, COALESCE(col.rules, '') FROM share_members m
                 JOIN shares s ON s.id = m.share
                 JOIN collections col ON (col.id = s.target OR col.parent = s.target)
                      AND col.kind = 'smart' AND col.trashed_at IS NULL
                 WHERE m.user = ? AND s.revoked IS NULL AND (s.expires IS NULL OR s.expires > ?)",
            )?;
            let rows = st
                .query_map(rusqlite::params![me, now], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })?;
        let mut out = Vec::new();
        for (_, owner, rules) in shared {
            let owner = if owner.is_empty() {
                crate::accounts::owner(&self.state)?
            } else {
                crate::accounts::by_id(&self.state, &owner)?
            };
            let Some(owner) = owner.filter(|u| !u.disabled) else {
                continue;
            };
            // The owner as they are, without smart albums of their own (no recursion).
            let op = {
                let metas = self.lib_meta.read();
                crate::principal::Principal::new(
                    &metas,
                    &self.library_ids(),
                    None,
                    Some(owner),
                    None,
                )
            };
            let libs = op.readable();
            if libs.is_empty() {
                continue;
            }
            let Ok(terms) = crate::search::parse(&rules) else {
                continue;
            };
            let Ok(f) = crate::search::compile(self, &op, &terms, &libs) else {
                continue;
            };
            let mut wh = vec![
                format!("e.library IN ({})", vec!["?"; libs.len()].join(",")),
                "e.trashed_at IS NULL AND e.missing = 0".to_string(),
            ];
            let mut args: Vec<rusqlite::types::Value> =
                libs.into_iter().map(rusqlite::types::Value::Text).collect();
            wh.extend(f.wh);
            args.extend(f.args);
            out.push(crate::principal::SmartReach {
                sql: wh.join(" AND "),
                args,
            });
        }
        Ok(out)
    }

    /// Runs a write transaction, then tells change listeners and background work about it.
    pub fn write<T>(
        &self,
        f: impl FnOnce(&rusqlite::Transaction) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let out = self.db.write(f)?;
        self.changed();
        Ok(out)
    }

    /// How many index writes there have been ([`App::writes`]).
    /// The settings in effect now (those that apply live included).
    pub fn live(&self) -> Arc<Config> {
        self.live_config.read().clone()
    }

    pub fn writes(&self) -> u64 {
        self.writes.load(Ordering::Relaxed)
    }

    pub fn changed(&self) {
        self.writes.fetch_add(1, Ordering::Relaxed);
        if let Ok(seq) = self.db.read(|c| Ok(crate::db::current_seq(c)?)) {
            self.seq.send_if_modified(|s| {
                let moved = *s != seq;
                *s = seq;
                moved
            });
        }
        self.work.notify_one();
    }
}

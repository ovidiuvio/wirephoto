//! wirephoto: serves the photos on a machine's own disks to apps over HTTP (docs/design.md).

pub mod accounts;
pub mod annotations;
pub mod app;
pub mod audit;
pub mod auth;
pub mod collections;
pub mod config;
pub mod db;
pub mod decode;
pub mod fsx;
pub mod http;
pub mod indexer;
pub mod kind;
pub mod libraries;
pub mod media;
pub mod metrics;
pub mod people;
pub mod preview;
pub mod principal;
pub mod problems;
pub mod quota;
pub mod resources;
pub mod search;
pub mod settings;
pub mod shares;
pub mod state;
pub mod status;
pub mod tlsinfo;
pub mod tus;
pub mod util;
pub mod write;
pub mod zipstream;

/// The version and the commit it was built from (CI passes `WIREPHOTO_COMMIT`): which image is running.
pub fn version() -> String {
    match option_env!("WIREPHOTO_COMMIT") {
        Some(c) if !c.is_empty() => {
            format!("{} ({})", env!("CARGO_PKG_VERSION"), &c[..c.len().min(7)])
        }
        _ => format!("{} (local build)", env!("CARGO_PKG_VERSION")),
    }
}

use std::sync::Arc;

use anyhow::Context;
use parking_lot::RwLock;

use app::{App, Library};
use config::Config;

/// Opens the index, the preview cache and the libraries. Nothing runs until [`start`].
pub fn build(config: Config) -> anyhow::Result<(Arc<App>, axum::Router)> {
    let mut config = config;
    std::fs::create_dir_all(&config.data)
        .with_context(|| format!("creating {}", config.data.display()))?;
    // state.db first: on its first open it takes the secret and keys over from an index.db written before.
    let state = Arc::new(state::open(&config.data)?);
    let audit_db = Arc::new(audit::open(&config.data)?);
    // What was set in the UI, wherever the file is silent (docs/proposal.md, 8.1).
    config = settings::layer(config, &state)?;
    let live_config = Arc::new(config.clone());
    let db = Arc::new(db::Db::open_index(
        &config.data.join("index.db"),
        Some(&config.data.join("state.db")),
    )?);
    db::fill_search(&db)?;
    let keys = auth::Keys::load(&state)?;
    let disk = preview::cache::DiskCache::open(
        &config.data.join("previews.redb"),
        config.cache.max_size,
        preview::CACHED_SIZE,
    )?;
    let ffmpeg: String;
    let mut heic_route = String::new();
    let workers = config.decode.workers;
    let memory = config.cache.memory;
    let pool = {
        let n = match workers {
            0 => std::thread::available_parallelism().map_or(4, |n| n.get()),
            n => n,
        };
        let program = match &config.decode.program {
            Some(p) => p.clone(),
            None => std::env::current_exe().context("locating the wirephoto binary")?,
        };
        let tools = decode::Tools::find(config.decode.ffmpeg.as_deref());
        ffmpeg = match &tools {
            Some(t) => std::process::Command::new(&t.ffmpeg)
                .arg("-version")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| {
                    s.lines()
                        .next()
                        .map(|l| l.split(" Copyright").next().unwrap_or(l).trim().to_string())
                })
                .unwrap_or_else(|| t.ffmpeg.display().to_string()),
            None => "not found".into(),
        };
        match &tools {
            Some(t) => tracing::info!(ffmpeg = %t.ffmpeg.display(), "video posters on"),
            None => tracing::warn!("ffmpeg/ffprobe not found: videos get no posters or durations"),
        }
        let (candidate, why_not) = gpu_candidate(&config.decode, tools.is_some());
        // HEIC through ffmpeg needs an ffprobe that lists tile grids (ffmpeg 7): asked once, here.
        let heic_ffmpeg = config.decode.heic == config::HeicMode::Auto
            && match &tools {
                Some(t) if decode::accel::reads_tile_grids(t) => true,
                Some(_) => {
                    tracing::info!(
                        "HEIC through libheif: this ffmpeg is older than 7.0 (no tile grids)"
                    );
                    heic_route =
                        "libheif (this ffmpeg is older than 7.0, which reads tile grids)".into();
                    false
                }
                None => {
                    heic_route = "libheif (no ffmpeg)".into();
                    false
                }
            };
        media::HEIC_VIA_FFMPEG.store(heic_ffmpeg, std::sync::atomic::Ordering::Relaxed);
        if heic_ffmpeg {
            heic_route =
                "ffmpeg (libheif for files with transparency, and what ffmpeg cannot read)".into();
        } else if config.decode.heic == config::HeicMode::Libheif {
            heic_route = "libheif ([decode] heic = \"libheif\")".into();
        }
        let gpu = Arc::new(decode::GpuState::new(
            heic_ffmpeg,
            candidate.is_some(),
            why_not,
        ));
        // Requests' renderings and a probe; background ones get their own workers (half as many, and a probe)
        // at low CPU priority, so they use what requests leave over and never hold up a request's turn.
        let bg = decode::Pool::with_nice(
            program.clone(),
            (n / 2).max(1) + 1,
            tools.clone(),
            10,
            gpu.clone(),
        );
        // Once, here: what the GPU decodes decides the route of every image from now on.
        if let Some((api, device)) = candidate {
            let found = bg.probe_gpu(api, device);
            match found.gpu {
                Some(g) => {
                    tracing::info!("decoding on the GPU: {}", g.describe());
                    if !found.detail.is_empty() {
                        tracing::info!("the GPU does not decode: {}", found.detail);
                    }
                    gpu.found(Some(g.clone()), g.describe());
                }
                None => {
                    tracing::warn!("not decoding on the GPU: {}", found.detail);
                    gpu.found(None, format!("not used: {}", found.detail));
                }
            }
        }
        (
            Arc::new(decode::Pool::new(program, n + 1, tools, gpu)),
            Arc::new(bg),
        )
    };
    let (pool, bg_pool) = pool;
    if pool.has_video() {
        // Videos read while ffmpeg was missing: read them again.
        db.write(|t| {
            t.execute(
                "UPDATE entries SET media_state = ? WHERE kind = ? AND media_state = ? AND previewable = 0 AND duration IS NULL",
                rusqlite::params![db::MEDIA_PENDING, kind::to_i64(wirephoto_api::Kind::Video), db::MEDIA_DONE],
            )?;
            Ok(())
        })?;
    }
    // The libraries in wirephoto.toml, then those added over HTTP (state.db).
    let mut libraries: Vec<Arc<Library>> = config
        .libraries
        .iter()
        .map(|cfg| Arc::new(libraries::open(cfg)))
        .collect();
    for cfg in libraries::saved(&state)? {
        if libraries.iter().all(|l| l.api_id != cfg.api_id()) {
            libraries.push(Arc::new(libraries::open(&cfg)));
        }
    }
    let seq = db.read(|c| Ok(db::current_seq(c)?))?;
    let long_ago = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(3600))
        .unwrap_or_else(std::time::Instant::now);
    let ids: Vec<String> = libraries.iter().map(|l| l.api_id.clone()).collect();
    principal::ensure_libraries(&state, &ids)?;
    let lib_meta = principal::load_meta(&state)?;
    if config.ui.enabled && accounts::owner(&state)?.is_none() {
        let code = accounts::new_setup_code(&state)?;
        let base = config.public_url.clone().unwrap_or_else(|| {
            let scheme = if config.tls.is_some() {
                "https"
            } else {
                "http"
            };
            format!(
                "{scheme}://{}",
                config.listen.replace("0.0.0.0", "<this server>")
            )
        });
        tracing::warn!(
            "no owner yet: open {}/setup?code={code} to set the server up (the code changes at every start)",
            base.trim_end_matches('/')
        );
    }
    let app = Arc::new(App {
        config,
        db,
        state,
        audit: audit_db,
        lib_meta: RwLock::new(lib_meta),
        throttle: Default::default(),
        status_cache: Default::default(),
        timeline_cache: Default::default(),
        collection_counts: Default::default(),
        live_config: parking_lot::RwLock::new(live_config),
        restart: Default::default(),
        tls: Default::default(),
        usage_cache: Default::default(),
        libraries_all: RwLock::new(libraries),
        previews: Arc::new(preview::Previews::new(disk, pool, bg_pool, workers, memory)),
        keys,
        seq: tokio::sync::watch::channel(seq).0,
        work: tokio::sync::Notify::new(),
        router: std::sync::OnceLock::new(),
        origins: RwLock::new((long_ago, Vec::new())),
        api_activity: std::sync::atomic::AtomicI64::new(0),
        yielding: std::sync::atomic::AtomicBool::new(false),
        writes: std::sync::atomic::AtomicU64::new(0),
        metrics: Default::default(),
        ffmpeg,
        heic_route,
    });
    // The root IDs of libraries indexed before, so they are known before the scan finishes.
    for lib in &app.libraries() {
        if let Some(r) = app
            .db
            .read(|c| Ok(db::entry_by_path(c, &lib.api_id, "")?))?
        {
            *lib.root_id.write() = r.id;
        }
    }
    let router = http::router(app.clone());
    Ok((app, router))
}

/// The GPU to probe at start, or why there is none.
fn gpu_candidate(
    cfg: &config::DecodeConfig,
    ffmpeg: bool,
) -> (Option<(decode::accel::Api, Option<String>)>, String) {
    if cfg.gpu == config::GpuMode::Off {
        return (None, "off (turn it on with [decode] gpu = \"on\")".into());
    }
    if !ffmpeg {
        return (None, "none: no ffmpeg".into());
    }
    if cfg!(target_os = "macos") {
        return (
            Some((decode::accel::Api::VideoToolbox, None)),
            String::new(),
        );
    }
    if cfg!(target_os = "linux") {
        let dev = cfg
            .gpu_device
            .clone()
            .unwrap_or_else(|| decode::accel::DEFAULT_DEVICE.to_string());
        if !std::path::Path::new(&dev).exists() {
            return (
                None,
                format!("none: no {dev} (map /dev/dri into the container)"),
            );
        }
        return (Some((decode::accel::Api::Vaapi, Some(dev))), String::new());
    }
    (None, "none on this system".into())
}

/// Starts indexing, watching and the background passes.
pub fn start(app: &Arc<App>) {
    if let Err(e) = http::organise::finish_pending(app) {
        tracing::warn!("finishing actions a stop left halfway: {e:#}");
    }
    for lib in &app.libraries() {
        tokio::spawn(indexer::run_library(app.clone(), lib.clone()));
    }
    tokio::spawn(indexer::background(app.clone()));
    tokio::spawn(indexer::report(app.clone()));
    tokio::spawn(indexer::upkeep(app.clone()));
}

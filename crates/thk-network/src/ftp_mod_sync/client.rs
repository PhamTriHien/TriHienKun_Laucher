use crate::ftp_mod_sync::adaptive::{AdaptiveConcurrencyController, BandwidthLimiter};
use crate::ftp_mod_sync::key::{decode_mod_sync_key, ModSyncKeyPayload, ModSyncTransportKind};
use crate::ftp_mod_sync::manifest::{
    compute_sync_plan, toggle_twin_filename, ModSyncFileEntry, ModSyncManifest, MANIFEST_FILE_NAME,
};
use crate::ftp_mod_sync::tunnel::FtpTunnelProxy;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use suppaftp::tokio::AsyncRustlsFtpStream;
use suppaftp::types::{FileType, Mode};
use thk_core::hash::sha256_file;
use thk_core::{SafePath, ThkError, ThkResult};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
const LAN_PROBE_TIMEOUT: Duration = Duration::from_millis(700);
const MAX_FILE_ATTEMPTS: usize = 3;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(75);

#[derive(Debug, Clone, Default)]
pub struct ModSyncClientOptions {
    pub mirror_delete_extra: bool,
    pub download_limit_kbps: u64,
    pub max_connections: usize,
    pub low_ram_mode: bool,
    pub offline_local_only: bool,
}

#[derive(Debug, Clone)]
pub struct ModSyncClientProgress {
    pub phase: String,
    pub message: String,
    pub transport: ModSyncTransportKind,
    pub completed_files: usize,
    pub total_files: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: u64,
    pub active_connections: usize,
    pub target_connections: usize,
    pub chunk_size_bytes: usize,
    pub rtt_ms: u32,
    pub percent: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSyncReport {
    pub sync_id: String,
    pub source_name: String,
    pub game_version: String,
    pub loader: String,
    pub revision: u64,
    pub transport: ModSyncTransportKind,
    pub rtt_ms: u32,
    pub downloaded_files: usize,
    pub downloaded_bytes: u64,
    pub renamed_files: usize,
    pub deleted_files: usize,
    pub skipped_files: usize,
}

enum ConnectedTransport {
    DirectLan {
        control_addr: SocketAddr,
        rtt_ms: u32,
    },
    InternetP2p {
        control_addr: SocketAddr,
        proxy: FtpTunnelProxy,
        rtt_ms: u32,
    },
}

impl ConnectedTransport {
    fn control_addr(&self) -> SocketAddr {
        match self {
            Self::DirectLan { control_addr, .. } | Self::InternetP2p { control_addr, .. } => {
                *control_addr
            }
        }
    }

    fn kind(&self) -> ModSyncTransportKind {
        match self {
            Self::DirectLan { .. } => ModSyncTransportKind::DirectLan,
            Self::InternetP2p { .. } => ModSyncTransportKind::InternetP2p,
        }
    }

    fn rtt_ms(&self) -> u32 {
        match self {
            Self::DirectLan { rtt_ms, .. } | Self::InternetP2p { rtt_ms, .. } => *rtt_ms,
        }
    }

    fn stop(&self) {
        if let Self::InternetP2p { proxy, .. } = self {
            proxy.stop();
        }
    }
}

async fn connect_ftp_transport(
    payload: &ModSyncKeyPayload,
    offline_local_only: bool,
    cancel: &CancellationToken,
) -> ThkResult<ConnectedTransport> {
    if cancel.is_cancelled() {
        return Err(ThkError::Cancelled);
    }

    for raw_addr in &payload.lan_addrs {
        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }
        let Ok(addr) = raw_addr.trim().parse::<SocketAddr>() else {
            continue;
        };
        if addr.ip().is_unspecified() {
            continue;
        }
        let started = Instant::now();
        let probe = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = timeout(LAN_PROBE_TIMEOUT, TcpStream::connect(addr)) => res,
        };
        if let Ok(Ok(stream)) = probe {
            drop(stream);
            let rtt_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
            return Ok(ConnectedTransport::DirectLan {
                control_addr: addr,
                rtt_ms: rtt_ms.max(1),
            });
        }
    }

    if let Some(ref p2p_addr) = payload.p2p_addr {
        let started = Instant::now();
        let proxy =
            FtpTunnelProxy::start(p2p_addr.clone(), offline_local_only, cancel.clone()).await?;
        let rtt_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        return Ok(ConnectedTransport::InternetP2p {
            control_addr: proxy.local_control_addr,
            proxy,
            rtt_ms: rtt_ms.max(1),
        });
    }

    Err(ThkError::Process(
        "No reachable LAN or Internet host address in mod sync key.".into(),
    ))
}

async fn open_ftp_session(
    control_addr: SocketAddr,
    username: &str,
    token: &str,
    connect_timeout: Duration,
    cancel: &CancellationToken,
) -> ThkResult<AsyncRustlsFtpStream> {
    if cancel.is_cancelled() {
        return Err(ThkError::Cancelled);
    }
    let mut ftp = tokio::select! {
        _ = cancel.cancelled() => return Err(ThkError::Cancelled),
        res = AsyncRustlsFtpStream::connect_timeout(control_addr, connect_timeout) => {
            res.map_err(|e| ThkError::Process(format!("FTP connect failed: {e}")))?
        }
    };
    tokio::select! {
        _ = cancel.cancelled() => return Err(ThkError::Cancelled),
        res = timeout(connect_timeout, ftp.login(username, token)) => {
            res.map_err(|_| ThkError::Process("FTP mod sync login timed out.".into()))?
                .map_err(|e| ThkError::Auth(format!("FTP mod sync login rejected: {e}")))?
        }
    };
    tokio::select! {
        _ = cancel.cancelled() => return Err(ThkError::Cancelled),
        res = timeout(connect_timeout, ftp.transfer_type(FileType::Binary)) => {
            res.map_err(|_| ThkError::Process("Timed out setting FTP binary mode.".into()))?
                .map_err(|e| ThkError::Process(format!("Failed setting FTP binary mode: {e}")))?
        }
    };
    ftp.set_mode(Mode::ExtendedPassive);
    Ok(ftp)
}

async fn fetch_remote_manifest(
    control_addr: SocketAddr,
    payload: &ModSyncKeyPayload,
    cancel: &CancellationToken,
) -> ThkResult<ModSyncManifest> {
    let mut ftp = open_ftp_session(
        control_addr,
        &payload.username,
        &payload.token,
        Duration::from_secs(14),
        cancel,
    )
    .await?;

    let mut stream = tokio::select! {
        _ = cancel.cancelled() => return Err(ThkError::Cancelled),
        res = timeout(Duration::from_secs(20), ftp.retr_as_stream(MANIFEST_FILE_NAME)) => {
            res.map_err(|_| ThkError::Process("Timed out opening remote mod manifest.".into()))?
                .map_err(|e| ThkError::Process(format!("Failed reading remote mod manifest: {e}")))?
        }
    };

    let mut raw = Vec::new();
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = timeout(Duration::from_secs(20), stream.read(&mut chunk)) => {
                res.map_err(|_| ThkError::Process("Timed out reading mod manifest.".into()))?
                    .map_err(|e| ThkError::Process(format!("Error reading mod manifest: {e}")))?
            }
        };
        if n == 0 {
            break;
        }
        if raw.len() + n > MAX_MANIFEST_BYTES {
            return Err(ThkError::InvalidInput(
                "Remote mod manifest exceeds size limit.".into(),
            ));
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    tokio::select! {
        _ = cancel.cancelled() => return Err(ThkError::Cancelled),
        res = timeout(Duration::from_secs(20), stream.finish()) => {
            res.map_err(|_| ThkError::Process("Timed out finishing manifest transfer.".into()))?
                .map_err(|e| ThkError::Process(format!("Failed finishing manifest transfer: {e}")))?
        }
    };
    let _ = timeout(Duration::from_secs(3), ftp.quit()).await;

    let manifest: ModSyncManifest = serde_json::from_slice(&raw)
        .map_err(|e| ThkError::InvalidInput(format!("Invalid remote mod manifest JSON: {e}")))?;
    if manifest.sync_id != payload.sync_id {
        return Err(ThkError::Auth(
            "Remote mod sync key does not match host sync session.".into(),
        ));
    }
    Ok(manifest)
}

struct ActiveWorkerGuard {
    counter: Arc<AtomicUsize>,
    controller: Arc<AdaptiveConcurrencyController>,
}

impl ActiveWorkerGuard {
    fn enter(counter: Arc<AtomicUsize>, controller: Arc<AdaptiveConcurrencyController>) -> Self {
        Self {
            counter,
            controller,
        }
    }
}

impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
        self.controller.notify_slot_released();
    }
}

pub async fn sync_mods_from_key<F>(
    mods_dir: &Path,
    key_str: &str,
    opts: ModSyncClientOptions,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<ModSyncReport>
where
    F: Fn(ModSyncClientProgress) + Send + Sync + 'static,
{
    let cancel = cancel.unwrap_or_default();
    if cancel.is_cancelled() {
        return Err(ThkError::Cancelled);
    }

    let payload = decode_mod_sync_key(key_str)?;
    let progress_cb = Arc::new(on_progress);
    let transport = connect_ftp_transport(&payload, opts.offline_local_only, &cancel).await?;
    let is_lan = matches!(transport, ConnectedTransport::DirectLan { .. });
    let cb_primary = Arc::clone(&progress_cb);
    let res = sync_mods_over_transport(
        mods_dir,
        &payload,
        &transport,
        opts.clone(),
        &cancel,
        move |p| cb_primary(p),
    )
    .await;
    transport.stop();

    match res {
        Ok(report) => Ok(report),
        Err(ThkError::Cancelled) => Err(ThkError::Cancelled),
        Err(err)
            if is_lan
                && !opts.offline_local_only
                && payload.p2p_addr.is_some()
                && !cancel.is_cancelled() =>
        {
            tracing::warn!(
                %err,
                "Direct LAN FTP mod sync failed; falling back to Internet P2P tunnel"
            );
            let Some(ref p2p_addr) = payload.p2p_addr else {
                return Err(err);
            };
            let started = Instant::now();
            let proxy = FtpTunnelProxy::start(p2p_addr.clone(), false, cancel.clone()).await?;
            let rtt_ms = u32::try_from(started.elapsed().as_millis())
                .unwrap_or(u32::MAX)
                .max(1);
            let p2p_transport = ConnectedTransport::InternetP2p {
                control_addr: proxy.local_control_addr,
                proxy,
                rtt_ms,
            };
            let cb_fallback = Arc::clone(&progress_cb);
            let fallback_res = sync_mods_over_transport(
                mods_dir,
                &payload,
                &p2p_transport,
                opts,
                &cancel,
                move |p| cb_fallback(p),
            )
            .await;
            p2p_transport.stop();
            fallback_res
        }
        Err(err) => Err(err),
    }
}

async fn sync_mods_over_transport<F>(
    mods_dir: &Path,
    payload: &ModSyncKeyPayload,
    transport: &ConnectedTransport,
    opts: ModSyncClientOptions,
    cancel: &CancellationToken,
    on_progress: F,
) -> ThkResult<ModSyncReport>
where
    F: Fn(ModSyncClientProgress) + Send + Sync + 'static,
{
    let t_kind = transport.kind();
    let rtt_ms = transport.rtt_ms();
    let control_addr = transport.control_addr();

    on_progress(ModSyncClientProgress {
        phase: "manifest".into(),
        message: "Checking mod list...".into(),
        transport: t_kind,
        completed_files: 0,
        total_files: 0,
        downloaded_bytes: 0,
        total_bytes: 0,
        bytes_per_sec: 0,
        active_connections: 1,
        target_connections: 1,
        chunk_size_bytes: 64 * 1024,
        rtt_ms,
        percent: 0.0,
    });

    let manifest = fetch_remote_manifest(control_addr, payload, cancel).await?;
    let mods_dir_scan = mods_dir.to_path_buf();
    let manifest_scan = manifest.clone();
    let mirror = opts.mirror_delete_extra;
    let plan = tokio::task::spawn_blocking(move || {
        compute_sync_plan(&mods_dir_scan, &manifest_scan, mirror)
    })
    .await
    .map_err(|e| ThkError::Process(format!("Failed comparing local mods: {e}")))??;

    if !plan.has_changes() {
        on_progress(ModSyncClientProgress {
            phase: "complete".into(),
            message: "Mods are already up to date.".into(),
            transport: t_kind,
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            bytes_per_sec: 0,
            active_connections: 0,
            target_connections: 0,
            chunk_size_bytes: 64 * 1024,
            rtt_ms,
            percent: 100.0,
        });
        return Ok(ModSyncReport {
            sync_id: manifest.sync_id,
            source_name: manifest.source_name,
            game_version: manifest.game_version,
            loader: manifest.loader,
            revision: manifest.revision,
            transport: t_kind,
            rtt_ms,
            downloaded_files: 0,
            downloaded_bytes: 0,
            renamed_files: 0,
            deleted_files: 0,
            skipped_files: plan.skipped_count,
        });
    }

    sweep_stale_ftpsync_staging_dirs(mods_dir);
    let short_id: String = payload
        .sync_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    let staging_name = if short_id.is_empty() {
        ".thk-ftpsync-stage".to_string()
    } else {
        format!(".thk-ftpsync-{short_id}")
    };
    let staging_dir = mods_dir.join(staging_name);
    tokio::fs::create_dir_all(&staging_dir).await?;

    let total_files = plan.to_download.len();
    let total_bytes = plan.total_download_bytes;
    let hard_cap = if opts.low_ram_mode { 4 } else { 16 };
    let worker_pool_size = if opts.max_connections > 0 {
        opts.max_connections.clamp(1, hard_cap)
    } else {
        hard_cap
    }
    .min(total_files.max(1));

    let controller = Arc::new(AdaptiveConcurrencyController::new(
        opts.max_connections,
        hard_cap,
        rtt_ms,
        matches!(t_kind, ModSyncTransportKind::DirectLan),
        total_files,
    ));
    let limiter = Arc::new(BandwidthLimiter::new(
        opts.download_limit_kbps.saturating_mul(1024),
    ));
    let queue = Arc::new(AsyncMutex::new(VecDeque::from(plan.to_download.clone())));
    let remaining_files = Arc::new(AtomicUsize::new(total_files));
    let completed_files = Arc::new(AtomicUsize::new(0));
    let downloaded_bytes = Arc::new(AtomicU64::new(0));
    let active_workers = Arc::new(AtomicUsize::new(0));
    let first_error: Arc<AsyncMutex<Option<ThkError>>> = Arc::new(AsyncMutex::new(None));
    let staged_pairs: Arc<AsyncMutex<Vec<(PathBuf, ModSyncFileEntry)>>> =
        Arc::new(AsyncMutex::new(Vec::with_capacity(total_files)));
    let progress_cb = Arc::new(on_progress);
    let last_emit = Arc::new(Mutex::new(
        Instant::now()
            .checked_sub(PROGRESS_EMIT_INTERVAL)
            .unwrap_or_else(Instant::now),
    ));

    if total_files > 0 {
        let mut handles = Vec::with_capacity(worker_pool_size);
        for _ in 0..worker_pool_size {
            let queue_ref = Arc::clone(&queue);
            let remaining_ref = Arc::clone(&remaining_files);
            let completed_ref = Arc::clone(&completed_files);
            let bytes_ref = Arc::clone(&downloaded_bytes);
            let active_ref = Arc::clone(&active_workers);
            let err_ref = Arc::clone(&first_error);
            let staged_ref = Arc::clone(&staged_pairs);
            let ctrl_ref = Arc::clone(&controller);
            let lim_ref = Arc::clone(&limiter);
            let cb_ref = Arc::clone(&progress_cb);
            let emit_ref = Arc::clone(&last_emit);
            let cancel_w = cancel.clone();
            let stage_dir_w = staging_dir.clone();
            let user_w = payload.username.clone();
            let tok_w = payload.token.clone();

            handles.push(tokio::spawn(async move {
                let mut ftp_opt: Option<AsyncRustlsFtpStream> = None;

                loop {
                    if cancel_w.is_cancelled() {
                        set_first_error(&err_ref, ThkError::Cancelled).await;
                        break;
                    }
                    if err_ref.lock().await.is_some() {
                        break;
                    }
                    if remaining_ref.load(Ordering::Acquire) == 0 {
                        break;
                    }

                    let acquired = loop {
                        if cancel_w.is_cancelled() {
                            set_first_error(&err_ref, ThkError::Cancelled).await;
                            break false;
                        }
                        if err_ref.lock().await.is_some()
                            || remaining_ref.load(Ordering::Acquire) == 0
                        {
                            break false;
                        }
                        let cur_active = active_ref.load(Ordering::Acquire);
                        let allowed = ctrl_ref.current_target().max(1);
                        if cur_active < allowed {
                            if active_ref
                                .compare_exchange(
                                    cur_active,
                                    cur_active + 1,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                )
                                .is_ok()
                            {
                                break true;
                            }
                            continue;
                        }
                        tokio::select! {
                            _ = cancel_w.cancelled() => {
                                set_first_error(&err_ref, ThkError::Cancelled).await;
                                break false;
                            }
                            _ = ctrl_ref.wait_for_change() => {}
                            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                        }
                    };

                    if !acquired {
                        break;
                    }
                    let _slot_guard =
                        ActiveWorkerGuard::enter(Arc::clone(&active_ref), Arc::clone(&ctrl_ref));

                    let next_entry = { queue_ref.lock().await.pop_front() };
                    let Some(entry) = next_entry else {
                        break;
                    };

                    let mut attempt_err: Option<ThkError> = None;
                    let mut staged_path_ok: Option<PathBuf> = None;

                    for attempt in 0..MAX_FILE_ATTEMPTS {
                        if cancel_w.is_cancelled() {
                            attempt_err = Some(ThkError::Cancelled);
                            break;
                        }

                        if ftp_opt.is_none() {
                            let (connect_to, _) = ctrl_ref.current_timeouts();
                            match open_ftp_session(
                                control_addr,
                                &user_w,
                                &tok_w,
                                connect_to,
                                &cancel_w,
                            )
                            .await
                            {
                                Ok(s) => ftp_opt = Some(s),
                                Err(e) => {
                                    ctrl_ref.report_stall();
                                    attempt_err = Some(e);
                                    if attempt + 1 < MAX_FILE_ATTEMPTS {
                                        tokio::time::sleep(Duration::from_millis(250)).await;
                                    }
                                    continue;
                                }
                            }
                        }

                        let ftp = ftp_opt.as_mut().expect("ftp connection opened");
                        let res = download_single_mod_via_ftp(
                            ftp,
                            &entry,
                            &stage_dir_w,
                            &ctrl_ref,
                            &lim_ref,
                            &bytes_ref,
                            &remaining_ref,
                            &cancel_w,
                            |added_or_done| {
                                let mut guard = emit_ref.lock().unwrap_or_else(|e| e.into_inner());
                                let now = Instant::now();
                                if added_or_done
                                    || now.duration_since(*guard) >= PROGRESS_EMIT_INTERVAL
                                {
                                    *guard = now;
                                    drop(guard);
                                    let done_bytes = bytes_ref.load(Ordering::Acquire);
                                    let done_files = completed_ref.load(Ordering::Acquire);
                                    let pct = if total_bytes > 0 {
                                        ((done_bytes as f64 / total_bytes as f64) * 100.0)
                                            .clamp(0.0, 100.0)
                                            as f32
                                    } else {
                                        ((done_files as f32 / total_files.max(1) as f32) * 100.0)
                                            .clamp(0.0, 100.0)
                                    };
                                    cb_ref(ModSyncClientProgress {
                                        phase: "downloading".into(),
                                        message: format!("Syncing {}", entry.file_name),
                                        transport: t_kind,
                                        completed_files: done_files,
                                        total_files,
                                        downloaded_bytes: done_bytes,
                                        total_bytes,
                                        bytes_per_sec: ctrl_ref.current_bps(),
                                        active_connections: active_ref.load(Ordering::Acquire),
                                        target_connections: ctrl_ref.current_target(),
                                        chunk_size_bytes: ctrl_ref.current_chunk_size(),
                                        rtt_ms,
                                        percent: pct,
                                    });
                                }
                            },
                        )
                        .await;

                        match res {
                            Ok(part_path) => {
                                staged_path_ok = Some(part_path);
                                attempt_err = None;
                                break;
                            }
                            Err(ThkError::Cancelled) => {
                                attempt_err = Some(ThkError::Cancelled);
                                break;
                            }
                            Err(e) => {
                                ftp_opt = None;
                                ctrl_ref.report_stall();
                                attempt_err = Some(e);
                                if attempt + 1 < MAX_FILE_ATTEMPTS {
                                    tokio::time::sleep(Duration::from_millis(300)).await;
                                }
                            }
                        }
                    }

                    match staged_path_ok {
                        Some(part_path) => {
                            remaining_ref.fetch_sub(1, Ordering::AcqRel);
                            let done_files = completed_ref.fetch_add(1, Ordering::AcqRel) + 1;
                            staged_ref.lock().await.push((part_path, entry.clone()));
                            let done_bytes = bytes_ref.load(Ordering::Acquire);
                            let pct = if total_bytes > 0 {
                                ((done_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0)
                                    as f32
                            } else {
                                ((done_files as f32 / total_files.max(1) as f32) * 100.0)
                                    .clamp(0.0, 100.0)
                            };
                            cb_ref(ModSyncClientProgress {
                                phase: "downloading".into(),
                                message: format!("Verified {}", entry.file_name),
                                transport: t_kind,
                                completed_files: done_files,
                                total_files,
                                downloaded_bytes: done_bytes,
                                total_bytes,
                                bytes_per_sec: ctrl_ref.current_bps(),
                                active_connections: active_ref.load(Ordering::Acquire),
                                target_connections: ctrl_ref.current_target(),
                                chunk_size_bytes: ctrl_ref.current_chunk_size(),
                                rtt_ms,
                                percent: pct,
                            });
                        }
                        None => {
                            let err = attempt_err.unwrap_or_else(|| {
                                ThkError::Process("Mod download failed unexpectedly.".into())
                            });
                            set_first_error(&err_ref, err).await;
                            break;
                        }
                    }
                }

                if let Some(mut ftp) = ftp_opt {
                    let _ = timeout(Duration::from_secs(3), ftp.quit()).await;
                }
            }));
        }

        for handle in handles {
            let _ = handle.await;
        }
    }

    if let Some(err) = first_error.lock().await.take() {
        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }
        return Err(err);
    }
    if cancel.is_cancelled() {
        return Err(ThkError::Cancelled);
    }

    let commit_mods_dir = mods_dir.to_path_buf();
    let commit_staging = staging_dir.clone();
    let commit_renames = plan.to_rename.clone();
    let commit_deletes = plan.to_delete.clone();
    let commit_staged = staged_pairs.lock().await.clone();

    tokio::task::spawn_blocking(move || {
        commit_sync_plan_blocking(
            &commit_mods_dir,
            &commit_staging,
            &commit_renames,
            &commit_staged,
            &commit_deletes,
        )
    })
    .await
    .map_err(|e| ThkError::Process(format!("Failed committing synced mods: {e}")))??;

    let final_bytes = downloaded_bytes.load(Ordering::Acquire);
    progress_cb(ModSyncClientProgress {
        phase: "complete".into(),
        message: "Mod sync complete.".into(),
        transport: t_kind,
        completed_files: total_files,
        total_files,
        downloaded_bytes: final_bytes,
        total_bytes,
        bytes_per_sec: controller.current_bps(),
        active_connections: 0,
        target_connections: controller.current_target(),
        chunk_size_bytes: controller.current_chunk_size(),
        rtt_ms,
        percent: 100.0,
    });

    Ok(ModSyncReport {
        sync_id: manifest.sync_id,
        source_name: manifest.source_name,
        game_version: manifest.game_version,
        loader: manifest.loader,
        revision: manifest.revision,
        transport: t_kind,
        rtt_ms,
        downloaded_files: total_files,
        downloaded_bytes: final_bytes,
        renamed_files: plan.to_rename.len(),
        deleted_files: plan.to_delete.len(),
        skipped_files: plan.skipped_count,
    })
}

async fn set_first_error(slot: &AsyncMutex<Option<ThkError>>, err: ThkError) {
    let mut guard = slot.lock().await;
    if guard.is_none() {
        *guard = Some(err);
    }
}

pub(crate) fn staging_part_filename(file_name: &str, sha256: &str) -> String {
    let digest = thk_core::hash::sha256_bytes(format!("{file_name}:{sha256}").as_bytes());
    format!("{}.part", &digest[..24])
}

fn saturating_sub_atomic(atom: &AtomicU64, delta: u64) {
    if delta == 0 {
        return;
    }
    let mut cur = atom.load(Ordering::Acquire);
    while let Err(actual) = atom.compare_exchange_weak(
        cur,
        cur.saturating_sub(delta),
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        cur = actual;
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_single_mod_via_ftp<F>(
    ftp: &mut AsyncRustlsFtpStream,
    entry: &ModSyncFileEntry,
    staging_dir: &Path,
    controller: &AdaptiveConcurrencyController,
    limiter: &BandwidthLimiter,
    downloaded_bytes: &AtomicU64,
    remaining_files: &AtomicUsize,
    cancel: &CancellationToken,
    on_tick: F,
) -> ThkResult<PathBuf>
where
    F: Fn(bool),
{
    let safe_part_name = staging_part_filename(&entry.file_name, &entry.sha256);
    let part_path = SafePath::resolve_child(staging_dir, &safe_part_name)?;

    let existing_len = match tokio::fs::metadata(&part_path).await {
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    };

    if existing_len == entry.size {
        let p_check = part_path.clone();
        let sha_check = entry.sha256.clone();
        let valid = tokio::task::spawn_blocking(move || {
            sha256_file(&p_check).map(|h| h.eq_ignore_ascii_case(&sha_check))
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(false);
        if valid {
            downloaded_bytes.fetch_add(entry.size, Ordering::Relaxed);
            on_tick(true);
            return Ok(part_path);
        }
        let _ = tokio::fs::remove_file(&part_path).await;
    } else if existing_len > entry.size {
        let _ = tokio::fs::remove_file(&part_path).await;
    }

    let resume_offset = match tokio::fs::metadata(&part_path).await {
        Ok(m) if m.is_file() && m.len() > 0 && m.len() < entry.size => m.len(),
        _ => 0,
    };

    let mut bytes_added_this_attempt = 0u64;
    let attempt_res: ThkResult<PathBuf> = async {
        let (_, ctrl_idle_timeout) = controller.current_timeouts();
        let cmd_timeout = ctrl_idle_timeout.max(Duration::from_secs(20));

        let mut file = if resume_offset > 0 {
            let offset_usize = usize::try_from(resume_offset).map_err(|_| {
                ThkError::InvalidInput("Resume offset exceeds address space".into())
            })?;
            tokio::select! {
                _ = cancel.cancelled() => return Err(ThkError::Cancelled),
                res = timeout(cmd_timeout, ftp.resume_transfer(offset_usize)) => {
                    res.map_err(|_| ThkError::Process("FTP REST timed out.".into()))?
                        .map_err(|e| ThkError::Process(format!("FTP REST failed: {e}")))?
                }
            };
            downloaded_bytes.fetch_add(resume_offset, Ordering::Relaxed);
            bytes_added_this_attempt = bytes_added_this_attempt.saturating_add(resume_offset);
            tokio::fs::OpenOptions::new()
                .write(true)
                .append(true)
                .open(&part_path)
                .await?
        } else {
            tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part_path)
                .await?
        };

        let mut stream = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = timeout(cmd_timeout, ftp.retr_as_stream(&entry.file_name)) => {
                res.map_err(|_| ThkError::Process(format!("FTP RETR '{}' timed out", entry.file_name)))?
                    .map_err(|e| ThkError::Process(format!("FTP RETR '{}' failed: {e}", entry.file_name)))?
            }
        };

        let mut buf = vec![0u8; 512 * 1024];
        let mut received_this_file = resume_offset;

        loop {
            if cancel.is_cancelled() {
                return Err(ThkError::Cancelled);
            }
            let chunk_cap = controller.current_chunk_size().min(buf.len());
            let (_, read_idle_timeout) = controller.current_timeouts();
            let n = tokio::select! {
                _ = cancel.cancelled() => return Err(ThkError::Cancelled),
                res = timeout(read_idle_timeout, stream.read(&mut buf[..chunk_cap])) => {
                    res.map_err(|_| ThkError::Process(format!("Timed out receiving {}", entry.file_name)))?
                        .map_err(|e| ThkError::Process(format!("Read error on {}: {e}", entry.file_name)))?
                }
            };
            if n == 0 {
                break;
            }
            limiter.acquire(n, cancel).await?;
            file.write_all(&buf[..n]).await?;
            received_this_file = received_this_file.saturating_add(n as u64);
            downloaded_bytes.fetch_add(n as u64, Ordering::Relaxed);
            bytes_added_this_attempt = bytes_added_this_attempt.saturating_add(n as u64);
            controller.notify_bytes(n as u64, remaining_files.load(Ordering::Acquire));
            on_tick(false);
        }

        file.flush().await?;
        file.sync_all().await?;
        drop(file);

        let (_, finish_idle) = controller.current_timeouts();
        let finish_timeout = finish_idle.max(Duration::from_secs(20));
        tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = timeout(finish_timeout, stream.finish()) => {
                res.map_err(|_| ThkError::Process(format!("FTP finish timed out on '{}'", entry.file_name)))?
                    .map_err(|e| ThkError::Process(format!("FTP finish error on '{}': {e}", entry.file_name)))?
            }
        };

        if received_this_file != entry.size {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(ThkError::Process(format!(
                "Size mismatch for {}: expected {} bytes, got {} bytes",
                entry.file_name, entry.size, received_this_file
            )));
        }

        let check_path = part_path.clone();
        let expected_sha = entry.sha256.clone();
        let actual_sha = tokio::task::spawn_blocking(move || sha256_file(&check_path))
            .await
            .map_err(|e| ThkError::Process(format!("Hash task failed: {e}")))??;
        if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(ThkError::HashMismatch {
                file: entry.file_name.clone(),
                expected: expected_sha,
                actual: actual_sha,
            });
        }

        on_tick(true);
        Ok(part_path)
    }
    .await;

    if attempt_res.is_err() {
        saturating_sub_atomic(downloaded_bytes, bytes_added_this_attempt);
    }
    attempt_res
}

fn sweep_stale_ftpsync_staging_dirs(mods_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return;
    };
    let Some(cutoff) = std::time::SystemTime::now().checked_sub(Duration::from_secs(24 * 3600))
    else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(".thk-ftpsync-") {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let is_stale = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .is_some_and(|mtime| mtime < cutoff);
        if is_stale {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

fn move_staged_file(src: &Path, dst: &Path) -> ThkResult<()> {
    if dst.exists() {
        thk_core::remove_file_with_retry_sync(dst)?;
    }
    match thk_core::rename_with_retry_sync(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(src, dst)?;
            let _ = thk_core::remove_file_with_retry_sync(src);
            Ok(())
        }
    }
}

fn commit_sync_plan_blocking(
    mods_dir: &Path,
    staging_dir: &Path,
    renames: &[(String, String)],
    staged: &[(PathBuf, ModSyncFileEntry)],
    deletes: &[String],
) -> ThkResult<()> {
    std::fs::create_dir_all(mods_dir)?;

    for (from_name, to_name) in renames {
        let from_valid = SafePath::validate_single_name(from_name)?;
        let to_valid = SafePath::validate_single_name(to_name)?;
        let from_path = SafePath::resolve_child(mods_dir, from_valid)?;
        let to_path = SafePath::resolve_child(mods_dir, to_valid)?;
        if from_path.is_file() {
            if to_path.exists() {
                thk_core::remove_file_with_retry_sync(&to_path)?;
            }
            thk_core::rename_with_retry_sync(&from_path, &to_path)?;
        }
    }

    for (part_path, entry) in staged {
        let valid_name = SafePath::validate_single_name(&entry.file_name)?;
        let dest_path = SafePath::resolve_child(mods_dir, valid_name)?;
        if let Some(twin_name) = toggle_twin_filename(&entry.file_name) {
            if let Ok(valid_twin) = SafePath::validate_single_name(&twin_name) {
                if let Ok(twin_path) = SafePath::resolve_child(mods_dir, valid_twin) {
                    if twin_path.is_file() {
                        thk_core::remove_file_with_retry_sync(&twin_path)?;
                    }
                }
            }
        }
        move_staged_file(part_path, &dest_path)?;
    }

    for del_name in deletes {
        let valid_del = SafePath::validate_single_name(del_name)?;
        let del_path = SafePath::resolve_child(mods_dir, valid_del)?;
        if let Ok(meta) = std::fs::symlink_metadata(&del_path) {
            if !meta.file_type().is_symlink() && meta.is_file() {
                thk_core::remove_file_with_retry_sync(&del_path)?;
            }
        }
    }

    let _ = std::fs::remove_dir_all(staging_dir);
    Ok(())
}

use crate::ftp_mod_sync::adaptive::{adaptive_chunk_size, BandwidthLimiter, RollingSpeedMeter};
use crate::ftp_mod_sync::key::{constant_time_eq, MOD_SYNC_KEY_PREFIX};
use crate::ftp_mod_sync::manifest::{
    is_valid_mod_sync_filename, ModDirectoryIndex, ModSourceMeta, ModSyncManifest,
    MANIFEST_FILE_NAME,
};
use chrono::{TimeZone, Utc};
use std::collections::HashMap;
use std::io::SeekFrom;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use thk_core::{SafePath, ThkError, ThkResult};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Semaphore};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const MAX_CONTROL_LINE_BYTES: usize = 4096;
const MAX_CONTROL_SESSIONS: usize = 64;
const PASSIVE_PORT_TTL: Duration = Duration::from_secs(30);
const CONTROL_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const DATA_ACCEPT_TIMEOUT: Duration = Duration::from_secs(15);
const MANIFEST_WATCH_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Default)]
pub struct AllowedPassivePorts {
    ports: Arc<Mutex<HashMap<u16, Instant>>>,
}

impl AllowedPassivePorts {
    pub fn register(&self, port: u16) {
        let now = Instant::now();
        let mut guard = self.ports.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, created| now.duration_since(*created) <= PASSIVE_PORT_TTL);
        guard.insert(port, now);
    }

    pub fn consume(&self, port: u16) -> bool {
        let now = Instant::now();
        let mut guard = self.ports.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, created| now.duration_since(*created) <= PASSIVE_PORT_TTL);
        guard.remove(&port).is_some()
    }
}

#[derive(Debug, Clone)]
pub enum FtpServerEvent {
    ManifestUpdated(ModSyncManifest),
    StatsUpdated {
        active_transfers: usize,
        send_bytes_per_sec: u64,
        total_bytes_sent: u64,
    },
}

pub struct EmbeddedModFtpServer {
    pub bound_port: u16,
    pub allowed_passive_ports: AllowedPassivePorts,
    manifest: Arc<RwLock<ModSyncManifest>>,
    index: Arc<Mutex<ModDirectoryIndex>>,
    mods_dir: PathBuf,
    source_meta: ModSourceMeta,
    active_transfers: Arc<AtomicUsize>,
    total_bytes_sent: Arc<AtomicU64>,
    speed_meter: Arc<RollingSpeedMeter>,
    upload_limiter: Arc<BandwidthLimiter>,
}

pub struct FtpServerConfig {
    pub mods_dir: PathBuf,
    pub source_meta: ModSourceMeta,
    pub username: String,
    pub token: String,
    pub preferred_port: u16,
    pub upload_limiter: Arc<BandwidthLimiter>,
}

impl EmbeddedModFtpServer {
    pub async fn start(
        cfg: FtpServerConfig,
        cancel: CancellationToken,
        events_tx: Option<mpsc::UnboundedSender<FtpServerEvent>>,
    ) -> ThkResult<Self> {
        let FtpServerConfig {
            mods_dir,
            source_meta,
            username,
            token,
            preferred_port,
            upload_limiter,
        } = cfg;
        let init_dir = mods_dir.clone();
        let init_meta = source_meta.clone();
        let (initial_manifest, initial_index) = tokio::task::spawn_blocking(move || {
            let mut idx = ModDirectoryIndex::default();
            let (manifest, _) = idx.refresh(&init_dir, &init_meta)?;
            Ok::<_, ThkError>((manifest, idx))
        })
        .await
        .map_err(|e| ThkError::Process(format!("Failed scanning mods directory: {e}")))??;

        let listener = if preferred_port > 0 {
            match TcpListener::bind(("0.0.0.0", preferred_port)).await {
                Ok(l) => l,
                Err(_) => TcpListener::bind(("0.0.0.0", 0)).await?,
            }
        } else {
            TcpListener::bind(("0.0.0.0", 0)).await?
        };
        let bound_port = listener.local_addr()?.port();

        let manifest = Arc::new(RwLock::new(initial_manifest));
        let index = Arc::new(Mutex::new(initial_index));
        let allowed_passive_ports = AllowedPassivePorts::default();
        let active_transfers = Arc::new(AtomicUsize::new(0));
        let total_bytes_sent = Arc::new(AtomicU64::new(0));
        let speed_meter = Arc::new(RollingSpeedMeter::new());

        let watch_cancel = cancel.clone();
        let watch_dir = mods_dir.clone();
        let watch_meta = source_meta.clone();
        let watch_index = Arc::clone(&index);
        let watch_manifest = Arc::clone(&manifest);
        let watch_tx = events_tx.clone();
        let watch_transfers = Arc::clone(&active_transfers);
        let watch_sent = Arc::clone(&total_bytes_sent);
        let watch_speed = Arc::clone(&speed_meter);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = watch_cancel.cancelled() => break,
                    _ = tokio::time::sleep(MANIFEST_WATCH_INTERVAL) => {}
                }
                let dir = watch_dir.clone();
                let meta = watch_meta.clone();
                let idx_arc = Arc::clone(&watch_index);
                let refresh_res = tokio::task::spawn_blocking(move || {
                    let mut idx = idx_arc.lock().unwrap_or_else(|e| e.into_inner());
                    idx.refresh(&dir, &meta)
                })
                .await;
                if let Ok(Ok((next_manifest, changed))) = refresh_res {
                    if changed {
                        {
                            let mut guard =
                                watch_manifest.write().unwrap_or_else(|e| e.into_inner());
                            *guard = next_manifest.clone();
                        }
                        if let Some(ref tx) = watch_tx {
                            let _ = tx.send(FtpServerEvent::ManifestUpdated(next_manifest));
                        }
                    }
                }
                if let Some(ref tx) = watch_tx {
                    let _ = tx.send(FtpServerEvent::StatsUpdated {
                        active_transfers: watch_transfers.load(Ordering::Acquire),
                        send_bytes_per_sec: watch_speed.bytes_per_sec(),
                        total_bytes_sent: watch_sent.load(Ordering::Acquire),
                    });
                }
            }
        });

        let accept_ctx = Arc::new(FtpSessionContext {
            mods_dir: mods_dir.clone(),
            username,
            token,
            manifest: Arc::clone(&manifest),
            allowed_passive_ports: allowed_passive_ports.clone(),
            active_transfers: Arc::clone(&active_transfers),
            total_bytes_sent: Arc::clone(&total_bytes_sent),
            speed_meter: Arc::clone(&speed_meter),
            upload_limiter: Arc::clone(&upload_limiter),
            events_tx,
            cancel: cancel.clone(),
        });

        let sessions_sem = Arc::new(Semaphore::new(MAX_CONTROL_SESSIONS));
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = cancel.cancelled() => break,
                    res = listener.accept() => res,
                };
                let Ok((stream, _peer)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let Ok(permit) = sessions_sem.clone().try_acquire_owned() else {
                    drop(stream);
                    continue;
                };
                let ctx = Arc::clone(&accept_ctx);
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = handle_ftp_control_session(stream, ctx).await;
                });
            }
        });

        Ok(Self {
            bound_port,
            allowed_passive_ports,
            manifest,
            index,
            mods_dir,
            source_meta,
            active_transfers,
            total_bytes_sent,
            speed_meter,
            upload_limiter,
        })
    }

    pub fn current_manifest(&self) -> ModSyncManifest {
        self.manifest
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn current_stats(&self) -> (usize, u64, u64) {
        (
            self.active_transfers.load(Ordering::Acquire),
            self.speed_meter.bytes_per_sec(),
            self.total_bytes_sent.load(Ordering::Acquire),
        )
    }

    pub fn set_upload_limit_kbps(&self, kbps: u64) {
        self.upload_limiter.set_limit_bps(kbps.saturating_mul(1024));
    }

    pub async fn refresh_now(&self) -> ThkResult<(ModSyncManifest, bool)> {
        let dir = self.mods_dir.clone();
        let meta = self.source_meta.clone();
        let idx_arc = Arc::clone(&self.index);
        let (next, changed) = tokio::task::spawn_blocking(move || {
            let mut idx = idx_arc.lock().unwrap_or_else(|e| e.into_inner());
            idx.refresh(&dir, &meta)
        })
        .await
        .map_err(|e| ThkError::Process(format!("Failed refreshing mod index: {e}")))??;

        if changed {
            let mut guard = self.manifest.write().unwrap_or_else(|e| e.into_inner());
            *guard = next.clone();
        }
        Ok((next, changed))
    }
}

struct FtpSessionContext {
    mods_dir: PathBuf,
    username: String,
    token: String,
    manifest: Arc<RwLock<ModSyncManifest>>,
    allowed_passive_ports: AllowedPassivePorts,
    active_transfers: Arc<AtomicUsize>,
    total_bytes_sent: Arc<AtomicU64>,
    speed_meter: Arc<RollingSpeedMeter>,
    upload_limiter: Arc<BandwidthLimiter>,
    events_tx: Option<mpsc::UnboundedSender<FtpServerEvent>>,
    cancel: CancellationToken,
}

struct TransferCountGuard<'a> {
    ctx: &'a FtpSessionContext,
}

impl<'a> TransferCountGuard<'a> {
    fn enter(ctx: &'a FtpSessionContext) -> Self {
        let active = ctx.active_transfers.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(ref tx) = ctx.events_tx {
            let _ = tx.send(FtpServerEvent::StatsUpdated {
                active_transfers: active,
                send_bytes_per_sec: ctx.speed_meter.bytes_per_sec(),
                total_bytes_sent: ctx.total_bytes_sent.load(Ordering::Acquire),
            });
        }
        Self { ctx }
    }
}

impl Drop for TransferCountGuard<'_> {
    fn drop(&mut self) {
        let active = self
            .ctx
            .active_transfers
            .fetch_sub(1, Ordering::AcqRel)
            .saturating_sub(1);
        if let Some(ref tx) = self.ctx.events_tx {
            let _ = tx.send(FtpServerEvent::StatsUpdated {
                active_transfers: active,
                send_bytes_per_sec: self.ctx.speed_meter.bytes_per_sec(),
                total_bytes_sent: self.ctx.total_bytes_sent.load(Ordering::Acquire),
            });
        }
    }
}

async fn read_ftp_line(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    cancel: &CancellationToken,
) -> Option<String> {
    let mut line_buf = Vec::with_capacity(128);
    loop {
        let mut byte = [0u8; 1];
        let n = tokio::select! {
            _ = cancel.cancelled() => return None,
            res = timeout(CONTROL_IDLE_TIMEOUT, reader.read(&mut byte)) => match res {
                Ok(Ok(n)) => n,
                _ => return None,
            }
        };
        if n == 0 {
            if line_buf.is_empty() {
                return None;
            }
            break;
        }
        if byte[0] == b'\n' {
            break;
        }
        if byte[0] != b'\r' {
            if line_buf.len() >= MAX_CONTROL_LINE_BYTES {
                return None;
            }
            line_buf.push(byte[0]);
        }
    }
    Some(String::from_utf8_lossy(&line_buf).into_owned())
}

fn clean_ftp_root_filename(raw: &str) -> &str {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_prefix('/').unwrap_or(trimmed);
    trimmed.strip_prefix("./").unwrap_or(trimmed)
}

fn format_mdtm_timestamp(unix_secs: i64) -> String {
    Utc.timestamp_opt(unix_secs, 0)
        .single()
        .unwrap_or_else(Utc::now)
        .format("%Y%m%d%H%M%S")
        .to_string()
}

fn format_list_timestamp(unix_secs: i64) -> String {
    Utc.timestamp_opt(unix_secs, 0)
        .single()
        .unwrap_or_else(Utc::now)
        .format("%b %d %H:%M")
        .to_string()
}

fn resolve_transfer_target(ctx: &FtpSessionContext, raw_arg: &str) -> Option<ResolvedTarget> {
    let clean = clean_ftp_root_filename(raw_arg);
    if clean == MANIFEST_FILE_NAME {
        let manifest = ctx
            .manifest
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let bytes = serde_json::to_vec_pretty(&manifest).ok()?;
        return Some(ResolvedTarget::Memory {
            bytes,
            modified_unix: manifest.generated_at_unix,
        });
    }
    if !is_valid_mod_sync_filename(clean) {
        return None;
    }
    let validated = SafePath::validate_single_name(clean).ok()?;
    let path = SafePath::resolve_child(&ctx.mods_dir, validated).ok()?;
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let modified_unix = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    Some(ResolvedTarget::File {
        path,
        size: meta.len(),
        modified_unix,
    })
}

enum ResolvedTarget {
    Memory {
        bytes: Vec<u8>,
        modified_unix: i64,
    },
    File {
        path: PathBuf,
        size: u64,
        modified_unix: i64,
    },
}

async fn handle_ftp_control_session(
    stream: TcpStream,
    ctx: Arc<FtpSessionContext>,
) -> ThkResult<()> {
    let _ = stream.set_nodelay(true);
    let local_ip = stream.local_addr()?.ip();
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    write_half
        .write_all(b"220 TriHienKun Mod Sync FTP Ready\r\n")
        .await?;

    let mut pending_user: Option<String> = None;
    let mut authenticated = false;
    let mut rest_offset: u64 = 0;
    let mut pending_passive: Option<(TcpListener, u16)> = None;

    while let Some(line) = read_ftp_line(&mut reader, &ctx.cancel).await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (cmd_raw, arg) = match trimmed.split_once(char::is_whitespace) {
            Some((c, rest)) => (c, rest.trim_start()),
            None => (trimmed, ""),
        };
        let cmd = cmd_raw.to_ascii_uppercase();

        match cmd.as_str() {
            "USER" => {
                pending_user = Some(arg.trim().to_string());
                authenticated = false;
                write_half
                    .write_all(b"331 Password required for user.\r\n")
                    .await?;
            }
            "PASS" => {
                let user_ok = pending_user
                    .as_deref()
                    .is_some_and(|u| constant_time_eq(u.as_bytes(), ctx.username.as_bytes()));
                let pass_ok = constant_time_eq(arg.as_bytes(), ctx.token.as_bytes());
                if user_ok && pass_ok {
                    authenticated = true;
                    write_half.write_all(b"230 Login successful.\r\n").await?;
                } else {
                    authenticated = false;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    write_half.write_all(b"530 Login incorrect.\r\n").await?;
                }
            }
            "QUIT" => {
                let _ = write_half.write_all(b"221 Goodbye.\r\n").await;
                break;
            }
            "NOOP" => {
                write_half.write_all(b"200 NOOP ok.\r\n").await?;
            }
            "SYST" => {
                write_half.write_all(b"215 UNIX Type: L8\r\n").await?;
            }
            "FEAT" => {
                write_half
                    .write_all(
                        b"211-Features:\r\n SIZE\r\n REST STREAM\r\n MDTM\r\n EPSV\r\n PASV\r\n MLSD\r\n UTF8\r\n211 End\r\n",
                    )
                    .await?;
            }
            "OPTS" => {
                if arg.eq_ignore_ascii_case("UTF8 ON") || arg.eq_ignore_ascii_case("UTF8") {
                    write_half.write_all(b"200 UTF8 mode enabled.\r\n").await?;
                } else {
                    write_half
                        .write_all(b"501 Option not supported.\r\n")
                        .await?;
                }
            }
            _ if !authenticated => {
                write_half
                    .write_all(b"530 Please login with USER and PASS.\r\n")
                    .await?;
            }
            "TYPE" => {
                let kind = arg.trim().to_ascii_uppercase();
                if kind == "I" || kind == "A" || kind == "L 8" {
                    let msg = format!("200 Type set to {kind}.\r\n");
                    write_half.write_all(msg.as_bytes()).await?;
                } else {
                    write_half.write_all(b"504 Unsupported type.\r\n").await?;
                }
            }
            "PWD" | "XPWD" => {
                write_half
                    .write_all(b"257 \"/\" is the current directory.\r\n")
                    .await?;
            }
            "CWD" | "XCWD" => {
                let target = arg.trim();
                if target.is_empty() || target == "/" || target == "." || target == "./" {
                    write_half
                        .write_all(b"250 Directory changed to /.\r\n")
                        .await?;
                } else {
                    write_half
                        .write_all(b"550 Read-only mod sync root directory.\r\n")
                        .await?;
                }
            }
            "CDUP" => {
                write_half
                    .write_all(b"250 Directory changed to /.\r\n")
                    .await?;
            }
            "REST" => {
                rest_offset = 0;
                match arg.trim().parse::<u64>() {
                    Ok(off) => {
                        rest_offset = off;
                        let msg = format!("350 Restarting at {off}.\r\n");
                        write_half.write_all(msg.as_bytes()).await?;
                    }
                    Err(_) => {
                        write_half
                            .write_all(b"501 Invalid restart offset.\r\n")
                            .await?;
                    }
                }
            }
            "SIZE" => {
                rest_offset = 0;
                match resolve_transfer_target(&ctx, arg) {
                    Some(ResolvedTarget::Memory { bytes, .. }) => {
                        let msg = format!("213 {}\r\n", bytes.len());
                        write_half.write_all(msg.as_bytes()).await?;
                    }
                    Some(ResolvedTarget::File { size, .. }) => {
                        let msg = format!("213 {size}\r\n");
                        write_half.write_all(msg.as_bytes()).await?;
                    }
                    None => {
                        write_half.write_all(b"550 File not found.\r\n").await?;
                    }
                }
            }
            "MDTM" => {
                rest_offset = 0;
                match resolve_transfer_target(&ctx, arg) {
                    Some(
                        ResolvedTarget::Memory { modified_unix, .. }
                        | ResolvedTarget::File { modified_unix, .. },
                    ) => {
                        let msg = format!("213 {}\r\n", format_mdtm_timestamp(modified_unix));
                        write_half.write_all(msg.as_bytes()).await?;
                    }
                    None => {
                        write_half.write_all(b"550 File not found.\r\n").await?;
                    }
                }
            }
            "EPSV" => {
                if let Some((_, old_port)) = pending_passive.take() {
                    ctx.allowed_passive_ports.consume(old_port);
                }
                let data_listener = TcpListener::bind(SocketAddr::new(local_ip, 0)).await?;
                let port = data_listener.local_addr()?.port();
                ctx.allowed_passive_ports.register(port);
                pending_passive = Some((data_listener, port));
                let msg = format!("229 Entering Extended Passive Mode (|||{port}|)\r\n");
                write_half.write_all(msg.as_bytes()).await?;
            }
            "PASV" => {
                if let IpAddr::V4(v4) = local_ip {
                    if let Some((_, old_port)) = pending_passive.take() {
                        ctx.allowed_passive_ports.consume(old_port);
                    }
                    let data_listener = TcpListener::bind(SocketAddr::new(local_ip, 0)).await?;
                    let port = data_listener.local_addr()?.port();
                    ctx.allowed_passive_ports.register(port);
                    pending_passive = Some((data_listener, port));
                    let [a, b, c, d] = v4.octets();
                    let p1 = port >> 8;
                    let p2 = port & 0xFF;
                    let msg = format!("227 Entering Passive Mode ({a},{b},{c},{d},{p1},{p2})\r\n");
                    write_half.write_all(msg.as_bytes()).await?;
                } else {
                    write_half
                        .write_all(b"522 Network protocol not supported, use EPSV.\r\n")
                        .await?;
                }
            }
            "LIST" | "NLST" | "MLSD" => {
                rest_offset = 0;
                let Some((listener, port)) = pending_passive.take() else {
                    write_half
                        .write_all(b"425 Use EPSV or PASV first.\r\n")
                        .await?;
                    continue;
                };
                let (manifest_len, manifest_ts, files) = {
                    let manifest = ctx.manifest.read().unwrap_or_else(|e| e.into_inner());
                    let m_bytes = serde_json::to_vec_pretty(&*manifest).unwrap_or_default();
                    (
                        m_bytes.len() as u64,
                        manifest.generated_at_unix,
                        manifest.files.clone(),
                    )
                };
                let mut listing = String::new();
                match cmd.as_str() {
                    "NLST" => {
                        listing.push_str(&format!("{MANIFEST_FILE_NAME}\r\n"));
                        for f in &files {
                            listing.push_str(&format!("{}\r\n", f.file_name));
                        }
                    }
                    "MLSD" => {
                        listing.push_str(&format!(
                            "type=file;size={manifest_len};modify={}; {MANIFEST_FILE_NAME}\r\n",
                            format_mdtm_timestamp(manifest_ts)
                        ));
                        for f in &files {
                            listing.push_str(&format!(
                                "type=file;size={};modify={}; {}\r\n",
                                f.size,
                                format_mdtm_timestamp(f.modified_unix),
                                f.file_name
                            ));
                        }
                    }
                    _ => {
                        listing.push_str(&format!(
                            "-r--r--r-- 1 modsync modsync {manifest_len} {} {MANIFEST_FILE_NAME}\r\n",
                            format_list_timestamp(manifest_ts)
                        ));
                        for f in &files {
                            listing.push_str(&format!(
                                "-r--r--r-- 1 modsync modsync {} {} {}\r\n",
                                f.size,
                                format_list_timestamp(f.modified_unix),
                                f.file_name
                            ));
                        }
                    }
                }

                let accepted = tokio::select! {
                    _ = ctx.cancel.cancelled() => {
                        ctx.allowed_passive_ports.consume(port);
                        return Err(ThkError::Cancelled);
                    }
                    res = timeout(DATA_ACCEPT_TIMEOUT, listener.accept()) => res,
                };
                ctx.allowed_passive_ports.consume(port);
                let Ok(Ok((mut data_stream, _))) = accepted else {
                    write_half
                        .write_all(b"425 Data connection timed out.\r\n")
                        .await?;
                    continue;
                };
                write_half
                    .write_all(b"150 Opening ASCII mode data connection for directory listing.\r\n")
                    .await?;
                let list_ok = tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(ThkError::Cancelled),
                    res = timeout(Duration::from_secs(30), async {
                        data_stream.write_all(listing.as_bytes()).await?;
                        data_stream.shutdown().await
                    }) => matches!(res, Ok(Ok(()))),
                };
                if list_ok {
                    drop(data_stream);
                    write_half.write_all(b"226 Directory send OK.\r\n").await?;
                } else {
                    write_half
                        .write_all(b"426 Connection closed; transfer aborted.\r\n")
                        .await?;
                }
            }
            "RETR" => {
                let offset = rest_offset;
                rest_offset = 0;
                let Some(target) = resolve_transfer_target(&ctx, arg) else {
                    if let Some((_, old_port)) = pending_passive.take() {
                        ctx.allowed_passive_ports.consume(old_port);
                    }
                    write_half.write_all(b"550 File not found.\r\n").await?;
                    continue;
                };
                let target_size = match &target {
                    ResolvedTarget::Memory { bytes, .. } => bytes.len() as u64,
                    ResolvedTarget::File { size, .. } => *size,
                };
                if offset > target_size {
                    if let Some((_, old_port)) = pending_passive.take() {
                        ctx.allowed_passive_ports.consume(old_port);
                    }
                    write_half
                        .write_all(b"550 Requested offset exceeds file length.\r\n")
                        .await?;
                    continue;
                }
                let Some((listener, port)) = pending_passive.take() else {
                    write_half
                        .write_all(b"425 Use EPSV or PASV first.\r\n")
                        .await?;
                    continue;
                };
                let accepted = tokio::select! {
                    _ = ctx.cancel.cancelled() => {
                        ctx.allowed_passive_ports.consume(port);
                        return Err(ThkError::Cancelled);
                    }
                    res = timeout(DATA_ACCEPT_TIMEOUT, listener.accept()) => res,
                };
                ctx.allowed_passive_ports.consume(port);
                let Ok(Ok((mut data_stream, _))) = accepted else {
                    write_half
                        .write_all(b"425 Data connection timed out.\r\n")
                        .await?;
                    continue;
                };
                let _ = data_stream.set_nodelay(true);
                write_half
                    .write_all(b"150 Opening binary mode data connection.\r\n")
                    .await?;

                let _transfer_guard = TransferCountGuard::enter(&ctx);
                let stream_res =
                    stream_target_to_socket(target, offset, &mut data_stream, &ctx).await;
                match stream_res {
                    Ok(()) => {
                        let _ = timeout(Duration::from_secs(30), data_stream.shutdown()).await;
                        drop(data_stream);
                        write_half.write_all(b"226 Transfer complete.\r\n").await?;
                    }
                    Err(ThkError::Cancelled) => {
                        drop(data_stream);
                        return Err(ThkError::Cancelled);
                    }
                    Err(_) => {
                        drop(data_stream);
                        write_half
                            .write_all(b"426 Connection closed; transfer aborted.\r\n")
                            .await?;
                    }
                }
            }
            "STOR" | "APPE" | "STOU" | "DELE" | "RMD" | "XRMD" | "MKD" | "XMKD" | "RNFR"
            | "RNTO" => {
                rest_offset = 0;
                write_half
                    .write_all(b"550 Read-only mod sync server.\r\n")
                    .await?;
            }
            _ => {
                let _ = MOD_SYNC_KEY_PREFIX;
                write_half
                    .write_all(b"502 Command not implemented.\r\n")
                    .await?;
            }
        }
    }

    if let Some((_, old_port)) = pending_passive.take() {
        ctx.allowed_passive_ports.consume(old_port);
    }
    Ok(())
}

async fn stream_target_to_socket(
    target: ResolvedTarget,
    offset: u64,
    data_stream: &mut TcpStream,
    ctx: &FtpSessionContext,
) -> ThkResult<()> {
    match target {
        ResolvedTarget::Memory { bytes, .. } => {
            let slice = &bytes[offset as usize..];
            let mut pos = 0usize;
            while pos < slice.len() {
                let chunk_sz =
                    adaptive_chunk_size(ctx.speed_meter.bytes_per_sec()).min(slice.len() - pos);
                ctx.upload_limiter.acquire(chunk_sz, &ctx.cancel).await?;
                tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(ThkError::Cancelled),
                    res = timeout(Duration::from_secs(30), data_stream.write_all(&slice[pos..pos + chunk_sz])) => {
                        res.map_err(|_| ThkError::Process("FTP data write timed out.".into()))??;
                    }
                }
                pos += chunk_sz;
                ctx.speed_meter.record_bytes(chunk_sz as u64);
                ctx.total_bytes_sent
                    .fetch_add(chunk_sz as u64, Ordering::Relaxed);
            }
            Ok(())
        }
        ResolvedTarget::File { path, .. } => {
            let mut file = tokio::fs::File::open(&path).await?;
            if offset > 0 {
                file.seek(SeekFrom::Start(offset)).await?;
            }
            let mut buf = vec![0u8; 512 * 1024];
            loop {
                if ctx.cancel.is_cancelled() {
                    return Err(ThkError::Cancelled);
                }
                let chunk_sz = adaptive_chunk_size(ctx.speed_meter.bytes_per_sec()).min(buf.len());
                let n = file.read(&mut buf[..chunk_sz]).await?;
                if n == 0 {
                    break;
                }
                ctx.upload_limiter.acquire(n, &ctx.cancel).await?;
                tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(ThkError::Cancelled),
                    res = timeout(Duration::from_secs(30), data_stream.write_all(&buf[..n])) => {
                        res.map_err(|_| ThkError::Process("FTP data write timed out.".into()))??;
                    }
                }
                ctx.speed_meter.record_bytes(n as u64);
                ctx.total_bytes_sent.fetch_add(n as u64, Ordering::Relaxed);
            }
            Ok(())
        }
    }
}

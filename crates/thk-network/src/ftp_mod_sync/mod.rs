pub mod adaptive;
pub mod client;
pub mod key;
pub mod manifest;
pub mod server;
pub mod tunnel;

pub use adaptive::{
    adaptive_chunk_size, adaptive_timeouts, AdaptiveConcurrencyController, BandwidthLimiter,
    RollingSpeedMeter,
};
pub use client::{sync_mods_from_key, ModSyncClientOptions, ModSyncClientProgress, ModSyncReport};
pub use key::{
    constant_time_eq, decode_mod_sync_key, encode_mod_sync_key, generate_auth_token,
    ModSyncKeyPayload, ModSyncTransportKind, MOD_SYNC_KEY_PREFIX, MOD_SYNC_KEY_VERSION,
};
pub use manifest::{
    compute_sync_plan, is_valid_mod_sync_filename, parse_mod_filename, scan_local_mod_hashes,
    toggle_twin_filename, ModDirectoryIndex, ModSourceMeta, ModSyncFileEntry, ModSyncManifest,
    SyncPlan, MANIFEST_FILE_NAME, MANIFEST_VERSION,
};
pub use server::{AllowedPassivePorts, EmbeddedModFtpServer, FtpServerConfig, FtpServerEvent};
pub use tunnel::{start_ftp_tunnel_host, FtpTunnelProxy, MOD_SYNC_FTP_ALPN};

use crate::direct_host::detect_local_network_snapshot;
#[cfg(not(target_os = "android"))]
use keyring::Entry;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use thk_core::ThkResult;
#[cfg(not(target_os = "android"))]
use thk_core::{ThkError, APP_ID};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSyncHostInfo {
    pub sync_id: String,
    pub source_name: String,
    pub game_version: String,
    pub loader: String,
    pub loader_version: Option<String>,
    pub sync_key: String,
    pub ftp_port: u16,
    pub lan_addrs: Vec<String>,
    pub node_id: String,
    pub relay_connected: bool,
    pub mod_count: usize,
    pub total_bytes: u64,
    pub active_transfers: usize,
    pub send_bytes_per_sec: u64,
    pub total_bytes_sent: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSyncHostStatus {
    Idle,
    Starting,
    Running(Box<ModSyncHostInfo>),
    Stopped,
    Error(String),
}

#[derive(Debug, Clone)]
pub enum ModSyncHostEvent {
    StatusChanged {
        source_key: String,
        status: ModSyncHostStatus,
    },
}

#[derive(Clone)]
pub struct ModSyncHostHandle {
    cancel: CancellationToken,
    status: Arc<RwLock<ModSyncHostStatus>>,
    server: Arc<EmbeddedModFtpServer>,
}

impl ModSyncHostHandle {
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    pub fn current_status(&self) -> ModSyncHostStatus {
        self.status
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_upload_limit_kbps(&self, kbps: u64) {
        self.server.set_upload_limit_kbps(kbps);
    }

    pub async fn refresh_manifest(&self) -> ThkResult<ModSyncManifest> {
        let (manifest, _) = self.server.refresh_now().await?;
        {
            let mut guard = self.status.write().unwrap_or_else(|e| e.into_inner());
            if let ModSyncHostStatus::Running(ref mut info) = *guard {
                info.mod_count = manifest.files.len();
                info.total_bytes = manifest.total_bytes;
            }
        }
        Ok(manifest)
    }
}

pub struct ModSyncHostConfig {
    pub source_key: String,
    pub mods_dir: PathBuf,
    pub meta: ModSourceMeta,
    pub secret_key_b64: Option<String>,
    pub username: String,
    pub token: String,
    pub preferred_port: u16,
    pub upload_limit_kbps: u64,
    pub offline_local_only: bool,
}

fn emit_host_status(
    source_key: &str,
    status: &Arc<RwLock<ModSyncHostStatus>>,
    events_tx: &Option<mpsc::UnboundedSender<ModSyncHostEvent>>,
    next: ModSyncHostStatus,
) {
    {
        let mut guard = status.write().unwrap_or_else(|e| e.into_inner());
        *guard = next.clone();
    }
    if let Some(tx) = events_tx {
        let _ = tx.send(ModSyncHostEvent::StatusChanged {
            source_key: source_key.to_string(),
            status: next,
        });
    }
}

pub async fn start_mod_sync_host(
    config: ModSyncHostConfig,
    events_tx: Option<mpsc::UnboundedSender<ModSyncHostEvent>>,
) -> ThkResult<ModSyncHostHandle> {
    let status = Arc::new(RwLock::new(ModSyncHostStatus::Idle));
    emit_host_status(
        &config.source_key,
        &status,
        &events_tx,
        ModSyncHostStatus::Starting,
    );

    let cancel = CancellationToken::new();
    let limiter = Arc::new(BandwidthLimiter::new(
        config.upload_limit_kbps.saturating_mul(1024),
    ));
    let (srv_tx, mut srv_rx) = mpsc::unbounded_channel();

    let server = match EmbeddedModFtpServer::start(
        FtpServerConfig {
            mods_dir: config.mods_dir,
            source_meta: config.meta.clone(),
            username: config.username.clone(),
            token: config.token.clone(),
            preferred_port: config.preferred_port,
            upload_limiter: limiter,
        },
        cancel.clone(),
        Some(srv_tx),
    )
    .await
    {
        Ok(s) => Arc::new(s),
        Err(e) => {
            emit_host_status(
                &config.source_key,
                &status,
                &events_tx,
                ModSyncHostStatus::Error(e.to_string()),
            );
            return Err(e);
        }
    };

    let tunnel_binding = match start_ftp_tunnel_host(
        server.bound_port,
        server.allowed_passive_ports.clone(),
        config.secret_key_b64.as_deref(),
        config.offline_local_only,
        cancel.clone(),
    )
    .await
    {
        Ok(b) => b,
        Err(e) => {
            cancel.cancel();
            emit_host_status(
                &config.source_key,
                &status,
                &events_tx,
                ModSyncHostStatus::Error(e.to_string()),
            );
            return Err(e);
        }
    };

    let snap = tokio::task::spawn_blocking(detect_local_network_snapshot)
        .await
        .unwrap_or_default();
    let mut lan_addrs: Vec<String> = snap
        .interfaces
        .into_iter()
        .filter(|iface| !iface.is_virtual_hypervisor)
        .map(|iface| format!("{}:{}", iface.ipv4, server.bound_port))
        .collect();
    if lan_addrs.is_empty() {
        lan_addrs.push(format!("127.0.0.1:{}", server.bound_port));
    }

    let key_payload = ModSyncKeyPayload {
        v: MOD_SYNC_KEY_VERSION,
        sync_id: config.meta.sync_id.clone(),
        label: config.meta.source_name.clone(),
        game_version: config.meta.game_version.clone(),
        loader: config.meta.loader.clone(),
        loader_version: config.meta.loader_version.clone(),
        p2p_addr: Some(tunnel_binding.addr),
        lan_addrs: lan_addrs.clone(),
        username: config.username,
        token: config.token,
    };
    let sync_key = match encode_mod_sync_key(&key_payload) {
        Ok(k) => k,
        Err(e) => {
            cancel.cancel();
            emit_host_status(
                &config.source_key,
                &status,
                &events_tx,
                ModSyncHostStatus::Error(e.to_string()),
            );
            return Err(e);
        }
    };

    let manifest = server.current_manifest();
    let (active_transfers, send_bytes_per_sec, total_bytes_sent) = server.current_stats();
    let info = ModSyncHostInfo {
        sync_id: config.meta.sync_id,
        source_name: config.meta.source_name,
        game_version: config.meta.game_version,
        loader: config.meta.loader,
        loader_version: config.meta.loader_version,
        sync_key,
        ftp_port: server.bound_port,
        lan_addrs,
        node_id: tunnel_binding.node_id,
        relay_connected: tunnel_binding.relay_connected,
        mod_count: manifest.files.len(),
        total_bytes: manifest.total_bytes,
        active_transfers,
        send_bytes_per_sec,
        total_bytes_sent,
    };
    emit_host_status(
        &config.source_key,
        &status,
        &events_tx,
        ModSyncHostStatus::Running(Box::new(info)),
    );

    let source_key_task = config.source_key.clone();
    let status_task = Arc::clone(&status);
    let cancel_task = cancel.clone();
    let tx_task = events_tx.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_task.cancelled() => break,
                ev_opt = srv_rx.recv() => {
                    let Some(ev) = ev_opt else { break; };
                    let next_opt = {
                        let mut guard = status_task.write().unwrap_or_else(|e| e.into_inner());
                        if let ModSyncHostStatus::Running(ref mut cur) = *guard {
                            match ev {
                                FtpServerEvent::ManifestUpdated(m) => {
                                    cur.mod_count = m.files.len();
                                    cur.total_bytes = m.total_bytes;
                                }
                                FtpServerEvent::StatsUpdated {
                                    active_transfers,
                                    send_bytes_per_sec,
                                    total_bytes_sent,
                                } => {
                                    cur.active_transfers = active_transfers;
                                    cur.send_bytes_per_sec = send_bytes_per_sec;
                                    cur.total_bytes_sent = total_bytes_sent;
                                }
                            }
                            Some(guard.clone())
                        } else {
                            None
                        }
                    };
                    if let (Some(next), Some(ref tx)) = (next_opt, &tx_task) {
                        let _ = tx.send(ModSyncHostEvent::StatusChanged {
                            source_key: source_key_task.clone(),
                            status: next,
                        });
                    }
                }
            }
        }
        emit_host_status(
            &source_key_task,
            &status_task,
            &tx_task,
            ModSyncHostStatus::Stopped,
        );
    });

    Ok(ModSyncHostHandle {
        cancel,
        status,
        server,
    })
}

#[cfg(not(target_os = "android"))]
fn mod_sync_keyring_entry(secret_id: &str) -> ThkResult<Entry> {
    Entry::new(APP_ID, secret_id)
        .map_err(|e| ThkError::Server(format!("OS Keyring unavailable: {e}")))
}

#[cfg(not(target_os = "android"))]
pub fn save_mod_sync_secret(secret_id: &str, value: &str) -> ThkResult<()> {
    if value.is_empty() {
        return delete_mod_sync_secret(secret_id);
    }
    if let Ok(entry) = mod_sync_keyring_entry(secret_id) {
        if entry.set_password(value).is_ok() {
            let _ = thk_core::delete_sandboxed_secret(secret_id);
            return Ok(());
        }
        let _ = entry.delete_credential();
    }
    thk_core::store_sandboxed_secret(secret_id, value)
}

#[cfg(not(target_os = "android"))]
pub fn load_mod_sync_secret(secret_id: &str) -> ThkResult<Option<String>> {
    if let Ok(entry) = mod_sync_keyring_entry(secret_id) {
        match entry.get_password() {
            Ok(val) if !val.is_empty() => return Ok(Some(val)),
            Ok(_) | Err(keyring::Error::NoEntry) => {}
            Err(_) => {}
        }
    }
    thk_core::load_sandboxed_secret(secret_id)
}

#[cfg(not(target_os = "android"))]
pub fn delete_mod_sync_secret(secret_id: &str) -> ThkResult<()> {
    let _ = thk_core::delete_sandboxed_secret(secret_id);
    if let Ok(entry) = mod_sync_keyring_entry(secret_id) {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(_) => {}
        }
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub fn save_mod_sync_secret(secret_id: &str, value: &str) -> ThkResult<()> {
    if value.is_empty() {
        return delete_mod_sync_secret(secret_id);
    }
    thk_core::store_sandboxed_secret(secret_id, value)
}

#[cfg(target_os = "android")]
pub fn load_mod_sync_secret(secret_id: &str) -> ThkResult<Option<String>> {
    thk_core::load_sandboxed_secret(secret_id)
}

#[cfg(target_os = "android")]
pub fn delete_mod_sync_secret(secret_id: &str) -> ThkResult<()> {
    thk_core::delete_sandboxed_secret(secret_id)
}

#[cfg(test)]
mod tests;

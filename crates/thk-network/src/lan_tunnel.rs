use crate::direct_host::{
    detect_local_network_snapshot, start_direct_port_host, DirectHostConfig, DirectHostStatus,
    DirectPortHostHandle,
};
use crate::ping::strip_section_codes;
use crate::virtual_port::{
    start_virtual_port_client_with_port_hook, start_virtual_port_host_with_cancel,
    VirtualPortClientHandle, VirtualPortClientStatus, VirtualPortHostHandle, VirtualPortHostStatus,
};
use bore_cli::client::Client as BoreClient;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::{HashMap, HashSet};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, UdpSocket as StdUdpSocket,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use thk_core::{ThkError, ThkResult};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

pub const MC_LAN_MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
pub const MC_LAN_MULTICAST_PORT: u16 = 4445;
pub const DEFAULT_BORE_SERVER: &str = "bore.pub";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanWorldAnnouncement {
    pub motd: String,
    pub port: u16,
    pub sender_ip: Ipv4Addr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TunnelStatus {
    Idle,
    Connecting {
        local_port: u16,
    },
    Running {
        local_port: u16,
        remote_addr: String,
        remote_port: u16,
    },
    Stopped,
    Error(String),
}

impl TunnelStatus {
    pub fn public_endpoint(&self) -> Option<String> {
        match self {
            Self::Running {
                remote_addr,
                remote_port,
                ..
            } => {
                let trimmed = remote_addr.trim();
                let suffix = format!(":{remote_port}");
                let host = trimmed.strip_suffix(&suffix).unwrap_or(trimmed);
                Some(format!("{host}:{remote_port}"))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum LanTunnelEvent {
    ScannerStateChanged { active: bool },
    LocalWorldDetected(LanWorldAnnouncement),
    IgnoredForeignAnnouncement { sender_ip: Ipv4Addr, port: u16 },
    TunnelStatusChanged(TunnelStatus),
    DirectHostStatusChanged(DirectHostStatus),
    VirtualHostStatusChanged(VirtualPortHostStatus),
    VirtualClientStatusChanged(VirtualPortClientStatus),
}

pub fn parse_lan_announcement(raw: &str, sender_ip: Ipv4Addr) -> Option<LanWorldAnnouncement> {
    let ad_start = raw.find("[AD]")? + 4;
    let ad_end = raw[ad_start..].find("[/AD]")? + ad_start;
    let port_str = raw[ad_start..ad_end].trim();
    let port = port_str.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }

    let motd = if let Some(m_start_idx) = raw.find("[MOTD]") {
        let content_start = m_start_idx + 6;
        if let Some(rel_end) = raw[content_start..].find("[/MOTD]") {
            let cleaned = strip_section_codes(&raw[content_start..content_start + rel_end])
                .trim()
                .to_string();
            if cleaned.is_empty() {
                "LAN World".to_string()
            } else {
                cleaned
            }
        } else {
            "LAN World".to_string()
        }
    } else {
        "LAN World".to_string()
    };

    Some(LanWorldAnnouncement {
        motd,
        port,
        sender_ip,
    })
}

pub fn is_local_interface_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_loopback() {
        return true;
    }
    if ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() {
        return false;
    }
    StdUdpSocket::bind(SocketAddrV4::new(ip, 0)).is_ok()
}

async fn is_local_tcp_port_reachable(sender_ip: Ipv4Addr, port: u16) -> bool {
    let mut addrs = Vec::with_capacity(3);
    addrs.push(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)));
    if !sender_ip.is_loopback() && !sender_ip.is_unspecified() {
        addrs.push(SocketAddr::V4(SocketAddrV4::new(sender_ip, port)));
    }
    addrs.push(SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::LOCALHOST,
        port,
        0,
        0,
    )));
    for addr in addrs {
        if timeout(Duration::from_millis(450), TcpStream::connect(addr))
            .await
            .map(|r| r.is_ok())
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

#[derive(Clone)]
pub struct BoreTunnelHandle {
    cancel: CancellationToken,
    status: Arc<RwLock<TunnelStatus>>,
}

impl BoreTunnelHandle {
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    pub fn current_status(&self) -> TunnelStatus {
        self.status
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

pub fn normalize_bore_server_input(raw: Option<&str>) -> ThkResult<String> {
    let mut cleaned = raw.unwrap_or("").trim();
    for scheme in ["tcp://", "http://", "https://"] {
        if cleaned
            .get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        {
            cleaned = &cleaned[scheme.len()..];
            break;
        }
    }
    cleaned = cleaned.split(['/', '?']).next().unwrap_or("").trim();
    if cleaned.is_empty() {
        return Ok(DEFAULT_BORE_SERVER.to_string());
    }
    if cleaned.chars().any(char::is_whitespace) {
        return Err(ThkError::InvalidInput(
            "Địa chỉ máy chủ Relay không được chứa khoảng trắng.".into(),
        ));
    }

    if let Some(after_bracket) = cleaned.strip_prefix('[') {
        let Some((ip6, rest)) = after_bracket.split_once(']') else {
            return Err(ThkError::InvalidInput(
                "Địa chỉ IPv6 máy chủ Relay không hợp lệ.".into(),
            ));
        };
        if rest.is_empty() {
            return Ok(ip6.to_string());
        }
        if rest == ":7835" {
            return Ok(ip6.to_string());
        }
        return Err(ThkError::InvalidInput(
            "Máy chủ Bore Relay luôn dùng cổng điều khiển 7835 (chỉ nhập tên miền hoặc IP).".into(),
        ));
    }

    let colon_count = cleaned.bytes().filter(|&b| b == b':').count();
    if colon_count == 1 {
        let Some((host, port)) = cleaned.rsplit_once(':') else {
            return Ok(cleaned.to_string());
        };
        if host.trim().is_empty() {
            return Err(ThkError::InvalidInput(
                "Thiếu tên miền hoặc IP máy chủ Relay.".into(),
            ));
        }
        if port == "7835" {
            return Ok(host.trim().to_string());
        }
        return Err(ThkError::InvalidInput(
            "Máy chủ Bore Relay luôn dùng cổng điều khiển 7835 (chỉ nhập tên miền hoặc IP).".into(),
        ));
    }

    Ok(cleaned.to_string())
}

pub async fn start_bore_tunnel(
    local_port: u16,
    bore_server: Option<&str>,
    secret: Option<&str>,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<BoreTunnelHandle> {
    if local_port == 0 {
        return Err(ThkError::InvalidInput(
            "Tunnel local port must be > 0".into(),
        ));
    }

    let server_host = match normalize_bore_server_input(bore_server) {
        Ok(host) => host,
        Err(err) => {
            if let Some(ref tx) = events_tx {
                let _ = tx.send(LanTunnelEvent::TunnelStatusChanged(TunnelStatus::Error(
                    err.to_string(),
                )));
            }
            return Err(err);
        }
    };
    let secret_owned = secret
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let status = Arc::new(RwLock::new(TunnelStatus::Connecting { local_port }));
    if let Some(ref tx) = events_tx {
        let _ = tx.send(LanTunnelEvent::TunnelStatusChanged(
            TunnelStatus::Connecting { local_port },
        ));
    }

    let client = match timeout(
        Duration::from_secs(12),
        BoreClient::new(
            "127.0.0.1",
            local_port,
            &server_host,
            0,
            secret_owned.as_deref(),
        ),
    )
    .await
    {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            let msg = format!("Failed to initialize bore tunnel to {server_host}: {e}");
            if let Some(ref tx) = events_tx {
                let _ = tx.send(LanTunnelEvent::TunnelStatusChanged(TunnelStatus::Error(
                    msg.clone(),
                )));
            }
            return Err(ThkError::Process(msg));
        }
        Err(_) => {
            let msg = format!("Timed out connecting bore tunnel to {server_host}:7835");
            if let Some(ref tx) = events_tx {
                let _ = tx.send(LanTunnelEvent::TunnelStatusChanged(TunnelStatus::Error(
                    msg.clone(),
                )));
            }
            return Err(ThkError::Process(msg));
        }
    };

    let remote_port = client.remote_port();
    let remote_addr = server_host;
    let running_state = TunnelStatus::Running {
        local_port,
        remote_addr,
        remote_port,
    };

    {
        let mut guard = status.write().unwrap_or_else(|e| e.into_inner());
        *guard = running_state.clone();
    }
    if let Some(ref tx) = events_tx {
        let _ = tx.send(LanTunnelEvent::TunnelStatusChanged(running_state));
    }

    let cancel = CancellationToken::new();
    let cancel_task = cancel.clone();
    let status_task = Arc::clone(&status);

    tokio::spawn(async move {
        let final_state = tokio::select! {
            _ = cancel_task.cancelled() => TunnelStatus::Stopped,
            res = client.listen() => {
                match res {
                    Ok(()) => TunnelStatus::Stopped,
                    Err(err) => TunnelStatus::Error(format!("Bore tunnel disconnected: {err}")),
                }
            }
        };

        {
            let mut guard = status_task.write().unwrap_or_else(|e| e.into_inner());
            *guard = final_state.clone();
        }
        if let Some(tx) = events_tx {
            let _ = tx.send(LanTunnelEvent::TunnelStatusChanged(final_state));
        }
    });

    Ok(BoreTunnelHandle { cancel, status })
}

fn spawn_gen_event_forwarder<T: Send + 'static>(
    gen_ref: Arc<AtomicU64>,
    session_gen: u64,
    mut inner_rx: mpsc::UnboundedReceiver<T>,
    on_event: impl Fn(&T) + Send + 'static,
    map_ev: impl Fn(T) -> LanTunnelEvent + Send + 'static,
    out_tx: mpsc::UnboundedSender<LanTunnelEvent>,
) {
    tokio::spawn(async move {
        while let Some(item) = inner_rx.recv().await {
            if gen_ref.load(Ordering::SeqCst) != session_gen {
                break;
            }
            on_event(&item);
            let _ = out_tx.send(map_ev(item));
        }
    });
}

const LAN_WORLD_SEEN_TTL: Duration = Duration::from_secs(30);
const AUTO_HOST_RETRY_BACKOFF: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct PendingLanSession {
    pub generation: u64,
    pub cancel: CancellationToken,
}

#[derive(Clone)]
pub struct LanShareCoordinator {
    scan_cancel: Arc<RwLock<Option<CancellationToken>>>,
    scan_generation: Arc<AtomicU64>,
    active_tunnel: Arc<RwLock<Option<BoreTunnelHandle>>>,
    active_direct_host: Arc<RwLock<Option<DirectPortHostHandle>>>,
    active_virtual_host: Arc<RwLock<Option<VirtualPortHostHandle>>>,
    virtual_host_cancel: Arc<RwLock<Option<(u64, CancellationToken)>>>,
    active_virtual_client: Arc<RwLock<Option<VirtualPortClientHandle>>>,
    virtual_client_cancel: Arc<RwLock<Option<(u64, CancellationToken)>>>,
    auto_direct_host_template: Arc<RwLock<Option<DirectHostConfig>>>,
    auto_open_virtual_host: Arc<AtomicBool>,
    auto_open_bore_flag: Arc<AtomicBool>,
    bore_relay_config: Arc<RwLock<(Option<String>, Option<String>)>>,
    self_hosted_lan_port: Arc<RwLock<Option<u16>>>,
    self_virtual_client_ports: Arc<RwLock<HashMap<u64, u16>>>,
    last_detected: Arc<RwLock<Option<LanWorldAnnouncement>>>,
    last_announced_port: Arc<RwLock<Option<u16>>>,
    seen_lan_ports: Arc<RwLock<HashMap<u16, Instant>>>,
    suppressed_auto_ports: Arc<RwLock<HashSet<u16>>>,
    auto_host_failed_at: Arc<RwLock<HashMap<u16, Instant>>>,
    tunnel_generation: Arc<AtomicU64>,
    direct_host_generation: Arc<AtomicU64>,
    virtual_host_generation: Arc<AtomicU64>,
    virtual_client_generation: Arc<AtomicU64>,
    events_tx: mpsc::UnboundedSender<LanTunnelEvent>,
}

impl LanShareCoordinator {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<LanTunnelEvent>) {
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let coord = Self {
            scan_cancel: Arc::new(RwLock::new(None)),
            scan_generation: Arc::new(AtomicU64::new(0)),
            active_tunnel: Arc::new(RwLock::new(None)),
            active_direct_host: Arc::new(RwLock::new(None)),
            active_virtual_host: Arc::new(RwLock::new(None)),
            virtual_host_cancel: Arc::new(RwLock::new(None)),
            active_virtual_client: Arc::new(RwLock::new(None)),
            virtual_client_cancel: Arc::new(RwLock::new(None)),
            auto_direct_host_template: Arc::new(RwLock::new(None)),
            auto_open_virtual_host: Arc::new(AtomicBool::new(true)),
            auto_open_bore_flag: Arc::new(AtomicBool::new(false)),
            bore_relay_config: Arc::new(RwLock::new((None, None))),
            self_hosted_lan_port: Arc::new(RwLock::new(None)),
            self_virtual_client_ports: Arc::new(RwLock::new(HashMap::new())),
            last_detected: Arc::new(RwLock::new(None)),
            last_announced_port: Arc::new(RwLock::new(None)),
            seen_lan_ports: Arc::new(RwLock::new(HashMap::new())),
            suppressed_auto_ports: Arc::new(RwLock::new(HashSet::new())),
            auto_host_failed_at: Arc::new(RwLock::new(HashMap::new())),
            tunnel_generation: Arc::new(AtomicU64::new(0)),
            direct_host_generation: Arc::new(AtomicU64::new(0)),
            virtual_host_generation: Arc::new(AtomicU64::new(0)),
            virtual_client_generation: Arc::new(AtomicU64::new(0)),
            events_tx,
        };
        (coord, events_rx)
    }

    pub fn is_scanning(&self) -> bool {
        self.scan_cancel
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn last_detected_world(&self) -> Option<LanWorldAnnouncement> {
        self.last_detected
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn tunnel_status(&self) -> TunnelStatus {
        self.active_tunnel
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(BoreTunnelHandle::current_status)
            .unwrap_or(TunnelStatus::Idle)
    }

    pub fn direct_host_status(&self) -> DirectHostStatus {
        self.active_direct_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(DirectPortHostHandle::current_status)
            .unwrap_or(DirectHostStatus::Idle)
    }

    pub fn virtual_host_status(&self) -> VirtualPortHostStatus {
        self.active_virtual_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(VirtualPortHostHandle::current_status)
            .unwrap_or(VirtualPortHostStatus::Idle)
    }

    pub fn virtual_client_status(&self) -> VirtualPortClientStatus {
        self.active_virtual_client
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(VirtualPortClientHandle::current_status)
            .unwrap_or(VirtualPortClientStatus::Idle)
    }

    pub fn set_auto_direct_host_template(&self, template: Option<DirectHostConfig>) {
        *self
            .auto_direct_host_template
            .write()
            .unwrap_or_else(|e| e.into_inner()) = template;
    }

    pub fn set_auto_open_flags(&self, auto_virtual_host: bool, auto_bore: bool) {
        let prev = self
            .auto_open_virtual_host
            .swap(auto_virtual_host, Ordering::SeqCst);
        if auto_virtual_host && !prev {
            self.suppressed_auto_ports
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.auto_host_failed_at
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        }
        self.auto_open_bore_flag.store(auto_bore, Ordering::SeqCst);
    }

    pub fn set_bore_relay_config(&self, server: Option<String>, secret: Option<String>) {
        *self
            .bore_relay_config
            .write()
            .unwrap_or_else(|e| e.into_inner()) = (server, secret);
    }

    pub fn stop_direct_host(&self) {
        self.direct_host_generation.fetch_add(1, Ordering::SeqCst);
        *self
            .self_hosted_lan_port
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(handle) = self
            .active_direct_host
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            handle.stop();
            let _ = self.events_tx.send(LanTunnelEvent::DirectHostStatusChanged(
                DirectHostStatus::Stopped,
            ));
        }
    }

    pub async fn start_direct_host(
        &self,
        config: DirectHostConfig,
    ) -> ThkResult<DirectPortHostHandle> {
        let session_gen = self.direct_host_generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = self
            .active_direct_host
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            old.stop();
        }
        *self
            .self_hosted_lan_port
            .write()
            .unwrap_or_else(|e| e.into_inner()) =
            config.announce_on_lan.then_some(config.host_port);

        let (inner_tx, inner_rx) = mpsc::unbounded_channel::<DirectHostStatus>();
        let self_port_ref = Arc::clone(&self.self_hosted_lan_port);
        spawn_gen_event_forwarder(
            Arc::clone(&self.direct_host_generation),
            session_gen,
            inner_rx,
            move |st| {
                if matches!(st, DirectHostStatus::Stopped | DirectHostStatus::Error(_)) {
                    *self_port_ref.write().unwrap_or_else(|e| e.into_inner()) = None;
                }
            },
            LanTunnelEvent::DirectHostStatusChanged,
            self.events_tx.clone(),
        );

        let res = start_direct_port_host(config, Some(inner_tx)).await;
        match res {
            Ok(handle) => {
                let mut active = self
                    .active_direct_host
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if self.direct_host_generation.load(Ordering::SeqCst) == session_gen {
                    *active = Some(handle.clone());
                    Ok(handle)
                } else {
                    drop(active);
                    handle.stop();
                    Err(ThkError::Cancelled)
                }
            }
            Err(err) => {
                if self.direct_host_generation.load(Ordering::SeqCst) == session_gen {
                    *self
                        .self_hosted_lan_port
                        .write()
                        .unwrap_or_else(|e| e.into_inner()) = None;
                }
                Err(err)
            }
        }
    }

    fn is_virtual_host_busy(&self) -> bool {
        if self
            .virtual_host_cancel
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            return true;
        }
        matches!(
            self.virtual_host_status(),
            VirtualPortHostStatus::Starting { .. } | VirtualPortHostStatus::Running(_)
        )
    }

    fn is_own_virtual_client_port(&self, port: u16) -> bool {
        self.self_virtual_client_ports
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|&p| p == port)
    }

    pub fn stop_virtual_host(&self) {
        self.virtual_host_generation.fetch_add(1, Ordering::SeqCst);
        let stopped_port = match self.virtual_host_status() {
            VirtualPortHostStatus::Starting { local_port } => Some(local_port),
            VirtualPortHostStatus::Running(info) => Some(info.local_port),
            _ => *self
                .last_announced_port
                .read()
                .unwrap_or_else(|e| e.into_inner()),
        };
        if let Some(port) = stopped_port {
            self.suppressed_auto_ports
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(port);
        }
        let cancelled_pending = if let Some((_, tok)) = self
            .virtual_host_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            tok.cancel();
            true
        } else {
            false
        };
        let stopped_active = if let Some(handle) = self
            .active_virtual_host
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            handle.stop();
            true
        } else {
            false
        };
        if cancelled_pending || stopped_active {
            let _ = self
                .events_tx
                .send(LanTunnelEvent::VirtualHostStatusChanged(
                    VirtualPortHostStatus::Stopped,
                ));
        }
    }

    /// Synchronously allocates a generation and registers a cancellation token on the caller thread
    /// before spawning `start_virtual_host_with_session`, preventing start/cancel races.
    pub fn begin_virtual_host_session(&self) -> PendingLanSession {
        self.suppressed_auto_ports
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.begin_virtual_host_session_inner()
    }

    fn begin_virtual_host_session_inner(&self) -> PendingLanSession {
        let session_gen = self.virtual_host_generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((_, old_tok)) = self
            .virtual_host_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            old_tok.cancel();
        }
        if let Some(old) = self
            .active_virtual_host
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            old.stop();
        }
        let cancel = CancellationToken::new();
        *self
            .virtual_host_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some((session_gen, cancel.clone()));
        PendingLanSession {
            generation: session_gen,
            cancel,
        }
    }

    pub async fn start_virtual_host(
        &self,
        local_port: u16,
        motd: String,
    ) -> ThkResult<VirtualPortHostHandle> {
        let session = self.begin_virtual_host_session();
        self.start_virtual_host_with_session(session, local_port, motd)
            .await
    }

    pub async fn start_virtual_host_with_session(
        &self,
        session: PendingLanSession,
        local_port: u16,
        motd: String,
    ) -> ThkResult<VirtualPortHostHandle> {
        let session_gen = session.generation;
        if self.virtual_host_generation.load(Ordering::SeqCst) != session_gen
            || session.cancel.is_cancelled()
        {
            return Err(ThkError::Cancelled);
        }
        if self.is_own_virtual_client_port(local_port) {
            let msg = "Không thể chia sẻ chính cổng ảo đang kết nối tới phòng khác.".to_string();
            {
                let mut tok_guard = self
                    .virtual_host_cancel
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if tok_guard.as_ref().is_some_and(|(g, _)| *g == session_gen) {
                    *tok_guard = None;
                }
            }
            if self.virtual_host_generation.load(Ordering::SeqCst) == session_gen {
                let _ = self
                    .events_tx
                    .send(LanTunnelEvent::VirtualHostStatusChanged(
                        VirtualPortHostStatus::Error(msg.clone()),
                    ));
            }
            return Err(ThkError::InvalidInput(msg));
        }

        let (inner_tx, inner_rx) = mpsc::unbounded_channel::<LanTunnelEvent>();
        spawn_gen_event_forwarder(
            Arc::clone(&self.virtual_host_generation),
            session_gen,
            inner_rx,
            |_| {},
            |ev| ev,
            self.events_tx.clone(),
        );

        let handle = match start_virtual_port_host_with_cancel(
            local_port,
            motd,
            None,
            None,
            session.cancel,
            Some(inner_tx),
        )
        .await
        {
            Ok(h) => h,
            Err(err) => {
                {
                    let mut tok_guard = self
                        .virtual_host_cancel
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    if tok_guard.as_ref().is_some_and(|(g, _)| *g == session_gen) {
                        *tok_guard = None;
                    }
                }
                if self.virtual_host_generation.load(Ordering::SeqCst) == session_gen {
                    return Err(err);
                }
                return Err(ThkError::Cancelled);
            }
        };
        {
            let mut active = self
                .active_virtual_host
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if self.virtual_host_generation.load(Ordering::SeqCst) == session_gen {
                *self
                    .last_announced_port
                    .write()
                    .unwrap_or_else(|e| e.into_inner()) = Some(local_port);
                *active = Some(handle.clone());
                let mut tok_guard = self
                    .virtual_host_cancel
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if tok_guard.as_ref().is_some_and(|(g, _)| *g == session_gen) {
                    *tok_guard = None;
                }
                return Ok(handle);
            }
        }
        handle.stop();
        Err(ThkError::Cancelled)
    }

    pub fn stop_virtual_client(&self) {
        self.virtual_client_generation
            .fetch_add(1, Ordering::SeqCst);
        let cancelled_pending = if let Some((_, tok)) = self
            .virtual_client_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            tok.cancel();
            true
        } else {
            false
        };
        let stopped_active = if let Some(handle) = self
            .active_virtual_client
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            handle.stop();
            true
        } else {
            false
        };
        if cancelled_pending || stopped_active {
            let _ = self
                .events_tx
                .send(LanTunnelEvent::VirtualClientStatusChanged(
                    VirtualPortClientStatus::Stopped,
                ));
        }
    }

    /// Synchronously allocates a generation and registers a cancellation token on the caller thread
    /// before spawning `start_virtual_client_with_session`, preventing start/cancel races.
    pub fn begin_virtual_client_session(&self) -> PendingLanSession {
        let session_gen = self
            .virtual_client_generation
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        if let Some((_, old_tok)) = self
            .virtual_client_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            old_tok.cancel();
        }
        if let Some(old) = self
            .active_virtual_client
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            old.stop();
        }
        let cancel = CancellationToken::new();
        *self
            .virtual_client_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some((session_gen, cancel.clone()));
        PendingLanSession {
            generation: session_gen,
            cancel,
        }
    }

    pub async fn start_virtual_client(
        &self,
        room_code: &str,
        preferred_port: u16,
        announce_on_lan: bool,
    ) -> ThkResult<VirtualPortClientHandle> {
        let session = self.begin_virtual_client_session();
        self.start_virtual_client_with_session(session, room_code, preferred_port, announce_on_lan)
            .await
    }

    pub async fn start_virtual_client_with_session(
        &self,
        session: PendingLanSession,
        room_code: &str,
        preferred_port: u16,
        announce_on_lan: bool,
    ) -> ThkResult<VirtualPortClientHandle> {
        let session_gen = session.generation;
        if self.virtual_client_generation.load(Ordering::SeqCst) != session_gen
            || session.cancel.is_cancelled()
        {
            return Err(ThkError::Cancelled);
        }

        let (inner_tx, inner_rx) = mpsc::unbounded_channel::<LanTunnelEvent>();
        spawn_gen_event_forwarder(
            Arc::clone(&self.virtual_client_generation),
            session_gen,
            inner_rx,
            |_| {},
            |ev| ev,
            self.events_tx.clone(),
        );

        let ports_ref = Arc::clone(&self.self_virtual_client_ports);
        let on_port_lifecycle: Arc<dyn Fn(Option<u16>) + Send + Sync> = Arc::new(move |port_opt| {
            let mut guard = ports_ref.write().unwrap_or_else(|e| e.into_inner());
            match port_opt {
                Some(port) => {
                    guard.insert(session_gen, port);
                }
                None => {
                    guard.remove(&session_gen);
                }
            }
        });

        let handle = match start_virtual_port_client_with_port_hook(
            room_code,
            preferred_port,
            announce_on_lan,
            session.cancel,
            Some(inner_tx),
            on_port_lifecycle,
        )
        .await
        {
            Ok(h) => h,
            Err(err) => {
                {
                    let mut tok_guard = self
                        .virtual_client_cancel
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    if tok_guard.as_ref().is_some_and(|(g, _)| *g == session_gen) {
                        *tok_guard = None;
                    }
                }
                if self.virtual_client_generation.load(Ordering::SeqCst) == session_gen {
                    return Err(err);
                }
                return Err(ThkError::Cancelled);
            }
        };
        {
            let mut active = self
                .active_virtual_client
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if self.virtual_client_generation.load(Ordering::SeqCst) == session_gen {
                *active = Some(handle.clone());
                let mut tok_guard = self
                    .virtual_client_cancel
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if tok_guard.as_ref().is_some_and(|(g, _)| *g == session_gen) {
                    *tok_guard = None;
                }
                return Ok(handle);
            }
        }
        handle.stop();
        Err(ThkError::Cancelled)
    }

    pub fn stop_tunnel(&self) {
        self.tunnel_generation.fetch_add(1, Ordering::SeqCst);
        *self
            .last_announced_port
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(handle) = self
            .active_tunnel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            handle.stop();
            let _ = self
                .events_tx
                .send(LanTunnelEvent::TunnelStatusChanged(TunnelStatus::Stopped));
        }
    }

    pub fn stop_scan(&self) {
        self.scan_generation.fetch_add(1, Ordering::SeqCst);
        if let Some(tok) = self
            .scan_cancel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            tok.cancel();
            let _ = self
                .events_tx
                .send(LanTunnelEvent::ScannerStateChanged { active: false });
        }
    }

    pub fn shutdown_all(&self) {
        self.stop_scan();
        self.stop_tunnel();
        self.stop_direct_host();
        self.stop_virtual_host();
        self.stop_virtual_client();
    }

    pub async fn start_manual_tunnel(
        &self,
        local_port: u16,
        bore_server: Option<&str>,
        secret: Option<&str>,
    ) -> ThkResult<BoreTunnelHandle> {
        let session_gen = self.tunnel_generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = self
            .active_tunnel
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            old.stop();
        }

        let (inner_tx, inner_rx) = mpsc::unbounded_channel::<LanTunnelEvent>();
        let port_ref = Arc::clone(&self.last_announced_port);
        spawn_gen_event_forwarder(
            Arc::clone(&self.tunnel_generation),
            session_gen,
            inner_rx,
            move |ev| {
                if matches!(
                    ev,
                    LanTunnelEvent::TunnelStatusChanged(
                        TunnelStatus::Stopped | TunnelStatus::Error(_)
                    )
                ) {
                    *port_ref.write().unwrap_or_else(|e| e.into_inner()) = None;
                }
            },
            |ev| ev,
            self.events_tx.clone(),
        );

        let handle = match start_bore_tunnel(local_port, bore_server, secret, Some(inner_tx)).await
        {
            Ok(h) => h,
            Err(err) => {
                if self.tunnel_generation.load(Ordering::SeqCst) != session_gen {
                    return Err(ThkError::Cancelled);
                }
                return Err(err);
            }
        };
        {
            let mut active = self
                .active_tunnel
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if self.tunnel_generation.load(Ordering::SeqCst) == session_gen {
                *active = Some(handle.clone());
                return Ok(handle);
            }
        }
        handle.stop();
        Err(ThkError::Cancelled)
    }

    pub fn start_lan_scan(
        &self,
        runtime: &tokio::runtime::Handle,
        auto_open_tunnel: bool,
    ) -> ThkResult<()> {
        let (sock, scan_gen, cancel) = {
            let mut cancel_guard = self.scan_cancel.write().unwrap_or_else(|e| e.into_inner());
            if cancel_guard.is_some() {
                return Ok(());
            }
            self.auto_open_bore_flag
                .store(auto_open_tunnel, Ordering::SeqCst);

            let std_sock = bind_multicast_lan_socket()?;
            let sock = {
                let _guard = runtime.enter();
                UdpSocket::from_std(std_sock)?
            };
            let scan_gen = self.scan_generation.fetch_add(1, Ordering::SeqCst) + 1;
            let cancel = CancellationToken::new();
            *cancel_guard = Some(cancel.clone());
            (sock, scan_gen, cancel)
        };
        *self
            .last_announced_port
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        self.seen_lan_ports
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.suppressed_auto_ports
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.auto_host_failed_at
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();

        let _ = self
            .events_tx
            .send(LanTunnelEvent::ScannerStateChanged { active: true });

        let coord = self.clone();
        runtime.spawn(async move {
            let mut buf = [0u8; 2048];

            loop {
                let recv_res = tokio::select! {
                    _ = cancel.cancelled() => break,
                    r = sock.recv_from(&mut buf) => r,
                };

                let Ok((len, SocketAddr::V4(src_v4))) = recv_res else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let src_ip = *src_v4.ip();
                let text = String::from_utf8_lossy(&buf[..len]);
                let Some(ann) = parse_lan_announcement(&text, src_ip) else {
                    continue;
                };

                let is_local = src_ip.is_loopback()
                    || tokio::task::spawn_blocking(move || is_local_interface_ipv4(src_ip))
                        .await
                        .unwrap_or(false);
                if !is_local {
                    let _ = coord
                        .events_tx
                        .send(LanTunnelEvent::IgnoredForeignAnnouncement {
                            sender_ip: src_ip,
                            port: ann.port,
                        });
                    continue;
                }

                let is_self_hosted_broadcast = *coord
                    .self_hosted_lan_port
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    == Some(ann.port);
                if is_self_hosted_broadcast || coord.is_own_virtual_client_port(ann.port) {
                    continue;
                }

                let now = Instant::now();
                let already_seen = {
                    let mut seen = coord
                        .seen_lan_ports
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    seen.retain(|_, ts| now.saturating_duration_since(*ts) < LAN_WORLD_SEEN_TTL);
                    let was_present = seen.contains_key(&ann.port);
                    seen.insert(ann.port, now);
                    was_present
                };
                if already_seen {
                    continue;
                }

                if !is_local_tcp_port_reachable(src_ip, ann.port).await {
                    coord
                        .seen_lan_ports
                        .write()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&ann.port);
                    continue;
                }

                *coord
                    .last_detected
                    .write()
                    .unwrap_or_else(|e| e.into_inner()) = Some(ann.clone());
                let _ = coord
                    .events_tx
                    .send(LanTunnelEvent::LocalWorldDetected(ann.clone()));

                let auto_host_cfg = coord
                    .auto_direct_host_template
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(mut cfg) = auto_host_cfg {
                    let already_hosting_port = coord
                        .active_direct_host
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .map(DirectPortHostHandle::current_status)
                        .is_some_and(|st| match st {
                            DirectHostStatus::Starting { local_port, .. } => local_port == ann.port,
                            DirectHostStatus::Running(info) => info.local_port == ann.port,
                            _ => false,
                        });
                    if !already_hosting_port {
                        cfg.local_target_port = ann.port;
                        if cfg.motd.trim().is_empty() {
                            cfg.motd = ann.motd.clone();
                        }
                        let coord_dh = coord.clone();
                        tokio::spawn(async move {
                            if let Err(err) = coord_dh.start_direct_host(cfg).await {
                                if !matches!(err, ThkError::Cancelled) {
                                    let _ = coord_dh.events_tx.send(
                                        LanTunnelEvent::DirectHostStatusChanged(
                                            DirectHostStatus::Error(err.to_string()),
                                        ),
                                    );
                                }
                            }
                        });
                    }
                }

                if coord.auto_open_virtual_host.load(Ordering::SeqCst) {
                    let suppressed = coord
                        .suppressed_auto_ports
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .contains(&ann.port);
                    let in_backoff = coord
                        .auto_host_failed_at
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(&ann.port)
                        .is_some_and(|ts| ts.elapsed() < AUTO_HOST_RETRY_BACKOFF);
                    if !suppressed && !in_backoff && !coord.is_virtual_host_busy() {
                        let coord_vh = coord.clone();
                        let session = coord_vh.begin_virtual_host_session_inner();
                        let ann_port = ann.port;
                        let ann_motd = ann.motd.clone();
                        tokio::spawn(async move {
                            if let Err(err) = coord_vh
                                .start_virtual_host_with_session(session, ann_port, ann_motd)
                                .await
                            {
                                if !matches!(err, ThkError::Cancelled) {
                                    coord_vh
                                        .auto_host_failed_at
                                        .write()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .insert(ann_port, Instant::now());
                                }
                            }
                        });
                    }
                }

                if coord.auto_open_bore_flag.load(Ordering::SeqCst) {
                    let already_tunneling_port = coord
                        .active_tunnel
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .map(BoreTunnelHandle::current_status)
                        .is_some_and(|st| match st {
                            TunnelStatus::Connecting { local_port }
                            | TunnelStatus::Running { local_port, .. } => local_port == ann.port,
                            _ => false,
                        });
                    if !already_tunneling_port {
                        let (srv, sec) = coord
                            .bore_relay_config
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        let coord_bore = coord.clone();
                        let ann_port = ann.port;
                        tokio::spawn(async move {
                            let _ = coord_bore
                                .start_manual_tunnel(ann_port, srv.as_deref(), sec.as_deref())
                                .await;
                        });
                    }
                }
            }

            if coord.scan_generation.load(Ordering::SeqCst) == scan_gen {
                let _ = coord
                    .events_tx
                    .send(LanTunnelEvent::ScannerStateChanged { active: false });
            }
        });

        Ok(())
    }
}

pub(crate) fn bind_multicast_lan_socket() -> ThkResult<StdUdpSocket> {
    let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), MC_LAN_MULTICAST_PORT);
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .map_err(|e| ThkError::Process(format!("Cannot create UDP multicast socket: {e}")))?;
    let _ = sock.set_reuse_address(true);
    #[cfg(unix)]
    let _ = sock.set_reuse_port(true);
    sock.bind(&bind_addr.into()).map_err(|e| {
        ThkError::Process(format!(
            "Cannot bind UDP multicast port {MC_LAN_MULTICAST_PORT}: {e}"
        ))
    })?;
    sock.set_nonblocking(true)?;

    let mut joined_any = sock
        .join_multicast_v4(&MC_LAN_MULTICAST_GROUP, &Ipv4Addr::UNSPECIFIED)
        .is_ok();
    if sock
        .join_multicast_v4(&MC_LAN_MULTICAST_GROUP, &Ipv4Addr::LOCALHOST)
        .is_ok()
    {
        joined_any = true;
    }
    let snap = detect_local_network_snapshot();
    for iface in snap.interfaces {
        if sock
            .join_multicast_v4(&MC_LAN_MULTICAST_GROUP, &iface.ipv4)
            .is_ok()
        {
            joined_any = true;
        }
    }
    if !joined_any {
        return Err(ThkError::Process(
            "Mạng hiện tại không hỗ trợ quét LAN Multicast (ví dụ 4G/5G không bật Wi-Fi) — hãy nhập cổng thủ công hoặc kết nối Wi-Fi/Hotspot.".into(),
        ));
    }
    Ok(sock.into())
}

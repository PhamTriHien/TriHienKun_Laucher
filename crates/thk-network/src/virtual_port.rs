use crate::direct_host::{
    detect_local_network_snapshot, format_lan_announcement, is_tcp_addr_reachable,
    send_lan_multicast_frame_with_ttl, strip_lan_tags_iteratively,
};
use crate::lan_tunnel::{is_local_interface_ipv4, LanTunnelEvent};
use crate::ping::strip_section_codes;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use iroh::endpoint::{presets, Connection, ConnectionError, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, SecretKey, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use thk_core::{ThkError, ThkResult};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex, Notify};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

pub const VIRTUAL_PORT_ALPN: &[u8] = b"thk-mc-vport/1";
const ROOM_TICKET_PREFIX: &str = "thk1_";
const ROOM_TICKET_VERSION: u8 = 1;
const MAX_ENCODED_TICKET_CHARS: usize = 32 * 1024;
const MAX_DECOMPRESSED_TICKET_BYTES: u64 = 16 * 1024;
const STREAM_OPEN_MAGIC: u8 = 0x01;
const LAN_BROADCAST_INTERVAL: Duration = Duration::from_millis(1500);
const HALF_CLOSE_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VirtualRoomTicket {
    pub v: u8,
    pub addr: EndpointAddr,
    pub motd: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualPortHostInfo {
    pub local_port: u16,
    pub room_code: String,
    pub node_id: String,
    pub relay_connected: bool,
    pub active_streams: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VirtualPortHostStatus {
    Idle,
    Starting { local_port: u16 },
    Running(VirtualPortHostInfo),
    Stopped,
    Error(String),
}

#[derive(Clone)]
pub struct VirtualPortHostHandle {
    cancel: CancellationToken,
    status: Arc<RwLock<VirtualPortHostStatus>>,
    stopped: Arc<AtomicBool>,
    stopped_notify: Arc<Notify>,
}

impl VirtualPortHostHandle {
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    pub async fn stop_and_wait(&self, wait_timeout: Duration) {
        self.cancel.cancel();
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let mut notified = std::pin::pin!(self.stopped_notify.notified());
        notified.as_mut().enable();
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let _ = timeout(wait_timeout, notified).await;
    }

    pub fn current_status(&self) -> VirtualPortHostStatus {
        self.status
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualPortClientInfo {
    pub bound_port: u16,
    pub local_endpoint: String,
    pub motd: String,
    pub remote_node_id: String,
    pub announcing_lan: bool,
    pub active_streams: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VirtualPortClientStatus {
    Idle,
    Connecting { preferred_port: u16 },
    Running(VirtualPortClientInfo),
    Stopped,
    Error(String),
}

#[derive(Clone)]
pub struct VirtualPortClientHandle {
    cancel: CancellationToken,
    status: Arc<RwLock<VirtualPortClientStatus>>,
    stopped: Arc<AtomicBool>,
    stopped_notify: Arc<Notify>,
}

impl VirtualPortClientHandle {
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    pub async fn stop_and_wait(&self, wait_timeout: Duration) {
        self.cancel.cancel();
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let mut notified = std::pin::pin!(self.stopped_notify.notified());
        notified.as_mut().enable();
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let _ = timeout(wait_timeout, notified).await;
    }

    pub fn current_status(&self) -> VirtualPortClientStatus {
        self.status
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

fn is_ignorable_room_code_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}'
        )
}

fn sanitize_room_motd(raw: &str) -> String {
    let stripped = strip_section_codes(raw);
    let cleaned: String = strip_lan_tags_iteratively(&stripped)
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Minecraft World".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn encode_room_ticket(addr: &EndpointAddr, motd: &str) -> ThkResult<String> {
    let ticket = VirtualRoomTicket {
        v: ROOM_TICKET_VERSION,
        addr: addr.clone(),
        motd: sanitize_room_motd(motd),
    };
    let json = serde_json::to_vec(&ticket)
        .map_err(|e| ThkError::InvalidInput(format!("Failed to serialize room code: {e}")))?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&json)
        .map_err(|e| ThkError::InvalidInput(format!("Failed to compress room code: {e}")))?;
    let compressed = encoder
        .finish()
        .map_err(|e| ThkError::InvalidInput(format!("Failed to finalize room code: {e}")))?;
    Ok(format!(
        "{ROOM_TICKET_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(&compressed)
    ))
}

pub fn normalize_room_code_input(raw: &str) -> String {
    let mut trimmed = raw.trim_matches(is_ignorable_room_code_char);
    loop {
        if trimmed.len() >= 2
            && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
                || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
                || (trimmed.starts_with('`') && trimmed.ends_with('`')))
        {
            trimmed = trimmed[1..trimmed.len() - 1].trim_matches(is_ignorable_room_code_char);
        } else {
            break;
        }
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !is_ignorable_room_code_char(*c))
        .collect();
    if compact
        .get(..ROOM_TICKET_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(ROOM_TICKET_PREFIX))
    {
        format!(
            "{ROOM_TICKET_PREFIX}{}",
            &compact[ROOM_TICKET_PREFIX.len()..]
        )
    } else {
        compact
    }
}

pub fn decode_room_ticket(raw: &str) -> ThkResult<VirtualRoomTicket> {
    let normalized = normalize_room_code_input(raw);
    let trimmed = normalized.as_str();
    if trimmed.is_empty() {
        return Err(ThkError::InvalidInput(
            "Mã phòng không được để trống.".into(),
        ));
    }
    if trimmed.len() > MAX_ENCODED_TICKET_CHARS {
        return Err(ThkError::InvalidInput(
            "Mã phòng vượt quá kích thước cho phép.".into(),
        ));
    }

    if let Some(encoded) = trimmed.strip_prefix(ROOM_TICKET_PREFIX) {
        let compressed = URL_SAFE_NO_PAD
            .decode(encoded)
            .or_else(|_| URL_SAFE.decode(encoded))
            .map_err(|e| ThkError::InvalidInput(format!("Mã phòng không hợp lệ: {e}")))?;
        let mut decoder =
            ZlibDecoder::new(compressed.as_slice()).take(MAX_DECOMPRESSED_TICKET_BYTES + 1);
        let mut json_bytes = Vec::new();
        decoder
            .read_to_end(&mut json_bytes)
            .map_err(|e| ThkError::InvalidInput(format!("Không thể giải mã mã phòng: {e}")))?;
        if json_bytes.len() as u64 > MAX_DECOMPRESSED_TICKET_BYTES {
            return Err(ThkError::InvalidInput(
                "Mã phòng vượt quá kích thước cho phép.".into(),
            ));
        }
        let mut ticket: VirtualRoomTicket = serde_json::from_slice(&json_bytes)
            .map_err(|e| ThkError::InvalidInput(format!("Dữ liệu mã phòng bị hỏng: {e}")))?;
        if ticket.v != ROOM_TICKET_VERSION {
            return Err(ThkError::InvalidInput(format!(
                "Phiên bản mã phòng không được hỗ trợ: v{}",
                ticket.v
            )));
        }
        ticket.motd = sanitize_room_motd(&ticket.motd);
        return Ok(ticket);
    }

    if let Ok(node_id) = trimmed.parse::<EndpointId>() {
        return Ok(VirtualRoomTicket {
            v: ROOM_TICKET_VERSION,
            addr: EndpointAddr::from(node_id),
            motd: "Minecraft World".to_string(),
        });
    }

    Err(ThkError::InvalidInput(
        "Mã phòng không đúng định dạng (cần mã dạng thk1_... hoặc mã nút 64 ký tự).".into(),
    ))
}

fn emit_host_status(
    events_tx: &Option<mpsc::UnboundedSender<LanTunnelEvent>>,
    status: &Arc<RwLock<VirtualPortHostStatus>>,
    next: VirtualPortHostStatus,
) {
    {
        let mut guard = status.write().unwrap_or_else(|e| e.into_inner());
        *guard = next.clone();
    }
    if let Some(tx) = events_tx {
        let _ = tx.send(LanTunnelEvent::VirtualHostStatusChanged(next));
    }
}

fn emit_client_status(
    events_tx: &Option<mpsc::UnboundedSender<LanTunnelEvent>>,
    status: &Arc<RwLock<VirtualPortClientStatus>>,
    next: VirtualPortClientStatus,
) {
    {
        let mut guard = status.write().unwrap_or_else(|e| e.into_inner());
        *guard = next.clone();
    }
    if let Some(tx) = events_tx {
        let _ = tx.send(LanTunnelEvent::VirtualClientStatusChanged(next));
    }
}

fn update_host_active_streams(
    status: &Arc<RwLock<VirtualPortHostStatus>>,
    events_tx: &Option<mpsc::UnboundedSender<LanTunnelEvent>>,
    count: usize,
) {
    let mut updated = None;
    {
        let mut guard = status.write().unwrap_or_else(|e| e.into_inner());
        if let VirtualPortHostStatus::Running(ref mut info) = *guard {
            if info.active_streams != count {
                info.active_streams = count;
                updated = Some(guard.clone());
            }
        }
    }
    if let (Some(st), Some(tx)) = (updated, events_tx) {
        let _ = tx.send(LanTunnelEvent::VirtualHostStatusChanged(st));
    }
}

fn update_client_active_streams(
    status: &Arc<RwLock<VirtualPortClientStatus>>,
    events_tx: &Option<mpsc::UnboundedSender<LanTunnelEvent>>,
    count: usize,
) {
    let mut updated = None;
    {
        let mut guard = status.write().unwrap_or_else(|e| e.into_inner());
        if let VirtualPortClientStatus::Running(ref mut info) = *guard {
            if info.active_streams != count {
                info.active_streams = count;
                updated = Some(guard.clone());
            }
        }
    }
    if let (Some(st), Some(tx)) = (updated, events_tx) {
        let _ = tx.send(LanTunnelEvent::VirtualClientStatusChanged(st));
    }
}

trait StreamCountSink: Send + Sync + 'static {
    fn set_count(&self, count: usize);
}

struct HostStreamSink {
    status: Arc<RwLock<VirtualPortHostStatus>>,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
}

impl StreamCountSink for HostStreamSink {
    fn set_count(&self, count: usize) {
        update_host_active_streams(&self.status, &self.events_tx, count);
    }
}

struct ClientStreamSink {
    status: Arc<RwLock<VirtualPortClientStatus>>,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
}

impl StreamCountSink for ClientStreamSink {
    fn set_count(&self, count: usize) {
        update_client_active_streams(&self.status, &self.events_tx, count);
    }
}

struct ActiveStreamGuard<S: StreamCountSink> {
    counter: Arc<AtomicUsize>,
    sink: S,
}

impl<S: StreamCountSink> ActiveStreamGuard<S> {
    fn enter(counter: Arc<AtomicUsize>, sink: S) -> Self {
        let next = counter.fetch_add(1, Ordering::SeqCst) + 1;
        sink.set_count(next);
        Self { counter, sink }
    }
}

impl<S: StreamCountSink> Drop for ActiveStreamGuard<S> {
    fn drop(&mut self) {
        let next = self
            .counter
            .fetch_sub(1, Ordering::SeqCst)
            .saturating_sub(1);
        self.sink.set_count(next);
    }
}

async fn bridge_tcp_and_quic(
    tcp: TcpStream,
    mut quic_send: SendStream,
    mut quic_recv: RecvStream,
    cancel: CancellationToken,
) {
    let _ = tcp.set_nodelay(true);
    let (mut tcp_read, mut tcp_write) = tcp.into_split();
    let half_abort = cancel.child_token();
    let had_error = Arc::new(AtomicBool::new(false));
    let to_tcp_done = CancellationToken::new();
    let to_quic_done = CancellationToken::new();

    let abort_a = half_abort.clone();
    let err_a = Arc::clone(&had_error);
    let done_a = to_tcp_done.clone();
    let peer_done_a = to_quic_done.clone();
    let to_tcp = async move {
        let res = {
            let mut copy_fut = std::pin::pin!(tokio::io::copy(&mut quic_recv, &mut tcp_write));
            tokio::select! {
                _ = abort_a.cancelled() => Ok(0),
                r = &mut copy_fut => r,
                _ = async {
                    peer_done_a.cancelled().await;
                    tokio::time::sleep(HALF_CLOSE_DRAIN_TIMEOUT).await;
                } => {
                    abort_a.cancel();
                    Ok(0)
                }
            }
        };
        let _ = tcp_write.shutdown().await;
        if res.is_err() {
            err_a.store(true, Ordering::SeqCst);
            let _ = quic_recv.stop(1u32.into());
            abort_a.cancel();
        }
        done_a.cancel();
        res
    };

    let abort_b = half_abort.clone();
    let err_b = Arc::clone(&had_error);
    let done_b = to_quic_done;
    let peer_done_b = to_tcp_done;
    let to_quic = async move {
        let res = {
            let mut copy_fut = std::pin::pin!(tokio::io::copy(&mut tcp_read, &mut quic_send));
            tokio::select! {
                _ = abort_b.cancelled() => Ok(0),
                r = &mut copy_fut => r,
                _ = async {
                    peer_done_b.cancelled().await;
                    tokio::time::sleep(HALF_CLOSE_DRAIN_TIMEOUT).await;
                } => {
                    abort_b.cancel();
                    Ok(0)
                }
            }
        };
        if res.is_err() || err_b.load(Ordering::SeqCst) {
            err_b.store(true, Ordering::SeqCst);
            let _ = quic_send.reset(1u32.into());
            abort_b.cancel();
        } else {
            let _ = quic_send.finish();
        }
        done_b.cancel();
        res
    };

    let _ = tokio::join!(to_tcp, to_quic);
}

fn resolve_local_target_addrs(bind_ip: Option<IpAddr>, port: u16) -> Vec<SocketAddr> {
    let mut addrs = Vec::with_capacity(3);
    if let Some(ip) = bind_ip {
        if !ip.is_unspecified() {
            addrs.push(SocketAddr::new(ip, port));
        }
    }
    let v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    if !addrs.contains(&v4) {
        addrs.push(v4);
    }
    let v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, port, 0, 0));
    if !addrs.contains(&v6) {
        addrs.push(v6);
    }
    addrs
}

async fn find_reachable_local_target(
    bind_ip: Option<IpAddr>,
    port: u16,
    probe_timeout: Duration,
) -> Option<SocketAddr> {
    for addr in resolve_local_target_addrs(bind_ip, port) {
        if is_tcp_addr_reachable(addr, probe_timeout).await {
            return Some(addr);
        }
    }
    None
}

async fn find_reachable_local_target_with_retry(
    bind_ip: Option<IpAddr>,
    port: u16,
    probe_timeout: Duration,
    retry_budget: Duration,
    cancel: &CancellationToken,
) -> Result<Option<SocketAddr>, ThkError> {
    let deadline = Instant::now() + retry_budget;
    loop {
        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }
        let probed = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = find_reachable_local_target(bind_ip, port, probe_timeout) => res,
        };
        if probed.is_some() {
            return Ok(probed);
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            _ = tokio::time::sleep(Duration::from_millis(350)) => {}
        }
    }
}

async fn connect_local_target(primary: SocketAddr, candidates: &[SocketAddr]) -> Option<TcpStream> {
    if let Ok(Ok(stream)) = timeout(Duration::from_secs(3), TcpStream::connect(primary)).await {
        return Some(stream);
    }
    for &addr in candidates {
        if addr == primary {
            continue;
        }
        if let Ok(Ok(stream)) = timeout(Duration::from_secs(2), TcpStream::connect(addr)).await {
            return Some(stream);
        }
    }
    None
}

/// Generates a fresh 32-byte server virtual room secret key encoded as URL-safe Base64.
pub fn generate_virtual_room_secret_key() -> String {
    let secret = SecretKey::generate();
    base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        secret.to_bytes(),
    )
}

/// Parses a persisted URL-safe Base64 virtual room secret key into its 32 raw bytes.
pub fn parse_virtual_room_secret_key(secret_b64: &str) -> ThkResult<[u8; 32]> {
    let trimmed = secret_b64.trim();
    if trimmed.is_empty() {
        return Err(ThkError::InvalidInput(
            "Khóa bí mật phòng Online không được để trống.".into(),
        ));
    }
    let decoded =
        base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, trimmed)
            .map_err(|e| {
                ThkError::InvalidInput(format!("Khóa bí mật phòng Online không hợp lệ: {e}"))
            })?;
    decoded.try_into().map_err(|_| {
        ThkError::InvalidInput("Khóa bí mật phòng Online phải có đúng 32 byte.".into())
    })
}

/// Derives the deterministic permanent `thk1_...` room code for a persisted room secret key.
pub fn derive_permanent_room_code(secret_b64: &str) -> ThkResult<String> {
    let bytes = parse_virtual_room_secret_key(secret_b64)?;
    let secret = SecretKey::from_bytes(&bytes);
    let addr = EndpointAddr::from(secret.public());
    encode_room_ticket(&addr, "Minecraft Server")
}

async fn build_host_endpoint(
    offline_local_only: bool,
    secret_key: Option<SecretKey>,
) -> ThkResult<Endpoint> {
    let builder = if offline_local_only {
        Endpoint::builder(presets::Minimal)
    } else {
        Endpoint::builder(presets::N0)
    };
    let builder = if let Some(secret) = secret_key {
        builder.secret_key(secret)
    } else {
        builder
    };
    builder
        .alpns(vec![VIRTUAL_PORT_ALPN.to_vec()])
        .bind()
        .await
        .map_err(|e| ThkError::Process(format!("Không thể khởi tạo cổng ảo mạng: {e}")))
}

async fn build_client_endpoint(offline_local_only: bool) -> ThkResult<Endpoint> {
    let res = if offline_local_only {
        Endpoint::bind(presets::Minimal).await
    } else {
        Endpoint::bind(presets::N0).await
    };
    res.map_err(|e| ThkError::Process(format!("Không thể khởi tạo kết nối cổng ảo: {e}")))
}

/// Opens an ephemeral virtual port host for single-session LAN sharing.
pub async fn start_virtual_port_host(
    local_port: u16,
    motd: String,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortHostHandle> {
    start_virtual_port_host_inner(
        local_port,
        motd,
        None,
        None,
        false,
        CancellationToken::new(),
        events_tx,
    )
    .await
}

/// Opens a virtual port host optionally bound to a persisted URL-safe Base64 secret key.
pub async fn start_virtual_port_host_with_key(
    local_port: u16,
    motd: String,
    secret_key_b64: Option<&str>,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortHostHandle> {
    start_virtual_port_host_with_cancel(
        local_port,
        motd,
        secret_key_b64,
        None,
        CancellationToken::new(),
        events_tx,
    )
    .await
}

/// Opens a virtual port host with an external cancellation token and optional local bind IP.
pub async fn start_virtual_port_host_with_cancel(
    local_port: u16,
    motd: String,
    secret_key_b64: Option<&str>,
    bind_ip: Option<IpAddr>,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortHostHandle> {
    start_virtual_port_host_with_probe_budget(
        local_port,
        motd,
        secret_key_b64,
        bind_ip,
        Duration::ZERO,
        cancel,
        events_tx,
    )
    .await
}

/// Opens a virtual port host allowing up to `probe_retry_budget` for the local server port to finish binding.
pub async fn start_virtual_port_host_with_probe_budget(
    local_port: u16,
    motd: String,
    secret_key_b64: Option<&str>,
    bind_ip: Option<IpAddr>,
    probe_retry_budget: Duration,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortHostHandle> {
    let secret = match secret_key_b64 {
        Some(raw) => Some(SecretKey::from_bytes(&parse_virtual_room_secret_key(raw)?)),
        None => None,
    };
    start_virtual_port_host_inner_with_budget(
        local_port,
        motd,
        secret,
        bind_ip,
        false,
        probe_retry_budget,
        cancel,
        events_tx,
    )
    .await
}

pub(crate) async fn start_virtual_port_host_inner(
    local_port: u16,
    motd: String,
    secret_key: Option<SecretKey>,
    bind_ip: Option<IpAddr>,
    offline_local_only: bool,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortHostHandle> {
    start_virtual_port_host_inner_with_budget(
        local_port,
        motd,
        secret_key,
        bind_ip,
        offline_local_only,
        Duration::ZERO,
        cancel,
        events_tx,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn start_virtual_port_host_inner_with_budget(
    local_port: u16,
    motd: String,
    secret_key: Option<SecretKey>,
    bind_ip: Option<IpAddr>,
    offline_local_only: bool,
    probe_retry_budget: Duration,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortHostHandle> {
    let status = Arc::new(RwLock::new(VirtualPortHostStatus::Idle));
    if cancel.is_cancelled() {
        emit_host_status(&events_tx, &status, VirtualPortHostStatus::Stopped);
        return Err(ThkError::Cancelled);
    }
    if local_port == 0 {
        let msg = "Cổng nội bộ phải nằm trong khoảng 1..=65535.".to_string();
        emit_host_status(
            &events_tx,
            &status,
            VirtualPortHostStatus::Error(msg.clone()),
        );
        return Err(ThkError::InvalidInput(msg));
    }

    emit_host_status(
        &events_tx,
        &status,
        VirtualPortHostStatus::Starting { local_port },
    );

    let target_candidates = Arc::new(resolve_local_target_addrs(bind_ip, local_port));
    let primary_target = match find_reachable_local_target_with_retry(
        bind_ip,
        local_port,
        Duration::from_millis(650),
        probe_retry_budget,
        &cancel,
    )
    .await
    {
        Ok(Some(addr)) => addr,
        Ok(None) => {
            let msg = format!(
                "Chưa có thế giới hoặc máy chủ nào đang mở tại cổng {local_port} (hãy khởi động Server hoặc bật Open to LAN trước)."
            );
            emit_host_status(
                &events_tx,
                &status,
                VirtualPortHostStatus::Error(msg.clone()),
            );
            return Err(ThkError::Process(msg));
        }
        Err(ThkError::Cancelled) => {
            emit_host_status(&events_tx, &status, VirtualPortHostStatus::Stopped);
            return Err(ThkError::Cancelled);
        }
        Err(err) => {
            emit_host_status(
                &events_tx,
                &status,
                VirtualPortHostStatus::Error(err.to_string()),
            );
            return Err(err);
        }
    };

    if cancel.is_cancelled() {
        emit_host_status(&events_tx, &status, VirtualPortHostStatus::Stopped);
        return Err(ThkError::Cancelled);
    }

    let is_persistent = secret_key.is_some();
    let endpoint = tokio::select! {
        _ = cancel.cancelled() => {
            emit_host_status(&events_tx, &status, VirtualPortHostStatus::Stopped);
            return Err(ThkError::Cancelled);
        }
        res = build_host_endpoint(offline_local_only, secret_key) => match res {
            Ok(ep) => ep,
            Err(err) => {
                emit_host_status(
                    &events_tx,
                    &status,
                    VirtualPortHostStatus::Error(err.to_string()),
                );
                return Err(err);
            }
        }
    };

    let mut relay_watcher = (!offline_local_only).then(|| endpoint.home_relay_status());
    let online_ok = if offline_local_only {
        false
    } else {
        tokio::select! {
            _ = cancel.cancelled() => {
                endpoint.close().await;
                emit_host_status(&events_tx, &status, VirtualPortHostStatus::Stopped);
                return Err(ThkError::Cancelled);
            }
            res = timeout(Duration::from_secs(7), endpoint.online()) => res.is_ok(),
        }
    };
    let (relay_connected, initial_relay_url): (bool, Option<RelayUrl>) =
        if let Some(ref mut watcher) = relay_watcher {
            let relays = watcher.get();
            let active_url = relays
                .iter()
                .find(|r| r.is_connected())
                .map(|r| r.url().clone());
            (active_url.is_some() || online_ok, active_url)
        } else {
            (false, None)
        };

    let ticket_addr = if is_persistent && !offline_local_only {
        EndpointAddr::from(endpoint.id())
    } else {
        endpoint.addr()
    };
    let ticket_motd = if is_persistent && !offline_local_only {
        "Minecraft Server"
    } else {
        motd.as_str()
    };
    let room_code = match encode_room_ticket(&ticket_addr, ticket_motd) {
        Ok(code) => code,
        Err(err) => {
            endpoint.close().await;
            emit_host_status(
                &events_tx,
                &status,
                VirtualPortHostStatus::Error(err.to_string()),
            );
            return Err(err);
        }
    };

    let info = VirtualPortHostInfo {
        local_port,
        room_code,
        node_id: endpoint.id().to_string(),
        relay_connected,
        active_streams: 0,
    };
    emit_host_status(&events_tx, &status, VirtualPortHostStatus::Running(info));

    if let Some(mut watcher) = relay_watcher.take() {
        let cancel_relay = cancel.clone();
        let ep_relay = endpoint.clone();
        let st_relay = Arc::clone(&status);
        let tx_relay = events_tx.clone();
        let motd_relay = motd.clone();
        tokio::spawn(async move {
            let mut last_relay_url = initial_relay_url;
            let mut first_pass = true;
            loop {
                let relays = if first_pass {
                    first_pass = false;
                    watcher.get()
                } else {
                    tokio::select! {
                        _ = cancel_relay.cancelled() => break,
                        upd = watcher.updated() => match upd {
                            Ok(r) => r,
                            Err(_) => break,
                        }
                    }
                };
                let active_url = relays
                    .iter()
                    .find(|r| r.is_connected())
                    .map(|r| r.url().clone());
                let connected = active_url.is_some();
                let relay_url_changed = connected && active_url != last_relay_url;
                let mut updated_status = None;
                {
                    let mut guard = st_relay.write().unwrap_or_else(|e| e.into_inner());
                    if let VirtualPortHostStatus::Running(ref mut info) = *guard {
                        let prev_connected = info.relay_connected;
                        if prev_connected != connected || relay_url_changed {
                            info.relay_connected = connected;
                            if !is_persistent && connected {
                                if let Ok(refreshed) =
                                    encode_room_ticket(&ep_relay.addr(), &motd_relay)
                                {
                                    info.room_code = refreshed;
                                }
                            }
                            updated_status = Some(guard.clone());
                        }
                    }
                }
                last_relay_url = active_url;
                if let (Some(st), Some(tx)) = (updated_status, tx_relay.as_ref()) {
                    let _ = tx.send(LanTunnelEvent::VirtualHostStatusChanged(st));
                }
            }
        });
    }

    let active_streams = Arc::new(AtomicUsize::new(0));
    let cancel_task = cancel.clone();
    let status_task = Arc::clone(&status);
    let tx_task = events_tx.clone();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_notify = Arc::new(Notify::new());
    let stopped_task = Arc::clone(&stopped);
    let stopped_notify_task = Arc::clone(&stopped_notify);

    tokio::spawn(async move {
        let _cancel_guard = cancel_task.clone().drop_guard();
        let guest_conns_sem = Arc::new(tokio::sync::Semaphore::new(64));
        let guest_streams_sem = Arc::new(tokio::sync::Semaphore::new(64));
        loop {
            let incoming_opt = tokio::select! {
                _ = cancel_task.cancelled() => break,
                inc = endpoint.accept() => inc,
            };
            let Some(incoming) = incoming_opt else {
                break;
            };
            let Ok(conn_permit) = guest_conns_sem.clone().try_acquire_owned() else {
                drop(incoming);
                continue;
            };
            let conn_cancel = cancel_task.clone();
            let counter = Arc::clone(&active_streams);
            let st_ref = Arc::clone(&status_task);
            let tx_ref = tx_task.clone();
            let candidates_conn = Arc::clone(&target_candidates);
            let streams_sem_conn = Arc::clone(&guest_streams_sem);

            tokio::spawn(async move {
                let _conn_permit = conn_permit;
                let conn = tokio::select! {
                    _ = conn_cancel.cancelled() => return,
                    res = timeout(Duration::from_secs(12), incoming) => {
                        match res {
                            Ok(Ok(c)) => c,
                            _ => return,
                        }
                    }
                };

                loop {
                    let bi = tokio::select! {
                        _ = conn_cancel.cancelled() => break,
                        res = conn.accept_bi() => res,
                    };
                    let Ok((mut send, mut recv)) = bi else {
                        break;
                    };
                    let Ok(stream_permit) = streams_sem_conn.clone().try_acquire_owned() else {
                        let _ = send.reset(1u32.into());
                        let _ = recv.stop(1u32.into());
                        continue;
                    };

                    let stream_cancel = conn_cancel.clone();
                    let counter_s = Arc::clone(&counter);
                    let st_s = Arc::clone(&st_ref);
                    let tx_s = tx_ref.clone();
                    let candidates_s = Arc::clone(&candidates_conn);

                    tokio::spawn(async move {
                        let _stream_permit = stream_permit;
                        let mut magic = [0u8; 1];
                        let ok_magic = tokio::select! {
                            _ = stream_cancel.cancelled() => false,
                            res = timeout(Duration::from_secs(4), recv.read_exact(&mut magic)) => {
                                matches!(res, Ok(Ok(_)) if magic[0] == STREAM_OPEN_MAGIC)
                            }
                        };
                        if !ok_magic {
                            let _ = send.reset(1u32.into());
                            let _ = recv.stop(1u32.into());
                            return;
                        }

                        let tcp_opt = tokio::select! {
                            _ = stream_cancel.cancelled() => None,
                            res = connect_local_target(primary_target, &candidates_s) => res,
                        };
                        let Some(tcp_stream) = tcp_opt else {
                            let _ = send.reset(1u32.into());
                            let _ = recv.stop(1u32.into());
                            return;
                        };

                        let _guard = ActiveStreamGuard::enter(
                            counter_s,
                            HostStreamSink {
                                status: st_s,
                                events_tx: tx_s,
                            },
                        );
                        bridge_tcp_and_quic(tcp_stream, send, recv, stream_cancel).await;
                    });
                }
            });
        }

        cancel_task.cancel();
        endpoint.close().await;
        emit_host_status(&tx_task, &status_task, VirtualPortHostStatus::Stopped);
        stopped_task.store(true, Ordering::SeqCst);
        stopped_notify_task.notify_waiters();
    });

    Ok(VirtualPortHostHandle {
        cancel,
        status,
        stopped,
        stopped_notify,
    })
}

async fn bind_local_virtual_listener(
    preferred_port: u16,
    bind_all_interfaces: bool,
) -> ThkResult<TcpListener> {
    let bind_ip = if bind_all_interfaces {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    if preferred_port > 0 {
        if let Ok(listener) = TcpListener::bind((bind_ip, preferred_port)).await {
            return Ok(listener);
        }
    }
    TcpListener::bind((bind_ip, 0))
        .await
        .map_err(|e| ThkError::Process(format!("Không thể mở cổng ảo trên máy này: {e}")))
}

async fn try_open_stream_on_conn(
    conn: &Connection,
    cancel: &CancellationToken,
) -> Result<(SendStream, RecvStream), String> {
    let (mut send, recv) = tokio::select! {
        _ = cancel.cancelled() => return Err("Đã hủy kết nối phòng ảo.".to_string()),
        res = timeout(Duration::from_secs(5), conn.open_bi()) => res
            .map_err(|_| "Quá thời gian mở luồng tới phòng ảo.".to_string())?
            .map_err(|e| format!("Không thể mở luồng dữ liệu tới phòng ảo: {e}"))?,
    };
    tokio::select! {
        _ = cancel.cancelled() => {
            let _ = send.reset(1u32.into());
            return Err("Đã hủy kết nối phòng ảo.".to_string());
        }
        res = timeout(Duration::from_secs(5), send.write_all(&[STREAM_OPEN_MAGIC])) => res
            .map_err(|_| "Quá thời gian gửi tín hiệu mở luồng.".to_string())?
            .map_err(|e| format!("Không thể gửi tín hiệu mở luồng: {e}"))?,
    }
    Ok((send, recv))
}

async fn connect_virtual_room_with_retry(
    endpoint: &Endpoint,
    target: &EndpointAddr,
    is_id_only_ticket: bool,
    budget: Duration,
    cancel: &CancellationToken,
) -> Result<Connection, ThkError> {
    let started = Instant::now();
    let mut attempt = 0u8;
    loop {
        let Some(remaining) = budget.checked_sub(started.elapsed()) else {
            return Err(ThkError::Process(
                "Quá thời gian kết nối tới phòng (chủ phòng có thể đã đóng hoặc mạng chặn hoàn toàn)."
                    .to_string(),
            ));
        };
        let connect_res = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = timeout(remaining, endpoint.connect(target.clone(), VIRTUAL_PORT_ALPN)) => res,
        };
        match connect_res {
            Ok(Ok(conn)) => return Ok(conn),
            Ok(Err(e)) => {
                let elapsed = started.elapsed();
                if is_id_only_ticket
                    && attempt == 0
                    && elapsed.saturating_add(Duration::from_millis(2500)) < budget
                {
                    attempt += 1;
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(ThkError::Cancelled),
                        _ = tokio::time::sleep(Duration::from_millis(1200)) => {}
                    }
                    continue;
                }
                return Err(ThkError::Process(format!(
                    "Không thể kết nối tới phòng của bạn bè: {e}"
                )));
            }
            Err(_) => {
                return Err(ThkError::Process(
                    "Quá thời gian kết nối tới phòng (chủ phòng có thể đã đóng hoặc mạng chặn hoàn toàn)."
                        .to_string(),
                ));
            }
        }
    }
}

#[derive(Clone)]
struct ClientConnHub {
    endpoint: Endpoint,
    target: EndpointAddr,
    is_id_only_ticket: bool,
    cached_conn: Arc<Mutex<Option<Connection>>>,
    dial_lock: Arc<Mutex<()>>,
    conn_notify: Arc<Notify>,
    host_closed: Arc<AtomicBool>,
}

impl ClientConnHub {
    async fn ensure_connected_or_dial(
        &self,
        failed_stable_id: Option<usize>,
        cancel: &CancellationToken,
    ) -> Result<Connection, String> {
        if cancel.is_cancelled() {
            return Err("Đã hủy kết nối phòng ảo.".to_string());
        }
        if self.host_closed.load(Ordering::SeqCst) {
            return Err("Chủ phòng đã đóng phòng.".to_string());
        }

        let _dial_guard = tokio::select! {
            _ = cancel.cancelled() => return Err("Đã hủy kết nối phòng ảo.".to_string()),
            g = self.dial_lock.lock() => g,
        };

        if cancel.is_cancelled() {
            return Err("Đã hủy kết nối phòng ảo.".to_string());
        }
        if self.host_closed.load(Ordering::SeqCst) {
            return Err("Chủ phòng đã đóng phòng.".to_string());
        }

        let current = { self.cached_conn.lock().await.clone() };
        if let Some(conn) = current {
            if matches!(
                conn.close_reason(),
                Some(ConnectionError::ApplicationClosed(_))
            ) {
                self.host_closed.store(true, Ordering::SeqCst);
                return Err("Chủ phòng đã đóng phòng.".to_string());
            }
            if conn.close_reason().is_none() && Some(conn.stable_id()) != failed_stable_id {
                return Ok(conn);
            }
        }

        let new_conn = match connect_virtual_room_with_retry(
            &self.endpoint,
            &self.target,
            self.is_id_only_ticket,
            Duration::from_secs(10),
            cancel,
        )
        .await
        {
            Ok(c) => c,
            Err(first_err) if !self.is_id_only_ticket => {
                let id_only = iroh::EndpointAddr::from(self.target.id);
                connect_virtual_room_with_retry(
                    &self.endpoint,
                    &id_only,
                    true,
                    Duration::from_secs(10),
                    cancel,
                )
                .await
                .map_err(|_| first_err.to_string())?
            }
            Err(err) => return Err(err.to_string()),
        };

        let prev = {
            let mut guard = self.cached_conn.lock().await;
            guard.replace(new_conn.clone())
        };
        if let Some(old_conn) = prev {
            if old_conn.stable_id() != new_conn.stable_id() {
                old_conn.close(0u32.into(), b"replaced by reconnect");
            }
        }
        self.conn_notify.notify_waiters();
        Ok(new_conn)
    }
}

async fn open_bridged_client_stream(
    hub: &ClientConnHub,
    cancel: &CancellationToken,
) -> Result<(SendStream, RecvStream), String> {
    if cancel.is_cancelled() {
        return Err("Đã hủy kết nối phòng ảo.".to_string());
    }
    if hub.host_closed.load(Ordering::SeqCst) {
        return Err("Chủ phòng đã đóng phòng.".to_string());
    }

    let mut failed_stable_id = None;
    let existing = { hub.cached_conn.lock().await.clone() };
    if let Some(conn) = existing {
        if matches!(
            conn.close_reason(),
            Some(ConnectionError::ApplicationClosed(_))
        ) {
            hub.host_closed.store(true, Ordering::SeqCst);
            return Err("Chủ phòng đã đóng phòng.".to_string());
        }
        if conn.close_reason().is_none() {
            if let Ok(pair) = try_open_stream_on_conn(&conn, cancel).await {
                return Ok(pair);
            }
            failed_stable_id = Some(conn.stable_id());
        } else {
            failed_stable_id = Some(conn.stable_id());
        }
    }

    let new_conn = hub
        .ensure_connected_or_dial(failed_stable_id, cancel)
        .await?;
    try_open_stream_on_conn(&new_conn, cancel).await
}

async fn is_peer_local_machine(
    peer_ip: IpAddr,
    cached_local_v4: &RwLock<HashSet<Ipv4Addr>>,
) -> bool {
    if peer_ip.is_loopback() {
        return true;
    }
    match peer_ip {
        IpAddr::V4(v4) => {
            if cached_local_v4
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&v4)
            {
                return true;
            }
            tokio::task::spawn_blocking(move || is_local_interface_ipv4(v4))
                .await
                .unwrap_or(false)
        }
        IpAddr::V6(_) => false,
    }
}

type PortLifecycleHook = Arc<dyn Fn(Option<u16>) + Send + Sync>;

struct BoundPortDropGuard {
    hook: Option<PortLifecycleHook>,
}

impl Drop for BoundPortDropGuard {
    fn drop(&mut self) {
        if let Some(ref hook) = self.hook {
            hook(None);
        }
    }
}

pub async fn start_virtual_port_client(
    room_code: &str,
    preferred_port: u16,
    announce_on_lan: bool,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortClientHandle> {
    start_virtual_port_client_with_cancel(
        room_code,
        preferred_port,
        announce_on_lan,
        CancellationToken::new(),
        events_tx,
    )
    .await
}

pub async fn start_virtual_port_client_with_cancel(
    room_code: &str,
    preferred_port: u16,
    announce_on_lan: bool,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortClientHandle> {
    start_virtual_port_client_inner_with_hook(
        room_code,
        preferred_port,
        announce_on_lan,
        false,
        cancel,
        events_tx,
        None,
    )
    .await
}

pub(crate) async fn start_virtual_port_client_with_port_hook(
    room_code: &str,
    preferred_port: u16,
    announce_on_lan: bool,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
    on_port_lifecycle: PortLifecycleHook,
) -> ThkResult<VirtualPortClientHandle> {
    start_virtual_port_client_inner_with_hook(
        room_code,
        preferred_port,
        announce_on_lan,
        false,
        cancel,
        events_tx,
        Some(on_port_lifecycle),
    )
    .await
}

#[cfg(test)]
pub(crate) async fn start_virtual_port_client_inner(
    room_code: &str,
    preferred_port: u16,
    announce_on_lan: bool,
    offline_local_only: bool,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
) -> ThkResult<VirtualPortClientHandle> {
    start_virtual_port_client_inner_with_hook(
        room_code,
        preferred_port,
        announce_on_lan,
        offline_local_only,
        cancel,
        events_tx,
        None,
    )
    .await
}

async fn start_virtual_port_client_inner_with_hook(
    room_code: &str,
    preferred_port: u16,
    announce_on_lan: bool,
    offline_local_only: bool,
    cancel: CancellationToken,
    events_tx: Option<mpsc::UnboundedSender<LanTunnelEvent>>,
    on_port_lifecycle: Option<PortLifecycleHook>,
) -> ThkResult<VirtualPortClientHandle> {
    let status = Arc::new(RwLock::new(VirtualPortClientStatus::Idle));
    if cancel.is_cancelled() {
        emit_client_status(&events_tx, &status, VirtualPortClientStatus::Stopped);
        return Err(ThkError::Cancelled);
    }
    let ticket = match decode_room_ticket(room_code) {
        Ok(t) => t,
        Err(err) => {
            emit_client_status(
                &events_tx,
                &status,
                VirtualPortClientStatus::Error(err.to_string()),
            );
            return Err(err);
        }
    };

    emit_client_status(
        &events_tx,
        &status,
        VirtualPortClientStatus::Connecting { preferred_port },
    );

    let endpoint = tokio::select! {
        _ = cancel.cancelled() => {
            emit_client_status(&events_tx, &status, VirtualPortClientStatus::Stopped);
            return Err(ThkError::Cancelled);
        }
        res = build_client_endpoint(offline_local_only) => match res {
            Ok(ep) => ep,
            Err(err) => {
                emit_client_status(
                    &events_tx,
                    &status,
                    VirtualPortClientStatus::Error(err.to_string()),
                );
                return Err(err);
            }
        }
    };

    let is_id_only_ticket = !offline_local_only
        && ticket.addr.relay_urls().next().is_none()
        && ticket.addr.ip_addrs().next().is_none();
    let initial_conn = match connect_virtual_room_with_retry(
        &endpoint,
        &ticket.addr,
        is_id_only_ticket,
        Duration::from_secs(12),
        &cancel,
    )
    .await
    {
        Ok(conn) => conn,
        Err(ThkError::Cancelled) => {
            endpoint.close().await;
            emit_client_status(&events_tx, &status, VirtualPortClientStatus::Stopped);
            return Err(ThkError::Cancelled);
        }
        Err(err) => {
            endpoint.close().await;
            emit_client_status(
                &events_tx,
                &status,
                VirtualPortClientStatus::Error(err.to_string()),
            );
            return Err(err);
        }
    };

    if cancel.is_cancelled() {
        initial_conn.close(0u32.into(), b"virtual port cancelled");
        endpoint.close().await;
        emit_client_status(&events_tx, &status, VirtualPortClientStatus::Stopped);
        return Err(ThkError::Cancelled);
    }

    let listener = match bind_local_virtual_listener(preferred_port, announce_on_lan).await {
        Ok(l) => l,
        Err(err) => {
            initial_conn.close(0u32.into(), b"listener bind failed");
            endpoint.close().await;
            emit_client_status(
                &events_tx,
                &status,
                VirtualPortClientStatus::Error(err.to_string()),
            );
            return Err(err);
        }
    };
    let bound_port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(e) => {
            let err = ThkError::Process(format!("Không đọc được cổng ảo cục bộ: {e}"));
            initial_conn.close(0u32.into(), b"local_addr failed");
            endpoint.close().await;
            emit_client_status(
                &events_tx,
                &status,
                VirtualPortClientStatus::Error(err.to_string()),
            );
            return Err(err);
        }
    };
    let local_endpoint = format!("127.0.0.1:{bound_port}");

    // Register bound_port synchronously BEFORE spawning multicast or emitting Running so
    // LanShareCoordinator cannot mistake our own LAN broadcast for an external world.
    if let Some(ref hook) = on_port_lifecycle {
        hook(Some(bound_port));
    }
    let port_guard = BoundPortDropGuard {
        hook: on_port_lifecycle,
    };

    let conn_hub = ClientConnHub {
        endpoint: endpoint.clone(),
        target: ticket.addr.clone(),
        is_id_only_ticket,
        cached_conn: Arc::new(Mutex::new(Some(initial_conn))),
        dial_lock: Arc::new(Mutex::new(())),
        conn_notify: Arc::new(Notify::new()),
        host_closed: Arc::new(AtomicBool::new(false)),
    };
    let terminal_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let info = VirtualPortClientInfo {
        bound_port,
        local_endpoint,
        motd: ticket.motd.clone(),
        remote_node_id: ticket.addr.id.to_string(),
        announcing_lan: announce_on_lan,
        active_streams: 0,
    };
    emit_client_status(&events_tx, &status, VirtualPortClientStatus::Running(info));

    let local_ips: Arc<RwLock<HashSet<Ipv4Addr>>> = Arc::new(RwLock::new({
        let mut set = HashSet::new();
        set.insert(Ipv4Addr::LOCALHOST);
        set
    }));

    let bcast_handle: Option<tokio::task::JoinHandle<()>> = if announce_on_lan {
        let cancel_bcast = cancel.clone();
        let payload = Arc::new(format_lan_announcement(&ticket.motd, bound_port).into_bytes());
        let local_ips_bcast = Arc::clone(&local_ips);
        let st_bcast = Arc::clone(&status);
        let tx_bcast = events_tx.clone();
        Some(tokio::spawn(async move {
            let mut tick = 0u64;
            let mut cached_ifaces: Vec<Ipv4Addr> = Vec::new();
            loop {
                if cancel_bcast.is_cancelled() {
                    break;
                }
                let need_refresh = tick == 0 || tick.is_multiple_of(6);
                let p = Arc::clone(&payload);
                let prev_ifaces = cached_ifaces.clone();
                let (sent, refreshed) = tokio::task::spawn_blocking(move || {
                    let (ifaces, discovered_local_ips) = if need_refresh {
                        let snap = detect_local_network_snapshot();
                        let mut ips = HashSet::new();
                        ips.insert(Ipv4Addr::LOCALHOST);
                        let mut bcast = Vec::new();
                        for iface in snap.interfaces {
                            ips.insert(iface.ipv4);
                            bcast.push(iface.ipv4);
                        }
                        if !bcast.contains(&Ipv4Addr::UNSPECIFIED) {
                            bcast.push(Ipv4Addr::UNSPECIFIED);
                        }
                        (bcast, Some(ips))
                    } else {
                        (prev_ifaces, None)
                    };
                    let mut sent_count = send_lan_multicast_frame_with_ttl(&p, &ifaces, 0);
                    if sent_count == 0 && ifaces.as_slice() != [Ipv4Addr::UNSPECIFIED] {
                        sent_count = send_lan_multicast_frame_with_ttl(&p, &[], 0);
                    }
                    (sent_count, (ifaces, discovered_local_ips))
                })
                .await
                .unwrap_or_else(|_| (0, (Vec::new(), None)));

                cached_ifaces = refreshed.0;
                if let Some(new_ips) = refreshed.1 {
                    *local_ips_bcast.write().unwrap_or_else(|e| e.into_inner()) = new_ips;
                }

                let delivered = sent > 0;
                let mut status_update = None;
                {
                    let mut guard = st_bcast.write().unwrap_or_else(|e| e.into_inner());
                    if let VirtualPortClientStatus::Running(ref mut info) = *guard {
                        if info.announcing_lan != delivered {
                            info.announcing_lan = delivered;
                            status_update = Some(guard.clone());
                        }
                    }
                }
                if let (Some(st), Some(tx)) = (status_update, tx_bcast.as_ref()) {
                    let _ = tx.send(LanTunnelEvent::VirtualClientStatusChanged(st));
                }

                tick = tick.saturating_add(1);
                tokio::select! {
                    _ = cancel_bcast.cancelled() => break,
                    _ = tokio::time::sleep(LAN_BROADCAST_INTERVAL) => {}
                }
            }
        }))
    } else {
        None
    };

    {
        let cancel_mon = cancel.clone();
        let hub_mon = conn_hub.clone();
        let err_mon = Arc::clone(&terminal_error);
        let st_mon = Arc::clone(&status);
        let tx_mon = events_tx.clone();
        tokio::spawn(async move {
            loop {
                let mut notified = std::pin::pin!(hub_mon.conn_notify.notified());
                notified.as_mut().enable();
                let active_conn = { hub_mon.cached_conn.lock().await.clone() };
                let Some(conn) = active_conn else {
                    tokio::select! {
                        _ = cancel_mon.cancelled() => break,
                        _ = &mut notified => continue,
                    }
                };
                let closed_id = conn.stable_id();
                let reason = tokio::select! {
                    _ = cancel_mon.cancelled() => break,
                    _ = &mut notified => continue,
                    r = conn.closed() => r,
                };
                if cancel_mon.is_cancelled() {
                    break;
                }
                let newer_open =
                    {
                        hub_mon.cached_conn.lock().await.as_ref().is_some_and(|c| {
                            c.stable_id() != closed_id && c.close_reason().is_none()
                        })
                    };
                if newer_open {
                    continue;
                }
                if matches!(reason, ConnectionError::ApplicationClosed(_)) {
                    hub_mon.host_closed.store(true, Ordering::SeqCst);
                    if cancel_mon.is_cancelled() {
                        break;
                    }
                    let msg = "Chủ phòng đã đóng phòng.".to_string();
                    *err_mon.lock().await = Some(msg.clone());
                    emit_client_status(&tx_mon, &st_mon, VirtualPortClientStatus::Error(msg));
                    cancel_mon.cancel();
                    break;
                }

                let mut reconnected = false;
                for backoff_ms in [0u64, 1_000, 2_000, 4_000, 8_000, 15_000, 20_000] {
                    if backoff_ms > 0 {
                        tokio::select! {
                            _ = cancel_mon.cancelled() => break,
                            _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                        }
                    }
                    if cancel_mon.is_cancelled() || hub_mon.host_closed.load(Ordering::SeqCst) {
                        break;
                    }
                    if hub_mon
                        .ensure_connected_or_dial(Some(closed_id), &cancel_mon)
                        .await
                        .is_ok()
                    {
                        reconnected = true;
                        break;
                    }
                }
                if reconnected {
                    continue;
                }
                if !cancel_mon.is_cancelled() {
                    let msg = if hub_mon.host_closed.load(Ordering::SeqCst) {
                        "Chủ phòng đã đóng phòng.".to_string()
                    } else {
                        "Mất kết nối tới chủ phòng (hãy nhấn Kết nối lại).".to_string()
                    };
                    *err_mon.lock().await = Some(msg.clone());
                    emit_client_status(&tx_mon, &st_mon, VirtualPortClientStatus::Error(msg));
                    cancel_mon.cancel();
                }
                break;
            }
        });
    }

    let active_streams = Arc::new(AtomicUsize::new(0));
    let cancel_task = cancel.clone();
    let status_task = Arc::clone(&status);
    let tx_task = events_tx.clone();
    let err_task = Arc::clone(&terminal_error);
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_notify = Arc::new(Notify::new());
    let stopped_task = Arc::clone(&stopped);
    let stopped_notify_task = Arc::clone(&stopped_notify);

    tokio::spawn(async move {
        let _port_guard = port_guard;
        loop {
            let accepted = tokio::select! {
                _ = cancel_task.cancelled() => break,
                res = listener.accept() => res,
            };
            let (tcp_stream, peer_addr) = match accepted {
                Ok(pair) => pair,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            if announce_on_lan && !is_peer_local_machine(peer_addr.ip(), &local_ips).await {
                tracing::warn!(
                    "Rejected non-local TCP connection from {} to virtual room proxy",
                    peer_addr
                );
                drop(tcp_stream);
                continue;
            }
            let hub_s = conn_hub.clone();
            let stream_cancel = cancel_task.clone();
            let counter_s = Arc::clone(&active_streams);
            let st_s = Arc::clone(&status_task);
            let tx_s = tx_task.clone();

            tokio::spawn(async move {
                let (send, recv) = match open_bridged_client_stream(&hub_s, &stream_cancel).await {
                    Ok(pair) => pair,
                    Err(err) => {
                        tracing::warn!("Virtual port client stream open failed: {err}");
                        return;
                    }
                };
                let _guard = ActiveStreamGuard::enter(
                    counter_s,
                    ClientStreamSink {
                        status: st_s,
                        events_tx: tx_s,
                    },
                );
                bridge_tcp_and_quic(tcp_stream, send, recv, stream_cancel).await;
            });
        }

        // Release TCP listener immediately before draining QUIC so reconnecting to the same port never collides.
        drop(listener);
        if let Some(handle) = bcast_handle {
            let _ = timeout(Duration::from_secs(2), handle).await;
        }
        if let Some(conn) = conn_hub.cached_conn.lock().await.take() {
            conn.close(0u32.into(), b"virtual port closed");
        }
        endpoint.close().await;
        if err_task.lock().await.is_none() {
            emit_client_status(&tx_task, &status_task, VirtualPortClientStatus::Stopped);
        }
        stopped_task.store(true, Ordering::SeqCst);
        stopped_notify_task.notify_waiters();
    });

    Ok(VirtualPortClientHandle {
        cancel,
        status,
        stopped,
        stopped_notify,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn ticket_codec_roundtrip_node_id_fallback_and_invalid_inputs() {
        let secret = iroh::SecretKey::generate();
        let id = secret.public();
        let addr = EndpointAddr::from(id).with_ip_addr(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::LOCALHOST,
            41234,
        )));

        let encoded = encode_room_ticket(&addr, "§aMy §lCool [MOTD]Server").unwrap();
        assert!(encoded.starts_with(ROOM_TICKET_PREFIX));
        let decoded = decode_room_ticket(&format!("  \"{encoded}\" \n")).unwrap();
        assert_eq!(decoded.v, ROOM_TICKET_VERSION);
        assert_eq!(decoded.addr.id, id);
        assert_eq!(decoded.motd, "My Cool Server");
        assert_eq!(decoded.addr.ip_addrs().count(), 1);

        let wrapped = format!("  `THK1_{}\r\n  {}`  ", &encoded[5..12], &encoded[12..]);
        assert_eq!(normalize_room_code_input(&wrapped), encoded);
        let decoded_wrapped = decode_room_ticket(&wrapped).unwrap();
        assert_eq!(decoded_wrapped.addr.id, id);

        let raw_id_ticket = decode_room_ticket(&id.to_string()).unwrap();
        assert_eq!(raw_id_ticket.addr.id, id);
        assert_eq!(raw_id_ticket.motd, "Minecraft World");

        assert!(decode_room_ticket("").is_err());
        assert!(decode_room_ticket("not-a-valid-code").is_err());
        assert!(decode_room_ticket("thk1_!!!invalid_base64!!!").is_err());

        let mut oversized_enc = ZlibEncoder::new(Vec::new(), Compression::default());
        oversized_enc.write_all(&vec![b'a'; 32 * 1024]).unwrap();
        let oversized = format!(
            "{ROOM_TICKET_PREFIX}{}",
            URL_SAFE_NO_PAD.encode(oversized_enc.finish().unwrap())
        );
        assert!(decode_room_ticket(&oversized).is_err());
    }

    #[test]
    fn offline_virtual_port_bridges_concurrent_bidirectional_streams_and_tracks_counts() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            assert!(start_virtual_port_host_inner(
                65431,
                "NoListener".into(),
                None,
                None,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .is_err());

            let mock_server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let target_port = mock_server.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = mock_server.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 256];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            if sock.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            });

            let (tx, _rx) = mpsc::unbounded_channel();
            let host = start_virtual_port_host_inner(
                target_port,
                "§bThế giới Test".into(),
                None,
                None,
                true,
                CancellationToken::new(),
                Some(tx.clone()),
            )
            .await
            .unwrap();
            let room_code = match host.current_status() {
                VirtualPortHostStatus::Running(info) => {
                    assert_eq!(info.local_port, target_port);
                    assert!(!info.relay_connected);
                    info.room_code
                }
                other => panic!("unexpected host status: {other:?}"),
            };

            let client = start_virtual_port_client_inner(
                &room_code,
                0,
                false,
                true,
                CancellationToken::new(),
                Some(tx),
            )
            .await
            .unwrap();
            let client_ep = match client.current_status() {
                VirtualPortClientStatus::Running(info) => {
                    assert_eq!(info.motd, "Thế giới Test");
                    assert!(!info.announcing_lan);
                    info.local_endpoint
                }
                other => panic!("unexpected client status: {other:?}"),
            };

            let mut conns = Vec::new();
            for i in 0..3 {
                let mut stream = TcpStream::connect(&client_ep).await.unwrap();
                let payload = format!("mc-handshake-packet-{i}");
                stream.write_all(payload.as_bytes()).await.unwrap();
                let mut reply = vec![0u8; payload.len()];
                timeout(Duration::from_secs(5), stream.read_exact(&mut reply))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(reply, payload.as_bytes());
                conns.push(stream);
            }

            tokio::time::sleep(Duration::from_millis(80)).await;
            if let VirtualPortHostStatus::Running(info) = host.current_status() {
                assert_eq!(info.active_streams, 3);
            } else {
                panic!("host not running while streams active");
            }
            if let VirtualPortClientStatus::Running(info) = client.current_status() {
                assert_eq!(info.active_streams, 3);
            } else {
                panic!("client not running while streams active");
            }

            drop(conns);
            let mut returned_to_zero = false;
            for _ in 0..40 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let h_zero = matches!(
                    host.current_status(),
                    VirtualPortHostStatus::Running(info) if info.active_streams == 0
                );
                let c_zero = matches!(
                    client.current_status(),
                    VirtualPortClientStatus::Running(info) if info.active_streams == 0
                );
                if h_zero && c_zero {
                    returned_to_zero = true;
                    break;
                }
            }
            assert!(returned_to_zero, "active_streams did not drop back to 0");

            client.stop();
            host.stop();
            tokio::time::sleep(Duration::from_millis(120)).await;
            assert!(matches!(
                client.current_status(),
                VirtualPortClientStatus::Stopped
            ));
            assert!(matches!(
                host.current_status(),
                VirtualPortHostStatus::Stopped
            ));
        });
    }

    #[test]
    fn persistent_room_key_produces_deterministic_code_and_reuses_same_node_id() {
        let key_a = generate_virtual_room_secret_key();
        let key_b = generate_virtual_room_secret_key();
        assert_ne!(key_a, key_b);
        assert!(parse_virtual_room_secret_key("").is_err());
        assert!(parse_virtual_room_secret_key("not-valid-base64!!!").is_err());

        let code_a1 = derive_permanent_room_code(&key_a).expect("derive permanent code 1");
        let code_a2 = derive_permanent_room_code(&key_a).expect("derive permanent code 2");
        assert_eq!(code_a1, code_a2);
        assert!(code_a1.starts_with("thk1_"));
        let ticket_expected = decode_room_ticket(&code_a1).expect("decode permanent ticket");
        assert_eq!(ticket_expected.motd, "Minecraft Server");

        let raw_bytes = parse_virtual_room_secret_key(&key_a).expect("parse secret bytes");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build runtime");
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind local test server listener");
            let target_port = listener.local_addr().expect("listener addr").port();

            let h1 = start_virtual_port_host_inner(
                target_port,
                "Dynamic MOTD A".into(),
                Some(SecretKey::from_bytes(&raw_bytes)),
                None,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .expect("start persistent host 1");
            let info1 = match h1.current_status() {
                VirtualPortHostStatus::Running(info) => info,
                other => panic!("expected Running status 1, got {other:?}"),
            };
            h1.stop();
            tokio::time::sleep(Duration::from_millis(80)).await;

            let h2 = start_virtual_port_host_inner(
                target_port,
                "Dynamic MOTD B".into(),
                Some(SecretKey::from_bytes(&raw_bytes)),
                None,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .expect("start persistent host 2");
            let info2 = match h2.current_status() {
                VirtualPortHostStatus::Running(info) => info,
                other => panic!("expected Running status 2, got {other:?}"),
            };
            assert_eq!(info1.node_id, info2.node_id);
            assert_eq!(info1.node_id, ticket_expected.addr.id.to_string());
            let decoded_live = decode_room_ticket(&info1.room_code).expect("decode live ticket");
            assert_eq!(decoded_live.addr.id, ticket_expected.addr.id);
            h2.stop();
            drop(listener);
        });
    }

    #[test]
    fn guest_lan_announcement_targets_reachable_local_socket_and_bridges_traffic() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let mock_server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let target_port = mock_server.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = mock_server.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 256];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            if sock.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            });

            let host = start_virtual_port_host_inner(
                target_port,
                "LanAutoJoinWorld".into(),
                None,
                None,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
            let room_code = match host.current_status() {
                VirtualPortHostStatus::Running(info) => info.room_code,
                other => panic!("unexpected host status: {other:?}"),
            };

            let std_mcast = crate::lan_tunnel::bind_multicast_lan_socket().unwrap();
            let mcast_sock = tokio::net::UdpSocket::from_std(std_mcast).unwrap();

            let client = start_virtual_port_client_inner(
                &room_code,
                0,
                true,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
            let bound_port = match client.current_status() {
                VirtualPortClientStatus::Running(info) => {
                    assert!(info.announcing_lan);
                    info.bound_port
                }
                other => panic!("unexpected client status: {other:?}"),
            };

            let mut buf = [0u8; 2048];
            let (src_ip, ad_port) = timeout(Duration::from_secs(5), async {
                loop {
                    let (len, src) = mcast_sock.recv_from(&mut buf).await.unwrap();
                    if let SocketAddr::V4(src_v4) = src {
                        let text = String::from_utf8_lossy(&buf[..len]);
                        if let Some(ann) =
                            crate::lan_tunnel::parse_lan_announcement(&text, *src_v4.ip())
                        {
                            if ann.port == bound_port && ann.motd == "LanAutoJoinWorld" {
                                return (*src_v4.ip(), ann.port);
                            }
                        }
                    }
                }
            })
            .await
            .expect("must receive guest LAN multicast announcement");

            for connect_addr in [
                SocketAddr::V4(SocketAddrV4::new(src_ip, ad_port)),
                SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, ad_port)),
            ] {
                let mut stream = timeout(Duration::from_secs(3), TcpStream::connect(connect_addr))
                    .await
                    .expect("connect timeout")
                    .expect("discovered LAN address and 127.0.0.1 must both accept TCP");
                let payload = b"mc-lan-click-ping";
                stream.write_all(payload).await.unwrap();
                let mut reply = vec![0u8; payload.len()];
                timeout(Duration::from_secs(3), stream.read_exact(&mut reply))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(reply, payload);
            }

            client.stop();
            host.stop();
            tokio::time::sleep(Duration::from_millis(120)).await;
        });
    }

    #[test]
    fn guest_detects_host_close_and_transitions_out_of_running() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let mock_server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let target_port = mock_server.local_addr().unwrap().port();
            let host = start_virtual_port_host_inner(
                target_port,
                "HostCloseDetect".into(),
                None,
                None,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
            let room_code = match host.current_status() {
                VirtualPortHostStatus::Running(info) => info.room_code,
                other => panic!("unexpected host status: {other:?}"),
            };

            let client = start_virtual_port_client_inner(
                &room_code,
                0,
                false,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
            assert!(matches!(
                client.current_status(),
                VirtualPortClientStatus::Running(_)
            ));

            host.stop();
            let mut transitioned_to_error = false;
            for _ in 0..80 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                if matches!(client.current_status(), VirtualPortClientStatus::Error(_)) {
                    transitioned_to_error = true;
                    break;
                }
            }
            assert!(
                transitioned_to_error,
                "guest should detect host closure and leave Running state, got {:?}",
                client.current_status()
            );
            drop(mock_server);
        });
    }

    #[test]
    fn in_flight_cancel_aborts_startup_and_does_not_leak_preferred_port() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let probe = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let preferred_port = probe.local_addr().unwrap().port();
            drop(probe);

            let secret = SecretKey::generate();
            let ticket = encode_room_ticket(&EndpointAddr::from(secret.public()), "CancelTest")
                .expect("encode ticket");
            let cancel = CancellationToken::new();
            cancel.cancel();

            let err =
                start_virtual_port_client_inner(&ticket, preferred_port, false, true, cancel, None)
                    .await
                    .err()
                    .expect("pre-cancelled client must return Err");
            assert!(matches!(err, ThkError::Cancelled));

            let rebound = TcpListener::bind((Ipv4Addr::LOCALHOST, preferred_port)).await;
            assert!(
                rebound.is_ok(),
                "preferred port must remain free after cancelled startup"
            );
        });
    }

    #[test]
    fn nested_lan_tags_and_unicode_whitespace_are_sanitized_completely() {
        let secret = SecretKey::generate();
        let id = secret.public();
        let addr = EndpointAddr::from(id);
        let injected_motd = "[A[A[AD]D]D]25565[/A[/A[/AD]D]D] World";
        let ticket = encode_room_ticket(&addr, injected_motd).expect("encode ticket");
        let decoded = decode_room_ticket(&ticket).expect("decode ticket");
        assert!(
            !decoded.motd.contains("[AD]") && !decoded.motd.contains("[/AD]"),
            "decoded motd must not retain nested AD tags: {}",
            decoded.motd
        );
        let frame = format_lan_announcement(&decoded.motd, 49152);
        let parsed = crate::lan_tunnel::parse_lan_announcement(&frame, Ipv4Addr::LOCALHOST)
            .expect("valid formatted LAN frame");
        assert_eq!(
            parsed.port, 49152,
            "nested tag injection must never hijack announced port"
        );

        let unicode_noisy = format!(
            "\u{FEFF}\u{00A0}THK1_{}\u{200B}{}\u{2060}\n",
            &ticket[5..12],
            &ticket[12..]
        );
        assert_eq!(normalize_room_code_input(&unicode_noisy), ticket);
        assert_eq!(decode_room_ticket(&unicode_noisy).unwrap().addr.id, id);
    }

    #[test]
    fn guest_stop_releases_preferred_port_immediately_and_stop_and_wait_completes() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mock_server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let target_port = mock_server.local_addr().unwrap().port();
            let host = start_virtual_port_host_inner(
                target_port,
                "FastStopHost".into(),
                None,
                None,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
            let room_code = match host.current_status() {
                VirtualPortHostStatus::Running(info) => info.room_code,
                other => panic!("unexpected host status: {other:?}"),
            };

            let probe = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let preferred_port = probe.local_addr().unwrap().port();
            drop(probe);

            let client = start_virtual_port_client_inner(
                &room_code,
                preferred_port,
                false,
                true,
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
            let bound = match client.current_status() {
                VirtualPortClientStatus::Running(info) => info.bound_port,
                other => panic!("unexpected client status: {other:?}"),
            };
            assert_eq!(bound, preferred_port);

            let t0 = Instant::now();
            client.stop_and_wait(Duration::from_secs(3)).await;
            assert!(
                t0.elapsed() < Duration::from_secs(3),
                "stop_and_wait should complete promptly"
            );
            let rebound = TcpListener::bind((Ipv4Addr::LOCALHOST, preferred_port)).await;
            assert!(
                rebound.is_ok(),
                "preferred_port must be released immediately on stop"
            );
            drop(rebound);
            host.stop_and_wait(Duration::from_secs(3)).await;
            drop(mock_server);
        });
    }
}

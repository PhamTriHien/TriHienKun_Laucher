#[cfg(not(windows))]
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_DISCORD_APP_ID: &str = "1502586952040452249";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordPresenceState {
    Disabled,
    Menu,
    Browsing {
        section: String,
    },
    Launching {
        version: String,
    },
    Playing {
        version: String,
        profile_name: String,
        username: String,
    },
    HostingServer {
        name: String,
        engine: String,
    },
}

enum RpcCommand {
    Update {
        client_id: Option<String>,
        state: DiscordPresenceState,
    },
    Shutdown,
}

#[derive(Clone)]
pub struct DiscordRpcService {
    tx: Arc<Mutex<Option<mpsc::Sender<RpcCommand>>>>,
}

impl DiscordRpcService {
    pub fn start() -> Self {
        Self {
            tx: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_presence(&self, custom_client_id: Option<String>, state: DiscordPresenceState) {
        let mut guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(state, DiscordPresenceState::Disabled) {
            if let Some(ref tx) = *guard {
                let _ = tx.send(RpcCommand::Update {
                    client_id: custom_client_id,
                    state,
                });
            }
            return;
        }
        let tx = guard.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<RpcCommand>();
            thread::Builder::new()
                .name("thk-discord-rpc".into())
                .spawn(move || rpc_worker_loop(rx))
                .ok();
            tx
        });
        let _ = tx.send(RpcCommand::Update {
            client_id: custom_client_id,
            state,
        });
    }

    pub fn shutdown(&self) {
        let mut guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.take() {
            let _ = tx.send(RpcCommand::Shutdown);
        }
    }
}

fn format_presence_texts(state: &DiscordPresenceState) -> Option<(String, String)> {
    let (details_text, state_text) = match state {
        DiscordPresenceState::Disabled => return None,
        DiscordPresenceState::Menu => (
            "TriHienKun Laucher".to_string(),
            "Đang ở màn hình chính".to_string(),
        ),
        DiscordPresenceState::Browsing { section } => (
            "TriHienKun Laucher".to_string(),
            format!("Đang xem: {section}"),
        ),
        DiscordPresenceState::Launching { version } => (
            format!("Đang khởi chạy Minecraft {version}"),
            "Chuẩn bị tài nguyên game...".to_string(),
        ),
        DiscordPresenceState::Playing {
            version,
            profile_name,
            username,
        } => (
            format!("Đang chơi Minecraft {version}"),
            format!("{profile_name} · {username}"),
        ),
        DiscordPresenceState::HostingServer { name, engine } => (
            format!("Đang mở Server: {name}"),
            format!("Engine: {engine}"),
        ),
    };
    Some((
        truncate_discord_field(&details_text, 128),
        truncate_discord_field(&state_text, 128),
    ))
}

#[cfg(windows)]
mod win_ipc {
    use super::{format_presence_texts, DiscordPresenceState};
    use serde_json::{json, Value};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
    use tokio::time::timeout;

    const IPC_IO_TIMEOUT: Duration = Duration::from_secs(3);
    const MAX_IPC_FRAME_BYTES: usize = 1024 * 1024;

    pub struct WinDiscordClient {
        pipe: NamedPipeClient,
        nonce: u64,
    }

    async fn send_frame(
        pipe: &mut NamedPipeClient,
        opcode: u32,
        payload: &Value,
    ) -> Result<(), String> {
        let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        let mut frame = Vec::with_capacity(8 + body.len());
        frame.extend_from_slice(&opcode.to_le_bytes());
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        timeout(IPC_IO_TIMEOUT, async {
            pipe.write_all(&frame).await?;
            pipe.flush().await
        })
        .await
        .map_err(|_| "Discord IPC write timeout".to_string())?
        .map_err(|e| e.to_string())
    }

    async fn recv_frame(pipe: &mut NamedPipeClient) -> Result<(u32, Value), String> {
        timeout(IPC_IO_TIMEOUT, async {
            let mut header = [0u8; 8];
            pipe.read_exact(&mut header)
                .await
                .map_err(|e| e.to_string())?;
            let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            if len > MAX_IPC_FRAME_BYTES {
                return Err("Discord IPC frame too large".to_string());
            }
            let mut body = vec![0u8; len];
            if len > 0 {
                pipe.read_exact(&mut body)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let val: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            Ok((opcode, val))
        })
        .await
        .map_err(|_| "Discord IPC read timeout".to_string())?
    }

    impl WinDiscordClient {
        pub async fn connect(app_id: &str) -> Result<Self, String> {
            let mut last_err = "Discord IPC pipe not found".to_string();
            for slot in 0..=9 {
                let path = format!(r"\\.\pipe\discord-ipc-{slot}");
                let Ok(mut pipe) = ClientOptions::new().open(&path) else {
                    continue;
                };
                let handshake = json!({ "v": 1, "client_id": app_id });
                if let Err(err) = send_frame(&mut pipe, 0, &handshake).await {
                    last_err = err;
                    continue;
                }
                match recv_frame(&mut pipe).await {
                    Ok((op, val))
                        if op != 2 && val.get("evt").and_then(Value::as_str) != Some("ERROR") =>
                    {
                        return Ok(Self { pipe, nonce: 1 });
                    }
                    Ok((_, val)) => {
                        last_err = format!("Discord handshake rejected: {val}");
                    }
                    Err(err) => {
                        last_err = err;
                    }
                }
            }
            Err(last_err)
        }

        pub async fn set_activity(
            &mut self,
            state: &DiscordPresenceState,
            started_epoch: i64,
        ) -> Result<(), String> {
            let Some((details, state_text)) = format_presence_texts(state) else {
                return Ok(());
            };
            self.nonce = self.nonce.wrapping_add(1);
            let payload = json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": std::process::id(),
                    "activity": {
                        "details": details,
                        "state": state_text,
                        "timestamps": { "start": started_epoch }
                    }
                },
                "nonce": self.nonce.to_string()
            });
            send_frame(&mut self.pipe, 1, &payload).await?;
            let (op, val) = recv_frame(&mut self.pipe).await?;
            if op == 2 || val.get("evt").and_then(Value::as_str) == Some("ERROR") {
                return Err(format!("Discord SET_ACTIVITY rejected: {val}"));
            }
            Ok(())
        }

        pub async fn clear_activity(&mut self) -> Result<(), String> {
            self.nonce = self.nonce.wrapping_add(1);
            let payload = json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": std::process::id(),
                    "activity": Value::Null
                },
                "nonce": self.nonce.to_string()
            });
            send_frame(&mut self.pipe, 1, &payload).await?;
            let (op, _) = recv_frame(&mut self.pipe).await?;
            if op == 2 {
                return Err("Discord closed IPC pipe".to_string());
            }
            Ok(())
        }

        pub async fn ping(&mut self) -> Result<(), String> {
            let payload = json!({ "ping": self.nonce });
            send_frame(&mut self.pipe, 3, &payload).await?;
            let (op, _) = recv_frame(&mut self.pipe).await?;
            if op == 2 {
                return Err("Discord closed IPC pipe".to_string());
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
fn rpc_worker_loop(rx: mpsc::Receiver<RpcCommand>) {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    else {
        return;
    };

    let mut active_client: Option<(String, win_ipc::WinDiscordClient)> = None;
    let mut current_state = DiscordPresenceState::Disabled;
    let mut desired_app_id = DEFAULT_DISCORD_APP_ID.to_string();
    let mut intentional_disconnect = true;
    let mut started_epoch = current_unix_secs();

    loop {
        let timeout_dur = if intentional_disconnect {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(15)
        };

        match rx.recv_timeout(timeout_dur) {
            Ok(RpcCommand::Shutdown) => {
                if let Some((_, mut client)) = active_client.take() {
                    let _ = rt.block_on(client.clear_activity());
                }
                break;
            }
            Ok(RpcCommand::Update { client_id, state }) => {
                let resolved_id = client_id
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| DEFAULT_DISCORD_APP_ID.to_string());

                if matches!(state, DiscordPresenceState::Disabled) {
                    intentional_disconnect = true;
                    current_state = DiscordPresenceState::Disabled;
                    if let Some((_, mut client)) = active_client.take() {
                        let _ = rt.block_on(client.clear_activity());
                    }
                    continue;
                }

                if current_state != state {
                    started_epoch = current_unix_secs();
                }
                intentional_disconnect = false;
                current_state = state;

                let needs_reinit = active_client
                    .as_ref()
                    .map(|(id, _)| id != &resolved_id)
                    .unwrap_or(true);
                desired_app_id = resolved_id;

                if needs_reinit {
                    active_client = rt
                        .block_on(win_ipc::WinDiscordClient::connect(&desired_app_id))
                        .ok()
                        .map(|c| (desired_app_id.clone(), c));
                }

                let mut needs_retry = false;
                if let Some((_, ref mut client)) = active_client {
                    if rt
                        .block_on(client.set_activity(&current_state, started_epoch))
                        .is_err()
                    {
                        active_client = None;
                        needs_retry = true;
                    }
                }
                if needs_retry {
                    active_client = rt
                        .block_on(win_ipc::WinDiscordClient::connect(&desired_app_id))
                        .ok()
                        .map(|c| (desired_app_id.clone(), c));
                    if let Some((_, ref mut client)) = active_client {
                        if rt
                            .block_on(client.set_activity(&current_state, started_epoch))
                            .is_err()
                        {
                            active_client = None;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if intentional_disconnect {
                    continue;
                }
                if let Some((_, ref mut client)) = active_client {
                    if rt.block_on(client.ping()).is_err() {
                        active_client = None;
                    }
                }
                if active_client.is_none() {
                    active_client = rt
                        .block_on(win_ipc::WinDiscordClient::connect(&desired_app_id))
                        .ok()
                        .map(|c| (desired_app_id.clone(), c));
                    if let Some((_, ref mut client)) = active_client {
                        if rt
                            .block_on(client.set_activity(&current_state, started_epoch))
                            .is_err()
                        {
                            active_client = None;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
        }
    }
}

#[cfg(not(windows))]
fn rpc_worker_loop(rx: mpsc::Receiver<RpcCommand>) {
    let mut active_client: Option<(String, DiscordIpcClient)> = None;
    let mut current_state = DiscordPresenceState::Disabled;
    let mut desired_app_id = DEFAULT_DISCORD_APP_ID.to_string();
    let mut intentional_disconnect = true;
    let mut started_epoch = current_unix_secs();

    loop {
        let timeout_dur = if intentional_disconnect {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(15)
        };

        match rx.recv_timeout(timeout_dur) {
            Ok(RpcCommand::Shutdown) => {
                if let Some((_, mut client)) = active_client.take() {
                    let _ = client.clear_activity();
                    let _ = client.recv();
                    let _ = client.close();
                }
                break;
            }
            Ok(RpcCommand::Update { client_id, state }) => {
                let resolved_id = client_id
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| DEFAULT_DISCORD_APP_ID.to_string());

                if matches!(state, DiscordPresenceState::Disabled) {
                    intentional_disconnect = true;
                    current_state = DiscordPresenceState::Disabled;
                    if let Some((_, mut client)) = active_client.take() {
                        let _ = client.clear_activity();
                        let _ = client.recv();
                        let _ = client.close();
                    }
                    continue;
                }

                if current_state != state {
                    started_epoch = current_unix_secs();
                }
                intentional_disconnect = false;
                current_state = state;

                let needs_reinit = active_client
                    .as_ref()
                    .map(|(id, _)| id != &resolved_id)
                    .unwrap_or(true);
                desired_app_id = resolved_id;

                if needs_reinit {
                    if let Some((_, mut old)) = active_client.take() {
                        let _ = old.close();
                    }
                    active_client = try_connect_ipc(&desired_app_id);
                }

                let mut reconnected = false;
                if let Some((_, ref mut client)) = active_client {
                    if apply_activity(client, &current_state, started_epoch).is_err() {
                        let _ = client.close();
                        active_client = None;
                        reconnected = true;
                    }
                }
                if reconnected {
                    active_client = try_connect_ipc(&desired_app_id);
                    if let Some((_, ref mut client)) = active_client {
                        if apply_activity(client, &current_state, started_epoch).is_err() {
                            let _ = client.close();
                            active_client = None;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if intentional_disconnect {
                    continue;
                }
                if let Some((_, ref mut client)) = active_client {
                    if apply_activity(client, &current_state, started_epoch).is_err() {
                        let _ = client.close();
                        active_client = None;
                    }
                }
                if active_client.is_none() {
                    active_client = try_connect_ipc(&desired_app_id);
                    if let Some((_, ref mut client)) = active_client {
                        if apply_activity(client, &current_state, started_epoch).is_err() {
                            let _ = client.close();
                            active_client = None;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some((_, mut client)) = active_client.take() {
                    let _ = client.close();
                }
                break;
            }
        }
    }
}

#[cfg(not(windows))]
fn try_connect_ipc(app_id: &str) -> Option<(String, DiscordIpcClient)> {
    let mut client = DiscordIpcClient::new(app_id);
    client.connect().ok()?;
    Some((app_id.to_string(), client))
}

#[cfg(not(windows))]
fn apply_activity(
    client: &mut DiscordIpcClient,
    state: &DiscordPresenceState,
    started_epoch: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some((safe_details, safe_state)) = format_presence_texts(state) else {
        return Ok(());
    };

    let payload = activity::Activity::new()
        .details(&safe_details)
        .state(&safe_state)
        .timestamps(activity::Timestamps::new().start(started_epoch));

    client.set_activity(payload)?;
    let _ = client.recv();
    Ok(())
}

pub fn truncate_discord_field(s: &str, max_bytes: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() < 2 {
        return format!("{trimmed}  ");
    }
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    let ellipsis = "…";
    let budget = max_bytes.saturating_sub(ellipsis.len());
    let mut end = budget.min(trimmed.len());
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ellipsis}", &trimmed[..end])
}

fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

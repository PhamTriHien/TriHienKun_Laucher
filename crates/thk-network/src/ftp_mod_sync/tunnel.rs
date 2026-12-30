use crate::ftp_mod_sync::server::AllowedPassivePorts;
use crate::virtual_port::parse_virtual_room_secret_key;
use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, SecretKey};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use thk_core::{ThkError, ThkResult};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

pub const MOD_SYNC_FTP_ALPN: &[u8] = b"thk-ftp-modsync/1";
const STREAM_KIND_CONTROL: u8 = 0x01;
const STREAM_KIND_DATA: u8 = 0x02;
const TUNNEL_HALF_CLOSE_DRAIN: Duration = Duration::from_secs(4);

pub struct TunnelHostBinding {
    pub addr: EndpointAddr,
    pub node_id: String,
    pub relay_connected: bool,
}

async fn bridge_tcp_and_quic_raw(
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
                _ = abort_a.cancelled() => Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled")),
                r = &mut copy_fut => r,
                _ = async {
                    peer_done_a.cancelled().await;
                    tokio::time::sleep(TUNNEL_HALF_CLOSE_DRAIN).await;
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

    let abort_b = half_abort;
    let err_b = had_error;
    let done_b = to_quic_done;
    let peer_done_b = to_tcp_done;
    let to_quic = async move {
        let res = {
            let mut copy_fut = std::pin::pin!(tokio::io::copy(&mut tcp_read, &mut quic_send));
            tokio::select! {
                _ = abort_b.cancelled() => Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled")),
                r = &mut copy_fut => r,
                _ = async {
                    peer_done_b.cancelled().await;
                    tokio::time::sleep(TUNNEL_HALF_CLOSE_DRAIN).await;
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

pub async fn start_ftp_tunnel_host(
    ftp_ctrl_port: u16,
    allowed_passive_ports: AllowedPassivePorts,
    secret_key_b64: Option<&str>,
    offline_local_only: bool,
    cancel: CancellationToken,
) -> ThkResult<TunnelHostBinding> {
    let secret = match secret_key_b64 {
        Some(raw) => Some(SecretKey::from_bytes(&parse_virtual_room_secret_key(raw)?)),
        None => None,
    };

    let builder = if offline_local_only {
        Endpoint::builder(presets::Minimal)
    } else {
        Endpoint::builder(presets::N0)
    };
    let builder = if let Some(sk) = secret {
        builder.secret_key(sk)
    } else {
        builder
    };
    let endpoint = builder
        .alpns(vec![MOD_SYNC_FTP_ALPN.to_vec()])
        .bind()
        .await
        .map_err(|e| ThkError::Process(format!("Failed to bind P2P mod sync endpoint: {e}")))?;

    let relay_connected = if offline_local_only {
        false
    } else {
        tokio::select! {
            _ = cancel.cancelled() => {
                endpoint.close().await;
                return Err(ThkError::Cancelled);
            }
            res = timeout(Duration::from_secs(7), endpoint.online()) => res.is_ok(),
        }
    };

    let addr = endpoint.addr();
    let node_id = endpoint.id().to_string();

    tokio::spawn(async move {
        let host_conns_sem = Arc::new(Semaphore::new(32));
        let host_streams_sem = Arc::new(Semaphore::new(128));
        loop {
            let incoming_opt = tokio::select! {
                _ = cancel.cancelled() => break,
                inc = endpoint.accept() => inc,
            };
            let Some(incoming) = incoming_opt else {
                break;
            };
            let Ok(conn_permit) = host_conns_sem.clone().try_acquire_owned() else {
                drop(incoming);
                continue;
            };
            let conn_cancel = cancel.clone();
            let passive_guard = allowed_passive_ports.clone();
            let streams_sem_conn = Arc::clone(&host_streams_sem);

            tokio::spawn(async move {
                let _conn_permit = conn_permit;
                let conn = tokio::select! {
                    _ = conn_cancel.cancelled() => return,
                    res = timeout(Duration::from_secs(6), incoming) => match res {
                        Ok(Ok(c)) => c,
                        _ => return,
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
                    let permit_res = tokio::select! {
                        _ = conn_cancel.cancelled() => break,
                        res = timeout(Duration::from_secs(10), streams_sem_conn.clone().acquire_owned()) => res,
                    };
                    let Ok(Ok(stream_permit)) = permit_res else {
                        let _ = send.reset(1u32.into());
                        let _ = recv.stop(1u32.into());
                        continue;
                    };
                    let stream_cancel = conn_cancel.clone();
                    let passive_ref = passive_guard.clone();

                    tokio::spawn(async move {
                        let _stream_permit = stream_permit;
                        let mut hdr = [0u8; 3];
                        let ok_hdr = tokio::select! {
                            _ = stream_cancel.cancelled() => false,
                            res = timeout(Duration::from_secs(5), recv.read_exact(&mut hdr)) => {
                                res.is_ok_and(|r| r.is_ok())
                            }
                        };
                        if !ok_hdr {
                            return;
                        }
                        let target_port = match hdr[0] {
                            STREAM_KIND_CONTROL => ftp_ctrl_port,
                            STREAM_KIND_DATA => {
                                let port = u16::from_be_bytes([hdr[1], hdr[2]]);
                                if port == 0 || !passive_ref.consume(port) {
                                    return;
                                }
                                port
                            }
                            _ => return,
                        };

                        let target_v4 =
                            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, target_port));
                        let Ok(Ok(tcp_stream)) =
                            timeout(Duration::from_secs(4), TcpStream::connect(target_v4)).await
                        else {
                            return;
                        };
                        bridge_tcp_and_quic_raw(tcp_stream, send, recv, stream_cancel).await;
                    });
                }
            });
        }
        endpoint.close().await;
    });

    Ok(TunnelHostBinding {
        addr,
        node_id,
        relay_connected,
    })
}

pub struct FtpTunnelProxy {
    pub local_control_addr: SocketAddr,
    cancel: CancellationToken,
}

impl FtpTunnelProxy {
    pub async fn start(
        target: EndpointAddr,
        offline_local_only: bool,
        parent_cancel: CancellationToken,
    ) -> ThkResult<Self> {
        let cancel = parent_cancel.child_token();
        let endpoint = if offline_local_only {
            Endpoint::bind(presets::Minimal).await
        } else {
            Endpoint::bind(presets::N0).await
        }
        .map_err(|e| ThkError::Process(format!("Failed to initialize P2P mod sync client: {e}")))?;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let local_control_addr = listener.local_addr()?;

        let initial_conn = tokio::select! {
            _ = cancel.cancelled() => {
                endpoint.close().await;
                return Err(ThkError::Cancelled);
            }
            res = timeout(Duration::from_secs(12), endpoint.connect(target.clone(), MOD_SYNC_FTP_ALPN)) => {
                match res {
                    Ok(Ok(conn)) => conn,
                    Ok(Err(e)) => {
                        endpoint.close().await;
                        return Err(ThkError::Process(format!("Cannot connect to mod sync host: {e}")));
                    }
                    Err(_) => {
                        endpoint.close().await;
                        return Err(ThkError::Process("Timed out connecting to mod sync host.".into()));
                    }
                }
            }
        };

        let cached_conn = Arc::new(Mutex::new(Some(initial_conn)));
        let task_cancel = cancel.clone();

        tokio::spawn(async move {
            let proxy_accept_sem = Arc::new(Semaphore::new(64));
            loop {
                let accepted = tokio::select! {
                    _ = task_cancel.cancelled() => break,
                    res = listener.accept() => res,
                };
                let Ok((tcp_ctrl, _)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let permit_res = tokio::select! {
                    _ = task_cancel.cancelled() => break,
                    res = timeout(Duration::from_secs(10), proxy_accept_sem.clone().acquire_owned()) => res,
                };
                let Ok(Ok(accept_permit)) = permit_res else {
                    drop(tcp_ctrl);
                    continue;
                };
                let ep = endpoint.clone();
                let tgt = target.clone();
                let conn_cache = Arc::clone(&cached_conn);
                let session_cancel = task_cancel.clone();

                tokio::spawn(async move {
                    let _accept_permit = accept_permit;
                    let Ok((mut quic_send, quic_recv)) =
                        open_tunnel_stream(&ep, &tgt, &conn_cache, [STREAM_KIND_CONTROL, 0, 0])
                            .await
                    else {
                        return;
                    };
                    let _ = tcp_ctrl.set_nodelay(true);
                    let (mut tcp_read, mut tcp_write) = tcp_ctrl.into_split();

                    let c2q_cancel = session_cancel.clone();
                    let to_quic = async {
                        let res = tokio::io::copy(&mut tcp_read, &mut quic_send).await;
                        let _ = quic_send.finish();
                        let _ = c2q_cancel;
                        res
                    };

                    let ep_data = ep.clone();
                    let tgt_data = tgt.clone();
                    let cache_data = Arc::clone(&conn_cache);
                    let data_cancel = session_cancel.clone();
                    let to_tcp = async {
                        forward_control_replies_rewriting_epsv(
                            quic_recv,
                            &mut tcp_write,
                            ep_data,
                            tgt_data,
                            cache_data,
                            data_cancel,
                        )
                        .await
                    };

                    tokio::select! {
                        _ = session_cancel.cancelled() => {}
                        _ = async { tokio::join!(to_quic, to_tcp) } => {}
                    }
                });
            }
            endpoint.close().await;
        });

        Ok(Self {
            local_control_addr,
            cancel,
        })
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

impl Drop for FtpTunnelProxy {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

async fn open_tunnel_stream(
    endpoint: &Endpoint,
    target: &EndpointAddr,
    cached_conn: &Mutex<Option<Connection>>,
    header: [u8; 3],
) -> ThkResult<(SendStream, RecvStream)> {
    let existing = { cached_conn.lock().await.clone() };
    if let Some(conn) = existing {
        if conn.close_reason().is_none() {
            if let Ok((mut send, recv)) = conn.open_bi().await {
                if send.write_all(&header).await.is_ok() {
                    return Ok((send, recv));
                }
            }
        }
    }

    let mut guard = cached_conn.lock().await;
    if let Some(ref conn) = *guard {
        if conn.close_reason().is_none() {
            if let Ok((mut send, recv)) = conn.open_bi().await {
                if send.write_all(&header).await.is_ok() {
                    return Ok((send, recv));
                }
            }
        }
    }

    let new_conn = timeout(
        Duration::from_secs(10),
        endpoint.connect(target.clone(), MOD_SYNC_FTP_ALPN),
    )
    .await
    .map_err(|_| ThkError::Process("Timed out reconnecting mod sync tunnel.".into()))?
    .map_err(|e| ThkError::Process(format!("Failed reconnecting mod sync tunnel: {e}")))?;

    let (mut send, recv) = new_conn
        .open_bi()
        .await
        .map_err(|e| ThkError::Process(format!("Failed opening mod sync stream: {e}")))?;
    send.write_all(&header)
        .await
        .map_err(|e| ThkError::Process(format!("Failed writing stream header: {e}")))?;
    *guard = Some(new_conn);
    Ok((send, recv))
}

fn parse_epsv_port(line: &str) -> Option<u16> {
    if !line.starts_with("229 ") {
        return None;
    }
    let open = line.find('(')?;
    let close = line[open + 1..].find(')')? + open + 1;
    let inside = &line[open + 1..close];
    let mut chars = inside.chars();
    let delim = chars.next()?;
    if chars.next()? != delim || chars.next()? != delim {
        return None;
    }
    let rest = chars.as_str();
    let port_str = rest.strip_suffix(delim)?;
    let port: u16 = port_str.trim().parse().ok()?;
    (port > 0).then_some(port)
}

async fn forward_control_replies_rewriting_epsv(
    mut quic_recv: RecvStream,
    tcp_write: &mut tokio::net::tcp::OwnedWriteHalf,
    endpoint: Endpoint,
    target: EndpointAddr,
    cached_conn: Arc<Mutex<Option<Connection>>>,
    cancel: CancellationToken,
) -> std::io::Result<()> {
    let mut buf = [0u8; 2048];
    let mut pending = Vec::with_capacity(256);

    loop {
        let n = quic_recv
            .read(&mut buf)
            .await
            .map_err(std::io::Error::other)?;
        let Some(read_len) = n else {
            if !pending.is_empty() {
                tcp_write.write_all(&pending).await?;
            }
            break;
        };
        pending.extend_from_slice(&buf[..read_len]);
        if pending.len() > 8192 && !pending.contains(&b'\n') {
            tcp_write.write_all(&pending).await?;
            pending.clear();
            continue;
        }

        while let Some(nl_pos) = pending.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = pending.drain(..=nl_pos).collect();
            let line_str = String::from_utf8_lossy(&line_bytes);
            if let Some(remote_port) = parse_epsv_port(&line_str) {
                let local_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
                let local_port = local_listener.local_addr()?.port();
                let ep = endpoint.clone();
                let tgt = target.clone();
                let cache = Arc::clone(&cached_conn);
                let data_cancel = cancel.clone();

                tokio::spawn(async move {
                    let accepted = tokio::select! {
                        _ = data_cancel.cancelled() => return,
                        res = timeout(Duration::from_secs(15), local_listener.accept()) => res,
                    };
                    let Ok(Ok((tcp_data, _))) = accepted else {
                        return;
                    };
                    let [hi, lo] = remote_port.to_be_bytes();
                    let Ok((quic_send, quic_recv)) =
                        open_tunnel_stream(&ep, &tgt, &cache, [STREAM_KIND_DATA, hi, lo]).await
                    else {
                        return;
                    };
                    bridge_tcp_and_quic_raw(tcp_data, quic_send, quic_recv, data_cancel).await;
                });

                let rewritten =
                    format!("229 Entering Extended Passive Mode (|||{local_port}|)\r\n");
                tcp_write.write_all(rewritten.as_bytes()).await?;
            } else {
                tcp_write.write_all(&line_bytes).await?;
            }
        }
    }

    tcp_write.shutdown().await
}

use crate::config_files::read_server_properties;
#[cfg(not(target_os = "android"))]
use keyring::Entry;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use suppaftp::tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream};
use suppaftp::tokio_rustls::TlsConnector;
use suppaftp::types::{FileType, Mode};
use thk_core::models::DownloadProgress;
#[cfg(not(target_os = "android"))]
use thk_core::APP_ID;
use thk_core::{ThkError, ThkResult};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::lookup_host;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FtpDeployConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub remote_dir: String,
    pub use_ftps: bool,
    pub include_world: bool,
}

impl Default for FtpDeployConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 21,
            username: String::new(),
            remote_dir: "/".to_string(),
            use_ftps: true,
            include_world: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FtpDeploySummary {
    pub uploaded_files: usize,
    pub uploaded_bytes: u64,
    pub remote_dir: String,
}

#[cfg(not(target_os = "android"))]
fn ftp_keyring_entry(server_id: &str) -> ThkResult<Entry> {
    Entry::new(APP_ID, &format!("server-ftp:{server_id}"))
        .map_err(|e| ThkError::Server(format!("OS Keyring unavailable: {e}")))
}

#[cfg(not(target_os = "android"))]
pub fn save_server_ftp_password(server_id: &str, password: &str) -> ThkResult<()> {
    if password.is_empty() {
        return delete_server_ftp_password(server_id);
    }
    let key = format!("server-ftp:{server_id}");
    match ftp_keyring_entry(server_id) {
        Ok(entry) => match entry.set_secret(password.as_bytes()) {
            Ok(()) => {
                let _ = thk_core::delete_sandboxed_secret(&key);
                Ok(())
            }
            Err(err)
                if cfg!(target_os = "linux") || matches!(err, keyring::Error::TooLong(_, _)) =>
            {
                let _ = entry.delete_credential();
                thk_core::store_sandboxed_secret(&key, password)
            }
            Err(e) => Err(ThkError::Server(format!(
                "Failed storing FTP password in OS Keyring: {e}"
            ))),
        },
        Err(_) if cfg!(target_os = "linux") => thk_core::store_sandboxed_secret(&key, password),
        Err(e) => Err(e),
    }
}

#[cfg(not(target_os = "android"))]
pub fn load_server_ftp_password(server_id: &str) -> ThkResult<Option<String>> {
    let key = format!("server-ftp:{server_id}");
    match ftp_keyring_entry(server_id) {
        Ok(entry) => match entry.get_secret() {
            Ok(bytes) if !bytes.is_empty() && !bytes.contains(&0) => {
                if let Ok(pw) = String::from_utf8(bytes) {
                    return Ok(Some(pw));
                }
                if let Ok(pw) = entry.get_password() {
                    return Ok(Some(pw));
                }
            }
            Ok(_) => match entry.get_password() {
                Ok(pw) if !pw.is_empty() => return Ok(Some(pw)),
                Ok(_) | Err(keyring::Error::NoEntry) => {}
                Err(e) => {
                    if let Ok(Some(fb)) = thk_core::load_sandboxed_secret(&key) {
                        return Ok(Some(fb));
                    }
                    return Err(ThkError::Server(format!(
                        "Failed reading FTP password from OS Keyring: {e}"
                    )));
                }
            },
            Err(keyring::Error::NoEntry) => {}
            Err(e) => {
                if let Ok(pw) = entry.get_password() {
                    if !pw.is_empty() {
                        return Ok(Some(pw));
                    }
                }
                if cfg!(target_os = "linux") {
                    return thk_core::load_sandboxed_secret(&key);
                }
                if let Ok(Some(fb)) = thk_core::load_sandboxed_secret(&key) {
                    return Ok(Some(fb));
                }
                return Err(ThkError::Server(format!(
                    "Failed reading FTP password from OS Keyring: {e}"
                )));
            }
        },
        Err(_) if cfg!(target_os = "linux") => return thk_core::load_sandboxed_secret(&key),
        Err(e) => return Err(e),
    }
    thk_core::load_sandboxed_secret(&key)
}

#[cfg(not(target_os = "android"))]
pub fn delete_server_ftp_password(server_id: &str) -> ThkResult<()> {
    let key = format!("server-ftp:{server_id}");
    let _ = thk_core::delete_sandboxed_secret(&key);
    match ftp_keyring_entry(server_id) {
        Ok(entry) => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) if cfg!(target_os = "linux") => Ok(()),
            Err(e) => Err(ThkError::Server(format!(
                "Failed deleting FTP password from OS Keyring: {e}"
            ))),
        },
        Err(_) if cfg!(target_os = "linux") => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(target_os = "android")]
pub fn save_server_ftp_password(server_id: &str, password: &str) -> ThkResult<()> {
    if password.is_empty() {
        return delete_server_ftp_password(server_id);
    }
    thk_core::store_sandboxed_secret(&format!("server-ftp:{server_id}"), password)
}

#[cfg(target_os = "android")]
pub fn load_server_ftp_password(server_id: &str) -> ThkResult<Option<String>> {
    thk_core::load_sandboxed_secret(&format!("server-ftp:{server_id}"))
}

#[cfg(target_os = "android")]
pub fn delete_server_ftp_password(server_id: &str) -> ThkResult<()> {
    thk_core::delete_sandboxed_secret(&format!("server-ftp:{server_id}"))
}

pub fn normalize_remote_ftp_dir(raw: &str) -> ThkResult<String> {
    if raw.chars().any(|c| c.is_control()) {
        return Err(ThkError::InvalidInput(
            "Remote FTP directory contains invalid control characters".into(),
        ));
    }
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() || normalized == "/" {
        return Ok("/".to_string());
    }

    let mut clean_segments = Vec::new();
    for seg in normalized.split('/') {
        let s = seg.trim();
        if s.is_empty() || s == "." {
            continue;
        }
        if s == ".." {
            return Err(ThkError::InvalidInput(
                "Remote FTP directory cannot contain '..' segments".into(),
            ));
        }
        clean_segments.push(s);
    }

    if clean_segments.is_empty() {
        Ok("/".to_string())
    } else {
        Ok(format!("/{}", clean_segments.join("/")))
    }
}

pub fn collect_deployable_server_files(
    server_dir: &Path,
    include_world: bool,
) -> ThkResult<Vec<(PathBuf, String, u64)>> {
    if !server_dir.is_dir() {
        return Err(ThkError::InvalidInput(format!(
            "Server directory does not exist: {}",
            server_dir.display()
        )));
    }

    let level_name = read_server_properties(server_dir)
        .ok()
        .and_then(|mut m| m.remove("level-name"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "world".to_string());

    let mut excluded_roots: HashSet<String> = ["logs", "crash-reports", ".git", "backups"]
        .into_iter()
        .map(String::from)
        .collect();

    if !include_world {
        for base in ["world", level_name.as_str()] {
            let b = base.to_ascii_lowercase();
            excluded_roots.insert(b.clone());
            excluded_roots.insert(format!("{b}_nether"));
            excluded_roots.insert(format!("{b}_the_end"));
        }
    }

    let mut files = Vec::new();
    collect_files_recursive(server_dir, server_dir, &excluded_roots, &mut files)?;
    files.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(files)
}

fn collect_files_recursive(
    root_dir: &Path,
    cur_dir: &Path,
    excluded_roots: &HashSet<String>,
    out: &mut Vec<(PathBuf, String, u64)>,
) -> ThkResult<()> {
    for entry_res in fs::read_dir(cur_dir)? {
        let entry = entry_res?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }

        let name = entry.file_name().to_string_lossy().to_string();
        let lower_name = name.to_ascii_lowercase();
        if lower_name.starts_with(".thk-")
            || lower_name.ends_with(".part")
            || lower_name.ends_with(".staged")
            || lower_name.ends_with(".backup")
            || lower_name.ends_with(".failed")
            || lower_name.ends_with(".update-lock")
            || lower_name == "session.lock"
        {
            continue;
        }

        let rel = path
            .strip_prefix(root_dir)
            .map_err(|_| ThkError::PathTraversal(path.clone()))?;
        let rel_unix = rel.to_string_lossy().replace('\\', "/");
        if rel_unix.chars().any(|c| c.is_control()) {
            return Err(ThkError::InvalidInput(format!(
                "Deployable file path contains invalid control characters: {rel_unix:?}"
            )));
        }

        if cur_dir == root_dir && meta.is_dir() && excluded_roots.contains(&lower_name) {
            continue;
        }

        if meta.is_dir() {
            collect_files_recursive(root_dir, &path, excluded_roots, out)?;
        } else if meta.is_file() {
            out.push((path, rel_unix, meta.len()));
        }
    }
    Ok(())
}

fn validate_ftp_credentials(config: &FtpDeployConfig) -> ThkResult<&str> {
    let host = config.host.trim();
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ThkError::InvalidInput("Invalid FTP host address".into()));
    }
    if config.port == 0 {
        return Err(ThkError::InvalidInput(
            "FTP port must be between 1 and 65535".into(),
        ));
    }
    let user = config.username.trim();
    if user.is_empty() || user.chars().any(|c| c.is_control()) {
        return Err(ThkError::InvalidInput("Invalid FTP username".into()));
    }
    Ok(host)
}

async fn run_ftp_step<T, E, Fut>(
    dur: Duration,
    cancel: Option<&CancellationToken>,
    timeout_msg: impl Into<String>,
    err_map: impl FnOnce(E) -> ThkError,
    fut: Fut,
) -> ThkResult<T>
where
    Fut: std::future::Future<Output = Result<T, E>>,
{
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }
    match cancel {
        Some(tok) => tokio::select! {
            _ = tok.cancelled() => Err(ThkError::Cancelled),
            res = timeout(dur, fut) => match res {
                Ok(Ok(val)) => Ok(val),
                Ok(Err(e)) => Err(err_map(e)),
                Err(_) => Err(ThkError::Server(timeout_msg.into())),
            },
        },
        None => match timeout(dur, fut).await {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(e)) => Err(err_map(e)),
            Err(_) => Err(ThkError::Server(timeout_msg.into())),
        },
    }
}

async fn connect_authenticated_ftp(
    config: &FtpDeployConfig,
    password: &str,
    cancel: Option<&CancellationToken>,
) -> ThkResult<AsyncRustlsFtpStream> {
    let host = validate_ftp_credentials(config)?;
    if password
        .chars()
        .any(|c| c == '\r' || c == '\n' || c == '\0')
    {
        return Err(ThkError::InvalidInput(
            "FTP password contains invalid control characters".into(),
        ));
    }

    let addrs: Vec<SocketAddr> = run_ftp_step(
        Duration::from_secs(12),
        cancel,
        format!("Timed out resolving FTP host '{host}'"),
        |e| ThkError::Server(format!("Could not resolve FTP host '{host}': {e}")),
        lookup_host((host, config.port)),
    )
    .await?
    .collect();

    if addrs.is_empty() {
        return Err(ThkError::Server(format!(
            "No IP addresses found for FTP host '{host}'"
        )));
    }

    let mut connected: Option<(AsyncRustlsFtpStream, SocketAddr)> = None;
    let mut last_err = String::new();
    for addr in addrs {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(ThkError::Cancelled);
        }
        let conn_res = match cancel {
            Some(tok) => tokio::select! {
                _ = tok.cancelled() => return Err(ThkError::Cancelled),
                res = AsyncRustlsFtpStream::connect_timeout(addr, Duration::from_secs(15)) => res,
            },
            None => AsyncRustlsFtpStream::connect_timeout(addr, Duration::from_secs(15)).await,
        };
        match conn_res {
            Ok(stream) => {
                connected = Some((stream, addr));
                break;
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    let (mut ftp, peer_addr) = connected.ok_or_else(|| {
        ThkError::Server(format!(
            "Failed connecting to FTP server {}:{}: {last_err}",
            host, config.port
        ))
    })?;

    if config.use_ftps {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls_cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| ThkError::Server(format!("TLS protocol setup error: {e}")))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connector = AsyncRustlsConnector::from(TlsConnector::from(Arc::new(tls_cfg)));
        ftp = run_ftp_step(
            Duration::from_secs(20),
            cancel,
            "Explicit FTPS TLS handshake timed out",
            |e| ThkError::Server(format!("Explicit FTPS TLS handshake failed: {e}")),
            ftp.into_secure(connector, host),
        )
        .await?;
    }

    run_ftp_step(
        Duration::from_secs(20),
        cancel,
        "FTP authentication timed out",
        |e| ThkError::Server(format!("FTP authentication failed: {e}")),
        ftp.login(config.username.trim(), password),
    )
    .await?;

    run_ftp_step(
        Duration::from_secs(15),
        cancel,
        "Timed out setting FTP binary mode",
        |e| ThkError::Server(format!("Failed setting FTP binary mode: {e}")),
        ftp.transfer_type(FileType::Binary),
    )
    .await?;

    if peer_addr.is_ipv6() {
        ftp.set_mode(Mode::ExtendedPassive);
    } else {
        ftp.set_mode(Mode::Passive);
        ftp.set_passive_nat_workaround(true);
    }

    Ok(ftp)
}

async fn ensure_remote_dir_path(
    ftp: &mut AsyncRustlsFtpStream,
    remote_abs_dir: &str,
    cancel: Option<&CancellationToken>,
) -> ThkResult<()> {
    run_ftp_step(
        Duration::from_secs(30),
        cancel,
        "FTP CWD '/' timed out",
        |e| ThkError::Server(format!("FTP CWD '/' failed: {e}")),
        ftp.cwd("/"),
    )
    .await?;
    if remote_abs_dir == "/" {
        return Ok(());
    }
    for seg in remote_abs_dir.trim_start_matches('/').split('/') {
        if seg.is_empty() {
            continue;
        }
        let cwd_res = match cancel {
            Some(tok) => tokio::select! {
                _ = tok.cancelled() => return Err(ThkError::Cancelled),
                res = timeout(Duration::from_secs(30), ftp.cwd(seg)) => res,
            },
            None => timeout(Duration::from_secs(30), ftp.cwd(seg)).await,
        };
        let cwd_ok = match cwd_res {
            Ok(Ok(())) => true,
            Ok(Err(_)) => false,
            Err(_) => {
                return Err(ThkError::Server(format!(
                    "Timed out checking remote FTP directory '{seg}' in '{remote_abs_dir}'"
                )));
            }
        };
        if !cwd_ok {
            run_ftp_step(
                Duration::from_secs(30),
                cancel,
                format!("Timed out creating remote FTP directory '{seg}' in '{remote_abs_dir}'"),
                |e| {
                    ThkError::Server(format!(
                        "Failed creating remote FTP directory '{seg}' in '{remote_abs_dir}': {e}"
                    ))
                },
                ftp.mkdir(seg),
            )
            .await?;
            run_ftp_step(
                Duration::from_secs(30),
                cancel,
                format!("Timed out entering remote FTP directory '{seg}' in '{remote_abs_dir}'"),
                |e| {
                    ThkError::Server(format!(
                        "Failed entering remote FTP directory '{seg}' in '{remote_abs_dir}': {e}"
                    ))
                },
                ftp.cwd(seg),
            )
            .await?;
        }
    }
    Ok(())
}

pub async fn test_ftp_connection(config: &FtpDeployConfig, password: &str) -> ThkResult<String> {
    let remote_dir = normalize_remote_ftp_dir(&config.remote_dir)?;
    let mut ftp = connect_authenticated_ftp(config, password, None).await?;
    ensure_remote_dir_path(&mut ftp, &remote_dir, None).await?;
    let pwd = timeout(Duration::from_secs(15), ftp.pwd())
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_else(|| remote_dir.clone());
    let _ = timeout(Duration::from_secs(5), ftp.quit()).await;
    Ok(pwd)
}

pub async fn deploy_server_via_ftp<F>(
    server_dir: &Path,
    config: &FtpDeployConfig,
    password: &str,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<FtpDeploySummary>
where
    F: Fn(DownloadProgress) + Send + Sync + 'static,
{
    let cancel_ref = cancel.as_ref();
    if cancel_ref.is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }

    let remote_base = normalize_remote_ftp_dir(&config.remote_dir)?;
    let server_dir_owned = server_dir.to_path_buf();
    let include_world = config.include_world;
    let files = tokio::task::spawn_blocking(move || {
        collect_deployable_server_files(&server_dir_owned, include_world)
    })
    .await
    .map_err(|e| ThkError::Process(format!("Failed scanning server directory: {e}")))??;

    if files.is_empty() {
        return Err(ThkError::InvalidInput(
            "Server directory contains no deployable files".into(),
        ));
    }

    let total_files = files.len();
    let total_bytes: u64 = files.iter().map(|(_, _, sz)| *sz).sum();

    let mut ftp = connect_authenticated_ftp(config, password, cancel_ref).await?;
    ensure_remote_dir_path(&mut ftp, &remote_base, cancel_ref).await?;

    let mut current_remote_dir = remote_base.clone();
    let mut uploaded_bytes = 0u64;
    let started = Instant::now();
    let mut chunk_buf = vec![0u8; 64 * 1024];

    for (idx, (local_path, rel_unix, _file_sz)) in files.iter().enumerate() {
        if cancel_ref.is_some_and(CancellationToken::is_cancelled) {
            let _ = timeout(Duration::from_secs(2), ftp.quit()).await;
            return Err(ThkError::Cancelled);
        }

        let (rel_parent, file_name) = match rel_unix.rsplit_once('/') {
            Some((p, f)) => (p, f),
            None => ("", rel_unix.as_str()),
        };
        let target_remote_dir = if rel_parent.is_empty() {
            remote_base.clone()
        } else if remote_base == "/" {
            format!("/{rel_parent}")
        } else {
            format!("{remote_base}/{rel_parent}")
        };

        let mut file_uploaded = false;
        let mut last_file_err: Option<ThkError> = None;

        for attempt in 0..3u8 {
            if cancel_ref.is_some_and(CancellationToken::is_cancelled) {
                let _ = timeout(Duration::from_secs(2), ftp.quit()).await;
                return Err(ThkError::Cancelled);
            }
            if attempt > 0 {
                ftp = connect_authenticated_ftp(config, password, cancel_ref).await?;
                current_remote_dir.clear();
            }
            if current_remote_dir != target_remote_dir {
                match ensure_remote_dir_path(&mut ftp, &target_remote_dir, cancel_ref).await {
                    Ok(()) => {
                        current_remote_dir = target_remote_dir.clone();
                    }
                    Err(ThkError::Cancelled) => {
                        let _ = timeout(Duration::from_secs(2), ftp.quit()).await;
                        return Err(ThkError::Cancelled);
                    }
                    Err(err) => {
                        last_file_err = Some(err);
                        continue;
                    }
                }
            }

            let mut local_file = tokio::fs::File::open(local_path).await?;
            let open_res = run_ftp_step(
                Duration::from_secs(45),
                cancel_ref,
                format!("FTP STOR '{rel_unix}' timed out opening data stream"),
                |e| ThkError::Server(format!("FTP STOR '{rel_unix}' failed to open stream: {e}")),
                ftp.put_with_stream(file_name),
            )
            .await;
            let mut data_stream = match open_res {
                Ok(stream) => stream,
                Err(ThkError::Cancelled) => {
                    let _ = timeout(Duration::from_secs(2), ftp.quit()).await;
                    return Err(ThkError::Cancelled);
                }
                Err(err) => {
                    last_file_err = Some(err);
                    continue;
                }
            };

            let mut bytes_this_attempt = 0u64;
            let mut stream_err: Option<ThkError> = None;

            loop {
                if cancel_ref.is_some_and(CancellationToken::is_cancelled) {
                    drop(data_stream);
                    return Err(ThkError::Cancelled);
                }
                let n = local_file.read(&mut chunk_buf).await?;
                if n == 0 {
                    break;
                }
                match run_ftp_step(
                    Duration::from_secs(60),
                    cancel_ref,
                    format!("FTP write timed out on '{rel_unix}'"),
                    |e| ThkError::Server(format!("FTP write error on '{rel_unix}': {e}")),
                    data_stream.write_all(&chunk_buf[..n]),
                )
                .await
                {
                    Ok(()) => {}
                    Err(ThkError::Cancelled) => {
                        drop(data_stream);
                        return Err(ThkError::Cancelled);
                    }
                    Err(err) => {
                        stream_err = Some(err);
                        break;
                    }
                }
                bytes_this_attempt += n as u64;
                uploaded_bytes += n as u64;

                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let bps = (uploaded_bytes as f64 / elapsed) as u64;
                let pct = if total_bytes > 0 {
                    ((uploaded_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    ((idx + 1) as f32 / total_files as f32) * 100.0
                };

                on_progress(DownloadProgress {
                    phase: "ftp-deploy".into(),
                    message: format!("Uploading {rel_unix}"),
                    completed_files: idx,
                    total_files,
                    downloaded_bytes: uploaded_bytes,
                    total_bytes,
                    bytes_per_sec: bps,
                    percent: pct,
                });
            }

            if let Some(err) = stream_err {
                uploaded_bytes = uploaded_bytes.saturating_sub(bytes_this_attempt);
                last_file_err = Some(err);
                continue;
            }

            match run_ftp_step(
                Duration::from_secs(60),
                cancel_ref,
                format!("FTP STOR '{rel_unix}' completion timed out"),
                |e| ThkError::Server(format!("FTP STOR '{rel_unix}' completion failed: {e}")),
                data_stream.finish(),
            )
            .await
            {
                Ok(()) => {
                    file_uploaded = true;
                    break;
                }
                Err(ThkError::Cancelled) => {
                    return Err(ThkError::Cancelled);
                }
                Err(err) => {
                    uploaded_bytes = uploaded_bytes.saturating_sub(bytes_this_attempt);
                    last_file_err = Some(err);
                }
            }
        }

        if !file_uploaded {
            let _ = timeout(Duration::from_secs(2), ftp.quit()).await;
            return Err(last_file_err.unwrap_or_else(|| {
                ThkError::Server(format!("FTP upload failed for '{rel_unix}'"))
            }));
        }
    }

    on_progress(DownloadProgress {
        phase: "ftp-deploy".into(),
        message: "Completed FTP upload".into(),
        completed_files: total_files,
        total_files,
        downloaded_bytes: uploaded_bytes,
        total_bytes,
        bytes_per_sec: (uploaded_bytes as f64 / started.elapsed().as_secs_f64().max(0.05)) as u64,
        percent: 100.0,
    });

    let _ = timeout(Duration::from_secs(5), ftp.quit()).await;

    Ok(FtpDeploySummary {
        uploaded_files: total_files,
        uploaded_bytes,
        remote_dir: remote_base,
    })
}

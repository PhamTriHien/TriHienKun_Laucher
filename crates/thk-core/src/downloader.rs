use crate::error::{ThkError, ThkResult};
use crate::models::DownloadProgress;
use futures_util::StreamExt;
use reqwest::Client;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const USER_AGENT: &str = concat!(
    "TriHienKun-Laucher/",
    env!("CARGO_PKG_VERSION"),
    " (Pure-Rust; https://github.com/PhamTriHien/TriHienKun_Laucher)"
);

#[derive(Debug, Clone)]
pub enum ConditionalJsonResponse<T> {
    NotModified,
    Modified { data: T, etag: Option<String> },
}

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub fallback_urls: Vec<String>,
    pub dest: PathBuf,
    pub expected_sha1: Option<String>,
    pub expected_sha256: Option<String>,
    pub expected_sha512: Option<String>,
    pub expected_size: Option<u64>,
    pub force_overwrite: bool,
    pub label: String,
}

impl DownloadTask {
    pub fn new(url: impl Into<String>, dest: PathBuf) -> Self {
        let url_str = url.into();
        let label = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| url_str.clone());
        Self {
            url: url_str,
            fallback_urls: Vec::new(),
            dest,
            expected_sha1: None,
            expected_sha256: None,
            expected_sha512: None,
            expected_size: None,
            force_overwrite: false,
            label,
        }
    }
}

struct SpeedMeterState {
    buckets: VecDeque<(Instant, u64)>,
    window_bytes: u64,
}

struct SpeedMeter {
    state: Mutex<SpeedMeterState>,
}

impl SpeedMeter {
    fn new() -> Self {
        Self {
            state: Mutex::new(SpeedMeterState {
                buckets: VecDeque::with_capacity(48),
                window_bytes: 0,
            }),
        }
    }

    fn record_delta(&self, bytes_delta: u64) -> u64 {
        const WINDOW: Duration = Duration::from_secs(2);
        const BUCKET_COALESCE: Duration = Duration::from_millis(50);

        let now = Instant::now();
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(&(ts, old_bytes)) = guard.buckets.front() {
            if now.duration_since(ts) > WINDOW {
                guard.buckets.pop_front();
                guard.window_bytes = guard.window_bytes.saturating_sub(old_bytes);
            } else {
                break;
            }
        }
        if bytes_delta > 0 {
            guard.window_bytes = guard.window_bytes.saturating_add(bytes_delta);
            if let Some(back) = guard.buckets.back_mut() {
                if now.duration_since(back.0) < BUCKET_COALESCE {
                    back.1 = back.1.saturating_add(bytes_delta);
                } else {
                    guard.buckets.push_back((now, bytes_delta));
                }
            } else {
                guard.buckets.push_back((now, bytes_delta));
            }
        }
        if let Some(&(oldest, _)) = guard.buckets.front() {
            let elapsed = now.duration_since(oldest).as_secs_f64().max(0.2);
            (guard.window_bytes as f64 / elapsed) as u64
        } else {
            0
        }
    }
}

#[derive(Clone)]
pub struct DownloadManager {
    client: Client,
    max_concurrency: Arc<AtomicUsize>,
}

const RETRY_BACKOFFS_MS: [u64; 4] = [250, 750, 1750, 3500];
const METADATA_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const STREAM_CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

fn is_transient_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504)
}

fn is_loopback_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let after_scheme = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .unwrap_or(&lower);
    after_scheme.starts_with("127.0.0.1:")
        || after_scheme.starts_with("127.0.0.1/")
        || after_scheme.starts_with("localhost:")
        || after_scheme.starts_with("localhost/")
        || after_scheme.starts_with("[::1]:")
        || after_scheme.starts_with("[::1]/")
}

fn is_transient_reqwest_error_for_url(err: &reqwest::Error, url: &str) -> bool {
    if let Some(status) = err.status() {
        return is_transient_status(status);
    }
    if err.is_timeout() || err.is_body() || err.is_decode() {
        return true;
    }
    (err.is_connect() || err.is_request()) && !is_loopback_url(url)
}

fn non_success_response_error(resp: reqwest::Response, url: &str) -> ThkError {
    let status = resp.status();
    match resp.error_for_status() {
        Err(err) => ThkError::Network(err),
        Ok(_) => ThkError::InvalidInput(format!("Unexpected HTTP status {status} for {url}")),
    }
}

pub fn is_transient_fs_lock_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::WouldBlock
    ) || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

pub async fn rename_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    const MAX_ATTEMPTS: usize = 12;
    const RETRY_DELAY: Duration = Duration::from_millis(150);
    let mut attempt = 0;
    loop {
        match fs::rename(src, dst).await {
            Ok(()) => return Ok(()),
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_ATTEMPTS || !is_transient_fs_lock_error(&err) {
                    return Err(err);
                }
                tokio::time::sleep(RETRY_DELAY).await;
            }
        }
    }
}

pub async fn remove_file_with_retry(path: &Path) -> std::io::Result<()> {
    const MAX_ATTEMPTS: usize = 12;
    const RETRY_DELAY: Duration = Duration::from_millis(150);
    let mut attempt = 0;
    loop {
        match fs::remove_file(path).await {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_ATTEMPTS || !is_transient_fs_lock_error(&err) {
                    return Err(err);
                }
                tokio::time::sleep(RETRY_DELAY).await;
            }
        }
    }
}

pub fn rename_with_retry_sync(src: &Path, dst: &Path) -> std::io::Result<()> {
    const MAX_ATTEMPTS: usize = 12;
    const RETRY_DELAY: Duration = Duration::from_millis(150);
    let mut attempt = 0;
    loop {
        match std::fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_ATTEMPTS || !is_transient_fs_lock_error(&err) {
                    return Err(err);
                }
                std::thread::sleep(RETRY_DELAY);
            }
        }
    }
}

pub fn remove_file_with_retry_sync(path: &Path) -> std::io::Result<()> {
    const MAX_ATTEMPTS: usize = 12;
    const RETRY_DELAY: Duration = Duration::from_millis(150);
    let mut attempt = 0;
    loop {
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_ATTEMPTS || !is_transient_fs_lock_error(&err) {
                    return Err(err);
                }
                std::thread::sleep(RETRY_DELAY);
            }
        }
    }
}

fn is_github_rate_limited(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
) -> bool {
    if status != reqwest::StatusCode::FORBIDDEN {
        return false;
    }
    headers
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == "0")
}

fn parse_content_range_total(header_val: &str, expected_start: u64) -> Option<u64> {
    let rest = header_val.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_str, _end_str) = range_part.split_once('-')?;
    if start_str.trim().parse::<u64>().ok()? != expected_start {
        return None;
    }
    total_part.trim().parse::<u64>().ok()
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let val = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let secs: u64 = val.trim().parse().ok()?;
    Some(Duration::from_secs(secs.clamp(1, 30)))
}

pub fn ensure_rustls_crypto_provider() {
    static INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    INIT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

pub fn configure_reqwest_client_builder(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    ensure_rustls_crypto_provider();
    #[cfg(target_os = "android")]
    {
        static ANDROID_TLS_CFG: std::sync::OnceLock<Option<rustls::ClientConfig>> =
            std::sync::OnceLock::new();
        if let Some(tls_cfg) = ANDROID_TLS_CFG.get_or_init(|| {
            let mut root_store = rustls::RootCertStore::empty();
            root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
            let cfg_builder = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?;
            let mut tls_cfg = cfg_builder
                .with_root_certificates(root_store)
                .with_no_client_auth();
            tls_cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            Some(tls_cfg)
        }) {
            return builder.tls_backend_preconfigured(tls_cfg.clone());
        }
    }
    builder
}

impl DownloadManager {
    pub fn new() -> ThkResult<Self> {
        let client = configure_reqwest_client_builder(
            Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(STREAM_CHUNK_IDLE_TIMEOUT)
                .pool_max_idle_per_host(6)
                .pool_idle_timeout(Duration::from_secs(20)),
        )
        .build()?;
        Ok(Self {
            client,
            max_concurrency: Arc::new(AtomicUsize::new(12)),
        })
    }

    pub fn set_max_concurrency(&self, limit: usize) {
        self.max_concurrency
            .store(limit.clamp(2, 32), Ordering::Relaxed);
    }

    pub fn max_concurrency(&self) -> usize {
        self.max_concurrency.load(Ordering::Relaxed).clamp(2, 32)
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    async fn send_metadata_with_retry(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> ThkResult<reqwest::Response> {
        let mut last_status_err: Option<ThkError> = None;
        for backoff_ms in RETRY_BACKOFFS_MS
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::once(None))
        {
            let mut req = self.client.get(url).timeout(METADATA_REQUEST_TIMEOUT);
            for &(k, v) in headers {
                req = req.header(k, v);
            }
            match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return Ok(resp);
                    }
                    let retry_after = parse_retry_after(resp.headers());
                    let err = non_success_response_error(resp, url);
                    if let Some(ms) = backoff_ms.filter(|_| is_transient_status(status)) {
                        last_status_err = Some(err);
                        let delay = retry_after.unwrap_or_else(|| Duration::from_millis(ms));
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(err);
                }
                Err(err) => {
                    if let Some(ms) =
                        backoff_ms.filter(|_| is_transient_reqwest_error_for_url(&err, url))
                    {
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                        continue;
                    }
                    if err.status().is_none() {
                        if let Some(prev) = last_status_err {
                            return Err(prev);
                        }
                    }
                    return Err(err.into());
                }
            }
        }
        Err(ThkError::InvalidInput(format!(
            "Exhausted retries for {url}"
        )))
    }

    pub async fn get_bytes(&self, url: &str) -> ThkResult<Vec<u8>> {
        const DEFAULT_MAX_BYTES: usize = 32 * 1024 * 1024;
        self.get_bytes_limited(url, DEFAULT_MAX_BYTES).await
    }

    pub async fn get_bytes_limited(&self, url: &str, max_bytes: usize) -> ThkResult<Vec<u8>> {
        let resp = self.send_metadata_with_retry(url, &[]).await?;
        if let Some(cl) = resp.content_length() {
            if cl > max_bytes as u64 {
                return Err(ThkError::InvalidInput(format!(
                    "Response from {url} exceeds {max_bytes} byte limit ({cl} bytes)"
                )));
            }
        }
        let cap = resp
            .content_length()
            .and_then(|c| usize::try_from(c).ok())
            .unwrap_or(0)
            .min(max_bytes);
        let mut out = Vec::with_capacity(cap);
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res?;
            if out.len().saturating_add(chunk.len()) > max_bytes {
                return Err(ThkError::InvalidInput(format!(
                    "Response from {url} exceeded {max_bytes} byte limit while streaming"
                )));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    pub async fn get_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> ThkResult<T> {
        let resp = self.send_metadata_with_retry(url, &[]).await?;
        Ok(resp.json::<T>().await?)
    }

    pub async fn get_json_with_headers<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> ThkResult<T> {
        let resp = self.send_metadata_with_retry(url, headers).await?;
        Ok(resp.json::<T>().await?)
    }

    pub async fn get_json_conditional<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        if_none_match: Option<&str>,
    ) -> ThkResult<ConditionalJsonResponse<T>> {
        let mut last_status_err: Option<ThkError> = None;
        for backoff_ms in RETRY_BACKOFFS_MS
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::once(None))
        {
            let mut req = self.client.get(url).timeout(METADATA_REQUEST_TIMEOUT);
            for &(k, v) in headers {
                req = req.header(k, v);
            }
            if let Some(etag) = if_none_match.map(str::trim).filter(|e| !e.is_empty()) {
                req = req.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status == reqwest::StatusCode::NOT_MODIFIED {
                        return Ok(ConditionalJsonResponse::NotModified);
                    }
                    if is_github_rate_limited(status, resp.headers()) {
                        return Err(ThkError::InvalidInput(
                            "GitHub API rate limit exceeded; please retry later.".into(),
                        ));
                    }
                    if status.is_success() {
                        let etag = resp
                            .headers()
                            .get(reqwest::header::ETAG)
                            .and_then(|v| v.to_str().ok())
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        let data = resp.json::<T>().await?;
                        return Ok(ConditionalJsonResponse::Modified { data, etag });
                    }
                    let retry_after = parse_retry_after(resp.headers());
                    let err = non_success_response_error(resp, url);
                    if let Some(ms) = backoff_ms.filter(|_| is_transient_status(status)) {
                        last_status_err = Some(err);
                        let delay = retry_after.unwrap_or_else(|| Duration::from_millis(ms));
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(err);
                }
                Err(err) => {
                    if let Some(ms) =
                        backoff_ms.filter(|_| is_transient_reqwest_error_for_url(&err, url))
                    {
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                        continue;
                    }
                    if err.status().is_none() {
                        if let Some(prev) = last_status_err {
                            return Err(prev);
                        }
                    }
                    return Err(err.into());
                }
            }
        }
        Err(ThkError::InvalidInput(format!(
            "Exhausted retries for {url}"
        )))
    }

    pub async fn needs_download(task: &DownloadTask) -> bool {
        if task.force_overwrite {
            return true;
        }
        let Ok(meta) = fs::metadata(&task.dest).await else {
            return true;
        };
        if meta.len() == 0 {
            return true;
        }
        if let Some(expected_len) = task.expected_size {
            if meta.len() != expected_len {
                return true;
            }
        }
        if task.expected_sha1.is_some()
            || task.expected_sha256.is_some()
            || task.expected_sha512.is_some()
        {
            let dest_clone = task.dest.clone();
            let sha1_opt = task.expected_sha1.clone();
            let sha256_opt = task.expected_sha256.clone();
            let sha512_opt = task.expected_sha512.clone();
            let verified = tokio::task::spawn_blocking(move || -> ThkResult<()> {
                if let Some(ref sha1_hex) = sha1_opt {
                    crate::hash::verify_file_sha1(&dest_clone, sha1_hex)?;
                }
                if let Some(ref sha256_hex) = sha256_opt {
                    crate::hash::verify_file_sha256(&dest_clone, sha256_hex)?;
                }
                if let Some(ref sha512_hex) = sha512_opt {
                    crate::hash::verify_file_sha512(&dest_clone, sha512_hex)?;
                }
                Ok(())
            })
            .await;
            return !matches!(verified, Ok(Ok(())));
        }
        false
    }

    pub async fn download_single<F>(
        &self,
        task: &DownloadTask,
        cancel: Option<&CancellationToken>,
        mut on_chunk: F,
    ) -> ThkResult<u64>
    where
        F: FnMut(u64, u64, u64),
    {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(ThkError::Cancelled);
        }
        if !Self::needs_download(task).await {
            let len = fs::metadata(&task.dest).await.map(|m| m.len()).unwrap_or(0);
            on_chunk(0, len, len);
            return Ok(len);
        }

        let mut candidate_urls = Vec::with_capacity(1 + task.fallback_urls.len());
        candidate_urls.push(task.url.as_str());
        for fb in &task.fallback_urls {
            candidate_urls.push(fb.as_str());
        }

        let mut last_err = None;
        for url in candidate_urls {
            match self
                .download_from_url(url, task, cancel, &mut on_chunk)
                .await
            {
                Ok(written) => return Ok(written),
                Err(ThkError::Cancelled) => return Err(ThkError::Cancelled),
                Err(err) => last_err = Some(err),
            }
        }

        Err(last_err.unwrap_or_else(|| ThkError::InvalidInput("No download URL provided".into())))
    }

    async fn download_from_url<F>(
        &self,
        url: &str,
        task: &DownloadTask,
        cancel: Option<&CancellationToken>,
        on_chunk: &mut F,
    ) -> ThkResult<u64>
    where
        F: FnMut(u64, u64, u64),
    {
        let cancellation = cancel.cloned().unwrap_or_default();
        let tmp_path = temp_part_path(&task.dest);
        let mut last_status_err: Option<ThkError> = None;

        for backoff_ms in RETRY_BACKOFFS_MS
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::once(None))
        {
            if cancellation.is_cancelled() {
                let _ = fs::remove_file(&tmp_path).await;
                return Err(ThkError::Cancelled);
            }
            match self
                .download_from_url_once(url, task, &tmp_path, &cancellation, on_chunk)
                .await
            {
                Ok((written, _)) => return Ok(written),
                Err((ThkError::Cancelled, _)) => {
                    let _ = fs::remove_file(&tmp_path).await;
                    return Err(ThkError::Cancelled);
                }
                Err((err, retry_hint)) => {
                    let retryable = retry_hint.is_some()
                        || matches!(&err, ThkError::Network(net_err) if is_transient_reqwest_error_for_url(net_err, url));
                    if let ThkError::Network(ref net_err) = err {
                        if net_err.status().is_some() {
                            last_status_err = Some(ThkError::InvalidInput(net_err.to_string()));
                        }
                    }
                    if let Some(ms) = backoff_ms.filter(|_| retryable) {
                        let delay = retry_hint.unwrap_or_else(|| Duration::from_millis(ms));
                        if let ThkError::Network(ref net_err) = err {
                            if net_err.status().is_some() {
                                last_status_err = Some(err);
                            }
                        }
                        tokio::select! {
                            biased;
                            _ = cancellation.cancelled() => {
                                let _ = fs::remove_file(&tmp_path).await;
                                return Err(ThkError::Cancelled);
                            }
                            _ = tokio::time::sleep(delay) => continue,
                        }
                    }
                    let _ = fs::remove_file(&tmp_path).await;
                    if let ThkError::Network(ref net_err) = err {
                        if net_err.status().is_none() {
                            if let Some(prev) = last_status_err {
                                return Err(prev);
                            }
                        }
                    }
                    return Err(err);
                }
            }
        }
        let _ = fs::remove_file(&tmp_path).await;
        Err(last_status_err.unwrap_or_else(|| {
            ThkError::InvalidInput(format!("Download exhausted retries for '{}'", task.label))
        }))
    }

    async fn download_from_url_once<F>(
        &self,
        url: &str,
        task: &DownloadTask,
        tmp_path: &Path,
        cancellation: &CancellationToken,
        on_chunk: &mut F,
    ) -> Result<(u64, Option<Duration>), (ThkError, Option<Duration>)>
    where
        F: FnMut(u64, u64, u64),
    {
        if let Some(parent) = task.dest.parent() {
            fs::create_dir_all(parent)
                .await
                .map_err(|e| (ThkError::from(e), None))?;
        }

        let existing_len = fs::metadata(tmp_path).await.map(|m| m.len()).unwrap_or(0);
        let attempt_resume = existing_len > 0
            && task
                .expected_size
                .is_none_or(|expected| existing_len < expected);

        let mut req = self.client.get(url);
        if attempt_resume {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
        }

        let raw_resp = tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err((ThkError::Cancelled, None)),
            response = req.send() => response.map_err(|e| (ThkError::from(e), None))?,
        };
        let status = raw_resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && attempt_resume {
            let _ = fs::remove_file(tmp_path).await;
            on_chunk(0, 0, task.expected_size.unwrap_or(0));
            return Err((
                ThkError::InvalidInput(format!(
                    "Range reset required while resuming '{}'",
                    task.label
                )),
                Some(Duration::from_millis(50)),
            ));
        }
        if !status.is_success() {
            let retry_after = parse_retry_after(raw_resp.headers());
            let err = non_success_response_error(raw_resp, url);
            return Err((err, retry_after));
        }

        let declared_content_len = raw_resp.content_length();

        let resumed_total = if attempt_resume && status == reqwest::StatusCode::PARTIAL_CONTENT {
            raw_resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| parse_content_range_total(v, existing_len))
        } else {
            None
        };
        if status == reqwest::StatusCode::PARTIAL_CONTENT
            && (!attempt_resume || resumed_total.is_none())
        {
            let _ = fs::remove_file(tmp_path).await;
            on_chunk(0, 0, task.expected_size.unwrap_or(0));
            return Err((
                ThkError::InvalidInput(format!(
                    "Invalid or missing Content-Range on 206 Partial Content for '{}'; restarting clean download",
                    task.label
                )),
                Some(Duration::from_millis(200)),
            ));
        }
        if let (Some(expected), Some(server_total)) = (task.expected_size, resumed_total) {
            if expected != server_total {
                let _ = fs::remove_file(tmp_path).await;
                on_chunk(0, 0, expected);
                return Err((
                    ThkError::InvalidInput(format!(
                        "Content-Range total {server_total} mismatches expected {expected} for '{}'",
                        task.label
                    )),
                    Some(Duration::from_millis(200)),
                ));
            }
        }
        let resumed = attempt_resume
            && status == reqwest::StatusCode::PARTIAL_CONTENT
            && resumed_total.is_some();

        let resp = raw_resp;
        let total = if resumed {
            resumed_total
                .or_else(|| resp.content_length().map(|rem| existing_len + rem))
                .or(task.expected_size)
                .unwrap_or(0)
        } else {
            resp.content_length().or(task.expected_size).unwrap_or(0)
        };

        let mut file = if resumed {
            fs::OpenOptions::new()
                .append(true)
                .open(tmp_path)
                .await
                .map_err(|e| (ThkError::from(e), None))?
        } else {
            if existing_len > 0 {
                on_chunk(0, 0, total);
            }
            File::create(tmp_path)
                .await
                .map_err(|e| (ThkError::from(e), None))?
        };
        let mut stream = resp.bytes_stream();
        let mut sha1_hasher = (!resumed)
            .then(|| task.expected_sha1.as_ref().map(|_| Sha1::new()))
            .flatten();
        let mut sha256_hasher = (!resumed)
            .then(|| task.expected_sha256.as_ref().map(|_| Sha256::new()))
            .flatten();
        let mut sha512_hasher = (!resumed)
            .then(|| task.expected_sha512.as_ref().map(|_| Sha512::new()))
            .flatten();
        let mut downloaded = if resumed { existing_len } else { 0u64 };
        if resumed {
            on_chunk(0, downloaded, total);
        }

        let write_res: Result<(), (ThkError, Option<Duration>)> = async {
            loop {
                let chunk_res = tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => return Err((ThkError::Cancelled, None)),
                    timed = tokio::time::timeout(STREAM_CHUNK_IDLE_TIMEOUT, stream.next()) => {
                        match timed {
                            Ok(Some(chunk)) => chunk,
                            Ok(None) => break,
                            Err(_) => return Err((
                                ThkError::InvalidInput(format!(
                                    "Stream stalled while downloading '{}'",
                                    task.label
                                )),
                                Some(Duration::from_millis(RETRY_BACKOFFS_MS[0])),
                            )),
                        }
                    }
                };
                let chunk = chunk_res.map_err(|e| {
                    let retry_hint = if e.is_body() || e.is_decode() || e.is_timeout() {
                        Some(Duration::from_millis(RETRY_BACKOFFS_MS[0]))
                    } else {
                        None
                    };
                    (ThkError::from(e), retry_hint)
                })?;
                file.write_all(&chunk)
                    .await
                    .map_err(|e| (ThkError::from(e), None))?;
                if let Some(ref mut h) = sha1_hasher {
                    h.update(&chunk);
                }
                if let Some(ref mut h) = sha256_hasher {
                    h.update(&chunk);
                }
                if let Some(ref mut h) = sha512_hasher {
                    h.update(&chunk);
                }
                let delta = chunk.len() as u64;
                downloaded += delta;
                on_chunk(delta, downloaded, total);
            }
            file.flush().await.map_err(|e| (ThkError::from(e), None))?;
            file.sync_all()
                .await
                .map_err(|e| (ThkError::from(e), None))?;
            Ok(())
        }
        .await;

        drop(file);
        if let Err(err) = write_res {
            if matches!(err.0, ThkError::Cancelled) {
                let _ = fs::remove_file(tmp_path).await;
            }
            return Err(err);
        }

        if let Some(expected) = task.expected_size.or(resumed_total) {
            if downloaded != expected {
                let server_total_matches_expected = if resumed {
                    resumed_total == Some(expected)
                        || declared_content_len.is_none_or(|rem| existing_len + rem == expected)
                } else {
                    declared_content_len.is_none_or(|cl| cl == expected)
                };
                if downloaded > 0 && downloaded < expected && server_total_matches_expected {
                    return Err((
                        ThkError::InvalidInput(format!(
                            "Truncated stream for '{}': received {downloaded} of {expected} bytes",
                            task.label
                        )),
                        Some(Duration::from_millis(500)),
                    ));
                }
                let _ = fs::remove_file(tmp_path).await;
                return Err((
                    ThkError::InvalidInput(format!(
                        "Download size mismatch for '{}': expected {expected} bytes, received {downloaded}",
                        task.label
                    )),
                    None,
                ));
            }
        }

        if resumed {
            let verify_path = tmp_path.to_path_buf();
            let exp_sha1 = task.expected_sha1.clone();
            let exp_sha256 = task.expected_sha256.clone();
            let exp_sha512 = task.expected_sha512.clone();
            let label = task.label.clone();
            let hash_res = tokio::task::spawn_blocking(move || -> ThkResult<()> {
                if let Some(expected) = exp_sha1 {
                    let actual = crate::hash::sha1_file(&verify_path)?;
                    if !actual.eq_ignore_ascii_case(expected.trim()) {
                        return Err(ThkError::HashMismatch {
                            file: label,
                            expected: expected.trim().to_ascii_lowercase(),
                            actual,
                        });
                    }
                }
                if let Some(expected) = exp_sha256 {
                    let actual = crate::hash::sha256_file(&verify_path)?;
                    if !actual.eq_ignore_ascii_case(expected.trim()) {
                        return Err(ThkError::HashMismatch {
                            file: label,
                            expected: expected.trim().to_ascii_lowercase(),
                            actual,
                        });
                    }
                }
                if let Some(expected) = exp_sha512 {
                    let actual = crate::hash::sha512_file(&verify_path)?;
                    if !actual.eq_ignore_ascii_case(expected.trim()) {
                        return Err(ThkError::HashMismatch {
                            file: label,
                            expected: expected.trim().to_ascii_lowercase(),
                            actual,
                        });
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| (ThkError::InvalidInput(e.to_string()), None))?;
            if let Err(err) = hash_res {
                let _ = fs::remove_file(tmp_path).await;
                return Err((err, None));
            }
        } else {
            if let (Some(expected), Some(hasher)) = (&task.expected_sha1, sha1_hasher) {
                let actual = hex::encode(hasher.finalize());
                if !actual.eq_ignore_ascii_case(expected.trim()) {
                    let _ = fs::remove_file(tmp_path).await;
                    return Err((
                        ThkError::HashMismatch {
                            file: task.label.clone(),
                            expected: expected.trim().to_ascii_lowercase(),
                            actual,
                        },
                        None,
                    ));
                }
            }

            if let (Some(expected), Some(hasher)) = (&task.expected_sha256, sha256_hasher) {
                let actual = hex::encode(hasher.finalize());
                if !actual.eq_ignore_ascii_case(expected.trim()) {
                    let _ = fs::remove_file(tmp_path).await;
                    return Err((
                        ThkError::HashMismatch {
                            file: task.label.clone(),
                            expected: expected.trim().to_ascii_lowercase(),
                            actual,
                        },
                        None,
                    ));
                }
            }

            if let (Some(expected), Some(hasher)) = (&task.expected_sha512, sha512_hasher) {
                let actual = hex::encode(hasher.finalize());
                if !actual.eq_ignore_ascii_case(expected.trim()) {
                    let _ = fs::remove_file(tmp_path).await;
                    return Err((
                        ThkError::HashMismatch {
                            file: task.label.clone(),
                            expected: expected.trim().to_ascii_lowercase(),
                            actual,
                        },
                        None,
                    ));
                }
            }
        }

        if cancellation.is_cancelled() {
            let _ = fs::remove_file(tmp_path).await;
            return Err((ThkError::Cancelled, None));
        }
        if let Err(err) = rename_with_retry(tmp_path, &task.dest).await {
            let _ = fs::remove_file(tmp_path).await;
            return Err((err.into(), None));
        }
        Ok((downloaded, None))
    }

    pub async fn download_batch<F>(
        &self,
        phase: &str,
        tasks: Vec<DownloadTask>,
        concurrency: usize,
        cancel: Option<CancellationToken>,
        on_progress: F,
    ) -> ThkResult<()>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        let total_files = tasks.len();
        if total_files == 0 {
            return Ok(());
        }

        let total_bytes_est: u64 = tasks.iter().filter_map(|t| t.expected_size).sum();
        let total_bytes_atomic = Arc::new(AtomicU64::new(total_bytes_est));
        let completed_files = Arc::new(AtomicUsize::new(0));
        let downloaded_bytes = Arc::new(AtomicU64::new(0));
        let meter = Arc::new(SpeedMeter::new());
        let last_emit = Arc::new(Mutex::new((
            Instant::now()
                .checked_sub(Duration::from_secs(1))
                .unwrap_or_else(Instant::now),
            0u64,
        )));
        let phase_str = phase.to_string();
        let cb = Arc::new(on_progress);
        let worker_limit = concurrency
            .max(1)
            .min(self.max_concurrency())
            .min(total_files);
        let batch_cancel = cancel.unwrap_or_default().child_token();
        let _cancel_guard = batch_cancel.clone().drop_guard();

        let mut downloads = futures_util::stream::iter(tasks.into_iter().map(|task| {
            let mgr = self.clone();
            let total_est = Arc::clone(&total_bytes_atomic);
            let completed = Arc::clone(&completed_files);
            let dl_bytes = Arc::clone(&downloaded_bytes);
            let meter = Arc::clone(&meter);
            let last_emit = Arc::clone(&last_emit);
            let cb = Arc::clone(&cb);
            let phase_name = phase_str.clone();
            let cancel_tok = batch_cancel.clone();

            async move {
                let label = task.label.clone();
                let mut prev_file_dl = 0u64;
                let mut dynamic_total_added = task.expected_size.is_some();
                let mut emitted_first_chunk = false;
                let res = mgr
                    .download_single(&task, Some(&cancel_tok), |delta, file_dl, file_tot| {
                        if !dynamic_total_added && file_tot > 0 {
                            total_est.fetch_add(file_tot, Ordering::Relaxed);
                            dynamic_total_added = true;
                        }
                        let cur_bytes = if file_dl >= prev_file_dl {
                            let added = file_dl - prev_file_dl;
                            prev_file_dl = file_dl;
                            if added > 0 {
                                dl_bytes.fetch_add(added, Ordering::Relaxed) + added
                            } else {
                                dl_bytes.load(Ordering::Relaxed)
                            }
                        } else {
                            let rewound = prev_file_dl - file_dl;
                            prev_file_dl = file_dl;
                            loop {
                                let cur = dl_bytes.load(Ordering::Relaxed);
                                let next = cur.saturating_sub(rewound);
                                if dl_bytes
                                    .compare_exchange_weak(
                                        cur,
                                        next,
                                        Ordering::Relaxed,
                                        Ordering::Relaxed,
                                    )
                                    .is_ok()
                                {
                                    break next;
                                }
                            }
                        };

                        if delta > 0 {
                            let speed = meter.record_delta(delta);
                            let force_first = !emitted_first_chunk;
                            emitted_first_chunk = true;
                            let should_emit = {
                                let mut guard = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                                guard.1 = guard.1.saturating_add(delta);
                                let now = Instant::now();
                                if force_first
                                    || now.duration_since(guard.0) >= Duration::from_millis(80)
                                    || guard.1 >= 262_144
                                {
                                    guard.0 = now;
                                    guard.1 = 0;
                                    true
                                } else {
                                    false
                                }
                            };
                            if should_emit {
                                let done = completed.load(Ordering::Relaxed);
                                let cur_total = total_est.load(Ordering::Relaxed);
                                let pct = if cur_total > 0 {
                                    ((cur_bytes as f64 / cur_total as f64) * 100.0).min(99.9) as f32
                                } else {
                                    ((done as f32 / total_files as f32) * 100.0).min(99.9)
                                };
                                cb(DownloadProgress {
                                    phase: phase_name.clone(),
                                    message: label.clone(),
                                    completed_files: done,
                                    total_files,
                                    downloaded_bytes: cur_bytes,
                                    total_bytes: cur_total,
                                    bytes_per_sec: speed,
                                    percent: pct,
                                });
                            }
                        }
                    })
                    .await?;

                let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                let cur_bytes = dl_bytes.load(Ordering::Relaxed);
                let cur_total = total_est.load(Ordering::Relaxed);
                let speed = meter.record_delta(0);
                let pct = (done as f32 / total_files as f32) * 100.0;
                cb(DownloadProgress {
                    phase: phase_name,
                    message: task.label,
                    completed_files: done,
                    total_files,
                    downloaded_bytes: cur_bytes.max(res),
                    total_bytes: cur_total.max(res),
                    bytes_per_sec: speed,
                    percent: pct,
                });
                Ok::<(), ThkError>(())
            }
        }))
        .buffer_unordered(worker_limit);
        let mut first_error = None;
        // Drain cancelled workers so open files are closed and partial downloads are removed.
        while let Some(result) = downloads.next().await {
            if let Err(error) = result {
                if first_error.is_none() {
                    first_error = Some(error);
                    batch_cancel.cancel();
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

fn temp_part_path(dest: &Path) -> PathBuf {
    let fname = dest
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "download".to_string());
    dest.with_file_name(format!(".{fname}.{}.part", Uuid::new_v4().simple()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn batch_failure_or_cancellation_drains_stalled_workers_and_keeps_existing_files() {
        for cancel_batch in [false, true] {
            let root = std::env::temp_dir().join(format!("thk-batch-{}", Uuid::new_v4()));
            fs::create_dir_all(&root).await.unwrap();
            let stalled = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let failing = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut tasks = Vec::new();
            for (name, address) in [
                ("stalled.jar", stalled.local_addr().unwrap()),
                ("failing.jar", failing.local_addr().unwrap()),
            ] {
                let dest = root.join(name);
                fs::write(&dest, b"existing").await.unwrap();
                let mut task = DownloadTask::new(format!("http://{address}/test"), dest);
                task.expected_size = Some(100);
                tasks.push(task);
            }
            let chunk_received = Arc::new(tokio::sync::Notify::new());
            let signal = Arc::clone(&chunk_received);
            let parent = CancellationToken::new();
            let server_cancel = parent.clone();
            let (release, hold) = tokio::sync::oneshot::channel::<()>();
            let stalled_server = tokio::spawn(async move {
                let (mut socket, _) = stalled.accept().await.unwrap();
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).await.unwrap() > 0);
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nx")
                    .await
                    .unwrap();
                let _ = hold.await;
            });
            let failing_server = tokio::spawn(async move {
                let (mut socket, _) = failing.accept().await.unwrap();
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).await.unwrap() > 0);
                chunk_received.notified().await;
                if cancel_batch {
                    server_cancel.cancel();
                } else {
                    socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                }
            });
            let manager = DownloadManager::new().unwrap();
            let result = tokio::time::timeout(
                Duration::from_secs(3),
                manager.download_batch("Test", tasks, 2, Some(parent.clone()), move |progress| {
                    if progress.message == "stalled.jar" && progress.downloaded_bytes > 0 {
                        signal.notify_one();
                    }
                }),
            )
            .await
            .unwrap();
            if cancel_batch {
                assert!(matches!(result, Err(ThkError::Cancelled)));
            } else {
                assert!(matches!(result, Err(ThkError::Network(error))
                    if error.status() == Some(reqwest::StatusCode::SERVICE_UNAVAILABLE)));
            }
            assert_eq!(parent.is_cancelled(), cancel_batch);
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
            for name in ["stalled.jar", "failing.jar"] {
                assert_eq!(fs::read(root.join(name)).await.unwrap(), b"existing");
            }
            release.send(()).unwrap();
            stalled_server.await.unwrap();
            failing_server.await.unwrap();
            fs::remove_dir_all(root).await.unwrap();
        }
    }

    #[tokio::test]
    async fn successful_download_replaces_existing_file_without_leaving_partials() {
        let root = std::env::temp_dir().join(format!("thk-replace-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let dest = root.join("artifact.jar");
        fs::write(&dest, b"old").await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/artifact", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nnew")
                .await
                .unwrap();
        });
        let mut task = DownloadTask::new(url, dest.clone());
        task.expected_sha1 = Some("c2a6b03f190dfb2b4aa91f8af8d477a9bc3401dc".into());
        task.expected_size = Some(3);
        DownloadManager::new()
            .unwrap()
            .download_single(&task, None, |_, _, _| {})
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(fs::read(&dest).await.unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).await.unwrap();
    }

    #[tokio::test]
    async fn size_mismatch_preserves_existing_file_and_removes_partial_download() {
        let root = std::env::temp_dir().join(format!("thk-download-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let dest = root.join("artifact.jar");
        fs::write(&dest, b"existing").await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/artifact", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nnew")
                .await
                .unwrap();
        });
        let mut task = DownloadTask::new(url, dest.clone());
        task.expected_size = Some(10);
        let result = DownloadManager::new()
            .unwrap()
            .download_single(&task, None, |_, _, _| {})
            .await;
        assert!(result.is_err());
        assert_eq!(fs::read(&dest).await.unwrap(), b"existing");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        server.await.unwrap();
        fs::remove_dir_all(root).await.unwrap();
    }

    #[tokio::test]
    async fn cancellation_interrupts_stalled_body_and_cleans_partial_file() {
        let root = std::env::temp_dir().join(format!("thk-download-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/artifact", listener.local_addr().unwrap());
        let cancel = CancellationToken::new();
        let cancel_on_chunk = cancel.clone();
        let (release, hold) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nx")
                .await
                .unwrap();
            let _ = hold.await;
        });
        let task = DownloadTask::new(url, root.join("artifact.jar"));
        let manager = DownloadManager::new().unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            manager.download_single(&task, Some(&cancel), move |_, _, _| {
                cancel_on_chunk.cancel()
            }),
        )
        .await
        .unwrap();
        assert!(matches!(result, Err(ThkError::Cancelled)));
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        release.send(()).unwrap();
        server.await.unwrap();
        fs::remove_dir_all(root).await.unwrap();
    }

    #[tokio::test]
    async fn transient_429_and_503_recover_via_retry_and_force_overwrite_works() {
        let root = std::env::temp_dir().join(format!("thk-retry-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let dest = root.join("plugin.jar");
        fs::write(&dest, b"stale-unhashed").await.unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/plugin.jar", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for response in [
                b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice(),
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice(),
                b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nupdated".as_slice(),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut req = [0u8; 2048];
                let _ = socket.read(&mut req).await.unwrap();
                socket.write_all(response).await.unwrap();
            }
        });

        let mut task = DownloadTask::new(url, dest.clone());
        assert!(!DownloadManager::needs_download(&task).await);
        task.force_overwrite = true;
        assert!(DownloadManager::needs_download(&task).await);

        let written = DownloadManager::new()
            .unwrap()
            .download_single(&task, None, |_, _, _| {})
            .await
            .unwrap();
        assert_eq!(written, 7);
        assert_eq!(fs::read(&dest).await.unwrap(), b"updated");
        server.await.unwrap();
        fs::remove_dir_all(root).await.unwrap();
    }

    #[tokio::test]
    async fn range_resume_and_conditional_etag_work_without_double_counting() {
        let root = std::env::temp_dir().join(format!("thk-resume-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let dest = root.join("update.bin");
        let payload = b"0123456789abcdef";
        let expected_sha256 = hex::encode(Sha256::digest(payload));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}/update.bin");
        let server = tokio::spawn(async move {
            // Attempt 1: send first 6 bytes then close mid-stream (incomplete body)
            let (mut s1, _) = listener.accept().await.unwrap();
            let mut req1 = [0u8; 2048];
            let _ = s1.read(&mut req1).await.unwrap();
            s1.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n012345",
            )
            .await
            .unwrap();
            drop(s1);

            // Attempt 2: expect Range: bytes=6- and respond 206 Partial Content with tail
            let (mut s2, _) = listener.accept().await.unwrap();
            let mut req2 = [0u8; 2048];
            let n2 = s2.read(&mut req2).await.unwrap();
            let req2_txt = String::from_utf8_lossy(&req2[..n2]).to_ascii_lowercase();
            assert!(
                req2_txt.contains("range: bytes=6-"),
                "expected Range resume header, got: {req2_txt}"
            );
            s2.write_all(
                b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 6-15/16\r\nContent-Length: 10\r\nConnection: close\r\n\r\n6789abcdef",
            )
            .await
            .unwrap();
            drop(s2);

            // Conditional JSON test: 200 with ETag, then 304 Not Modified on If-None-Match
            let (mut s3, _) = listener.accept().await.unwrap();
            let mut req3 = [0u8; 2048];
            let _ = s3.read(&mut req3).await.unwrap();
            s3.write_all(
                b"HTTP/1.1 200 OK\r\nETag: \"v18-etag\"\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
            )
            .await
            .unwrap();
            drop(s3);

            let (mut s4, _) = listener.accept().await.unwrap();
            let mut req4 = [0u8; 2048];
            let n4 = s4.read(&mut req4).await.unwrap();
            let req4_txt = String::from_utf8_lossy(&req4[..n4]).to_ascii_lowercase();
            assert!(req4_txt.contains("if-none-match: \"v18-etag\""));
            s4.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });

        let mut task = DownloadTask::new(url, dest.clone());
        task.expected_sha256 = Some(expected_sha256);
        let mgr = DownloadManager::new().unwrap();
        let max_seen_bytes = Arc::new(AtomicU64::new(0));
        let max_seen_total = Arc::new(AtomicU64::new(0));
        let bytes_probe = Arc::clone(&max_seen_bytes);
        let total_probe = Arc::clone(&max_seen_total);
        mgr.download_batch("app-update", vec![task], 1, None, move |p| {
            bytes_probe.fetch_max(p.downloaded_bytes, Ordering::Relaxed);
            total_probe.fetch_max(p.total_bytes, Ordering::Relaxed);
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&dest).await.unwrap(), payload);
        assert_eq!(max_seen_bytes.load(Ordering::Relaxed), 16);
        assert_eq!(max_seen_total.load(Ordering::Relaxed), 16);

        let api_url = format!("http://{addr}/releases");
        let first: ConditionalJsonResponse<Vec<serde_json::Value>> =
            mgr.get_json_conditional(&api_url, &[], None).await.unwrap();
        let etag = match first {
            ConditionalJsonResponse::Modified { data, etag } => {
                assert!(data.is_empty());
                etag.expect("expected ETag header")
            }
            ConditionalJsonResponse::NotModified => panic!("expected Modified on first fetch"),
        };
        let second: ConditionalJsonResponse<Vec<serde_json::Value>> = mgr
            .get_json_conditional(&api_url, &[], Some(&etag))
            .await
            .unwrap();
        assert!(matches!(second, ConditionalJsonResponse::NotModified));

        server.await.unwrap();
        fs::remove_dir_all(root).await.unwrap();
    }

    #[tokio::test]
    async fn needs_download_verifies_sha256_even_when_sha1_matches_and_3xx_never_panics() {
        let root = std::env::temp_dir().join(format!("thk-dualhash-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let dest = root.join("dual.bin");
        let payload = b"dual-hash-payload";
        fs::write(&dest, payload).await.unwrap();

        let valid_sha1 = hex::encode(Sha1::digest(payload));
        let valid_sha256 = hex::encode(Sha256::digest(payload));

        let mut task = DownloadTask::new("http://127.0.0.1:9/unused", dest.clone());
        task.expected_sha1 = Some(valid_sha1.clone());
        task.expected_sha256 = Some(valid_sha256);
        assert!(!DownloadManager::needs_download(&task).await);

        task.expected_sha256 =
            Some("0000000000000000000000000000000000000000000000000000000000000000".into());
        assert!(DownloadManager::needs_download(&task).await);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/unhandled-3xx", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 1024];
            let _ = socket.read(&mut req).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 300 Multiple Choices\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });
        let mgr = DownloadManager::new().unwrap();
        let err = mgr.get_bytes(&url).await.unwrap_err();
        assert!(err.to_string().contains("300"));
        server.await.unwrap();
        fs::remove_dir_all(root).await.unwrap();
    }

    #[tokio::test]
    async fn partial_content_without_valid_content_range_resets_instead_of_corrupting() {
        let root = std::env::temp_dir().join(format!("thk-bad206-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).await.unwrap();
        let dest = root.join("asset.bin");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/asset.bin", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut s0, _) = listener.accept().await.unwrap();
            let mut req0 = [0u8; 1024];
            let _ = s0.read(&mut req0).await.unwrap();
            s0.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n012345",
            )
            .await
            .unwrap();
            drop(s0);

            let (mut s1, _) = listener.accept().await.unwrap();
            let mut req1 = [0u8; 1024];
            let n1 = s1.read(&mut req1).await.unwrap();
            assert!(String::from_utf8_lossy(&req1[..n1])
                .to_ascii_lowercase()
                .contains("range: bytes=6-"));
            s1.write_all(
                b"HTTP/1.1 206 Partial Content\r\nContent-Length: 10\r\nConnection: close\r\n\r\n6789abcdef",
            )
            .await
            .unwrap();
            drop(s1);

            let (mut s2, _) = listener.accept().await.unwrap();
            let mut req2 = [0u8; 1024];
            let n2 = s2.read(&mut req2).await.unwrap();
            assert!(!String::from_utf8_lossy(&req2[..n2])
                .to_ascii_lowercase()
                .contains("range:"));
            s2.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n0123456789abcdef",
            )
            .await
            .unwrap();
        });

        let meter = SpeedMeter::new();
        for _ in 0..200 {
            let _ = meter.record_delta(16_384);
        }
        assert!(meter.record_delta(0) > 0);
        assert!(meter.state.lock().unwrap().buckets.len() <= 40);

        let task = DownloadTask::new(url, dest.clone());
        let mgr = DownloadManager::new().unwrap();
        mgr.download_batch("recover-206", vec![task], 1, None, |_| {})
            .await
            .unwrap();
        assert_eq!(fs::read(&dest).await.unwrap(), b"0123456789abcdef");

        server.await.unwrap();
        fs::remove_dir_all(root).await.unwrap();
    }
}

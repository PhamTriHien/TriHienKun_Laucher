use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use thk_core::models::DownloadProgress;
use thk_core::{
    ConditionalJsonResponse, DownloadManager, DownloadTask, SafePath, ThkError, ThkResult,
};

#[derive(Debug, Clone)]
pub struct VerifiedUpdate {
    pub version: String,
    pub path: PathBuf,
    sha256: String,
}

#[cfg(test)]
impl VerifiedUpdate {
    pub(crate) fn for_test(path: PathBuf, sha256: impl Into<String>) -> Self {
        Self {
            version: String::new(),
            path,
            sha256: sha256.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckCache {
    pub repo: String,
    pub current_version: String,
    pub etag: Option<String>,
    pub outcome: UpdateCheckOutcome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub release_notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub sha256: Option<String>,
    pub sha256sums_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UpdateCheckOutcome {
    Available(UpdateReleaseInfo),
    UpToDate,
    NoPublishedReleases,
}

#[derive(Deserialize)]
struct GithubLatestRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubReleaseAsset>,
}

#[derive(Deserialize)]
struct GithubReleaseAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

const GITHUB_API_HEADERS: [(&str, &str); 2] = [
    ("Accept", "application/vnd.github+json"),
    ("X-GitHub-Api-Version", "2022-11-28"),
];

pub async fn check_latest_release_cached(
    downloader: &DownloadManager,
    github_repo: &str,
    current_version: &str,
    cache: Option<&UpdateCheckCache>,
) -> ThkResult<(UpdateCheckOutcome, Option<UpdateCheckCache>)> {
    let repo = github_repo.trim().trim_matches('/');
    if repo.is_empty() || !repo.contains('/') {
        return Err(ThkError::InvalidInput(
            "Invalid GitHub repository slug (expected owner/repo)".into(),
        ));
    }

    let matching_cache =
        cache.filter(|c| c.repo.eq_ignore_ascii_case(repo) && c.current_version == current_version);
    let if_none_match = matching_cache.and_then(|c| c.etag.as_deref());

    let api_url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let api_response = match downloader
        .get_json_conditional::<Vec<GithubLatestRelease>>(
            &api_url,
            &GITHUB_API_HEADERS,
            if_none_match,
        )
        .await
    {
        Ok(resp) => resp,
        Err(err) if is_github_api_rate_limit_error(&err) => {
            return match check_latest_release_via_html_redirect(downloader, repo, current_version)
                .await
            {
                Ok(outcome) => Ok((
                    outcome.clone(),
                    Some(UpdateCheckCache {
                        repo: repo.to_string(),
                        current_version: current_version.to_string(),
                        etag: None,
                        outcome,
                    }),
                )),
                Err(_) => Err(err),
            };
        }
        Err(err) => return Err(err),
    };

    match api_response {
        ConditionalJsonResponse::NotModified => {
            if let Some(cached) = matching_cache {
                return Ok((cached.outcome.clone(), Some(cached.clone())));
            }
            let releases: Vec<GithubLatestRelease> = downloader
                .get_json_with_headers(&api_url, &GITHUB_API_HEADERS)
                .await?;
            let outcome = parse_releases_list(releases, current_version)?;
            Ok((
                outcome.clone(),
                Some(UpdateCheckCache {
                    repo: repo.to_string(),
                    current_version: current_version.to_string(),
                    etag: None,
                    outcome,
                }),
            ))
        }
        ConditionalJsonResponse::Modified {
            data: releases,
            etag,
        } => {
            let outcome = parse_releases_list(releases, current_version)?;
            Ok((
                outcome.clone(),
                Some(UpdateCheckCache {
                    repo: repo.to_string(),
                    current_version: current_version.to_string(),
                    etag,
                    outcome,
                }),
            ))
        }
    }
}

fn is_github_api_rate_limit_error(err: &ThkError) -> bool {
    match err {
        ThkError::InvalidInput(msg) => msg.contains("GitHub API rate limit"),
        ThkError::Network(net_err) => net_err
            .status()
            .is_some_and(|s| matches!(s.as_u16(), 403 | 429)),
        _ => false,
    }
}

fn parse_tag_from_release_redirect_url(final_url: &str) -> Option<String> {
    let without_frag = final_url.split(['?', '#']).next().unwrap_or(final_url);
    let (_, after_marker) = without_frag.split_once("/releases/tag/")?;
    let raw_tag = after_marker.trim_matches('/');
    if raw_tag.is_empty() || raw_tag.contains('/') {
        return None;
    }
    Some(raw_tag.replace("%2B", "+").replace("%2b", "+"))
}

async fn check_latest_release_via_html_redirect(
    downloader: &DownloadManager,
    repo: &str,
    current_version: &str,
) -> ThkResult<UpdateCheckOutcome> {
    semver::Version::parse(current_version).map_err(|error| {
        ThkError::InvalidInput(format!(
            "Invalid update version '{current_version}': {error}"
        ))
    })?;

    let latest_url = format!("https://github.com/{repo}/releases/latest");
    let resp = downloader
        .client()
        .get(&latest_url)
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(UpdateCheckOutcome::NoPublishedReleases);
    }
    if !resp.status().is_success() {
        return Err(ThkError::InvalidInput(format!(
            "GitHub release redirect check returned HTTP {}",
            resp.status()
        )));
    }

    let final_url = resp.url().as_str().to_string();
    let Some(tag_name) = parse_tag_from_release_redirect_url(&final_url) else {
        let stripped = final_url
            .split(['?', '#'])
            .next()
            .unwrap_or(&final_url)
            .trim_end_matches('/');
        if stripped.ends_with("/releases") {
            return Ok(UpdateCheckOutcome::NoPublishedReleases);
        }
        return Err(ThkError::InvalidInput(
            "Unable to determine latest release tag from GitHub redirect".into(),
        ));
    };

    let clean_remote = tag_name.trim().trim_start_matches(['v', 'V']);
    semver::Version::parse(clean_remote).map_err(|error| {
        ThkError::InvalidInput(format!("Invalid update version '{clean_remote}': {error}"))
    })?;
    if !is_newer_semver(clean_remote, current_version) {
        return Ok(UpdateCheckOutcome::UpToDate);
    }

    let asset_name = expected_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
        .ok_or_else(|| {
            ThkError::InvalidInput(format!(
                "Release {tag_name} has no update artifact for {} / {}",
                std::env::consts::OS,
                std::env::consts::ARCH,
            ))
        })?;
    let sums_url = format!("https://github.com/{repo}/releases/download/{tag_name}/SHA256SUMS.txt");
    let sums_bytes = downloader.get_bytes(&sums_url).await?;
    let sums_text = String::from_utf8_lossy(&sums_bytes);
    let sha256 = extract_sha256_for_asset(&sums_text, asset_name).ok_or_else(|| {
        ThkError::InvalidInput(format!(
            "Asset '{asset_name}' not listed in SHA256SUMS.txt for {tag_name}"
        ))
    })?;

    Ok(UpdateCheckOutcome::Available(UpdateReleaseInfo {
        version: clean_remote.to_string(),
        tag_name: tag_name.clone(),
        html_url: format!("https://github.com/{repo}/releases/tag/{tag_name}"),
        release_notes: String::new(),
        asset_name: asset_name.to_string(),
        asset_url: format!("https://github.com/{repo}/releases/download/{tag_name}/{asset_name}"),
        asset_size: 0,
        sha256: Some(sha256),
        sha256sums_url: Some(sums_url),
    }))
}

fn parse_releases_list(
    releases: Vec<GithubLatestRelease>,
    current_version: &str,
) -> ThkResult<UpdateCheckOutcome> {
    let local_ver = semver::Version::parse(current_version).map_err(|error| {
        ThkError::InvalidInput(format!(
            "Invalid update version '{current_version}': {error}"
        ))
    })?;

    let stable: Vec<GithubLatestRelease> = releases
        .into_iter()
        .filter(|rel| !rel.draft && !rel.prerelease)
        .collect();
    if stable.is_empty() {
        return Ok(UpdateCheckOutcome::NoPublishedReleases);
    }

    let mut parsed_valid: Vec<(semver::Version, GithubLatestRelease)> = Vec::new();
    let mut first_invalid: Option<GithubLatestRelease> = None;
    for rel in stable {
        let clean_remote = rel.tag_name.trim().trim_start_matches(['v', 'V']);
        match semver::Version::parse(clean_remote) {
            Ok(ver) => parsed_valid.push((ver, rel)),
            Err(_) => {
                if first_invalid.is_none() {
                    first_invalid = Some(rel);
                }
            }
        }
    }

    if parsed_valid.is_empty() {
        let bad = first_invalid.expect("stable list was non-empty");
        let _ = parse_latest_release(bad, current_version)?;
        return Ok(UpdateCheckOutcome::NoPublishedReleases);
    }

    parsed_valid.sort_by(|(a, _), (b, _)| b.cmp_precedence(a));
    if !parsed_valid[0].0.cmp_precedence(&local_ver).is_gt() {
        return Ok(UpdateCheckOutcome::UpToDate);
    }

    let mut first_newer_err: Option<ThkError> = None;
    let mut saw_missing_platform_asset = false;
    for (ver, rel) in parsed_valid {
        if !ver.cmp_precedence(&local_ver).is_gt() {
            break;
        }
        match parse_latest_release(rel, current_version) {
            Ok(Some(info)) => return Ok(UpdateCheckOutcome::Available(info)),
            Ok(None) => break,
            Err(err) if err.to_string().contains("has no update artifact for ") => {
                saw_missing_platform_asset = true;
            }
            Err(err) => {
                if first_newer_err.is_none() {
                    first_newer_err = Some(err);
                }
            }
        }
    }

    match first_newer_err {
        Some(err) => Err(err),
        None if saw_missing_platform_asset => Ok(UpdateCheckOutcome::UpToDate),
        None => Ok(UpdateCheckOutcome::UpToDate),
    }
}

fn select_sums_url(assets: &[GithubReleaseAsset], target_asset_name: &str) -> Option<String> {
    if let Some(found) = assets.iter().find(|a| {
        let low = a.name.to_ascii_lowercase();
        low == "sha256sums.txt" || low == "sha256sums"
    }) {
        return Some(found.browser_download_url.clone());
    }
    let exact_sidecar = format!("{}.sha256", target_asset_name.to_ascii_lowercase());
    if let Some(found) = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase() == exact_sidecar)
    {
        return Some(found.browser_download_url.clone());
    }
    assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".sha256"))
        .map(|a| a.browser_download_url.clone())
}

fn parse_latest_release(
    rel: GithubLatestRelease,
    current_version: &str,
) -> ThkResult<Option<UpdateReleaseInfo>> {
    let clean_remote = rel.tag_name.trim().trim_start_matches(['v', 'V']);
    for version in [clean_remote, current_version] {
        semver::Version::parse(version).map_err(|error| {
            ThkError::InvalidInput(format!("Invalid update version '{version}': {error}"))
        })?;
    }
    if !is_newer_semver(clean_remote, current_version) {
        return Ok(None);
    }

    let target_asset = select_platform_asset(&rel.assets).ok_or_else(|| {
        ThkError::InvalidInput(format!(
            "Release {} has no update artifact for {} / {}",
            rel.tag_name,
            std::env::consts::OS,
            std::env::consts::ARCH,
        ))
    })?;

    let sums_url = select_sums_url(&rel.assets, &target_asset.name);

    let inline_sha256 = target_asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_string);

    Ok(Some(UpdateReleaseInfo {
        version: clean_remote.to_string(),
        tag_name: rel.tag_name,
        html_url: rel.html_url,
        release_notes: rel.body.unwrap_or_default(),
        asset_name: target_asset.name.clone(),
        asset_url: target_asset.browser_download_url.clone(),
        asset_size: target_asset.size,
        sha256: inline_sha256,
        sha256sums_url: sums_url,
    }))
}

pub async fn download_verified_update<F>(
    downloader: &DownloadManager,
    release: &UpdateReleaseInfo,
    updates_dir: &Path,
    cancel: Option<tokio_util::sync::CancellationToken>,
    on_progress: F,
) -> ThkResult<VerifiedUpdate>
where
    F: Fn(DownloadProgress) + Send + Sync + 'static,
{
    let expected_sha256 = if let Some(ref h) = release.sha256 {
        h.clone()
    } else if let Some(ref sums_url) = release.sha256sums_url {
        let bytes = downloader.get_bytes(sums_url).await?;
        let text = String::from_utf8_lossy(&bytes);
        extract_sha256_for_asset(&text, &release.asset_name).ok_or_else(|| {
            ThkError::InvalidInput(format!(
                "Asset '{}' not listed in SHA256SUMS.txt",
                release.asset_name
            ))
        })?
    } else {
        return Err(ThkError::InvalidInput(
            "Refusing unverified update: release provides neither asset SHA-256 digest nor SHA256SUMS.txt"
                .into(),
        ));
    };

    tokio::fs::create_dir_all(updates_dir).await?;
    let clean_name = SafePath::validate_single_name(&release.asset_name)?;
    let dest_path = SafePath::resolve_child(updates_dir, clean_name)?;

    let mut task = DownloadTask::new(release.asset_url.clone(), dest_path.clone());
    task.expected_sha256 = Some(expected_sha256.clone());
    if release.asset_size > 0 {
        task.expected_size = Some(release.asset_size);
    }

    downloader
        .download_batch("app-update", vec![task], 1, cancel, on_progress)
        .await?;
    Ok(VerifiedUpdate {
        version: release.version.clone(),
        path: dest_path,
        sha256: expected_sha256,
    })
}

pub fn extract_sha256_for_asset(sums_content: &str, asset_name: &str) -> Option<String> {
    for line in sums_content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((hash, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let file_part = rest
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./")
            .trim_start_matches(".\\");
        if file_part.eq_ignore_ascii_case(asset_name) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn is_newer_semver(remote: &str, local: &str) -> bool {
    match (
        semver::Version::parse(remote),
        semver::Version::parse(local),
    ) {
        (Ok(remote), Ok(local)) => remote.cmp_precedence(&local).is_gt(),
        _ => false,
    }
}

fn expected_asset_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("trihienkun-laucher-windows-x64.exe"),
        ("linux", "x86_64") => Some("trihienkun-laucher-linux-x64"),
        ("linux", "aarch64") => Some("trihienkun-laucher-linux-arm64"),
        ("macos", "x86_64") => Some("trihienkun-laucher-macos-x64"),
        ("macos", "aarch64") => Some("trihienkun-laucher-macos-arm64"),
        ("android", "aarch64") => Some("trihienkun-laucher-android-arm64.apk"),
        _ => None,
    }
}

fn select_platform_asset(assets: &[GithubReleaseAsset]) -> Option<&GithubReleaseAsset> {
    let expected = expected_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)?;
    assets.iter().find(|asset| asset.name == expected)
}

#[cfg(any(windows, test))]
pub(crate) fn format_windows_elevated_update_command(
    ps_exe: &Path,
    script_path: &Path,
    config_path: &Path,
) -> String {
    let esc_ps = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let esc_arg = |p: &Path| p.to_string_lossy().replace('"', "\\\"").replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'; Start-Process -FilePath '{}' -Verb RunAs -WindowStyle Hidden -ArgumentList @('-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File','\"{}\"','-ConfigPath','\"{}\"')",
        esc_ps(ps_exe),
        esc_arg(script_path),
        esc_arg(config_path),
    )
}

pub fn apply_downloaded_update(update: &VerifiedUpdate) -> ThkResult<bool> {
    let update_file = &update.path;
    if !update_file.is_file() {
        return Err(ThkError::InvalidInput(
            "Verified update file is missing on disk.".into(),
        ));
    }
    if !thk_core::hash::sha256_file(update_file)?.eq_ignore_ascii_case(&update.sha256) {
        return Err(ThkError::InvalidInput(
            "Update SHA-256 changed after download; download it again.".into(),
        ));
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let file_name_low = update_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_portable_exe = file_name_low.ends_with(".exe")
            && !file_name_low.contains("setup")
            && !file_name_low.contains("installer");

        if is_portable_exe {
            let current_exe = std::env::current_exe()?;
            let current_canon = current_exe
                .canonicalize()
                .unwrap_or_else(|_| current_exe.clone());
            let source_canon = update_file
                .canonicalize()
                .unwrap_or_else(|_| update_file.to_path_buf());
            if current_canon != source_canon {
                let exe_dir = current_canon.parent().ok_or_else(|| {
                    ThkError::InvalidInput("Executable directory is missing.".into())
                })?;
                let needs_elevation = match probe_directory_writable(exe_dir) {
                    Ok(()) => false,
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => true,
                    Err(err) => {
                        return Err(ThkError::InvalidInput(format!(
                            "Update directory is not writable ({}): {err}",
                            exe_dir.display()
                        )));
                    }
                };
                let script_dir = update_file.parent().unwrap_or_else(|| Path::new("."));
                let (script_path, config_path) =
                    prepare_windows_update(update, &current_exe, script_dir, std::process::id())?;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let ps_exe = resolve_windows_powershell();
                if needs_elevation {
                    let mut cfg: WindowsUpdateConfig =
                        serde_json::from_slice(&std::fs::read(&config_path)?)?;
                    cfg.skip_relaunch = true;
                    let dest_for_relaunch = cfg.destination.clone();
                    std::fs::write(&config_path, serde_json::to_vec(&cfg)?)?;
                    let elevate_cmd =
                        format_windows_elevated_update_command(&ps_exe, &script_path, &config_path);
                    let esc_ps = |p: &Path| p.to_string_lossy().replace('\'', "''");
                    let wrapper_cmd = format!(
                        "$ErrorActionPreference = 'Stop'; $p = {elevate_cmd} -Wait -PassThru; if ($p.ExitCode -eq 0) {{ Start-Process -FilePath '{}' -WorkingDirectory '{}' }} else {{ exit $p.ExitCode }}",
                        esc_ps(&dest_for_relaunch),
                        esc_ps(dest_for_relaunch.parent().unwrap_or_else(|| Path::new(".")))
                    );
                    let _ = std::process::Command::new(&ps_exe)
                        .env_remove("PSModulePath")
                        .args([
                            "-NoProfile",
                            "-NonInteractive",
                            "-ExecutionPolicy",
                            "Bypass",
                            "-WindowStyle",
                            "Hidden",
                            "-Command",
                            &wrapper_cmd,
                        ])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn()
                        .map_err(|e| {
                            if let Some(job_dir) = script_path.parent() {
                                let _ = std::fs::remove_dir_all(job_dir);
                            }
                            ThkError::Process(format!(
                                "Failed to request Administrator permission for update: {e}"
                            ))
                        })?;
                    return Ok(true);
                }

                let error_log = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(config_path.with_extension("stderr.log"))?;

                std::process::Command::new(ps_exe)
                    .env_remove("PSModulePath")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-WindowStyle",
                        "Hidden",
                        "-File",
                    ])
                    .arg(&script_path)
                    .arg("-ConfigPath")
                    .arg(&config_path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(error_log)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| {
                        ThkError::Process(format!("Failed to launch update helper: {e}"))
                    })?;
                return Ok(true);
            } else {
                return Err(ThkError::InvalidInput(
                    "Update source is the running executable.".into(),
                ));
            }
        }
    }

    #[cfg(all(unix, not(target_os = "android")))]
    {
        use std::os::unix::fs::PermissionsExt;

        let file_name_low = update_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_portable_bin = !file_name_low.ends_with(".dmg")
            && !file_name_low.ends_with(".pkg")
            && !file_name_low.ends_with(".deb")
            && !file_name_low.ends_with(".rpm")
            && !file_name_low.ends_with(".tar.gz");

        if is_portable_bin {
            std::fs::set_permissions(update_file, std::fs::Permissions::from_mode(0o755))?;
            let current_exe = std::env::current_exe()?.canonicalize()?;
            let source_canon = update_file
                .canonicalize()
                .unwrap_or_else(|_| update_file.to_path_buf());
            if current_exe == source_canon {
                return Err(ThkError::InvalidInput(
                    "Update source is the running executable.".into(),
                ));
            }
            let parent = current_exe
                .parent()
                .ok_or_else(|| ThkError::InvalidInput("Executable directory is missing.".into()))?;
            ensure_directory_writable(parent)?;

            let id = uuid::Uuid::new_v4();
            let name = current_exe
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let staged = parent.join(format!(".{name}.{id}.staged"));
            let backup = parent.join(format!(".{name}.{id}.backup"));

            std::fs::copy(&source_canon, &staged)?;
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
            if !thk_core::hash::sha256_file(&staged)?.eq_ignore_ascii_case(&update.sha256) {
                let _ = std::fs::remove_file(&staged);
                return Err(ThkError::InvalidInput(
                    "Staged update SHA-256 verification failed.".into(),
                ));
            }

            if std::fs::hard_link(&current_exe, &backup).is_err() {
                std::fs::copy(&current_exe, &backup)?;
            }
            if let Err(err) = std::fs::rename(&staged, &current_exe) {
                let _ = std::fs::remove_file(&staged);
                let _ = std::fs::remove_file(&backup);
                return Err(ThkError::Process(format!(
                    "Cannot replace executable in {}: {err}",
                    parent.display()
                )));
            }

            crate::release_single_instance_lock();
            match std::process::Command::new(&current_exe)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                Ok(_) => {
                    let _ = std::fs::remove_file(update_file);
                    let _ = std::fs::remove_file(&backup);
                    return Ok(true);
                }
                Err(err) => {
                    let _ = std::fs::rename(&backup, &current_exe);
                    return Err(ThkError::Process(format!(
                        "Updated binary failed to start and was restored: {err}"
                    )));
                }
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        open::that(update_file)
            .map_err(|e| ThkError::Process(format!("Failed to launch update package: {e}")))?;
        Ok(false)
    }
    #[cfg(target_os = "android")]
    {
        let canonical_apk = update_file
            .canonicalize()
            .unwrap_or_else(|_| update_file.to_path_buf());
        thk_core::android_bridge_send_cmd(&serde_json::json!({
            "op": "install_apk",
            "apk_path": canonical_apk.to_string_lossy(),
        }))?;
        Ok(false)
    }
}

pub fn format_release_notes_plain(raw: &str) -> String {
    let mut lines = Vec::new();
    let mut prev_blank = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        let after_heading = if let Some(rest) = trimmed.strip_prefix('#') {
            let rest = rest.trim_start_matches('#');
            if rest.starts_with(char::is_whitespace) || rest.is_empty() {
                rest.trim()
            } else {
                trimmed
            }
        } else {
            trimmed
        };
        let normalized_bullet = after_heading
            .strip_prefix("* ")
            .or_else(|| after_heading.strip_prefix("- "))
            .map(|rest| format!("• {rest}"))
            .unwrap_or_else(|| after_heading.to_string());
        let unwrapped_links = unwrap_markdown_links(&normalized_bullet);
        let cleaned = unwrapped_links
            .replace("**", "")
            .replace("__", "")
            .replace('`', "");
        if cleaned.is_empty() {
            if !prev_blank && !lines.is_empty() {
                lines.push(String::new());
            }
            prev_blank = true;
        } else {
            prev_blank = false;
            lines.push(cleaned);
        }
    }
    lines.join("\n").trim().to_string()
}

fn unwrap_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open_br) = rest.find('[') {
        out.push_str(&rest[..open_br]);
        let after_open = &rest[open_br + 1..];
        let Some(close_br) = after_open.find("](") else {
            out.push('[');
            rest = after_open;
            continue;
        };
        let label = &after_open[..close_br];
        let after_mid = &after_open[close_br + 2..];
        let Some(close_paren) = after_mid.find(')') else {
            out.push('[');
            rest = after_open;
            continue;
        };
        let url = after_mid[..close_paren].trim();
        if url.starts_with("http://") || url.starts_with("https://") {
            if label.trim().is_empty() || label.trim() == url {
                out.push_str(url);
            } else {
                out.push_str(label.trim());
                out.push_str(" (");
                out.push_str(url);
                out.push(')');
            }
            rest = &after_mid[close_paren + 1..];
        } else {
            out.push('[');
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

pub fn cleanup_stale_update_cache(updates_dir: &Path, current_exe: Option<&Path>) {
    if !updates_dir.is_dir() {
        return;
    }
    let has_active_lock = current_exe
        .and_then(|exe| {
            let parent = exe.parent()?;
            let name = exe.file_name()?.to_str()?;
            Some(parent.join(format!(".{name}.update-lock")).exists())
        })
        .unwrap_or(false);
    if has_active_lock {
        return;
    }

    let now = SystemTime::now();
    let Ok(entries) = std::fs::read_dir(updates_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let age = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|mt| now.duration_since(mt).ok())
            .unwrap_or(Duration::ZERO);
        if path.is_dir() && name.starts_with("apply-") && age >= Duration::from_secs(24 * 3600) {
            let _ = std::fs::remove_dir_all(&path);
        } else if path.is_file() && name.ends_with(".part") && age >= Duration::from_secs(3600) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(not(target_os = "android"))]
fn probe_directory_writable(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(format!(
        ".thk-write-probe-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    drop(file);
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(all(unix, not(target_os = "android")))]
fn ensure_directory_writable(dir: &Path) -> ThkResult<()> {
    probe_directory_writable(dir).map_err(|err| {
        ThkError::InvalidInput(format!(
            "Update directory is not writable ({}): {err}",
            dir.display()
        ))
    })
}

#[cfg(windows)]
fn resolve_windows_powershell() -> PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let full = PathBuf::from(root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if full.is_file() {
            return full;
        }
    }
    PathBuf::from("powershell.exe")
}

#[cfg(windows)]
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(local) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(local)
    } else {
        path.to_path_buf()
    }
}

#[cfg(windows)]
#[derive(Serialize, Deserialize)]
struct WindowsUpdateConfig {
    parent_id: u32,
    source: PathBuf,
    destination: PathBuf,
    staged: PathBuf,
    backup: PathBuf,
    failed: PathBuf,
    lock: PathBuf,
    sha256: String,
    #[serde(default)]
    skip_relaunch: bool,
}

#[cfg(windows)]
fn prepare_windows_update(
    update: &VerifiedUpdate,
    destination: &Path,
    script_dir: &Path,
    parent_id: u32,
) -> ThkResult<(PathBuf, PathBuf)> {
    let destination = strip_verbatim_prefix(&destination.canonicalize()?);
    let source = strip_verbatim_prefix(&update.path.canonicalize()?);
    if source == destination {
        return Err(ThkError::InvalidInput(
            "Update source is the running executable.".into(),
        ));
    }
    let id = uuid::Uuid::new_v4();
    let parent = destination
        .parent()
        .ok_or_else(|| ThkError::InvalidInput("Executable directory is missing.".into()))?;
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let config = WindowsUpdateConfig {
        parent_id,
        source,
        staged: parent.join(format!(".{name}.{id}.staged")),
        backup: parent.join(format!(".{name}.{id}.backup")),
        failed: parent.join(format!(".{name}.{id}.failed")),
        lock: parent.join(format!(".{name}.update-lock")),
        destination,
        sha256: update.sha256.clone(),
        skip_relaunch: false,
    };
    let job_dir = script_dir.join(format!("apply-{id}"));
    std::fs::create_dir(&job_dir)?;
    let script_path = job_dir.join("apply_update.ps1");
    let config_path = job_dir.join("config.json");
    std::fs::write(&script_path, include_str!("apply_update.ps1"))?;
    std::fs::write(&config_path, serde_json::to_vec(&config)?)?;
    Ok((script_path, config_path))
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod helper_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_release_metadata_is_not_reported_as_latest_version() {
        // Synthetic metadata tests classification, not GitHub availability.
        let release = |tag: &str| GithubLatestRelease {
            tag_name: tag.into(),
            html_url: String::new(),
            draft: false,
            prerelease: false,
            body: None,
            assets: Vec::new(),
        };
        assert!(parse_latest_release(release("v2.invalid.0"), "1.0.0")
            .unwrap_err()
            .to_string()
            .contains("Invalid update version"));
        assert!(parse_latest_release(release("v2.0.0"), "invalid")
            .unwrap_err()
            .to_string()
            .contains("Invalid update version"));
        assert!(parse_latest_release(release("v2.0.0"), "1.0.0")
            .unwrap_err()
            .to_string()
            .contains("no update artifact"));
        assert!(parse_latest_release(release("v1.0.0"), "1.0.0")
            .unwrap()
            .is_none());
        assert!(parse_latest_release(release("v0.9.0"), "1.0.0")
            .unwrap()
            .is_none());
    }

    #[test]
    fn empty_or_prerelease_only_repo_reports_no_published_releases() {
        assert!(matches!(
            parse_releases_list(Vec::new(), "1.0.0").unwrap(),
            UpdateCheckOutcome::NoPublishedReleases
        ));

        let unpublished = vec![
            GithubLatestRelease {
                tag_name: "v2.0.0-rc.1".into(),
                html_url: String::new(),
                draft: false,
                prerelease: true,
                body: None,
                assets: Vec::new(),
            },
            GithubLatestRelease {
                tag_name: "v2.0.0".into(),
                html_url: String::new(),
                draft: true,
                prerelease: false,
                body: None,
                assets: Vec::new(),
            },
        ];
        assert!(matches!(
            parse_releases_list(unpublished, "1.0.0").unwrap(),
            UpdateCheckOutcome::NoPublishedReleases
        ));

        let mut with_stable = vec![GithubLatestRelease {
            tag_name: "v2.0.0-beta.1".into(),
            html_url: String::new(),
            draft: false,
            prerelease: true,
            body: None,
            assets: Vec::new(),
        }];
        with_stable.push(GithubLatestRelease {
            tag_name: "v1.0.0".into(),
            html_url: String::new(),
            draft: false,
            prerelease: false,
            body: None,
            assets: Vec::new(),
        });
        assert!(matches!(
            parse_releases_list(with_stable, "1.0.0").unwrap(),
            UpdateCheckOutcome::UpToDate
        ));
    }

    #[test]
    fn version_precedence_is_strict_semver() {
        assert!(is_newer_semver("1.0.0", "1.0.0-rc.1"));
        assert!(is_newer_semver("1.0.0-rc.10", "1.0.0-rc.2"));
        assert!(!is_newer_semver("1.0.0+build.2", "1.0.0+build.1"));
        assert!(!is_newer_semver("2.invalid.0", "1.0.0"));
        assert!(!is_newer_semver("2.0.0", "invalid"));
        assert_eq!(
            parse_tag_from_release_redirect_url(
                "https://github.com/PhamTriHien/TriHienKun_Laucher/releases/tag/v1.0.28?foo=1"
            ),
            Some("v1.0.28".to_string())
        );
        assert_eq!(
            parse_tag_from_release_redirect_url(
                "https://github.com/PhamTriHien/TriHienKun_Laucher/releases"
            ),
            None
        );
    }

    #[test]
    fn update_asset_never_falls_back_to_another_architecture() {
        let assets = [
            "other-windows-arm64.exe",
            "other-macos-aarch64",
            "other-linux-x64",
            "setup.exe",
        ]
        .map(|name| GithubReleaseAsset {
            name: name.into(),
            browser_download_url: String::new(),
            size: 0,
            digest: None,
        });
        assert!(select_platform_asset(&assets).is_none());
        assert_eq!(
            expected_asset_name_for("linux", "aarch64"),
            Some("trihienkun-laucher-linux-arm64")
        );
        assert_eq!(expected_asset_name_for("windows", "aarch64"), None);
    }

    #[test]
    fn release_notes_formatter_strips_markdown_markers_without_breaking_urls() {
        let raw = "## What's Changed\n* Fix **Android** update (`v1.0.7`)\n**Full Changelog**: https://github.com/PhamTriHien/TriHienKun_Laucher/compare/v1.0.6...v1.0.7";
        let formatted = format_release_notes_plain(raw);
        assert_eq!(
            formatted,
            "What's Changed\n• Fix Android update (v1.0.7)\nFull Changelog: https://github.com/PhamTriHien/TriHienKun_Laucher/compare/v1.0.6...v1.0.7"
        );

        let md_dash = "- [Release v1.0.18](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/tag/v1.0.18)\n\n\n- Second item";
        let formatted_dash = format_release_notes_plain(md_dash);
        assert_eq!(
            formatted_dash,
            "• Release v1.0.18 (https://github.com/PhamTriHien/TriHienKun_Laucher/releases/tag/v1.0.18)\n\n• Second item"
        );
    }

    #[test]
    fn releases_list_picks_highest_semver_and_prefers_sha256sums_over_other_sidecars() {
        let Some(expected_asset) =
            expected_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
        else {
            return;
        };
        let releases = vec![
            GithubLatestRelease {
                tag_name: "v1.0.9".into(),
                html_url: "https://example.invalid/v1.0.9".into(),
                draft: false,
                prerelease: false,
                body: None,
                assets: vec![GithubReleaseAsset {
                    name: expected_asset.into(),
                    browser_download_url: "https://example.invalid/old".into(),
                    size: 100,
                    digest: None,
                }],
            },
            GithubLatestRelease {
                tag_name: "v1.0.18".into(),
                html_url: "https://example.invalid/v1.0.18".into(),
                draft: false,
                prerelease: false,
                body: Some("- Faster updates".into()),
                assets: vec![
                    GithubReleaseAsset {
                        name: "unrelated-linux.sha256".into(),
                        browser_download_url: "https://example.invalid/wrong.sha256".into(),
                        size: 64,
                        digest: None,
                    },
                    GithubReleaseAsset {
                        name: expected_asset.into(),
                        browser_download_url: "https://example.invalid/new".into(),
                        size: 200,
                        digest: None,
                    },
                    GithubReleaseAsset {
                        name: "SHA256SUMS.txt".into(),
                        browser_download_url: "https://example.invalid/SHA256SUMS.txt".into(),
                        size: 256,
                        digest: None,
                    },
                ],
            },
        ];

        let outcome = parse_releases_list(releases, "1.0.17").unwrap();
        let UpdateCheckOutcome::Available(info) = outcome else {
            panic!("expected Available(v1.0.18)");
        };
        assert_eq!(info.version, "1.0.18");
        assert_eq!(
            info.sha256sums_url.as_deref(),
            Some("https://example.invalid/SHA256SUMS.txt")
        );

        let sums = format!("{}  ./{}\n", "a".repeat(64), expected_asset);
        assert_eq!(
            extract_sha256_for_asset(&sums, expected_asset).as_deref(),
            Some("a".repeat(64).as_str())
        );

        #[cfg(windows)]
        {
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"\\?\C:\Apps\Launcher.exe")),
                PathBuf::from(r"C:\Apps\Launcher.exe")
            );
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\Launcher.exe")),
                PathBuf::from(r"\\server\share\Launcher.exe")
            );
        }
    }
}

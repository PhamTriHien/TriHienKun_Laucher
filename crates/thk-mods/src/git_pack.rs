use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use thk_core::archive::extract_zip_cancellable_filtered;
use thk_core::hash::sha256_file;
use thk_core::models::{
    ContentKind, DownloadProgress, InstalledContentRecord, LoaderType, ProviderSource,
};
use thk_core::{
    remove_file_with_retry, DownloadManager, DownloadTask, SafePath, ThkError, ThkResult,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const DEFAULT_GIT_MODPACK_REPO: &str = "https://github.com/PhamTriHien/TriHienKun_Modpack";
pub const DEFAULT_GIT_MODPACK_BRANCH: &str = "trihienkun-modpack";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitModpackSide {
    Both,
    Client,
    Server,
}

impl GitModpackSide {
    pub fn matches_target(self, target: GitModpackTargetSide) -> bool {
        matches!(
            (self, target),
            (Self::Both, _)
                | (Self::Client, GitModpackTargetSide::Client)
                | (Self::Server, GitModpackTargetSide::Server)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitModpackTargetSide {
    Client,
    Server,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitModpackManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub wave: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub minecraft_version: String,
    pub loader: String,
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub java_version: Option<u32>,
    #[serde(default)]
    pub recommended_client_ram_mb: Option<u32>,
    #[serde(default)]
    pub recommended_server_ram_mb: Option<u32>,
    #[serde(default)]
    pub files: Vec<GitModpackFileEntry>,
    #[serde(default)]
    pub archives: Vec<GitModpackArchiveEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitModpackFileEntry {
    pub path: String,
    pub side: GitModpackSide,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
    pub urls: Vec<String>,
    #[serde(default)]
    pub preserve_if_exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitModpackArchiveEntry {
    pub id: String,
    pub side: GitModpackSide,
    pub extract_to: String,
    pub size: u64,
    pub sha256: String,
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedGitModpackSource {
    pub repo_slug: String,
    pub branch: String,
    pub manifest_url: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitModpackBinding {
    pub repo: String,
    pub branch: String,
    pub manifest_url: String,
    pub side: GitModpackTargetSide,
    pub pack_id: String,
    pub pack_name: String,
    pub installed_wave: String,
    pub installed_version: String,
    #[serde(default)]
    pub installed_mc_version: Option<String>,
    #[serde(default)]
    pub installed_loader: Option<String>,
    #[serde(default)]
    pub installed_loader_version: Option<String>,
    #[serde(default)]
    pub installed_archives: BTreeMap<String, String>,
    #[serde(default)]
    pub installed_archive_files: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub managed_files: BTreeMap<String, String>,
    #[serde(default)]
    pub last_synced_at: i64,
    #[serde(default = "default_true")]
    pub auto_sync_before_launch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitModpackUpdateCheck {
    pub current_wave: String,
    pub remote_wave: String,
    pub current_version: String,
    pub remote_version: String,
    pub added_files: usize,
    pub updated_files: usize,
    pub removed_files: usize,
    pub updated_archives: usize,
    pub has_updates: bool,
    pub checked_at: i64,
}

#[derive(Debug, Clone)]
pub struct GitModpackInstallOutcome {
    pub imported_meta: crate::ImportedPackMetadata,
    pub binding: GitModpackBinding,
    pub downloaded_files: usize,
    pub extracted_archives: usize,
}

#[derive(Debug, Clone)]
pub struct GitModpackSyncSummary {
    pub previous_wave: String,
    pub new_wave: String,
    pub game_version: String,
    pub loader: LoaderType,
    pub loader_version: Option<String>,
    pub downloaded_files: usize,
    pub removed_files: usize,
    pub updated_archives: usize,
    pub skipped_files: usize,
    pub skipped_archives: usize,
    pub binding: GitModpackBinding,
    pub installed_content: Vec<InstalledContentRecord>,
    pub removed_content: Vec<(ContentKind, String)>,
}

#[derive(Deserialize)]
struct GithubRepoMeta {
    default_branch: Option<String>,
}

fn validate_http_url(url: &str) -> ThkResult<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(ThkError::InvalidInput(format!(
            "Invalid modpack URL: '{trimmed}'"
        )));
    }
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if trimmed.starts_with("http://127.0.0.1:")
        || trimmed.starts_with("http://127.0.0.1/")
        || trimmed.starts_with("http://localhost:")
        || trimmed.starts_with("http://localhost/")
    {
        return Ok(());
    }
    Err(ThkError::InvalidInput(format!(
        "Modpack URLs must use HTTPS: '{trimmed}'"
    )))
}

fn validate_branch_name(branch: &str) -> ThkResult<String> {
    let clean = branch.trim().trim_matches('/');
    if clean.is_empty()
        || clean.contains("..")
        || clean.contains('\\')
        || clean.contains('?')
        || clean.contains('#')
        || clean.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(ThkError::InvalidInput(format!(
            "Invalid Git branch name: '{branch}'"
        )));
    }
    Ok(clean.to_string())
}

fn validate_repo_segment(seg: &str, raw: &str) -> ThkResult<String> {
    let clean = seg.trim();
    if clean.is_empty()
        || clean == "."
        || clean == ".."
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains(':')
        || clean
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '?' || c == '#')
    {
        return Err(ThkError::InvalidInput(format!(
            "Invalid Git repository reference: '{raw}'"
        )));
    }
    Ok(clean.to_string())
}

pub fn parse_git_modpack_input(
    repo_or_url: &str,
    branch_override: Option<&str>,
) -> ThkResult<ResolvedGitModpackSource> {
    let raw = repo_or_url.trim();
    if raw.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ThkError::InvalidInput(
            "Please enter a GitHub repository or manifest URL".into(),
        ));
    }
    if raw.contains('\\') || raw.contains("..") {
        return Err(ThkError::InvalidInput(format!(
            "Invalid path sequence in repository reference: '{raw}'"
        )));
    }

    let override_branch = match branch_override.map(str::trim).filter(|b| !b.is_empty()) {
        Some(b) => Some(validate_branch_name(b)?),
        None => None,
    };

    if raw.starts_with("https://") || raw.starts_with("http://") {
        validate_http_url(raw)?;
        let no_frag = raw.split('#').next().unwrap_or(raw);
        let path_part = no_frag.split('?').next().unwrap_or(no_frag);
        if path_part.to_ascii_lowercase().ends_with(".json") {
            let after_scheme = no_frag
                .strip_prefix("https://")
                .or_else(|| no_frag.strip_prefix("http://"))
                .unwrap_or(no_frag);
            let mut slug = after_scheme.to_string();
            if let Some((host, rest)) = after_scheme.split_once('/') {
                if host.eq_ignore_ascii_case("raw.githubusercontent.com") {
                    let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
                    if parts.len() >= 4 {
                        let decoded_branch = urlencoding::decode(parts[2])
                            .map(|c| c.into_owned())
                            .unwrap_or_else(|_| parts[2].to_string());
                        return Ok(ResolvedGitModpackSource {
                            repo_slug: format!("{}/{}", parts[0], parts[1]),
                            branch: override_branch.unwrap_or(decoded_branch),
                            manifest_url: no_frag.to_string(),
                        });
                    }
                }
                slug = format!("{host}/{}", rest.split('?').next().unwrap_or(""));
            }
            return Ok(ResolvedGitModpackSource {
                repo_slug: slug,
                branch: override_branch.unwrap_or_default(),
                manifest_url: no_frag.to_string(),
            });
        }

        let after_scheme = path_part
            .strip_prefix("https://")
            .or_else(|| path_part.strip_prefix("http://"))
            .unwrap_or("");
        let (host, rest) = after_scheme.split_once('/').ok_or_else(|| {
            ThkError::InvalidInput(format!("Incomplete GitHub repository URL: '{raw}'"))
        })?;
        if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("www.github.com")
        {
            return Err(ThkError::InvalidInput(format!(
                "Unsupported Git URL host '{host}'. Use a GitHub repo URL or direct .json manifest URL."
            )));
        }

        let segments: Vec<&str> = rest
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if segments.len() < 2 {
            return Err(ThkError::InvalidInput(format!(
                "GitHub URL must include owner and repository: '{raw}'"
            )));
        }
        let owner = validate_repo_segment(segments[0], raw)?;
        let repo_raw = segments[1].strip_suffix(".git").unwrap_or(segments[1]);
        let repo = validate_repo_segment(repo_raw, raw)?;

        let url_branch = if segments.len() >= 4 && segments[2] == "tree" {
            let joined = segments[3..].join("/");
            let decoded = urlencoding::decode(&joined)
                .map(|c| c.into_owned())
                .unwrap_or(joined);
            Some(validate_branch_name(&decoded)?)
        } else if segments.len() == 2 {
            None
        } else {
            return Err(ThkError::InvalidInput(format!(
                "Unsupported GitHub repository URL path: '{raw}'"
            )));
        };

        let branch = override_branch.or(url_branch).unwrap_or_default();
        let manifest_url = if branch.is_empty() {
            String::new()
        } else {
            format!(
                "https://raw.githubusercontent.com/{owner}/{repo}/{branch}/modpack-manifest.json"
            )
        };
        return Ok(ResolvedGitModpackSource {
            repo_slug: format!("{owner}/{repo}"),
            branch,
            manifest_url,
        });
    }

    let clean = raw.strip_suffix(".git").unwrap_or(raw).trim_matches('/');
    let parts: Vec<&str> = clean.split('/').collect();
    if parts.len() != 2 {
        return Err(ThkError::InvalidInput(format!(
            "Expected 'owner/repo', GitHub URL, or .json manifest URL: '{raw}'"
        )));
    }
    let owner = validate_repo_segment(parts[0], raw)?;
    let repo = validate_repo_segment(parts[1], raw)?;
    let branch = override_branch.unwrap_or_default();
    let manifest_url = if branch.is_empty() {
        String::new()
    } else {
        format!("https://raw.githubusercontent.com/{owner}/{repo}/{branch}/modpack-manifest.json")
    };
    Ok(ResolvedGitModpackSource {
        repo_slug: format!("{owner}/{repo}"),
        branch,
        manifest_url,
    })
}

fn normalize_manifest_rel_path(raw: &str, allow_dot_root: bool) -> ThkResult<String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() {
        if allow_dot_root {
            return Ok(String::new());
        }
        return Err(ThkError::InvalidInput(
            "Manifest entry path must not be empty".into(),
        ));
    }
    if allow_dot_root && trimmed == "." {
        return Ok(String::new());
    }
    if trimmed.ends_with('/') {
        return Err(ThkError::InvalidInput(format!(
            "Manifest entry path must refer to a file or directory without trailing '/': '{raw}'"
        )));
    }
    let anchor = Path::new("thk-manifest-anchor");
    let resolved = SafePath::resolve_child(anchor, &trimmed)?;
    let rel = resolved
        .strip_prefix(anchor)
        .map_err(|_| ThkError::PathTraversal(PathBuf::from(raw)))?;
    let normalized = rel.to_string_lossy().replace('\\', "/");
    if normalized.is_empty() && !allow_dot_root {
        return Err(ThkError::PathTraversal(PathBuf::from(raw)));
    }
    Ok(normalized)
}

pub fn validate_git_modpack_manifest(manifest: &GitModpackManifest) -> ThkResult<()> {
    if manifest.schema_version != 1 {
        return Err(ThkError::InvalidInput(format!(
            "Unsupported modpack manifest schema_version {} (expected 1)",
            manifest.schema_version
        )));
    }
    if manifest.name.trim().is_empty() {
        return Err(ThkError::InvalidInput(
            "Modpack manifest missing name".into(),
        ));
    }
    if manifest.minecraft_version.trim().is_empty() {
        return Err(ThkError::InvalidInput(
            "Modpack manifest missing minecraft_version".into(),
        ));
    }
    SafePath::validate_single_name(&manifest.minecraft_version)?;

    let mut seen_paths = HashSet::with_capacity(manifest.files.len());
    for file in &manifest.files {
        let rel = normalize_manifest_rel_path(&file.path, false)?;
        if !seen_paths.insert(rel.to_ascii_lowercase()) {
            return Err(ThkError::InvalidInput(format!(
                "Duplicate file path in modpack manifest: '{}'",
                file.path
            )));
        }
        if file.urls.is_empty() {
            return Err(ThkError::InvalidInput(format!(
                "Manifest file '{}' has no download URLs",
                file.path
            )));
        }
        for u in &file.urls {
            validate_http_url(u)?;
        }
        if file.sha256.trim().len() != 64
            || !file.sha256.trim().chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(ThkError::InvalidInput(format!(
                "Manifest file '{}' has invalid SHA-256 checksum",
                file.path
            )));
        }
    }

    let mut seen_archives = HashSet::with_capacity(manifest.archives.len());
    for arch in &manifest.archives {
        if arch.id.trim().is_empty() || !seen_archives.insert(arch.id.clone()) {
            return Err(ThkError::InvalidInput(format!(
                "Invalid or duplicate archive id '{}'",
                arch.id
            )));
        }
        normalize_manifest_rel_path(&arch.extract_to, true)?;
        if arch.urls.is_empty() {
            return Err(ThkError::InvalidInput(format!(
                "Manifest archive '{}' has no download URLs",
                arch.id
            )));
        }
        for u in &arch.urls {
            validate_http_url(u)?;
        }
        if arch.sha256.trim().len() != 64
            || !arch.sha256.trim().chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(ThkError::InvalidInput(format!(
                "Manifest archive '{}' has invalid SHA-256 checksum",
                arch.id
            )));
        }
    }

    Ok(())
}

pub async fn fetch_git_modpack_manifest(
    downloader: &DownloadManager,
    repo_or_url: &str,
    branch_override: Option<&str>,
) -> ThkResult<(ResolvedGitModpackSource, GitModpackManifest)> {
    let mut source = parse_git_modpack_input(repo_or_url, branch_override)?;

    let mut auto_detected_branch = false;
    if source.manifest_url.is_empty() {
        auto_detected_branch = true;
        let is_official_pack = source
            .repo_slug
            .eq_ignore_ascii_case("PhamTriHien/TriHienKun_Modpack");
        let fallback_branch = if is_official_pack {
            DEFAULT_GIT_MODPACK_BRANCH
        } else {
            "main"
        };
        let meta_url = format!("https://api.github.com/repos/{}", source.repo_slug);
        let resolved_branch = match downloader
            .get_json_with_headers::<GithubRepoMeta>(
                &meta_url,
                &[("Accept", "application/vnd.github+json")],
            )
            .await
        {
            Ok(meta) => meta
                .default_branch
                .filter(|b| !b.trim().is_empty())
                .unwrap_or_else(|| fallback_branch.to_string()),
            Err(_) => fallback_branch.to_string(),
        };
        let branch = validate_branch_name(&resolved_branch)?;
        source.manifest_url = format!(
            "https://raw.githubusercontent.com/{}/{}/modpack-manifest.json",
            source.repo_slug, branch
        );
        source.branch = branch;
    }

    let manifest: GitModpackManifest = match downloader
        .get_json_with_headers(&source.manifest_url, &[("Cache-Control", "no-cache")])
        .await
    {
        Ok(mf) => mf,
        Err(first_err) if auto_detected_branch && source.branch == "main" => {
            let master_url = format!(
                "https://raw.githubusercontent.com/{}/master/modpack-manifest.json",
                source.repo_slug
            );
            match downloader
                .get_json_with_headers(&master_url, &[("Cache-Control", "no-cache")])
                .await
            {
                Ok(mf) => {
                    source.branch = "master".to_string();
                    source.manifest_url = master_url;
                    mf
                }
                Err(_) => return Err(first_err),
            }
        }
        Err(err) => return Err(err),
    };
    validate_git_modpack_manifest(&manifest)?;
    Ok((source, manifest))
}

pub fn compare_manifest_against_binding(
    binding: &GitModpackBinding,
    manifest: &GitModpackManifest,
) -> ThkResult<GitModpackUpdateCheck> {
    let mut remote_managed_files = BTreeMap::new();
    for entry in &manifest.files {
        if !entry.side.matches_target(binding.side) || entry.preserve_if_exists {
            continue;
        }
        let rel = normalize_manifest_rel_path(&entry.path, false)?;
        remote_managed_files.insert(rel, entry.sha256.trim().to_ascii_lowercase());
    }

    let binding_managed_lower: HashMap<String, &str> = binding
        .managed_files
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.as_str()))
        .collect();
    let mut remote_managed_lower = HashSet::with_capacity(remote_managed_files.len());

    let mut added_files = 0usize;
    let mut updated_files = 0usize;
    for (rel, sha) in &remote_managed_files {
        let key_lower = rel.to_ascii_lowercase();
        remote_managed_lower.insert(key_lower.clone());
        match binding_managed_lower.get(&key_lower) {
            None => added_files += 1,
            Some(prev_sha) if !prev_sha.eq_ignore_ascii_case(sha) => updated_files += 1,
            Some(_) => {}
        }
    }

    let removed_files = binding
        .managed_files
        .keys()
        .filter(|rel| !remote_managed_lower.contains(&rel.to_ascii_lowercase()))
        .count();

    let mut updated_archives = 0usize;
    let mut remote_archive_ids = HashSet::new();
    for arch in &manifest.archives {
        if !arch.side.matches_target(binding.side) {
            continue;
        }
        remote_archive_ids.insert(arch.id.as_str());
        let expected_sha = arch.sha256.trim().to_ascii_lowercase();
        match binding.installed_archives.get(&arch.id) {
            Some(prev) if prev.eq_ignore_ascii_case(&expected_sha) => {}
            _ => updated_archives += 1,
        }
    }
    let removed_archives = binding
        .installed_archives
        .keys()
        .filter(|id| !remote_archive_ids.contains(id.as_str()))
        .count();
    updated_archives += removed_archives;

    let mc_changed = binding
        .installed_mc_version
        .as_deref()
        .is_some_and(|v| v != manifest.minecraft_version);
    let loader_changed = binding
        .installed_loader
        .as_deref()
        .is_some_and(|l| !l.eq_ignore_ascii_case(&manifest.loader));
    let loader_ver_changed = binding.installed_loader_version.is_some()
        && binding.installed_loader_version != manifest.loader_version;

    let has_updates = binding.installed_wave != manifest.wave
        || binding.installed_version != manifest.version
        || mc_changed
        || loader_changed
        || loader_ver_changed
        || added_files > 0
        || updated_files > 0
        || removed_files > 0
        || updated_archives > 0;

    Ok(GitModpackUpdateCheck {
        current_wave: binding.installed_wave.clone(),
        remote_wave: manifest.wave.clone(),
        current_version: binding.installed_version.clone(),
        remote_version: manifest.version.clone(),
        added_files,
        updated_files,
        removed_files,
        updated_archives,
        has_updates,
        checked_at: Utc::now().timestamp(),
    })
}

pub async fn check_git_modpack_update(
    downloader: &DownloadManager,
    binding: &GitModpackBinding,
) -> ThkResult<GitModpackUpdateCheck> {
    let manifest: GitModpackManifest = downloader
        .get_json_with_headers(&binding.manifest_url, &[("Cache-Control", "no-cache")])
        .await?;
    validate_git_modpack_manifest(&manifest)?;
    compare_manifest_against_binding(binding, &manifest)
}

pub async fn check_git_modpack_update_fast(
    downloader: &DownloadManager,
    binding: &GitModpackBinding,
    timeout: std::time::Duration,
) -> ThkResult<GitModpackUpdateCheck> {
    let resp = downloader
        .client()
        .get(&binding.manifest_url)
        .timeout(timeout)
        .header("Cache-Control", "no-cache")
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(ThkError::Provider(format!(
            "HTTP {} fetching {}",
            resp.status(),
            binding.manifest_url
        )));
    }
    const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
    let mut raw = Vec::new();
    let mut resp = resp;
    while let Some(chunk) = resp.chunk().await? {
        if raw.len().saturating_add(chunk.len()) > MAX_MANIFEST_BYTES {
            return Err(ThkError::Provider(
                "Git modpack manifest exceeded 16 MiB safety limit".into(),
            ));
        }
        raw.extend_from_slice(&chunk);
    }
    let manifest: GitModpackManifest = serde_json::from_slice(&raw)?;
    validate_git_modpack_manifest(&manifest)?;
    compare_manifest_against_binding(binding, &manifest)
}

pub fn manifest_side_counts(
    manifest: &GitModpackManifest,
    target: GitModpackTargetSide,
) -> (usize, usize, u64) {
    let mut mods = 0usize;
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    for f in &manifest.files {
        if f.side.matches_target(target) {
            total_files += 1;
            total_bytes = total_bytes.saturating_add(f.size);
            let rel = f.path.replace('\\', "/");
            if rel.starts_with("mods/") && rel.to_ascii_lowercase().ends_with(".jar") {
                mods += 1;
            }
        }
    }
    for a in &manifest.archives {
        if a.side.matches_target(target) {
            total_files += 1;
            total_bytes = total_bytes.saturating_add(a.size);
        }
    }
    (mods, total_files, total_bytes)
}

fn build_download_task_for_file(
    entry: &GitModpackFileEntry,
    dest: PathBuf,
    overwrite: bool,
) -> DownloadTask {
    let mut task = DownloadTask::new(entry.urls[0].clone(), dest);
    if entry.urls.len() > 1 {
        task.fallback_urls = entry.urls[1..].to_vec();
    }
    task.expected_sha256 = Some(entry.sha256.trim().to_ascii_lowercase());
    task.expected_sha1 = entry.sha1.as_ref().map(|s| s.trim().to_ascii_lowercase());
    task.expected_sha512 = entry.sha512.as_ref().map(|s| s.trim().to_ascii_lowercase());
    if entry.size > 0 {
        task.expected_size = Some(entry.size);
    }
    task.force_overwrite = overwrite;
    task.label = entry.path.clone();
    task
}

fn record_from_manifest_file(
    entry: &GitModpackFileEntry,
    enabled: bool,
    now: i64,
) -> Option<InstalledContentRecord> {
    let normalized = entry.path.replace('\\', "/");
    let (subdir, fname) = normalized.split_once('/')?;
    if fname.contains('/') {
        return None;
    }
    let kind = match subdir {
        "mods" => ContentKind::Mod,
        "shaderpacks" => ContentKind::Shader,
        "resourcepacks" => ContentKind::ResourcePack,
        _ => return None,
    };
    let (title, version_number) = crate::split_filename_title_and_version(fname);
    let (provider, project_id, version_id) = entry
        .urls
        .first()
        .and_then(|u| crate::modrinth::parse_modrinth_cdn_ids(u))
        .map(|(pid, vid)| (ProviderSource::Modrinth, pid, vid))
        .unwrap_or_else(|| (ProviderSource::Local, String::new(), String::new()));

    Some(InstalledContentRecord {
        profile_id: String::new(),
        content_kind: kind,
        file_name: fname.to_string(),
        sha1: entry.sha1.clone().unwrap_or_default(),
        provider,
        project_id,
        version_id,
        title,
        version_number,
        icon_url: None,
        enabled,
        installed_at: now,
    })
}

fn check_cancel(cancel: Option<&CancellationToken>) -> ThkResult<()> {
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }
    Ok(())
}

fn archive_prefixes_overlap(a: &str, b: &str) -> bool {
    a.is_empty()
        || b.is_empty()
        || a == b
        || a.starts_with(&format!("{b}/"))
        || b.starts_with(&format!("{a}/"))
}

struct TempZipBatchGuard(Vec<PathBuf>);

impl Drop for TempZipBatchGuard {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_and_extract_archives_ordered<F>(
    downloader: &DownloadManager,
    archives: &[&GitModpackArchiveEntry],
    target_dir: &Path,
    cache_dir: &Path,
    existing_preserved_lower: &HashSet<String>,
    cancel: Option<CancellationToken>,
    on_progress: &F,
    download_phase: &str,
    extract_phase: &str,
) -> ThkResult<Vec<(String, String, Vec<String>)>>
where
    F: Fn(DownloadProgress) + Send + Sync + Clone + 'static,
{
    if archives.is_empty() {
        return Ok(Vec::new());
    }
    check_cancel(cancel.as_ref())?;
    tokio::fs::create_dir_all(cache_dir).await?;

    let mut staged = Vec::with_capacity(archives.len());
    let mut temp_paths = Vec::with_capacity(archives.len());
    let mut tasks = Vec::with_capacity(archives.len());

    for arch in archives {
        let extract_rel = normalize_manifest_rel_path(&arch.extract_to, true)?;
        let extract_dest = if extract_rel.is_empty() {
            target_dir.to_path_buf()
        } else {
            SafePath::resolve_child(target_dir, &extract_rel)?
        };
        let tmp_name = format!("git-pack-{}-{}.zip", Uuid::new_v4(), arch.id);
        let tmp_zip = SafePath::resolve_child(cache_dir, &tmp_name)?;
        temp_paths.push(tmp_zip.clone());

        let mut task = DownloadTask::new(arch.urls[0].clone(), tmp_zip.clone());
        if arch.urls.len() > 1 {
            task.fallback_urls = arch.urls[1..].to_vec();
        }
        let expected_sha = arch.sha256.trim().to_ascii_lowercase();
        task.expected_sha256 = Some(expected_sha.clone());
        if arch.size > 0 {
            task.expected_size = Some(arch.size);
        }
        task.force_overwrite = true;
        task.label = format!("archive:{}", arch.id);
        tasks.push(task);

        staged.push((*arch, tmp_zip, extract_rel, extract_dest, expected_sha));
    }

    let _cleanup_guard = TempZipBatchGuard(temp_paths);
    let archive_concurrency = downloader.max_concurrency().clamp(1, 6);
    downloader
        .download_batch(
            download_phase,
            tasks,
            archive_concurrency,
            cancel.clone(),
            on_progress.clone(),
        )
        .await?;

    let total_archives = staged.len();
    let mut results = Vec::with_capacity(total_archives);
    for (idx, (arch, tmp_zip, extract_rel, extract_dest, expected_sha)) in
        staged.into_iter().enumerate()
    {
        check_cancel(cancel.as_ref())?;
        on_progress(DownloadProgress {
            phase: extract_phase.to_string(),
            message: format!("Extracting {}...", arch.id),
            completed_files: idx,
            total_files: total_archives,
            downloaded_bytes: 0,
            total_bytes: arch.size,
            bytes_per_sec: 0,
            percent: 94.0 + ((idx as f32 / total_archives.max(1) as f32) * 5.0),
        });

        let preserved_owned = existing_preserved_lower.clone();
        let cancel_owned = cancel.clone();
        let tmp_zip_for_rm = tmp_zip.clone();
        let extracted = tokio::task::spawn_blocking(move || -> ThkResult<Vec<String>> {
            let recorded: RefCell<BTreeSet<String>> = RefCell::new(BTreeSet::new());
            extract_zip_cancellable_filtered(
                &tmp_zip,
                &extract_dest,
                cancel_owned.as_ref(),
                |raw_entry| {
                    if raw_entry.ends_with('/') || raw_entry.ends_with('\\') {
                        return true;
                    }
                    let Ok(clean_entry) = normalize_manifest_rel_path(raw_entry, false) else {
                        return true;
                    };
                    let full_rel = if extract_rel.is_empty() {
                        clean_entry
                    } else {
                        format!("{extract_rel}/{clean_entry}")
                    };
                    if preserved_owned.contains(&full_rel.to_ascii_lowercase()) {
                        return false;
                    }
                    recorded.borrow_mut().insert(full_rel);
                    true
                },
            )?;
            Ok(recorded.into_inner().into_iter().collect())
        })
        .await
        .map_err(|e| ThkError::Process(format!("Archive extraction worker failed: {e}")))??;

        let _ = tokio::fs::remove_file(&tmp_zip_for_rm).await;
        results.push((arch.id.clone(), expected_sha, extracted));
    }

    Ok(results)
}

#[allow(clippy::too_many_arguments)]
pub async fn install_git_modpack<F>(
    downloader: &DownloadManager,
    manifest: &GitModpackManifest,
    source: &ResolvedGitModpackSource,
    target: GitModpackTargetSide,
    dest_dir: &Path,
    cache_dir: &Path,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<GitModpackInstallOutcome>
where
    F: Fn(DownloadProgress) + Send + Sync + Clone + 'static,
{
    check_cancel(cancel.as_ref())?;
    validate_git_modpack_manifest(manifest)?;
    tokio::fs::create_dir_all(dest_dir).await?;

    let matching_files: Vec<&GitModpackFileEntry> = manifest
        .files
        .iter()
        .filter(|f| f.side.matches_target(target))
        .collect();
    let matching_archives: Vec<&GitModpackArchiveEntry> = manifest
        .archives
        .iter()
        .filter(|a| a.side.matches_target(target))
        .collect();

    let mut tasks = Vec::with_capacity(matching_files.len());
    let mut managed_files = BTreeMap::new();
    let mut existing_preserved_lower = HashSet::new();
    let mut installed_content = Vec::new();
    let now = Utc::now().timestamp();

    for entry in &matching_files {
        let rel = normalize_manifest_rel_path(&entry.path, false)?;
        let dest = SafePath::resolve_child(dest_dir, &rel)?;
        if entry.preserve_if_exists && dest.is_file() {
            existing_preserved_lower.insert(rel.to_ascii_lowercase());
        } else {
            tasks.push(build_download_task_for_file(entry, dest, false));
            if entry.preserve_if_exists {
                existing_preserved_lower.insert(rel.to_ascii_lowercase());
            }
        }
        if !entry.preserve_if_exists {
            managed_files.insert(rel, entry.sha256.trim().to_ascii_lowercase());
        }
        if let Some(rec) = record_from_manifest_file(entry, true, now) {
            installed_content.push(rec);
        }
    }

    let downloaded_files = tasks.len();
    if !tasks.is_empty() {
        downloader
            .download_batch(
                &format!("Cloning {}", manifest.name),
                tasks,
                downloader.max_concurrency(),
                cancel.clone(),
                on_progress.clone(),
            )
            .await?;
    }

    let mut installed_archives = BTreeMap::new();
    let mut installed_archive_files = BTreeMap::new();
    let archive_outcomes = download_and_extract_archives_ordered(
        downloader,
        &matching_archives,
        dest_dir,
        cache_dir,
        &existing_preserved_lower,
        cancel.clone(),
        &on_progress,
        "Downloading Modpack Bundles",
        "Extracting Modpack Bundles",
    )
    .await?;
    for (arch_id, expected_sha, extracted_files) in archive_outcomes {
        installed_archives.insert(arch_id.clone(), expected_sha);
        installed_archive_files.insert(arch_id, extracted_files);
    }

    let loader = LoaderType::from_str_lossy(&manifest.loader);
    let recommended_ram_mb = match target {
        GitModpackTargetSide::Client => manifest.recommended_client_ram_mb,
        GitModpackTargetSide::Server => manifest.recommended_server_ram_mb,
    };

    let binding = GitModpackBinding {
        repo: source.repo_slug.clone(),
        branch: source.branch.clone(),
        manifest_url: source.manifest_url.clone(),
        side: target,
        pack_id: manifest.id.clone(),
        pack_name: manifest.name.clone(),
        installed_wave: manifest.wave.clone(),
        installed_version: manifest.version.clone(),
        installed_mc_version: Some(manifest.minecraft_version.clone()),
        installed_loader: Some(manifest.loader.clone()),
        installed_loader_version: manifest.loader_version.clone(),
        installed_archives,
        installed_archive_files,
        managed_files,
        last_synced_at: now,
        auto_sync_before_launch: target == GitModpackTargetSide::Client,
    };

    Ok(GitModpackInstallOutcome {
        imported_meta: crate::ImportedPackMetadata {
            name: manifest.name.clone(),
            game_version: manifest.minecraft_version.clone(),
            loader,
            loader_version: manifest.loader_version.clone(),
            icon_url: None,
            recommended_ram_mb,
            installed_content,
        },
        binding,
        downloaded_files,
        extracted_archives: matching_archives.len(),
    })
}

fn disabled_variant_path(path: &Path) -> Option<PathBuf> {
    let fname = path.file_name()?.to_string_lossy();
    if fname.to_ascii_lowercase().ends_with(".disabled") {
        return None;
    }
    Some(path.with_file_name(format!("{fname}.disabled")))
}

pub async fn sync_git_modpack<F>(
    downloader: &DownloadManager,
    binding: &GitModpackBinding,
    target_dir: &Path,
    cache_dir: &Path,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<GitModpackSyncSummary>
where
    F: Fn(DownloadProgress) + Send + Sync + Clone + 'static,
{
    check_cancel(cancel.as_ref())?;
    on_progress(DownloadProgress {
        phase: "Checking Git Manifest".into(),
        message: format!("Fetching manifest ({})...", binding.branch),
        completed_files: 0,
        total_files: 1,
        downloaded_bytes: 0,
        total_bytes: 0,
        bytes_per_sec: 0,
        percent: 5.0,
    });

    let manifest: GitModpackManifest = downloader
        .get_json_with_headers(&binding.manifest_url, &[("Cache-Control", "no-cache")])
        .await?;
    validate_git_modpack_manifest(&manifest)?;
    check_cancel(cancel.as_ref())?;

    let matching_files: Vec<GitModpackFileEntry> = manifest
        .files
        .iter()
        .filter(|f| f.side.matches_target(binding.side))
        .cloned()
        .collect();
    let matching_archives: Vec<GitModpackArchiveEntry> = manifest
        .archives
        .iter()
        .filter(|a| a.side.matches_target(binding.side))
        .cloned()
        .collect();

    struct FilePlanItem {
        entry: GitModpackFileEntry,
        dest: PathBuf,
    }
    let mut candidates = Vec::with_capacity(matching_files.len());
    let mut new_managed_files = BTreeMap::new();
    let mut desired_rel_lower = HashSet::with_capacity(matching_files.len());
    let mut existing_preserved_lower = HashSet::new();

    for entry in matching_files {
        let rel = normalize_manifest_rel_path(&entry.path, false)?;
        let dest = SafePath::resolve_child(target_dir, &rel)?;
        let rel_lower = rel.to_ascii_lowercase();
        desired_rel_lower.insert(rel_lower.clone());
        if entry.preserve_if_exists {
            existing_preserved_lower.insert(rel_lower);
        } else {
            new_managed_files.insert(rel.clone(), entry.sha256.trim().to_ascii_lowercase());
        }
        candidates.push(FilePlanItem { entry, dest });
    }

    on_progress(DownloadProgress {
        phase: "Comparing Local Files".into(),
        message: format!("Verifying {} files...", candidates.len()),
        completed_files: 0,
        total_files: candidates.len().max(1),
        downloaded_bytes: 0,
        total_bytes: 0,
        bytes_per_sec: 0,
        percent: 12.0,
    });

    struct SyncScanOutcome {
        tasks: Vec<DownloadTask>,
        enabled_states: Vec<(GitModpackFileEntry, bool)>,
        skipped_files: usize,
        stale_disabled_to_remove: Vec<PathBuf>,
    }

    let cancel_scan = cancel.clone();
    let scan_outcome = tokio::task::spawn_blocking(move || -> ThkResult<SyncScanOutcome> {
        check_cancel(cancel_scan.as_ref())?;
        if candidates.is_empty() {
            return Ok(SyncScanOutcome {
                tasks: Vec::new(),
                enabled_states: Vec::new(),
                skipped_files: 0,
                stale_disabled_to_remove: Vec::new(),
            });
        }
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(4)
            .min(candidates.len());
        let chunk_len = candidates.len().div_ceil(workers);
        let chunk_results: Vec<ThkResult<SyncScanOutcome>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for slice in candidates.chunks(chunk_len) {
                let tok = cancel_scan.as_ref();
                handles.push(scope.spawn(move || -> ThkResult<SyncScanOutcome> {
                    let mut tasks = Vec::new();
                    let mut enabled_states = Vec::with_capacity(slice.len());
                    let mut skipped_files = 0usize;
                    let mut stale_disabled_to_remove = Vec::new();

                    for item in slice {
                        check_cancel(tok)?;
                        if item.entry.preserve_if_exists && item.dest.is_file() {
                            skipped_files += 1;
                            enabled_states.push((item.entry.clone(), true));
                            continue;
                        }
                        let expected_sha = item.entry.sha256.trim();
                        let matches_disk = |p: &Path| -> bool {
                            let Ok(meta) = std::fs::metadata(p) else {
                                return false;
                            };
                            if !meta.is_file() {
                                return false;
                            }
                            if item.entry.size > 0 && meta.len() != item.entry.size {
                                return false;
                            }
                            sha256_file(p)
                                .map(|actual| actual.eq_ignore_ascii_case(expected_sha))
                                .unwrap_or(false)
                        };

                        if matches_disk(&item.dest) {
                            skipped_files += 1;
                            enabled_states.push((item.entry.clone(), true));
                            continue;
                        }
                        if let Some(dis) = disabled_variant_path(&item.dest) {
                            if matches_disk(&dis) {
                                skipped_files += 1;
                                enabled_states.push((item.entry.clone(), false));
                                continue;
                            }
                            if dis.is_file() {
                                stale_disabled_to_remove.push(dis);
                            }
                        }
                        let task =
                            build_download_task_for_file(&item.entry, item.dest.clone(), true);
                        enabled_states.push((item.entry.clone(), true));
                        tasks.push(task);
                    }
                    Ok(SyncScanOutcome {
                        tasks,
                        enabled_states,
                        skipped_files,
                        stale_disabled_to_remove,
                    })
                }));
            }
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err(ThkError::Process("Hash worker panicked".into())))
                })
                .collect()
        });

        let mut merged = SyncScanOutcome {
            tasks: Vec::new(),
            enabled_states: Vec::with_capacity(candidates.len()),
            skipped_files: 0,
            stale_disabled_to_remove: Vec::new(),
        };
        for part_res in chunk_results {
            let part = part_res?;
            merged.tasks.extend(part.tasks);
            merged.enabled_states.extend(part.enabled_states);
            merged.skipped_files += part.skipped_files;
            merged
                .stale_disabled_to_remove
                .extend(part.stale_disabled_to_remove);
        }
        Ok(merged)
    })
    .await
    .map_err(|e| ThkError::Process(format!("Sync verification worker failed: {e}")))??;

    let skipped_files = scan_outcome.skipped_files;
    let enabled_states = scan_outcome.enabled_states;
    let tasks = scan_outcome.tasks;
    let downloaded_files = tasks.len();
    #[cfg(windows)]
    if !tasks.is_empty() {
        let lock_targets: Vec<PathBuf> = tasks
            .iter()
            .filter(|t| t.dest.is_file())
            .map(|t| t.dest.clone())
            .collect();
        if !lock_targets.is_empty() {
            tokio::task::spawn_blocking(move || -> ThkResult<()> {
                for path in lock_targets {
                    if let Err(err) = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&path)
                    {
                        return Err(ThkError::Process(format!(
                            "Tệp '{}' đang bị khóa (hãy đóng Minecraft trước khi đồng bộ): {err}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        )));
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| ThkError::Process(format!("Lock check worker failed: {e}")))??;
        }
    }
    if !tasks.is_empty() {
        downloader
            .download_batch(
                &format!("Syncing {}", manifest.name),
                tasks,
                downloader.max_concurrency(),
                cancel.clone(),
                on_progress.clone(),
            )
            .await?;
    }

    check_cancel(cancel.as_ref())?;
    for dis_path in scan_outcome.stale_disabled_to_remove {
        check_cancel(cancel.as_ref())?;
        let _ = remove_file_with_retry(&dis_path).await;
    }

    let mut removed_files = 0usize;
    let mut removed_content = Vec::new();
    for old_rel in binding.managed_files.keys() {
        check_cancel(cancel.as_ref())?;
        if desired_rel_lower.contains(&old_rel.to_ascii_lowercase()) {
            continue;
        }
        let Ok(target_path) = SafePath::resolve_child(target_dir, old_rel) else {
            continue;
        };
        let mut deleted_any = false;
        if target_path.is_file() {
            remove_file_with_retry(&target_path).await.map_err(|e| {
                ThkError::Process(format!(
                    "Không thể gỡ tệp cũ '{}' (hãy đóng Minecraft nếu đang mở): {e}",
                    old_rel
                ))
            })?;
            removed_files += 1;
            deleted_any = true;
        }
        if let Some(dis_path) = disabled_variant_path(&target_path) {
            if dis_path.is_file() {
                remove_file_with_retry(&dis_path).await.map_err(|e| {
                    ThkError::Process(format!("Không thể gỡ tệp cũ '{}.disabled': {e}", old_rel))
                })?;
                removed_files += 1;
                deleted_any = true;
            }
        }
        if deleted_any {
            if let Some((subdir, fname)) = old_rel.split_once('/') {
                if !fname.contains('/') {
                    let kind = match subdir {
                        "mods" => Some(ContentKind::Mod),
                        "shaderpacks" => Some(ContentKind::Shader),
                        "resourcepacks" => Some(ContentKind::ResourcePack),
                        _ => None,
                    };
                    if let Some(ck) = kind {
                        removed_content.push((ck, fname.to_string()));
                    }
                }
            }
        }
    }

    let mut skipped_archives = 0usize;
    let mut new_installed_archives = BTreeMap::new();
    let mut new_installed_archive_files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut planned_reextract_prefixes: Vec<String> = Vec::new();
    let mut archives_to_update: Vec<&GitModpackArchiveEntry> = Vec::new();

    for arch in &matching_archives {
        let expected_sha = arch.sha256.trim().to_ascii_lowercase();
        let extract_rel = normalize_manifest_rel_path(&arch.extract_to, true)?;
        let dest_missing = !extract_rel.is_empty()
            && SafePath::resolve_child(target_dir, &extract_rel)
                .map(|p| !p.is_dir())
                .unwrap_or(false);
        let overlapped_by_earlier_update = planned_reextract_prefixes
            .iter()
            .any(|prev| archive_prefixes_overlap(prev, &extract_rel));
        let unchanged = binding
            .installed_archives
            .get(&arch.id)
            .is_some_and(|prev| prev.eq_ignore_ascii_case(&expected_sha));
        if unchanged && !dest_missing && !overlapped_by_earlier_update {
            skipped_archives += 1;
            new_installed_archives.insert(arch.id.clone(), expected_sha);
            if let Some(prev_list) = binding.installed_archive_files.get(&arch.id) {
                new_installed_archive_files.insert(arch.id.clone(), prev_list.clone());
            }
        } else {
            planned_reextract_prefixes.push(extract_rel);
            archives_to_update.push(arch);
        }
    }

    let updated_archives = archives_to_update.len();
    if !archives_to_update.is_empty() {
        let outcomes = download_and_extract_archives_ordered(
            downloader,
            &archives_to_update,
            target_dir,
            cache_dir,
            &existing_preserved_lower,
            cancel.clone(),
            &on_progress,
            "Downloading Modpack Bundles",
            "Updating Modpack Bundles",
        )
        .await?;
        for (arch_id, expected_sha, extracted_files) in outcomes {
            new_installed_archives.insert(arch_id.clone(), expected_sha);
            new_installed_archive_files.insert(arch_id, extracted_files);
        }
    }

    let retained_archive_files_lower: HashSet<String> = new_installed_archive_files
        .values()
        .flatten()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    for old_arch_rel in binding.installed_archive_files.values().flatten() {
        check_cancel(cancel.as_ref())?;
        let old_lower = old_arch_rel.to_ascii_lowercase();
        if retained_archive_files_lower.contains(&old_lower)
            || desired_rel_lower.contains(&old_lower)
            || existing_preserved_lower.contains(&old_lower)
        {
            continue;
        }
        if let Ok(stale_path) = SafePath::resolve_child(target_dir, old_arch_rel) {
            if stale_path.is_file() && remove_file_with_retry(&stale_path).await.is_ok() {
                removed_files += 1;
            }
        }
    }

    let now = Utc::now().timestamp();
    let installed_content: Vec<InstalledContentRecord> = enabled_states
        .iter()
        .filter_map(|(entry, enabled)| record_from_manifest_file(entry, *enabled, now))
        .collect();

    let mut updated_binding = binding.clone();
    updated_binding.pack_id = manifest.id.clone();
    updated_binding.pack_name = manifest.name.clone();
    updated_binding.installed_wave = manifest.wave.clone();
    updated_binding.installed_version = manifest.version.clone();
    updated_binding.installed_mc_version = Some(manifest.minecraft_version.clone());
    updated_binding.installed_loader = Some(manifest.loader.clone());
    updated_binding.installed_loader_version = manifest.loader_version.clone();
    updated_binding.installed_archives = new_installed_archives;
    updated_binding.installed_archive_files = new_installed_archive_files;
    updated_binding.managed_files = new_managed_files;
    updated_binding.last_synced_at = now;

    Ok(GitModpackSyncSummary {
        previous_wave: binding.installed_wave.clone(),
        new_wave: manifest.wave.clone(),
        game_version: manifest.minecraft_version.clone(),
        loader: LoaderType::from_str_lossy(&manifest.loader),
        loader_version: manifest.loader_version.clone(),
        downloaded_files,
        removed_files,
        updated_archives,
        skipped_files,
        skipped_archives,
        binding: updated_binding,
        installed_content,
        removed_content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use thk_core::hash::{sha1_bytes, sha256_bytes};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut buf);
            for (name, data) in entries {
                zw.start_file(*name, SimpleFileOptions::default()).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    struct MockHttpState {
        routes: Mutex<HashMap<String, Vec<u8>>>,
        request_counts: Mutex<HashMap<String, usize>>,
    }

    async fn spawn_mock_http(routes: HashMap<String, Vec<u8>>) -> (String, Arc<MockHttpState>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(MockHttpState {
            routes: Mutex::new(routes),
            request_counts: Mutex::new(HashMap::new()),
        });
        let state_bg = Arc::clone(&state);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let state_conn = Arc::clone(&state_bg);
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut req_buf).await else {
                        return;
                    };
                    let req_str = String::from_utf8_lossy(&req_buf[..n]);
                    let path = req_str
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    {
                        let mut counts = state_conn.request_counts.lock().unwrap();
                        *counts.entry(path.clone()).or_insert(0) += 1;
                    }
                    let body_opt = state_conn.routes.lock().unwrap().get(&path).cloned();
                    match body_opt {
                        Some(body) => {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(hdr.as_bytes()).await;
                            let _ = stream.write_all(&body).await;
                        }
                        None => {
                            let hdr = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = stream.write_all(hdr.as_bytes()).await;
                        }
                    }
                });
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), state)
    }

    #[test]
    fn parse_git_modpack_input_handles_urls_tree_slugs_and_rejects_traversal() {
        let s1 = parse_git_modpack_input(
            "https://github.com/PhamTriHien/TriHienKun_Modpack",
            Some("trihienkun-modpack"),
        )
        .unwrap();
        assert_eq!(s1.repo_slug, "PhamTriHien/TriHienKun_Modpack");
        assert_eq!(s1.branch, "trihienkun-modpack");
        assert_eq!(
            s1.manifest_url,
            "https://raw.githubusercontent.com/PhamTriHien/TriHienKun_Modpack/trihienkun-modpack/modpack-manifest.json"
        );

        let s2 = parse_git_modpack_input(
            "https://github.com/PhamTriHien/TriHienKun_Modpack.git/tree/release%2Fv63",
            None,
        )
        .unwrap();
        assert_eq!(s2.branch, "release/v63");
        assert_eq!(
            s2.manifest_url,
            "https://raw.githubusercontent.com/PhamTriHien/TriHienKun_Modpack/release/v63/modpack-manifest.json"
        );

        let s3 = parse_git_modpack_input("PhamTriHien/TriHienKun_Modpack", Some("main")).unwrap();
        assert_eq!(s3.repo_slug, "PhamTriHien/TriHienKun_Modpack");
        assert_eq!(
            s3.manifest_url,
            "https://raw.githubusercontent.com/PhamTriHien/TriHienKun_Modpack/main/modpack-manifest.json"
        );

        let s4 =
            parse_git_modpack_input("http://127.0.0.1:8080/modpack-manifest.json", None).unwrap();
        assert_eq!(
            s4.manifest_url,
            "http://127.0.0.1:8080/modpack-manifest.json"
        );

        assert!(parse_git_modpack_input("file:///etc/passwd", None).is_err());
        assert!(parse_git_modpack_input("../evil/repo", Some("main")).is_err());
        assert!(parse_git_modpack_input("http://example.com/modpack-manifest.json", None).is_err());
    }

    #[tokio::test]
    async fn clone_and_incremental_delta_sync_client_and_server() {
        let shared_jar_v1 = b"shared-mod-binary-v1".to_vec();
        let client_jar = b"client-iris-shader-helper".to_vec();
        let removable_jar = b"old-mod-to-remove-in-v2".to_vec();
        let updated_jar_v2 = b"shared-mod-binary-v2-updated".to_vec();
        let new_jar_v2 = b"new-server-and-client-mod-v2".to_vec();
        let options_txt = b"renderDistance:8\nlang:en_us\n".to_vec();

        let shared_zip = make_zip_bytes(&[("common.toml", b"enabled = true\n")]);
        let client_zip = make_zip_bytes(&[("iris.properties", b"enableShaders=false\n")]);

        let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
        routes.insert("/mods/shared.jar".into(), shared_jar_v1.clone());
        routes.insert("/mods/client_only.jar".into(), client_jar.clone());
        routes.insert("/mods/removable.jar".into(), removable_jar.clone());
        routes.insert("/mods/shared_v2.jar".into(), updated_jar_v2.clone());
        routes.insert("/mods/added_v2.jar".into(), new_jar_v2.clone());
        routes.insert("/options.txt".into(), options_txt.clone());
        routes.insert("/shared-cfg.zip".into(), shared_zip.clone());
        routes.insert("/client-cfg.zip".into(), client_zip.clone());

        let (base_url, http_state) = spawn_mock_http(routes).await;

        let make_file =
            |path: &str, side: GitModpackSide, endpoint: &str, bytes: &[u8], preserve: bool| {
                GitModpackFileEntry {
                    path: path.into(),
                    side,
                    size: bytes.len() as u64,
                    sha256: sha256_bytes(bytes),
                    sha1: Some(sha1_bytes(bytes)),
                    sha512: None,
                    urls: vec![format!("{base_url}{endpoint}")],
                    preserve_if_exists: preserve,
                }
            };

        let manifest_v1 = GitModpackManifest {
            schema_version: 1,
            id: "test-pack".into(),
            name: "Test Pack".into(),
            wave: "V1".into(),
            version: "26.3-v1".into(),
            description: "Test".into(),
            minecraft_version: "26.3".into(),
            loader: "fabric".into(),
            loader_version: Some("0.20.1".into()),
            java_version: Some(25),
            recommended_client_ram_mb: Some(8192),
            recommended_server_ram_mb: Some(6144),
            files: vec![
                make_file(
                    "mods/shared.jar",
                    GitModpackSide::Both,
                    "/mods/shared.jar",
                    &shared_jar_v1,
                    false,
                ),
                make_file(
                    "mods/client_only.jar",
                    GitModpackSide::Client,
                    "/mods/client_only.jar",
                    &client_jar,
                    false,
                ),
                make_file(
                    "mods/removable.jar",
                    GitModpackSide::Both,
                    "/mods/removable.jar",
                    &removable_jar,
                    false,
                ),
                make_file(
                    "options.txt",
                    GitModpackSide::Client,
                    "/options.txt",
                    &options_txt,
                    true,
                ),
            ],
            archives: vec![
                GitModpackArchiveEntry {
                    id: "config-shared".into(),
                    side: GitModpackSide::Both,
                    extract_to: "config".into(),
                    size: shared_zip.len() as u64,
                    sha256: sha256_bytes(&shared_zip),
                    urls: vec![format!("{base_url}/shared-cfg.zip")],
                },
                GitModpackArchiveEntry {
                    id: "config-client".into(),
                    side: GitModpackSide::Client,
                    extract_to: "config".into(),
                    size: client_zip.len() as u64,
                    sha256: sha256_bytes(&client_zip),
                    urls: vec![format!("{base_url}/client-cfg.zip")],
                },
            ],
        };

        let manifest_url = format!("{base_url}/modpack-manifest.json");
        http_state.routes.lock().unwrap().insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&manifest_v1).unwrap(),
        );

        let tmp = std::env::temp_dir().join(format!("thk-gitpack-test-{}", Uuid::new_v4()));
        let client_dir = tmp.join("client");
        let server_dir = tmp.join("server");
        let cache_dir = tmp.join("cache");
        let dl = DownloadManager::new().unwrap();
        dl.set_max_concurrency(4);

        let (src, fetched) = fetch_git_modpack_manifest(&dl, &manifest_url, None)
            .await
            .unwrap();
        assert_eq!(
            manifest_side_counts(&fetched, GitModpackTargetSide::Client).0,
            3
        );
        assert_eq!(
            manifest_side_counts(&fetched, GitModpackTargetSide::Server).0,
            2
        );

        // 1. Fresh Client Clone
        let cli_outcome = install_git_modpack(
            &dl,
            &fetched,
            &src,
            GitModpackTargetSide::Client,
            &client_dir,
            &cache_dir,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(cli_outcome.downloaded_files, 4);
        assert_eq!(cli_outcome.extracted_archives, 2);
        assert!(client_dir.join("mods/shared.jar").is_file());
        assert!(client_dir.join("mods/client_only.jar").is_file());
        assert!(client_dir.join("mods/removable.jar").is_file());
        assert!(client_dir.join("options.txt").is_file());
        assert!(client_dir.join("config/common.toml").is_file());
        assert!(client_dir.join("config/iris.properties").is_file());

        // 2. Fresh Server Clone (client-only files & archives excluded)
        let srv_outcome = install_git_modpack(
            &dl,
            &fetched,
            &src,
            GitModpackTargetSide::Server,
            &server_dir,
            &cache_dir,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(srv_outcome.downloaded_files, 2);
        assert_eq!(srv_outcome.extracted_archives, 1);
        assert!(server_dir.join("mods/shared.jar").is_file());
        assert!(!server_dir.join("mods/client_only.jar").exists());
        assert!(!server_dir.join("options.txt").exists());
        assert!(server_dir.join("config/common.toml").is_file());
        assert!(!server_dir.join("config/iris.properties").exists());

        // 3. Simulate local user edits + unmanaged mod, then switch server manifest to V2
        std::fs::write(
            client_dir.join("options.txt"),
            b"renderDistance:12\nlang:vi_vn\n",
        )
        .unwrap();
        std::fs::write(client_dir.join("mods/user-extra.jar"), b"user-custom-mod").unwrap();

        let manifest_v2 = GitModpackManifest {
            wave: "V2".into(),
            version: "26.3-v2".into(),
            files: vec![
                make_file(
                    "mods/shared.jar",
                    GitModpackSide::Both,
                    "/mods/shared_v2.jar",
                    &updated_jar_v2,
                    false,
                ),
                make_file(
                    "mods/client_only.jar",
                    GitModpackSide::Client,
                    "/mods/client_only.jar",
                    &client_jar,
                    false,
                ),
                make_file(
                    "mods/added_v2.jar",
                    GitModpackSide::Both,
                    "/mods/added_v2.jar",
                    &new_jar_v2,
                    false,
                ),
                make_file(
                    "options.txt",
                    GitModpackSide::Client,
                    "/options.txt",
                    &options_txt,
                    true,
                ),
            ],
            ..manifest_v1
        };
        http_state.routes.lock().unwrap().insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&manifest_v2).unwrap(),
        );
        http_state.request_counts.lock().unwrap().clear();

        let progress_calls = Arc::new(AtomicUsize::new(0));
        let progress_bg = Arc::clone(&progress_calls);
        let sync_res = sync_git_modpack(
            &dl,
            &cli_outcome.binding,
            &client_dir,
            &cache_dir,
            None,
            move |_| {
                progress_bg.fetch_add(1, Ordering::Relaxed);
            },
        )
        .await
        .unwrap();

        assert!(progress_calls.load(Ordering::Relaxed) >= 2);
        assert_eq!(sync_res.previous_wave, "V1");
        assert_eq!(sync_res.new_wave, "V2");
        assert_eq!(sync_res.downloaded_files, 2);
        assert_eq!(sync_res.removed_files, 1);
        assert_eq!(sync_res.updated_archives, 0);
        assert_eq!(sync_res.skipped_archives, 2);
        assert_eq!(sync_res.skipped_files, 2);
        assert_eq!(
            std::fs::read(client_dir.join("mods/shared.jar")).unwrap(),
            updated_jar_v2
        );
        assert!(client_dir.join("mods/added_v2.jar").is_file());
        assert!(!client_dir.join("mods/removable.jar").exists());
        assert_eq!(
            std::fs::read(client_dir.join("options.txt")).unwrap(),
            b"renderDistance:12\nlang:vi_vn\n"
        );
        assert!(client_dir.join("mods/user-extra.jar").is_file());

        // Confirm unchanged client_only.jar and unchanged archives were NOT re-fetched
        {
            let reqs = http_state.request_counts.lock().unwrap();
            assert_eq!(reqs.get("/mods/client_only.jar").copied().unwrap_or(0), 0);
            assert_eq!(reqs.get("/shared-cfg.zip").copied().unwrap_or(0), 0);
            assert_eq!(reqs.get("/client-cfg.zip").copied().unwrap_or(0), 0);
        }

        // 4. Verify SHA-256 mismatch rejection
        http_state
            .routes
            .lock()
            .unwrap()
            .insert("/corrupt.jar".into(), b"wrong-bytes".to_vec());
        let bad_manifest = GitModpackManifest {
            wave: "V3-bad".into(),
            version: "26.3-v3".into(),
            files: vec![GitModpackFileEntry {
                path: "mods/bad.jar".into(),
                side: GitModpackSide::Client,
                size: 11,
                sha256: "0".repeat(64),
                sha1: None,
                sha512: None,
                urls: vec![format!("{base_url}/corrupt.jar")],
                preserve_if_exists: false,
            }],
            archives: Vec::new(),
            ..manifest_v2
        };
        let bad_dir = tmp.join("bad_client");
        let err = install_git_modpack(
            &dl,
            &bad_manifest,
            &src,
            GitModpackTargetSide::Client,
            &bad_dir,
            &cache_dir,
            None,
            |_| {},
        )
        .await;
        assert!(err.is_err());
        assert!(!bad_dir.join("mods/bad.jar").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn check_git_modpack_update_detects_same_wave_sha_changes_additions_removals_and_archives(
    ) {
        let legacy_json = r#"{
            "repo": "PhamTriHien/TriHienKun_Modpack",
            "branch": "trihienkun-modpack",
            "manifest_url": "http://127.0.0.1/modpack-manifest.json",
            "side": "client",
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "installed_wave": "V1",
            "installed_version": "26.3-v1",
            "installed_archives": {},
            "managed_files": {},
            "last_synced_at": 100
        }"#;
        let legacy_binding: GitModpackBinding =
            serde_json::from_str(legacy_json).expect("legacy binding");
        assert!(legacy_binding.auto_sync_before_launch);
        assert_eq!(legacy_binding.installed_mc_version, None);
        assert_eq!(legacy_binding.installed_loader, None);
        assert_eq!(legacy_binding.installed_loader_version, None);

        let sha_mod_a = "1".repeat(64);
        let sha_mod_a_new = "2".repeat(64);
        let sha_mod_b = "3".repeat(64);
        let sha_mod_c = "4".repeat(64);
        let sha_srv = "5".repeat(64);
        let sha_opts_v1 = "6".repeat(64);
        let sha_opts_v2 = "7".repeat(64);
        let sha_arch_v1 = "8".repeat(64);
        let sha_arch_v2 = "9".repeat(64);

        let base_manifest = GitModpackManifest {
            schema_version: 1,
            id: "test-pack".into(),
            name: "Test Pack".into(),
            wave: "V1".into(),
            version: "26.3-v1".into(),
            description: String::new(),
            minecraft_version: "26.3".into(),
            loader: "fabric".into(),
            loader_version: Some("0.20.1".into()),
            java_version: Some(25),
            recommended_client_ram_mb: Some(8192),
            recommended_server_ram_mb: Some(6144),
            files: vec![
                GitModpackFileEntry {
                    path: "mods/a.jar".into(),
                    side: GitModpackSide::Both,
                    size: 100,
                    sha256: sha_mod_a.clone(),
                    sha1: None,
                    sha512: None,
                    urls: vec!["https://example.invalid/a.jar".into()],
                    preserve_if_exists: false,
                },
                GitModpackFileEntry {
                    path: "mods/b.jar".into(),
                    side: GitModpackSide::Client,
                    size: 100,
                    sha256: sha_mod_b.clone(),
                    sha1: None,
                    sha512: None,
                    urls: vec!["https://example.invalid/b.jar".into()],
                    preserve_if_exists: false,
                },
                GitModpackFileEntry {
                    path: "mods/srv.jar".into(),
                    side: GitModpackSide::Server,
                    size: 100,
                    sha256: sha_srv.clone(),
                    sha1: None,
                    sha512: None,
                    urls: vec!["https://example.invalid/srv.jar".into()],
                    preserve_if_exists: false,
                },
                GitModpackFileEntry {
                    path: "options.txt".into(),
                    side: GitModpackSide::Client,
                    size: 50,
                    sha256: sha_opts_v1,
                    sha1: None,
                    sha512: None,
                    urls: vec!["https://example.invalid/options.txt".into()],
                    preserve_if_exists: true,
                },
            ],
            archives: vec![GitModpackArchiveEntry {
                id: "cfg-bundle".into(),
                side: GitModpackSide::Both,
                extract_to: "config".into(),
                size: 200,
                sha256: sha_arch_v1.clone(),
                urls: vec!["https://example.invalid/cfg.zip".into()],
            }],
        };

        let mut legacy_matching_manifest = base_manifest.clone();
        legacy_matching_manifest.files.clear();
        legacy_matching_manifest.archives.clear();
        let legacy_check =
            compare_manifest_against_binding(&legacy_binding, &legacy_matching_manifest)
                .expect("legacy check");
        assert!(!legacy_check.has_updates);

        let mut managed_files = BTreeMap::new();
        managed_files.insert("mods/a.jar".into(), sha_mod_a);
        managed_files.insert("mods/b.jar".into(), sha_mod_b);
        let mut installed_archives = BTreeMap::new();
        installed_archives.insert("cfg-bundle".into(), sha_arch_v1);

        let mut binding = GitModpackBinding {
            repo: "PhamTriHien/TriHienKun_Modpack".into(),
            branch: "trihienkun-modpack".into(),
            manifest_url: String::new(),
            side: GitModpackTargetSide::Client,
            pack_id: "test-pack".into(),
            pack_name: "Test Pack".into(),
            installed_wave: "V1".into(),
            installed_version: "26.3-v1".into(),
            installed_mc_version: Some("26.3".into()),
            installed_loader: Some("fabric".into()),
            installed_loader_version: Some("0.20.1".into()),
            installed_archives,
            installed_archive_files: BTreeMap::new(),
            managed_files,
            last_synced_at: 100,
            auto_sync_before_launch: true,
        };

        let same_check =
            compare_manifest_against_binding(&binding, &base_manifest).expect("same check");
        assert!(!same_check.has_updates);
        assert_eq!(same_check.added_files, 0);
        assert_eq!(same_check.updated_files, 0);
        assert_eq!(same_check.removed_files, 0);
        assert_eq!(same_check.updated_archives, 0);

        // User-editable preserve_if_exists and server-only changes must not trigger Client updates.
        let mut ignored_manifest = base_manifest.clone();
        ignored_manifest.files[2].sha256 = "f".repeat(64);
        ignored_manifest.files[3].sha256 = sha_opts_v2;
        let ignored_check =
            compare_manifest_against_binding(&binding, &ignored_manifest).expect("ignored check");
        assert!(!ignored_check.has_updates);

        // Same-wave deltas: mods/a updated, mods/b removed, mods/c added, cfg-bundle updated.
        let mut same_wave_delta = base_manifest.clone();
        same_wave_delta.files[0].sha256 = sha_mod_a_new;
        same_wave_delta.files.remove(1);
        same_wave_delta.files.push(GitModpackFileEntry {
            path: "mods/c.jar".into(),
            side: GitModpackSide::Client,
            size: 120,
            sha256: sha_mod_c,
            sha1: None,
            sha512: None,
            urls: vec!["https://example.invalid/c.jar".into()],
            preserve_if_exists: false,
        });
        same_wave_delta.archives[0].sha256 = sha_arch_v2;

        let mut routes = HashMap::new();
        routes.insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&same_wave_delta).expect("serialize delta manifest"),
        );
        let (base_url, _state) = spawn_mock_http(routes).await;
        binding.manifest_url = format!("{base_url}/modpack-manifest.json");
        let dl = DownloadManager::new().expect("dl");

        let remote_check = check_git_modpack_update(&dl, &binding)
            .await
            .expect("remote update check");
        assert!(remote_check.has_updates);
        assert_eq!(remote_check.current_wave, "V1");
        assert_eq!(remote_check.remote_wave, "V1");
        assert_eq!(remote_check.updated_files, 1);
        assert_eq!(remote_check.added_files, 1);
        assert_eq!(remote_check.removed_files, 1);
        assert_eq!(remote_check.updated_archives, 1);

        // Loader version bump even with identical wave/version/files must report has_updates.
        let mut loader_bump = base_manifest.clone();
        loader_bump.loader_version = Some("0.20.2".into());
        let loader_check =
            compare_manifest_against_binding(&binding, &loader_bump).expect("loader check");
        assert!(loader_check.has_updates);

        // Wave-only bump even without file deltas should still report has_updates.
        let mut wave_bump = base_manifest;
        wave_bump.wave = "V2".into();
        wave_bump.version = "26.3-v2".into();
        let wave_check =
            compare_manifest_against_binding(&binding, &wave_bump).expect("wave check");
        assert!(wave_check.has_updates);
        assert_eq!(wave_check.remote_wave, "V2");
    }

    #[tokio::test]
    async fn sync_reapplies_overlapping_overlay_archives_prunes_stale_bundle_files_and_preserves_user_files(
    ) {
        let shared_v1 = make_zip_bytes(&[
            ("shared.toml", b"mode = 'shared-v1'\n"),
            ("overlay_target.toml", b"side = 'shared-default'\n"),
            ("obsolete_in_v2.toml", b"remove_me = true\n"),
        ]);
        let client_overlay = make_zip_bytes(&[
            ("overlay_target.toml", b"side = 'client-overlay'\n"),
            ("user_preserved.toml", b"bundle_default = 1\n"),
        ]);
        let shared_v2 = make_zip_bytes(&[
            ("shared.toml", b"mode = 'shared-v2'\n"),
            ("overlay_target.toml", b"side = 'shared-v2-clobber'\n"),
        ]);
        let preserved_default = b"user_value = 'default'\n".to_vec();

        let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
        routes.insert("/shared-v1.zip".into(), shared_v1.clone());
        routes.insert("/shared-v2.zip".into(), shared_v2.clone());
        routes.insert("/client-overlay.zip".into(), client_overlay.clone());
        routes.insert("/user_preserved.toml".into(), preserved_default.clone());
        let (base_url, http_state) = spawn_mock_http(routes).await;

        let manifest_v1 = GitModpackManifest {
            schema_version: 1,
            id: "overlay-pack".into(),
            name: "Overlay Pack".into(),
            wave: "V1".into(),
            version: "1.0.0".into(),
            description: String::new(),
            minecraft_version: "26.4.1".into(),
            loader: "fabric".into(),
            loader_version: Some("0.20.1".into()),
            java_version: Some(25),
            recommended_client_ram_mb: Some(5120),
            recommended_server_ram_mb: Some(6144),
            files: vec![GitModpackFileEntry {
                path: "config/user_preserved.toml".into(),
                side: GitModpackSide::Client,
                size: preserved_default.len() as u64,
                sha256: sha256_bytes(&preserved_default),
                sha1: None,
                sha512: None,
                urls: vec![format!("{base_url}/user_preserved.toml")],
                preserve_if_exists: true,
            }],
            archives: vec![
                GitModpackArchiveEntry {
                    id: "config-shared".into(),
                    side: GitModpackSide::Both,
                    extract_to: "config".into(),
                    size: shared_v1.len() as u64,
                    sha256: sha256_bytes(&shared_v1),
                    urls: vec![format!("{base_url}/shared-v1.zip")],
                },
                GitModpackArchiveEntry {
                    id: "config-client-overlay".into(),
                    side: GitModpackSide::Client,
                    extract_to: "config".into(),
                    size: client_overlay.len() as u64,
                    sha256: sha256_bytes(&client_overlay),
                    urls: vec![format!("{base_url}/client-overlay.zip")],
                },
            ],
        };

        let manifest_url = format!("{base_url}/modpack-manifest.json");
        http_state.routes.lock().unwrap().insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&manifest_v1).unwrap(),
        );

        let tmp = std::env::temp_dir().join(format!("thk-overlay-test-{}", Uuid::new_v4()));
        let client_dir = tmp.join("client");
        let cache_dir = tmp.join("cache");
        let dl = DownloadManager::new().unwrap();

        let (src, fetched) = fetch_git_modpack_manifest(&dl, &manifest_url, None)
            .await
            .unwrap();
        let installed = install_git_modpack(
            &dl,
            &fetched,
            &src,
            GitModpackTargetSide::Client,
            &client_dir,
            &cache_dir,
            None,
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(client_dir.join("config/overlay_target.toml")).unwrap(),
            "side = 'client-overlay'\n"
        );
        assert_eq!(
            std::fs::read_to_string(client_dir.join("config/user_preserved.toml")).unwrap(),
            "user_value = 'default'\n"
        );
        assert!(client_dir.join("config/obsolete_in_v2.toml").is_file());

        std::fs::write(
            client_dir.join("config/user_preserved.toml"),
            b"user_value = 'customized'\n",
        )
        .unwrap();

        let mut manifest_v2 = manifest_v1.clone();
        manifest_v2.wave = "V2".into();
        manifest_v2.archives[0].size = shared_v2.len() as u64;
        manifest_v2.archives[0].sha256 = sha256_bytes(&shared_v2);
        manifest_v2.archives[0].urls = vec![format!("{base_url}/shared-v2.zip")];
        http_state.routes.lock().unwrap().insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&manifest_v2).unwrap(),
        );

        let synced = sync_git_modpack(
            &dl,
            &installed.binding,
            &client_dir,
            &cache_dir,
            None,
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(synced.updated_archives, 2);
        assert_eq!(
            std::fs::read_to_string(client_dir.join("config/shared.toml")).unwrap(),
            "mode = 'shared-v2'\n"
        );
        assert_eq!(
            std::fs::read_to_string(client_dir.join("config/overlay_target.toml")).unwrap(),
            "side = 'client-overlay'\n"
        );
        assert_eq!(
            std::fs::read_to_string(client_dir.join("config/user_preserved.toml")).unwrap(),
            "user_value = 'customized'\n"
        );
        assert!(
            !synced
                .binding
                .installed_archive_files
                .values()
                .flatten()
                .any(|p| p.eq_ignore_ascii_case("config/user_preserved.toml")),
            "preserve_if_exists file must never be recorded as archive-owned"
        );
        assert!(!client_dir.join("config/obsolete_in_v2.toml").exists());

        // Case-only path rename on case-insensitive filesystems must NOT delete the file
        let mod_bytes = b"case-renamed-mod-payload";
        let mut manifest_v3 = manifest_v2.clone();
        manifest_v3.wave = "V3".into();
        manifest_v3.files.push(GitModpackFileEntry {
            path: "mods/MyCoolMod.jar".into(),
            side: GitModpackSide::Client,
            size: mod_bytes.len() as u64,
            sha256: sha256_bytes(mod_bytes),
            sha1: Some(sha1_bytes(mod_bytes)),
            sha512: None,
            preserve_if_exists: false,
            urls: vec![format!("{base_url}/MyCoolMod.jar")],
        });
        http_state
            .routes
            .lock()
            .unwrap()
            .insert("/MyCoolMod.jar".into(), mod_bytes.to_vec());
        http_state.routes.lock().unwrap().insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&manifest_v3).unwrap(),
        );
        let synced_v3 =
            sync_git_modpack(&dl, &synced.binding, &client_dir, &cache_dir, None, |_| {})
                .await
                .unwrap();
        assert!(client_dir.join("mods/MyCoolMod.jar").is_file());

        let mut manifest_v4 = manifest_v3.clone();
        manifest_v4.wave = "V4".into();
        manifest_v4.files.last_mut().unwrap().path = "mods/mycoolmod.jar".into();
        manifest_v4.archives.clear();
        let cmp_removed_arch =
            compare_manifest_against_binding(&synced_v3.binding, &manifest_v4).unwrap();
        assert!(cmp_removed_arch.updated_archives >= 2);
        http_state.routes.lock().unwrap().insert(
            "/modpack-manifest.json".into(),
            serde_json::to_vec(&manifest_v4).unwrap(),
        );
        let synced_v4 = sync_git_modpack(
            &dl,
            &synced_v3.binding,
            &client_dir,
            &cache_dir,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert!(
            client_dir.join("mods/mycoolmod.jar").is_file()
                || client_dir.join("mods/MyCoolMod.jar").is_file()
        );
        assert!(synced_v4
            .binding
            .managed_files
            .contains_key("mods/mycoolmod.jar"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    #[ignore = "live network"]
    async fn live_trihienkun_modpack_manifest_fetch_and_counts() {
        let dl = DownloadManager::new().unwrap();
        let (src, manifest) = fetch_git_modpack_manifest(
            &dl,
            DEFAULT_GIT_MODPACK_REPO,
            Some(DEFAULT_GIT_MODPACK_BRANCH),
        )
        .await
        .unwrap();
        assert_eq!(src.repo_slug, "PhamTriHien/TriHienKun_Modpack");
        assert_eq!(src.branch, "trihienkun-modpack");
        assert_eq!(manifest.wave, "V64");
        assert_eq!(manifest.minecraft_version, "26.4");
        let (cli_mods, cli_files, _) =
            manifest_side_counts(&manifest, GitModpackTargetSide::Client);
        let (srv_mods, srv_files, _) =
            manifest_side_counts(&manifest, GitModpackTargetSide::Server);
        assert_eq!(cli_mods, 722);
        assert_eq!(srv_mods, 625);
        assert!(cli_files > 722);
        assert!(srv_files > 625);
        assert_eq!(manifest.archives.len(), 7);
    }
}

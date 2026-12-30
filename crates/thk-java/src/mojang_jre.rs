use crate::distros::{
    acquire_runtime_install_lock, ensure_android_openjdk_java, ensure_fallback_distro_java,
    java_major_satisfies_requirement,
};
use crate::scanner::{
    find_java_executable_in_dir, probe_java_binary, scan_java_installations, JavaInstallation,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use thk_core::archive::is_safe_internal_symlink;
use thk_core::models::DownloadProgress;
use thk_core::paths::SafePath;
use thk_core::{DownloadManager, DownloadTask, ThkError, ThkResult};
use tokio_util::sync::CancellationToken;

pub const MOJANG_JRE_MANIFEST_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

#[derive(Debug, Clone)]
pub struct RequiredJavaSpec {
    pub component: String,
    pub major_version: u32,
}

impl RequiredJavaSpec {
    pub fn for_minecraft_version(
        mc_version: &str,
        manifest_component: Option<&str>,
        manifest_major: Option<u32>,
    ) -> Self {
        if let (Some(comp), Some(maj)) = (manifest_component, manifest_major) {
            if !comp.trim().is_empty() && maj > 0 {
                return Self {
                    component: comp.to_string(),
                    major_version: maj,
                };
            }
        }

        let major_ver = infer_java_major_from_mc_version(mc_version);
        let component = match major_ver {
            0..=8 => "jre-legacy",
            9..=16 => "java-runtime-alpha",
            17 => "java-runtime-gamma",
            18..=21 => "java-runtime-delta",
            _ => "java-runtime-epsilon",
        }
        .to_string();

        Self {
            component,
            major_version: major_ver,
        }
    }
}

pub fn infer_java_major_from_mc_version(mc_version: &str) -> u32 {
    let clean = mc_version.split('-').next().unwrap_or(mc_version).trim();
    let parts: Vec<u32> = clean
        .split('.')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();

    match parts.as_slice() {
        [first, ..] if *first >= 26 => 25,
        [first, ..] if *first >= 25 => 21,
        [1, minor, patch, ..] => {
            if *minor > 20 || (*minor == 20 && *patch >= 5) {
                21
            } else if *minor >= 18 {
                17
            } else if *minor == 17 {
                16
            } else {
                8
            }
        }
        [1, minor] => {
            if *minor > 20 {
                21
            } else if *minor >= 18 {
                17
            } else if *minor == 17 {
                16
            } else {
                8
            }
        }
        _ => 21,
    }
}

#[derive(Deserialize)]
struct MojangRuntimeComponentEntry {
    manifest: MojangManifestRef,
}

#[derive(Deserialize)]
struct MojangManifestRef {
    url: String,
}

#[derive(Deserialize)]
pub(crate) struct MojangFilesManifest {
    pub(crate) files: HashMap<String, MojangRuntimeFile>,
}

#[derive(Deserialize)]
pub(crate) struct MojangRuntimeFile {
    #[serde(rename = "type")]
    pub(crate) entry_type: String,
    #[serde(default)]
    pub(crate) executable: bool,
    #[serde(default)]
    pub(crate) target: Option<String>,
    pub(crate) downloads: Option<MojangFileDownloads>,
}

#[derive(Deserialize)]
pub(crate) struct MojangFileDownloads {
    pub(crate) raw: Option<MojangRawDownload>,
}

#[derive(Deserialize)]
pub(crate) struct MojangRawDownload {
    pub(crate) url: String,
    pub(crate) sha1: String,
    pub(crate) size: u64,
}

const MOJANG_JRE_COMPLETE_MARKER: &str = ".thk-jre-complete";

struct MojangStageGuard {
    staging_dir: Option<PathBuf>,
}

impl Drop for MojangStageGuard {
    fn drop(&mut self) {
        if let Some(ref dir) = self.staging_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn has_complete_mojang_jre_marker(dir: &Path) -> bool {
    if dir.join(MOJANG_JRE_COMPLETE_MARKER).is_file() {
        return true;
    }
    let has_release = dir.join("release").is_file()
        || dir.join("Contents").join("Home").join("release").is_file()
        || dir
            .join("jre.bundle")
            .join("Contents")
            .join("Home")
            .join("release")
            .is_file();
    if !has_release {
        return false;
    }
    [
        dir.join("lib").join("modules"),
        dir.join("lib").join("rt.jar"),
        dir.join("jre").join("lib").join("rt.jar"),
        dir.join("Contents")
            .join("Home")
            .join("lib")
            .join("modules"),
        dir.join("jre.bundle")
            .join("Contents")
            .join("Home")
            .join("lib")
            .join("modules"),
    ]
    .iter()
    .any(|p| p.is_file())
}

pub async fn ensure_mojang_java<F>(
    downloader: &DownloadManager,
    runtimes_dir: &Path,
    spec: &RequiredJavaSpec,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<JavaInstallation>
where
    F: Fn(DownloadProgress) + Send + Sync + 'static,
{
    if cfg!(target_os = "android") {
        return ensure_android_openjdk_java(downloader, runtimes_dir, spec, cancel, on_progress)
            .await;
    }
    if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }

    let target_dir = SafePath::resolve_child(runtimes_dir, &spec.component)?;
    let install_guard = acquire_runtime_install_lock(&target_dir).await;
    if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }
    let existing_check_dir = target_dir.clone();
    let req_major_check = spec.major_version;
    if let Ok(Some(info)) = tokio::task::spawn_blocking(move || {
        if !has_complete_mojang_jre_marker(&existing_check_dir) {
            return None;
        }
        let existing_bin = find_java_executable_in_dir(&existing_check_dir, 4)?;
        let info = probe_java_binary(&existing_bin, true).ok()?;
        java_major_satisfies_requirement(info.major_version, req_major_check).then_some(info)
    })
    .await
    {
        return Ok(info);
    }

    let progress_cb = std::sync::Arc::new(on_progress);
    let mojang_cb = {
        let cb = std::sync::Arc::clone(&progress_cb);
        move |p| cb(p)
    };
    let staged_res = install_mojang_java_staged(
        downloader,
        runtimes_dir,
        &target_dir,
        spec,
        cancel.clone(),
        mojang_cb,
    )
    .await;
    drop(install_guard);

    match staged_res {
        Ok(inst) => Ok(inst),
        Err(ThkError::Cancelled) => Err(ThkError::Cancelled),
        Err(mojang_err) => {
            if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
                return Err(ThkError::Cancelled);
            }
            tracing::warn!(
                %mojang_err,
                component = %spec.component,
                required_major = spec.major_version,
                "Mojang JRE installation failed; trying system and native JRE fallbacks"
            );

            let runtimes_owned = runtimes_dir.to_path_buf();
            let req_major = spec.major_version;
            if let Ok(Some(installed)) = tokio::task::spawn_blocking(move || {
                let mut list = scan_java_installations(&runtimes_owned);
                list.sort_by_key(|j| (j.major_version != req_major, j.major_version));
                list.into_iter()
                    .find(|j| java_major_satisfies_requirement(j.major_version, req_major))
            })
            .await
            {
                return Ok(installed);
            }

            let fb_cb = {
                let cb = std::sync::Arc::clone(&progress_cb);
                move |p| cb(p)
            };
            ensure_fallback_distro_java(downloader, runtimes_dir, spec.major_version, cancel, fb_cb)
                .await
                .map_err(|fb_err| {
                    ThkError::Java(format!(
                        "Mojang runtime '{}' failed ({mojang_err}) and fallback JRE install failed: {fb_err}",
                        spec.component
                    ))
                })
        }
    }
}

async fn install_mojang_java_staged<F>(
    downloader: &DownloadManager,
    runtimes_dir: &Path,
    target_dir: &Path,
    spec: &RequiredJavaSpec,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<JavaInstallation>
where
    F: Fn(DownloadProgress) + Send + Sync + 'static,
{
    let all_platforms: HashMap<String, HashMap<String, Vec<MojangRuntimeComponentEntry>>> =
        downloader.get_json(MOJANG_JRE_MANIFEST_URL).await?;

    let platform_key = mojang_platform_key();
    let comp_entries = all_platforms
        .get(platform_key)
        .and_then(|m| m.get(&spec.component))
        .filter(|v| !v.is_empty())
        .or_else(|| {
            mojang_fallback_platform_key()
                .and_then(|fb| all_platforms.get(fb))
                .and_then(|m| m.get(&spec.component))
                .filter(|v| !v.is_empty())
        })
        .ok_or_else(|| {
            ThkError::Java(format!(
                "Mojang runtime '{}' is unavailable on platform '{platform_key}'",
                spec.component
            ))
        })?;

    let files_manifest: MojangFilesManifest =
        downloader.get_json(&comp_entries[0].manifest.url).await?;

    tokio::fs::create_dir_all(runtimes_dir).await?;
    let comp_slug = SafePath::slugify_dir_name(&spec.component);
    let staging_dir = SafePath::resolve_child(
        runtimes_dir,
        format!(".thk-mojang-{comp_slug}-{}", uuid::Uuid::new_v4()),
    )?;
    tokio::fs::create_dir_all(&staging_dir).await?;
    let mut stage_guard = MojangStageGuard {
        staging_dir: Some(staging_dir.clone()),
    };

    let mut tasks = Vec::new();
    let mut exec_paths = Vec::new();
    let mut pending_links: Vec<(PathBuf, PathBuf)> = Vec::new();

    for (rel_path, entry) in files_manifest.files {
        let dest = SafePath::resolve_child(&staging_dir, &rel_path)?;
        match entry.entry_type.as_str() {
            "directory" => {
                tokio::fs::create_dir_all(&dest).await?;
            }
            "file" => {
                if let Some(raw) = entry.downloads.and_then(|d| d.raw) {
                    let mut task = DownloadTask::new(raw.url, dest.clone());
                    task.expected_sha1 = Some(raw.sha1);
                    task.expected_size = Some(raw.size);
                    task.label = format!("JRE {}", spec.component);
                    tasks.push(task);
                    if entry.executable {
                        exec_paths.push(dest);
                    }
                }
            }
            "link" => {
                if let Some(link_target) = entry.target {
                    let target_path = PathBuf::from(&link_target);
                    if is_safe_internal_symlink(&staging_dir, &dest, &target_path) {
                        pending_links.push((target_path, dest));
                    }
                }
            }
            _ => {}
        }
    }

    downloader
        .download_batch(
            &format!("Installing Mojang Java {}", spec.major_version),
            tasks,
            12,
            cancel.clone(),
            on_progress,
        )
        .await?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (link_target, dest) in pending_links {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let _ = std::fs::remove_file(&dest);
            std::os::unix::fs::symlink(&link_target, &dest)?;
        }
        for exe in exec_paths {
            if let Ok(meta) = std::fs::metadata(&exe) {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o755);
                let _ = std::fs::set_permissions(&exe, perms);
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (exec_paths, pending_links);

    if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }

    let staging_probe_dir = staging_dir.clone();
    let comp_label = spec.component.clone();
    let (rel_bin, mut staged_probe) =
        tokio::task::spawn_blocking(move || -> ThkResult<(PathBuf, JavaInstallation)> {
            let staged_bin =
                find_java_executable_in_dir(&staging_probe_dir, 4).ok_or_else(|| {
                    ThkError::Java(format!(
                        "Java binary not found after downloading Mojang component '{comp_label}'"
                    ))
                })?;
            let rel = staged_bin
                .strip_prefix(&staging_probe_dir)
                .map(Path::to_path_buf)
                .map_err(|_| {
                    ThkError::Java("Staged Mojang Java binary escaped staging directory".into())
                })?;
            let probe = probe_java_binary(&staged_bin, true)?;
            Ok((rel, probe))
        })
        .await
        .map_err(|e| ThkError::Java(format!("Mojang Java probe worker failed: {e}")))??;
    if !java_major_satisfies_requirement(staged_probe.major_version, spec.major_version) {
        return Err(ThkError::Java(format!(
            "Mojang component '{}' provides Java {}, but Java {} is required",
            spec.component, staged_probe.major_version, spec.major_version
        )));
    }

    tokio::fs::write(
        staging_dir.join(MOJANG_JRE_COMPLETE_MARKER),
        format!("{}\n", staged_probe.full_version),
    )
    .await?;

    let backup_dir = if target_dir.exists() {
        let bkp = SafePath::resolve_child(
            runtimes_dir,
            format!(".thk-mojang-bkp-{}", uuid::Uuid::new_v4()),
        )?;
        crate::distros::rename_dir_with_retry(target_dir, &bkp).await?;
        Some(bkp)
    } else {
        None
    };

    if let Err(err) = crate::distros::rename_dir_with_retry(&staging_dir, target_dir).await {
        if let Some(ref bkp) = backup_dir {
            let _ = crate::distros::rename_dir_with_retry(bkp, target_dir).await;
        }
        return Err(ThkError::Io(err));
    }
    stage_guard.staging_dir = None;
    if let Some(bkp) = backup_dir {
        let _ = tokio::fs::remove_dir_all(&bkp).await;
    }

    let java_bin = target_dir.join(rel_bin);
    if !java_bin.is_file() {
        return Err(ThkError::Java(format!(
            "Java binary not found inside installed Mojang component '{}'",
            spec.component
        )));
    }
    staged_probe.path = java_bin;
    Ok(staged_probe)
}

fn mojang_platform_key() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows-arm64"
    }
    #[cfg(all(target_os = "windows", not(target_arch = "aarch64")))]
    {
        "windows-x64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "mac-os-arm64"
    }
    #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
    {
        "mac-os"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-arm64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86"))]
    {
        "linux-i386"
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "x86", target_arch = "aarch64"))
    ))]
    {
        "linux"
    }
    #[cfg(target_os = "android")]
    {
        "linux-arm64"
    }
}

fn mojang_fallback_platform_key() -> Option<&'static str> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("mac-os")
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        Some("windows-x64")
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "aarch64")
    )))]
    {
        None
    }
}

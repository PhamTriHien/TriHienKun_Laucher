use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;
use thk_core::hash::sha256_file;
use thk_core::{SafePath, ThkError, ThkResult};

pub const MANIFEST_FILE_NAME: &str = ".thk-modsync-manifest.json";
pub const MANIFEST_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModSourceMeta {
    pub sync_id: String,
    pub source_name: String,
    pub game_version: String,
    pub loader: String,
    pub loader_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModSyncFileEntry {
    pub file_name: String,
    pub base_name: String,
    pub enabled: bool,
    pub size: u64,
    pub sha256: String,
    pub modified_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModSyncManifest {
    pub version: u8,
    pub sync_id: String,
    pub revision: u64,
    pub source_name: String,
    pub game_version: String,
    pub loader: String,
    pub loader_version: Option<String>,
    pub generated_at_unix: i64,
    pub total_bytes: u64,
    pub files: Vec<ModSyncFileEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct ModDirectoryIndex {
    cache: HashMap<String, (u64, i64, String)>,
    pub revision: u64,
    last_signature: Vec<(String, u64, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncPlan {
    pub to_download: Vec<ModSyncFileEntry>,
    pub to_rename: Vec<(String, String)>,
    pub to_delete: Vec<String>,
    pub skipped_count: usize,
    pub total_download_bytes: u64,
}

impl SyncPlan {
    pub fn has_changes(&self) -> bool {
        !self.to_download.is_empty() || !self.to_rename.is_empty() || !self.to_delete.is_empty()
    }
}

pub fn parse_mod_filename(name: &str) -> Option<(String, bool)> {
    if name.starts_with('.') {
        return None;
    }
    if SafePath::validate_single_name(name).is_err() {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".jar.disabled") {
        let base_len = name.len() - ".disabled".len();
        return Some((name[..base_len].to_string(), false));
    }
    if lower.ends_with(".jar") {
        return Some((name.to_string(), true));
    }
    None
}

pub fn is_valid_mod_sync_filename(name: &str) -> bool {
    parse_mod_filename(name).is_some()
}

pub fn toggle_twin_filename(name: &str) -> Option<String> {
    let (base, enabled) = parse_mod_filename(name)?;
    if enabled {
        Some(format!("{base}.disabled"))
    } else {
        Some(base)
    }
}

fn system_time_to_unix(ts: std::io::Result<std::time::SystemTime>) -> i64 {
    ts.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

impl ModDirectoryIndex {
    pub fn refresh(
        &mut self,
        mods_dir: &Path,
        meta: &ModSourceMeta,
    ) -> ThkResult<(ModSyncManifest, bool)> {
        if mods_dir.exists() && !mods_dir.is_dir() {
            return Err(ThkError::InvalidInput(format!(
                "Mods path is not a directory: {}",
                mods_dir.display()
            )));
        }

        let mut next_cache: HashMap<String, (u64, i64, String)> = HashMap::new();
        let mut files = Vec::new();
        let mut total_bytes = 0u64;

        if mods_dir.is_dir() {
            for entry_res in fs::read_dir(mods_dir)? {
                let entry = entry_res?;
                let path = entry.path();
                let fs_meta = fs::symlink_metadata(&path)?;
                if fs_meta.file_type().is_symlink() || !fs_meta.is_file() {
                    continue;
                }
                let file_name = entry.file_name().to_string_lossy().to_string();
                let Some((base_name, enabled)) = parse_mod_filename(&file_name) else {
                    continue;
                };
                let size = fs_meta.len();
                let modified_unix = system_time_to_unix(fs_meta.modified());
                let sha256 = match self.cache.get(&file_name) {
                    Some((c_size, c_mtime, c_sha))
                        if *c_size == size && *c_mtime == modified_unix =>
                    {
                        c_sha.clone()
                    }
                    _ => sha256_file(&path)?,
                };
                next_cache.insert(file_name.clone(), (size, modified_unix, sha256.clone()));
                total_bytes = total_bytes.saturating_add(size);
                files.push(ModSyncFileEntry {
                    file_name,
                    base_name,
                    enabled,
                    size,
                    sha256,
                    modified_unix,
                });
            }
        }

        self.cache = next_cache;
        files.sort_by(|a, b| {
            a.file_name
                .to_ascii_lowercase()
                .cmp(&b.file_name.to_ascii_lowercase())
                .then_with(|| a.file_name.cmp(&b.file_name))
        });

        let signature: Vec<(String, u64, String)> = files
            .iter()
            .map(|f| (f.file_name.clone(), f.size, f.sha256.clone()))
            .collect();
        let changed = self.revision == 0 || signature != self.last_signature;
        if changed {
            self.revision = self.revision.saturating_add(1);
            self.last_signature = signature;
        }

        let manifest = ModSyncManifest {
            version: MANIFEST_VERSION,
            sync_id: meta.sync_id.clone(),
            revision: self.revision,
            source_name: meta.source_name.clone(),
            game_version: meta.game_version.clone(),
            loader: meta.loader.clone(),
            loader_version: meta.loader_version.clone(),
            generated_at_unix: chrono::Utc::now().timestamp(),
            total_bytes,
            files,
        };
        Ok((manifest, changed))
    }
}

pub fn scan_local_mod_hashes(local_mods_dir: &Path) -> ThkResult<HashMap<String, (u64, String)>> {
    if local_mods_dir.exists() && !local_mods_dir.is_dir() {
        return Err(ThkError::InvalidInput(format!(
            "Target mods path is not a directory: {}",
            local_mods_dir.display()
        )));
    }
    let mut local = HashMap::new();
    if !local_mods_dir.is_dir() {
        return Ok(local);
    }
    for entry_res in fs::read_dir(local_mods_dir)? {
        let entry = entry_res?;
        let path = entry.path();
        let fs_meta = fs::symlink_metadata(&path)?;
        if fs_meta.file_type().is_symlink() || !fs_meta.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        if parse_mod_filename(&file_name).is_none() {
            continue;
        }
        let sha256 = sha256_file(&path)?;
        local.insert(file_name, (fs_meta.len(), sha256));
    }
    Ok(local)
}

pub fn compute_sync_plan(
    local_mods_dir: &Path,
    manifest: &ModSyncManifest,
    mirror_delete_extra: bool,
) -> ThkResult<SyncPlan> {
    if manifest.version != MANIFEST_VERSION {
        return Err(ThkError::InvalidInput(format!(
            "Unsupported mod manifest version: v{}",
            manifest.version
        )));
    }

    let local_files = scan_local_mod_hashes(local_mods_dir)?;
    let mut remote_exact_names = HashSet::new();
    let mut valid_entries = Vec::with_capacity(manifest.files.len());
    for entry in &manifest.files {
        if parse_mod_filename(&entry.file_name).is_none()
            || entry.sha256.len() != 64
            || !entry.sha256.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(ThkError::InvalidInput(format!(
                "Invalid mod entry in remote manifest: {}",
                entry.file_name
            )));
        }
        if !remote_exact_names.insert(entry.file_name.to_ascii_lowercase()) {
            return Err(ThkError::InvalidInput(format!(
                "Duplicate mod entry in remote manifest: {}",
                entry.file_name
            )));
        }
        valid_entries.push(entry.clone());
    }

    let mut claimed_local: HashSet<String> = HashSet::new();
    let mut plan = SyncPlan::default();

    for entry in &valid_entries {
        if let Some((local_size, local_sha)) = local_files.get(&entry.file_name) {
            if *local_size == entry.size && local_sha.eq_ignore_ascii_case(&entry.sha256) {
                claimed_local.insert(entry.file_name.clone());
                plan.skipped_count += 1;
                continue;
            }
        }

        if let Some(twin_name) = toggle_twin_filename(&entry.file_name) {
            if !remote_exact_names.contains(&twin_name.to_ascii_lowercase())
                && !claimed_local.contains(&twin_name)
            {
                if let Some((local_size, local_sha)) = local_files.get(&twin_name) {
                    if *local_size == entry.size && local_sha.eq_ignore_ascii_case(&entry.sha256) {
                        claimed_local.insert(twin_name.clone());
                        plan.to_rename.push((twin_name, entry.file_name.clone()));
                        continue;
                    }
                }
            }
        }

        plan.total_download_bytes = plan.total_download_bytes.saturating_add(entry.size);
        plan.to_download.push(entry.clone());
    }

    plan.to_download.sort_by(|a, b| {
        b.size
            .cmp(&a.size)
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    if mirror_delete_extra {
        let mut to_delete: Vec<String> = local_files
            .keys()
            .filter(|name| {
                !claimed_local.contains(*name)
                    && !remote_exact_names.contains(&name.to_ascii_lowercase())
            })
            .cloned()
            .collect();
        to_delete.sort();
        plan.to_delete = to_delete;
    }

    Ok(plan)
}

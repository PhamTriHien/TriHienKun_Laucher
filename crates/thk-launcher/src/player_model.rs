use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use thk_core::models::{
    Account, ContentKind, CustomModelEngine, DownloadProgress, GameProfile, LoaderType,
};
use thk_core::{Database, DownloadManager, SafePath, ThkError, ThkResult};
use thk_mods::install_modrinth_content;
use thk_mods::modrinth::{get_modrinth_project, get_modrinth_versions};
use tokio_util::sync::CancellationToken;

const FABRIC_API_MODRINTH_ID: &str = "P7dR8mSH";
const CPM_MAGIC_HEADER: u8 = 0x53;
const MAX_EXTRACT_FILES: usize = 512;
const MAX_EXTRACT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomModelInjectionOutcome {
    pub engine: CustomModelEngine,
    pub mod_installed_now: bool,
    pub mod_already_present: bool,
    pub deployed_path: PathBuf,
    pub warning: Option<String>,
}

pub fn detect_custom_model_engine(path: &Path) -> ThkResult<CustomModelEngine> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "cpmmodel" => Ok(CustomModelEngine::Cpm),
        "bbmodel" => Ok(CustomModelEngine::Figura),
        "ysm" => Ok(CustomModelEngine::Ysm),
        "zip" => {
            let file = fs::File::open(path)?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| ThkError::InvalidInput(format!("Tệp .zip model không hợp lệ: {e}")))?;
            let mut has_avatar = false;
            let mut has_ysm = false;
            let mut has_cpm = false;
            for i in 0..archive.len() {
                let entry = archive
                    .by_index(i)
                    .map_err(|e| ThkError::InvalidInput(format!("Lỗi đọc tệp .zip: {e}")))?;
                if entry.is_dir() {
                    continue;
                }
                let lower = entry
                    .name()
                    .map_err(|e| ThkError::InvalidInput(format!("Lỗi đọc tên mục .zip: {e}")))?
                    .to_ascii_lowercase();
                let fname = Path::new(&lower)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if fname == "avatar.json" || fname == "avatar.jsonc" || lower.ends_with(".bbmodel")
                {
                    has_avatar = true;
                } else if fname == "ysm.json"
                    || lower.ends_with(".geo.json")
                    || fname == "main.json"
                {
                    has_ysm = true;
                } else if lower.ends_with(".cpmmodel") {
                    has_cpm = true;
                }
            }
            if has_avatar {
                Ok(CustomModelEngine::Figura)
            } else if has_ysm {
                Ok(CustomModelEngine::Ysm)
            } else if has_cpm {
                Ok(CustomModelEngine::Cpm)
            } else {
                Err(ThkError::InvalidInput(
                    "Không nhận diện được định dạng model 3D trong tệp .zip".into(),
                ))
            }
        }
        _ => Err(ThkError::InvalidInput(format!(
            "Định dạng model 3D không được hỗ trợ: {}",
            path.display()
        ))),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare_and_inject_custom_player_model<F, L>(
    downloader: &DownloadManager,
    db: &Database,
    profile: &GameProfile,
    account: &Account,
    cancel: Option<CancellationToken>,
    on_progress: F,
    on_log: L,
) -> ThkResult<Option<CustomModelInjectionOutcome>>
where
    F: Fn(DownloadProgress) + Send + Sync + Clone + 'static,
    L: Fn(String),
{
    let Some(ref model_path) = account.custom_model_path else {
        return Ok(None);
    };
    if !model_path.is_file() {
        on_log(format!(
            "[THK] Cảnh báo: Không tìm thấy tệp Model 3D tại '{}'. Bỏ qua bước nhúng model.",
            model_path.display()
        ));
        return Ok(None);
    }
    if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }

    let engine = match account.custom_model_engine {
        Some(e) => e,
        None => {
            let probe_path = model_path.to_path_buf();
            tokio::task::spawn_blocking(move || detect_custom_model_engine(&probe_path))
                .await
                .map_err(|e| {
                    ThkError::Process(format!("3D model inspection worker failed: {e}"))
                })??
        }
    };

    if profile.loader == LoaderType::Vanilla {
        on_log(format!(
            "[THK] Cảnh báo: Model 3D ({}) không thể nhúng vào profile Vanilla. Hãy tạo/chuyển profile sang Fabric, Forge, NeoForge hoặc Quilt để tự động cài mod {} và nhúng model.",
            engine.display_name(),
            engine.mod_display_title()
        ));
        return Ok(None);
    }

    let mut warning: Option<String> = None;
    let (mod_already_present, mod_installed_now) = match ensure_engine_mod_installed(
        downloader,
        db,
        profile,
        engine,
        cancel.clone(),
        on_progress,
        &on_log,
    )
    .await
    {
        Ok(res) => res,
        Err(ThkError::Cancelled) => return Err(ThkError::Cancelled),
        Err(err) => {
            let msg = format!(
                "Không thể tự động tải mod {} cho {} {}: {err}",
                engine.mod_display_title(),
                profile.loader.as_str(),
                profile.game_version
            );
            on_log(format!("[THK] Cảnh báo: {msg}"));
            warning = Some(msg);
            (false, false)
        }
    };

    if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(ThkError::Cancelled);
    }

    let inst_owned = profile.instance_path.clone();
    let model_owned = model_path.to_path_buf();
    let uname_owned = account.username.clone();
    let deployed_path = tokio::task::spawn_blocking(move || {
        deploy_custom_model_into_instance(&inst_owned, &model_owned, engine, &uname_owned)
    })
    .await
    .map_err(|e| ThkError::Process(format!("3D model deploy worker failed: {e}")))??;

    on_log(format!(
        "[THK] Đã nhúng Model 3D ({}) vào '{}'. {}",
        engine.display_name(),
        deployed_path.display(),
        engine.in_game_activation_hint(true)
    ));

    Ok(Some(CustomModelInjectionOutcome {
        engine,
        mod_installed_now,
        mod_already_present,
        deployed_path,
        warning,
    }))
}

async fn ensure_engine_mod_installed<F, L>(
    downloader: &DownloadManager,
    db: &Database,
    profile: &GameProfile,
    engine: CustomModelEngine,
    cancel: Option<CancellationToken>,
    on_progress: F,
    on_log: &L,
) -> ThkResult<(bool, bool)>
where
    F: Fn(DownloadProgress) + Send + Sync + Clone + 'static,
    L: Fn(String),
{
    let mods_dir = SafePath::resolve_child(&profile.instance_path, "mods")?;
    tokio::fs::create_dir_all(&mods_dir).await?;

    if profile.loader == LoaderType::Fabric
        && !is_mod_already_present(
            db,
            &profile.id,
            &mods_dir,
            FABRIC_API_MODRINTH_ID,
            &["fabric-api", "fabric_api", "quilted_fabric_api"],
        )
    {
        if let Err(err) = install_single_modrinth_mod(
            downloader,
            db,
            profile,
            FABRIC_API_MODRINTH_ID,
            "Fabric API",
            cancel.clone(),
            on_progress.clone(),
            on_log,
        )
        .await
        {
            if matches!(err, ThkError::Cancelled) {
                return Err(err);
            }
            on_log(format!(
                "[THK] Cảnh báo: Không thể tự động cài Fabric API đi kèm: {err}"
            ));
        }
    }

    let project_id = engine.modrinth_project_id();
    let jar_tokens = match engine {
        CustomModelEngine::Cpm => &[
            "customplayermodels",
            "custom-player-models",
            "custom_player_models",
            "cpm-",
            "-cpm-",
            "_cpm_",
        ][..],
        CustomModelEngine::Figura => &["figura"][..],
        CustomModelEngine::Ysm => &[
            "yesstevemodel",
            "yes_steve_model",
            "yes-steve-model",
            "ysm-",
            "-ysm-",
        ][..],
    };

    if is_mod_already_present(db, &profile.id, &mods_dir, project_id, jar_tokens) {
        on_log(format!(
            "[THK] Mod {} đã sẵn sàng trong thư mục mods/.",
            engine.mod_display_title()
        ));
        return Ok((true, false));
    }

    install_single_modrinth_mod(
        downloader,
        db,
        profile,
        project_id,
        engine.mod_display_title(),
        cancel,
        on_progress,
        on_log,
    )
    .await?;

    Ok((false, true))
}

#[allow(clippy::too_many_arguments)]
async fn install_single_modrinth_mod<F, L>(
    downloader: &DownloadManager,
    db: &Database,
    profile: &GameProfile,
    project_id: &str,
    display_name: &str,
    cancel: Option<CancellationToken>,
    on_progress: F,
    on_log: &L,
) -> ThkResult<()>
where
    F: Fn(DownloadProgress) + Send + Sync + 'static,
    L: Fn(String),
{
    let versions = get_modrinth_versions(
        downloader,
        project_id,
        Some(&profile.game_version),
        Some(profile.loader),
    )
    .await?;

    let selected = versions
        .iter()
        .find(|v| v.release_channel == "release")
        .cloned()
        .or_else(|| versions.into_iter().next())
        .ok_or_else(|| {
            ThkError::Provider(format!(
                "Modrinth chưa có bản {} hỗ trợ Minecraft {} ({})",
                display_name,
                profile.game_version,
                profile.loader.as_str()
            ))
        })?;

    let project = get_modrinth_project(downloader, project_id).await?;
    on_log(format!(
        "[THK] Đang tự động tải mod {} ({}) cho Minecraft {} ({})...",
        project.summary.title,
        selected.version_number,
        profile.game_version,
        profile.loader.as_str()
    ));

    let installed = install_modrinth_content(
        downloader,
        db,
        profile,
        ContentKind::Mod,
        &project.summary,
        &selected,
        cancel,
        on_progress,
    )
    .await?;

    on_log(format!(
        "[THK] Đã cài đặt {} ({} tệp mod).",
        project.summary.title,
        installed.len()
    ));
    Ok(())
}

fn is_mod_already_present(
    db: &Database,
    profile_id: &str,
    mods_dir: &Path,
    project_id: &str,
    jar_tokens: &[&str],
) -> bool {
    if let Ok(records) = db.list_installed_content(profile_id, ContentKind::Mod) {
        for rec in records {
            if rec.enabled
                && rec.project_id == project_id
                && mods_dir.join(&rec.file_name).is_file()
            {
                return true;
            }
        }
    }

    let Ok(entries) = fs::read_dir(mods_dir) else {
        return false;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = fname.to_ascii_lowercase();
        if !lower.ends_with(".jar") {
            continue;
        }
        if jar_tokens.iter().any(|tok| lower.contains(tok)) {
            return true;
        }
    }
    false
}

pub fn deploy_custom_model_into_instance(
    instance_path: &Path,
    source_model_path: &Path,
    engine: CustomModelEngine,
    account_username: &str,
) -> ThkResult<PathBuf> {
    let raw_stem = source_model_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("custom_model");
    let safe_slug = sanitize_model_slug(raw_stem);

    match engine {
        CustomModelEngine::Cpm => deploy_cpm_model(instance_path, source_model_path, &safe_slug),
        CustomModelEngine::Figura => deploy_figura_avatar(
            instance_path,
            source_model_path,
            &safe_slug,
            account_username,
        ),
        CustomModelEngine::Ysm => deploy_ysm_model(instance_path, source_model_path, &safe_slug),
    }
}

fn deploy_cpm_model(
    instance_path: &Path,
    source_model_path: &Path,
    safe_slug: &str,
) -> ThkResult<PathBuf> {
    let models_dir = SafePath::resolve_child(instance_path, "player_models")?;
    fs::create_dir_all(&models_dir)?;

    let file_name = format!("{safe_slug}.cpmmodel");
    let dest = SafePath::resolve_child(&models_dir, &file_name)?;

    let ext = source_model_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let payload = if ext == "zip" {
        extract_first_cpm_from_zip(source_model_path)?
    } else {
        fs::read(source_model_path)?
    };

    if payload.first().copied() != Some(CPM_MAGIC_HEADER) {
        return Err(ThkError::InvalidInput(
            "Tệp .cpmmodel không hợp lệ (thiếu byte đầu chuẩn 0x53)".into(),
        ));
    }
    fs::write(&dest, payload)?;

    // Merge "selectedModel" into <instance>/config/cpm.json preserving all existing CPM config keys.
    let config_dir = SafePath::resolve_child(instance_path, "config")?;
    fs::create_dir_all(&config_dir)?;
    let cpm_json_path = SafePath::resolve_child(&config_dir, "cpm.json")?;
    let mut root_obj = if cpm_json_path.is_file() {
        fs::read_to_string(&cpm_json_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    } else {
        serde_json::Map::new()
    };
    root_obj.insert(
        "selectedModel".to_string(),
        serde_json::Value::String(file_name),
    );
    let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(root_obj))
        .map_err(|e| ThkError::InvalidInput(format!("Lỗi tạo config/cpm.json: {e}")))?;
    let tmp_path = SafePath::resolve_child(&config_dir, "cpm.json.tmp")?;
    fs::write(&tmp_path, serialized.as_bytes())?;
    fs::rename(&tmp_path, &cpm_json_path)?;

    Ok(dest)
}

fn extract_first_cpm_from_zip(zip_path: &Path) -> ThkResult<Vec<u8>> {
    let file = fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| ThkError::InvalidInput(format!("Lỗi mở tệp .zip CPM: {e}")))?;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| ThkError::InvalidInput(format!("Lỗi đọc mục .zip: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry
            .name()
            .map_err(|e| ThkError::InvalidInput(format!("Lỗi đọc tên mục .zip: {e}")))?
            .into_owned();
        validate_zip_rel_path(&entry_name)?;
        if entry_name.to_ascii_lowercase().ends_with(".cpmmodel") {
            let mut buf = Vec::new();
            entry.take(MAX_EXTRACT_BYTES).read_to_end(&mut buf)?;
            return Ok(buf);
        }
    }
    Err(ThkError::InvalidInput(
        "Không tìm thấy tệp .cpmmodel trong tệp .zip".into(),
    ))
}

fn deploy_figura_avatar(
    instance_path: &Path,
    source_model_path: &Path,
    safe_slug: &str,
    account_username: &str,
) -> ThkResult<PathBuf> {
    let avatars_root = SafePath::resolve_child(instance_path, "figura/avatars")?;
    fs::create_dir_all(&avatars_root)?;
    let folder_name = format!("thk_{safe_slug}");
    let avatar_dir = SafePath::resolve_child(&avatars_root, &folder_name)?;
    if avatar_dir.exists() {
        fs::remove_dir_all(&avatar_dir)?;
    }
    fs::create_dir_all(&avatar_dir)?;

    let ext = source_model_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "zip" {
        extract_zip_into_clean_dir(source_model_path, &avatar_dir)?;
        flatten_single_subdir_if_needed(&avatar_dir)?;
    } else {
        let bb_name = format!("{safe_slug}.bbmodel");
        let bb_dest = SafePath::resolve_child(&avatar_dir, &bb_name)?;
        fs::copy(source_model_path, &bb_dest)?;

        let script_path = SafePath::resolve_child(&avatar_dir, "script.lua")?;
        fs::write(
            &script_path,
            "vanilla_model.PLAYER:setVisible(false)\nvanilla_model.ARMOR:setVisible(false)\n",
        )?;
    }

    let has_manifest =
        avatar_dir.join("avatar.json").is_file() || avatar_dir.join("avatar.jsonc").is_file();
    if !has_manifest {
        let display_name = source_model_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(safe_slug);
        let author = if account_username.trim().is_empty() {
            "Player"
        } else {
            account_username.trim()
        };
        let manifest = serde_json::json!({
            "name": display_name,
            "description": "Custom 3D Player Model",
            "authors": [author],
            "color": "#10b981"
        });
        let manifest_path = SafePath::resolve_child(&avatar_dir, "avatar.json")?;
        let raw = serde_json::to_string_pretty(&manifest)
            .map_err(|e| ThkError::InvalidInput(format!("Lỗi tạo avatar.json: {e}")))?;
        fs::write(&manifest_path, raw.as_bytes())?;
    }

    Ok(avatar_dir)
}

fn deploy_ysm_model(
    instance_path: &Path,
    source_model_path: &Path,
    safe_slug: &str,
) -> ThkResult<PathBuf> {
    let custom_dir = SafePath::resolve_child(instance_path, "config/yes_steve_model/custom")?;
    fs::create_dir_all(&custom_dir)?;

    let ext = source_model_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|e| e == "ysm" || e == "zip")
        .unwrap_or_else(|| "ysm".to_string());

    let dest = SafePath::resolve_child(&custom_dir, format!("{safe_slug}.{ext}"))?;
    fs::copy(source_model_path, &dest)?;
    Ok(dest)
}

fn extract_zip_into_clean_dir(zip_path: &Path, dest_dir: &Path) -> ThkResult<()> {
    let file = fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| ThkError::InvalidInput(format!("Tệp .zip avatar không hợp lệ: {e}")))?;

    if archive.len() > MAX_EXTRACT_FILES {
        return Err(ThkError::InvalidInput(format!(
            "Gói avatar chứa quá nhiều tệp ({}, tối đa {})",
            archive.len(),
            MAX_EXTRACT_FILES
        )));
    }

    let mut total_bytes = 0u64;
    let mut seen_paths = HashSet::new();

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| ThkError::InvalidInput(format!("Lỗi đọc mục .zip: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| ThkError::InvalidInput(format!("Lỗi đọc tên mục .zip: {e}")))?
            .into_owned();
        if raw_name.is_empty() || raw_name.starts_with("__MACOSX/") {
            continue;
        }
        let rel = validate_zip_rel_path(&raw_name)?;
        if entry.is_dir() {
            let dir_target = SafePath::resolve_child(dest_dir, &rel)?;
            fs::create_dir_all(&dir_target)?;
            continue;
        }
        if !seen_paths.insert(rel.clone()) {
            continue;
        }
        let target = SafePath::resolve_child(dest_dir, &rel)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let remaining = MAX_EXTRACT_BYTES.saturating_sub(total_bytes);
        let mut out_file = fs::File::create(&target)?;
        let mut limited = entry.take(remaining.saturating_add(1));
        let read_n = std::io::copy(&mut limited, &mut out_file)?;
        drop(out_file);
        total_bytes = total_bytes.saturating_add(read_n);
        if total_bytes > MAX_EXTRACT_BYTES {
            let _ = fs::remove_file(&target);
            return Err(ThkError::InvalidInput(
                "Dung lượng giải nén avatar vượt quá giới hạn 128 MB".into(),
            ));
        }
    }
    Ok(())
}

fn flatten_single_subdir_if_needed(dir: &Path) -> ThkResult<()> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|ent| ent.path()))
        .collect();
    if entries.len() != 1 || !entries[0].is_dir() {
        return Ok(());
    }
    let inner = &entries[0];
    let has_direct_avatar_content = inner.join("avatar.json").is_file()
        || inner.join("avatar.jsonc").is_file()
        || fs::read_dir(inner)
            .ok()
            .map(|rd| {
                rd.filter_map(Result::ok).any(|e| {
                    e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("bbmodel"))
                })
            })
            .unwrap_or(false);
    if !has_direct_avatar_content {
        return Ok(());
    }

    thk_core::archive::flatten_single_subdir(dir)
}

fn validate_zip_rel_path(raw: &str) -> ThkResult<PathBuf> {
    if raw.contains('\0') {
        return Err(ThkError::PathTraversal(PathBuf::from(raw)));
    }
    let normalized = raw.replace('\\', "/");
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.is_empty() || s == "." || s == ".." {
                    return Err(ThkError::PathTraversal(PathBuf::from(raw)));
                }
                out.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ThkError::PathTraversal(PathBuf::from(raw)));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(ThkError::PathTraversal(PathBuf::from(raw)));
    }
    Ok(out)
}

fn sanitize_model_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.chars() {
        if out.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '.') && !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches(|c| c == '_' || c == '-');
    if trimmed.is_empty() {
        "custom_model".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use thk_core::models::{AccountType, SkinVariant};
    use uuid::Uuid;

    #[test]
    fn deploys_cpm_model_and_merges_existing_cpm_json() {
        let temp = std::env::temp_dir().join(format!("thk-pm-cpm-{}", Uuid::new_v4()));
        let inst = temp.join("instance");
        fs::create_dir_all(inst.join("config")).unwrap();
        fs::write(
            inst.join("config").join("cpm.json"),
            r#"{"titleScreenButton": true, "friendSettings": {"max": 4}}"#,
        )
        .unwrap();

        let src = temp.join("Dragon Knight.cpmmodel");
        fs::write(&src, [0x53, 0x00, 0x04, b'T', b'e', b's', b't', 0x01]).unwrap();

        let deployed =
            deploy_custom_model_into_instance(&inst, &src, CustomModelEngine::Cpm, "Steve")
                .unwrap();
        assert_eq!(
            deployed,
            inst.join("player_models").join("dragon_knight.cpmmodel")
        );
        assert!(deployed.is_file());

        let cfg: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(inst.join("config/cpm.json")).unwrap())
                .unwrap();
        assert_eq!(cfg["selectedModel"], "dragon_knight.cpmmodel");
        assert_eq!(cfg["titleScreenButton"], true);
        assert_eq!(cfg["friendSettings"]["max"], 4);

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn deploys_figura_bbmodel_and_flattens_figura_zip_rejecting_zip_slip() {
        let temp = std::env::temp_dir().join(format!("thk-pm-fig-{}", Uuid::new_v4()));
        let inst = temp.join("instance");
        fs::create_dir_all(&inst).unwrap();

        // 1. Standalone .bbmodel
        let bb = temp.join("MechaSuit.bbmodel");
        fs::write(&bb, r#"{"name":"MechaSuit","elements":[]}"#).unwrap();
        let out_dir =
            deploy_custom_model_into_instance(&inst, &bb, CustomModelEngine::Figura, "TriHienKun")
                .unwrap();
        assert!(out_dir.join("mechasuit.bbmodel").is_file());
        assert!(out_dir.join("avatar.json").is_file());
        assert!(out_dir.join("script.lua").is_file());
        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out_dir.join("avatar.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["authors"][0], "TriHienKun");

        // 2. Wrapped Figura .zip flattens root dir
        let wrapped_zip = temp.join("FoxAvatar.zip");
        {
            let f = fs::File::create(&wrapped_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("FoxRoot/avatar.json", opts).unwrap();
            zw.write_all(br#"{"name":"Fox"}"#).unwrap();
            zw.start_file("FoxRoot/fox.bbmodel", opts).unwrap();
            zw.write_all(br#"{"elements":[]}"#).unwrap();
            zw.finish().unwrap();
        }
        let zip_out = deploy_custom_model_into_instance(
            &inst,
            &wrapped_zip,
            CustomModelEngine::Figura,
            "TriHienKun",
        )
        .unwrap();
        assert!(zip_out.join("avatar.json").is_file());
        assert!(zip_out.join("fox.bbmodel").is_file());
        assert!(!zip_out.join("FoxRoot").exists());

        // 3. Zip-Slip must fail
        let evil_zip = temp.join("EvilAvatar.zip");
        {
            let f = fs::File::create(&evil_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../../pwn.lua", opts).unwrap();
            zw.write_all(b"print('bad')").unwrap();
            zw.finish().unwrap();
        }
        assert!(deploy_custom_model_into_instance(
            &inst,
            &evil_zip,
            CustomModelEngine::Figura,
            "TriHienKun"
        )
        .is_err());

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn deploys_ysm_model_and_skips_vanilla_profiles_cleanly() {
        let temp = std::env::temp_dir().join(format!("thk-pm-ysm-{}", Uuid::new_v4()));
        let inst = temp.join("instance");
        fs::create_dir_all(&inst).unwrap();

        let ysm_file = temp.join("Cyber Maid.ysm");
        fs::write(&ysm_file, vec![0x59u8; 64]).unwrap();
        let deployed =
            deploy_custom_model_into_instance(&inst, &ysm_file, CustomModelEngine::Ysm, "Player1")
                .unwrap();
        assert_eq!(
            deployed,
            inst.join("config")
                .join("yes_steve_model")
                .join("custom")
                .join("cyber_maid.ysm")
        );
        assert!(deployed.is_file());

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let db = Database::open_in_memory().unwrap();
        let downloader = DownloadManager::new().unwrap();
        let profile = GameProfile {
            id: "p-van".into(),
            name: "Vanilla".into(),
            game_version: "1.21.4".into(),
            loader: LoaderType::Vanilla,
            loader_version: None,
            instance_path: inst.clone(),
            is_custom_path: true,
            ram_mb: 2048,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: None,
            window_height: None,
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 0,
            session_count: 0,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        let account = Account {
            id: "acc-1".into(),
            username: "Player1".into(),
            uuid: "00000000-0000-0000-0000-000000000001".into(),
            account_type: AccountType::Offline,
            skin_variant: SkinVariant::Wide,
            skin_url: None,
            cape_url: None,
            custom_skin_path: None,
            custom_cape_path: None,
            custom_elytra_path: None,
            custom_model_path: Some(ysm_file),
            custom_model_engine: Some(CustomModelEngine::Ysm),
            token_expires_at: None,
            oauth_client_id: None,
            created_at: 0,
        };
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let logs_cb = Arc::clone(&logs);
        let outcome = rt
            .block_on(prepare_and_inject_custom_player_model(
                &downloader,
                &db,
                &profile,
                &account,
                None,
                |_| {},
                move |line| logs_cb.lock().unwrap().push(line),
            ))
            .unwrap();
        assert!(outcome.is_none());
        assert!(logs.lock().unwrap().iter().any(|l| l.contains("Vanilla")));

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    #[ignore = "hits live Modrinth API and downloads real CPM/Figura/YSM + Fabric API jars"]
    fn live_modrinth_custom_model_auto_install_and_injection() {
        let temp = std::env::temp_dir().join(format!("thk-pm-live-{}", Uuid::new_v4()));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let downloader = DownloadManager::new().unwrap();

        let cases = [
            (
                "cpm",
                "1.21.4",
                CustomModelEngine::Cpm,
                "HeroKnight.cpmmodel",
                vec![0x53u8, 0x00, 0x04, b'H', b'e', b'r', b'o', 0x01, 0x02],
            ),
            (
                "figura",
                "1.21.4",
                CustomModelEngine::Figura,
                "CyberFox.bbmodel",
                br#"{"name":"CyberFox","resolution":{"width":64,"height":64},"elements":[{"uuid":"c1","from":[-4,0,-2],"to":[4,24,2],"uv_offset":[0,0]}]}"#.to_vec(),
            ),
            (
                "ysm",
                "1.21.1",
                CustomModelEngine::Ysm,
                "StarKnight.ysm",
                vec![0x59u8; 64],
            ),
        ];

        for (slug, mc_ver, engine, fname, payload) in cases {
            let inst = temp.join(format!("inst_{slug}"));
            fs::create_dir_all(&inst).unwrap();
            let src = temp.join(fname);
            fs::write(&src, &payload).unwrap();

            let db = Database::open_in_memory().unwrap();
            let profile = GameProfile {
                id: format!("p-live-{slug}"),
                name: format!("Live {slug}"),
                game_version: mc_ver.into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.16.10".into()),
                instance_path: inst.clone(),
                is_custom_path: true,
                ram_mb: 2048,
                java_path: None,
                jvm_args: String::new(),
                auto_perf_mods: false,
                icon_url: None,
                window_width: None,
                window_height: None,
                fullscreen: false,
                use_server_skin: false,
                multicore_boot_booster: true,
                total_play_seconds: 0,
                session_count: 0,
                crash_count: 0,
                last_played_at: None,
                created_at: 0,
            };
            db.upsert_profile(&profile).unwrap();

            let account = Account {
                id: format!("acc-live-{slug}"),
                username: "TriHienKun".into(),
                uuid: "00000000-0000-0000-0000-000000000001".into(),
                account_type: AccountType::Offline,
                skin_variant: SkinVariant::Wide,
                skin_url: None,
                cape_url: None,
                custom_skin_path: None,
                custom_cape_path: None,
                custom_elytra_path: None,
                custom_model_path: Some(src),
                custom_model_engine: Some(engine),
                token_expires_at: None,
                oauth_client_id: None,
                created_at: 0,
            };

            let first = rt
                .block_on(prepare_and_inject_custom_player_model(
                    &downloader,
                    &db,
                    &profile,
                    &account,
                    None,
                    |_| {},
                    |line| println!("[{slug}:1] {line}"),
                ))
                .unwrap()
                .expect("outcome");
            assert_eq!(first.engine, engine);
            assert!(
                first.mod_installed_now,
                "{slug} should install mod on first launch"
            );
            assert!(
                first.warning.is_none(),
                "{slug} warning: {:?}",
                first.warning
            );
            assert!(first.deployed_path.exists());

            let jars: Vec<_> = fs::read_dir(inst.join("mods"))
                .unwrap()
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("jar"))
                .collect();
            assert!(
                jars.len() >= 2,
                "{slug} should have Fabric API + model mod jars in mods/, found {}",
                jars.len()
            );

            let second = rt
                .block_on(prepare_and_inject_custom_player_model(
                    &downloader,
                    &db,
                    &profile,
                    &account,
                    None,
                    |_| {},
                    |line| println!("[{slug}:2] {line}"),
                ))
                .unwrap()
                .expect("second outcome");
            assert!(
                second.mod_already_present,
                "{slug} must detect already-installed mod"
            );
            assert!(
                !second.mod_installed_now,
                "{slug} must not reinstall mod on second launch"
            );
        }

        let _ = fs::remove_dir_all(&temp);
    }
}

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};
use thk_core::models::{ContentKind, DownloadProgress, GameProfile, LoaderType, ProviderSource};
use thk_core::{Database, DownloadManager, ThkError, ThkResult};
use thk_mods::{
    fetch_provider_versions, install_modrinth_content, search_provider, SearchQuery, SearchSort,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashCategory {
    FabricIncompatible,
    ForgeMissingDep,
    OutOfMemory,
    JavaVersionMismatch,
    JvmNativeCrash,
    JavaException,
    UnknownExitCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashFixAction {
    InstallMod,
    UpdateMod,
    UpgradeJava,
    UpgradeLoader,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingModAdvice {
    pub mod_id: String,
    pub display_name: String,
    pub required_version: Option<String>,
    pub required_by: Vec<String>,
    pub action: CrashFixAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashAnalysisReport {
    pub category: CrashCategory,
    pub exit_code: i32,
    pub summary_message: String,
    pub root_cause_line: Option<String>,
    pub solutions: Vec<String>,
    pub missing_mods: Vec<MissingModAdvice>,
    pub relevant_lines: Vec<String>,
}

struct CrashRegexes {
    pat_install: Regex,
    pat_replace: Regex,
    pat_req_missing: Regex,
    pat_req_of: Regex,
    pat_req_current: Regex,
    pat_hard_dep: Regex,
    pat_forge_dep: Regex,
    pat_exception_header: Regex,
}

fn regexes() -> &'static CrashRegexes {
    static INSTANCE: OnceLock<CrashRegexes> = OnceLock::new();
    INSTANCE.get_or_init(|| CrashRegexes {
        pat_install: Regex::new(r"(?i)^[-*]\s+Install\s+([\w\-]+),\s+(.+?)\.?\s*$").unwrap(),
        pat_replace: Regex::new(
            r#"(?i)^[-*]\s+Replace\s+mod\s+['"]?([^'"(]+)['"]?\s*\(([^)]+)\)\s+([\w.+\-]+)\s+with"#,
        )
        .unwrap(),
        pat_req_missing: Regex::new(
            r#"(?i)^[-*]?\s*Mod\s+['"]?([^'"(]+)['"]?\s*\(([^)]+)\).*?\brequires\s+(?:version\s+)?([\w.+\-\[\],\s()]+?)\s+of\s+(?:mod\s+)?['"]?([^'",(]+?)['"]?(?:\s*\(([\w\-]+)\))?,?\s+which\s+is\s+missing"#,
        )
        .unwrap(),
        pat_req_of: Regex::new(
            r#"(?i)requires\s+version\s+([\w.+\-]+)\s+or\s+later\s+of\s+(?:mod\s+)?['"]?([^'",(]+?)['"]?(?:\s*\(([\w\-]+)\))?(?:\s|,|\.|$)"#,
        )
        .unwrap(),
        pat_req_current: Regex::new(
            r#"(?i)Mod\s+['"]?([^'"(]+)['"]?\s*\(([^)]+)\)(?:\s+[\w.+\-]+)?\s+requires\s+version\s+([\w.+\-]+)\+?\s+of\s+(?:mod\s+)?['"]?([^'",(]+?)['"]?(?:\s*\(([\w\-]+)\))?\s+\(currently"#,
        )
        .unwrap(),
        pat_hard_dep: Regex::new(
            r"(?i)HARD_DEP(?:_NO_CANDIDATE)?\s+([\w\-]+)\s+[\w.+\-]+\s+\{depends\s+([\w\-]+)\s+@\s+\[([^\]]+)\]",
        )
        .unwrap(),
        pat_forge_dep: Regex::new(r"(?i)Mod ID:\s*'([\w\-]+)',\s*Requested by:\s*'([\w\-]+)'").unwrap(),
        pat_exception_header: Regex::new(
            r"^(?:[a-zA-Z_][\w$]*\.)+[A-Z][\w$]*(?:Exception|Error)(?::.*)?$",
        )
        .unwrap(),
    })
}

pub fn analyze_crash_logs(logs: &[String], exit_code: i32) -> CrashAnalysisReport {
    analyze_crash_logs_with_instance_dir(logs, exit_code, None, None)
}

pub fn analyze_crash_logs_with_instance_dir(
    logs: &[String],
    exit_code: i32,
    instance_dir: Option<&Path>,
    started_at_wall: Option<SystemTime>,
) -> CrashAnalysisReport {
    let mc_crash_lines =
        instance_dir.and_then(|dir| read_latest_crash_report_lines(dir, started_at_wall));
    let hs_err_lines = if mc_crash_lines.is_none() {
        instance_dir.and_then(|dir| read_latest_hs_err_lines(dir, started_at_wall))
    } else {
        None
    };
    let found_hs_err = hs_err_lines.is_some();
    let crash_report_lines = mc_crash_lines.or(hs_err_lines);

    let mut merged_logs: Vec<String>;
    let effective_logs: &[String] = if let Some(ref extra) = crash_report_lines {
        merged_logs = Vec::with_capacity(logs.len() + extra.len());
        merged_logs.extend_from_slice(logs);
        merged_logs.extend_from_slice(extra);
        &merged_logs
    } else {
        logs
    };

    let full = effective_logs.join("\n");
    let lower_full = full.to_ascii_lowercase();

    let is_fabric_incompat = effective_logs.iter().any(|l| {
        let low = l.to_ascii_lowercase();
        if low.contains("/info]:") || low.contains("/warn]:") {
            return false;
        }
        low.contains("incompatible mod")
            || low.contains("some of your mods are incompatible")
            || (low.contains("formattedexception") && low.contains("fabricmc"))
    });

    let is_vm_heap_reserve_oom = lower_full.contains("could not reserve enough space")
        || lower_full.contains("insufficient memory for the java runtime environment");
    let is_invalid_vm_option = lower_full.contains("unrecognized vm option")
        || lower_full.contains("unrecognized option:")
        || lower_full.contains("improperly specified vm option")
        || lower_full.contains("could not create the java virtual machine");
    let has_forge_missing_dep_line = effective_logs.iter().any(|l| {
        let low = l.to_ascii_lowercase();
        low.contains("loadingmodlist") && low.contains("missing")
    });

    let category = if is_fabric_incompat {
        CrashCategory::FabricIncompatible
    } else if lower_full.contains("java.lang.outofmemoryerror") || is_vm_heap_reserve_oom {
        CrashCategory::OutOfMemory
    } else if lower_full.contains("unsupportedclassversionerror")
        || lower_full.contains("compiled by a more recent version of the java runtime")
    {
        CrashCategory::JavaVersionMismatch
    } else if lower_full.contains("missing or unsupported mandatory dependencies")
        || lower_full.contains("fml.modloading.missingdependency")
        || has_forge_missing_dep_line
    {
        CrashCategory::ForgeMissingDep
    } else if found_hs_err
        || lower_full.contains("hs_err_pid")
        || lower_full.contains("exception_access_violation")
        || lower_full.contains("# a fatal error has been detected")
        || lower_full.contains("sigsegv")
        || lower_full.contains("sigabrt")
    {
        CrashCategory::JvmNativeCrash
    } else if lower_full.contains("exception in thread")
        || lower_full.contains("caused by:")
        || is_invalid_vm_option
    {
        CrashCategory::JavaException
    } else {
        CrashCategory::UnknownExitCode
    };

    let (solutions, mut missing_mods) = parse_fabric_and_forge_advice(effective_logs);
    if category == CrashCategory::JavaVersionMismatch && missing_mods.is_empty() {
        missing_mods.push(MissingModAdvice {
            mod_id: "java".into(),
            display_name: "Java Runtime".into(),
            required_version: Some("Java 17 / 21+".into()),
            required_by: Vec::new(),
            action: CrashFixAction::UpgradeJava,
        });
    }

    let summary_message = match category {
        CrashCategory::FabricIncompatible => {
            "Phát hiện xung đột hoặc thiếu thư viện phụ thuộc giữa các Mod Fabric/Quilt.".into()
        }
        CrashCategory::ForgeMissingDep => {
            "Forge/NeoForge báo thiếu Mod thư viện bắt buộc để khởi động.".into()
        }
        CrashCategory::OutOfMemory if is_vm_heap_reserve_oom => {
            "Hệ điều hành không đủ bộ nhớ trống để cấp phát RAM cho JVM. Hãy giảm mức RAM của Profile hoặc đóng bớt ứng dụng nền."
                .into()
        }
        CrashCategory::OutOfMemory => {
            "Game bị tràn bộ nhớ RAM (OutOfMemoryError). Hãy tăng mức cấp phát RAM cho Profile."
                .into()
        }
        CrashCategory::JavaVersionMismatch => {
            "Phiên bản Java hiện tại quá thấp so với yêu cầu của Minecraft hoặc Mod.".into()
        }
        CrashCategory::JvmNativeCrash => {
            "Tiến trình JVM gặp lỗi Native/Driver đồ họa (EXCEPTION_ACCESS_VIOLATION).".into()
        }
        CrashCategory::JavaException if is_invalid_vm_option => {
            "Tham số JVM (JVM Arguments) không hợp lệ khiến Java không thể khởi động.".into()
        }
        CrashCategory::JavaException => {
            format!("Minecraft gặp ngoại lệ Java nghiêm trọng (mã thoát {exit_code}).")
        }
        CrashCategory::UnknownExitCode => {
            format!("Minecraft dừng đột ngột với mã thoát {exit_code}.")
        }
    };

    let root_cause_line = crash_report_lines
        .as_deref()
        .and_then(extract_root_cause)
        .or_else(|| extract_root_cause(logs));
    let relevant_lines = collect_relevant_lines(logs, crash_report_lines.as_deref(), category);

    CrashAnalysisReport {
        category,
        exit_code,
        summary_message,
        root_cause_line,
        solutions,
        missing_mods,
        relevant_lines,
    }
}

fn read_latest_crash_report_lines(
    instance_dir: &Path,
    started_at_wall: Option<SystemTime>,
) -> Option<Vec<String>> {
    let reports_dir = instance_dir.join("crash-reports");
    let entries = std::fs::read_dir(reports_dir).ok()?;
    let min_mtime = started_at_wall.and_then(|t| t.checked_sub(Duration::from_secs(3)));

    let mut newest: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let fname_str = fname.to_string_lossy();
        if !fname_str.starts_with("crash-") || !fname_str.ends_with(".txt") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(mtime) = meta.modified() else {
            continue;
        };
        if let Some(threshold) = min_mtime {
            if mtime < threshold {
                continue;
            }
        }
        if newest.as_ref().is_none_or(|(prev_t, _)| mtime > *prev_t) {
            newest = Some((mtime, entry.path()));
        }
    }

    let (_, path) = newest?;
    let bytes = std::fs::read(path).ok()?;
    let content = String::from_utf8_lossy(&bytes);
    Some(content.lines().take(500).map(ToString::to_string).collect())
}

fn read_latest_hs_err_lines(
    instance_dir: &Path,
    started_at_wall: Option<SystemTime>,
) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(instance_dir).ok()?;
    let min_mtime = started_at_wall.and_then(|t| t.checked_sub(Duration::from_secs(3)));

    let mut newest: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let fname_str = fname.to_string_lossy();
        if !fname_str.starts_with("hs_err_pid") || !fname_str.ends_with(".log") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
            continue;
        }
        let Ok(mtime) = meta.modified() else {
            continue;
        };
        if let Some(threshold) = min_mtime {
            if mtime < threshold {
                continue;
            }
        }
        if newest.as_ref().is_none_or(|(prev_t, _)| mtime > *prev_t) {
            newest = Some((mtime, entry.path()));
        }
    }

    let (_, path) = newest?;
    let bytes = std::fs::read(path).ok()?;
    let content = String::from_utf8_lossy(&bytes);
    Some(content.lines().take(80).map(ToString::to_string).collect())
}

fn parse_fabric_and_forge_advice(logs: &[String]) -> (Vec<String>, Vec<MissingModAdvice>) {
    let rx = regexes();
    let mut missing: BTreeMap<String, MissingModAdvice> = BTreeMap::new();
    let mut solutions = Vec::new();
    let mut in_solutions = false;

    for line in logs {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();

        if lower.contains("a potential solution has been determined") {
            in_solutions = true;
            continue;
        }
        if lower.contains("incompatible mods") || lower.contains("unmet dependency listing") {
            in_solutions = false;
        }
        if in_solutions && (trimmed.starts_with("- ") || trimmed.starts_with("* ")) {
            solutions.push(trimmed[2..].trim().to_string());
        }

        if let Some(cap) = rx.pat_install.captures(trimmed) {
            let mod_id = cap[1].trim().to_ascii_lowercase();
            let ver_desc = cap[2].trim().to_string();
            let action = classify_fix_action(&mod_id, CrashFixAction::InstallMod);
            missing
                .entry(mod_id.clone())
                .or_insert_with(|| MissingModAdvice {
                    display_name: cap[1].trim().to_string(),
                    mod_id,
                    required_version: Some(ver_desc),
                    required_by: Vec::new(),
                    action,
                });
            continue;
        }

        if let Some(cap) = rx.pat_replace.captures(trimmed) {
            let disp = cap[1].trim().to_string();
            let mod_id = cap[2].trim().to_ascii_lowercase();
            if !is_java_token(&mod_id) {
                let action = classify_fix_action(&mod_id, CrashFixAction::UpdateMod);
                missing
                    .entry(mod_id.clone())
                    .or_insert_with(|| MissingModAdvice {
                        mod_id,
                        display_name: disp,
                        required_version: Some(format!("current: {}", cap[3].trim())),
                        required_by: Vec::new(),
                        action,
                    });
            }
            continue;
        }

        if let Some(cap) = rx.pat_req_missing.captures(trimmed) {
            let req_by = cap[1].trim().to_string();
            let req_ver = cap[3].trim().to_string();
            let raw_target = cap[4].trim();
            let key = cap
                .get(5)
                .map(|m| m.as_str().trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| raw_target.to_ascii_lowercase().replace(' ', "-"));
            if !is_java_token(&key) {
                let action = classify_fix_action(&key, CrashFixAction::InstallMod);
                let entry = missing
                    .entry(key.clone())
                    .or_insert_with(|| MissingModAdvice {
                        mod_id: key,
                        display_name: raw_target.to_string(),
                        required_version: Some(req_ver),
                        required_by: Vec::new(),
                        action,
                    });
                if !entry.required_by.contains(&req_by) {
                    entry.required_by.push(req_by);
                }
            }
            continue;
        }

        if let Some(cap) = rx.pat_req_of.captures(trimmed) {
            let ver = cap[1].trim().to_string();
            let raw_disp = cap[2].trim();
            let mod_id = cap
                .get(3)
                .map(|m| m.as_str().trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| raw_disp.to_ascii_lowercase().replace(' ', "-"));
            if !is_java_token(&mod_id) {
                let action = classify_fix_action(&mod_id, CrashFixAction::InstallMod);
                missing
                    .entry(mod_id.clone())
                    .or_insert_with(|| MissingModAdvice {
                        display_name: raw_disp.to_string(),
                        mod_id,
                        required_version: Some(format!("{ver}+")),
                        required_by: Vec::new(),
                        action,
                    });
            }
            continue;
        }

        if let Some(cap) = rx.pat_req_current.captures(trimmed) {
            let req_by = cap[1].trim().to_string();
            let ver = cap[3].trim().to_string();
            let raw_disp = cap[4].trim();
            let mod_id = cap
                .get(5)
                .map(|m| m.as_str().trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| raw_disp.to_ascii_lowercase().replace(' ', "-"));
            if !is_java_token(&mod_id) {
                let action = classify_fix_action(&mod_id, CrashFixAction::UpdateMod);
                let entry = missing
                    .entry(mod_id.clone())
                    .or_insert_with(|| MissingModAdvice {
                        display_name: raw_disp.to_string(),
                        mod_id,
                        required_version: Some(ver),
                        required_by: Vec::new(),
                        action,
                    });
                if !entry.required_by.contains(&req_by) {
                    entry.required_by.push(req_by);
                }
            }
            continue;
        }

        if let Some(cap) = rx.pat_hard_dep.captures(trimmed) {
            let req_by = cap[1].trim().to_string();
            let mod_id = cap[2].trim().to_ascii_lowercase();
            let range = cap[3].trim().to_string();
            if !is_java_token(&mod_id) {
                let action = classify_fix_action(&mod_id, CrashFixAction::InstallMod);
                let entry = missing
                    .entry(mod_id.clone())
                    .or_insert_with(|| MissingModAdvice {
                        display_name: cap[2].trim().to_string(),
                        mod_id,
                        required_version: Some(range),
                        required_by: Vec::new(),
                        action,
                    });
                if !entry.required_by.contains(&req_by) {
                    entry.required_by.push(req_by);
                }
            }
            continue;
        }

        if let Some(cap) = rx.pat_forge_dep.captures(trimmed) {
            let mod_id = cap[1].trim().to_ascii_lowercase();
            let req_by = cap[2].trim().to_string();
            if mod_id != "minecraft" && !is_java_token(&mod_id) {
                let action = classify_fix_action(&mod_id, CrashFixAction::InstallMod);
                let entry = missing
                    .entry(mod_id.clone())
                    .or_insert_with(|| MissingModAdvice {
                        display_name: cap[1].trim().to_string(),
                        mod_id,
                        required_version: None,
                        required_by: Vec::new(),
                        action,
                    });
                if !entry.required_by.contains(&req_by) {
                    entry.required_by.push(req_by);
                }
            }
        }
    }

    (solutions, missing.into_values().collect())
}

fn classify_fix_action(key: &str, default_action: CrashFixAction) -> CrashFixAction {
    if is_java_token(key) {
        CrashFixAction::UpgradeJava
    } else if is_loader_token(key) {
        CrashFixAction::UpgradeLoader
    } else {
        default_action
    }
}

fn is_java_token(key: &str) -> bool {
    matches!(key, "java" | "openjdk" | "jdk" | "jre")
}

fn is_loader_token(key: &str) -> bool {
    matches!(
        key,
        "fabricloader" | "fabric-loader" | "quilt_loader" | "quilt-loader" | "forge" | "neoforge"
    )
}

fn leading_log_level(line: &str) -> Option<&'static str> {
    let mut rest = line.trim_start();
    for _ in 0..3 {
        let Some(after_open) = rest.strip_prefix('[') else {
            break;
        };
        let Some(close_idx) = after_open.find(']') else {
            break;
        };
        let token = after_open[..close_idx].trim();
        let level_part = token.rsplit('/').next().unwrap_or(token).trim();
        match level_part {
            "FATAL" => return Some("FATAL"),
            "ERROR" => return Some("ERROR"),
            "SEVERE" => return Some("SEVERE"),
            "WARN" | "WARNING" => return Some("WARN"),
            "INFO" => return Some("INFO"),
            "DEBUG" => return Some("DEBUG"),
            "TRACE" => return Some("TRACE"),
            _ => {}
        }
        rest = after_open[close_idx + 1..].trim_start();
    }
    None
}

fn is_error_or_fatal_header(line: &str) -> bool {
    matches!(leading_log_level(line), Some("FATAL" | "ERROR" | "SEVERE"))
}

fn is_bare_exception_header(trimmed: &str) -> bool {
    !trimmed.starts_with("Suppressed:")
        && !trimmed.starts_with("at ")
        && regexes().pat_exception_header.is_match(trimmed)
}

fn is_stacktrace_continuation(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("at ")
        || t.starts_with("Caused by:")
        || t.starts_with("Suppressed:")
        || (t.starts_with("... ") && t.ends_with(" more"))
}

fn is_crash_report_boilerplate(trimmed: &str) -> bool {
    trimmed.starts_with("A detailed walkthrough")
        || trimmed.starts_with("-- Head --")
        || trimmed.starts_with("Mixins in Stacktrace:")
        || trimmed.starts_with("-- Render Frame Details --")
        || trimmed.starts_with("-- System Details --")
        || trimmed.starts_with("-- Affected level --")
        || trimmed.starts_with("-- Uptime --")
}

fn extract_root_cause(logs: &[String]) -> Option<String> {
    let mut last_caused = None;
    for l in logs {
        let t = l.trim();
        let low = t.to_ascii_lowercase();
        if t.starts_with("Caused by:")
            || t.starts_with("Exception in thread")
            || low.starts_with("unrecognized vm option")
            || low.starts_with("unrecognized option:")
            || low.starts_with("improperly specified vm option")
            || low.contains("could not reserve enough space")
            || low.starts_with("# problematic frame:")
            || low.starts_with("# c  [")
        {
            last_caused = Some(t.to_string());
        }
    }
    if last_caused.is_some() {
        return last_caused;
    }

    let mut saw_description = false;
    for l in logs {
        let t = l.trim();
        if t.starts_with("Description:") {
            saw_description = true;
            continue;
        }
        if saw_description && !t.is_empty() {
            if is_bare_exception_header(t) {
                return Some(t.to_string());
            }
            if t.starts_with("A detailed walkthrough") || t.starts_with("-- ") {
                saw_description = false;
            }
        }
    }

    logs.iter()
        .rev()
        .find(|l| is_error_or_fatal_header(l) && l.trim().len() > 16)
        .map(|s| s.trim().to_string())
}

fn collect_relevant_lines(
    session_logs: &[String],
    crash_report_lines: Option<&[String]>,
    category: CrashCategory,
) -> Vec<String> {
    const MAX_RELEVANT_LINES: usize = 80;

    if let Some(cr) = crash_report_lines {
        if !cr.is_empty() {
            let start = cr
                .iter()
                .position(|l| {
                    let t = l.trim();
                    t.starts_with("Time:") || t.starts_with("Description:")
                })
                .unwrap_or(0);
            let mut out = Vec::new();
            for line in cr[start..].iter().take(MAX_RELEVANT_LINES) {
                if is_crash_report_boilerplate(line.trim()) {
                    break;
                }
                out.push(line.clone());
            }
            while out.last().is_some_and(|l| l.trim().is_empty()) {
                out.pop();
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    if matches!(
        category,
        CrashCategory::FabricIncompatible | CrashCategory::ForgeMissingDep
    ) {
        if let Some(anchor) = session_logs.iter().rposition(|l| {
            let low = l.to_ascii_lowercase();
            low.contains("incompatible mod")
                || low.contains("formattedexception")
                || low.contains("missing or unsupported mandatory dependencies")
                || low.contains("a potential solution")
        }) {
            let mut start = anchor;
            let floor = anchor.saturating_sub(6);
            while start > floor {
                let prev = &session_logs[start - 1];
                let low = prev.to_ascii_lowercase();
                if low.contains("incompatible mod")
                    || low.contains("formattedexception")
                    || low.contains("missing or unsupported")
                    || is_error_or_fatal_header(prev)
                {
                    start -= 1;
                } else {
                    break;
                }
            }
            return session_logs[start..]
                .iter()
                .take(MAX_RELEVANT_LINES)
                .cloned()
                .collect();
        }
    }

    let is_strong_anchor = |l: &str| {
        let t = l.trim();
        let low = t.to_ascii_lowercase();
        t.starts_with("Caused by:")
            || t.starts_with("Exception in thread")
            || t.starts_with("Suppressed:")
            || low.contains("reported exception thrown")
            || low.contains("reportedexception")
            || low.contains("outofmemoryerror")
            || low.contains("hs_err_pid")
            || low.contains("exception_access_violation")
            || is_error_or_fatal_header(l)
            || is_bare_exception_header(t)
    };

    if let Some(anchor) = session_logs.iter().rposition(|l| is_strong_anchor(l)) {
        let mut start = anchor;
        let back_floor = anchor.saturating_sub(60);
        while start > back_floor {
            let prev = &session_logs[start - 1];
            let t = prev.trim();
            if is_stacktrace_continuation(prev)
                || is_error_or_fatal_header(prev)
                || is_bare_exception_header(t)
            {
                start -= 1;
            } else {
                break;
            }
        }

        let mut end = anchor + 1;
        while end < session_logs.len() && end - start < MAX_RELEVANT_LINES {
            let next = &session_logs[end];
            if is_stacktrace_continuation(next) || is_bare_exception_header(next.trim()) {
                end += 1;
            } else {
                break;
            }
        }
        return session_logs[start..end].to_vec();
    }

    let start = session_logs.len().saturating_sub(40);
    session_logs[start..].to_vec()
}

pub async fn auto_fix_mod_from_modrinth<F>(
    downloader: &DownloadManager,
    db: &Database,
    profile: &GameProfile,
    mod_id_query: &str,
    cancel: Option<CancellationToken>,
    on_progress: F,
) -> ThkResult<Vec<PathBuf>>
where
    F: Fn(DownloadProgress) + Send + Sync + 'static,
{
    let lower_q = mod_id_query.trim().to_ascii_lowercase();
    if is_loader_token(&lower_q) {
        return Err(ThkError::InvalidInput(
            "Đây là Mod Loader của Profile (Fabric/Quilt/Forge/NeoForge). Hãy nâng cấp phiên bản Loader trong phần Chỉnh sửa Profile."
                .into(),
        ));
    }
    let mapped_query = match lower_q.as_str() {
        "fabric" => "fabric-api",
        _ => mod_id_query.trim(),
    };

    let loader = (profile.loader != LoaderType::Vanilla).then_some(profile.loader);
    let page = search_provider(
        downloader,
        ProviderSource::Modrinth,
        &SearchQuery {
            query: mapped_query.to_string(),
            content_kind: ContentKind::Mod,
            game_version: Some(profile.game_version.clone()),
            loader,
            sort: SearchSort::Relevance,
            offset: 0,
            limit: 5,
        },
        None,
    )
    .await?;

    let chosen_summary = page
        .hits
        .iter()
        .find(|h| {
            h.slug.eq_ignore_ascii_case(mapped_query)
                || h.slug.replace('-', "") == mapped_query.replace(['-', '_'], "")
        })
        .or_else(|| page.hits.first())
        .cloned()
        .ok_or_else(|| {
            ThkError::Provider(format!(
                "Không tìm thấy mod '{mapped_query}' tương thích với {} ({}) trên Modrinth.",
                profile.game_version,
                profile.loader.display_name()
            ))
        })?;

    let versions = fetch_provider_versions(
        downloader,
        ProviderSource::Modrinth,
        &chosen_summary.project_id,
        Some(&profile.game_version),
        loader,
        None,
    )
    .await?;

    let target_ver = versions.first().ok_or_else(|| {
        ThkError::Provider(format!(
            "Mod '{}' chưa có bản phát hành cho Minecraft {}.",
            chosen_summary.title, profile.game_version
        ))
    })?;

    install_modrinth_content(
        downloader,
        db,
        profile,
        ContentKind::Mod,
        &chosen_summary,
        target_ver,
        cancel,
        on_progress,
    )
    .await
}

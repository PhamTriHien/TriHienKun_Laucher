use crate::crash::{analyze_crash_logs_with_instance_dir, CrashAnalysisReport};
use crate::loaders::prepare_loader_patch;
use crate::mobile_jvm::{run_android_jvm_session, MobileSessionHandle};
use crate::player_model::prepare_and_inject_custom_player_model;
use crate::vanilla::{
    evaluate_rules, library_dedup_key, prepare_vanilla_files_with_options,
    resolve_vanilla_version_json, MojangRule, VanillaVersionJson,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Instant, SystemTime};
use thk_auth::{
    ensure_authlib_injector, ensure_valid_minecraft_token, start_local_yggdrasil_with_paths,
    LocalYggdrasilHandle,
};
use thk_core::models::{
    Account, AccountType, DownloadProgress, GameProfile, JavaRuntimeMode, LoaderType,
    MobileRendererMode, SkinVariant,
};
use thk_core::{AppPaths, Database, DownloadManager, ThkError, ThkResult};
use thk_java::{ensure_mojang_java, ensure_optimal_java, probe_java_binary, RequiredJavaSpec};
use thk_mods::ensure_fabric_performance_mods;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const MAX_LOG_LINES_PER_INSTANCE: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceKey {
    pub profile_id: String,
    pub account_id: String,
}

impl InstanceKey {
    pub fn new(profile_id: impl Into<String>, account_id: impl Into<String>) -> Self {
        Self {
            profile_id: profile_id.into(),
            account_id: account_id.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub profile: GameProfile,
    pub account: Account,
    pub quick_play_server: Option<String>,
    pub custom_ms_client_id: Option<String>,
    pub high_process_priority: bool,
    pub java_runtime_mode: JavaRuntimeMode,
    pub mobile_renderer: MobileRendererMode,
    pub mobile_render_scale_pct: u32,
    pub mobile_surface_size: Option<(u32, u32)>,
}

#[derive(Debug, Clone)]
pub enum LauncherEvent {
    Progress {
        key: InstanceKey,
        progress: DownloadProgress,
    },
    LogLine {
        key: InstanceKey,
        line: String,
    },
    Started {
        key: InstanceKey,
        pid: u32,
    },
    Exited {
        key: InstanceKey,
        exit_code: i32,
        elapsed_secs: u64,
        crash_report: Option<CrashAnalysisReport>,
    },
    LaunchFailed {
        key: InstanceKey,
        error: String,
    },
}

#[derive(Debug, Clone)]
pub struct RunningInstanceSnapshot {
    pub key: InstanceKey,
    pub pid: Option<u32>,
    pub uptime_secs: u64,
}

struct RunningInstanceEntry {
    pub pid: Option<u32>,
    pub started_at: Instant,
    pub stop_signal: CancellationToken,
    pub logs: Arc<Mutex<VecDeque<String>>>,
    pub _yggdrasil: Option<LocalYggdrasilHandle>,
    pub mobile_session: Option<MobileSessionHandle>,
}

#[derive(Clone)]
pub struct InstanceSupervisor {
    paths: AppPaths,
    db: Arc<Database>,
    downloader: DownloadManager,
    running: Arc<RwLock<HashMap<InstanceKey, RunningInstanceEntry>>>,
    events_tx: mpsc::UnboundedSender<LauncherEvent>,
}

impl InstanceSupervisor {
    pub fn new(
        paths: AppPaths,
        db: Arc<Database>,
        downloader: DownloadManager,
    ) -> (Self, mpsc::UnboundedReceiver<LauncherEvent>) {
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let sup = Self {
            paths,
            db,
            downloader,
            running: Arc::new(RwLock::new(HashMap::new())),
            events_tx,
        };
        (sup, events_rx)
    }

    pub fn is_running(&self, key: &InstanceKey) -> bool {
        self.running
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(key)
    }

    pub fn running_keys(&self) -> Vec<InstanceKey> {
        self.running
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn running_snapshots(&self) -> Vec<RunningInstanceSnapshot> {
        let now = Instant::now();
        self.running
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(k, entry)| RunningInstanceSnapshot {
                key: k.clone(),
                pid: entry.pid,
                uptime_secs: now.duration_since(entry.started_at).as_secs(),
            })
            .collect()
    }

    pub fn get_logs(&self, key: &InstanceKey) -> Vec<String> {
        let guard = self.running.read().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.get(key) else {
            return Vec::new();
        };
        let logs = entry.logs.lock().unwrap_or_else(|e| e.into_inner());
        logs.iter().cloned().collect()
    }

    pub fn stop_instance(&self, key: &InstanceKey) -> bool {
        let guard = self.running.read().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(key) {
            entry.stop_signal.cancel();
            return true;
        }
        false
    }

    pub fn mobile_session(&self, key: &InstanceKey) -> Option<MobileSessionHandle> {
        let guard = self.running.read().unwrap_or_else(|e| e.into_inner());
        guard.get(key).and_then(|e| e.mobile_session.clone())
    }

    pub fn active_mobile_session(&self) -> Option<(InstanceKey, MobileSessionHandle)> {
        let guard = self.running.read().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find_map(|(k, e)| e.mobile_session.clone().map(|s| (k.clone(), s)))
    }

    pub fn launch_async(
        &self,
        runtime: &tokio::runtime::Handle,
        req: LaunchRequest,
    ) -> ThkResult<CancellationToken> {
        let key = InstanceKey::new(req.profile.id.clone(), req.account.id.clone());
        let cancel = CancellationToken::new();
        let logs_buf = Arc::new(Mutex::new(VecDeque::with_capacity(
            MAX_LOG_LINES_PER_INSTANCE,
        )));

        {
            let mut guard = self.running.write().unwrap_or_else(|e| e.into_inner());
            if guard.contains_key(&key) {
                return Err(ThkError::Process(format!(
                    "Profile '{}' đang chạy hoặc đang chuẩn bị dưới tài khoản '{}' rồi.",
                    req.profile.name, req.account.username
                )));
            }
            #[cfg(target_os = "android")]
            if !guard.is_empty() {
                return Err(ThkError::Process(
                    "Trên Android chỉ chạy được một phiên Minecraft cùng lúc — hãy dừng game hiện tại trước khi mở Profile khác.".into(),
                ));
            }
            guard.insert(
                key.clone(),
                RunningInstanceEntry {
                    pid: None,
                    started_at: Instant::now(),
                    stop_signal: cancel.clone(),
                    logs: Arc::clone(&logs_buf),
                    _yggdrasil: None,
                    mobile_session: None,
                },
            );
        }

        let sup = self.clone();
        let cancel_clone = cancel.clone();

        runtime.spawn(async move {
            if let Err(err) = sup
                .execute_launch_pipeline(req, key.clone(), cancel_clone, logs_buf)
                .await
            {
                {
                    let mut guard = sup.running.write().unwrap_or_else(|e| e.into_inner());
                    guard.remove(&key);
                }
                let _ = sup.events_tx.send(LauncherEvent::LaunchFailed {
                    key,
                    error: err.to_string(),
                });
            }
        });

        Ok(cancel)
    }

    async fn execute_launch_pipeline(
        &self,
        mut req: LaunchRequest,
        key: InstanceKey,
        cancel: CancellationToken,
        logs_buf: Arc<Mutex<VecDeque<String>>>,
    ) -> ThkResult<()> {
        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }
        tokio::fs::create_dir_all(&req.profile.instance_path).await?;

        let emit_progress = {
            let tx = self.events_tx.clone();
            let k = key.clone();
            move |progress: DownloadProgress| {
                let _ = tx.send(LauncherEvent::Progress {
                    key: k.clone(),
                    progress,
                });
            }
        };

        let mc_access_token = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = ensure_valid_minecraft_token(
                &mut req.account,
                req.custom_ms_client_id.as_deref(),
            ) => res?,
        };
        if req.account.account_type == AccountType::Microsoft {
            let _ = self.db.upsert_account(&req.account);
        }

        let version_json = tokio::select! {
            _ = cancel.cancelled() => return Err(ThkError::Cancelled),
            res = resolve_vanilla_version_json(
                &self.downloader,
                &self.paths,
                &req.profile.game_version,
            ) => res?,
        };

        let java_spec = RequiredJavaSpec::for_minecraft_version(
            &req.profile.game_version,
            version_json
                .java_version
                .as_ref()
                .and_then(|j| j.component.as_deref()),
            version_json
                .java_version
                .as_ref()
                .and_then(|j| j.major_version),
        );

        let java_install = match req
            .profile
            .java_path
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty())
        {
            Some(custom_bin) => {
                let inst = probe_java_binary(custom_bin, false)?;
                if inst.major_version < java_spec.major_version {
                    return Err(ThkError::Java(format!(
                        "Profile '{}' requires Java {} or newer; selected Java is {} ({})",
                        req.profile.name,
                        java_spec.major_version,
                        inst.major_version,
                        custom_bin.display()
                    )));
                }
                inst
            }
            None => match req.java_runtime_mode {
                JavaRuntimeMode::OptimalGraalVm => {
                    ensure_optimal_java(
                        &self.downloader,
                        &self.paths.runtimes_dir,
                        &java_spec,
                        Some(cancel.clone()),
                        emit_progress.clone(),
                    )
                    .await?
                }
                JavaRuntimeMode::MojangOfficial => {
                    ensure_mojang_java(
                        &self.downloader,
                        &self.paths.runtimes_dir,
                        &java_spec,
                        Some(cancel.clone()),
                        emit_progress.clone(),
                    )
                    .await?
                }
            },
        };

        let rt_log_line = format!(
            "[THK] Java Runtime: {} {} (Java {} -> {})",
            java_install.vendor,
            java_install.full_version,
            java_install.major_version,
            java_install.path.display()
        );
        {
            let mut guard = logs_buf.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= MAX_LOG_LINES_PER_INSTANCE {
                guard.pop_front();
            }
            guard.push_back(rt_log_line.clone());
        }
        let _ = self.events_tx.send(LauncherEvent::LogLine {
            key: key.clone(),
            line: rt_log_line,
        });

        let gpu_pref_java = java_install.path.clone();
        let gpu_pref_task = tokio::spawn(async move {
            apply_windows_discrete_gpu_preference(&gpu_pref_java).await;
        });

        let isolated_natives_dir = req
            .profile
            .instance_path
            .join(format!(".thk-natives-{}", uuid::Uuid::new_v4()));
        let mut natives_guard = IsolatedNativesGuard::new(isolated_natives_dir.clone());

        let multicore_boost = req.profile.multicore_boot_booster && !cfg!(target_os = "android");
        let (mut vanilla, loader_patch) = if multicore_boost
            && matches!(req.profile.loader, LoaderType::Fabric | LoaderType::Quilt)
        {
            let (van, patch) = tokio::try_join!(
                prepare_vanilla_files_with_options(
                    &self.downloader,
                    &self.paths,
                    &version_json,
                    Some(isolated_natives_dir),
                    true,
                    Some(cancel.clone()),
                    emit_progress.clone(),
                ),
                prepare_loader_patch(
                    &self.downloader,
                    &self.paths,
                    req.profile.loader,
                    &req.profile.game_version,
                    req.profile.loader_version.as_deref(),
                    Path::new(""),
                    &java_install.path,
                    Some(cancel.clone()),
                    emit_progress.clone(),
                ),
            )?;
            if van.map_to_resources {
                if let Some(ref vdir) = van.virtual_assets_dir {
                    let src_root = vdir.clone();
                    let dst_root = req.profile.instance_path.join("resources");
                    tokio::task::spawn_blocking(move || {
                        copy_missing_tree_sync(&src_root, &dst_root);
                    })
                    .await
                    .ok();
                }
            }
            (van, patch)
        } else {
            let van = prepare_vanilla_files_with_options(
                &self.downloader,
                &self.paths,
                &version_json,
                Some(isolated_natives_dir),
                multicore_boost,
                Some(cancel.clone()),
                emit_progress.clone(),
            )
            .await?;

            if van.map_to_resources {
                if let Some(ref vdir) = van.virtual_assets_dir {
                    let src_root = vdir.clone();
                    let dst_root = req.profile.instance_path.join("resources");
                    tokio::task::spawn_blocking(move || {
                        copy_missing_tree_sync(&src_root, &dst_root);
                    })
                    .await
                    .ok();
                }
            }

            let patch = prepare_loader_patch(
                &self.downloader,
                &self.paths,
                req.profile.loader,
                &req.profile.game_version,
                req.profile.loader_version.as_deref(),
                &van.client_jar,
                &java_install.path,
                Some(cancel.clone()),
                emit_progress.clone(),
            )
            .await?;
            (van, patch)
        };

        let allow_auto_perf_mods = req.profile.loader == LoaderType::Fabric
            && req.profile.auto_perf_mods
            && (!cfg!(target_os = "android")
                || req.mobile_renderer == MobileRendererMode::MobileGlues);
        if allow_auto_perf_mods {
            let _ = ensure_fabric_performance_mods(
                &self.downloader,
                &self.db,
                &req.profile,
                Some(cancel.clone()),
                emit_progress.clone(),
            )
            .await;
        }

        if req.account.custom_model_path.is_some() {
            let logs_for_pm = Arc::clone(&logs_buf);
            let tx_for_pm = self.events_tx.clone();
            let key_for_pm = key.clone();
            match prepare_and_inject_custom_player_model(
                &self.downloader,
                &self.db,
                &req.profile,
                &req.account,
                Some(cancel.clone()),
                emit_progress.clone(),
                move |line| emit_supervisor_log(&logs_for_pm, &tx_for_pm, &key_for_pm, line),
            )
            .await
            {
                Ok(_) => {}
                Err(ThkError::Cancelled) => return Err(ThkError::Cancelled),
                Err(e) => {
                    emit_supervisor_log(
                        &logs_buf,
                        &self.events_tx,
                        &key,
                        format!("[THK] Cảnh báo: Không thể nhúng Model 3D: {e}"),
                    );
                }
            }
        }

        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }

        let mut yggdrasil_handle = None;
        let mut authlib_jvm_args = Vec::new();
        let needs_local_yggdrasil = should_start_local_yggdrasil(&req.profile, &req.account);
        if req.profile.use_server_skin && req.account.account_type == AccountType::Offline {
            emit_supervisor_log(
                &logs_buf,
                &self.events_tx,
                &key,
                "[THK] Server skin mode active for this profile (local skin agent disabled for server skin compatibility)".to_string(),
            );
        }

        if needs_local_yggdrasil {
            match ensure_authlib_injector(&self.downloader, &self.paths).await {
                Ok(agent_jar) => {
                    match start_local_yggdrasil_with_paths(&req.account, Some(&self.paths)).await {
                        Ok(handle) => {
                            emit_supervisor_log(
                                &logs_buf,
                                &self.events_tx,
                                &key,
                                format!(
                                    "[THK] Local Yggdrasil skin server active on http://127.0.0.1:{}",
                                    handle.port
                                ),
                            );
                            authlib_jvm_args = handle.jvm_args(&agent_jar);
                            yggdrasil_handle = Some(handle);
                        }
                        Err(e) => {
                            emit_supervisor_log(
                                &logs_buf,
                                &self.events_tx,
                                &key,
                                format!("[THK] Warning: Local skin server unavailable: {e}"),
                            );
                        }
                    }
                }
                Err(e) => {
                    emit_supervisor_log(
                        &logs_buf,
                        &self.events_tx,
                        &key,
                        format!("[THK] Warning: Failed to prepare authlib-injector: {e}"),
                    );
                }
            }
        }

        let _ = gpu_pref_task.await;

        let mut include_client_jar = true;
        let mut main_class = vanilla.version_json.main_class.clone();
        let mut loader_jvm_args = Vec::new();
        let mut loader_game_args = Vec::new();
        let mut legacy_mc_args_override = None;

        if let Some(patch) = loader_patch {
            main_class = patch.main_class;
            include_client_jar = patch.include_client_jar_on_cp;
            loader_jvm_args = patch.jvm_args;
            loader_game_args = patch.game_args;
            legacy_mc_args_override = patch.legacy_minecraft_arguments;

            let loader_keys: HashSet<String> = patch
                .extra_libraries
                .iter()
                .map(|p| library_dedup_key(p))
                .collect();
            let filtered_vanilla: Vec<PathBuf> = vanilla
                .libraries
                .into_iter()
                .filter(|p| !loader_keys.contains(&library_dedup_key(p)))
                .collect();
            let mut merged = patch.extra_libraries;
            merged.extend(filtered_vanilla);
            vanilla.libraries = merged;
        }

        if cfg!(target_os = "android") {
            let running_ref = Arc::clone(&self.running);
            let key_for_cb = key.clone();
            let cancel_for_cb = cancel.clone();
            let logs_for_cb = Arc::clone(&logs_buf);
            let mut ygg_opt = yggdrasil_handle;

            let (exit_code, elapsed_secs, crash_report) = run_android_jvm_session(
                &self.paths,
                &self.db,
                &req.profile,
                &req.account,
                &mc_access_token,
                &vanilla,
                &java_install.path,
                java_install.major_version,
                &main_class,
                include_client_jar,
                &loader_jvm_args,
                &loader_game_args,
                legacy_mc_args_override.as_deref(),
                &authlib_jvm_args,
                req.quick_play_server.as_deref(),
                req.mobile_renderer,
                req.mobile_render_scale_pct,
                req.mobile_surface_size,
                key.clone(),
                cancel.clone(),
                Arc::clone(&logs_buf),
                self.events_tx.clone(),
                move |pid, started_at, session| {
                    let mut guard = running_ref.write().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = guard.get_mut(&key_for_cb) {
                        entry.pid = (pid > 0).then_some(pid);
                        entry.started_at = started_at;
                        entry._yggdrasil = ygg_opt.take();
                        entry.mobile_session = Some(session);
                    } else {
                        guard.insert(
                            key_for_cb,
                            RunningInstanceEntry {
                                pid: (pid > 0).then_some(pid),
                                started_at,
                                stop_signal: cancel_for_cb,
                                logs: logs_for_cb,
                                _yggdrasil: ygg_opt.take(),
                                mobile_session: Some(session),
                            },
                        );
                    }
                },
            )
            .await?;

            natives_guard.cleanup_now().await;
            {
                let mut guard = self.running.write().unwrap_or_else(|e| e.into_inner());
                guard.remove(&key);
            }
            let _ = self.events_tx.send(LauncherEvent::Exited {
                key,
                exit_code,
                elapsed_secs,
                crash_report,
            });
            return Ok(());
        }

        if multicore_boost {
            let cores = detected_cpu_cores();
            if cores >= 2 {
                let plan = compute_multicore_boot_plan(cores);
                let xms_mb =
                    compute_initial_heap_mb(req.profile.ram_mb, java_install.major_version, true);
                emit_supervisor_log(
                    &logs_buf,
                    &self.events_tx,
                    &key,
                    format!(
                        "[THK] Multi-Core Boot Booster active ({} CPU threads -> Worker={}, JIT={}, GC={}/{}, Xms={}M)",
                        plan.cores,
                        plan.worker_threads,
                        plan.jit_threads,
                        plan.parallel_gc,
                        plan.conc_gc,
                        xms_mb
                    ),
                );
            }
        }

        let full_args = build_full_jvm_and_game_args(
            &req.profile,
            &req.account,
            &mc_access_token,
            &vanilla,
            &main_class,
            include_client_jar,
            &loader_jvm_args,
            &loader_game_args,
            legacy_mc_args_override.as_deref(),
            &authlib_jvm_args,
            req.quick_play_server.as_deref(),
            java_install.major_version,
        );

        let mut cmd = Command::new(&java_install.path);
        cmd.args(&full_args)
            .current_dir(&req.profile.instance_path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
            let flags = if req.high_process_priority || req.profile.multicore_boot_booster {
                CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS
            } else {
                CREATE_NO_WINDOW
            };
            cmd.creation_flags(flags);
        }

        let started_at_wall = SystemTime::now();
        let mut child = cmd
            .spawn()
            .map_err(|e| ThkError::Process(format!("Không thể khởi chạy JVM Minecraft: {e}")))?;

        let pid = child.id().unwrap_or(0);
        let started_at = Instant::now();

        {
            let mut guard = self.running.write().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = guard.get_mut(&key) {
                entry.pid = child.id();
                entry.started_at = started_at;
                entry._yggdrasil = yggdrasil_handle;
            } else {
                guard.insert(
                    key.clone(),
                    RunningInstanceEntry {
                        pid: child.id(),
                        started_at,
                        stop_signal: cancel.clone(),
                        logs: Arc::clone(&logs_buf),
                        _yggdrasil: yggdrasil_handle,
                        mobile_session: None,
                    },
                );
            }
        }

        let _ = self.events_tx.send(LauncherEvent::Started {
            key: key.clone(),
            pid,
        });

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(
                stdout,
                Arc::clone(&logs_buf),
                self.events_tx.clone(),
                key.clone(),
            );
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(
                stderr,
                Arc::clone(&logs_buf),
                self.events_tx.clone(),
                key.clone(),
            );
        }

        let exit_code = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                -1
            }
            status_res = child.wait() => {
                match status_res {
                    Ok(st) => st.code().unwrap_or(-1),
                    Err(_) => -1,
                }
            }
        };

        natives_guard.cleanup_now().await;

        let elapsed_secs = started_at.elapsed().as_secs();
        let collected_logs: Vec<String> = {
            let mut guard = self.running.write().unwrap_or_else(|e| e.into_inner());
            guard.remove(&key);
            let l = logs_buf.lock().unwrap_or_else(|e| e.into_inner());
            l.iter().cloned().collect()
        };

        let crashed = exit_code != 0 && !cancel.is_cancelled();
        let _ = self
            .db
            .record_play_session(&req.profile.id, elapsed_secs, crashed);

        let crash_report = if crashed {
            Some(analyze_crash_logs_with_instance_dir(
                &collected_logs,
                exit_code,
                Some(&req.profile.instance_path),
                Some(started_at_wall),
            ))
        } else {
            None
        };

        let _ = self.events_tx.send(LauncherEvent::Exited {
            key,
            exit_code,
            elapsed_secs,
            crash_report,
        });

        Ok(())
    }
}

struct IsolatedNativesGuard {
    dir: Option<PathBuf>,
}

impl IsolatedNativesGuard {
    fn new(dir: PathBuf) -> Self {
        Self { dir: Some(dir) }
    }

    async fn cleanup_now(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
    }
}

impl Drop for IsolatedNativesGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn copy_missing_tree_sync(src: &Path, dst: &Path) {
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    let _ = std::fs::create_dir_all(dst);
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_missing_tree_sync(&entry.path(), &target);
        } else if ft.is_file() && !target.is_file() {
            let _ = std::fs::copy(entry.path(), &target);
        }
    }
}

fn spawn_log_reader<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    reader: R,
    logs_buf: Arc<Mutex<VecDeque<String>>>,
    tx: mpsc::UnboundedSender<LauncherEvent>,
    key: InstanceKey,
) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            {
                let mut guard = logs_buf.lock().unwrap_or_else(|e| e.into_inner());
                if guard.len() >= MAX_LOG_LINES_PER_INSTANCE {
                    guard.pop_front();
                }
                guard.push_back(line.clone());
            }
            let _ = tx.send(LauncherEvent::LogLine {
                key: key.clone(),
                line,
            });
        }
    });
}

fn emit_supervisor_log(
    logs_buf: &Arc<Mutex<VecDeque<String>>>,
    tx: &mpsc::UnboundedSender<LauncherEvent>,
    key: &InstanceKey,
    line: String,
) {
    {
        let mut guard = logs_buf.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_LOG_LINES_PER_INSTANCE {
            guard.pop_front();
        }
        guard.push_back(line.clone());
    }
    let _ = tx.send(LauncherEvent::LogLine {
        key: key.clone(),
        line,
    });
}

pub(crate) fn default_client_jvm_flags(
    java_major: u32,
    ram_mb: u32,
    user_jvm_args: &str,
) -> Vec<String> {
    if java_major < 17 {
        return Vec::new();
    }

    let user_tokens: Vec<&str> = user_jvm_args.split_whitespace().collect();
    let has_flag = |flag_name: &str| {
        let pos = format!("-XX:+{flag_name}");
        let neg = format!("-XX:-{flag_name}");
        let kv = format!("-XX:{flag_name}=");
        user_tokens
            .iter()
            .any(|t| *t == pos || *t == neg || t.starts_with(&kv))
    };
    let has_custom_gc = user_tokens
        .iter()
        .any(|t| (t.starts_with("-XX:+Use") && t.ends_with("GC")) || *t == "-XX:-UseG1GC");

    let mut flags = Vec::new();
    if !has_custom_gc {
        flags.push("-XX:+UseG1GC".to_string());
        if !has_flag("ParallelRefProcEnabled") {
            flags.push("-XX:+ParallelRefProcEnabled".to_string());
        }
        if !has_flag("MaxGCPauseMillis") {
            flags.push("-XX:MaxGCPauseMillis=100".to_string());
        }
        if !has_flag("UnlockExperimentalVMOptions") {
            flags.push("-XX:+UnlockExperimentalVMOptions".to_string());
        }
        if !has_flag("G1NewSizePercent") {
            flags.push("-XX:G1NewSizePercent=20".to_string());
        }
        if !has_flag("G1MaxNewSizePercent") {
            flags.push("-XX:G1MaxNewSizePercent=40".to_string());
        }
        if ram_mb >= 4096 && !has_flag("G1HeapRegionSize") {
            flags.push("-XX:G1HeapRegionSize=16M".to_string());
        }
        if !has_flag("G1ReservePercent") {
            flags.push("-XX:G1ReservePercent=15".to_string());
        }
        if !has_flag("MinHeapFreeRatio") {
            flags.push("-XX:MinHeapFreeRatio=15".to_string());
        }
        if !has_flag("MaxHeapFreeRatio") {
            flags.push("-XX:MaxHeapFreeRatio=35".to_string());
        }
        if !has_flag("G1PeriodicGCInterval") {
            flags.push("-XX:G1PeriodicGCInterval=60000".to_string());
        }
        if !has_flag("G1PeriodicGCSystemLoadThreshold") {
            flags.push("-XX:G1PeriodicGCSystemLoadThreshold=0".to_string());
        }
        if !has_flag("UseStringDeduplication") {
            flags.push("-XX:+UseStringDeduplication".to_string());
        }
    }
    if !has_flag("SoftRefLRUPolicyMSPerMB") {
        flags.push("-XX:SoftRefLRUPolicyMSPerMB=0".to_string());
    }
    if java_major >= 25 && !has_flag("UseCompactObjectHeaders") {
        flags.push("-XX:+UseCompactObjectHeaders".to_string());
    }
    flags
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MultiCoreBootPlan {
    pub cores: usize,
    pub worker_threads: usize,
    pub jit_threads: usize,
    pub parallel_gc: usize,
    pub conc_gc: usize,
}

pub(crate) fn detected_cpu_cores() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .max(1)
}

pub(crate) fn compute_multicore_boot_plan(cores: usize) -> MultiCoreBootPlan {
    let cores = cores.max(1);
    let worker_threads = if cores <= 1 {
        1
    } else {
        cores.saturating_sub(1).clamp(2, 16)
    };
    let jit_threads = if cores >= 4 {
        ((cores * 2) / 3).clamp(3, 12)
    } else {
        2
    };
    let parallel_gc = if cores <= 1 { 1 } else { cores.clamp(2, 16) };
    let conc_gc = (parallel_gc / 3).clamp(1, parallel_gc.min(6));
    MultiCoreBootPlan {
        cores,
        worker_threads,
        jit_threads,
        parallel_gc,
        conc_gc,
    }
}

pub(crate) fn compute_initial_heap_mb(ram_mb: u32, java_major: u32, multicore_boost: bool) -> u32 {
    let ram_mb = ram_mb.max(1024);
    if multicore_boost && java_major >= 17 && !cfg!(target_os = "android") && ram_mb >= 4096 {
        (ram_mb / 2).min(2048)
    } else if ram_mb >= 2048 {
        1024
    } else {
        512
    }
}

pub(crate) fn multicore_boot_booster_jvm_flags(
    java_major: u32,
    cores: usize,
    user_jvm_args: &str,
) -> Vec<String> {
    if cfg!(target_os = "android") || java_major == 0 || cores < 2 {
        return Vec::new();
    }

    let plan = compute_multicore_boot_plan(cores);
    let user_tokens: Vec<&str> = user_jvm_args.split_whitespace().collect();
    let has_flag = |flag_name: &str| {
        let pos = format!("-XX:+{flag_name}");
        let neg = format!("-XX:-{flag_name}");
        let kv = format!("-XX:{flag_name}=");
        user_tokens
            .iter()
            .any(|t| *t == pos || *t == neg || t.starts_with(&kv))
    };
    let has_prop = |prop_name: &str| {
        let prefix = format!("-D{prop_name}=");
        user_tokens.iter().any(|t| t.starts_with(&prefix))
    };
    let has_custom_gc = user_tokens
        .iter()
        .any(|t| (t.starts_with("-XX:+Use") && t.ends_with("GC")) || *t == "-XX:-UseG1GC");

    let mut flags = Vec::new();
    if !has_prop("max.bg.threads") {
        flags.push(format!("-Dmax.bg.threads={}", plan.worker_threads));
    }
    if !has_prop("java.util.concurrent.ForkJoinPool.common.parallelism") {
        flags.push(format!(
            "-Djava.util.concurrent.ForkJoinPool.common.parallelism={}",
            plan.worker_threads
        ));
    }

    if java_major >= 17 {
        if !has_flag("AlwaysActAsServerClassMachine") {
            flags.push("-XX:+AlwaysActAsServerClassMachine".to_string());
        }
        if !has_flag("TieredCompilation") {
            flags.push("-XX:+TieredCompilation".to_string());
        }
        if cores >= 4 && !has_flag("CICompilerCount") {
            flags.push(format!("-XX:CICompilerCount={}", plan.jit_threads));
        }
        if !has_flag("PerfDisableSharedMem") {
            flags.push("-XX:+PerfDisableSharedMem".to_string());
        }
        if !has_custom_gc {
            if !has_flag("ParallelGCThreads") {
                flags.push(format!("-XX:ParallelGCThreads={}", plan.parallel_gc));
            }
            if !has_flag("ConcGCThreads") {
                flags.push(format!("-XX:ConcGCThreads={}", plan.conc_gc));
            }
            if !has_flag("G1ConcRefinementThreads") {
                flags.push(format!("-XX:G1ConcRefinementThreads={}", plan.parallel_gc));
            }
        }
    }
    flags
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_full_jvm_and_game_args(
    profile: &GameProfile,
    account: &Account,
    access_token: &str,
    vanilla: &crate::vanilla::PreparedVanillaAssets,
    main_class: &str,
    include_client_jar: bool,
    loader_jvm_args: &[String],
    loader_game_args: &[String],
    legacy_mc_args_override: Option<&str>,
    authlib_jvm_args: &[String],
    quick_play_server: Option<&str>,
    java_major: u32,
) -> Vec<String> {
    let cp_sep = if cfg!(windows) { ";" } else { ":" };
    let mut cp_entries: Vec<String> = vanilla
        .libraries
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    if include_client_jar {
        cp_entries.push(vanilla.client_jar.display().to_string());
    }
    let classpath_str = cp_entries.join(cp_sep);

    let ram_mb = profile.ram_mb.max(1024);
    let xms_mb = compute_initial_heap_mb(ram_mb, java_major, profile.multicore_boot_booster);
    let mut args = vec![format!("-Xmx{ram_mb}M"), format!("-Xms{xms_mb}M")];
    args.extend(default_client_jvm_flags(
        java_major,
        ram_mb,
        &profile.jvm_args,
    ));
    if profile.multicore_boot_booster {
        args.extend(multicore_boot_booster_jvm_flags(
            java_major,
            detected_cpu_cores(),
            &profile.jvm_args,
        ));
    }

    // Preserve BOTH user-configured JVM arguments AND loader JVM arguments!
    for token in profile.jvm_args.split_whitespace() {
        if !token.starts_with("-Xmx") && !token.starts_with("-Xms") {
            args.push(token.to_string());
        }
    }

    for agent_flag in authlib_jvm_args {
        args.push(agent_flag.clone());
    }

    let mut vars = HashMap::new();
    vars.insert(
        "natives_directory",
        vanilla.natives_dir.display().to_string(),
    );
    vars.insert("launcher_name", "TriHienKun-Laucher".to_string());
    vars.insert("launcher_version", "1.0.0".to_string());
    vars.insert("classpath", classpath_str.clone());
    vars.insert("classpath_separator", cp_sep.to_string());
    vars.insert("auth_player_name", account.username.clone());
    vars.insert("version_name", profile.game_version.clone());
    vars.insert(
        "game_directory",
        profile.instance_path.display().to_string(),
    );
    let game_assets_dir = vanilla
        .virtual_assets_dir
        .as_ref()
        .unwrap_or(&vanilla.assets_dir);
    vars.insert("assets_root", vanilla.assets_dir.display().to_string());
    vars.insert("game_assets", game_assets_dir.display().to_string());
    vars.insert("assets_index_name", vanilla.asset_index_id.clone());
    vars.insert("auth_uuid", account.uuid.replace('-', ""));
    vars.insert("auth_access_token", access_token.to_string());
    vars.insert("clientid", "0".to_string());
    vars.insert("auth_xuid", "0".to_string());
    vars.insert(
        "user_type",
        if account.account_type == AccountType::Microsoft {
            "msa".to_string()
        } else {
            "legacy".to_string()
        },
    );
    vars.insert("version_type", "TriHienKun".to_string());
    vars.insert("user_properties", "{}".to_string());

    let custom_res = profile
        .window_width
        .filter(|&w| w >= 320)
        .zip(profile.window_height.filter(|&h| h >= 240));

    let mut features = HashMap::new();
    if let Some((w, h)) = custom_res {
        vars.insert("resolution_width", w.to_string());
        vars.insert("resolution_height", h.to_string());
        features.insert("has_custom_resolution".to_string(), true);
    }

    if let Some(ref v_args) = vanilla.version_json.arguments {
        for raw in &v_args.jvm {
            append_evaluated_arg(raw, &vars, &features, &mut args);
        }
    } else {
        #[cfg(target_os = "macos")]
        args.push("-XstartOnFirstThread".into());
        args.push(format!(
            "-Djava.library.path={}",
            vanilla.natives_dir.display()
        ));
        args.push("-cp".into());
        args.push(classpath_str.clone());
    }

    if !args.iter().any(|a| a == "-cp" || a == "-classpath") {
        args.push("-cp".into());
        args.push(classpath_str);
    }

    let mut idx = 0;
    while idx < loader_jvm_args.len() {
        let token = substitute_placeholders(&loader_jvm_args[idx], &vars);
        if (token == "-cp" || token == "-classpath") && idx + 1 < loader_jvm_args.len() {
            let cp_val = substitute_placeholders(&loader_jvm_args[idx + 1], &vars);
            if let Some(existing_pos) = args.iter().position(|a| a == "-cp" || a == "-classpath") {
                if existing_pos + 1 < args.len() {
                    args[existing_pos + 1] = cp_val;
                }
            } else {
                args.push(token);
                args.push(cp_val);
            }
            idx += 2;
        } else {
            args.push(token);
            idx += 1;
        }
    }

    args.push(main_class.to_string());

    let legacy_tpl =
        legacy_mc_args_override.or(vanilla.version_json.minecraft_arguments.as_deref());

    if let Some(tpl) = legacy_tpl {
        for tok in tpl.split_whitespace() {
            args.push(substitute_placeholders(tok, &vars));
        }
    } else if let Some(ref v_args) = vanilla.version_json.arguments {
        for raw in &v_args.game {
            append_evaluated_arg(raw, &vars, &features, &mut args);
        }
    }

    for l_game in loader_game_args {
        args.push(substitute_placeholders(l_game, &vars));
    }

    if let Some((w, h)) = custom_res {
        if !args.iter().any(|a| a == "--width") {
            args.push("--width".into());
            args.push(w.to_string());
            args.push("--height".into());
            args.push(h.to_string());
        }
    }

    if profile.fullscreen && !args.iter().any(|a| a == "--fullscreen") {
        args.push("--fullscreen".into());
    }

    if let Some(addr) = quick_play_server.map(str::trim).filter(|s| !s.is_empty()) {
        if supports_quick_play(&vanilla.version_json) {
            args.push("--quickPlayMultiplayer".into());
            args.push(addr.to_string());
        } else {
            let (host, port) = split_legacy_server_addr(addr);
            args.push("--server".into());
            args.push(host.to_string());
            args.push("--port".into());
            args.push(port.to_string());
        }
    }

    args
}

pub(crate) fn split_legacy_server_addr(addr: &str) -> (&str, &str) {
    let trimmed = addr.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((host, after)) = rest.split_once(']') {
            if let Some(port) = after.strip_prefix(':') {
                if !port.is_empty() && port.parse::<u16>().is_ok() {
                    return (host, port);
                }
            }
            return (host, "25565");
        }
    }
    let colon_count = trimmed.bytes().filter(|&b| b == b':').count();
    if colon_count > 1 {
        return (trimmed, "25565");
    }
    if let Some((host, port)) = trimmed.rsplit_once(':') {
        if port.is_empty() {
            return (host, "25565");
        }
        if port.parse::<u16>().is_ok() {
            return (host, port);
        }
    }
    (trimmed, "25565")
}

fn json_value_declares_quick_play_multiplayer(val: &Value) -> bool {
    match val {
        Value::String(s) => s == "--quickPlayMultiplayer" || s.contains("${quickPlayMultiplayer}"),
        Value::Array(items) => items.iter().any(json_value_declares_quick_play_multiplayer),
        Value::Object(map) => {
            if map
                .get("features")
                .and_then(Value::as_object)
                .is_some_and(|f| f.contains_key("is_quick_play_multiplayer"))
            {
                return true;
            }
            map.values().any(json_value_declares_quick_play_multiplayer)
        }
        _ => false,
    }
}

fn parse_weekly_snapshot_year_week(id: &str) -> Option<(u32, u32)> {
    let bytes = id.as_bytes();
    if bytes.len() < 5 {
        return None;
    }
    let w_pos = id.find(['w', 'W'])?;
    if w_pos != 2 {
        return None;
    }
    let year = id[..2].parse::<u32>().ok()?;
    let rest = &id[3..];
    let digit_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len == 0 {
        return None;
    }
    let week = rest[..digit_len].parse::<u32>().ok()?;
    Some((year, week))
}

pub(crate) fn supports_quick_play(vj: &VanillaVersionJson) -> bool {
    if let Some(ref arguments) = vj.arguments {
        if arguments
            .game
            .iter()
            .any(json_value_declares_quick_play_multiplayer)
        {
            return true;
        }
    }
    if let Some((year, week)) = parse_weekly_snapshot_year_week(vj.id.trim()) {
        return year >= 24 || (year == 23 && week >= 14);
    }
    let parts: Vec<u32> = vj
        .id
        .split(['.', '-'])
        .filter_map(|s| s.parse::<u32>().ok())
        .collect();
    match parts.as_slice() {
        [first, ..] if (25..100).contains(first) => true,
        [1, minor, ..] => *minor >= 20,
        _ => false,
    }
}

fn append_evaluated_arg(
    val: &Value,
    vars: &HashMap<&str, String>,
    features: &HashMap<String, bool>,
    out: &mut Vec<String>,
) {
    match val {
        Value::String(s) => out.push(substitute_placeholders(s, vars)),
        Value::Object(obj) => {
            if let Some(rules_val) = obj.get("rules") {
                if let Ok(rules) = serde_json::from_value::<Vec<MojangRule>>(rules_val.clone()) {
                    if !evaluate_rules(Some(&rules), features) {
                        return;
                    }
                }
            }
            if let Some(v) = obj.get("value") {
                match v {
                    Value::String(s) => out.push(substitute_placeholders(s, vars)),
                    Value::Array(arr) => {
                        for item in arr {
                            if let Some(s) = item.as_str() {
                                out.push(substitute_placeholders(s, vars));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn substitute_placeholders(input: &str, vars: &HashMap<&str, String>) -> String {
    let mut result = input.to_string();
    for (k, v) in vars {
        let needle = format!("${{{k}}}");
        if result.contains(&needle) {
            result = result.replace(&needle, v);
        }
    }
    result
}

#[cfg(windows)]
async fn apply_windows_discrete_gpu_preference(java_bin: &Path) {
    let java_str = java_bin.display().to_string().replace('/', "\\");
    let mut cmd = Command::new("reg");
    cmd.args([
        "add",
        r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences",
        "/v",
        &java_str,
        "/t",
        "REG_SZ",
        "/d",
        "GpuPreference=2;",
        "/f",
    ]);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.output().await;
}

#[cfg(not(windows))]
async fn apply_windows_discrete_gpu_preference(_java_bin: &Path) {}

pub fn should_start_local_yggdrasil(
    profile: &thk_core::models::GameProfile,
    account: &thk_core::models::Account,
) -> bool {
    if profile.use_server_skin || account.account_type != AccountType::Offline {
        return false;
    }
    account.skin_variant == SkinVariant::Slim
        || account
            .custom_skin_path
            .as_ref()
            .is_some_and(|p| p.is_file())
        || account
            .custom_cape_path
            .as_ref()
            .is_some_and(|p| p.is_file())
        || account
            .custom_elytra_path
            .as_ref()
            .is_some_and(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use thk_core::models::{Account, GameProfile, LoaderType};

    fn sample_profile(use_server_skin: bool) -> GameProfile {
        GameProfile {
            id: "srv-skin-test".into(),
            name: "Prominence II".into(),
            game_version: "26.4.1".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.20.1".into()),
            instance_path: PathBuf::from("instances/prominence"),
            is_custom_path: false,
            ram_mb: 5120,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: None,
            window_height: None,
            fullscreen: false,
            use_server_skin,
            multicore_boot_booster: true,
            total_play_seconds: 0,
            session_count: 0,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        }
    }

    fn sample_account(account_type: AccountType, skin_variant: SkinVariant) -> Account {
        Account {
            id: "acct-1".into(),
            username: "TriHienKun".into(),
            uuid: "08020636-edea-3f99-a95e-55c88555494d".into(),
            account_type,
            skin_variant,
            skin_url: None,
            cape_url: None,
            custom_skin_path: None,
            custom_cape_path: None,
            custom_elytra_path: None,
            custom_model_path: None,
            custom_model_engine: None,
            token_expires_at: None,
            oauth_client_id: None,
            created_at: 0,
        }
    }

    #[test]
    fn use_server_skin_disables_local_yggdrasil_for_offline_accounts() {
        let local_prof = sample_profile(false);
        let server_prof = sample_profile(true);

        let slim_offline = sample_account(AccountType::Offline, SkinVariant::Slim);
        assert!(should_start_local_yggdrasil(&local_prof, &slim_offline));
        assert!(!should_start_local_yggdrasil(&server_prof, &slim_offline));

        let tmp_skin =
            std::env::temp_dir().join(format!("thk-skin-gate-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&tmp_skin, b"png").unwrap();

        let mut wide_custom = sample_account(AccountType::Offline, SkinVariant::Wide);
        assert!(!should_start_local_yggdrasil(&local_prof, &wide_custom));
        wide_custom.custom_skin_path = Some(tmp_skin.clone());
        assert!(should_start_local_yggdrasil(&local_prof, &wide_custom));
        assert!(!should_start_local_yggdrasil(&server_prof, &wide_custom));

        let mut ms_acct = sample_account(AccountType::Microsoft, SkinVariant::Slim);
        ms_acct.custom_skin_path = Some(tmp_skin.clone());
        assert!(!should_start_local_yggdrasil(&local_prof, &ms_acct));
        assert!(!should_start_local_yggdrasil(&server_prof, &ms_acct));

        let _ = std::fs::remove_file(&tmp_skin);
    }

    #[test]
    fn multicore_boot_booster_scales_threads_safely_and_respects_overrides() {
        for cores in [1usize, 2, 4, 6, 8, 12, 16, 24, 32] {
            let plan = compute_multicore_boot_plan(cores);
            assert!(plan.conc_gc <= plan.parallel_gc);
            assert!(plan.jit_threads >= 2 && plan.jit_threads <= 12);
            assert!(plan.worker_threads >= 1 && plan.worker_threads <= 16);
        }

        let plan12 = compute_multicore_boot_plan(12);
        assert_eq!(plan12.worker_threads, 11);
        assert_eq!(plan12.jit_threads, 8);
        assert_eq!(plan12.parallel_gc, 12);
        assert_eq!(plan12.conc_gc, 4);

        let flags12 = multicore_boot_booster_jvm_flags(25, 12, "");
        assert!(flags12.contains(&"-Dmax.bg.threads=11".to_string()));
        assert!(flags12
            .contains(&"-Djava.util.concurrent.ForkJoinPool.common.parallelism=11".to_string()));
        assert!(flags12.contains(&"-XX:+AlwaysActAsServerClassMachine".to_string()));
        assert!(flags12.contains(&"-XX:+TieredCompilation".to_string()));
        assert!(flags12.contains(&"-XX:CICompilerCount=8".to_string()));
        assert!(flags12.contains(&"-XX:+PerfDisableSharedMem".to_string()));
        assert!(flags12.contains(&"-XX:ParallelGCThreads=12".to_string()));
        assert!(flags12.contains(&"-XX:ConcGCThreads=4".to_string()));
        assert!(flags12.contains(&"-XX:G1ConcRefinementThreads=12".to_string()));

        // Java 8 still receives safe Minecraft / ForkJoinPool worker properties without Java 17+ G1 flags
        let flags_j8 = multicore_boot_booster_jvm_flags(8, 12, "");
        assert!(flags_j8.contains(&"-Dmax.bg.threads=11".to_string()));
        assert!(!flags_j8.iter().any(|f| f.starts_with("-XX:")));

        // Java 0 (mobile builder path) and 1-core CPUs emit nothing
        assert!(multicore_boot_booster_jvm_flags(0, 12, "").is_empty());
        assert!(multicore_boot_booster_jvm_flags(25, 1, "").is_empty());

        // Custom GC and manual user overrides are honored cleanly
        let custom_override = multicore_boot_booster_jvm_flags(
            25,
            12,
            "-XX:+UseZGC -XX:CICompilerCount=6 -Dmax.bg.threads=4 -XX:-PerfDisableSharedMem",
        );
        assert!(!custom_override
            .iter()
            .any(|f| f.starts_with("-Dmax.bg.threads=")));
        assert!(!custom_override
            .iter()
            .any(|f| f.starts_with("-XX:CICompilerCount=")));
        assert!(!custom_override
            .iter()
            .any(|f| f.contains("PerfDisableSharedMem")));
        assert!(!custom_override
            .iter()
            .any(|f| f.starts_with("-XX:ParallelGCThreads=")));
        assert!(!custom_override
            .iter()
            .any(|f| f.starts_with("-XX:G1ConcRefinementThreads=")));

        assert_eq!(compute_initial_heap_mb(5120, 25, true), 2048);
        assert_eq!(compute_initial_heap_mb(5120, 25, false), 1024);
        assert_eq!(compute_initial_heap_mb(2048, 25, true), 1024);
        assert_eq!(compute_initial_heap_mb(1024, 25, true), 512);
    }
}

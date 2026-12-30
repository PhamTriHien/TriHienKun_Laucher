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
use std::time::{Duration, Instant, SystemTime};
use thk_auth::{
    ensure_authlib_injector_cancellable, ensure_valid_minecraft_token,
    start_local_yggdrasil_with_paths, LocalYggdrasilHandle,
};
use thk_core::models::{
    Account, AccountType, DownloadProgress, GameProfile, JavaRuntimeMode, LoaderType,
    MobileRendererMode, SkinVariant,
};
use thk_core::{AppPaths, Database, DownloadManager, ThkError, ThkResult};
use thk_java::{ensure_mojang_java, ensure_optimal_java, probe_java_binary, RequiredJavaSpec};
use thk_mods::ensure_fabric_performance_mods;
use tokio::io::BufReader;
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
    pub instance_path: PathBuf,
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
                    instance_path: req.profile.instance_path.clone(),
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
        let has_sibling_session_in_dir = {
            let norm_self = normalize_instance_dir_key(&req.profile.instance_path);
            let guard = self.running.read().unwrap_or_else(|e| e.into_inner());
            guard.iter().any(|(k, e)| {
                k != &key && normalize_instance_dir_key(&e.instance_path) == norm_self
            })
        };
        let sweep_dir = req.profile.instance_path.clone();
        let _ = tokio::task::spawn_blocking(move || {
            sweep_stale_instance_launch_artifacts(&sweep_dir, !has_sibling_session_in_dir);
        })
        .await;

        let host_ram_mb = thk_core::detect_host_total_ram_mb();
        let clamped_ram_mb = thk_core::clamp_client_ram_mb(req.profile.ram_mb, host_ram_mb);
        if clamped_ram_mb < req.profile.ram_mb {
            emit_supervisor_log(
                &logs_buf,
                &self.events_tx,
                &key,
                format!(
                    "[THK] Tự động điều chỉnh RAM cấp phát {} MB -> {} MB theo tổng RAM thiết bị ({} MB) để giữ bộ nhớ dự phòng cho OS & GPU.",
                    req.profile.ram_mb,
                    clamped_ram_mb,
                    host_ram_mb.unwrap_or(clamped_ram_mb)
                ),
            );
            req.profile.ram_mb = clamped_ram_mb;
        }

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
            match ensure_authlib_injector_cancellable(&self.downloader, &self.paths, Some(&cancel))
                .await
            {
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
                            let effective_agent_jar = if cfg!(windows)
                                && !agent_jar.to_string_lossy().is_ascii()
                                && relativize_path_to_base(&agent_jar, &req.profile.instance_path)
                                    .is_none_or(|r| !r.to_string_lossy().is_ascii())
                            {
                                let staged_agent = vanilla.natives_dir.join("authlib-injector.jar");
                                let _ = std::fs::create_dir_all(&vanilla.natives_dir);
                                if std::fs::hard_link(&agent_jar, &staged_agent)
                                    .or_else(|_| {
                                        std::fs::copy(&agent_jar, &staged_agent).map(|_| ())
                                    })
                                    .is_ok()
                                {
                                    staged_agent
                                } else {
                                    agent_jar
                                }
                            } else {
                                agent_jar
                            };
                            authlib_jvm_args = handle.jvm_args(&effective_agent_jar);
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
                Err(ThkError::Cancelled) => return Err(ThkError::Cancelled),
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
            let inst_for_cb = req.profile.instance_path.clone();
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
                                instance_path: inst_for_cb,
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
                let plan =
                    compute_multicore_boot_plan_for_host(cores, host_ram_mb, req.profile.ram_mb);
                let xms_mb = compute_initial_heap_mb_for_host(
                    req.profile.ram_mb,
                    host_ram_mb,
                    java_install.major_version,
                    true,
                );
                emit_supervisor_log(
                    &logs_buf,
                    &self.events_tx,
                    &key,
                    format!(
                        "[THK] Multi-Core Boot Booster active ({} CPU threads, host RAM {:?} MB -> Worker={}, JIT={}, GC={}/{}, Xms={}M)",
                        plan.cores,
                        host_ram_mb,
                        plan.worker_threads,
                        plan.jit_threads,
                        plan.parallel_gc,
                        plan.conc_gc,
                        xms_mb
                    ),
                );
            }
        }

        let full_args = build_full_jvm_and_game_args_for_vendor(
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
            Some(&java_install.vendor),
            host_ram_mb,
        );

        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }

        let (launch_args, mut argfile_guard) = prepare_command_args_with_argfile(
            &full_args,
            java_install.major_version,
            &req.profile.instance_path,
        )?;

        if cancel.is_cancelled() {
            argfile_guard.cleanup_now().await;
            return Err(ThkError::Cancelled);
        }

        let mut cmd = Command::new(&java_install.path);
        thk_java::configure_tokio_java_command_env(
            &mut cmd,
            &java_install.path,
            Some(&req.profile.instance_path),
        );
        cmd.args(&launch_args)
            .current_dir(&req.profile.instance_path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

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
                        instance_path: req.profile.instance_path.clone(),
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

        let stdout_handle = child.stdout.take().map(|stdout| {
            spawn_log_reader(
                stdout,
                Arc::clone(&logs_buf),
                self.events_tx.clone(),
                key.clone(),
            )
        });
        let stderr_handle = child.stderr.take().map(|stderr| {
            spawn_log_reader(
                stderr,
                Arc::clone(&logs_buf),
                self.events_tx.clone(),
                key.clone(),
            )
        });

        let exit_code = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
                -1
            }
            status_res = child.wait() => {
                match status_res {
                    Ok(st) => st.code().unwrap_or(-1),
                    Err(_) => -1,
                }
            }
        };

        if let Some(handle) = stdout_handle {
            let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
        }
        if let Some(handle) = stderr_handle {
            let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
        }

        argfile_guard.cleanup_now().await;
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

struct LaunchArgfilesGuard {
    files: Vec<PathBuf>,
}

impl LaunchArgfilesGuard {
    fn new(files: Vec<PathBuf>) -> Self {
        Self { files }
    }

    async fn cleanup_now(&mut self) {
        for f in self.files.drain(..) {
            let _ = tokio::fs::remove_file(f).await;
        }
    }
}

impl Drop for LaunchArgfilesGuard {
    fn drop(&mut self) {
        for f in self.files.drain(..) {
            let _ = std::fs::remove_file(f);
        }
    }
}

fn normalize_instance_dir_key(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s
    }
}

fn sweep_stale_instance_launch_artifacts(instance_dir: &Path, sweep_natives: bool) {
    let Ok(entries) = std::fs::read_dir(instance_dir) else {
        return;
    };
    let stale_cutoff = SystemTime::now().checked_sub(Duration::from_secs(300));
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let name = fname.to_string_lossy();
        let path = entry.path();
        if sweep_natives && name.starts_with(".thk-natives-") && path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else if (name.starts_with(".thk-launch-")
            && (name.ends_with(".args") || name.ends_with(".jar")))
            && path.is_file()
        {
            let is_stale = stale_cutoff.is_none_or(|cutoff| {
                entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .is_some_and(|mtime| mtime < cutoff)
            });
            if is_stale {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

pub fn format_java_argfile_token(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub fn format_java_argfile_content(args: &[String]) -> String {
    let mut lines = String::new();
    for arg in args {
        lines.push_str(&format_java_argfile_token(arg));
        lines.push('\n');
    }
    lines
}

fn relativize_path_to_base(target: &Path, base: &Path) -> Option<PathBuf> {
    let mut t_comps = target.components().peekable();
    let mut b_comps = base.components().peekable();
    match (t_comps.peek(), b_comps.peek()) {
        (Some(std::path::Component::Prefix(tp)), Some(std::path::Component::Prefix(bp))) => {
            if !tp
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&bp.as_os_str().to_string_lossy())
            {
                return None;
            }
        }
        (Some(std::path::Component::RootDir), Some(std::path::Component::RootDir)) => {}
        _ => return None,
    }

    let mut shared = 0usize;
    let t_vec: Vec<_> = target.components().collect();
    let b_vec: Vec<_> = base.components().collect();
    while shared < t_vec.len() && shared < b_vec.len() {
        let same = if cfg!(windows) {
            t_vec[shared]
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b_vec[shared].as_os_str().to_string_lossy())
        } else {
            t_vec[shared] == b_vec[shared]
        };
        if !same {
            break;
        }
        shared += 1;
    }
    if shared == 0 {
        return None;
    }
    let mut rel = PathBuf::new();
    for comp in &b_vec[shared..] {
        if matches!(comp, std::path::Component::Normal(_)) {
            rel.push("..");
        }
    }
    for comp in &t_vec[shared..] {
        rel.push(comp.as_os_str());
    }
    if rel.as_os_str().is_empty() {
        rel.push(".");
    }
    Some(rel)
}

fn relativize_classpath_entries_if_ascii(classpath: &str, instance_dir: &Path) -> String {
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut out = Vec::new();
    for entry in classpath.split(sep) {
        if entry.is_ascii() {
            out.push(entry.to_string());
            continue;
        }
        if let Some(rel) = relativize_path_to_base(Path::new(entry), instance_dir) {
            let rel_s = rel.display().to_string();
            if rel_s.is_ascii() {
                out.push(rel_s);
                continue;
            }
        }
        out.push(entry.to_string());
    }
    out.join(&sep.to_string())
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".thk-probe-{}", uuid::Uuid::new_v4()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn resolve_ascii_argfile_dir(instance_dir: &Path) -> PathBuf {
    if instance_dir.to_string_lossy().is_ascii() && is_dir_writable(instance_dir) {
        return instance_dir.to_path_buf();
    }
    let temp = std::env::temp_dir();
    if temp.to_string_lossy().is_ascii() && is_dir_writable(&temp) {
        return temp;
    }
    #[cfg(windows)]
    {
        let pub_temp = PathBuf::from(r"C:\Users\Public");
        if pub_temp.is_dir() && is_dir_writable(&pub_temp) {
            return pub_temp;
        }
    }
    instance_dir.to_path_buf()
}

fn relativize_path_arg_if_ascii(raw_value: &str, instance_dir: &Path) -> String {
    if raw_value.is_ascii() {
        return raw_value.to_string();
    }
    let path = Path::new(raw_value);
    if let Some(rel) = relativize_path_to_base(path, instance_dir) {
        let rel_s = rel.display().to_string();
        if rel_s.is_ascii() {
            return rel_s;
        }
    }
    raw_value.to_string()
}

fn relativize_windows_path_args(args: &mut [String], instance_dir: &Path) {
    const PREFIX_PROPS: [&str; 6] = [
        "-Djava.library.path=",
        "-Djna.tmpdir=",
        "-Dorg.lwjgl.system.SharedLibraryExtractPath=",
        "-Dio.netty.native.workdir=",
        "-DlibraryDirectory=",
        "-Dminecraft.applet.TargetDirectory=",
    ];
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = &args[idx];
        if (arg == "-cp" || arg == "-classpath" || arg == "-p" || arg == "--module-path")
            && idx + 1 < args.len()
        {
            args[idx + 1] = relativize_classpath_entries_if_ascii(&args[idx + 1], instance_dir);
            idx += 2;
            continue;
        }
        if (arg == "--gameDir" || arg == "--assetsDir" || arg == "--assetIndex")
            && idx + 1 < args.len()
        {
            if arg == "--gameDir" {
                args[idx + 1] = ".".to_string();
            } else if arg == "--assetsDir" {
                args[idx + 1] = relativize_path_arg_if_ascii(&args[idx + 1], instance_dir);
            }
            idx += 2;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("-javaagent:") {
            if let Some((jar_part, opt_part)) = rest.split_once('=') {
                let rel_jar = relativize_path_arg_if_ascii(jar_part, instance_dir);
                args[idx] = format!("-javaagent:{rel_jar}={opt_part}");
            } else {
                let rel_jar = relativize_path_arg_if_ascii(rest, instance_dir);
                args[idx] = format!("-javaagent:{rel_jar}");
            }
            idx += 1;
            continue;
        }
        for prefix in PREFIX_PROPS {
            if let Some(val) = arg.strip_prefix(prefix) {
                let rel_val = relativize_path_arg_if_ascii(val, instance_dir);
                args[idx] = format!("{prefix}{rel_val}");
                break;
            }
        }
        idx += 1;
    }
}

fn disallows_manifest_cp_jar(args: &[String]) -> bool {
    args.iter().any(|a| {
        let lower = a.to_ascii_lowercase();
        lower.contains("fabricmc")
            || lower.contains("quiltmc")
            || lower.contains("bootstraplauncher")
            || lower.contains("neoforged")
            || lower.contains("cpw.mods")
            || lower.contains("forgebootstrap")
    })
}

fn encode_jar_manifest_file_uri(entry: &str, instance_dir: &Path) -> String {
    let path = Path::new(entry);
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        instance_dir.join(path)
    };
    let raw = abs.to_string_lossy().replace('\\', "/");
    let trimmed = raw.strip_prefix("//?/").unwrap_or(&raw);
    let with_leading_slash = if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    };
    let mut encoded = String::with_capacity(with_leading_slash.len() + 16);
    encoded.push_str("file://");
    for &b in with_leading_slash.as_bytes() {
        let unreserved_or_sep =
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/' | b':');
        if unreserved_or_sep {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    encoded
}

fn write_classpath_manifest_jar(
    classpath: &str,
    instance_dir: &Path,
    argfile_dir: &Path,
) -> ThkResult<PathBuf> {
    use std::io::Write;
    let sep = if cfg!(windows) { ';' } else { ':' };
    let uris: Vec<String> = classpath
        .split(sep)
        .filter(|s| !s.trim().is_empty())
        .map(|entry| encode_jar_manifest_file_uri(entry, instance_dir))
        .collect();
    let full_header = format!(
        "Manifest-Version: 1.0\r\nClass-Path: {}\r\n",
        uris.join(" ")
    );

    let mut wrapped = Vec::with_capacity(full_header.len() + 128);
    for raw_line in full_header.split("\r\n") {
        if raw_line.is_empty() {
            continue;
        }
        let bytes = raw_line.as_bytes();
        if bytes.len() <= 70 {
            wrapped.extend_from_slice(bytes);
            wrapped.extend_from_slice(b"\r\n");
        } else {
            wrapped.extend_from_slice(&bytes[..70]);
            wrapped.extend_from_slice(b"\r\n");
            let mut pos = 70;
            while pos < bytes.len() {
                let take = (bytes.len() - pos).min(69);
                wrapped.push(b' ');
                wrapped.extend_from_slice(&bytes[pos..pos + take]);
                wrapped.extend_from_slice(b"\r\n");
                pos += take;
            }
        }
    }
    wrapped.extend_from_slice(b"\r\n");

    let jar_path = argfile_dir.join(format!(".thk-launch-cp-{}.jar", uuid::Uuid::new_v4()));
    let file = std::fs::File::create(&jar_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("META-INF/MANIFEST.MF", opts)
        .map_err(|e| ThkError::Process(format!("Failed creating classpath manifest JAR: {e}")))?;
    zip.write_all(&wrapped)?;
    let mut inner = zip
        .finish()
        .map_err(|e| ThkError::Process(format!("Failed finalizing classpath manifest JAR: {e}")))?;
    inner.flush()?;
    Ok(jar_path)
}

fn prepare_command_args_with_argfile(
    full_args: &[String],
    java_major: u32,
    instance_dir: &Path,
) -> ThkResult<(Vec<String>, LaunchArgfilesGuard)> {
    const CMDLINE_ARGFILE_THRESHOLD: usize = 24_000;
    let mut normalized = full_args.to_vec();
    if cfg!(windows) {
        relativize_windows_path_args(&mut normalized, instance_dir);
    }

    let estimated_chars: usize = normalized.iter().map(|s| s.len() + 3).sum();
    if java_major < 9 || estimated_chars <= CMDLINE_ARGFILE_THRESHOLD {
        return Ok((normalized, LaunchArgfilesGuard::new(Vec::new())));
    }

    let argfile_dir = resolve_ascii_argfile_dir(instance_dir);
    let can_use_ascii_argfile = argfile_dir.to_string_lossy().is_ascii();
    let allow_manifest_cp_jar = !disallows_manifest_cp_jar(&normalized);
    let mut created_files = Vec::new();

    for idx in 0..normalized.len().saturating_sub(1) {
        let is_cp = normalized[idx] == "-cp" || normalized[idx] == "-classpath";
        let is_mp = normalized[idx] == "-p" || normalized[idx] == "--module-path";
        if (is_cp || is_mp) && !normalized[idx + 1].is_ascii() {
            normalized[idx + 1] =
                relativize_classpath_entries_if_ascii(&normalized[idx + 1], instance_dir);
            if cfg!(windows)
                && is_cp
                && allow_manifest_cp_jar
                && can_use_ascii_argfile
                && !normalized[idx + 1].is_ascii()
                && normalized[idx + 1].len() > 8_000
            {
                if let Ok(cp_jar) =
                    write_classpath_manifest_jar(&normalized[idx + 1], instance_dir, &argfile_dir)
                {
                    normalized[idx + 1] = cp_jar.display().to_string();
                    created_files.push(cp_jar);
                }
            }
        }
    }

    if !can_use_ascii_argfile {
        return Ok((normalized, LaunchArgfilesGuard::new(created_files)));
    }

    let mut final_cmd_args = Vec::new();
    let mut ascii_batch: Vec<String> = Vec::new();

    let flush_batch = |batch: &mut Vec<String>,
                       cmd_out: &mut Vec<String>,
                       files_out: &mut Vec<PathBuf>|
     -> ThkResult<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let batch_len: usize = batch.iter().map(|s| s.len() + 3).sum();
        if batch.len() < 4 && batch_len < 512 {
            cmd_out.append(batch);
            return Ok(());
        }
        let argfile_path = argfile_dir.join(format!(".thk-launch-{}.args", uuid::Uuid::new_v4()));
        let content = format_java_argfile_content(batch);
        std::fs::write(&argfile_path, content.as_bytes())?;
        cmd_out.push(format!("@{}", argfile_path.display()));
        files_out.push(argfile_path);
        batch.clear();
        Ok(())
    };

    for arg in normalized {
        if arg.is_ascii() {
            ascii_batch.push(arg);
        } else {
            flush_batch(&mut ascii_batch, &mut final_cmd_args, &mut created_files)?;
            final_cmd_args.push(arg);
        }
    }
    flush_batch(&mut ascii_batch, &mut final_cmd_args, &mut created_files)?;

    Ok((final_cmd_args, LaunchArgfilesGuard::new(created_files)))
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
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut buf_reader = BufReader::new(reader);
        let mut line_buf = Vec::with_capacity(512);
        while let Some(line) = crate::loaders::read_lossy_line(&mut buf_reader, &mut line_buf).await
        {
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
    })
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

pub fn split_jvm_args_quoted(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote_char: Option<char> = None;
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote_char {
            Some(q) => {
                if ch == '\\' && q == '"' && chars.peek() == Some(&'"') {
                    current.push('"');
                    let _ = chars.next();
                } else if ch == q {
                    quote_char = None;
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote_char = Some(ch);
                    in_token = true;
                } else if ch.is_whitespace() {
                    if in_token {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else {
                    current.push(ch);
                    in_token = true;
                }
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

fn is_openj9_vendor(vendor: Option<&str>) -> bool {
    vendor.is_some_and(|v| {
        let low = v.to_ascii_lowercase();
        low.contains("openj9") || low.contains("semeru")
    })
}

#[cfg(test)]
pub(crate) fn default_client_jvm_flags(
    java_major: u32,
    ram_mb: u32,
    user_jvm_args: &str,
) -> Vec<String> {
    default_client_jvm_flags_for_vendor(java_major, ram_mb, user_jvm_args, None)
}

pub(crate) fn default_client_jvm_flags_for_vendor(
    java_major: u32,
    ram_mb: u32,
    user_jvm_args: &str,
    java_vendor: Option<&str>,
) -> Vec<String> {
    if java_major < 17 || is_openj9_vendor(java_vendor) {
        return Vec::new();
    }

    let user_tokens = split_jvm_args_quoted(user_jvm_args);
    let has_flag = |flag_name: &str| {
        let pos = format!("-XX:+{flag_name}");
        let neg = format!("-XX:-{flag_name}");
        let kv = format!("-XX:{flag_name}=");
        user_tokens
            .iter()
            .any(|t| *t == pos || *t == neg || t.starts_with(&kv))
    };
    let experimental_disabled = user_tokens
        .iter()
        .any(|t| t == "-XX:-UnlockExperimentalVMOptions");
    let has_custom_gc = user_tokens.iter().any(|t| {
        (t.starts_with("-XX:+Use") && t.ends_with("GC") && t != "-XX:+UseG1GC")
            || t == "-XX:-UseG1GC"
    });

    let mut flags = Vec::new();
    if !has_custom_gc {
        if !user_tokens.iter().any(|t| t == "-XX:+UseG1GC") {
            flags.push("-XX:+UseG1GC".to_string());
        }
        if !has_flag("ParallelRefProcEnabled") {
            flags.push("-XX:+ParallelRefProcEnabled".to_string());
        }
        if !has_flag("MaxGCPauseMillis") {
            flags.push("-XX:MaxGCPauseMillis=100".to_string());
        }
        if !experimental_disabled {
            if !has_flag("UnlockExperimentalVMOptions") {
                flags.push("-XX:+UnlockExperimentalVMOptions".to_string());
            }
            if !has_flag("G1NewSizePercent") && !has_flag("G1MaxNewSizePercent") {
                flags.push("-XX:G1NewSizePercent=20".to_string());
                flags.push("-XX:G1MaxNewSizePercent=40".to_string());
            }
            if !has_flag("G1ReservePercent") {
                flags.push("-XX:G1ReservePercent=15".to_string());
            }
        }
        if ram_mb >= 4096 && !has_flag("G1HeapRegionSize") {
            flags.push("-XX:G1HeapRegionSize=16M".to_string());
        }
        if !has_flag("MinHeapFreeRatio") && !has_flag("MaxHeapFreeRatio") {
            flags.push("-XX:MinHeapFreeRatio=15".to_string());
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
    if java_major >= 25
        && !has_flag("UseCompactObjectHeaders")
        && !user_tokens
            .iter()
            .any(|t| t == "-XX:-UseCompressedClassPointers")
    {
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

pub(crate) fn compute_multicore_boot_plan_for_host(
    cores: usize,
    host_ram_mb: Option<u32>,
    allocated_ram_mb: u32,
) -> MultiCoreBootPlan {
    let cores = cores.max(1);
    let ram_capped_cores = if host_ram_mb.is_some_and(|h| h <= 8192) || allocated_ram_mb <= 3072 {
        cores.min(4)
    } else if host_ram_mb.is_some_and(|h| h <= 12288) || allocated_ram_mb <= 5120 {
        cores.min(8)
    } else {
        cores
    };
    let mut plan = compute_multicore_boot_plan(ram_capped_cores);
    plan.cores = cores;
    plan
}

pub(crate) fn compute_initial_heap_mb(ram_mb: u32, java_major: u32, multicore_boost: bool) -> u32 {
    let ram_mb = ram_mb.max(thk_core::models::MIN_MANAGED_JVM_RAM_MB);
    let target =
        if multicore_boost && java_major >= 17 && !cfg!(target_os = "android") && ram_mb >= 4096 {
            (ram_mb / 2).min(2048)
        } else if ram_mb >= 2048 {
            1024
        } else {
            512
        };
    target.min(ram_mb)
}

pub(crate) fn compute_initial_heap_mb_for_host(
    ram_mb: u32,
    host_ram_mb: Option<u32>,
    java_major: u32,
    multicore_boost: bool,
) -> u32 {
    let capped_ram = ram_mb.max(thk_core::models::MIN_MANAGED_JVM_RAM_MB);
    let base = compute_initial_heap_mb(capped_ram, java_major, multicore_boost);
    let scaled = match host_ram_mb {
        Some(h) if h <= 8192 => base.min(1024),
        Some(h) if h <= 12288 => base.min(1536),
        _ => base,
    };
    scaled.min(capped_ram)
}

#[cfg(test)]
pub(crate) fn multicore_boot_booster_jvm_flags(
    java_major: u32,
    cores: usize,
    user_jvm_args: &str,
) -> Vec<String> {
    multicore_boot_booster_jvm_flags_for_vendor(java_major, cores, user_jvm_args, None, None, 8192)
}

pub(crate) fn multicore_boot_booster_jvm_flags_for_vendor(
    java_major: u32,
    cores: usize,
    user_jvm_args: &str,
    java_vendor: Option<&str>,
    host_ram_mb: Option<u32>,
    allocated_ram_mb: u32,
) -> Vec<String> {
    if cfg!(target_os = "android") || java_major == 0 || cores < 2 {
        return Vec::new();
    }

    let plan = compute_multicore_boot_plan_for_host(cores, host_ram_mb, allocated_ram_mb);
    let user_tokens = split_jvm_args_quoted(user_jvm_args);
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
    let has_custom_gc = user_tokens.iter().any(|t| {
        (t.starts_with("-XX:+Use") && t.ends_with("GC") && t != "-XX:+UseG1GC")
            || t == "-XX:-UseG1GC"
    });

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

    if java_major >= 17 && !is_openj9_vendor(java_vendor) {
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
            if !has_flag("ParallelGCThreads") && !has_flag("ConcGCThreads") {
                flags.push(format!("-XX:ParallelGCThreads={}", plan.parallel_gc));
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
    build_full_jvm_and_game_args_for_vendor(
        profile,
        account,
        access_token,
        vanilla,
        main_class,
        include_client_jar,
        loader_jvm_args,
        loader_game_args,
        legacy_mc_args_override,
        authlib_jvm_args,
        quick_play_server,
        java_major,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_full_jvm_and_game_args_for_vendor(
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
    java_vendor: Option<&str>,
    host_ram_mb: Option<u32>,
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

    let ram_mb = profile.ram_mb.max(thk_core::models::MIN_MANAGED_JVM_RAM_MB);
    let xms_mb = compute_initial_heap_mb_for_host(
        ram_mb,
        host_ram_mb,
        java_major,
        profile.multicore_boot_booster,
    )
    .min(ram_mb);
    let mut args = vec![format!("-Xmx{ram_mb}M"), format!("-Xms{xms_mb}M")];
    let user_tokens = split_jvm_args_quoted(&profile.jvm_args);
    if java_major > 0 {
        if !user_tokens
            .iter()
            .any(|t| t.starts_with("-Dfile.encoding="))
        {
            args.push("-Dfile.encoding=UTF-8".to_string());
        }
        if java_major >= 18 {
            if !user_tokens
                .iter()
                .any(|t| t.starts_with("-Dstdout.encoding="))
            {
                args.push("-Dstdout.encoding=UTF-8".to_string());
            }
            if !user_tokens
                .iter()
                .any(|t| t.starts_with("-Dstderr.encoding="))
            {
                args.push("-Dstderr.encoding=UTF-8".to_string());
            }
        }
    }
    args.extend(default_client_jvm_flags_for_vendor(
        java_major,
        ram_mb,
        &profile.jvm_args,
        java_vendor,
    ));
    if profile.multicore_boot_booster {
        args.extend(multicore_boot_booster_jvm_flags_for_vendor(
            java_major,
            detected_cpu_cores(),
            &profile.jvm_args,
            java_vendor,
            host_ram_mb,
            ram_mb,
        ));
    }

    for token in user_tokens {
        if !token.starts_with("-Xmx") && !token.starts_with("-Xms") {
            args.push(token);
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
        assert_eq!(compute_initial_heap_mb(512, 25, true), 512);

        let no_compressed_cls =
            default_client_jvm_flags(25, 4096, "-XX:-UseCompressedClassPointers");
        assert!(!no_compressed_cls
            .iter()
            .any(|f| f.contains("UseCompactObjectHeaders")));

        let custom_par_gc = multicore_boot_booster_jvm_flags(25, 8, "-XX:ParallelGCThreads=2");
        assert!(!custom_par_gc.iter().any(|f| f.contains("ConcGCThreads")));

        // Constrained-RAM laptops with high core counts must throttle JIT/GC threads and Xms
        let plan_8g = compute_multicore_boot_plan_for_host(16, Some(8192), 5120);
        assert_eq!(plan_8g.cores, 16);
        assert!(plan_8g.worker_threads <= 3);
        assert!(plan_8g.jit_threads <= 3);
        assert!(plan_8g.parallel_gc <= 4);
        assert_eq!(plan_8g.conc_gc, 1);
        assert_eq!(
            compute_initial_heap_mb_for_host(5120, Some(8192), 25, true),
            1024
        );

        let plan_12g = compute_multicore_boot_plan_for_host(16, Some(12288), 7168);
        assert!(plan_12g.worker_threads <= 7);
        assert!(plan_12g.jit_threads <= 5);
        assert!(plan_12g.parallel_gc <= 8);
        assert_eq!(
            compute_initial_heap_mb_for_host(7168, Some(12288), 25, true),
            1536
        );

        let plan_16g = compute_multicore_boot_plan_for_host(16, Some(16384), 7168);
        assert_eq!(plan_16g.parallel_gc, 16);
        assert_eq!(
            compute_initial_heap_mb_for_host(7168, Some(16384), 25, true),
            2048
        );
    }

    #[tokio::test]
    async fn quoted_jvm_args_argfile_relativization_and_lossy_logs_work() {
        let parsed = split_jvm_args_quoted(
            r#"-Dfoo="C:\Program Files\TriHienKunMod" -XX:+UseG1GC '-Dbar=a b #c' "-Dquote=say \"hi\"""#,
        );
        assert_eq!(
            parsed,
            vec![
                r"-Dfoo=C:\Program Files\TriHienKunMod",
                "-XX:+UseG1GC",
                "-Dbar=a b #c",
                r#"-Dquote=say "hi""#,
            ]
        );

        let g1_explicit =
            default_client_jvm_flags(25, 8192, "-XX:+UseG1GC -XX:MinHeapFreeRatio=20");
        assert!(!g1_explicit.iter().any(|f| f == "-XX:+UseG1GC"));
        assert!(g1_explicit.iter().any(|f| f == "-XX:G1HeapRegionSize=16M"));
        assert!(!g1_explicit.iter().any(|f| f.contains("HeapFreeRatio")));

        let no_exp = default_client_jvm_flags(21, 8192, "-XX:-UnlockExperimentalVMOptions");
        assert!(!no_exp
            .iter()
            .any(|f| f.contains("UnlockExperimentalVMOptions")));
        assert!(!no_exp.iter().any(|f| f.contains("G1NewSizePercent")));
        assert!(!no_exp.iter().any(|f| f.contains("G1ReservePercent")));

        assert!(
            default_client_jvm_flags_for_vendor(21, 8192, "", Some("Eclipse OpenJ9")).is_empty()
        );

        let token_escaped = format_java_argfile_token(r#"C:\Path With Spaces\a#b"c"#);
        assert_eq!(token_escaped, r#""C:\\Path With Spaces\\a#b\"c""#);

        let vi_root = if cfg!(windows) {
            PathBuf::from(r"C:\Users\Phạm Trí Hiền\AppData\Roaming\.TriHienKunLaucher")
        } else {
            PathBuf::from("/home/Phạm Trí Hiền/.TriHienKunLaucher")
        };
        let inst_dir = vi_root.join("instances").join("prominence");
        let lib_dir = vi_root.join("launcher").join("libraries");
        let cp_sep = if cfg!(windows) { ";" } else { ":" };
        let huge_cp: String = (0..320)
            .map(|i| {
                lib_dir
                    .join(format!(
                        "net/example/modlib-{i}/1.0.{i}/modlib-{i}-1.0.{i}.jar"
                    ))
                    .display()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join(cp_sep);
        let raw_args = vec![
            "-Xmx4096M".to_string(),
            "-Xms2048M".to_string(),
            "-XX:+UseG1GC".to_string(),
            "-cp".to_string(),
            huge_cp,
            "net.fabricmc.loader.impl.launch.knot.KnotClient".to_string(),
            "--gameDir".to_string(),
            inst_dir.display().to_string(),
            "--username".to_string(),
            "TriHienKun".to_string(),
        ];
        let (cmd_args, mut guard) =
            prepare_command_args_with_argfile(&raw_args, 25, &inst_dir).unwrap();
        assert!(cmd_args.iter().any(|a| a.starts_with('@')));
        assert!(cmd_args.iter().filter(|a| a.starts_with('@')).any(|arg| {
            std::fs::read_to_string(&arg[1..])
                .is_ok_and(|c| c.contains("\"--gameDir\"") && c.contains("\".\""))
        }));
        let total_cmd_chars: usize = cmd_args.iter().map(|s| s.len() + 3).sum();
        assert!(total_cmd_chars < 1024);
        guard.cleanup_now().await;

        let raw_bytes: &[u8] = b"[main/INFO]: Xin ch\xE0o Windows ANSI\r\nSecond line\n";
        let mut reader = tokio::io::BufReader::new(raw_bytes);
        let mut buf = Vec::new();
        let l1 = crate::loaders::read_lossy_line(&mut reader, &mut buf)
            .await
            .unwrap();
        let l2 = crate::loaders::read_lossy_line(&mut reader, &mut buf)
            .await
            .unwrap();
        assert!(l1.starts_with("[main/INFO]: Xin ch"));
        assert_eq!(l2, "Second line");
        assert!(crate::loaders::read_lossy_line(&mut reader, &mut buf)
            .await
            .is_none());
    }
}

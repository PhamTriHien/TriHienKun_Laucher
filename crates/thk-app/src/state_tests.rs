use crate::state::{
    inspect_disk_pack_archive, is_safe_managed_dir_to_delete, AppAsyncEvent, DeleteTarget,
    LauncherAppState, ModpackInstallTarget, NewServerSourceMode, OptimizationQueryKey,
    OptimizationSuggestionDraft,
};
use crate::updater::VerifiedUpdate;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use thk_core::models::{
    ContentKind, DownloadProgress, GameProfile, Language, LoaderType, ManagedServer,
    ProviderSource, ServerEngine,
};
use thk_core::{AppPaths, Database};
use thk_mods::{
    GitModpackBinding, GitModpackSyncSummary, GitModpackTargetSide, OptimizationTarget,
    ProjectVersion, ResolvedOptimizationSuggestion, VersionFile,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn with_test_state(run: impl FnOnce(&mut LauncherAppState, PathBuf)) {
    let root = std::env::temp_dir().join(format!("thk-state-test-{}", Uuid::new_v4()));
    let paths = AppPaths::from_root(root.clone()).unwrap();
    let db = Arc::new(Database::open_in_memory().unwrap());
    let mut settings = db.load_settings().unwrap();
    settings.language = Language::En;
    settings.auto_check_updates = false;
    settings.music_enabled = false;
    settings.discord_rpc_enabled = false;
    db.save_settings(&settings).unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut app = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths,
        db,
        None,
    )
    .unwrap();
    run(&mut app, root.clone());
    crate::fx3d::set_low_ram_mode(false);
    app.audio.shutdown();
    drop(app);
    drop(rt);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn inspect_disk_pack_detects_mrpack_and_curseforge_manifests() {
    let dir = std::env::temp_dir().join(format!("thk-pack-inspect-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();

    let mrpack_path = dir.join("fabulously-optimized.mrpack");
    {
        let f = std::fs::File::create(&mrpack_path).unwrap();
        let mut zw = ZipWriter::new(f);
        zw.start_file("modrinth.index.json", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(
            br#"{
                "formatVersion": 1,
                "game": "minecraft",
                "versionId": "6.2.0",
                "name": "Fabulously Optimized",
                "dependencies": {
                    "minecraft": "1.21.4",
                    "fabric-loader": "0.16.10"
                },
                "files": [{"path": "mods/sodium.jar"}, {"path": "mods/lithium.jar"}]
            }"#,
        )
        .unwrap();
        zw.finish().unwrap();
    }

    let mr_state = inspect_disk_pack_archive(&mrpack_path, 4096).unwrap();
    assert!(mr_state.is_mrpack);
    assert_eq!(mr_state.profile_name, "Fabulously Optimized");
    assert_eq!(mr_state.detected_mc_version, "1.21.4");
    assert_eq!(mr_state.detected_loader, LoaderType::Fabric);
    assert_eq!(mr_state.detected_file_count, 2);

    let cf_path = dir.join("atm10.zip");
    {
        let f = std::fs::File::create(&cf_path).unwrap();
        let mut zw = ZipWriter::new(f);
        zw.start_file("manifest.json", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(
            br#"{
                "name": "All the Mods 10",
                "minecraft": {
                    "version": "1.21.1",
                    "recommendedRam": 8192,
                    "modLoaders": [{"id": "neoforge-21.1.90", "primary": true}]
                },
                "files": [{"projectID": 1, "fileID": 2}]
            }"#,
        )
        .unwrap();
        zw.finish().unwrap();
    }

    let cf_state = inspect_disk_pack_archive(&cf_path, 4096).unwrap();
    assert!(!cf_state.is_mrpack);
    assert_eq!(cf_state.profile_name, "All the Mods 10");
    assert_eq!(cf_state.detected_mc_version, "1.21.1");
    assert_eq!(cf_state.detected_loader, LoaderType::NeoForge);
    assert_eq!(cf_state.ram_mb, 8192);
    assert_eq!(cf_state.detected_file_count, 1);

    let plain_zip = dir.join("random.zip");
    {
        let f = std::fs::File::create(&plain_zip).unwrap();
        let mut zw = ZipWriter::new(f);
        zw.start_file("readme.txt", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"not a modpack").unwrap();
        zw.finish().unwrap();
    }
    assert!(inspect_disk_pack_archive(&plain_zip, 4096).is_err());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn safe_managed_dir_guard_blocks_roots_and_allows_child_instance() {
    let root = std::env::temp_dir().join(format!("thk-safe-del-{}", Uuid::new_v4()));
    let paths = AppPaths::from_root(root.clone()).unwrap();
    let child_inst = paths.instances_dir.join("survival-1214");
    std::fs::create_dir_all(&child_inst).unwrap();

    assert!(!is_safe_managed_dir_to_delete(&paths, &paths.root));
    assert!(!is_safe_managed_dir_to_delete(&paths, &paths.instances_dir));
    assert!(!is_safe_managed_dir_to_delete(&paths, &paths.servers_dir));
    assert!(!is_safe_managed_dir_to_delete(&paths, &paths.cache_dir));
    if let Some(parent) = paths.root.parent() {
        assert!(!is_safe_managed_dir_to_delete(&paths, parent));
    }
    assert!(is_safe_managed_dir_to_delete(&paths, &child_inst));

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn keyed_tasks_preserve_concurrent_progress_and_support_cancellation() {
    with_test_state(|app, _root| {
        let cancel_java = CancellationToken::new();
        let prog_java = DownloadProgress {
            phase: "JRE".into(),
            message: "Adoptium 21".into(),
            completed_files: 0,
            total_files: 1,
            downloaded_bytes: 512,
            total_bytes: 1024,
            bytes_per_sec: 1000,
            percent: 50.0,
        };
        let prog_srv = DownloadProgress {
            phase: "Server".into(),
            message: "Paper 1.21.4".into(),
            completed_files: 0,
            total_files: 1,
            downloaded_bytes: 256,
            total_bytes: 1024,
            bytes_per_sec: 500,
            percent: 25.0,
        };

        app.update_keyed_task(
            "java:Adoptium:21".into(),
            Some(prog_java),
            Some(cancel_java.clone()),
            None,
        );
        app.update_keyed_task("server-install:srv1".into(), Some(prog_srv), None, None);
        assert_eq!(app.active_tasks.len(), 2);
        assert!(app.active_progress.is_some());

        assert!(app.can_cancel_primary_task());
        app.cancel_primary_active_task();
        assert!(cancel_java.is_cancelled());

        app.update_keyed_task("java:Adoptium:21".into(), None, None, None);
        assert_eq!(app.active_tasks.len(), 1);
        assert_eq!(
            app.active_progress.as_ref().map(|p| p.phase.as_str()),
            Some("Server")
        );

        app.update_keyed_task("server-install:srv1".into(), None, None, None);
        assert!(app.active_tasks.is_empty());
        assert!(app.active_progress.is_none());
    });
}

#[test]
fn server_eula_gate_and_delete_modals_require_explicit_confirmation() {
    with_test_state(|app, root| {
        let srv_dir = app.paths.servers_dir.join("test-paper");
        std::fs::create_dir_all(&srv_dir).unwrap();
        let srv = ManagedServer {
            id: "srv-1".into(),
            name: "Paper SMP".into(),
            engine: ServerEngine::Paper,
            game_version: "1.21.4".into(),
            server_dir: srv_dir.clone(),
            is_custom_dir: false,
            port: 25565,
            ram_min_mb: 1024,
            ram_max_mb: 2048,
            java_path: None,
            jvm_flags: String::new(),
            jar_file: "paper.jar".into(),
            created_at: 0,
        };
        app.db.upsert_server(&srv).unwrap();
        app.servers.servers = app.db.list_servers().unwrap();
        app.servers.selected_server_id = Some(srv.id.clone());

        app.start_selected_server();
        assert_eq!(
            app.pending_eula_server_id,
            Some(("srv-1".to_string(), false))
        );
        assert!(!srv_dir.join("eula.txt").exists());

        let custom_dir = root.join("external-pack");
        std::fs::create_dir_all(&custom_dir).unwrap();
        let custom_prof = GameProfile {
            id: "prof-custom".into(),
            name: "External Pack".into(),
            game_version: "1.21.4".into(),
            loader: LoaderType::Fabric,
            loader_version: None,
            instance_path: custom_dir,
            is_custom_path: true,
            ram_mb: 4096,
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
        app.db.upsert_profile(&custom_prof).unwrap();
        app.home.profiles = app.db.list_profiles().unwrap();
        app.home.selected_profile_id = Some(custom_prof.id.clone());

        app.delete_selected_profile();
        let modal = app.pending_delete_modal.as_ref().unwrap();
        assert!(!modal.delete_files_on_disk);
        assert!(matches!(modal.target, DeleteTarget::Profile { .. }));

        let missing_update = app.paths.cache_dir.join("updates/missing.exe");
        app.updater.downloaded_file = Some(VerifiedUpdate::for_test(missing_update, "deadbeef"));
        let _ = app.ui_tx.send(AppAsyncEvent::CacheCleared(Ok(2048)));
        app.drain_async_events();
        assert!(app.updater.downloaded_file.is_none());
    });
}

#[test]
fn low_ram_mode_trim_and_modpack_server_draft_work() {
    with_test_state(|app, root| {
        let srv_dir = app.paths.servers_dir.join("srv-ftp");
        std::fs::create_dir_all(&srv_dir).unwrap();
        let srv = ManagedServer {
            id: "srv-ftp".into(),
            name: "Modded FTP SMP".into(),
            engine: ServerEngine::Fabric,
            game_version: "1.21.4".into(),
            server_dir: srv_dir,
            is_custom_dir: false,
            port: 25565,
            ram_min_mb: 2048,
            ram_max_mb: 4096,
            java_path: None,
            jvm_flags: String::new(),
            jar_file: "fabric-server-launch.jar".into(),
            created_at: 0,
        };
        app.db.upsert_server(&srv).unwrap();
        app.servers.servers = app.db.list_servers().unwrap();
        app.servers.selected_server_id = Some(srv.id.clone());

        let saved_ftp = thk_server::FtpDeployConfig {
            host: "ftp.hosting.example".into(),
            port: 2121,
            username: "mcpanel".into(),
            remote_dir: "/server".into(),
            use_ftps: true,
            include_world: true,
        };
        app.db
            .set_kv(
                "server_ftp_cfg:srv-ftp",
                Some(&serde_json::to_string(&saved_ftp).unwrap()),
            )
            .unwrap();
        app.sync_selected_server_ftp_config();
        assert_eq!(app.servers.ftp_config.host, "ftp.hosting.example");
        assert_eq!(app.servers.ftp_config.port, 2121);
        assert_eq!(app.servers.ftp_config.username, "mcpanel");
        assert_eq!(app.servers.ftp_config.remote_dir, "/server");
        assert!(app.servers.ftp_config.use_ftps);
        assert!(app.servers.ftp_config.include_world);

        let pack_path = root.join("cobblemon.mrpack");
        let _ = app.ui_tx.send(AppAsyncEvent::NewServerModpackInspected(Ok((
            pack_path.clone(),
            thk_mods::ServerModpackInspection {
                name: "Cobblemon Official".into(),
                game_version: "1.21.1".into(),
                engine: ServerEngine::Fabric,
                loader_version: Some("0.16.9".into()),
                format: thk_mods::ServerModpackFormat::ModrinthMrpack,
                file_count: 142,
                recommended_ram_mb: Some(6144),
            },
        ))));
        app.drain_async_events();
        assert_eq!(
            app.servers.new_draft.modpack_archive_path.as_deref(),
            Some(pack_path.as_path())
        );
        assert_eq!(app.servers.new_draft.engine, ServerEngine::Fabric);
        assert_eq!(app.servers.new_draft.game_version, "1.21.1");
        assert_eq!(app.servers.new_draft.ram_max_mb, 6144);

        let dummy_tex = app.egui_ctx.load_texture(
            "test-thumb",
            egui::ColorImage::filled([4, 4], egui::Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        app.modpacks.textures.insert("thumb-1".into(), dummy_tex);
        app.modpacks.texture_order.push_back("thumb-1".into());
        app.servers.server_logs.insert(
            "srv-ftp".into(),
            (0..1200).map(|i| format!("line-{i}")).collect(),
        );

        app.settings.low_ram_mode = true;
        app.persist_settings();
        assert!(crate::fx3d::is_low_ram_mode());
        assert!(app.pending_memory_trim);

        app.trim_launcher_memory(None);
        assert!(app.modpacks.textures.is_empty());
        assert_eq!(app.servers.server_logs["srv-ftp"].len(), 800);

        app.settings.low_ram_mode = false;
        app.persist_settings();
        assert!(!crate::fx3d::is_low_ram_mode());
    });
}

#[test]
fn font_scale_persistence_and_canonical_version_option_formatting_work() {
    with_test_state(|app, _root| {
        assert!((app.settings.font_scale - 1.0).abs() < f32::EPSILON);

        app.settings.font_scale = 0.925;
        app.persist_settings();
        app.egui_ctx
            .run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        assert!((app.egui_ctx.zoom_factor() - 0.925).abs() < 1e-4);
        let saved = app.db.load_settings().unwrap();
        assert!((saved.font_scale - 0.925).abs() < 1e-4);

        app.settings.font_scale = 3.50;
        app.persist_settings();
        app.egui_ctx
            .run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        assert!((app.settings.font_scale - thk_core::models::MAX_FONT_SCALE).abs() < f32::EPSILON);
        assert!((app.egui_ctx.zoom_factor() - thk_core::models::MAX_FONT_SCALE).abs() < 1e-4);

        let cisco_ver = thk_mods::ProjectVersion {
            id: "6543210".into(),
            project_id: "957753".into(),
            provider: thk_core::models::ProviderSource::CurseForge,
            name: "Cisco's Fantasy Medieval RPG [Ultimate] -V8E.zip".into(),
            version_number: thk_mods::extract_canonical_version_number(
                "Cisco's Fantasy Medieval RPG [Ultimate] -V8E.zip",
                "Cisco's Fantasy Medieval RPG [Ultimate] -V8E.zip",
                &["1.19.2".to_string()],
            ),
            game_versions: vec!["1.19.2".into()],
            loaders: vec!["forge".into()],
            release_channel: "release".into(),
            published_at: None,
            files: vec![thk_mods::VersionFile {
                filename: "Cisco's Fantasy Medieval RPG [Ultimate] -V8E.zip".into(),
                url: "https://edge.forgecdn.net/files/6543/210/pack.zip".into(),
                sha1: None,
                sha512: None,
                size: 1024,
                primary: true,
            }],
            dependencies: Vec::new(),
            server_pack_file_id: Some(6543999),
        };
        assert_eq!(
            crate::views::format_project_version_option(&cisco_ver, false),
            "V8E [Release] • forge • MC 1.19.2"
        );
        assert_eq!(
            crate::views::format_project_version_option(&cisco_ver, true),
            "V8E [Release] • forge • MC 1.19.2 • Server Pack"
        );
    });
}

fn make_opt_suggestion(
    id: &str,
    title: &str,
    recommended_by_default: bool,
    version_number: Option<&str>,
) -> ResolvedOptimizationSuggestion {
    let compatible_version = version_number.map(|ver| ProjectVersion {
        id: format!("ver-{id}-{ver}"),
        project_id: id.to_string(),
        provider: ProviderSource::Modrinth,
        name: format!("{title} {ver}"),
        version_number: ver.to_string(),
        release_channel: "release".to_string(),
        published_at: None,
        game_versions: vec!["1.21.4".to_string()],
        loaders: vec!["fabric".to_string()],
        files: vec![VersionFile {
            url: format!("https://example.invalid/{id}-{ver}.jar"),
            filename: format!("{id}-{ver}.jar"),
            size: 1024,
            sha1: None,
            sha512: None,
            primary: true,
        }],
        dependencies: Vec::new(),
        server_pack_file_id: None,
    });
    ResolvedOptimizationSuggestion {
        project_id: id.to_string(),
        slug: id.to_string(),
        title: title.to_string(),
        content_kind: ContentKind::Mod,
        summary_vi: format!("Tối ưu {title}"),
        summary_en: format!("Optimize with {title}"),
        recommended_by_default,
        project_summary: None,
        compatible_version,
        error: None,
    }
}

#[test]
fn optimization_suggestion_draft_tracks_selection_compatibility_and_cache() {
    let mut draft = OptimizationSuggestionDraft::default();
    let key_1214 = OptimizationQueryKey {
        target: OptimizationTarget::Client(LoaderType::Fabric),
        game_version: "1.21.4".into(),
    };
    let key_1201 = OptimizationQueryKey {
        target: OptimizationTarget::Client(LoaderType::Fabric),
        game_version: "1.20.1".into(),
    };
    let key_forge = OptimizationQueryKey {
        target: OptimizationTarget::Client(LoaderType::Forge),
        game_version: "1.20.1".into(),
    };

    let items_1214 = vec![
        make_opt_suggestion("sodium", "Sodium", true, Some("mc1.21.4-0.6.13-fabric")),
        make_opt_suggestion("c2me", "C2ME", false, Some("0.3.0+1.21.4")),
        make_opt_suggestion("ferrite", "FerriteCore", true, Some("7.1.0-fabric")),
    ];
    draft.apply_resolved(&key_1214, Ok(items_1214));
    let selected: Vec<String> = draft
        .selected_suggestions()
        .into_iter()
        .map(|s| s.project_id)
        .collect();
    assert_eq!(selected, vec!["sodium".to_string(), "ferrite".to_string()]);

    draft.set_checked("sodium", false);
    draft.set_checked("c2me", true);
    assert!(draft.user_unselected_ids.contains("sodium"));
    assert!(draft.selected_ids.contains("c2me"));

    // Switching MC version on the same loader keeps explicit deselections and drops unavailable items.
    let items_1201 = vec![
        make_opt_suggestion("sodium", "Sodium", true, Some("mc1.20.1-0.5.8")),
        make_opt_suggestion("c2me", "C2ME", false, None),
        make_opt_suggestion("ferrite", "FerriteCore", true, None),
    ];
    draft.apply_resolved(&key_1201, Ok(items_1201));
    assert!(!draft.selected_ids.contains("sodium"));
    assert!(!draft.selected_ids.contains("c2me"));
    assert!(!draft.selected_ids.contains("ferrite"));

    // Cache hit restores 1.21.4 without spawning and still honors `user_unselected_ids` for Sodium.
    assert!(draft
        .prepare_resolution(Some(key_1214.clone()), false)
        .is_none());
    let selected_after_cache: Vec<String> = draft
        .selected_suggestions()
        .into_iter()
        .map(|s| s.project_id)
        .collect();
    assert_eq!(selected_after_cache, vec!["ferrite".to_string()]);

    draft.select_all_compatible();
    assert_eq!(draft.selected_suggestions().len(), 3);
    draft.select_recommended();
    assert_eq!(
        draft
            .selected_suggestions()
            .into_iter()
            .map(|s| s.project_id)
            .collect::<Vec<_>>(),
        vec!["sodium".to_string(), "ferrite".to_string()]
    );
    draft.select_none();
    assert!(draft.selected_suggestions().is_empty());

    // Error state preserves cache but clears displayed list.
    draft.apply_resolved(&key_1201, Err("network timeout".into()));
    assert_eq!(draft.error.as_deref(), Some("network timeout"));
    assert!(draft.suggestions.is_empty());
    assert!(draft.cache.contains_key(&key_1214));

    // Target switch clears previous loader selections/unselections cleanly.
    draft.apply_resolved(
        &key_forge,
        Ok(vec![make_opt_suggestion(
            "sodium",
            "Embeddium",
            true,
            Some("0.3.31"),
        )]),
    );
    assert!(draft.user_unselected_ids.is_empty());
    assert!(draft.selected_ids.contains("sodium"));

    // Partial item errors must render in `suggestions` without poisoning `cache` so retry works.
    let key_partial = OptimizationQueryKey {
        target: OptimizationTarget::Client(LoaderType::NeoForge),
        game_version: "1.21.1".into(),
    };
    let mut partial_err = make_opt_suggestion("radium", "Radium", true, None);
    partial_err.error = Some("HTTP 503".into());
    draft.apply_resolved(
        &key_partial,
        Ok(vec![
            make_opt_suggestion("embeddium", "Embeddium", true, Some("1.0.0")),
            partial_err,
        ]),
    );
    assert!(draft.error.is_none());
    assert_eq!(draft.suggestions.len(), 2);
    assert!(!draft.cache.contains_key(&key_partial));
    assert!(draft.prepare_resolution(Some(key_forge), false).is_none());
    assert!(draft
        .prepare_resolution(Some(key_partial.clone()), false)
        .is_some());

    draft.reset_active_for_reuse();
    assert!(draft.active_key.is_none());
    assert!(draft.suggestions.is_empty());
    assert!(draft.selected_ids.is_empty());
    assert!(draft.user_unselected_ids.is_empty());
    assert!(draft.error.is_none());
    assert!(!draft.loading);
    assert!(draft.cache.contains_key(&key_1214));
}

#[test]
fn optimization_query_keys_handle_client_server_modes_and_arclight_loaders() {
    with_test_state(|app, _| {
        app.home.new_draft.loader = LoaderType::Vanilla;
        app.home.new_draft.game_version = "1.21.4".into();
        assert!(app.current_profile_optimization_key().is_none());

        app.home.new_draft.loader = LoaderType::Fabric;
        app.home.new_draft.game_version = " 1.21.4 ".into();
        assert_eq!(
            app.current_profile_optimization_key(),
            Some(OptimizationQueryKey {
                target: OptimizationTarget::Client(LoaderType::Fabric),
                game_version: "1.21.4".into(),
            })
        );

        app.home.new_draft.game_version = "   ".into();
        assert!(app.current_profile_optimization_key().is_none());

        app.servers.new_draft.source_mode = NewServerSourceMode::ModpackArchive;
        app.servers.new_draft.engine = ServerEngine::Paper;
        app.servers.new_draft.game_version = "1.21.4".into();
        assert!(app.current_server_optimization_key().is_none());

        app.servers.new_draft.source_mode = NewServerSourceMode::StandardEngine;
        app.servers.new_draft.engine = ServerEngine::Vanilla;
        assert!(app.current_server_optimization_key().is_none());

        app.servers.new_draft.engine = ServerEngine::Paper;
        assert_eq!(
            app.current_server_optimization_key(),
            Some(OptimizationQueryKey {
                target: OptimizationTarget::Server {
                    engine: ServerEngine::Paper,
                    mod_loader: None,
                },
                game_version: "1.21.4".into(),
            })
        );

        app.servers.new_draft.engine = ServerEngine::Arclight;
        app.servers.new_draft.game_version = "1.21.4".into();
        assert_eq!(
            app.current_server_optimization_key(),
            Some(OptimizationQueryKey {
                target: OptimizationTarget::Server {
                    engine: ServerEngine::Arclight,
                    mod_loader: Some(LoaderType::Fabric),
                },
                game_version: "1.21.4".into(),
            })
        );

        app.servers.new_draft.game_version = "1.21.1".into();
        assert_eq!(
            app.current_server_optimization_key(),
            Some(OptimizationQueryKey {
                target: OptimizationTarget::Server {
                    engine: ServerEngine::Arclight,
                    mod_loader: Some(LoaderType::NeoForge),
                },
                game_version: "1.21.1".into(),
            })
        );

        app.servers.new_draft.game_version = "1.20.1".into();
        assert_eq!(
            app.current_server_optimization_key(),
            Some(OptimizationQueryKey {
                target: OptimizationTarget::Server {
                    engine: ServerEngine::Arclight,
                    mod_loader: Some(LoaderType::Forge),
                },
                game_version: "1.20.1".into(),
            })
        );

        app.servers.new_draft.game_version.clear();
        assert!(app.current_server_optimization_key().is_none());
    });
}

#[test]
fn drain_async_events_discards_stale_optimization_seq_and_updates_auto_perf_mods() {
    with_test_state(|app, _| {
        let prof_key = OptimizationQueryKey {
            target: OptimizationTarget::Client(LoaderType::Fabric),
            game_version: "1.21.4".into(),
        };
        app.home.new_draft.name = "Opt Client".into();
        app.home.new_draft.loader = LoaderType::Fabric;
        app.home.new_draft.game_version = "1.21.4".into();
        app.home.new_draft.auto_perf_mods = true;
        app.home.new_draft.optimizations.active_key = Some(prof_key.clone());
        app.home.new_draft.optimizations.loading = true;
        app.home.new_draft.optimizations.request_seq = 2;

        // Stale sequence must be discarded cleanly.
        app.ui_tx
            .send(AppAsyncEvent::OptimizationSuggestionsLoaded {
                is_server: false,
                key: prof_key.clone(),
                seq: 1,
                result: Ok(vec![make_opt_suggestion(
                    "stale",
                    "Stale",
                    true,
                    Some("0.0.1"),
                )]),
            })
            .unwrap();
        app.drain_async_events();
        assert!(app.home.new_draft.optimizations.loading);
        assert!(app.home.new_draft.optimizations.suggestions.is_empty());

        // Matching sequence resolves suggestions and auto-selects recommended items.
        app.ui_tx
            .send(AppAsyncEvent::OptimizationSuggestionsLoaded {
                is_server: false,
                key: prof_key.clone(),
                seq: 2,
                result: Ok(vec![make_opt_suggestion(
                    "lithium",
                    "Lithium",
                    true,
                    Some("mc1.21.4-0.14.8-fabric"),
                )]),
            })
            .unwrap();
        app.drain_async_events();
        assert!(!app.home.new_draft.optimizations.loading);
        assert_eq!(
            app.home
                .new_draft
                .optimizations
                .selected_suggestions()
                .len(),
            1
        );

        // User unchecks all suggestions before profile creation -> `auto_perf_mods` must be false.
        app.home.new_draft.optimizations.select_none();
        app.create_profile_from_draft();
        let created = app
            .home
            .profiles
            .iter()
            .find(|p| p.name == "Opt Client")
            .expect("created profile must exist");
        assert!(!created.auto_perf_mods);
        assert!(app.home.new_draft.optimizations.active_key.is_none());
        assert!(app
            .home
            .new_draft
            .optimizations
            .cache
            .contains_key(&prof_key));

        // When suggestions are resolved AND 1+ items remain selected, `auto_perf_mods` must STILL
        // be false so launch-time `ensure_fabric_performance_mods` never overrides user choices.
        app.home.new_draft.name = "Opt Client Selected".into();
        app.home.new_draft.loader = LoaderType::Fabric;
        app.home.new_draft.game_version = "1.21.4".into();
        app.home.new_draft.auto_perf_mods = true;
        assert!(app
            .home
            .new_draft
            .optimizations
            .prepare_resolution(Some(prof_key.clone()), false)
            .is_none());
        assert_eq!(
            app.home
                .new_draft
                .optimizations
                .selected_suggestions()
                .len(),
            1
        );
        app.create_profile_from_draft();
        let created_with_sel = app
            .home
            .profiles
            .iter()
            .find(|p| p.name == "Opt Client Selected")
            .expect("created profile with selected opts must exist");
        assert!(!created_with_sel.auto_perf_mods);

        // When suggestions have NOT been resolved (`!has_resolved_opts`), preserve `new_draft.auto_perf_mods`.
        app.home.new_draft.name = "Offline Fabric Default".into();
        app.home.new_draft.loader = LoaderType::Fabric;
        app.home.new_draft.game_version = "1.21.4".into();
        app.home.new_draft.auto_perf_mods = true;
        app.home.new_draft.optimizations.reset_active_for_reuse();
        app.create_profile_from_draft();
        let created_unresolved = app
            .home
            .profiles
            .iter()
            .find(|p| p.name == "Offline Fabric Default")
            .expect("created unresolved profile must exist");
        assert!(created_unresolved.auto_perf_mods);

        app.home.new_draft.name = "Offline Fabric Disabled".into();
        app.home.new_draft.auto_perf_mods = false;
        app.create_profile_from_draft();
        let created_disabled = app
            .home
            .profiles
            .iter()
            .find(|p| p.name == "Offline Fabric Disabled")
            .expect("created disabled profile must exist");
        assert!(!created_disabled.auto_perf_mods);

        // Verify server optimization channel discards stale seq and applies active seq.
        let srv_key = OptimizationQueryKey {
            target: OptimizationTarget::Server {
                engine: ServerEngine::Paper,
                mod_loader: None,
            },
            game_version: "1.21.4".into(),
        };
        app.servers.new_draft.optimizations.active_key = Some(srv_key.clone());
        app.servers.new_draft.optimizations.loading = true;
        app.servers.new_draft.optimizations.request_seq = 5;
        app.ui_tx
            .send(AppAsyncEvent::OptimizationSuggestionsLoaded {
                is_server: true,
                key: srv_key.clone(),
                seq: 4,
                result: Ok(vec![make_opt_suggestion("old", "Old", true, Some("1.0"))]),
            })
            .unwrap();
        app.ui_tx
            .send(AppAsyncEvent::OptimizationSuggestionsLoaded {
                is_server: true,
                key: srv_key,
                seq: 5,
                result: Ok(vec![make_opt_suggestion(
                    "spark",
                    "spark",
                    true,
                    Some("1.10.119"),
                )]),
            })
            .unwrap();
        app.drain_async_events();
        assert!(!app.servers.new_draft.optimizations.loading);
        assert_eq!(app.servers.new_draft.optimizations.suggestions.len(), 1);
        assert_eq!(
            app.servers.new_draft.optimizations.suggestions[0].project_id,
            "spark"
        );
    });
}

#[test]
fn arclight_server_creation_chains_optimizations_after_jar_and_skips_on_jar_failure() {
    use crate::state::ToastKind;

    with_test_state(|app, _root| {
        let arclight_key = OptimizationQueryKey {
            target: OptimizationTarget::Server {
                engine: ServerEngine::Arclight,
                mod_loader: Some(LoaderType::NeoForge),
            },
            game_version: "1.21.1".into(),
        };
        app.servers.new_draft.source_mode = NewServerSourceMode::StandardEngine;
        app.servers.new_draft.name = "Arclight Immediate".into();
        app.servers.new_draft.engine = ServerEngine::Arclight;
        app.servers.new_draft.game_version = "1.21.1".into();
        app.servers.new_draft.install_immediately = true;
        app.servers.new_draft.optimizations.apply_resolved(
            &arclight_key,
            Ok(vec![make_opt_suggestion(
                "ferrite",
                "FerriteCore",
                true,
                Some("7.0.0"),
            )]),
        );
        app.create_server_from_draft();
        app.drain_async_events();

        let srv_arc_now = app
            .servers
            .servers
            .iter()
            .find(|s| s.name == "Arclight Immediate")
            .cloned()
            .expect("Arclight Immediate server");
        assert!(app.busy_message.is_some());
        assert!(
            !app.active_tasks
                .contains_key(&format!("server-opt-install:{}", srv_arc_now.id)),
            "Arclight optimization install must wait until install_server_engine writes .thk-arclight-loader"
        );
        app.busy_message = None;

        // With `install_immediately = false`, Arclight optimizations still start right away.
        app.servers.new_draft.name = "Arclight Deferred".into();
        app.servers.new_draft.install_immediately = false;
        app.servers.new_draft.optimizations.apply_resolved(
            &arclight_key,
            Ok(vec![make_opt_suggestion(
                "ferrite",
                "FerriteCore",
                true,
                Some("7.0.0"),
            )]),
        );
        app.create_server_from_draft();
        app.drain_async_events();

        let srv_arc_later = app
            .servers
            .servers
            .iter()
            .find(|s| s.name == "Arclight Deferred")
            .cloned()
            .expect("Arclight Deferred server");
        assert!(app
            .active_tasks
            .contains_key(&format!("server-opt-install:{}", srv_arc_later.id)));

        // Non-Arclight engines keep immediate parallel optimization behavior.
        let paper_key = OptimizationQueryKey {
            target: OptimizationTarget::Server {
                engine: ServerEngine::Paper,
                mod_loader: None,
            },
            game_version: "1.21.4".into(),
        };
        app.servers.new_draft.name = "Paper Immediate".into();
        app.servers.new_draft.engine = ServerEngine::Paper;
        app.servers.new_draft.game_version = "1.21.4".into();
        app.servers.new_draft.install_immediately = true;
        app.servers.new_draft.optimizations.apply_resolved(
            &paper_key,
            Ok(vec![make_opt_suggestion(
                "spark",
                "spark",
                true,
                Some("1.10.119"),
            )]),
        );
        app.create_server_from_draft();
        app.drain_async_events();

        let srv_paper = app
            .servers
            .servers
            .iter()
            .find(|s| s.name == "Paper Immediate")
            .cloned()
            .expect("Paper Immediate server");
        assert!(app.busy_message.is_some());
        assert!(app
            .active_tasks
            .contains_key(&format!("server-opt-install:{}", srv_paper.id)));
    });

    // When Java/JAR preparation fails for Arclight, optimizations must NOT run or pretend loader succeeded.
    let root = std::env::temp_dir().join(format!("thk-arclight-fail-test-{}", Uuid::new_v4()));
    let paths = AppPaths::from_root(root.clone()).unwrap();
    let db = Arc::new(Database::open_in_memory().unwrap());
    let mut settings = db.load_settings().unwrap();
    settings.language = Language::En;
    settings.auto_check_updates = false;
    settings.music_enabled = false;
    settings.discord_rpc_enabled = false;
    db.save_settings(&settings).unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut app = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths.clone(),
        db,
        None,
    )
    .unwrap();

    let srv_dir = paths.servers_dir.join("arclight-fail");
    std::fs::create_dir_all(&srv_dir).unwrap();
    let srv = ManagedServer {
        id: "srv-arc-fail".into(),
        name: "Arclight Fail".into(),
        engine: ServerEngine::Arclight,
        game_version: "1.21.1".into(),
        server_dir: srv_dir.clone(),
        is_custom_dir: false,
        port: 25565,
        ram_min_mb: 1024,
        ram_max_mb: 2048,
        java_path: Some(root.join("missing-java-binary")),
        jvm_flags: String::new(),
        jar_file: String::new(),
        created_at: 0,
    };
    app.db.upsert_server(&srv).unwrap();
    app.toasts.clear();

    app.spawn_server_jar_and_optional_optimizations(
        srv.clone(),
        vec![make_opt_suggestion(
            "ferrite",
            "FerriteCore",
            true,
            Some("7.0.0"),
        )],
    );
    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            app.drain_async_events();
            if app.busy_message.is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    });
    app.drain_async_events();

    assert!(app.busy_message.is_none());
    assert!(!srv_dir.join(".thk-arclight-loader").exists());
    assert!(!app
        .active_tasks
        .contains_key(&format!("server-opt-install:{}", srv.id)));
    assert!(app.toasts.iter().any(|t| t.kind == ToastKind::Error));
    assert!(!app.toasts.iter().any(|t| t.kind == ToastKind::Success));

    crate::fx3d::set_low_ram_mode(false);
    app.audio.shutdown();
    drop(app);
    drop(rt);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn startup_reconciles_legacy_slim_skin_variant_once_and_preserves_manual_override() {
    use image::{Rgba, RgbaImage};
    use thk_core::models::{Account, AccountType, SkinVariant};

    let root = std::env::temp_dir().join(format!("thk-skin-reconcile-{}", Uuid::new_v4()));
    let paths = AppPaths::from_root(root.clone()).unwrap();
    let db = Arc::new(Database::open_in_memory().unwrap());
    let mut settings = db.load_settings().unwrap();
    settings.language = Language::En;
    settings.auto_check_updates = false;
    settings.music_enabled = false;
    settings.discord_rpc_enabled = false;
    db.save_settings(&settings).unwrap();

    let mut padded_slim = RgbaImage::from_pixel(128, 128, Rgba([0, 0, 0, 0]));
    for y in 32..40 {
        for x in 88..94 {
            padded_slim.put_pixel(x, y, Rgba([255, 235, 240, 255]));
        }
        for x in 94..100 {
            padded_slim.put_pixel(x, y, Rgba([127, 123, 164, 255]));
        }
        for x in 100..104 {
            padded_slim.put_pixel(x, y, Rgba([247, 207, 183, 255]));
        }
    }
    for y in 40..64 {
        for x in 80..108 {
            padded_slim.put_pixel(x, y, Rgba([255, 248, 249, 255]));
        }
        for x in 108..112 {
            padded_slim.put_pixel(x, y, Rgba([247, 207, 183, 255]));
        }
    }
    let skin_path = paths.skins_dir.join("legacy-padded-slim.png");
    padded_slim.save(&skin_path).unwrap();

    let account = Account {
        id: "offline-legacy-slim".into(),
        username: "LegacySlim".into(),
        uuid: "00000000-0000-0000-0000-000000000001".into(),
        account_type: AccountType::Offline,
        skin_variant: SkinVariant::Wide,
        skin_url: None,
        cape_url: None,
        custom_skin_path: Some(skin_path),
        custom_cape_path: None,
        custom_elytra_path: None,
        custom_model_path: None,
        custom_model_engine: None,
        token_expires_at: None,
        oauth_client_id: None,
        created_at: 0,
    };
    db.upsert_account(&account).unwrap();
    db.set_kv("selected_account_id", Some(&account.id)).unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let mut app1 = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths.clone(),
        Arc::clone(&db),
        None,
    )
    .unwrap();
    assert_eq!(
        app1.selected_account().map(|a| a.skin_variant),
        Some(SkinVariant::Slim),
        "startup should reconcile legacy padded Slim skin saved as Wide"
    );
    assert_eq!(
        db.get_kv("skin_variant_reconcile_v1").unwrap().as_deref(),
        Some("1")
    );
    assert_eq!(
        db.list_accounts().unwrap()[0].skin_variant,
        SkinVariant::Slim
    );

    app1.update_selected_account_variant(SkinVariant::Wide);
    assert_eq!(
        db.list_accounts().unwrap()[0].skin_variant,
        SkinVariant::Wide
    );
    app1.audio.shutdown();
    drop(app1);

    let app2 = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths,
        Arc::clone(&db),
        None,
    )
    .unwrap();
    assert_eq!(
        app2.selected_account().map(|a| a.skin_variant),
        Some(SkinVariant::Wide),
        "subsequent startups must preserve explicit manual variant override"
    );
    app2.audio.shutdown();
    drop(app2);
    drop(rt);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn server_permanent_room_code_persists_rotates_and_remembers_join_code() {
    let root = std::env::temp_dir().join(format!("thk-room-persist-{}", Uuid::new_v4()));
    let paths = AppPaths::from_root(root.clone()).unwrap();
    let db = Arc::new(Database::open_in_memory().unwrap());
    let mut settings = db.load_settings().unwrap();
    settings.language = Language::En;
    settings.auto_check_updates = false;
    settings.music_enabled = false;
    settings.discord_rpc_enabled = false;
    db.save_settings(&settings).unwrap();

    let srv_id = "srv-persist-test".to_string();
    let srv_dir = paths.servers_dir.join(&srv_id);
    std::fs::create_dir_all(&srv_dir).unwrap();
    db.upsert_server(&ManagedServer {
        id: srv_id.clone(),
        name: "Survival Node".into(),
        engine: ServerEngine::Paper,
        game_version: "1.21.4".into(),
        server_dir: srv_dir,
        jar_file: "server.jar".into(),
        port: 25565,
        ram_min_mb: 1024,
        ram_max_mb: 2048,
        java_path: None,
        jvm_flags: String::new(),
        is_custom_dir: false,
        created_at: 1,
    })
    .unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let mut app1 = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths.clone(),
        Arc::clone(&db),
        None,
    )
    .unwrap();
    let (code_1, auto_1) = app1
        .selected_server_permanent_room_code()
        .expect("permanent room code on startup");
    assert!(code_1.starts_with("thk1_"));
    assert!(auto_1);
    app1.set_server_auto_open_room(&srv_id, false);
    app1.lan_modal.virtual_join_code_input = format!("  {code_1}  ");
    app1.toggle_lan_virtual_client();
    app1.lan_coordinator.stop_virtual_client();
    assert_eq!(
        db.get_kv("lan_last_join_room_code").unwrap().as_deref(),
        Some(code_1.as_str())
    );
    app1.lan_coordinator.shutdown_all();
    app1.audio.shutdown();
    drop(app1);

    let mut app2 = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths.clone(),
        Arc::clone(&db),
        None,
    )
    .unwrap();
    let (code_2, auto_2) = app2
        .selected_server_permanent_room_code()
        .expect("persisted permanent room code");
    assert_eq!(code_2, code_1);
    assert!(!auto_2);
    assert_eq!(app2.lan_modal.virtual_join_code_input, code_1);

    let srv_id = app2.servers.selected_server_id.clone().unwrap();
    app2.regenerate_server_room_code(&srv_id);
    let (code_rotated, auto_after) = app2
        .selected_server_permanent_room_code()
        .expect("rotated permanent room code");
    assert!(code_rotated.starts_with("thk1_"));
    assert_ne!(code_rotated, code_1);
    assert!(!auto_after);

    app2.clear_lan_join_room_code();
    assert!(app2.lan_modal.virtual_join_code_input.is_empty());
    assert_eq!(db.get_kv("lan_last_join_room_code").unwrap(), None);
    app2.lan_coordinator.shutdown_all();
    app2.audio.shutdown();
    drop(app2);

    let app3 = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths,
        Arc::clone(&db),
        None,
    )
    .unwrap();
    let (code_3, auto_3) = app3
        .selected_server_permanent_room_code()
        .expect("rotated permanent code across restart");
    assert_eq!(code_3, code_rotated);
    assert!(!auto_3);
    assert!(app3.lan_modal.virtual_join_code_input.is_empty());
    app3.lan_coordinator.shutdown_all();
    app3.audio.shutdown();
    drop(app3);
    drop(rt);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn git_pack_modal_default_and_metadata_only_sync_reload() {
    with_test_state(|app, root| {
        app.open_git_pack_modal(ModpackInstallTarget::ClientProfile);
        {
            let modal = app.git_pack_modal.as_ref().expect("git pack modal");
            assert_eq!(modal.profile_name, "Prominence II");
            assert!(!modal.profile_name.contains("26.3"));
        }
        app.git_pack_modal = None;

        let prof_dir = root.join("git-pack-prof");
        std::fs::create_dir_all(&prof_dir).unwrap();
        let mut profile = GameProfile {
            id: "git-prof-1".into(),
            name: "Prominence II".into(),
            game_version: "26.3".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.19.5".into()),
            instance_path: prof_dir,
            is_custom_path: false,
            ram_mb: 8192,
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
            created_at: 1,
        };
        app.db.upsert_profile(&profile).unwrap();
        app.home.profiles = app.db.list_profiles().unwrap();
        app.home.selected_profile_id = Some(profile.id.clone());

        profile.game_version = "26.4".into();
        profile.loader_version = Some("0.20.1".into());
        app.db.upsert_profile(&profile).unwrap();

        let prof_binding = GitModpackBinding {
            repo: "PhamTriHien/TriHienKun_Modpack".into(),
            branch: "trihienkun-modpack".into(),
            manifest_url: "https://example.invalid/modpack-manifest.json".into(),
            side: GitModpackTargetSide::Client,
            pack_id: "trihienkun-prominence-ii-26-4".into(),
            pack_name: "Prominence II".into(),
            installed_wave: "V64".into(),
            installed_version: "26.4-v64".into(),
            installed_mc_version: Some("26.4".into()),
            installed_loader: Some("fabric".into()),
            installed_loader_version: Some("0.20.1".into()),
            installed_archives: BTreeMap::new(),
            installed_archive_files: BTreeMap::new(),
            managed_files: BTreeMap::new(),
            last_synced_at: 200,
            auto_sync_before_launch: true,
        };
        let _ = app.ui_tx.send(AppAsyncEvent::GitPackSyncFinished {
            target_key: "profile:git-prof-1".into(),
            is_server: false,
            target_id: "git-prof-1".into(),
            result: Ok(Box::new(GitModpackSyncSummary {
                previous_wave: "V63".into(),
                new_wave: "V64".into(),
                game_version: "26.4".into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.20.1".into()),
                downloaded_files: 0,
                removed_files: 0,
                updated_archives: 0,
                skipped_files: 0,
                skipped_archives: 0,
                binding: prof_binding,
                installed_content: Vec::new(),
                removed_content: Vec::new(),
            })),
            cancelled: false,
            prelaunch_server: None,
            prelaunch_warning: None,
        });

        let srv_dir = root.join("git-pack-srv");
        std::fs::create_dir_all(&srv_dir).unwrap();
        let mut server = ManagedServer {
            id: "git-srv-1".into(),
            name: "Prominence II Server".into(),
            engine: ServerEngine::Fabric,
            game_version: "26.3".into(),
            server_dir: srv_dir,
            is_custom_dir: false,
            port: 25565,
            ram_min_mb: 2048,
            ram_max_mb: 6144,
            java_path: None,
            jvm_flags: String::new(),
            jar_file: "fabric-server-26.3.jar".into(),
            created_at: 1,
        };
        app.db.upsert_server(&server).unwrap();
        app.servers.servers = app.db.list_servers().unwrap();
        app.servers.selected_server_id = Some(server.id.clone());

        server.game_version = "26.4".into();
        server.jar_file = "fabric-server-26.4.jar".into();
        app.db.upsert_server(&server).unwrap();

        let srv_binding = GitModpackBinding {
            repo: "PhamTriHien/TriHienKun_Modpack".into(),
            branch: "trihienkun-modpack".into(),
            manifest_url: "https://example.invalid/modpack-manifest.json".into(),
            side: GitModpackTargetSide::Server,
            pack_id: "trihienkun-prominence-ii-26-4".into(),
            pack_name: "Prominence II Server".into(),
            installed_wave: "V64".into(),
            installed_version: "26.4-v64".into(),
            installed_mc_version: Some("26.4".into()),
            installed_loader: Some("fabric".into()),
            installed_loader_version: Some("0.20.1".into()),
            installed_archives: BTreeMap::new(),
            installed_archive_files: BTreeMap::new(),
            managed_files: BTreeMap::new(),
            last_synced_at: 200,
            auto_sync_before_launch: false,
        };
        let _ = app.ui_tx.send(AppAsyncEvent::GitPackSyncFinished {
            target_key: "server:git-srv-1".into(),
            is_server: true,
            target_id: "git-srv-1".into(),
            result: Ok(Box::new(GitModpackSyncSummary {
                previous_wave: "V63".into(),
                new_wave: "V64".into(),
                game_version: "26.4".into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.20.1".into()),
                downloaded_files: 0,
                removed_files: 0,
                updated_archives: 0,
                skipped_files: 0,
                skipped_archives: 0,
                binding: srv_binding,
                installed_content: Vec::new(),
                removed_content: Vec::new(),
            })),
            cancelled: false,
            prelaunch_server: None,
            prelaunch_warning: None,
        });

        app.drain_async_events();

        let reloaded_prof = app
            .home
            .profiles
            .iter()
            .find(|p| p.id == "git-prof-1")
            .expect("reloaded profile");
        assert_eq!(reloaded_prof.game_version, "26.4");
        assert_eq!(reloaded_prof.loader_version.as_deref(), Some("0.20.1"));

        let reloaded_srv = app
            .servers
            .servers
            .iter()
            .find(|s| s.id == "git-srv-1")
            .expect("reloaded server");
        assert_eq!(reloaded_srv.game_version, "26.4");
        assert_eq!(reloaded_srv.jar_file, "fabric-server-26.4.jar");
    });
}

#[test]
fn invalid_room_code_preserves_saved_code_and_clears_error_on_clear() {
    with_test_state(|app, _root| {
        let valid_secret = thk_network::generate_virtual_room_secret_key();
        let valid_code = thk_network::derive_permanent_room_code(&valid_secret)
            .expect("valid permanent room code");
        app.db
            .set_kv("lan_last_join_room_code", Some(&valid_code))
            .expect("seed valid saved room code");

        app.lan_modal.virtual_join_code_input = "not-a-valid-room-code".into();
        app.toggle_lan_virtual_client();

        assert!(matches!(
            app.lan_modal.virtual_client_status,
            thk_network::VirtualPortClientStatus::Error(_)
        ));
        assert_eq!(
            app.db
                .get_kv("lan_last_join_room_code")
                .expect("read saved room code")
                .as_deref(),
            Some(valid_code.as_str()),
            "invalid room code must not overwrite previously saved valid code"
        );

        app.clear_lan_join_room_code();
        assert!(app.lan_modal.virtual_join_code_input.is_empty());
        assert_eq!(
            app.lan_modal.virtual_client_status,
            thk_network::VirtualPortClientStatus::Idle
        );
        assert_eq!(
            app.db
                .get_kv("lan_last_join_room_code")
                .expect("read cleared room code"),
            None
        );
    });
}

#[test]
fn pasted_room_code_normalizes_clears_error_and_ignores_empty_clipboard() {
    with_test_state(|app, _root| {
        app.lan_modal.virtual_join_code_input = "thk1_keep_me".into();
        app.lan_modal.virtual_client_status =
            thk_network::VirtualPortClientStatus::Error("Previous error".into());

        app.apply_pasted_lan_join_room_code("   \r\n  ");
        assert_eq!(app.lan_modal.virtual_join_code_input, "thk1_keep_me");
        assert!(matches!(
            app.lan_modal.virtual_client_status,
            thk_network::VirtualPortClientStatus::Error(_)
        ));
        assert_eq!(
            app.toasts.back().map(|t| t.kind),
            Some(crate::state::ToastKind::Info),
            "empty clipboard must surface an info toast without clearing input"
        );

        let secret = thk_network::generate_virtual_room_secret_key();
        let expected = thk_network::derive_permanent_room_code(&secret).expect("valid room code");
        let noisy = format!("  `THK1_{}\r\n  {}`  ", &expected[5..12], &expected[12..]);
        app.apply_pasted_lan_join_room_code(&noisy);

        assert_eq!(app.lan_modal.virtual_join_code_input, expected);
        assert_eq!(
            app.lan_modal.virtual_client_status,
            thk_network::VirtualPortClientStatus::Idle
        );
        assert_eq!(
            app.toasts.back().map(|t| t.kind),
            Some(crate::state::ToastKind::Success),
            "valid pasted code must surface a success toast"
        );
    });
}

#[test]
fn auto_update_waits_for_active_online_room_and_unicode_paste_normalizes() {
    with_test_state(|app, _root| {
        app.settings.setup_completed = true;
        assert!(app.is_idle_for_auto_update());
        assert!(!app.has_active_online_room());
        assert!(app.active_online_room_badge_text().is_none());

        app.show_settings_modal = true;
        assert!(!app.is_idle_for_auto_update());
        app.show_settings_modal = false;
        assert!(app.is_idle_for_auto_update());

        app.lan_modal.virtual_client_status =
            thk_network::VirtualPortClientStatus::Connecting { preferred_port: 0 };
        assert!(app.has_active_online_room());
        assert!(!app.is_idle_for_auto_update());
        assert!(app.active_online_room_badge_text().is_some());

        app.lan_modal.virtual_client_status = thk_network::VirtualPortClientStatus::Idle;
        app.lan_modal.scanner_active = true;
        assert!(!app.is_idle_for_auto_update());
        app.lan_modal.scanner_active = false;
        assert!(app.is_idle_for_auto_update());

        let secret = thk_network::generate_virtual_room_secret_key();
        let expected = thk_network::derive_permanent_room_code(&secret).expect("valid room code");
        let with_zwsp = format!(
            "\u{FEFF}{}\u{200B}{}\u{00A0}",
            &expected[..8],
            &expected[8..]
        );
        app.apply_pasted_lan_join_room_code(&with_zwsp);
        assert_eq!(app.lan_modal.virtual_join_code_input, expected);
    });
}

#[test]
fn custom_3d_model_import_replace_and_clear_roundtrips_cleanly() {
    let root = std::env::temp_dir().join(format!("thk-model-state-{}", Uuid::new_v4()));
    let paths = AppPaths::from_root(root.clone()).unwrap();
    let db = Arc::new(Database::open_in_memory().unwrap());
    let mut settings = db.load_settings().unwrap();
    settings.language = Language::Vi;
    settings.auto_check_updates = false;
    settings.music_enabled = false;
    settings.discord_rpc_enabled = false;
    db.save_settings(&settings).unwrap();

    let acct =
        thk_auth::create_offline_account("ModelHero", thk_core::models::SkinVariant::Wide).unwrap();
    db.upsert_account(&acct).unwrap();
    db.set_kv("selected_account_id", Some(&acct.id)).unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut app = LauncherAppState::initialize(
        rt.handle().clone(),
        egui::Context::default(),
        paths.clone(),
        db.clone(),
        None,
    )
    .unwrap();

    // 1. Import valid .bbmodel -> detects Figura and persists in account_models/
    let bb_src = root.join("Knight.bbmodel");
    let bb_json = serde_json::json!({
        "name": "KnightModel",
        "resolution": { "width": 64, "height": 64 },
        "elements": [
            { "uuid": "c1", "from": [-4, 0, -2], "to": [4, 24, 2], "uv_offset": [0, 0] }
        ]
    });
    std::fs::write(&bb_src, bb_json.to_string()).unwrap();

    app.apply_account_custom_model_from_path(bb_src);
    for _ in 0..80 {
        app.drain_async_events();
        if app
            .selected_account()
            .and_then(|a| a.custom_model_path.as_ref())
            .is_some()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let after_bb = app.selected_account().cloned().unwrap();
    assert_eq!(
        after_bb.custom_model_engine,
        Some(thk_core::models::CustomModelEngine::Figura)
    );
    let saved_bb = after_bb.custom_model_path.clone().expect("saved bbmodel");
    assert!(saved_bb.is_file());
    assert!(saved_bb.starts_with(&paths.models_dir));

    // 2. Replace with valid .cpmmodel -> removes previous file, switches engine to CPM
    let cpm_src = root.join("Dragon.cpmmodel");
    std::fs::write(
        &cpm_src,
        [0x53u8, 0x00, 0x06, b'D', b'r', b'a', b'g', b'o', b'n', 0x01],
    )
    .unwrap();
    app.apply_account_custom_model_from_path(cpm_src);
    for _ in 0..80 {
        app.drain_async_events();
        if app.selected_account().and_then(|a| a.custom_model_engine)
            == Some(thk_core::models::CustomModelEngine::Cpm)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let after_cpm = app.selected_account().cloned().unwrap();
    assert_eq!(
        after_cpm.custom_model_engine,
        Some(thk_core::models::CustomModelEngine::Cpm)
    );
    let saved_cpm = after_cpm.custom_model_path.clone().expect("saved cpmmodel");
    assert!(saved_cpm.is_file());
    assert!(!saved_bb.exists(), "old model file should be cleaned up");

    // 3. Reject invalid .cpmmodel without clobbering existing model
    let bad_cpm = root.join("Corrupt.cpmmodel");
    std::fs::write(&bad_cpm, [0x00u8, 0x01, 0x02, 0x03]).unwrap();
    let prev_toast_count = app.toasts.len();
    app.apply_account_custom_model_from_path(bad_cpm);
    for _ in 0..40 {
        app.drain_async_events();
        if app.toasts.len() > prev_toast_count {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(
        app.selected_account().and_then(|a| a.custom_model_engine),
        Some(thk_core::models::CustomModelEngine::Cpm)
    );

    // 4. Clear custom model removes file & resets DB columns
    app.clear_selected_account_custom_model();
    let cleared = db.get_account(&acct.id).unwrap().unwrap();
    assert!(cleared.custom_model_path.is_none());
    assert!(cleared.custom_model_engine.is_none());
    assert!(!saved_cpm.exists());

    app.audio.shutdown();
    drop(app);
    drop(rt);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn android_apk_install_event_updates_updater_state_and_cleans_apk_on_success() {
    with_test_state(|app, root| {
        app.settings.setup_completed = true;
        let apk_path = root.join("cache/updates/update.apk");
        std::fs::create_dir_all(apk_path.parent().unwrap()).unwrap();
        std::fs::write(&apk_path, b"fake-apk-fixture").unwrap();
        app.updater.downloaded_file = Some(crate::updater::VerifiedUpdate::for_test(
            apk_path.clone(),
            "a".repeat(64),
        ));

        app.apply_android_apk_install_event(&thk_core::AndroidApkInstallEvent {
            status: "installing".into(),
            detail: String::new(),
        });
        assert!(app.updater.applying);
        assert!(!app.updater.last_error);

        app.apply_android_apk_install_event(&thk_core::AndroidApkInstallEvent {
            status: "confirming".into(),
            detail: String::new(),
        });
        assert!(app.updater.applying);

        app.apply_android_apk_install_event(&thk_core::AndroidApkInstallEvent {
            status: "conflict".into(),
            detail: String::new(),
        });
        assert!(!app.updater.applying);
        assert!(app.updater.last_error);
        assert!(apk_path.is_file());

        app.updater.applying = true;
        app.apply_android_apk_install_event(&thk_core::AndroidApkInstallEvent {
            status: "success".into(),
            detail: String::new(),
        });
        assert!(!app.updater.applying);
        assert!(!app.updater.last_error);
        assert!(app.updater.downloaded_file.is_none());
        assert!(!apk_path.exists());
    });
}

#[test]
fn mandatory_launcher_and_modpack_updates_block_launch_and_server_start() {
    use crate::updater::UpdateReleaseInfo;
    use std::collections::BTreeMap;
    use thk_core::models::{
        Account, AccountType, GameProfile, LoaderType, ManagedServer, ServerEngine, SkinVariant,
    };
    use thk_mods::{GitModpackBinding, GitModpackTargetSide, GitModpackUpdateCheck};

    with_test_state(|app, root| {
        app.settings.setup_completed = true;
        let prof_dir = root.join("mandatory-prof");
        std::fs::create_dir_all(&prof_dir).unwrap();
        let prof = GameProfile {
            id: "mand-prof-1".into(),
            name: "Prominence II".into(),
            game_version: "26.4.1".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.20.1".into()),
            instance_path: prof_dir,
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            window_width: None,
            window_height: None,
            total_play_seconds: 0,
            session_count: 0,
            crash_count: 0,
            last_played_at: None,
            created_at: 1,
        };
        app.db.upsert_profile(&prof).unwrap();
        app.home.profiles = app.db.list_profiles().unwrap();
        app.home.selected_profile_id = Some(prof.id.clone());

        let acct = Account {
            id: "mand-acct-1".into(),
            username: "TriHienKun".into(),
            uuid: "08020636-edea-3f99-a95e-55c88555494d".into(),
            account_type: AccountType::Offline,
            skin_variant: SkinVariant::Wide,
            skin_url: None,
            cape_url: None,
            custom_skin_path: None,
            custom_cape_path: None,
            custom_elytra_path: None,
            custom_model_path: None,
            custom_model_engine: None,
            token_expires_at: None,
            oauth_client_id: None,
            created_at: 1,
        };
        app.db.upsert_account(&acct).unwrap();
        app.accounts.accounts = app.db.list_accounts().unwrap();
        app.accounts.selected_account_id = Some(acct.id.clone());

        let srv_dir = root.join("mandatory-srv");
        std::fs::create_dir_all(&srv_dir).unwrap();
        std::fs::write(srv_dir.join("eula.txt"), "eula=true\n").unwrap();
        let srv = ManagedServer {
            id: "mand-srv-1".into(),
            name: "Prominence II Server".into(),
            engine: ServerEngine::Fabric,
            game_version: "26.4.1".into(),
            server_dir: srv_dir,
            is_custom_dir: false,
            port: 25565,
            ram_min_mb: 1024,
            ram_max_mb: 4096,
            java_path: None,
            jvm_flags: String::new(),
            jar_file: "fabric-server.jar".into(),
            created_at: 1,
        };
        app.db.upsert_server(&srv).unwrap();
        app.servers.servers = app.db.list_servers().unwrap();
        app.servers.selected_server_id = Some(srv.id.clone());

        // 1. Launcher update pending -> panel active and blocks profile launch + server start
        app.updater.available = Some(UpdateReleaseInfo {
            version: "1.9.9".into(),
            tag_name: "v1.9.9".into(),
            html_url: "https://github.com/PhamTriHien/TriHienKun_Laucher".into(),
            release_notes: String::new(),
            asset_name: "trihienkun-laucher-windows-x64.exe".into(),
            asset_url: "https://example.invalid/app.exe".into(),
            asset_size: 10_000_000,
            sha256: Some("b".repeat(64)),
            sha256sums_url: None,
        });
        assert!(app.has_mandatory_launcher_update());
        assert!(app.has_mandatory_update_panel());
        assert!(app.has_open_modal());
        assert!(app.is_idle_for_auto_update());
        assert!(!app.launch_selected_profile(None));
        assert!(!app.launch_profile_now(prof.clone(), acct.clone(), None));
        app.start_selected_server();
        assert!(app.pending_eula_server_id.is_none());
        assert!(app
            .toasts
            .back()
            .is_some_and(|t| t.text.contains("bắt buộc") || t.text.contains("mandatory")));

        // 2. Clear launcher update, set modpack updates -> panel surfaces both profile & server and blocks direct launch
        app.updater.available = None;
        let binding = GitModpackBinding {
            repo: "PhamTriHien/TriHienKun_Modpack".into(),
            branch: "trihienkun-modpack".into(),
            manifest_url: "https://example.invalid/modpack-manifest.json".into(),
            side: GitModpackTargetSide::Client,
            pack_id: "prominence-ii".into(),
            pack_name: "Prominence II".into(),
            installed_wave: "26.4.1-v66".into(),
            installed_version: "26.4.1-v66".into(),
            installed_mc_version: Some("26.4.1".into()),
            installed_loader: Some("fabric".into()),
            installed_loader_version: Some("0.20.1".into()),
            installed_archives: BTreeMap::new(),
            installed_archive_files: BTreeMap::new(),
            managed_files: BTreeMap::new(),
            last_synced_at: 100,
            auto_sync_before_launch: false,
        };
        app.git_pack_bindings
            .insert("profile:mand-prof-1".into(), binding);
        app.git_pack_updates.insert(
            "profile:mand-prof-1".into(),
            GitModpackUpdateCheck {
                current_wave: "26.4.1-v66".into(),
                remote_wave: "26.4.1-v67".into(),
                current_version: "26.4.1-v66".into(),
                remote_version: "26.4.1-v67".into(),
                added_files: 0,
                updated_files: 11,
                removed_files: 0,
                updated_archives: 2,
                has_updates: true,
                checked_at: 200,
            },
        );
        app.git_pack_updates.insert(
            "server:mand-srv-1".into(),
            GitModpackUpdateCheck {
                current_wave: "26.4.1-v66".into(),
                remote_wave: "26.4.1-v67".into(),
                current_version: "26.4.1-v66".into(),
                remote_version: "26.4.1-v67".into(),
                added_files: 0,
                updated_files: 8,
                removed_files: 0,
                updated_archives: 1,
                has_updates: true,
                checked_at: 200,
            },
        );

        let pending = app.pending_mandatory_modpack_updates();
        assert_eq!(pending.len(), 2);
        assert!(app.has_mandatory_update_panel());
        assert!(!app.launch_profile_now(prof, acct, None));
        app.start_selected_server();
        assert!(app
            .toasts
            .back()
            .is_some_and(|t| t.text.contains("Modpack")));
    });
}

#[test]
fn profile_server_skin_toggle_persists_and_cached_command_invalidates_on_skin_change() {
    use thk_core::models::{Account, AccountType, SkinVariant};

    with_test_state(|app, root| {
        let prof_dir = root.join("srv-skin-prof");
        std::fs::create_dir_all(&prof_dir).unwrap();
        let prof = GameProfile {
            id: "srv-skin-p1".into(),
            name: "Prominence II Server Skin".into(),
            game_version: "26.4.1".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.20.1".into()),
            instance_path: prof_dir,
            is_custom_path: false,
            ram_mb: 5120,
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
            created_at: 10,
        };
        app.db.upsert_profile(&prof).unwrap();
        app.home.profiles = app.db.list_profiles().unwrap();
        app.home.selected_profile_id = Some(prof.id.clone());

        app.sync_profile_edit_draft();
        assert!(!app.home.edit_draft.use_server_skin);
        assert!(app.home.edit_draft.multicore_boot_booster);

        app.home.edit_draft.use_server_skin = true;
        app.home.edit_draft.multicore_boot_booster = false;
        app.save_profile_edits();
        let saved = app.db.get_profile("srv-skin-p1").unwrap().unwrap();
        assert!(saved.use_server_skin);
        assert!(!saved.multicore_boot_booster);
        assert!(app.selected_profile().unwrap().use_server_skin);
        assert!(!app.selected_profile().unwrap().multicore_boot_booster);

        app.home.edit_draft.use_server_skin = false;
        app.home.edit_draft.multicore_boot_booster = true;
        app.save_profile_edits();
        let saved_back = app.db.get_profile("srv-skin-p1").unwrap().unwrap();
        assert!(!saved_back.use_server_skin);
        assert!(saved_back.multicore_boot_booster);

        let skin_file = root.join("custom.png");
        std::fs::write(&skin_file, b"png").unwrap();
        let acct = Account {
            id: "offline-skin-a1".into(),
            username: "TriHienKun".into(),
            uuid: "08020636-edea-3f99-a95e-55c88555494d".into(),
            account_type: AccountType::Offline,
            skin_variant: SkinVariant::Slim,
            skin_url: None,
            cape_url: None,
            custom_skin_path: Some(skin_file),
            custom_cape_path: None,
            custom_elytra_path: None,
            custom_model_path: None,
            custom_model_engine: None,
            token_expires_at: None,
            oauth_client_id: None,
            created_at: 10,
        };
        app.db.upsert_account(&acct).unwrap();
        app.accounts.accounts = app.db.list_accounts().unwrap();
        app.accounts.selected_account_id = Some(acct.id.clone());

        app.accounts.server_skin_command = Some((
            acct.id.clone(),
            "/skin url https://textures.minecraft.net/texture/abc slim".into(),
        ));
        app.update_selected_account_variant(SkinVariant::Wide);
        assert!(app.accounts.server_skin_command.is_none());

        app.accounts.server_skin_command = Some((
            acct.id.clone(),
            "/skin url https://textures.minecraft.net/texture/abc classic".into(),
        ));
        app.reset_selected_account_textures();
        assert!(app.accounts.server_skin_command.is_none());
    });
}

#[test]
fn low_ram_host_defaults_and_game_launch_always_trim_launcher_memory() {
    let mut s_8g = thk_core::models::AppSettings::default();
    crate::state::apply_low_ram_host_defaults(&mut s_8g, Some(8192), false);
    assert!(s_8g.low_ram_mode);
    assert!(s_8g.hide_launcher_on_launch);
    assert!(s_8g.default_ram_mb <= 5120);

    let mut s_4g = thk_core::models::AppSettings::default();
    crate::state::apply_low_ram_host_defaults(&mut s_4g, Some(4096), false);
    assert!(s_4g.low_ram_mode);
    assert!(s_4g.hide_launcher_on_launch);
    assert_eq!(s_4g.default_ram_mb, 2048);

    let mut s_16g = thk_core::models::AppSettings::default();
    crate::state::apply_low_ram_host_defaults(&mut s_16g, Some(16384), false);
    assert!(!s_16g.low_ram_mode);
    assert!(!s_16g.hide_launcher_on_launch);
    assert_eq!(s_16g.default_ram_mb, 4096);

    let mut s_android = thk_core::models::AppSettings::default();
    crate::state::apply_low_ram_host_defaults(&mut s_android, Some(6144), true);
    assert!(s_android.low_ram_mode);
    assert!(!s_android.hide_launcher_on_launch);

    with_test_state(|app, _root| {
        app.settings.hide_launcher_on_launch = false;
        app.pending_memory_trim = false;
        app.ui_tx
            .send(AppAsyncEvent::Launcher(
                thk_launcher::LauncherEvent::Started {
                    key: thk_launcher::InstanceKey::new("p1", "a1"),
                    pid: 4242,
                },
            ))
            .unwrap();
        app.drain_async_events();
        assert!(
            app.pending_memory_trim,
            "launching Minecraft must trim launcher memory even when hide_launcher_on_launch is false"
        );
    });
}

#[test]
fn elevated_windows_update_command_quotes_paths_with_spaces_and_apostrophes() {
    let ps = std::path::Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
    let script =
        std::path::Path::new(r"C:\Users\Tri Hien's PC\AppData\Local\Temp\job 1\apply_update.ps1");
    let cfg =
        std::path::Path::new(r"C:\Users\Tri Hien's PC\AppData\Local\Temp\job 1\update_job.json");

    let cmd = crate::updater::format_windows_elevated_update_command(ps, script, cfg);
    assert!(
        cmd.contains(
            r#"'-File','"C:\Users\Tri Hien''s PC\AppData\Local\Temp\job 1\apply_update.ps1"'"#
        ),
        "elevated -File argument must wrap spaced path in double quotes: {cmd}"
    );
    assert!(
        cmd.contains(
            r#"'-ConfigPath','"C:\Users\Tri Hien''s PC\AppData\Local\Temp\job 1\update_job.json"'"#
        ),
        "elevated -ConfigPath argument must wrap spaced path in double quotes: {cmd}"
    );
}

#[test]
fn stale_update_download_is_discarded_when_available_release_is_cleared_and_close_modal_wins() {
    use crate::state::ActiveSection;
    use crate::views::should_render_3d_viewport;

    with_test_state(|app, root| {
        let ctx = egui::Context::default();
        app.settings.low_ram_mode = false;
        assert!(should_render_3d_viewport(app, &ctx, ActiveSection::Home));
        assert!(should_render_3d_viewport(
            app,
            &ctx,
            ActiveSection::Accounts
        ));
        assert!(!should_render_3d_viewport(
            app,
            &ctx,
            ActiveSection::Modpacks
        ));
        assert!(!should_render_3d_viewport(
            app,
            &ctx,
            ActiveSection::Servers
        ));

        app.settings.low_ram_mode = true;
        assert!(!should_render_3d_viewport(app, &ctx, ActiveSection::Home));
        assert!(should_render_3d_viewport(
            app,
            &ctx,
            ActiveSection::Accounts
        ));

        let stale_bin = root.join("stale-update.exe");
        std::fs::write(&stale_bin, b"stale-binary").unwrap();
        let mut stale_verified = VerifiedUpdate::for_test(stale_bin.clone(), "00".repeat(32));
        stale_verified.version = "1.0.99".into();
        app.updater.available = None;
        app.updater.downloading = true;
        app.ui_tx
            .send(AppAsyncEvent::UpdateDownloaded {
                version: "1.0.99".into(),
                result: Ok(stale_verified),
                cancelled: false,
            })
            .unwrap();
        app.drain_async_events();
        assert!(
            app.updater.downloaded_file.is_none(),
            "stale download must not attach when updater.available is None"
        );
        assert!(
            !stale_bin.exists(),
            "stale downloaded file must be cleaned up"
        );

        app.settings.setup_completed = false;
        app.show_close_confirm_modal = true;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::views::modals::render_all_modals(app, ui.ctx());
        })
        .textures_delta
        .clear();
        assert!(app.show_close_confirm_modal);
    });
}

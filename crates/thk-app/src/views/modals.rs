use crate::fx3d::{
    gaming_card_3d, paint_glowing_progress_bar, paint_icon_3d, rpg_slot_well, sliding_pill_tabs,
    tactile_button_3d, ButtonStyle3d, Icon3dKind, RpgModalExt, VectorIcon,
};
use crate::state::{
    DeleteTarget, LauncherAppState, NewServerSourceMode, OptimizationSuggestionDraft,
    VirtualPortUiMode,
};
use crate::theme::{
    accent_palette, readable_accent_ink, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_EMERALD,
    ACCENT_ORANGE, ACCENT_RED, ACCENT_VIOLET,
};
use crate::views::modpacks::{paint_pack_thumbnail, truncate_chars};
use crate::views::{
    badge, bounded_wrap_label, centered_window_rect, danger_button, danger_icon_button,
    font_scale_selector, format_bytes, format_project_version_option, java_runtime_mode_selector,
    primary_icon_button, render_virtual_client_active_ui, render_virtual_host_active_ui,
    secondary_button, secondary_icon_button, VirtualClientUiAction,
};
use egui::{vec2, Color32, Frame, Key, Margin, Order, RichText, ScrollArea};
use thk_core::models::{
    AccentPreset, CloseBehavior, ContentKind, Language, LoaderType, ProviderSource, ServerEngine,
    ThemeMode,
};
use thk_core::{I18n, RecoveryArtifactKind};
use thk_java::JavaDistroKind;
use thk_launcher::CrashFixAction;
use thk_mods::{
    target_supports_optimizations, OptimizationTarget, ProjectSummary, ServerModpackFormat,
};
use thk_network::{VirtualPortClientStatus, VirtualPortHostStatus};

fn track_debounced_slider(resp: &egui::Response, slider_dirty: &mut bool) -> bool {
    let mut commit_now = false;
    if resp.changed() {
        if resp.dragged() {
            *slider_dirty = true;
        } else {
            *slider_dirty = false;
            commit_now = true;
        }
    }
    if resp.drag_stopped() {
        *slider_dirty = false;
        commit_now = true;
    }
    commit_now
}

pub fn render_all_modals(app: &mut LauncherAppState, ctx: &egui::Context) {
    if app.show_close_confirm_modal {
        render_close_confirm_modal(app, ctx);
        return;
    }

    if !app.settings.setup_completed {
        render_initial_setup_modal(app, ctx);
        return;
    }

    if !app.show_settings_modal && app.has_mandatory_update_panel() {
        crate::views::update_panel::render_mandatory_update_modal(app, ctx);
        return;
    }

    if app.show_new_profile_modal {
        render_new_profile_modal(app, ctx);
    }
    if app.show_new_server_modal {
        render_new_server_modal(app, ctx);
    }
    if app.show_java_modal {
        render_java_manager_modal(app, ctx);
    }
    if app.show_lan_modal {
        render_lan_share_modal(app, ctx);
    }
    if app.show_mod_sync_modal {
        crate::views::mod_sync::render_mod_sync_modal(app, ctx);
    }
    if app.show_settings_modal {
        render_settings_modal(app, ctx);
    }
    if app.crash_modal.is_some() {
        render_crash_analyzer_modal(app, ctx);
    }
    if app.pending_eula_server_id.is_some() {
        render_server_eula_confirm_modal(app, ctx);
    }
    if app.pending_delete_modal.is_some() {
        render_delete_confirm_modal(app, ctx);
    }
    if app.disk_pack_modal.as_ref().is_some_and(|m| !m.minimized) {
        render_disk_pack_import_modal(app, ctx);
    }
    if app.git_pack_modal.as_ref().is_some_and(|m| !m.minimized) {
        crate::views::git_pack::render_git_pack_modal(app, ctx);
    }
    if app.servers.confirm_regen_room_server_id.is_some() {
        render_server_regen_room_confirm_modal(app, ctx);
    }
    crate::views::modpacks::render_modpack_modals(app, ctx);
}

fn render_initial_setup_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let safe_rect = crate::views::safe_content_rect(ctx);
    let safe_w = safe_rect.width();
    let modal_w = (safe_w - 20.0)
        .clamp(150.0, 500.0)
        .min((safe_w - 8.0).max(120.0));
    let max_modal_h = (safe_rect.height() - 36.0).max(120.0);
    egui::Modal::new(egui::Id::unique("thk_initial_setup_modal")).show_rpg(ctx, |ui| {
        ui.set_width(modal_w);
        ScrollArea::vertical()
            .id_salt("initial_setup_modal_scroll")
            .max_height(max_modal_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(modal_w);
                let dark = ui.visuals().dark_mode;
                ui.vertical_centered(|ui| {
                    paint_icon_3d(ui, 68.0, Icon3dKind::BrandVoxelCore, true);
                    ui.add_space(4.0);
                    ui.heading(
                        RichText::new(app.i18n.tr(
                            "Chào mừng đến với TriHienKun Laucher!",
                            "Welcome to TriHienKun Laucher!",
                        ))
                        .size(20.5)
                        .strong()
                        .color(readable_accent_ink(ACCENT_EMERALD, dark)),
                    );
                });
                ui.add_space(10.0);

                let mut changed = false;

                gaming_card_3d(
                    ui,
                    "welcome_setup_card",
                    true,
                    ACCENT_EMERALD,
                    Margin::same(14),
                    |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Ngôn ngữ / Language:").strong());
                            if ui
                                .selectable_value(
                                    &mut app.settings.language,
                                    Language::Vi,
                                    "Tiếng Việt",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            if ui
                                .selectable_value(
                                    &mut app.settings.language,
                                    Language::En,
                                    "English",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });

                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(app.i18n.tr("Giao diện màu:", "Color Theme:"))
                                    .strong(),
                            );
                            if ui
                                .selectable_value(
                                    &mut app.settings.theme,
                                    ThemeMode::Light,
                                    app.i18n.tr("Sáng", "Light"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            if ui
                                .selectable_value(
                                    &mut app.settings.theme,
                                    ThemeMode::Dark,
                                    app.i18n.tr("Tối", "Dark"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });

                        changed |= font_scale_selector(
                            ui,
                            &app.i18n,
                            &mut app.settings.font_scale,
                            &mut app.font_scale_drag_dirty,
                        );

                        let max_client_ram = thk_core::detect_host_total_ram_mb()
                            .map(thk_core::safe_max_client_ram_mb)
                            .unwrap_or(16384)
                            .clamp(2048, 32768);
                        if app.settings.default_ram_mb > max_client_ram {
                            app.settings.default_ram_mb = max_client_ram;
                            changed = true;
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(
                                    app.i18n.tr("RAM mặc định cho Game:", "Default Game RAM:"),
                                )
                                .strong(),
                            );
                            let ram_resp = ui.add(
                                egui::Slider::new(
                                    &mut app.settings.default_ram_mb,
                                    1024..=max_client_ram,
                                )
                                .step_by(512.0)
                                .suffix(" MB"),
                            );
                            changed |=
                                track_debounced_slider(&ram_resp, &mut app.settings_slider_dirty);
                        });
                    },
                );

                if changed {
                    app.settings_slider_dirty = false;
                    app.persist_settings();
                }

                ui.add_space(14.0);
                let btn_w = (ui.available_width() - 12.0)
                    .clamp(120.0, 320.0)
                    .min(ui.available_width().max(96.0));
                ui.vertical_centered(|ui| {
                    if tactile_button_3d(
                        ui,
                        Some(VectorIcon::Play),
                        app.i18n.tr(
                            "Bắt đầu sử dụng TriHienKun Laucher",
                            "Get Started with TriHienKun Laucher",
                        ),
                        ButtonStyle3d::HeroLaunch,
                        vec2(btn_w, 44.0),
                    )
                    .clicked()
                    {
                        app.click_sfx();
                        app.settings.setup_completed = true;
                        app.home.new_draft.ram_mb = app.settings.default_ram_mb;
                        app.persist_settings();
                    }
                });
            });
    });
}

fn render_new_profile_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let mut open = app.show_new_profile_modal;
    let title = app
        .i18n
        .tr("Tạo Profile Minecraft Mới", "Create New Minecraft Profile")
        .to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(570.0, 690.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_new_profile"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 280.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .open(&mut open)
        .show_rpg(ctx, |ui| {
            ui.set_width(ui.available_width());
            let mut ask_create_profile = false;
            let mut ask_close_profile = false;

            egui::Panel::bottom("new_profile_modal_footer")
                .resizable(false)
                .frame(Frame::NONE.inner_margin(Margin {
                    left: 0,
                    right: 0,
                    top: 8,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if primary_icon_button(ui, VectorIcon::Plus, app.i18n.t("home.new_profile"))
                            .clicked()
                        {
                            ask_create_profile = true;
                        }
                        if secondary_button(ui, app.i18n.t("common.cancel")).clicked() {
                            ask_close_profile = true;
                        }
                    });
                });

            let scroll_w = ui.available_width();
            ScrollArea::vertical()
                .id_salt("new_profile_modal_body_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    ui.label(RichText::new(app.i18n.tr("Tên Profile:", "Profile Name:")).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut app.home.new_draft.name)
                            .hint_text("Survival 1.21.4")
                            .desired_width(f32::INFINITY),
                    );

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(
                                app.i18n.tr("Phiên bản Minecraft:", "Minecraft Version:"),
                            )
                            .strong(),
                        );
                        let snap_label = app
                            .i18n
                            .tr("Hiện bản Snapshot", "Include Snapshots")
                            .to_string();
                        crate::views::wrapped_checkbox(
                            ui,
                            &mut app.home.include_snapshots,
                            snap_label,
                        );
                    });

                    let include_snaps = app.home.include_snapshots;
                    let mc_versions: Vec<String> = app
                        .home
                        .mojang_versions
                        .iter()
                        .filter(|v| include_snaps || v.release_type == "release")
                        .map(|v| v.id.clone())
                        .collect();

                    let prev_mc = app.home.new_draft.game_version.clone();
                    let mc_combo_w = 260.0_f32.min((ui.max_rect().width() - 16.0).max(72.0));
                    egui::ComboBox::from_id_salt("new_profile_mc_ver_combo")
                        .width(mc_combo_w)
                        .truncate()
                        .selected_text(&app.home.new_draft.game_version)
                        .show_ui(ui, |ui| {
                            for ver in &mc_versions {
                                ui.selectable_value(
                                    &mut app.home.new_draft.game_version,
                                    ver.clone(),
                                    ver,
                                );
                            }
                        });
                    if app.home.new_draft.game_version != prev_mc {
                        let mc = app.home.new_draft.game_version.clone();
                        let ldr = app.home.new_draft.loader;
                        app.home.new_draft.loader_version.clear();
                        app.ensure_loader_versions(&mc, ldr);
                    }

                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(app.i18n.tr("Trình nạp Mod (Mod Loader):", "Mod Loader:"))
                            .strong(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for ldr in LoaderType::ALL {
                            if ui
                                .selectable_label(
                                    app.home.new_draft.loader == ldr,
                                    ldr.display_name(),
                                )
                                .clicked()
                            {
                                app.home.new_draft.loader = ldr;
                                app.home.new_draft.loader_version.clear();
                                let mc = app.home.new_draft.game_version.clone();
                                app.ensure_loader_versions(&mc, ldr);
                            }
                        }
                    });

                    if app.home.new_draft.loader != LoaderType::Vanilla {
                        ui.add_space(4.0);
                        let key = (
                            app.home.new_draft.game_version.clone(),
                            app.home.new_draft.loader,
                        );
                        let ldr_entries = app
                            .home
                            .loader_versions
                            .get(&key)
                            .cloned()
                            .unwrap_or_default();

                        if app.home.new_draft.loader_version.is_empty() {
                            if let Some(first) = ldr_entries.first() {
                                app.home.new_draft.loader_version = first.version.clone();
                            }
                        }

                        let auto_lbl = app
                            .i18n
                            .tr("Tự động chọn mới nhất", "Auto-select latest")
                            .to_string();
                        let stable_word = app.i18n.tr("Ổn định", "Stable").to_string();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(app.i18n.tr("Phiên bản Loader:", "Loader Version:"));
                            let sel_txt = if app.home.new_draft.loader_version.is_empty() {
                                auto_lbl.as_str()
                            } else {
                                app.home.new_draft.loader_version.as_str()
                            };
                            let ldr_combo_w =
                                230.0_f32.min((ui.max_rect().width() - 16.0).max(72.0));
                            egui::ComboBox::from_id_salt("new_profile_loader_ver_combo")
                                .width(ldr_combo_w)
                                .truncate()
                                .selected_text(sel_txt)
                                .show_ui(ui, |ui| {
                                    for entry in ldr_entries {
                                        let tag = if entry.stable {
                                            format!("{} ({stable_word})", entry.version)
                                        } else {
                                            entry.version.clone()
                                        };
                                        ui.selectable_value(
                                            &mut app.home.new_draft.loader_version,
                                            entry.version,
                                            tag,
                                        );
                                    }
                                });
                        });
                    }

                    if app.home.new_draft.loader == LoaderType::Fabric {
                        let perf_lbl = app
                            .i18n
                            .tr(
                                "Tự động cài bộ Mod tối ưu FPS",
                                "Auto-install FPS optimization mods",
                            )
                            .to_string();
                        crate::views::wrapped_checkbox(
                            ui,
                            &mut app.home.new_draft.auto_perf_mods,
                            perf_lbl,
                        );
                    }

                    app.ensure_profile_optimization_suggestions(false);
                    let prof_icon_textures = collect_optimization_icon_textures(app, false);
                    let prof_gv = app.home.new_draft.game_version.trim().to_string();
                    let prof_supports_opts = target_supports_optimizations(
                        OptimizationTarget::Client(app.home.new_draft.loader),
                    );
                    ui.add_space(6.0);
                    let refresh_prof_opts = render_optimization_suggestions_panel(
                        ui,
                        &app.i18n,
                        OptimizationPanelConfig {
                            id_salt: "new_profile_optimization_suggestions",
                            mc_version: &prof_gv,
                            supports_optimizations: prof_supports_opts,
                            show_kind_badge: false,
                            empty_unsupported_vi: "Hồ sơ Vanilla thuần không cài thêm mod tối ưu.",
                            empty_unsupported_en: "Vanilla profiles do not use optimization mods.",
                        },
                        &mut app.home.new_draft.optimizations,
                        &prof_icon_textures,
                    );
                    if refresh_prof_opts {
                        app.ensure_profile_optimization_suggestions(true);
                    }

                    let max_client_ram = thk_core::detect_host_total_ram_mb()
                        .map(thk_core::safe_max_client_ram_mb)
                        .unwrap_or(16384)
                        .clamp(2048, 32768);
                    app.home.new_draft.ram_mb = app.home.new_draft.ram_mb.min(max_client_ram);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(app.i18n.t("profile.ram")).strong());
                        ui.add(
                            egui::Slider::new(
                                &mut app.home.new_draft.ram_mb,
                                1024..=max_client_ram,
                            )
                            .step_by(512.0)
                            .suffix(" MB"),
                        );
                    });

                    ui.add_space(4.0);
                    let draft_mc = app.home.new_draft.game_version.clone();
                    if java_runtime_mode_selector(
                        ui,
                        &app.i18n,
                        &mut app.settings.java_runtime_mode,
                        Some(&draft_mc),
                    ) {
                        app.click_sfx();
                        app.persist_settings();
                    }

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(app.i18n.tr("Thư mục lưu trữ:", "Instance Folder:"))
                                .strong(),
                        );
                        let dir_label = app
                            .home
                            .new_draft
                            .custom_dir
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| {
                                app.i18n
                                    .tr("Mặc định (instances/)", "Default (instances/)")
                                    .to_string()
                            });
                        ui.label(RichText::new(dir_label).size(11.5).weak());
                        if secondary_icon_button(
                            ui,
                            VectorIcon::Folder,
                            app.i18n.tr("Chọn thư mục...", "Choose Folder..."),
                        )
                        .clicked()
                        {
                            app.pick_folder_for(crate::state::PickerTarget::NewProfileCustomDir);
                        }
                        if app.home.new_draft.custom_dir.is_some()
                            && secondary_icon_button(
                                ui,
                                VectorIcon::Reset,
                                app.i18n.tr("Mặc định", "Reset"),
                            )
                            .clicked()
                        {
                            app.home.new_draft.custom_dir = None;
                        }
                    });
                });

            if ask_create_profile {
                app.create_profile_from_draft();
            } else if ask_close_profile {
                app.show_new_profile_modal = false;
            }
        });
    app.show_new_profile_modal &= open;
}

fn render_new_server_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let mut open = app.show_new_server_modal;
    let title = app
        .i18n
        .tr(
            "Tạo Máy Chủ Minecraft Cục Bộ",
            "Create Local Minecraft Server",
        )
        .to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(610.0, 700.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_new_server"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 290.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .open(&mut open)
        .show_rpg(ctx, |ui| {
            ui.set_width(ui.available_width());

            let creating = app.servers.new_draft.creating;
            let create_task_prog = app
                .active_tasks
                .get("server-pack-create")
                .map(|t| t.progress.clone());
            let mut ask_pick_pack = false;
            let mut ask_cloud_search: Option<(usize, bool)> = None;
            let mut ask_select_cloud: Option<ProjectSummary> = None;
            let mut ask_create = false;
            let mut ask_cancel_create = false;
            let mut ask_close_modal = false;

            egui::Panel::bottom("new_server_modal_footer")
                .resizable(false)
                .frame(Frame::NONE.inner_margin(Margin {
                    left: 0,
                    right: 0,
                    top: 8,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if creating {
                            if danger_icon_button(ui, VectorIcon::Close, app.i18n.t("common.cancel"))
                                .clicked()
                            {
                                ask_cancel_create = true;
                            }
                        } else {
                            if primary_icon_button(ui, VectorIcon::Plus, app.i18n.t("server.create"))
                                .clicked()
                            {
                                ask_create = true;
                            }
                            if secondary_button(ui, app.i18n.t("common.cancel")).clicked() {
                                ask_close_modal = true;
                            }
                        }
                    });
                });

            let scroll_w = ui.available_width();
            ScrollArea::vertical()
                .id_salt("new_server_modal_body_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    ui.add_enabled_ui(!creating, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(app.i18n.tr("Nguồn tạo:", "Source:")).strong());
                    if ui
                        .selectable_value(
                            &mut app.servers.new_draft.source_mode,
                            NewServerSourceMode::StandardEngine,
                            app.i18n.tr("Lõi tiêu chuẩn", "Standard"),
                        )
                        .clicked()
                    {
                        app.servers.new_draft.create_error = None;
                    }
                    if ui
                        .selectable_value(
                            &mut app.servers.new_draft.source_mode,
                            NewServerSourceMode::CloudModpack,
                            app.i18n.tr("Từ Cloud", "Cloud Modpack"),
                        )
                        .clicked()
                    {
                        app.servers.new_draft.create_error = None;
                        if app.servers.new_draft.cloud_hits.is_empty()
                            && !app.servers.new_draft.cloud_searching
                        {
                            ask_cloud_search = Some((0, false));
                        }
                    }
                    if ui
                        .selectable_value(
                            &mut app.servers.new_draft.source_mode,
                            NewServerSourceMode::ModpackArchive,
                            app.i18n.tr("Từ tệp nén", "Archive File"),
                        )
                        .clicked()
                    {
                        app.servers.new_draft.create_error = None;
                    }
                    if ui
                        .selectable_value(
                            &mut app.servers.new_draft.source_mode,
                            NewServerSourceMode::ExistingProfile,
                            app.i18n.tr("Từ Profile có sẵn", "Installed Profile"),
                        )
                        .clicked()
                    {
                        app.servers.new_draft.create_error = None;
                        let stale_sel = app
                            .servers
                            .new_draft
                            .source_profile_id
                            .as_deref()
                            .is_none_or(|id| !app.home.profiles.iter().any(|p| p.id == id));
                        if stale_sel {
                            app.servers.new_draft.source_profile_id = app
                                .home
                                .selected_profile_id
                                .clone()
                                .or_else(|| app.home.profiles.first().map(|p| p.id.clone()));
                        }
                    }
                });

                ui.add_space(6.0);
                ui.label(RichText::new(app.i18n.tr("Tên Máy chủ:", "Server Name:")).strong());
                ui.add(
                    egui::TextEdit::singleline(&mut app.servers.new_draft.name)
                        .hint_text("TriHienKun SMP")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);

                match app.servers.new_draft.source_mode {
                    NewServerSourceMode::StandardEngine => {
                        ui.label(
                            RichText::new(app.i18n.tr("Lõi Máy chủ:", "Server Engine:")).strong(),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for eng in ServerEngine::ALL {
                                if ui
                                    .selectable_label(
                                        app.servers.new_draft.engine == eng,
                                        eng.display_name(),
                                    )
                                    .clicked()
                                {
                                    app.servers.new_draft.engine = eng;
                                    app.ensure_engine_versions(eng);
                                    if let Some(first_ver) = app
                                        .servers
                                        .engine_versions
                                        .get(&eng)
                                        .and_then(|v| v.first())
                                        .cloned()
                                    {
                                        app.servers.new_draft.game_version = first_ver;
                                    }
                                }
                            }
                        });

                        ui.add_space(6.0);
                        let cur_eng = app.servers.new_draft.engine;
                        let eng_vers = app
                            .servers
                            .engine_versions
                            .get(&cur_eng)
                            .cloned()
                            .unwrap_or_default();
                        let mut ver_editing_active = false;

                        ui.horizontal_wrapped(|ui| {
                            let max_row_w = (ui.max_rect().width() - 16.0).max(72.0);
                            ui.label(
                                RichText::new(
                                    app.i18n.tr("Phiên bản Minecraft:", "Minecraft Version:"),
                                )
                                .strong(),
                            );
                            if eng_vers.is_empty() {
                                let ver_edit = ui.add(
                                    egui::TextEdit::singleline(
                                        &mut app.servers.new_draft.game_version,
                                    )
                                    .desired_width(140.0_f32.min(max_row_w)),
                                );
                                ver_editing_active = ver_edit.has_focus()
                                    && !ver_edit.lost_focus()
                                    && !ui.input(|i| i.key_pressed(Key::Enter));
                            } else {
                                egui::ComboBox::from_id_salt("new_server_ver_combo")
                                    .width(180.0_f32.min(max_row_w))
                                    .truncate()
                                    .selected_text(&app.servers.new_draft.game_version)
                                    .show_ui(ui, |ui| {
                                        for v in eng_vers {
                                            ui.selectable_value(
                                                &mut app.servers.new_draft.game_version,
                                                v.clone(),
                                                v,
                                            );
                                        }
                                    });
                            }

                            ui.label(app.i18n.tr("Cổng:", "Port:"));
                            ui.add(
                                egui::DragValue::new(&mut app.servers.new_draft.port)
                                    .range(1024..=65535),
                            );
                        });

                        if !ver_editing_active {
                            app.ensure_server_optimization_suggestions(false);
                        }
                        let srv_icon_textures = collect_optimization_icon_textures(app, true);
                        let srv_gv = app.servers.new_draft.game_version.trim().to_string();
                        let srv_mod_loader = (cur_eng == ServerEngine::Arclight)
                            .then(|| thk_server::jars::arclight_loader_for_mc(&srv_gv));
                        let srv_target = OptimizationTarget::Server {
                            engine: cur_eng,
                            mod_loader: srv_mod_loader,
                        };
                        let srv_supports_opts = target_supports_optimizations(srv_target);
                        let show_kind_badge =
                            matches!(cur_eng, ServerEngine::Mohist | ServerEngine::Arclight);
                        ui.add_space(6.0);
                        let refresh_srv_opts = render_optimization_suggestions_panel(
                            ui,
                            &app.i18n,
                            OptimizationPanelConfig {
                                id_salt: "new_server_optimization_suggestions",
                                mc_version: &srv_gv,
                                supports_optimizations: srv_supports_opts,
                                show_kind_badge,
                                empty_unsupported_vi: "Máy chủ Vanilla thuần không hỗ trợ mod/plugin tối ưu.",
                                empty_unsupported_en: "Vanilla servers do not support optimization mods or plugins.",
                            },
                            &mut app.servers.new_draft.optimizations,
                            &srv_icon_textures,
                        );
                        if refresh_srv_opts {
                            app.ensure_server_optimization_suggestions(true);
                        }
                    }
                    NewServerSourceMode::CloudModpack => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(app.i18n.tr("Kho lưu trữ:", "Provider:")).strong(),
                            );
                            for prov in [
                                ProviderSource::Modrinth,
                                ProviderSource::CurseForge,
                                ProviderSource::Ftb,
                                ProviderSource::Technic,
                            ] {
                                if ui
                                    .selectable_label(
                                        app.servers.new_draft.cloud_provider == prov,
                                        prov.display_name(),
                                    )
                                    .clicked()
                                    && app.servers.new_draft.cloud_provider != prov
                                {
                                    app.servers.new_draft.cloud_provider = prov;
                                    app.servers.new_draft.cloud_selected = None;
                                    app.servers.new_draft.cloud_loading_versions = false;
                                    app.servers.new_draft.cloud_versions_seq = app
                                        .servers
                                        .new_draft
                                        .cloud_versions_seq
                                        .wrapping_add(1);
                                    ask_cloud_search = Some((0, false));
                                }
                            }
                        });

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            let max_row_w = (ui.max_rect().width() - 16.0).max(72.0);
                            let query_w = (ui.available_width() - 210.0)
                                .max(150.0)
                                .min(max_row_w);
                            let q_resp = ui.add(
                                egui::TextEdit::singleline(&mut app.servers.new_draft.cloud_query)
                                    .hint_text(
                                        app.i18n.tr("Tìm Modpack...", "Search modpacks..."),
                                    )
                                    .desired_width(query_w),
                            );
                            let mc_resp = ui.add(
                                egui::TextEdit::singleline(
                                    &mut app.servers.new_draft.cloud_mc_filter,
                                )
                                .hint_text(app.i18n.tr("MC (vd 1.21.1)", "MC (e.g. 1.21.1)"))
                                .desired_width(110.0_f32.min(max_row_w)),
                            );
                            let enter_pressed = (q_resp.lost_focus() || mc_resp.lost_focus())
                                && ui.input(|i| i.key_pressed(Key::Enter));
                            if secondary_icon_button(
                                ui,
                                VectorIcon::Search,
                                app.i18n.tr("Tìm", "Search"),
                            )
                            .clicked()
                                || enter_pressed
                            {
                                ask_cloud_search = Some((0, false));
                            }
                        });

                        ui.add_space(4.0);
                        let selected_pid = app
                            .servers
                            .new_draft
                            .cloud_selected
                            .as_ref()
                            .map(|(s, _)| s.project_id.clone());
                        let cloud_hits = app.servers.new_draft.cloud_hits.clone();
                        rpg_slot_well(ui, Margin::symmetric(10, 8), |ui| {
                                ui.set_width(ui.available_width());
                                let max_hit_chars =
                                    ((ui.available_width() - 180.0) / 7.2).clamp(32.0, 96.0)
                                        as usize;
                                if app.servers.new_draft.cloud_searching && cloud_hits.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(app.i18n.tr(
                                            "Đang tìm kiếm Modpack...",
                                            "Searching modpacks...",
                                        ));
                                    });
                                } else if cloud_hits.is_empty() {
                                    ui.label(
                                        RichText::new(app.i18n.tr(
                                            "Không tìm thấy gói Modpack phù hợp.",
                                            "No matching modpacks found.",
                                        ))
                                        .size(11.8)
                                        .weak(),
                                    );
                                } else {
                                    for hit in &cloud_hits {
                                        let is_sel = selected_pid.as_deref()
                                            == Some(hit.project_id.as_str());
                                        let hit_tex = hit
                                            .icon_url
                                            .as_deref()
                                            .and_then(|u| app.request_modpack_texture(u, 64));
                                        ui.horizontal_wrapped(|ui| {
                                            paint_pack_thumbnail(
                                                ui,
                                                hit_tex.as_ref(),
                                                30.0,
                                                if is_sel {
                                                    ACCENT_EMERALD
                                                } else {
                                                    ACCENT_CYAN
                                                },
                                                is_sel,
                                            );
                                            ui.label(
                                                RichText::new(truncate_chars(
                                                    &hit.title,
                                                    max_hit_chars,
                                                ))
                                                .size(12.2)
                                                .strong()
                                                .color(if is_sel {
                                                    ACCENT_EMERALD
                                                } else {
                                                    ui.visuals().text_color()
                                                }),
                                            );
                                            if !hit.author.trim().is_empty() {
                                                ui.label(
                                                    RichText::new(truncate_chars(&hit.author, 16))
                                                        .size(11.0)
                                                        .weak(),
                                                );
                                            }
                                            let btn_lbl = if is_sel {
                                                app.i18n.tr("Đã chọn", "Selected")
                                            } else {
                                                app.i18n.tr("Chọn", "Select")
                                            };
                                            if ui.selectable_label(is_sel, btn_lbl).clicked()
                                                && !is_sel
                                            {
                                                ask_select_cloud = Some(hit.clone());
                                            }
                                        });
                                        ui.add_space(2.0);
                                    }
                                    if cloud_hits.len() < app.servers.new_draft.cloud_total_hits {
                                        ui.add_space(4.0);
                                        if app.servers.new_draft.cloud_searching {
                                            ui.spinner();
                                        } else if secondary_button(
                                            ui,
                                            app.i18n.tr("Tải thêm...", "Load More..."),
                                        )
                                        .clicked()
                                        {
                                            ask_cloud_search =
                                                Some((app.servers.new_draft.cloud_page + 1, true));
                                        }
                                    }
                                }
                            });

                        ui.add_space(4.0);
                        if app.servers.new_draft.cloud_loading_versions {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(app.i18n.tr(
                                    "Đang tải danh sách phiên bản...",
                                    "Loading versions...",
                                ));
                            });
                        } else if let Some((sel_summary, sel_vers)) =
                            app.servers.new_draft.cloud_selected.clone()
                        {
                            let sel_tex = sel_summary
                                .icon_url
                                .as_deref()
                                .and_then(|u| app.request_modpack_texture(u, 64));
                            ui.horizontal(|ui| {
                                paint_pack_thumbnail(
                                    ui,
                                    sel_tex.as_ref(),
                                    24.0,
                                    ACCENT_EMERALD,
                                    true,
                                );
                                ui.label(
                                    RichText::new(truncate_chars(&sel_summary.title, 48))
                                        .size(12.2)
                                        .strong()
                                        .color(ACCENT_EMERALD),
                                );
                            });
                            ui.add_space(2.0);

                            if sel_vers.is_empty() {
                                ui.label(
                                    RichText::new(app.i18n.tr(
                                        "Dự án chưa có phiên bản tải xuống khả dụng.",
                                        "No downloadable versions available.",
                                    ))
                                    .size(11.8)
                                    .color(ACCENT_AMBER),
                                );
                            } else {
                                let mut ver_idx = app
                                    .servers
                                    .new_draft
                                    .cloud_chosen_ver_idx
                                    .min(sel_vers.len() - 1);
                                let cur_lbl =
                                    format_project_version_option(&sel_vers[ver_idx], false);
                                let has_srv_pack = sel_vers[ver_idx].server_pack_file_id.is_some();

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(app.i18n.tr("Phiên bản:", "Version:"))
                                            .strong(),
                                    );
                                    let combo_w = (ui.available_width() - 235.0)
                                        .max(220.0)
                                        .min((ui.max_rect().width() - 16.0).max(72.0));
                                    egui::ComboBox::from_id_salt("new_srv_cloud_ver_combo")
                                        .width(combo_w)
                                        .truncate()
                                        .selected_text(cur_lbl)
                                        .show_ui(ui, |ui| {
                                            for (idx, v) in sel_vers.iter().enumerate() {
                                                ui.selectable_value(
                                                    &mut ver_idx,
                                                    idx,
                                                    format_project_version_option(v, true),
                                                );
                                            }
                                        });
                                    if has_srv_pack {
                                        badge(ui, "Server Pack", ACCENT_EMERALD);
                                    }
                                    ui.label(app.i18n.tr("Cổng:", "Port:"));
                                    ui.add(
                                        egui::DragValue::new(&mut app.servers.new_draft.port)
                                            .range(1024..=65535),
                                    );
                                });
                                app.servers.new_draft.cloud_chosen_ver_idx = ver_idx;
                            }
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(app.i18n.tr("Cổng:", "Port:")).strong());
                                ui.add(
                                    egui::DragValue::new(&mut app.servers.new_draft.port)
                                        .range(1024..=65535),
                                );
                            });
                        }
                    }
                    NewServerSourceMode::ModpackArchive => {
                        ui.horizontal_wrapped(|ui| {
                            if secondary_icon_button(
                                ui,
                                VectorIcon::Folder,
                                app.i18n
                                    .tr("Chọn gói (.mrpack / .zip)...", "Choose (.mrpack / .zip)..."),
                            )
                            .clicked()
                            {
                                ask_pick_pack = true;
                            }
                            let fname = app
                                .servers
                                .new_draft
                                .modpack_archive_path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| {
                                    app.i18n
                                        .tr("Chưa chọn tệp", "No archive selected")
                                        .to_string()
                                });
                            ui.label(RichText::new(fname).size(11.8).weak());
                        });

                        if let Some(ref info) = app.servers.new_draft.modpack_inspection {
                            ui.add_space(4.0);
                            let fmt_lbl = match info.format {
                                ServerModpackFormat::ModrinthMrpack => "Modrinth",
                                ServerModpackFormat::CurseForgeManifest => "CurseForge",
                                ServerModpackFormat::RawServerZip => "Server Pack",
                            };
                            ui.horizontal_wrapped(|ui| {
                                badge(ui, fmt_lbl, ACCENT_CYAN);
                                badge(ui, &format!("MC {}", info.game_version), ACCENT_EMERALD);
                                badge(ui, info.engine.display_name(), ACCENT_VIOLET);
                                badge(
                                    ui,
                                    &format!(
                                        "{} {}",
                                        info.file_count,
                                        app.i18n.tr("tệp", "files")
                                    ),
                                    ACCENT_BLUE,
                                );
                            });
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(app.i18n.tr("Cổng:", "Port:")).strong());
                            ui.add(
                                egui::DragValue::new(&mut app.servers.new_draft.port)
                                    .range(1024..=65535),
                            );
                        });
                    }
                    NewServerSourceMode::ExistingProfile => {
                        let profiles_snap: Vec<(String, String, String, LoaderType, u32)> = app
                            .home
                            .profiles
                            .iter()
                            .map(|p| {
                                (
                                    p.id.clone(),
                                    p.name.clone(),
                                    p.game_version.clone(),
                                    p.loader,
                                    p.ram_mb,
                                )
                            })
                            .collect();
                        if profiles_snap.is_empty() {
                            ui.label(
                                RichText::new(app.i18n.tr(
                                    "Chưa có Profile nào để sao chép sang máy chủ.",
                                    "No installed profiles available yet.",
                                ))
                                .color(ACCENT_AMBER),
                            );
                        } else {
                            let stale_sel = app
                                .servers
                                .new_draft
                                .source_profile_id
                                .as_deref()
                                .is_none_or(|id| !profiles_snap.iter().any(|p| p.0 == id));
                            if stale_sel {
                                app.servers.new_draft.source_profile_id =
                                    Some(profiles_snap[0].0.clone());
                            }
                            let selected_label = app
                                .servers
                                .new_draft
                                .source_profile_id
                                .as_deref()
                                .and_then(|id| profiles_snap.iter().find(|p| p.0 == id))
                                .map(|p| format!("{} (MC {} • {})", p.1, p.2, p.3.display_name()))
                                .unwrap_or_default();

                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(app.i18n.tr("Profile nguồn:", "Source Profile:"))
                                        .strong(),
                                );
                                let prof_combo_w =
                                    260.0_f32.min((ui.max_rect().width() - 16.0).max(72.0));
                                egui::ComboBox::from_id_salt("new_server_from_profile_combo")
                                    .width(prof_combo_w)
                                    .truncate()
                                    .selected_text(selected_label)
                                    .show_ui(ui, |ui| {
                                        for (pid, pname, pmc, ploader, pram) in &profiles_snap {
                                            let row_txt = format!(
                                                "{pname} (MC {pmc} • {})",
                                                ploader.display_name()
                                            );
                                            if ui
                                                .selectable_label(
                                                    app.servers
                                                        .new_draft
                                                        .source_profile_id
                                                        .as_deref()
                                                        == Some(pid.as_str()),
                                                    row_txt,
                                                )
                                                .clicked()
                                            {
                                                app.servers.new_draft.source_profile_id =
                                                    Some(pid.clone());
                                                app.servers.new_draft.name =
                                                    format!("{pname} Server");
                                                app.servers.new_draft.ram_max_mb =
                                                    (*pram).clamp(2048, 16384);
                                            }
                                        }
                                    });
                                ui.label(app.i18n.tr("Cổng:", "Port:"));
                                ui.add(
                                    egui::DragValue::new(&mut app.servers.new_draft.port)
                                        .range(1024..=65535),
                                );
                            });
                        }
                    }
                }

                let max_server_ram = thk_core::detect_host_total_ram_mb()
                    .map(thk_core::safe_max_server_ram_mb)
                    .unwrap_or(16384)
                    .clamp(2048, 32768);
                app.servers.new_draft.ram_max_mb =
                    app.servers.new_draft.ram_max_mb.min(max_server_ram);
                let max_min_ram = 8192u32.min(max_server_ram);
                app.servers.new_draft.ram_min_mb =
                    app.servers.new_draft.ram_min_mb.min(app.servers.new_draft.ram_max_mb);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(app.i18n.tr("RAM tối thiểu:", "Min RAM:"));
                    ui.add(
                        egui::Slider::new(&mut app.servers.new_draft.ram_min_mb, 512..=max_min_ram)
                            .step_by(256.0)
                            .suffix(" MB"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(app.i18n.tr("RAM tối đa:", "Max RAM:"));
                    ui.add(
                        egui::Slider::new(
                            &mut app.servers.new_draft.ram_max_mb,
                            1024..=max_server_ram,
                        )
                        .step_by(512.0)
                        .suffix(" MB"),
                    );
                });

                let srv_mc_ver: Option<String> = match app.servers.new_draft.source_mode {
                    NewServerSourceMode::StandardEngine => {
                        Some(app.servers.new_draft.game_version.clone())
                    }
                    NewServerSourceMode::CloudModpack => app
                        .servers
                        .new_draft
                        .cloud_selected
                        .as_ref()
                        .and_then(|(_, vers)| {
                            vers.get(app.servers.new_draft.cloud_chosen_ver_idx)
                                .or_else(|| vers.first())
                        })
                        .and_then(|v| v.game_versions.first().cloned()),
                    NewServerSourceMode::ModpackArchive => app
                        .servers
                        .new_draft
                        .modpack_inspection
                        .as_ref()
                        .map(|i| i.game_version.clone()),
                    NewServerSourceMode::ExistingProfile => app
                        .servers
                        .new_draft
                        .source_profile_id
                        .as_deref()
                        .and_then(|pid| app.home.profiles.iter().find(|p| p.id == pid))
                        .map(|p| p.game_version.clone()),
                };
                if java_runtime_mode_selector(
                    ui,
                    &app.i18n,
                    &mut app.settings.java_runtime_mode,
                    srv_mc_ver.as_deref(),
                ) {
                    app.click_sfx();
                    app.persist_settings();
                }

                if app.servers.new_draft.source_mode == NewServerSourceMode::StandardEngine {
                    let auto_jar_lbl = app
                        .i18n
                        .tr(
                            "Tự động tải lõi máy chủ và chuẩn bị môi trường ngay sau khi tạo",
                            "Automatically download server core and initialize directory on creation",
                        )
                        .to_string();
                    crate::views::wrapped_checkbox(
                        ui,
                        &mut app.servers.new_draft.install_immediately,
                        auto_jar_lbl,
                    );
                }

                ui.horizontal_wrapped(|ui| {
                    let eula_lbl = app
                        .i18n
                        .tr(
                            "Tôi đã đọc và đồng ý với điều khoản Minecraft EULA",
                            "I have read and agree to the Minecraft EULA",
                        )
                        .to_string();
                    crate::views::wrapped_checkbox(
                        ui,
                        &mut app.servers.new_draft.accept_eula,
                        eula_lbl,
                    );
                    ui.hyperlink_to("(minecraft.net/eula)", "https://www.minecraft.net/eula");
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(app.i18n.tr("Thư mục máy chủ:", "Server Folder:")).strong(),
                    );
                    let dir_label = app
                        .servers
                        .new_draft
                        .custom_dir
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| {
                            app.i18n
                                .tr("Mặc định (servers/)", "Default (servers/)")
                                .to_string()
                        });
                    ui.label(RichText::new(dir_label).size(11.5).weak());
                    if secondary_icon_button(
                        ui,
                        VectorIcon::Folder,
                        app.i18n.tr("Chọn thư mục...", "Choose Folder..."),
                    )
                    .clicked()
                    {
                        app.pick_folder_for(crate::state::PickerTarget::NewServerCustomDir);
                    }
                    if app.servers.new_draft.custom_dir.is_some()
                        && secondary_icon_button(
                            ui,
                            VectorIcon::Reset,
                            app.i18n.tr("Mặc định", "Reset"),
                        )
                        .clicked()
                    {
                        app.servers.new_draft.custom_dir = None;
                    }
                });
            });

            if let Some(ref err) = app.servers.new_draft.create_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).size(12.0).color(ACCENT_RED));
            }

            if creating {
                ui.add_space(8.0);
                if let Some(prog) = create_task_prog {
                    let frac = (prog.percent / 100.0).clamp(0.0, 1.0);
                    paint_glowing_progress_bar(ui, frac, ui.available_width(), 16.0);
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, &prog.phase, ACCENT_CYAN);
                        ui.label(RichText::new(&prog.message).size(11.6));
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(app.i18n.tr(
                            "Đang thiết lập máy chủ Modpack & cài lõi chạy...",
                            "Setting up Modpack server & installing runtime...",
                        ));
                    });
                }
            }
            });

            if ask_close_modal {
                app.show_new_server_modal = false;
            } else if let Some((page, append)) = ask_cloud_search {
                app.click_sfx();
                app.search_new_server_cloud_modpacks(page, append);
            } else if let Some(summary) = ask_select_cloud {
                app.click_sfx();
                app.select_new_server_cloud_modpack(summary);
            } else if ask_pick_pack {
                app.click_sfx();
                app.pick_new_server_modpack_archive();
            } else if ask_create {
                app.click_sfx();
                app.create_server_from_draft();
            } else if ask_cancel_create {
                app.click_sfx();
                app.cancel_new_server_creation();
            }
        });
    if !app.servers.new_draft.creating {
        app.show_new_server_modal &= open;
    }
}

fn render_java_manager_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let mut open = app.show_java_modal;
    let title = app.i18n.tr("Quản lý Java", "Java Manager").to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(740.0, 640.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_java_manager"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 300.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .open(&mut open)
        .show_rpg(ctx, |ui| {
            let scroll_w = ui.available_width();
            ui.set_width(scroll_w);
            ScrollArea::vertical()
                .id_salt("java_manager_modal_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    ui.horizontal_wrapped(|ui| {
                        paint_icon_3d(ui, 36.0, Icon3dKind::JavaReactor, true);
                        ui.heading(
                            RichText::new(app.i18n.tr(
                                "Các bản Java hiện có trên hệ thống",
                                "Detected Java Installations",
                            ))
                            .size(16.0)
                            .strong(),
                        );
                        if secondary_icon_button(
                            ui,
                            VectorIcon::Refresh,
                            app.i18n.tr("Quét lại", "Rescan"),
                        )
                        .clicked()
                        {
                            app.rescan_java_runtimes();
                        }
                    });
                    ui.add_space(6.0);
                    if java_runtime_mode_selector(
                        ui,
                        &app.i18n,
                        &mut app.settings.java_runtime_mode,
                        None,
                    ) {
                        app.click_sfx();
                        app.persist_settings();
                    }
                    ui.add_space(6.0);

                    let installed = app.java_modal.installed.clone();
                    if installed.is_empty() {
                        ui.label(
                            RichText::new(app.i18n.tr(
                                "Chưa có Java cài sẵn (tự động tải khi vào game).",
                                "No Java installed yet (auto-downloaded on launch).",
                            ))
                            .weak(),
                        );
                    }
                    for (idx, j) in installed.into_iter().enumerate() {
                        gaming_card_3d(
                            ui,
                            ("java_inst_row", idx),
                            j.is_managed,
                            ACCENT_ORANGE,
                            Margin::symmetric(10, 6),
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    badge(ui, &format!("Java {}", j.major_version), ACCENT_EMERALD);
                                    ui.label(RichText::new(&j.vendor).strong());
                                    ui.label(RichText::new(&j.full_version).size(12.0).weak());
                                    if j.is_managed {
                                        badge(
                                            ui,
                                            app.i18n.tr("Launcher quản lý", "Managed"),
                                            ACCENT_BLUE,
                                        );
                                    }
                                    let p_str = j.path.to_string_lossy().to_string();
                                    if secondary_icon_button(
                                        ui,
                                        VectorIcon::Copy,
                                        app.i18n.tr("Chép đường dẫn", "Copy Path"),
                                    )
                                    .clicked()
                                    {
                                        app.copy_text_with_toast(ui.ctx(), p_str);
                                    }
                                });
                            },
                        );
                        ui.add_space(4.0);
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.horizontal_wrapped(|ui| {
                        let distro_header = if cfg!(target_os = "android") {
                            app.i18n.tr(
                                "Tải về bản phân phối Java (8 / 17 / 21 / 25):",
                                "Download Official Java Distributions (8 / 17 / 21 / 25):",
                            )
                        } else {
                            app.i18n.tr(
                                "Tải về bản phân phối Java (8 / 11 / 17 / 21 / 25):",
                                "Download Official Java Distributions (8 / 11 / 17 / 21 / 25):",
                            )
                        };
                        ui.label(RichText::new(distro_header).strong());
                        for &d in JavaDistroKind::platform_distros() {
                            if ui
                                .selectable_label(
                                    app.java_modal.selected_distro == d,
                                    d.display_name(),
                                )
                                .clicked()
                            {
                                app.load_java_distro_packages(d);
                            }
                        }
                    });

                    ui.add_space(6.0);
                    let pkgs = app.java_modal.packages.clone();
                    if pkgs.is_empty() {
                        ui.label(
                            RichText::new(app.i18n.tr(
                                "Đang tải hoặc chưa có gói phù hợp cho kiến trúc CPU này.",
                                "Loading packages or none available for this CPU architecture.",
                            ))
                            .weak(),
                        );
                    }
                    for (idx, pkg) in pkgs.into_iter().enumerate() {
                        gaming_card_3d(
                            ui,
                            ("java_pkg_row", idx),
                            false,
                            ACCENT_CYAN,
                            Margin::symmetric(10, 6),
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    badge(
                                        ui,
                                        &format!("JDK/JRE {}", pkg.major_version),
                                        ACCENT_AMBER,
                                    );
                                    ui.label(RichText::new(&pkg.release_name).strong());
                                    let sz_txt =
                                        pkg.size_bytes.map(format_bytes).unwrap_or_else(|| {
                                            app.i18n
                                                .tr("Gói chính thức", "Official Archive")
                                                .to_string()
                                        });
                                    ui.label(
                                        RichText::new(format!("{} • {sz_txt}", pkg.file_name))
                                            .size(11.5)
                                            .weak(),
                                    );
                                    if primary_icon_button(
                                        ui,
                                        VectorIcon::Download,
                                        app.i18n.tr("Cài đặt", "Install"),
                                    )
                                    .clicked()
                                    {
                                        app.install_java_package(pkg);
                                    }
                                });
                            },
                        );
                        ui.add_space(4.0);
                    }
                });
        });
    app.show_java_modal &= open;
}

fn render_lan_share_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let mut open = app.show_lan_modal;
    let mut launch_room_ep: Option<String> = None;
    let title = app
        .i18n
        .tr("Phòng Chơi LAN & Online", "LAN & Online Room")
        .to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(560.0, 460.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_lan_share"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 280.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .open(&mut open)
        .show_rpg(ctx, |ui| {
            let scroll_w = ui.available_width();
            ui.set_width(scroll_w);
            ScrollArea::vertical()
                .id_salt("lan_share_modal_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    let mut ask_refresh_net = false;
                    let mut ask_sync_template = false;
                    let mut ask_toggle_scanner = false;
                    let mut ask_toggle_v_host = false;
                    let mut ask_toggle_v_client = false;
                    let mut copy_target: Option<String> = None;

                    let v_host_running = matches!(
                        app.lan_modal.virtual_host_status,
                        VirtualPortHostStatus::Running(_)
                    );
                    let v_host_starting = matches!(
                        app.lan_modal.virtual_host_status,
                        VirtualPortHostStatus::Starting { .. }
                    );
                    let v_client_running = matches!(
                        app.lan_modal.virtual_client_status,
                        VirtualPortClientStatus::Running(_)
                    );
                    let v_client_connecting = matches!(
                        app.lan_modal.virtual_client_status,
                        VirtualPortClientStatus::Connecting { .. }
                    );
                    let vport_active = v_host_running || v_client_running;

                    gaming_card_3d(
                        ui,
                        "lan_online_room_card",
                        vport_active,
                        ACCENT_EMERALD,
                        Margin::same(12),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                paint_icon_3d(
                                    ui,
                                    34.0,
                                    Icon3dKind::LanRadar,
                                    vport_active || app.lan_modal.scanner_active,
                                );
                                ui.vertical(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(app.i18n.tr(
                                                "Tạo Phòng & Vào Phòng Online",
                                                "Create & Join Online Room",
                                            ))
                                            .size(15.0)
                                            .strong(),
                                        );
                                        if let Some(ref ip) = app.lan_modal.primary_lan_ip {
                                            badge(
                                                ui,
                                                &format!(
                                                    "{}: {ip}",
                                                    app.i18n.tr("Mạng nội bộ", "Local LAN")
                                                ),
                                                ACCENT_BLUE,
                                            );
                                        }
                                        if secondary_icon_button(
                                            ui,
                                            VectorIcon::Refresh,
                                            app.i18n.tr("Làm mới mạng", "Refresh Network"),
                                        )
                                        .clicked()
                                        {
                                            ask_refresh_net = true;
                                        }
                                        if secondary_icon_button(
                                            ui,
                                            VectorIcon::FtpSync,
                                            app.i18n.tr("Đồng bộ Mod FTP", "FTP Mod Sync"),
                                        )
                                        .clicked()
                                        {
                                            app.click_sfx();
                                            app.show_mod_sync_modal = true;
                                        }
                                    });
                                });
                            });

                            ui.add_space(6.0);
                            let vtabs = [
                                (
                                    VirtualPortUiMode::Host,
                                    VectorIcon::RoomSignal,
                                    app.i18n.tr("Tạo Phòng", "Host Room").to_string(),
                                ),
                                (
                                    VirtualPortUiMode::Join,
                                    VectorIcon::Play,
                                    app.i18n.tr("Vào Phòng", "Join Room").to_string(),
                                ),
                            ];
                            if let Some(next_mode) = sliding_pill_tabs(
                                ui,
                                "lan_vport_mode_tabs",
                                &vtabs,
                                app.lan_modal.virtual_mode,
                            ) {
                                app.click_sfx();
                                app.lan_modal.virtual_mode = next_mode;
                            }
                            if app.lan_modal.virtual_mode == VirtualPortUiMode::Host
                                && (v_client_running || v_client_connecting)
                            {
                                ui.add_space(4.0);
                                badge(
                                    ui,
                                    app.i18n.tr(
                                        "Tab Vào Phòng đang hoạt động",
                                        "Join Room tab is active",
                                    ),
                                    ACCENT_EMERALD,
                                );
                            } else if app.lan_modal.virtual_mode == VirtualPortUiMode::Join
                                && (v_host_running || v_host_starting)
                            {
                                ui.add_space(4.0);
                                badge(
                                    ui,
                                    app.i18n.tr(
                                        "Tab Tạo Phòng đang mở phòng",
                                        "Host Room tab is active",
                                    ),
                                    ACCENT_EMERALD,
                                );
                            }
                            ui.add_space(6.0);

                            match app.lan_modal.virtual_mode {
                                VirtualPortUiMode::Host => {
                                    ui.horizontal_wrapped(|ui| {
                                        if app.lan_modal.scanner_active {
                                            if danger_icon_button(
                                                ui,
                                                VectorIcon::Stop,
                                                app.i18n.tr("Dừng quét LAN", "Stop LAN Radar"),
                                            )
                                            .clicked()
                                            {
                                                ask_toggle_scanner = true;
                                            }
                                            if ui.ctx().input(|i| i.focused) {
                                                ui.spinner();
                                            }
                                        } else if secondary_icon_button(
                                            ui,
                                            VectorIcon::LanRadar,
                                            app.i18n.tr("Bắt đầu quét LAN", "Start LAN Radar"),
                                        )
                                        .clicked()
                                        {
                                            ask_toggle_scanner = true;
                                        }
                                        let auto_vport_lbl = app
                                            .i18n
                                            .tr(
                                                "Tự tạo Mã Phòng khi mở Open to LAN",
                                                "Auto-create Room Code on Open to LAN",
                                            )
                                            .to_string();
                                        if crate::views::wrapped_checkbox(
                                            ui,
                                            &mut app.lan_modal.auto_open_virtual_host,
                                            auto_vport_lbl,
                                        )
                                        .changed()
                                        {
                                            ask_sync_template = true;
                                        }
                                    });
                                    if let Some(ref world) = app.lan_modal.detected_world {
                                        ui.add_space(4.0);
                                        let det_lbl = if app.settings.language == Language::Vi {
                                            format!(
                                                "Đã phát hiện: {} ({}:{})",
                                                world.motd, world.sender_ip, world.port
                                            )
                                        } else {
                                            format!(
                                                "Detected: {} ({}:{})",
                                                world.motd, world.sender_ip, world.port
                                            )
                                        };
                                        badge(ui, &det_lbl, ACCENT_EMERALD);
                                    }

                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);

                                    let st_clone = app.lan_modal.virtual_host_status.clone();
                                    match &st_clone {
                                        VirtualPortHostStatus::Idle
                                        | VirtualPortHostStatus::Stopped
                                        | VirtualPortHostStatus::Error(_) => {
                                            if let VirtualPortHostStatus::Error(err) = &st_clone {
                                                ui.label(RichText::new(err).color(ACCENT_RED));
                                                ui.add_space(2.0);
                                            }
                                            let is_error = matches!(
                                                st_clone,
                                                VirtualPortHostStatus::Error(_)
                                            );
                                            ui.horizontal_wrapped(|ui| {
                                                let port_lbl = ui.label(
                                                    RichText::new(app.i18n.tr(
                                                        "Cổng nội bộ:",
                                                        "Local Port:",
                                                    ))
                                                    .strong(),
                                                );
                                                let port_resp = ui
                                                    .add(
                                                        egui::TextEdit::singleline(
                                                            &mut app.lan_modal.manual_port_input,
                                                        )
                                                        .id_salt("lan_vhost_local_port")
                                                        .hint_text("25565")
                                                        .desired_width(78.0),
                                                    )
                                                    .labelled_by(port_lbl.id);
                                                if is_error && port_resp.changed() {
                                                    app.lan_modal.virtual_host_status =
                                                        VirtualPortHostStatus::Idle;
                                                }
                                                let port_enter = port_resp.lost_focus()
                                                    && ui.input(|i| i.key_pressed(Key::Enter));
                                                let btn_icon = if is_error {
                                                    VectorIcon::Refresh
                                                } else {
                                                    VectorIcon::RoomSignal
                                                };
                                                let btn_lbl = if is_error {
                                                    app.i18n.tr(
                                                        "Tạo lại Mã Phòng",
                                                        "Retry Room Code",
                                                    )
                                                } else {
                                                    app.i18n.tr(
                                                        "Tạo Mã Phòng",
                                                        "Create Room Code",
                                                    )
                                                };
                                                if primary_icon_button(ui, btn_icon, btn_lbl)
                                                    .clicked()
                                                    || port_enter
                                                {
                                                    ask_toggle_v_host = true;
                                                }
                                            });
                                        }
                                        VirtualPortHostStatus::Starting { local_port } => {
                                            ui.horizontal_wrapped(|ui| {
                                                if ui.ctx().input(|i| i.focused) {
                                                    ui.spinner();
                                                }
                                                ui.label(if app.settings.language == Language::Vi {
                                                    format!("Đang tạo Mã Phòng cho cổng {local_port}...")
                                                } else {
                                                    format!("Creating Room Code for port {local_port}...")
                                                });
                                                if danger_icon_button(
                                                    ui,
                                                    VectorIcon::Close,
                                                    app.i18n.t("common.cancel"),
                                                )
                                                .clicked()
                                                {
                                                    ask_toggle_v_host = true;
                                                }
                                            });
                                        }
                                        VirtualPortHostStatus::Running(info) => {
                                            if let Some(code) = render_virtual_host_active_ui(
                                                ui, &app.i18n, info,
                                            ) {
                                                copy_target = Some(code);
                                            }
                                            ui.add_space(4.0);
                                            if danger_icon_button(
                                                ui,
                                                VectorIcon::PowerExit,
                                                app.i18n.tr("Đóng Phòng", "Close Room"),
                                            )
                                            .clicked()
                                            {
                                                ask_toggle_v_host = true;
                                            }
                                        }
                                    }
                                    let _ = v_host_running || v_host_starting;
                                }
                                VirtualPortUiMode::Join => {
                                    let st_clone = app.lan_modal.virtual_client_status.clone();
                                    match &st_clone {
                                        VirtualPortClientStatus::Idle
                                        | VirtualPortClientStatus::Stopped
                                        | VirtualPortClientStatus::Error(_) => {
                                            if let VirtualPortClientStatus::Error(err) = &st_clone {
                                                ui.label(RichText::new(err).color(ACCENT_RED));
                                                ui.add_space(2.0);
                                            }
                                            let is_error = matches!(
                                                st_clone,
                                                VirtualPortClientStatus::Error(_)
                                            );
                                            let mut submit_join_on_enter = false;
                                            ui.horizontal_wrapped(|ui| {
                                                let code_lbl = ui.label(
                                                    RichText::new(
                                                        app.i18n.tr("Mã Phòng:", "Room Code:"),
                                                    )
                                                    .strong(),
                                                );
                                                let code_w = (ui.available_width() - 24.0)
                                                    .clamp(140.0, 340.0);
                                                let code_resp = ui
                                                    .add(
                                                        egui::TextEdit::singleline(
                                                            &mut app
                                                                .lan_modal
                                                                .virtual_join_code_input,
                                                        )
                                                        .id_salt("lan_vjoin_code")
                                                        .hint_text(app.i18n.tr(
                                                            "Dán Mã Phòng thk1_...",
                                                            "Paste thk1_... Room Code",
                                                        ))
                                                        .desired_width(code_w),
                                                    )
                                                    .labelled_by(code_lbl.id);
                                                if code_resp.changed() {
                                                    #[cfg(target_os = "android")]
                                                    {
                                                        app.pending_clipboard_paste = None;
                                                    }
                                                    if is_error {
                                                        app.lan_modal.virtual_client_status =
                                                            VirtualPortClientStatus::Idle;
                                                    }
                                                }
                                                if code_resp.lost_focus()
                                                    && ui.input(|i| i.key_pressed(Key::Enter))
                                                {
                                                    submit_join_on_enter = true;
                                                }
                                                if secondary_icon_button(
                                                    ui,
                                                    VectorIcon::Paste,
                                                    app.i18n.tr("Dán", "Paste"),
                                                )
                                                .clicked()
                                                {
                                                    app.click_sfx();
                                                    #[cfg(target_os = "android")]
                                                    app.request_paste_lan_join_room_code();
                                                    #[cfg(not(target_os = "android"))]
                                                    app.paste_lan_join_room_code_from_desktop();
                                                }
                                                if !app.lan_modal.virtual_join_code_input.is_empty()
                                                    && secondary_icon_button(
                                                        ui,
                                                        VectorIcon::Close,
                                                        app.i18n.tr("Xóa", "Clear"),
                                                    )
                                                    .clicked()
                                                {
                                                    app.clear_lan_join_room_code();
                                                }
                                            });
                                            ui.horizontal_wrapped(|ui| {
                                                let join_port_lbl = ui.label(
                                                    RichText::new(app.i18n.tr(
                                                        "Cổng mở trên máy:",
                                                        "Local Bind Port:",
                                                    ))
                                                    .strong(),
                                                );
                                                let join_port_resp = ui
                                                    .add(
                                                        egui::TextEdit::singleline(
                                                            &mut app
                                                                .lan_modal
                                                                .virtual_join_port_input,
                                                        )
                                                        .id_salt("lan_vjoin_port")
                                                        .hint_text(app.i18n.tr("Tự chọn", "Auto"))
                                                        .desired_width(78.0),
                                                    )
                                                    .labelled_by(join_port_lbl.id);
                                                if is_error && join_port_resp.changed() {
                                                    app.lan_modal.virtual_client_status =
                                                        VirtualPortClientStatus::Idle;
                                                }
                                                if join_port_resp.lost_focus()
                                                    && ui.input(|i| i.key_pressed(Key::Enter))
                                                {
                                                    submit_join_on_enter = true;
                                                }
                                                crate::views::wrapped_checkbox(
                                                    ui,
                                                    &mut app.lan_modal.virtual_join_announce_lan,
                                                    app.i18n.tr(
                                                        "Hiện tự động trong Chơi mạng",
                                                        "Auto-show in Multiplayer",
                                                    ),
                                                );
                                            });
                                            ui.add_space(4.0);
                                            let btn_icon = if is_error {
                                                VectorIcon::Refresh
                                            } else {
                                                VectorIcon::Play
                                            };
                                            let btn_lbl = if is_error {
                                                app.i18n.tr("Kết nối lại", "Reconnect")
                                            } else {
                                                app.i18n.tr("Vào Phòng Ngay", "Connect Room")
                                            };
                                            if primary_icon_button(ui, btn_icon, btn_lbl).clicked()
                                                || submit_join_on_enter
                                            {
                                                ask_toggle_v_client = true;
                                            }
                                        }
                                        VirtualPortClientStatus::Connecting { .. } => {
                                            ui.horizontal_wrapped(|ui| {
                                                if ui.ctx().input(|i| i.focused) {
                                                    ui.spinner();
                                                }
                                                ui.label(app.i18n.tr(
                                                    "Đang kết nối tới phòng của bạn bè...",
                                                    "Connecting to friend's room...",
                                                ));
                                                if danger_icon_button(
                                                    ui,
                                                    VectorIcon::Close,
                                                    app.i18n.t("common.cancel"),
                                                )
                                                .clicked()
                                                {
                                                    ask_toggle_v_client = true;
                                                }
                                            });
                                        }
                                        VirtualPortClientStatus::Running(info) => {
                                            let target_prof = app
                                                .selected_profile()
                                                .map(|p| p.name.clone());
                                            if let Some(action) = render_virtual_client_active_ui(
                                                ui,
                                                &app.i18n,
                                                info,
                                                app.lan_modal.virtual_join_announce_lan,
                                                target_prof.as_deref(),
                                            ) {
                                                match action {
                                                    VirtualClientUiAction::CopyAddress(ep) => {
                                                        copy_target = Some(ep);
                                                    }
                                                    VirtualClientUiAction::PlayNow(ep) => {
                                                        launch_room_ep = Some(ep);
                                                    }
                                                }
                                            }
                                            ui.add_space(4.0);
                                            if danger_icon_button(
                                                ui,
                                                VectorIcon::PowerExit,
                                                app.i18n.tr("Rời Phòng", "Leave Room"),
                                            )
                                            .clicked()
                                            {
                                                ask_toggle_v_client = true;
                                            }
                                        }
                                    }
                                    let _ = v_client_running || v_client_connecting;
                                }
                            }
                        },
                    );

                    if ask_refresh_net {
                        app.click_sfx();
                        app.refresh_connected_network_snapshot();
                    }
                    if ask_sync_template {
                        app.sync_lan_auto_host_template();
                    }
                    if ask_toggle_scanner {
                        app.click_sfx();
                        app.toggle_lan_scanner();
                    }
                    if ask_toggle_v_host {
                        app.click_sfx();
                        app.toggle_lan_virtual_host();
                    }
                    if ask_toggle_v_client {
                        app.click_sfx();
                        app.toggle_lan_virtual_client();
                    }
                    if let Some(txt) = copy_target {
                        app.copy_text_with_toast(ui.ctx(), txt);
                    }
                });
        });
    if let Some(ep) = launch_room_ep {
        app.click_sfx();
        app.lan_modal.last_quick_play_room_endpoint = Some(ep.clone());
        if app.launch_selected_profile(Some(ep)) {
            open = false;
        }
    }
    app.show_lan_modal &= open;
}

fn render_crash_analyzer_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let Some((profile_id, report)) = app.crash_modal.clone() else {
        return;
    };

    let mut keep_open = true;
    let mut close_clicked = false;
    let title = app
        .i18n
        .tr(
            "Phân Tích Sự Cố & Tự Động Khắc Phục Crash",
            "Crash Diagnostics & 1-Click Auto-Fix",
        )
        .to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(650.0, 480.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_crash_analyzer"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 260.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .open(&mut keep_open)
        .show_rpg(ctx, |ui| {
            ui.set_width(ui.available_width());
            egui::Panel::bottom("crash_analyzer_modal_footer")
                .resizable(false)
                .frame(Frame::NONE.inner_margin(Margin {
                    left: 0,
                    right: 0,
                    top: 8,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    ui.separator();
                    ui.add_space(6.0);
                    if danger_button(
                        ui,
                        app.i18n
                            .tr("Đóng cửa sổ chẩn đoán", "Close Crash Diagnostics"),
                    )
                    .clicked()
                    {
                        close_clicked = true;
                    }
                });

            let scroll_w = ui.available_width();
            ScrollArea::vertical()
                .id_salt("crash_analyzer_body_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, &format!("Exit Code {}", report.exit_code), ACCENT_RED);
                        ui.label(
                            RichText::new(&report.summary_message)
                                .size(15.0)
                                .strong()
                                .color(readable_accent_ink(ACCENT_RED, ui.visuals().dark_mode)),
                        );
                    });

                    if let Some(ref root_line) = report.root_cause_line {
                        ui.add_space(6.0);
                        let err_bg = if ui.visuals().dark_mode {
                            Color32::from_rgb(28, 14, 20)
                        } else {
                            Color32::from_rgb(254, 242, 242)
                        };
                        Frame::group(ui.style())
                            .fill(err_bg)
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.label(RichText::new(root_line).monospace().size(11.5));
                            });
                    }

                    if !report.solutions.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                app.i18n
                                    .tr("Hướng xử lý đề xuất:", "Recommended Solutions:"),
                            )
                            .strong(),
                        );
                        for sol in &report.solutions {
                            ui.label(format!("• {sol}"));
                        }
                    }

                    if !report.missing_mods.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(app.i18n.tr(
                                "Khắc phục tự động 1 chạm từ Modrinth:",
                                "1-Click Automated Fix via Modrinth:",
                            ))
                            .strong()
                            .color(ACCENT_EMERALD),
                        );
                        for advice in &report.missing_mods {
                            gaming_card_3d(
                                ui,
                                ("crash_fix_mod", &advice.mod_id),
                                true,
                                ACCENT_EMERALD,
                                Margin::symmetric(10, 7),
                                |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            let any_lbl = app.i18n.tr("bất kỳ", "any");
                                            let req_ver = advice
                                                .required_version
                                                .as_deref()
                                                .unwrap_or(any_lbl);
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} ({}) — {req_ver}",
                                                    advice.display_name, advice.mod_id
                                                ))
                                                .strong(),
                                            );
                                            if !advice.required_by.is_empty() {
                                                let req_by = app.i18n.tr("Cần bởi", "Required by");
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{req_by}: {}",
                                                        advice.required_by.join(", ")
                                                    ))
                                                    .size(11.5)
                                                    .weak(),
                                                );
                                            }
                                        });

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| match advice.action {
                                                CrashFixAction::InstallMod
                                                | CrashFixAction::UpdateMod => {
                                                    if primary_icon_button(
                                                        ui,
                                                        VectorIcon::Wrench,
                                                        app.i18n.tr(
                                                            "Tự động tải & sửa",
                                                            "Auto-Install Fix",
                                                        ),
                                                    )
                                                    .clicked()
                                                    {
                                                        app.auto_fix_crash_mod(
                                                            &profile_id,
                                                            &advice.mod_id,
                                                        );
                                                    }
                                                }
                                                CrashFixAction::UpgradeLoader => {
                                                    if primary_icon_button(
                                                        ui,
                                                        VectorIcon::Wrench,
                                                        app.i18n.tr(
                                                            "Nâng cấp Mod Loader",
                                                            "Upgrade Mod Loader",
                                                        ),
                                                    )
                                                    .clicked()
                                                    {
                                                        app.auto_upgrade_profile_loader(
                                                            &profile_id,
                                                            advice.required_version.as_deref(),
                                                        );
                                                    }
                                                }
                                                CrashFixAction::UpgradeJava => {
                                                    if primary_icon_button(
                                                        ui,
                                                        VectorIcon::Java,
                                                        app.i18n.tr(
                                                            "Mở Quản lý Java",
                                                            "Open Java Manager",
                                                        ),
                                                    )
                                                    .clicked()
                                                    {
                                                        app.open_java_manager();
                                                    }
                                                }
                                            },
                                        );
                                    });
                                },
                            );
                            ui.add_space(4.0);
                        }
                    }

                    if !report.relevant_lines.is_empty() {
                        ui.add_space(6.0);
                        ui.collapsing(
                            app.i18n.tr(
                                "Xem chi tiết đoạn nhật ký lỗi (Stacktrace)",
                                "Inspect Relevant Stacktrace Lines",
                            ),
                            |ui| {
                                for line in &report.relevant_lines {
                                    ui.label(RichText::new(line).monospace().size(11.5));
                                }
                            },
                        );
                    }
                });
        });

    if !keep_open || close_clicked {
        app.crash_modal = None;
    }
}

fn render_settings_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let mut open = app.show_settings_modal;
    let title = app
        .i18n
        .tr("Cài đặt Hệ thống & Cập nhật", "System Settings & Updates")
        .to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let compact_portrait = crate::views::is_compact_portrait(safe_rect);
    let init_rect = centered_window_rect(ctx, vec2(650.0, 580.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_settings"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 290.0).min(init_rect.size()))
        .max_size(safe_rect.size())
        .collapsible(false)
        .resizable(!compact_portrait)
        .constrain_to(safe_rect)
        .open(&mut open)
        .show_rpg(ctx, |ui| {
            let modal_w = ui.available_width();
            ui.set_width(modal_w);
            let mut changed = false;

            ScrollArea::vertical()
                .id_salt("settings_modal_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(modal_w);
                    let narrow_slider_cap = (modal_w - 155.0).clamp(56.0, 150.0);
                    if ui.spacing().slider_width > narrow_slider_cap {
                        ui.spacing_mut().slider_width = narrow_slider_cap;
                    }
                    gaming_card_3d(
                        ui,
                        "settings_ui_card",
                        false,
                        ACCENT_VIOLET,
                        Margin::same(12),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(app.i18n.tr(
                                    "Giao diện, Màu nhấn & Cửa sổ",
                                    "Appearance, Accent & Window",
                                ))
                                .size(14.5)
                                .strong(),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr("Ngôn ngữ:", "Language:"));
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.language,
                                        Language::Vi,
                                        "Tiếng Việt",
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.language,
                                        Language::En,
                                        "English",
                                    )
                                    .changed();
                            });

                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr("Chủ đề màu:", "Theme:"));
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.theme,
                                        ThemeMode::Dark,
                                        app.i18n.tr("Tối", "Dark"),
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.theme,
                                        ThemeMode::Light,
                                        app.i18n.tr("Sáng", "Light"),
                                    )
                                    .changed();
                            });

                            changed |= font_scale_selector(
                                ui,
                                &app.i18n,
                                &mut app.settings.font_scale,
                                &mut app.font_scale_drag_dirty,
                            );

                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr("Tông màu chủ đạo:", "Accent Color:"));
                                for preset in AccentPreset::ALL {
                                    let (swatch_col, _) = accent_palette(preset);
                                    let swatch_ink = crate::theme::readable_accent_ink(
                                        swatch_col,
                                        ui.visuals().dark_mode,
                                    );
                                    let selected = app.settings.accent_preset == preset;
                                    let label =
                                        RichText::new(format!("● {}", preset.display_name()))
                                            .color(if selected && ui.visuals().dark_mode {
                                                Color32::WHITE
                                            } else {
                                                swatch_ink
                                            })
                                            .strong();
                                    if ui.selectable_label(selected, label).clicked() {
                                        app.settings.accent_preset = preset;
                                        changed = true;
                                    }
                                }
                            });

                            #[cfg(target_os = "android")]
                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr("Xoay màn hình:", "Screen Orientation:"));
                                for mode in thk_core::models::MobileOrientationMode::ALL {
                                    let label = app.mobile_orientation_label(mode);
                                    changed |= ui
                                        .selectable_value(
                                            &mut app.settings.mobile_orientation,
                                            mode,
                                            label,
                                        )
                                        .changed();
                                }
                            });

                            #[cfg(not(target_os = "android"))]
                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr("Khi đóng cửa sổ:", "On Close:"));
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.close_behavior,
                                        CloseBehavior::Ask,
                                        app.i18n.tr("Luôn hỏi", "Always Ask"),
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.close_behavior,
                                        CloseBehavior::MinimizeToTray,
                                        app.i18n.tr("Thu xuống khay", "Minimize to Tray"),
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut app.settings.close_behavior,
                                        CloseBehavior::Quit,
                                        app.i18n.t("settings.close_quit"),
                                    )
                                    .changed();
                            });

                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("{}:", app.i18n.t("settings.custom_bg")));
                                let bg_status = app
                                    .settings
                                    .custom_background_path
                                    .as_ref()
                                    .and_then(|p| p.file_name())
                                    .map(|f| f.to_string_lossy().to_string())
                                    .unwrap_or_else(|| {
                                        let count = crate::backdrop::RpgBackdropSlideshow::active_slide_count();
                                        app.i18n.tr(
                                            &format!("RPG 4K tự đổi ({count} cảnh)"),
                                            &format!("Auto RPG 4K ({count} scenes)"),
                                        )
                                        .to_string()
                                    });
                                badge(ui, &bg_status, ACCENT_BLUE);
                                if secondary_icon_button(
                                    ui,
                                    VectorIcon::Image,
                                    app.i18n.tr("Chọn ảnh...", "Choose Image..."),
                                )
                                .clicked()
                                {
                                    app.pick_custom_background();
                                }
                                if app.settings.custom_background_path.is_some()
                                    && danger_icon_button(
                                        ui,
                                        VectorIcon::Trash,
                                        app.i18n.tr("Xoá ảnh nền", "Clear"),
                                    )
                                    .clicked()
                                {
                                    app.clear_custom_background();
                                }
                            });
                        },
                    );

                    ui.add_space(8.0);
                    #[cfg(target_os = "android")]
                    {
                        gaming_card_3d(
                            ui,
                            "settings_android_bg_permissions_card",
                            false,
                            ACCENT_CYAN,
                            Margin::same(12),
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(app.i18n.tr(
                                        "Quyền Chạy Ngầm, Giữ Mạng Khi Tắt Màn Hình & Hiển Thị Nổi",
                                        "Background Network, Screen-Off Keep-Alive & Overlay Permissions",
                                    ))
                                    .size(14.5)
                                    .strong(),
                                );
                                ui.add_space(4.0);

                                let keep_lbl = app
                                    .i18n
                                    .tr(
                                        "Giữ kết nối mạng & tiến trình khi tắt màn hình hoặc chạy ngầm",
                                        "Keep network & active sessions alive when screen turns off",
                                    )
                                    .to_string();
                                let keep_toggled = crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.mobile_keep_alive,
                                    RichText::new(keep_lbl).strong(),
                                )
                                .changed();
                                if keep_toggled {
                                    app.android_keep_alive_user_stopped = false;
                                    changed = true;
                                }

                                let overlay_lbl = app
                                    .i18n
                                    .tr(
                                        "Hiện nút nổi mở nhanh khi thu nhỏ ứng dụng",
                                        "Show floating quick-return button when minimized",
                                    )
                                    .to_string();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.mobile_floating_overlay,
                                    overlay_lbl,
                                )
                                .changed();

                                ui.add_space(4.0);
                                let granted_txt = app.i18n.tr("Đã cấp", "Granted").to_string();
                                let missing_txt = app.i18n.tr("Chưa cấp", "Not Granted").to_string();

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(app.i18n.tr(
                                        "Chạy nền không giới hạn pin:",
                                        "Unrestricted Battery:",
                                    ));
                                    if app.android_permissions.ignore_battery_optimizations {
                                        badge(ui, &granted_txt, ACCENT_EMERALD);
                                    } else {
                                        badge(ui, &missing_txt, ACCENT_AMBER);
                                        if ui
                                            .button(app.i18n.tr("Cấp quyền ngay", "Grant Now"))
                                            .clicked()
                                        {
                                            app.request_android_ignore_battery();
                                        }
                                    }
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(app.i18n.tr(
                                        "Hiển thị trên ứng dụng khác:",
                                        "Display Over Other Apps:",
                                    ));
                                    if app.android_permissions.can_draw_overlays {
                                        badge(ui, &granted_txt, ACCENT_EMERALD);
                                    } else {
                                        badge(ui, &missing_txt, ACCENT_AMBER);
                                        if ui
                                            .button(app.i18n.tr("Mở cài đặt quyền", "Grant Overlay"))
                                            .clicked()
                                        {
                                            app.request_android_overlay_permission();
                                        }
                                    }
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(app.i18n.tr(
                                        "Thông báo dịch vụ chạy ngầm:",
                                        "Background Service Notification:",
                                    ));
                                    if app.android_permissions.notifications_enabled {
                                        badge(ui, &granted_txt, ACCENT_EMERALD);
                                    } else {
                                        badge(ui, &missing_txt, ACCENT_AMBER);
                                        if ui
                                            .button(app.i18n.tr("Cho phép thông báo", "Allow"))
                                            .clicked()
                                        {
                                            app.request_android_notification_permission();
                                        }
                                    }
                                });

                                ui.separator();
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(app.i18n.tr("Trình kết xuất:", "Renderer:"));
                                    for mode in thk_core::models::MobileRendererMode::ALL {
                                        let lbl = app.mobile_renderer_label(mode);
                                        changed |= ui
                                            .selectable_value(
                                                &mut app.settings.mobile_renderer,
                                                mode,
                                                lbl,
                                            )
                                            .changed();
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    let scale_lbl = ui.label(
                                        app.i18n.tr("Tỷ lệ khung hình kết xuất:", "Render Scale:"),
                                    );
                                    let scale_resp = ui.add(
                                        egui::Slider::new(
                                            &mut app.settings.mobile_render_scale_pct,
                                            thk_core::models::MIN_MOBILE_RENDER_SCALE_PCT
                                                ..=thk_core::models::MAX_MOBILE_RENDER_SCALE_PCT,
                                        )
                                        .step_by(5.0)
                                        .suffix("%"),
                                    );
                                    changed |= track_debounced_slider(
                                        &scale_resp,
                                        &mut app.settings_slider_dirty,
                                    );
                                    scale_resp.labelled_by(scale_lbl.id);
                                });
                            },
                        );
                        ui.add_space(8.0);
                    }
                    gaming_card_3d(
                        ui,
                        "settings_perf_audio_card",
                        false,
                        ACCENT_EMERALD,
                        Margin::same(12),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(app.i18n.tr(
                                    "Khởi chạy Game, Hiệu năng & Âm thanh",
                                    "Launch Behavior, Performance & Audio",
                                ))
                                .size(14.5)
                                .strong(),
                            );
                            ui.horizontal_wrapped(|ui| {
                                let max_client_ram = thk_core::detect_host_total_ram_mb()
                                    .map(thk_core::safe_max_client_ram_mb)
                                    .unwrap_or(16384)
                                    .clamp(2048, 32768);
                                app.settings.default_ram_mb =
                                    app.settings.default_ram_mb.clamp(1024, max_client_ram);
                                ui.label(app.i18n.tr("RAM mặc định:", "Default RAM:"));
                                let ram_resp = ui.add(
                                    egui::Slider::new(
                                        &mut app.settings.default_ram_mb,
                                        1024..=max_client_ram,
                                    )
                                    .step_by(512.0)
                                    .suffix(" MB"),
                                );
                                changed |= track_debounced_slider(
                                    &ram_resp,
                                    &mut app.settings_slider_dirty,
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr(
                                    "Số luồng tải song song:",
                                    "Max Concurrent Downloads:",
                                ));
                                let dl_resp = ui.add(egui::Slider::new(
                                    &mut app.settings.max_concurrent_downloads,
                                    2..=32,
                                ));
                                changed |=
                                    track_debounced_slider(&dl_resp, &mut app.settings_slider_dirty);
                            });

                            changed |= java_runtime_mode_selector(
                                ui,
                                &app.i18n,
                                &mut app.settings.java_runtime_mode,
                                None,
                            );
                            ui.add_space(4.0);

                            let low_ram_lbl = app
                                .i18n
                                .tr(
                                    "Chế độ siêu tiết kiệm RAM cho Launcher",
                                    "Ultra Low-RAM Mode for Launcher",
                                )
                                .to_string();
                            changed |= crate::views::wrapped_checkbox(
                                ui,
                                &mut app.settings.low_ram_mode,
                                RichText::new(low_ram_lbl).strong(),
                            )
                            .changed();
                            ui.add_space(4.0);

                            #[cfg(not(target_os = "android"))]
                            {
                                let hide_lbl = app
                                    .i18n
                                    .tr(
                                        "Ẩn Launcher khi vào game và tự hiện lại khi thoát game",
                                        "Hide launcher while playing and restore on game exit",
                                    )
                                    .to_string();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.hide_launcher_on_launch,
                                    hide_lbl,
                                )
                                .changed();
                            }

                            let logs_lbl = app
                                .i18n
                                .tr(
                                    "Tự động chuyển sang tab Nhật ký (Logs) khi bấm Vào Game",
                                    "Automatically switch to Logs tab when launching",
                                )
                                .to_string();
                            changed |= crate::views::wrapped_checkbox(
                                ui,
                                &mut app.settings.open_logs_on_launch,
                                logs_lbl,
                            )
                            .changed();

                            #[cfg(not(target_os = "android"))]
                            {
                                let prio_lbl = app
                                    .i18n
                                    .tr(
                                        "Tăng độ ưu tiên CPU cho tiến trình game",
                                        "Boost game process CPU priority",
                                    )
                                    .to_string();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.high_process_priority,
                                    prio_lbl,
                                )
                                .changed();
                            }

                            ui.horizontal_wrapped(|ui| {
                                let sfx_lbl = app
                                    .i18n
                                    .tr("Âm thanh giao diện", "Interface Sounds")
                                    .to_string();
                                let bgm_lbl = app
                                    .i18n
                                    .tr("Nhạc nền Ambient", "Ambient Music")
                                    .to_string();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.sfx_enabled,
                                    sfx_lbl,
                                )
                                .changed();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.music_enabled,
                                    bgm_lbl,
                                )
                                .changed();
                            });
                            if app.settings.music_enabled {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        app.i18n.tr("Âm lượng nhạc nền:", "Music Volume:"),
                                    );
                                    let vol_resp = ui.add(egui::Slider::new(
                                        &mut app.settings.music_volume,
                                        0.05..=1.0,
                                    ));
                                    if vol_resp.changed() && vol_resp.dragged() {
                                        app.sync_bgm_playback();
                                    }
                                    changed |= track_debounced_slider(
                                        &vol_resp,
                                        &mut app.settings_slider_dirty,
                                    );
                                    if secondary_icon_button(
                                        ui,
                                        VectorIcon::Folder,
                                        app.i18n.tr("Tệp nhạc riêng...", "Custom Audio..."),
                                    )
                                    .clicked()
                                    {
                                        app.pick_custom_music_file();
                                    }
                                    if app.has_custom_music_file()
                                        && secondary_icon_button(
                                            ui,
                                            VectorIcon::Reset,
                                            app.i18n.tr("Dùng Ambient gốc", "Default Synth"),
                                        )
                                        .clicked()
                                    {
                                        app.clear_custom_music_file();
                                    }
                                });
                            }

                            #[cfg(not(target_os = "android"))]
                            {
                                let rpc_lbl = app
                                    .i18n
                                    .tr(
                                        "Hiển thị trạng thái chơi trên Discord Rich Presence",
                                        "Broadcast playing status via Discord Rich Presence",
                                    )
                                    .to_string();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.discord_rpc_enabled,
                                    rpc_lbl,
                                )
                                .changed();

                                if app.settings.discord_rpc_enabled {
                                    let mut cid_buf =
                                        app.settings.discord_client_id.clone().unwrap_or_default();
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(app.i18n.tr(
                                            "Discord App ID (tuỳ chọn):",
                                            "Discord App ID (optional):",
                                        ));
                                        let cid_w =
                                            220.0_f32.min((ui.max_rect().width() - 16.0).max(72.0));
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut cid_buf)
                                                    .hint_text(app.i18n.tr(
                                                        "Mặc định tích hợp sẵn",
                                                        "Built-in default",
                                                    ))
                                                    .desired_width(cid_w),
                                            )
                                            .changed()
                                        {
                                            app.settings.discord_client_id = (!cid_buf
                                                .trim()
                                                .is_empty())
                                            .then(|| cid_buf.trim().to_string());
                                            changed = true;
                                        }
                                    });
                                }
                            }
                        },
                    );

                    ui.add_space(8.0);
                    gaming_card_3d(
                        ui,
                        "settings_storage_cache_card",
                        false,
                        ACCENT_AMBER,
                        Margin::same(12),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(app.i18n.tr(
                                    "Lưu trữ & Bộ nhớ đệm",
                                    "Storage & Cache",
                                ))
                                .size(14.5)
                                .strong(),
                            );
                            let cache_tasks_busy = !app.active_tasks.is_empty()
                                || app.updater.downloading
                                || app.updater.applying;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(app.i18n.tr("Dung lượng cache tạm:", "Temporary Cache:"));
                                badge(ui, &format_bytes(app.cached_dir_bytes), ACCENT_AMBER);
                                if secondary_icon_button(
                                    ui,
                                    VectorIcon::Refresh,
                                    app.i18n.tr("Tính lại", "Refresh"),
                                )
                                .clicked()
                                {
                                    app.refresh_cache_size();
                                    app.refresh_recovery_artifacts(false);
                                }
                                ui.add_enabled_ui(!cache_tasks_busy, |ui| {
                                    if !app.confirm_clear_cache {
                                        if danger_icon_button(
                                            ui,
                                            VectorIcon::Trash,
                                            app.i18n.tr("Dọn sạch Cache", "Clear Cache"),
                                        )
                                        .clicked()
                                        {
                                            app.confirm_clear_cache = true;
                                        }
                                    } else {
                                        if danger_icon_button(
                                            ui,
                                            VectorIcon::Trash,
                                            app.i18n
                                                .tr("Xác nhận xóa Cache", "Confirm Clear Cache"),
                                        )
                                        .clicked()
                                        {
                                            app.clear_app_cache();
                                        }
                                        if secondary_button(ui, app.i18n.t("common.cancel"))
                                            .clicked()
                                        {
                                            app.confirm_clear_cache = false;
                                        }
                                    }
                                });
                                #[cfg(not(target_os = "android"))]
                                if secondary_icon_button(
                                    ui,
                                    VectorIcon::Folder,
                                    app.i18n.tr("Mở thư mục dữ liệu", "Open Data Root"),
                                )
                                .clicked()
                                {
                                    let root = app.paths.root.clone();
                                    app.open_local_folder_or_toast(&root);
                                }
                                if secondary_icon_button(
                                    ui,
                                    VectorIcon::Copy,
                                    app.i18n.tr("Sao chép nhật ký", "Copy Log"),
                                )
                                .clicked()
                                {
                                    app.copy_launcher_log_to_clipboard(ui.ctx());
                                }
                            });

                            if !app.recovery_artifacts.is_empty() {
                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(4.0);
                                let total_rec_bytes: u64 =
                                    app.recovery_artifacts.iter().map(|r| r.size_bytes).sum();
                                let rec_count = app.recovery_artifacts.len();
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(app.i18n.tr(
                                            "Tệp phục hồi cài đặt / cập nhật còn sót:",
                                            "Leftover install / update recovery files:",
                                        ))
                                        .strong()
                                        .color(ACCENT_AMBER),
                                    );
                                    badge(
                                        ui,
                                        &format!(
                                            "{rec_count} • {}",
                                            format_bytes(total_rec_bytes)
                                        ),
                                        ACCENT_AMBER,
                                    );
                                });
                                let snapshot = app.recovery_artifacts.clone();
                                let rec_name_w = (ui.available_width() - 24.0).max(120.0);
                                for item in snapshot.iter().take(6) {
                                    let kind_lbl = match item.kind {
                                        RecoveryArtifactKind::ModpackStaging => {
                                            app.i18n.tr("Tạm Modpack", "Modpack Staging")
                                        }
                                        RecoveryArtifactKind::ContentBatchStaging => {
                                            app.i18n.tr("Tạm Addon", "Addon Staging")
                                        }
                                        RecoveryArtifactKind::UpdaterBackup => {
                                            app.i18n.tr("Sao lưu cập nhật", "Update Backup")
                                        }
                                        RecoveryArtifactKind::UpdaterFailed => {
                                            app.i18n.tr("Cập nhật lỗi", "Failed Update")
                                        }
                                        RecoveryArtifactKind::UpdaterStaging => {
                                            app.i18n.tr("Tệp cập nhật tạm", "Update Staging")
                                        }
                                        RecoveryArtifactKind::UpdaterLock => {
                                            app.i18n.tr("Khóa cập nhật", "Update Lock")
                                        }
                                    };
                                    let display_name = item
                                        .path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_else(|| item.path.display().to_string());
                                    ui.horizontal_wrapped(|ui| {
                                        badge(ui, kind_lbl, ACCENT_CYAN);
                                        crate::views::bounded_wrap_label(
                                            ui,
                                            RichText::new(display_name).size(11.2).weak(),
                                            rec_name_w,
                                        );
                                        #[cfg(not(target_os = "android"))]
                                        if secondary_icon_button(
                                            ui,
                                            VectorIcon::Folder,
                                            app.i18n.tr("Mở vị trí", "Open Location"),
                                        )
                                        .clicked()
                                        {
                                            let target =
                                                item.path.parent().unwrap_or(&item.path);
                                            app.open_local_folder_or_toast(target);
                                        }
                                    });
                                }
                                let tasks_busy =
                                    !app.active_tasks.is_empty() || app.updater.applying;
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_enabled_ui(!tasks_busy, |ui| {
                                        if !app.confirm_clear_recovery {
                                            if danger_icon_button(
                                                ui,
                                                VectorIcon::Trash,
                                                app.i18n.tr(
                                                    "Dọn dẹp tệp phục hồi cũ",
                                                    "Clean Leftover Recovery Files",
                                                ),
                                            )
                                            .clicked()
                                            {
                                                app.confirm_clear_recovery = true;
                                            }
                                        } else {
                                            if danger_icon_button(
                                                ui,
                                                VectorIcon::Trash,
                                                app.i18n.tr(
                                                    "Xác nhận xóa tệp phục hồi",
                                                    "Confirm Delete Recovery Files",
                                                ),
                                            )
                                            .clicked()
                                            {
                                                app.clean_recovery_artifacts();
                                            }
                                            if secondary_button(ui, app.i18n.t("common.cancel"))
                                                .clicked()
                                            {
                                                app.confirm_clear_recovery = false;
                                            }
                                        }
                                    });
                                    if tasks_busy {
                                        ui.label(
                                            RichText::new(app.i18n.tr(
                                                "(Tạm khóa khi đang có tác vụ cài đặt/cập nhật chạy nền)",
                                                "(Disabled while install/update tasks are active)",
                                            ))
                                            .size(11.0)
                                            .weak(),
                                        );
                                    }
                                });
                            }
                        },
                    );

                    ui.add_space(8.0);
                    gaming_card_3d(
                        ui,
                        "settings_cf_api_card",
                        false,
                        ACCENT_ORANGE,
                        Margin::same(12),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(app.i18n.tr(
                                    "Khoá API CurseForge (Tuỳ chọn)",
                                    "CurseForge API Key (Optional)",
                                ))
                                .size(14.5)
                                .strong(),
                            );
                            let mut cf_buf =
                                app.settings.curseforge_api_key.clone().unwrap_or_default();
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut cf_buf)
                                        .password(true)
                                        .hint_text(app.i18n.tr(
                                            "Để trống để dùng chế độ mặc định",
                                            "Leave blank for default public access",
                                        ))
                                        .desired_width(f32::INFINITY),
                                )
                                .changed()
                            {
                                app.settings.curseforge_api_key =
                                    (!cf_buf.trim().is_empty()).then(|| cf_buf.trim().to_string());
                                changed = true;
                            }
                        },
                    );

                    ui.add_space(8.0);
                    gaming_card_3d(
                        ui,
                        "settings_updater_card",
                        false,
                        ACCENT_CYAN,
                        Margin::same(12),
                        |ui| {
                            let card_w = ui.available_width();
                            ui.set_width(card_w);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(app.i18n.tr(
                                        "Cập nhật Tự động",
                                        "Automatic Updates",
                                    ))
                                    .size(14.5)
                                    .strong(),
                                );
                                badge(
                                    ui,
                                    &format!("v{}", env!("CARGO_PKG_VERSION")),
                                    ACCENT_BLUE,
                                );
                                if let Some(ref rel) = app.updater.available {
                                    ui.label(RichText::new("→").size(12.5).strong());
                                    badge(ui, &rel.tag_name, ACCENT_EMERALD);
                                }
                            });

                            let mandatory_update_active = app.has_mandatory_launcher_update();
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                let auto_upd_lbl = app
                                    .i18n
                                    .tr("Tự kiểm tra khi mở", "Check on startup")
                                    .to_string();
                                ui.add_enabled_ui(!mandatory_update_active, |ui| {
                                    changed |= crate::views::wrapped_checkbox(
                                        ui,
                                        &mut app.settings.auto_check_updates,
                                        auto_upd_lbl,
                                    )
                                    .changed();
                                });
                                let auto_dl_lbl = app
                                    .i18n
                                    .tr(
                                        "Tự động tải khi có bản mới",
                                        "Auto-download new updates",
                                    )
                                    .to_string();
                                changed |= crate::views::wrapped_checkbox(
                                    ui,
                                    &mut app.settings.auto_download_updates,
                                    auto_dl_lbl,
                                )
                                .changed();
                                #[cfg(not(target_os = "android"))]
                                {
                                    let auto_apply_lbl = app
                                        .i18n
                                        .tr(
                                            "Tự động cài & khởi động lại khi rảnh",
                                            "Auto-install & restart when idle",
                                        )
                                        .to_string();
                                    changed |= crate::views::wrapped_checkbox(
                                        ui,
                                        &mut app.settings.auto_apply_updates,
                                        auto_apply_lbl,
                                    )
                                    .changed();
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if app.updater.checking {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new(app.i18n.tr(
                                            "Đang kiểm tra bản cập nhật mới...",
                                            "Checking for updates...",
                                        ))
                                        .size(12.0)
                                        .weak(),
                                    );
                                } else if secondary_icon_button(
                                    ui,
                                    VectorIcon::Search,
                                    app.i18n.tr("Kiểm tra bản cập nhật mới", "Check for Updates"),
                                )
                                .clicked()
                                {
                                    app.check_app_updates();
                                }
                            });

                            if let Some(ref st) = app.updater.status_line {
                                if !app.updater.checking {
                                    ui.add_space(4.0);
                                    let st_col = if app.updater.last_error {
                                        ACCENT_RED
                                    } else if app.updater.downloaded_file.is_some()
                                        || app.updater.available.is_some()
                                    {
                                        ACCENT_EMERALD
                                    } else {
                                        ui.visuals().weak_text_color()
                                    };
                                    crate::views::bounded_wrap_label(
                                        ui,
                                        RichText::new(st).size(12.0).color(st_col),
                                        card_w,
                                    );
                                }
                            }

                            if let Some(rel) = app.updater.available.clone() {
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    badge(ui, &rel.tag_name, ACCENT_EMERALD);
                                    if rel.asset_size > 0 {
                                        badge(ui, &format_bytes(rel.asset_size), ACCENT_CYAN);
                                    }
                                });

                                if app.updater.downloading {
                                    let task_prog =
                                        app.active_tasks.get("app-update").map(|t| &t.progress);
                                    let pct = task_prog.map(|p| p.percent).unwrap_or(0.0);
                                    ui.add_space(6.0);
                                    paint_glowing_progress_bar(
                                        ui,
                                        (pct / 100.0).clamp(0.0, 1.0),
                                        (card_w - 4.0).max(96.0),
                                        12.0,
                                    );
                                    let detail = if let Some(prog) = task_prog {
                                        if prog.total_bytes > 0 {
                                            format!(
                                                "{:.0}% • {} / {} • {}/s",
                                                pct.clamp(0.0, 100.0),
                                                format_bytes(prog.downloaded_bytes),
                                                format_bytes(prog.total_bytes),
                                                format_bytes(prog.bytes_per_sec)
                                            )
                                        } else {
                                            format!(
                                                "{:.0}% • {}/s",
                                                pct.clamp(0.0, 100.0),
                                                format_bytes(prog.bytes_per_sec)
                                            )
                                        }
                                    } else {
                                        app.i18n
                                            .tr("Đang kết nối tải xuống...", "Connecting...")
                                            .to_string()
                                    };
                                    ui.add_space(2.0);
                                    crate::views::bounded_wrap_label(
                                        ui,
                                        RichText::new(detail).size(11.5).weak(),
                                        card_w,
                                    );
                                }

                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if app.updater.applying {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new(app.i18n.tr(
                                                "Đang tiến hành cài đặt...",
                                                "Installing update...",
                                            ))
                                            .size(12.2)
                                            .strong()
                                            .color(ACCENT_EMERALD),
                                        );
                                    } else if app.updater.downloading {
                                        if danger_icon_button(
                                            ui,
                                            VectorIcon::Close,
                                            app.i18n.t("common.cancel"),
                                        )
                                        .clicked()
                                        {
                                            app.cancel_app_update_download();
                                        }
                                    } else if app.updater.downloaded_file.is_some() {
                                        let apply_label = if cfg!(target_os = "android") {
                                            app.i18n.tr("Cài đặt bản cập nhật", "Install Update")
                                        } else {
                                            app.i18n.tr(
                                                "Áp dụng & Khởi động lại ngay",
                                                "Apply & Restart Now",
                                            )
                                        };
                                        if primary_icon_button(
                                            ui,
                                            VectorIcon::Sparkles,
                                            apply_label,
                                        )
                                        .clicked()
                                        {
                                            app.apply_verified_app_update();
                                        }
                                    } else if primary_icon_button(
                                        ui,
                                        VectorIcon::Download,
                                        app.i18n.tr("Tải bản cập nhật", "Download Update"),
                                    )
                                    .clicked()
                                    {
                                        app.download_verified_app_update();
                                    }

                                    if secondary_icon_button(
                                        ui,
                                        VectorIcon::ExternalLink,
                                        app.i18n.tr("Xem chi tiết", "Release Notes"),
                                    )
                                    .clicked()
                                    {
                                        if let Err(err) =
                                            crate::dialogs::open_external_url(&rel.html_url)
                                        {
                                            app.push_toast(
                                                crate::state::ToastKind::Error,
                                                err.to_string(),
                                            );
                                        }
                                    }
                                    #[cfg(not(target_os = "android"))]
                                    if app.updater.downloaded_file.is_some()
                                        && secondary_icon_button(
                                            ui,
                                            VectorIcon::Folder,
                                            app.i18n.tr(
                                                "Mở thư mục bản cập nhật",
                                                "Open Update Folder",
                                            ),
                                        )
                                        .clicked()
                                    {
                                        app.open_updates_folder();
                                    }
                                });

                                if !rel.release_notes.is_empty() {
                                    let plain_notes =
                                        crate::updater::format_release_notes_plain(
                                            &rel.release_notes,
                                        );
                                    if !plain_notes.is_empty() {
                                        ui.add_space(6.0);
                                        rpg_slot_well(ui, Margin::symmetric(10, 8), |ui| {
                                                let notes_w = (card_w - 24.0).max(96.0);
                                                ui.set_width(notes_w);
                                                ScrollArea::vertical()
                                                    .id_salt("settings_release_notes_scroll")
                                                    .max_height(130.0)
                                                    .auto_shrink([false, true])
                                                    .show(ui, |ui| {
                                                        crate::views::bounded_wrap_label(
                                                            ui,
                                                            RichText::new(plain_notes)
                                                                .size(11.5)
                                                                .weak(),
                                                            notes_w,
                                                        );
                                                    });
                                            });
                                    }
                                }
                            } else if app.updater.downloaded_file.is_some() {
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if app.updater.applying {
                                        ui.spinner();
                                    } else {
                                        let apply_label = if cfg!(target_os = "android") {
                                            app.i18n.tr("Cài đặt bản cập nhật", "Install Update")
                                        } else {
                                            app.i18n.tr(
                                                "Áp dụng & Khởi động lại ngay",
                                                "Apply & Restart Now",
                                            )
                                        };
                                        if primary_icon_button(
                                            ui,
                                            VectorIcon::Sparkles,
                                            apply_label,
                                        )
                                        .clicked()
                                        {
                                            app.apply_verified_app_update();
                                        }
                                    }
                                });
                            }

                            ui.add_space(4.0);
                            egui::CollapsingHeader::new(
                                RichText::new(app.i18n.tr(
                                    "Nguồn cập nhật (nâng cao)",
                                    "Update source (advanced)",
                                ))
                                .size(11.8)
                                .weak(),
                            )
                            .id_salt("settings_updater_repo_advanced")
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.add_enabled_ui(!app.has_mandatory_launcher_update(), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(app.i18n.tr("Kho GitHub:", "GitHub Repo:"));
                                        let repo_w =
                                            230.0_f32.min((ui.max_rect().width() - 16.0).max(72.0));
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(
                                                    &mut app.settings.github_repo,
                                                )
                                                .desired_width(repo_w),
                                            )
                                            .changed()
                                        {
                                            app.invalidate_updater_state_for_repo_change();
                                            changed = true;
                                        }
                                    });
                                });
                            });
                        },
                    );
                });

            if changed {
                app.settings_slider_dirty = false;
                app.persist_settings();
            }
        });
    app.show_settings_modal &= open;
}

fn render_close_confirm_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let safe_rect = crate::views::safe_content_rect(ctx);
    let modal_w = 420.0_f32.min((safe_rect.width() - 24.0).max(140.0));
    let max_modal_h = (safe_rect.height() - 36.0).max(120.0);
    let room_active = app.has_active_online_room();
    let game_running = !app.instance_supervisor.running_keys().is_empty();
    let server_running = app.servers.server_states.values().any(|s| {
        matches!(
            s,
            thk_server::ServerRuntimeState::Starting
                | thk_server::ServerRuntimeState::Online
                | thk_server::ServerRuntimeState::Stopping
        )
    });
    let blocking_active = room_active || game_running || server_running;
    egui::Modal::new(egui::Id::unique("thk_close_confirm_modal")).show_rpg(ctx, |ui| {
        ui.set_width(modal_w);
        ScrollArea::vertical()
            .id_salt("close_confirm_modal_scroll")
            .max_height(max_modal_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(modal_w);
                ui.heading(
                    RichText::new(app.i18n.t("settings.close_ask_title"))
                        .size(17.5)
                        .strong(),
                );
                ui.add_space(4.0);
                ui.label(app.i18n.t("settings.close_ask_desc"));
                if blocking_active {
                    ui.add_space(6.0);
                    let warn_text = if room_active {
                        app.i18n.tr(
                            "Cảnh báo: Đang có Phòng Online hoạt động. Thoát hoàn toàn sẽ ngắt kết nối cổng phòng và đá người chơi ra khỏi phiên hiện tại — hãy thu xuống khay hệ thống để giữ phòng chạy nền.",
                            "Warning: An Online Room is currently active. Quitting completely will terminate the room tunnel and disconnect players — minimize to tray to keep it running.",
                        )
                    } else if server_running {
                        app.i18n.tr(
                            "Cảnh báo: Đang có Máy chủ cục bộ hoạt động. Thoát hoàn toàn sẽ dừng máy chủ — hãy thu xuống khay hệ thống để tiếp tục chạy nền.",
                            "Warning: A local server is currently running. Quitting will stop the server — minimize to tray to keep it running.",
                        )
                    } else {
                        app.i18n.tr(
                            "Cảnh báo: Minecraft đang chạy. Thoát hoàn toàn sẽ kết thúc phiên game hiện tại — hãy thu xuống khay hệ thống để giữ game hoạt động.",
                            "Warning: Minecraft is currently running. Quitting will close the active session — minimize to tray to keep it running.",
                        )
                    };
                    ui.label(RichText::new(warn_text).color(ACCENT_AMBER).strong());
                }
                ui.add_space(8.0);
                if app.has_system_tray && !blocking_active {
                    crate::views::wrapped_checkbox(
                        ui,
                        &mut app.remember_close_choice,
                        app.i18n.t("settings.remember_choice"),
                    );
                    ui.add_space(10.0);
                }

                ui.horizontal_wrapped(|ui| {
                    if app.has_system_tray
                        && primary_icon_button(
                            ui,
                            VectorIcon::Minimize,
                            app.i18n.t("settings.close_tray"),
                        )
                        .clicked()
                    {
                        if app.remember_close_choice && !blocking_active {
                            app.settings.close_behavior = CloseBehavior::MinimizeToTray;
                            app.persist_settings();
                        }
                        app.show_close_confirm_modal = false;
                        app.is_hidden_to_tray = true;
                        app.pause_music_for_background();
                        app.pending_memory_trim = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        ctx.request_repaint();
                    }

                    if danger_icon_button(
                        ui,
                        VectorIcon::PowerExit,
                        app.i18n.t("settings.close_quit"),
                    )
                    .clicked()
                    {
                        if app.remember_close_choice && !blocking_active {
                            app.settings.close_behavior = CloseBehavior::Quit;
                            app.persist_settings();
                        }
                        app.show_close_confirm_modal = false;
                        app.allow_immediate_quit = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }

                    if secondary_button(ui, app.i18n.t("common.cancel")).clicked() {
                        app.show_close_confirm_modal = false;
                    }
                });
            });
    });
}

fn render_server_regen_room_confirm_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let Some(ref target_srv_id) = app.servers.confirm_regen_room_server_id else {
        return;
    };
    let srv_name = app
        .servers
        .servers
        .iter()
        .find(|s| &s.id == target_srv_id)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let modal_w = 420.0_f32.min((safe_rect.width() - 24.0).max(140.0));
    let max_modal_h = (safe_rect.height() - 36.0).max(120.0);
    let mut confirm = false;
    let mut cancel = false;

    egui::Modal::new(egui::Id::unique("thk_confirm_regen_room_modal")).show_rpg(ctx, |ui| {
        ui.set_width(modal_w);
        ScrollArea::vertical()
            .id_salt("confirm_regen_room_scroll")
            .max_height(max_modal_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(modal_w);
                ui.heading(
                    RichText::new(app.i18n.tr(
                        "Xác nhận đổi Mã Phòng cố định?",
                        "Rotate Permanent Room Code?",
                    ))
                    .size(17.0)
                    .strong(),
                );
                ui.add_space(6.0);
                ui.label(if app.settings.language == Language::Vi {
                    format!(
                        "Máy chủ '{srv_name}' sẽ được cấp Mã Phòng cố định hoàn toàn mới. Mã cũ sẽ ngừng hoạt động vĩnh viễn và bạn bè cần dán mã mới để kết nối."
                    )
                } else {
                    format!(
                        "Server '{srv_name}' will receive a brand-new permanent Room Code. The old code will stop working permanently and friends will need the new code."
                    )
                });
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if danger_icon_button(
                        ui,
                        VectorIcon::KeyRotate,
                        app.i18n.tr("Xác nhận đổi mã", "Confirm Rotate"),
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                    if secondary_button(ui, app.i18n.t("common.cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
    });

    if confirm {
        if let Some(target_id) = app.servers.confirm_regen_room_server_id.take() {
            app.click_sfx();
            app.regenerate_server_room_code(&target_id);
        }
    } else if cancel {
        app.servers.confirm_regen_room_server_id = None;
    }
}

fn render_server_eula_confirm_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let Some((ref srv_id, _)) = app.pending_eula_server_id else {
        return;
    };
    let srv_info = app
        .servers
        .servers
        .iter()
        .find(|s| &s.id == srv_id)
        .map(|s| (s.name.clone(), s.server_dir.display().to_string()));
    let Some((srv_name, srv_dir_str)) = srv_info else {
        app.pending_eula_server_id = None;
        return;
    };

    let safe_rect = crate::views::safe_content_rect(ctx);
    let modal_w = 470.0_f32.min((safe_rect.width() - 24.0).max(140.0));
    let max_modal_h = (safe_rect.height() - 36.0).max(120.0);
    egui::Modal::new(egui::Id::unique("thk_server_eula_confirm_modal")).show_rpg(ctx, |ui| {
        ui.set_width(modal_w);
        ScrollArea::vertical()
            .id_salt("server_eula_confirm_modal_scroll")
            .max_height(max_modal_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(modal_w);
                ui.horizontal(|ui| {
                    paint_icon_3d(ui, 38.0, Icon3dKind::EulaScroll, true);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(app.i18n.tr(
                                "Xác nhận Điều khoản Minecraft EULA",
                                "Accept Minecraft Server EULA",
                            ))
                            .size(16.5)
                            .strong(),
                        );
                        ui.label(
                            RichText::new(format!("{srv_name} • {srv_dir_str}"))
                                .size(11.5)
                                .weak(),
                        );
                    });
                });
                ui.add_space(8.0);
                ui.label(app.i18n.tr(
                    "Trước khi khởi chạy Dedicated Server, Mojang yêu cầu bạn đọc và đồng ý tường minh với Thỏa thuận Người dùng Cuối của Minecraft (Minecraft EULA). Khi xác nhận, trình khởi chạy sẽ ghi eula=true vào tệp eula.txt của máy chủ này.",
                    "Before starting a local Dedicated Server, Mojang requires explicit acceptance of the Minecraft End User License Agreement (EULA). Confirming will write eula=true into this server's eula.txt.",
                ));
                ui.add_space(6.0);
                ui.hyperlink_to(
                    "https://www.minecraft.net/eula",
                    "https://www.minecraft.net/eula",
                );
                ui.add_space(12.0);

                ui.horizontal_wrapped(|ui| {
                    if primary_icon_button(
                        ui,
                        VectorIcon::CheckCircle,
                        app.i18n
                            .tr("Tôi đồng ý EULA & Khởi động", "Accept EULA & Start"),
                    )
                    .clicked()
                    {
                        app.click_sfx();
                        app.confirm_server_eula_and_start();
                    }
                    if secondary_button(ui, app.i18n.t("common.cancel")).clicked() {
                        app.click_sfx();
                        app.pending_eula_server_id = None;
                    }
                });
            });
    });
}

fn render_delete_confirm_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let Some(modal_snap) = app.pending_delete_modal.clone() else {
        return;
    };

    let heading_txt = app
        .i18n
        .tr("Xác nhận thao tác xóa", "Confirm Deletion")
        .to_string();
    let disk_chk_lbl = app
        .i18n
        .tr(
            "Đồng thời xóa vĩnh viễn toàn bộ thư mục dữ liệu trên ổ đĩa",
            "Also permanently delete the entire data folder from disk",
        )
        .to_string();
    let custom_warn_lbl = app
        .i18n
        .tr(
            "Thư mục này là đường dẫn tuỳ chỉnh bên ngoài vùng quản lý mặc định. Hãy kiểm tra kỹ trước khi bật xóa trên ổ đĩa.",
            "This uses a custom external directory path. Verify carefully before enabling disk deletion.",
        )
        .to_string();
    let confirm_lbl = app.i18n.tr("Xác nhận xóa", "Confirm Delete").to_string();
    let cancel_lbl = app.i18n.t("common.cancel").to_string();
    let lang = app.settings.language;

    let mut delete_on_disk = modal_snap.delete_files_on_disk;
    let mut do_confirm = false;
    let mut do_cancel = false;

    let safe_rect = crate::views::safe_content_rect(ctx);
    let modal_w = 480.0_f32.min((safe_rect.width() - 24.0).max(140.0));
    let max_modal_h = (safe_rect.height() - 36.0).max(120.0);
    egui::Modal::new(egui::Id::unique("thk_delete_confirm_modal")).show_rpg(ctx, |ui| {
        ui.set_width(modal_w);
        ScrollArea::vertical()
            .id_salt("delete_confirm_modal_scroll")
            .max_height(max_modal_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(modal_w);
                ui.heading(RichText::new(&heading_txt).size(17.0).strong().color(ACCENT_RED));
                ui.add_space(6.0);

                match &modal_snap.target {
                    DeleteTarget::Profile {
                        name,
                        instance_path,
                        is_custom_path,
                        ..
                    } => {
                        let desc = if lang == Language::Vi {
                            format!("Bạn sắp xóa Profile '{name}'.")
                        } else {
                            format!("You are about to delete profile '{name}'.")
                        };
                        ui.label(RichText::new(desc).strong());
                        ui.label(
                            RichText::new(instance_path.display().to_string())
                                .size(11.5)
                                .weak(),
                        );
                        ui.add_space(8.0);
                        crate::views::wrapped_checkbox(ui, &mut delete_on_disk, &disk_chk_lbl);
                        if *is_custom_path {
                            ui.label(RichText::new(&custom_warn_lbl).size(11.5).color(ACCENT_AMBER));
                        }
                    }
                    DeleteTarget::Server {
                        name,
                        server_dir,
                        is_custom_dir,
                        ..
                    } => {
                        let desc = if lang == Language::Vi {
                            format!("Bạn sắp xóa máy chủ cục bộ '{name}'.")
                        } else {
                            format!("You are about to delete local server '{name}'.")
                        };
                        ui.label(RichText::new(desc).strong());
                        ui.label(
                            RichText::new(server_dir.display().to_string())
                                .size(11.5)
                                .weak(),
                        );
                        ui.add_space(8.0);
                        crate::views::wrapped_checkbox(ui, &mut delete_on_disk, &disk_chk_lbl);
                        if *is_custom_dir {
                            ui.label(RichText::new(&custom_warn_lbl).size(11.5).color(ACCENT_AMBER));
                        }
                    }
                    DeleteTarget::World { folder_name, .. } => {
                        let desc = if lang == Language::Vi {
                            format!(
                                "Xóa vĩnh viễn thế giới chơi đơn '{folder_name}'? Dữ liệu bản đồ trong saves/{folder_name} sẽ không thể khôi phục."
                            )
                        } else {
                            format!(
                                "Permanently delete singleplayer world '{folder_name}'? World data inside saves/{folder_name} cannot be recovered."
                            )
                        };
                        ui.label(desc);
                    }
                    DeleteTarget::ProfileFiles { targets, .. }
                    | DeleteTarget::ServerFiles { targets, .. } => {
                        let desc = if lang == Language::Vi {
                            format!(
                                "Xóa vĩnh viễn {} tệp / thư mục đã chọn khỏi ổ đĩa?",
                                targets.len()
                            )
                        } else {
                            format!(
                                "Permanently delete {} selected file(s) / folder(s) from disk?",
                                targets.len()
                            )
                        };
                        ui.label(RichText::new(desc).strong());
                        ui.add_space(4.0);
                        for rel in targets.iter().take(5) {
                            ui.label(RichText::new(format!("• {rel}")).size(11.5).weak());
                        }
                        if targets.len() > 5 {
                            ui.label(
                                RichText::new(format!("… +{}", targets.len() - 5))
                                    .size(11.5)
                                    .weak(),
                            );
                        }
                    }
                }

                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    if danger_icon_button(ui, VectorIcon::Trash, &confirm_lbl).clicked() {
                        do_confirm = true;
                    }
                    if secondary_button(ui, &cancel_lbl).clicked() {
                        do_cancel = true;
                    }
                });
            });
    });

    if let Some(m) = app.pending_delete_modal.as_mut() {
        m.delete_files_on_disk = delete_on_disk;
    }
    if do_confirm {
        app.click_sfx();
        app.confirm_pending_delete();
    } else if do_cancel {
        app.click_sfx();
        app.pending_delete_modal = None;
    }
}

fn render_disk_pack_import_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let Some(snap) = app.disk_pack_modal.clone() else {
        return;
    };

    let title = app
        .i18n
        .tr(
            "Nhập Gói Modpack từ Ổ Đĩa (.mrpack / .zip)",
            "Import Modpack Archive (.mrpack / .zip)",
        )
        .to_string();
    let lbl_name = app
        .i18n
        .tr("Tên Profile mới:", "New Profile Name:")
        .to_string();
    let lbl_ram = app.i18n.tr("Phân bổ RAM:", "Allocated RAM:").to_string();
    let lbl_dir = app
        .i18n
        .tr("Thư mục lưu trữ Instance:", "Instance Folder:")
        .to_string();
    let default_dir_lbl = app
        .i18n
        .tr("Mặc định (instances/)", "Default (instances/)")
        .to_string();
    let pick_dir_lbl = app
        .i18n
        .tr("Chọn thư mục...", "Choose Folder...")
        .to_string();
    let reset_dir_lbl = app.i18n.tr("Mặc định", "Reset").to_string();
    let install_lbl = app
        .i18n
        .tr("Bắt đầu Nhập & Cài đặt", "Import & Install")
        .to_string();
    let minimize_lbl = app
        .i18n
        .tr("Chạy nền (Thu nhỏ)", "Run in Background")
        .to_string();
    let cancel_install_lbl = app.i18n.tr("Hủy cài đặt", "Cancel Install").to_string();
    let close_lbl = app.i18n.t("common.cancel").to_string();
    let task_prog = app
        .active_tasks
        .get("disk-pack-import")
        .map(|t| t.progress.clone());

    let mut profile_name = snap.profile_name.clone();
    let mut ram_mb = snap.ram_mb;
    let mut java_mode = app.settings.java_runtime_mode;
    let mut java_mode_changed = false;
    let mut clear_custom_dir = false;
    let mut ask_pick_dir = false;
    let mut trigger_start = false;
    let mut trigger_minimize = false;
    let mut trigger_cancel = false;
    let mut trigger_close = false;

    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(540.0, 440.0));
    egui::Window::new(&title)
        .id(egui::Id::unique("thk_disk_pack_import_modal"))
        .default_rect(init_rect)
        .min_size(vec2(300.0, 270.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .order(Order::Foreground)
        .show_rpg(ctx, |ui| {
            ui.set_width(ui.available_width());
            egui::Panel::bottom("disk_pack_import_footer")
                .resizable(false)
                .frame(Frame::NONE.inner_margin(Margin {
                    left: 0,
                    right: 0,
                    top: 8,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if snap.installing {
                            if secondary_icon_button(ui, VectorIcon::Minimize, &minimize_lbl)
                                .clicked()
                            {
                                trigger_minimize = true;
                            }
                            if danger_icon_button(ui, VectorIcon::Close, &cancel_install_lbl)
                                .clicked()
                            {
                                trigger_cancel = true;
                            }
                        } else {
                            if primary_icon_button(ui, VectorIcon::ImportPack, &install_lbl)
                                .clicked()
                            {
                                trigger_start = true;
                            }
                            if secondary_button(ui, &close_lbl).clicked() {
                                trigger_close = true;
                            }
                        }
                    });
                });

            let scroll_w = ui.available_width();
            ScrollArea::vertical()
                .id_salt("disk_pack_import_body_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    ui.horizontal(|ui| {
                        paint_icon_3d(ui, 38.0, Icon3dKind::ArchiveImport, true);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&title).size(16.5).strong());
                            let fname = snap
                                .archive_path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy();
                            ui.label(RichText::new(fname.to_string()).size(11.5).weak());
                        });
                    });
                    ui.add_space(8.0);

                    ui.horizontal_wrapped(|ui| {
                        badge(ui, &snap.format_label, ACCENT_CYAN);
                        badge(
                            ui,
                            &format!("MC {}", snap.detected_mc_version),
                            ACCENT_EMERALD,
                        );
                        badge(ui, snap.detected_loader.display_name(), ACCENT_VIOLET);
                        badge(
                            ui,
                            &format!("{} files", snap.detected_file_count),
                            ACCENT_BLUE,
                        );
                    });
                    ui.add_space(8.0);

                    ui.add_enabled_ui(!snap.installing, |ui| {
                        ui.label(RichText::new(&lbl_name).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut profile_name)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);

                        let max_client_ram = thk_core::detect_host_total_ram_mb()
                            .map(thk_core::safe_max_client_ram_mb)
                            .unwrap_or(16384)
                            .clamp(2048, 32768);
                        ram_mb = ram_mb.min(max_client_ram);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&lbl_ram).strong());
                            ui.add(
                                egui::Slider::new(&mut ram_mb, 2048..=max_client_ram)
                                    .step_by(512.0)
                                    .suffix(" MB"),
                            );
                        });
                        ui.add_space(4.0);

                        if java_runtime_mode_selector(
                            ui,
                            &app.i18n,
                            &mut java_mode,
                            Some(&snap.detected_mc_version),
                        ) {
                            java_mode_changed = true;
                        }
                        ui.add_space(4.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&lbl_dir).strong());
                            let dir_txt = snap
                                .custom_dir
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| default_dir_lbl.clone());
                            ui.label(RichText::new(dir_txt).size(11.5).weak());
                            if secondary_icon_button(ui, VectorIcon::Folder, &pick_dir_lbl)
                                .clicked()
                            {
                                ask_pick_dir = true;
                            }
                            if snap.custom_dir.is_some()
                                && secondary_icon_button(ui, VectorIcon::Reset, &reset_dir_lbl)
                                    .clicked()
                            {
                                clear_custom_dir = true;
                            }
                        });
                    });

                    if let Some(ref err) = snap.error_msg {
                        ui.add_space(8.0);
                        ui.label(RichText::new(err).size(12.0).color(ACCENT_RED));
                    }

                    if snap.installing {
                        ui.add_space(10.0);
                        if let Some(prog) = task_prog {
                            let frac = (prog.percent / 100.0).clamp(0.0, 1.0);
                            paint_glowing_progress_bar(ui, frac, ui.available_width(), 18.0);
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                badge(ui, &prog.phase, ACCENT_CYAN);
                                ui.label(
                                    RichText::new(format!(
                                        "{} ({}/{})",
                                        prog.message, prog.completed_files, prog.total_files
                                    ))
                                    .size(11.8),
                                );
                            });
                        } else {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(app.i18n.tr(
                                    "Đang giải nén và kiểm tra gói Modpack...",
                                    "Extracting and verifying Modpack archive...",
                                ));
                            });
                        }
                    }
                });
        });

    if let Some(m) = app.disk_pack_modal.as_mut() {
        if !m.installing {
            m.profile_name = profile_name;
            m.ram_mb = ram_mb;
            if clear_custom_dir {
                m.custom_dir = None;
            }
        }
        if trigger_minimize {
            m.minimized = true;
        }
    }
    if java_mode_changed {
        app.settings.java_runtime_mode = java_mode;
        app.click_sfx();
        app.persist_settings();
    }
    if ask_pick_dir {
        app.click_sfx();
        app.pick_disk_pack_custom_dir();
    }
    if trigger_start {
        app.click_sfx();
        app.start_disk_modpack_import();
    } else if trigger_cancel {
        app.click_sfx();
        app.cancel_disk_pack_import();
    } else if trigger_close {
        app.click_sfx();
        app.disk_pack_modal = None;
    }
}

fn collect_optimization_icon_textures(
    app: &mut LauncherAppState,
    is_server: bool,
) -> Vec<Option<egui::TextureHandle>> {
    let icon_urls: Vec<Option<String>> = if is_server {
        &app.servers.new_draft.optimizations.suggestions
    } else {
        &app.home.new_draft.optimizations.suggestions
    }
    .iter()
    .map(|item| {
        item.project_summary
            .as_ref()
            .and_then(|s| s.icon_url.clone())
    })
    .collect();
    icon_urls
        .into_iter()
        .map(|url| url.and_then(|u| app.request_modpack_texture(&u, 64)))
        .collect()
}

struct OptimizationPanelConfig<'a> {
    id_salt: &'static str,
    mc_version: &'a str,
    supports_optimizations: bool,
    show_kind_badge: bool,
    empty_unsupported_vi: &'a str,
    empty_unsupported_en: &'a str,
}

fn render_optimization_suggestions_panel(
    ui: &mut egui::Ui,
    i18n: &I18n,
    cfg: OptimizationPanelConfig<'_>,
    draft: &mut OptimizationSuggestionDraft,
    icon_textures: &[Option<egui::TextureHandle>],
) -> bool {
    if !cfg.supports_optimizations {
        bounded_wrap_label(
            ui,
            RichText::new(i18n.tr(cfg.empty_unsupported_vi, cfg.empty_unsupported_en))
                .size(11.5)
                .weak(),
            ui.available_width(),
        );
        return false;
    }
    let mc_ver = cfg.mc_version.trim();
    if mc_ver.is_empty() {
        bounded_wrap_label(
            ui,
            RichText::new(i18n.tr(
                "Nhập phiên bản Minecraft để xem gợi ý tối ưu.",
                "Enter a Minecraft version to view optimization suggestions.",
            ))
            .size(11.5)
            .weak(),
            ui.available_width(),
        );
        return false;
    }

    gaming_card_3d(
        ui,
        cfg.id_salt,
        false,
        ACCENT_EMERALD,
        Margin::symmetric(10, 8),
        |ui| {
            ui.set_width(ui.available_width());
            let dark = ui.visuals().dark_mode;
            let mut refresh_clicked = false;

            ui.horizontal_wrapped(|ui| {
                let title = if i18n.language() == Language::Vi {
                    format!("Đề xuất tối ưu (MC {mc_ver})")
                } else {
                    format!("Optimization Suggestions (MC {mc_ver})")
                };
                ui.label(RichText::new(title).strong().size(13.0));
                if !draft.suggestions.is_empty() {
                    let compatible_count = draft
                        .suggestions
                        .iter()
                        .filter(|s| s.compatible_version.is_some())
                        .count();
                    let selected_count = draft
                        .suggestions
                        .iter()
                        .filter(|s| {
                            s.compatible_version.is_some()
                                && draft.selected_ids.contains(&s.project_id)
                        })
                        .count();
                    badge(
                        ui,
                        &format!("{selected_count}/{compatible_count}"),
                        ACCENT_EMERALD,
                    );
                }
                if draft.loading && !draft.suggestions.is_empty() {
                    ui.spinner();
                }
                ui.add_enabled_ui(!draft.loading, |ui| {
                    if secondary_icon_button(ui, VectorIcon::Refresh, i18n.tr("Làm mới", "Refresh"))
                        .clicked()
                    {
                        refresh_clicked = true;
                    }
                });
            });

            if !draft.suggestions.is_empty() {
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(ui, i18n.tr("Mặc định", "Recommended")).clicked() {
                        draft.select_recommended();
                    }
                    if secondary_button(ui, i18n.tr("Chọn tất cả", "All")).clicked() {
                        draft.select_all_compatible();
                    }
                    if secondary_button(ui, i18n.tr("Bỏ chọn", "None")).clicked() {
                        draft.select_none();
                    }
                });
            }

            if draft.loading && draft.suggestions.is_empty() {
                ui.add_space(4.0);
                let loading_text = if i18n.language() == Language::Vi {
                    format!("Đang tìm phiên bản tương thích cho MC {mc_ver}...")
                } else {
                    format!("Finding compatible builds for MC {mc_ver}...")
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    bounded_wrap_label(
                        ui,
                        RichText::new(loading_text).size(12.0).weak(),
                        ui.available_width(),
                    );
                });
            }

            if let Some(err) = &draft.error {
                ui.add_space(4.0);
                bounded_wrap_label(
                    ui,
                    RichText::new(err)
                        .size(11.5)
                        .color(readable_accent_ink(ACCENT_RED, dark)),
                    ui.available_width(),
                );
                ui.add_space(2.0);
                if secondary_button(ui, i18n.tr("Thử lại", "Retry")).clicked() {
                    refresh_clicked = true;
                }
            }

            if !draft.suggestions.is_empty() {
                let mut toggles: Vec<(String, bool)> = Vec::new();
                for (idx, item) in draft.suggestions.iter().enumerate() {
                    ui.add_space(4.0);
                    let compatible = item.compatible_version.is_some();
                    let mut checked = compatible && draft.selected_ids.contains(&item.project_id);
                    let tex_opt = icon_textures.get(idx).and_then(|t| t.as_ref());
                    let icon_accent = if !compatible || item.error.is_some() {
                        ACCENT_AMBER
                    } else if checked {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_CYAN
                    };

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        paint_pack_thumbnail(ui, tex_opt, 28.0, icon_accent, checked && compatible);
                        let content_w = ui.available_width().max(36.0);
                        ui.vertical(|ui| {
                            ui.set_width(content_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.add_enabled_ui(compatible, |ui| {
                                    if crate::views::wrapped_checkbox(ui, &mut checked, &item.title)
                                        .changed()
                                    {
                                        toggles.push((item.project_id.clone(), checked));
                                    }
                                });
                                if let Some(ver) = &item.compatible_version {
                                    badge(ui, &ver.canonical_version_label(), ACCENT_CYAN);
                                    if ver.release_channel.eq_ignore_ascii_case("beta") {
                                        badge(ui, "Beta", ACCENT_AMBER);
                                    } else if ver.release_channel.eq_ignore_ascii_case("alpha") {
                                        badge(ui, "Alpha", ACCENT_AMBER);
                                    }
                                } else if item.error.is_some() {
                                    badge(
                                        ui,
                                        i18n.tr("Không thể kiểm tra", "Unavailable"),
                                        ACCENT_RED,
                                    );
                                } else {
                                    let unavail = if i18n.language() == Language::Vi {
                                        format!("Chưa có cho MC {mc_ver}")
                                    } else {
                                        format!("No build for MC {mc_ver}")
                                    };
                                    badge(ui, &unavail, ACCENT_AMBER);
                                }
                                if cfg.show_kind_badge {
                                    badge(
                                        ui,
                                        if item.content_kind == ContentKind::Plugin {
                                            "plugins/"
                                        } else {
                                            "mods/"
                                        },
                                        ACCENT_BLUE,
                                    );
                                }
                            });

                            let summary = if i18n.language() == Language::Vi {
                                &item.summary_vi
                            } else {
                                &item.summary_en
                            };
                            bounded_wrap_label(
                                ui,
                                RichText::new(summary).size(11.0).weak(),
                                ui.available_width(),
                            );
                            if let Some(item_err) = &item.error {
                                bounded_wrap_label(
                                    ui,
                                    RichText::new(item_err)
                                        .size(10.5)
                                        .color(readable_accent_ink(ACCENT_RED, dark)),
                                    ui.available_width(),
                                );
                            }
                        });
                    });
                }
                for (project_id, checked) in toggles {
                    draft.set_checked(&project_id, checked);
                }
            } else if !draft.loading && draft.error.is_none() {
                ui.add_space(4.0);
                bounded_wrap_label(
                    ui,
                    RichText::new(i18n.tr("Chưa có đề xuất nào.", "No suggestions loaded."))
                        .size(11.5)
                        .weak(),
                    ui.available_width(),
                );
            }

            refresh_clicked
        },
    )
    .0
}

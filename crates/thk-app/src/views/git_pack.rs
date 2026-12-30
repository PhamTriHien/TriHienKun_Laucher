use crate::fx3d::{
    gaming_card_3d, paint_glowing_progress_bar, paint_icon_3d, sliding_pill_tabs, Icon3dKind,
    RpgModalExt, VectorIcon,
};
use crate::state::{LauncherAppState, ModpackInstallTarget};
use crate::theme::{
    readable_accent_ink, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_RED,
    ACCENT_VIOLET,
};
use crate::views::{
    badge, bounded_wrap_label, centered_window_rect, danger_icon_button, format_bytes,
    java_runtime_mode_selector, primary_icon_button, secondary_button, secondary_icon_button,
    wrapped_checkbox,
};
use egui::{vec2, Frame, Margin, Order, RichText, ScrollArea};
use thk_mods::{
    manifest_side_counts, GitModpackTargetSide, DEFAULT_GIT_MODPACK_BRANCH,
    DEFAULT_GIT_MODPACK_REPO,
};

pub(crate) fn render_git_pack_update_banner(
    app: &mut LauncherAppState,
    ui: &mut egui::Ui,
    is_server: bool,
    target_id: &str,
    binding: &thk_mods::GitModpackBinding,
    id_salt: &str,
    bottom_space: f32,
) {
    let target_key = if is_server {
        format!("server:{target_id}")
    } else {
        format!("profile:{target_id}")
    };
    let Some(update) = app.git_pack_updates.get(&target_key).cloned() else {
        return;
    };
    if !update.has_updates {
        return;
    }

    let dark = ui.visuals().dark_mode;
    let syncing_this = app.git_pack_syncing_id.as_deref() == Some(target_key.as_str());
    let delta_total =
        update.added_files + update.updated_files + update.removed_files + update.updated_archives;

    gaming_card_3d(ui, id_salt, false, ACCENT_AMBER, Margin::same(12), |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                let heading_vi = format!(
                    "Có bản cập nhật Modpack ({}) — {} → {}",
                    binding.pack_name, update.current_wave, update.remote_wave
                );
                let heading_en = format!(
                    "Modpack Update Available ({}) — {} → {}",
                    binding.pack_name, update.current_wave, update.remote_wave
                );
                ui.label(
                    RichText::new(app.i18n.tr(&heading_vi, &heading_en))
                        .strong()
                        .size(13.5)
                        .color(readable_accent_ink(ACCENT_AMBER, dark)),
                );
                if delta_total > 0 {
                    let details_vi = format!(
                        "+{} tệp mới · {} cập nhật · -{} gỡ bỏ · {} gói cấu hình",
                        update.added_files,
                        update.updated_files,
                        update.removed_files,
                        update.updated_archives
                    );
                    let details_en = format!(
                        "+{} added · {} updated · -{} removed · {} bundle(s)",
                        update.added_files,
                        update.updated_files,
                        update.removed_files,
                        update.updated_archives
                    );
                    ui.label(
                        RichText::new(app.i18n.tr(&details_vi, &details_en))
                            .size(12.0)
                            .weak(),
                    );
                }
            });

            ui.add_enabled_ui(!syncing_this && app.git_pack_syncing_id.is_none(), |ui| {
                let lbl = if syncing_this {
                    app.i18n.tr("Đang cập nhật...", "Updating...")
                } else {
                    app.i18n.tr("Cập nhật ngay", "Update Now")
                };
                if primary_icon_button(ui, VectorIcon::GitBranch, lbl).clicked() {
                    app.click_sfx();
                    if is_server {
                        app.start_git_pack_sync_for_server(target_id.to_string());
                    } else {
                        app.start_git_pack_sync_for_profile(target_id.to_string());
                    }
                }
            });
        });
    });
    if bottom_space > 0.0 {
        ui.add_space(bottom_space);
    }
}

pub(crate) fn render_git_pack_sync_toolbar(
    app: &mut LauncherAppState,
    ui: &mut egui::Ui,
    is_server: bool,
    target_id: &str,
    binding: &thk_mods::GitModpackBinding,
) {
    let target_key = if is_server {
        format!("server:{target_id}")
    } else {
        format!("profile:{target_id}")
    };
    let syncing_this = app.git_pack_syncing_id.as_deref() == Some(target_key.as_str());
    let checking_this = app.git_pack_checking_keys.contains(&target_key);
    let has_updates = app
        .git_pack_updates
        .get(&target_key)
        .is_some_and(|u| u.has_updates);

    ui.add_enabled_ui(!syncing_this && app.git_pack_syncing_id.is_none(), |ui| {
        let sync_lbl = if syncing_this {
            app.i18n.tr("Đang đồng bộ Git...", "Syncing Git...")
        } else {
            app.i18n.tr("Đồng bộ Git", "Sync Git")
        };
        if primary_icon_button(ui, VectorIcon::GitBranch, sync_lbl).clicked() {
            app.click_sfx();
            if is_server {
                app.start_git_pack_sync_for_server(target_id.to_string());
            } else {
                app.start_git_pack_sync_for_profile(target_id.to_string());
            }
        }
    });
    ui.add_enabled_ui(!checking_this && app.git_pack_syncing_id.is_none(), |ui| {
        let check_lbl = if checking_this {
            app.i18n.tr("Đang kiểm tra...", "Checking...")
        } else {
            app.i18n.tr("Kiểm tra", "Check")
        };
        if secondary_icon_button(ui, VectorIcon::Search, check_lbl).clicked() {
            app.click_sfx();
            app.check_git_pack_update_for(is_server, target_id.to_string(), true);
        }
    });
    badge(ui, &format!("Git: {}", binding.installed_wave), ACCENT_CYAN);
    if has_updates {
        badge(ui, app.i18n.tr("Có bản mới", "Update ready"), ACCENT_AMBER);
    }
}

pub fn render_git_pack_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let Some(snap) = app.git_pack_modal.clone() else {
        return;
    };

    let title = app
        .i18n
        .tr("Clone Modpack từ Git", "Clone Modpack from Git")
        .to_string();
    let lbl_repo = app
        .i18n
        .tr(
            "Kho GitHub hoặc URL Manifest:",
            "GitHub Repo or Manifest URL:",
        )
        .to_string();
    let lbl_branch = app.i18n.tr("Nhánh (Branch):", "Branch:").to_string();
    let preset_lbl = app
        .i18n
        .tr("TriHienKun Modpack", "TriHienKun Modpack")
        .to_string();
    let inspect_lbl = app.i18n.tr("Kiểm tra gói", "Inspect").to_string();
    let client_tab_lbl = app.i18n.tr("Client Profile", "Client Profile").to_string();
    let server_tab_lbl = app
        .i18n
        .tr("Máy chủ (Server)", "Dedicated Server")
        .to_string();
    let lbl_prof_name = app
        .i18n
        .tr("Tên Profile mới:", "New Profile Name:")
        .to_string();
    let lbl_srv_name = app
        .i18n
        .tr("Tên Máy chủ mới:", "New Server Name:")
        .to_string();
    let lbl_ram = app.i18n.tr("Phân bổ RAM:", "Allocated RAM:").to_string();
    let lbl_ram_min = app.i18n.tr("RAM tối thiểu:", "Min RAM:").to_string();
    let lbl_ram_max = app.i18n.tr("RAM tối đa:", "Max RAM:").to_string();
    let lbl_port = app.i18n.tr("Cổng máy chủ:", "Server Port:").to_string();
    let lbl_eula = app
        .i18n
        .tr("Chấp nhận Minecraft EULA", "Accept Minecraft EULA")
        .to_string();
    let lbl_dir = app
        .i18n
        .tr("Thư mục lưu trữ:", "Destination Folder:")
        .to_string();
    let default_dir_lbl = if snap.target == ModpackInstallTarget::DedicatedServer {
        app.i18n
            .tr("Mặc định (servers/)", "Default (servers/)")
            .to_string()
    } else {
        app.i18n
            .tr("Mặc định (instances/)", "Default (instances/)")
            .to_string()
    };
    let pick_dir_lbl = app
        .i18n
        .tr("Chọn thư mục...", "Choose Folder...")
        .to_string();
    let reset_dir_lbl = app.i18n.tr("Mặc định", "Reset").to_string();
    let clone_lbl = if snap.target == ModpackInstallTarget::DedicatedServer {
        app.i18n
            .tr("Clone & Tạo Máy chủ", "Clone & Create Server")
            .to_string()
    } else {
        app.i18n
            .tr("Clone & Cài đặt Profile", "Clone & Install Profile")
            .to_string()
    };
    let minimize_lbl = app
        .i18n
        .tr("Chạy nền (Thu nhỏ)", "Run in Background")
        .to_string();
    let cancel_install_lbl = app.i18n.tr("Hủy tải", "Cancel Clone").to_string();
    let close_lbl = app.i18n.t("common.cancel").to_string();
    let task_prog = app
        .active_tasks
        .get("git-pack-clone")
        .map(|t| t.progress.clone());

    let mut repo_input = snap.repo_input.clone();
    let mut branch_input = snap.branch_input.clone();
    let mut target = snap.target;
    let mut profile_name = snap.profile_name.clone();
    let mut ram_mb = snap.ram_mb;
    let mut server_name = snap.server_name.clone();
    let mut server_port = snap.server_port;
    let mut server_ram_min_mb = snap.server_ram_min_mb;
    let mut server_ram_max_mb = snap.server_ram_max_mb;
    let mut server_accept_eula = snap.server_accept_eula;
    let mut java_mode = app.settings.java_runtime_mode;
    let mut java_mode_changed = false;

    let mut trigger_preset = false;
    let mut trigger_fetch = false;
    let mut ask_pick_dir: Option<bool> = None;
    let mut clear_custom_dir: Option<bool> = None;
    let mut trigger_start = false;
    let mut trigger_minimize = false;
    let mut trigger_cancel = false;
    let mut trigger_close = false;

    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(572.0, 560.0));
    egui::Window::new(&title)
        .id(egui::Id::unique("thk_git_pack_clone_modal"))
        .default_rect(init_rect)
        .min_size(vec2(310.0, 300.0).min(init_rect.size()))
        .collapsible(false)
        .resizable(true)
        .constrain_to(safe_rect)
        .order(Order::Foreground)
        .show_rpg(ctx, |ui| {
            ui.set_width(ui.available_width());
            egui::Panel::bottom("git_pack_clone_footer")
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
                            let can_clone = snap.manifest.is_some() && !snap.fetching;
                            ui.add_enabled_ui(can_clone, |ui| {
                                if primary_icon_button(ui, VectorIcon::GitBranch, &clone_lbl).clicked()
                                {
                                    trigger_start = true;
                                }
                            });
                            if secondary_button(ui, &close_lbl).clicked() {
                                trigger_close = true;
                            }
                        }
                    });
                });

            let scroll_w = ui.available_width();
            ScrollArea::vertical()
                .id_salt("git_pack_clone_body_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    ui.horizontal(|ui| {
                        paint_icon_3d(ui, 38.0, Icon3dKind::GitBranch, true);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&title).size(16.5).strong());
                            ui.label(
                                RichText::new(app.i18n.tr(
                                    "Tải và đồng bộ modpack Client hoặc Server trực tiếp từ nhánh Git",
                                    "Clone and sync Client or Server modpacks directly from a Git branch",
                                ))
                                .size(11.8)
                                .weak(),
                            );
                        });
                    });
                    ui.add_space(8.0);

                    let editable = !snap.installing && !snap.fetching;
                    ui.add_enabled_ui(editable, |ui| {
                        ui.label(RichText::new(&lbl_repo).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut repo_input)
                                .desired_width(f32::INFINITY)
                                .hint_text(DEFAULT_GIT_MODPACK_REPO),
                        );
                        ui.add_space(6.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&lbl_branch).strong());
                            ui.add(
                                egui::TextEdit::singleline(&mut branch_input)
                                    .desired_width(180.0_f32.min((scroll_w - 20.0).max(80.0)))
                                    .hint_text(DEFAULT_GIT_MODPACK_BRANCH),
                            );
                            if secondary_icon_button(ui, VectorIcon::Search, &inspect_lbl)
                                .clicked()
                            {
                                trigger_fetch = true;
                            }
                            if secondary_icon_button(ui, VectorIcon::Sparkles, &preset_lbl)
                                .clicked()
                            {
                                trigger_preset = true;
                            }
                        });
                    });

                    if snap.fetching {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(app.i18n.tr(
                                "Đang đọc thông tin modpack từ nhánh Git...",
                                "Fetching modpack metadata from Git branch...",
                            ));
                        });
                    }

                    if let Some(ref mf) = snap.manifest {
                        ui.add_space(8.0);
                        let target_side = match target {
                            ModpackInstallTarget::ClientProfile => GitModpackTargetSide::Client,
                            ModpackInstallTarget::DedicatedServer => GitModpackTargetSide::Server,
                        };
                        let (mods_count, files_count, total_bytes) =
                            manifest_side_counts(mf, target_side);

                        gaming_card_3d(
                            ui,
                            "git_pack_manifest_summary",
                            false,
                            ACCENT_CYAN,
                            Margin::symmetric(12, 10),
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&mf.name).size(14.5).strong());
                                if !mf.description.trim().is_empty() {
                                    ui.add_space(2.0);
                                    bounded_wrap_label(
                                        ui,
                                        RichText::new(&mf.description).size(11.6).weak(),
                                        ui.available_width().max(64.0),
                                    );
                                }
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    badge(ui, &format!("MC {}", mf.minecraft_version), ACCENT_EMERALD);
                                    let ldr = match mf.loader_version {
                                        Some(ref lv) => format!("{} {lv}", mf.loader),
                                        None => mf.loader.clone(),
                                    };
                                    badge(ui, &ldr, ACCENT_VIOLET);
                                    badge(ui, &mf.wave, ACCENT_CYAN);
                                    badge(ui, &format!("{mods_count} mods"), ACCENT_BLUE);
                                    badge(
                                        ui,
                                        &format!("{files_count} items ({})", format_bytes(total_bytes)),
                                        ACCENT_AMBER,
                                    );
                                });
                            },
                        );

                        ui.add_space(8.0);
                        ui.add_enabled_ui(!snap.installing, |ui| {
                            let target_tabs = [
                                (
                                    ModpackInstallTarget::ClientProfile,
                                    VectorIcon::HomeNav,
                                    client_tab_lbl,
                                ),
                                (
                                    ModpackInstallTarget::DedicatedServer,
                                    VectorIcon::ServersNav,
                                    server_tab_lbl,
                                ),
                            ];
                            if let Some(new_target) =
                                sliding_pill_tabs(ui, "git_pack_target_tabs", &target_tabs, target)
                            {
                                target = new_target;
                            }
                            ui.add_space(8.0);

                            if target == ModpackInstallTarget::ClientProfile {
                                ui.label(RichText::new(&lbl_prof_name).strong());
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
                                    Some(&mf.minecraft_version),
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
                                        ask_pick_dir = Some(false);
                                    }
                                    if snap.custom_dir.is_some()
                                        && secondary_icon_button(
                                            ui,
                                            VectorIcon::Reset,
                                            &reset_dir_lbl,
                                        )
                                        .clicked()
                                    {
                                        clear_custom_dir = Some(false);
                                    }
                                });
                            } else {
                                ui.label(RichText::new(&lbl_srv_name).strong());
                                ui.add(
                                    egui::TextEdit::singleline(&mut server_name)
                                        .desired_width(f32::INFINITY),
                                );
                                ui.add_space(6.0);

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&lbl_port).strong());
                                    ui.add(egui::DragValue::new(&mut server_port).range(1024..=65535));
                                });
                                ui.add_space(4.0);

                                let max_server_ram = thk_core::detect_host_total_ram_mb()
                                    .map(thk_core::safe_max_server_ram_mb)
                                    .unwrap_or(16384)
                                    .clamp(2048, 32768);
                                server_ram_max_mb = server_ram_max_mb.min(max_server_ram);
                                let max_min_ram = 8192u32.min(max_server_ram);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&lbl_ram_min).strong());
                                    ui.add(
                                        egui::Slider::new(&mut server_ram_min_mb, 512..=max_min_ram)
                                            .step_by(512.0)
                                            .suffix(" MB"),
                                    );
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&lbl_ram_max).strong());
                                    ui.add(
                                        egui::Slider::new(
                                            &mut server_ram_max_mb,
                                            2048..=max_server_ram,
                                        )
                                        .step_by(512.0)
                                        .suffix(" MB"),
                                    );
                                });
                                if server_ram_min_mb > server_ram_max_mb {
                                    server_ram_min_mb = server_ram_max_mb;
                                }
                                ui.add_space(4.0);

                                wrapped_checkbox(ui, &mut server_accept_eula, &lbl_eula);
                                ui.add_space(4.0);

                                if java_runtime_mode_selector(
                                    ui,
                                    &app.i18n,
                                    &mut java_mode,
                                    Some(&mf.minecraft_version),
                                ) {
                                    java_mode_changed = true;
                                }
                                ui.add_space(4.0);

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&lbl_dir).strong());
                                    let dir_txt = snap
                                        .server_custom_dir
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_else(|| default_dir_lbl.clone());
                                    ui.label(RichText::new(dir_txt).size(11.5).weak());
                                    if secondary_icon_button(ui, VectorIcon::Folder, &pick_dir_lbl)
                                        .clicked()
                                    {
                                        ask_pick_dir = Some(true);
                                    }
                                    if snap.server_custom_dir.is_some()
                                        && secondary_icon_button(
                                            ui,
                                            VectorIcon::Reset,
                                            &reset_dir_lbl,
                                        )
                                        .clicked()
                                    {
                                        clear_custom_dir = Some(true);
                                    }
                                });
                            }
                        });
                    }

                    if let Some(ref err) = snap.error_msg {
                        ui.add_space(8.0);
                        bounded_wrap_label(
                            ui,
                            RichText::new(err).size(12.0).color(ACCENT_RED),
                            ui.available_width().max(64.0),
                        );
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
                                    "Đang tải và giải nén gói modpack...",
                                    "Downloading and extracting modpack...",
                                ));
                            });
                        }
                    }
                });
        });

    if let Some(m) = app.git_pack_modal.as_mut() {
        if !m.installing && !m.fetching {
            let source_edited = m.repo_input != repo_input || m.branch_input != branch_input;
            let repo_changed = !m.repo_input.trim().eq_ignore_ascii_case(repo_input.trim());
            m.repo_input = repo_input;
            m.branch_input = branch_input;
            if source_edited {
                m.manifest = None;
                m.resolved_source = None;
                if repo_changed
                    && !m
                        .repo_input
                        .trim()
                        .eq_ignore_ascii_case(DEFAULT_GIT_MODPACK_REPO)
                {
                    if profile_name == "Prominence II" {
                        profile_name.clear();
                    }
                    if server_name == "Prominence II Server" {
                        server_name.clear();
                    }
                }
            }
            m.target = target;
            m.profile_name = profile_name;
            m.ram_mb = ram_mb;
            m.server_name = server_name;
            m.server_port = server_port;
            m.server_ram_min_mb = server_ram_min_mb;
            m.server_ram_max_mb = server_ram_max_mb;
            m.server_accept_eula = server_accept_eula;
            match clear_custom_dir {
                Some(false) => m.custom_dir = None,
                Some(true) => m.server_custom_dir = None,
                None => {}
            }
            if trigger_preset {
                m.repo_input = DEFAULT_GIT_MODPACK_REPO.to_string();
                m.branch_input = DEFAULT_GIT_MODPACK_BRANCH.to_string();
                m.manifest = None;
                m.resolved_source = None;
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
    if trigger_preset || trigger_fetch {
        app.click_sfx();
        app.fetch_git_pack_manifest();
    }
    if let Some(is_server) = ask_pick_dir {
        app.click_sfx();
        app.pick_git_pack_custom_dir(is_server);
    }
    if trigger_start {
        app.click_sfx();
        app.start_git_pack_clone();
    } else if trigger_cancel {
        app.click_sfx();
        app.cancel_git_pack_clone();
    } else if trigger_close {
        app.click_sfx();
        app.git_pack_modal = None;
    }
}

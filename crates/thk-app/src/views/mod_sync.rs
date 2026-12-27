use crate::fx3d::{
    gaming_card_3d, paint_glowing_progress_bar, sliding_pill_tabs, RpgModalExt, VectorIcon,
};
use crate::state::{
    LauncherAppState, ModSyncClientStoredConfig, ModSyncHostStoredConfig, ModSyncUiTab,
};
use crate::theme::{ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_RED};
use crate::views::{
    accent_icon_button, badge, bounded_wrap_label, centered_window_rect, danger_icon_button,
    format_bytes, primary_icon_button, secondary_icon_button, wrapped_checkbox,
};
use egui::{vec2, Margin, RichText, ScrollArea};
use thk_core::models::Language;
use thk_network::{decode_mod_sync_key, ModSyncHostStatus, ModSyncTransportKind};

pub fn render_mod_sync_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let mut open = app.show_mod_sync_modal;
    let title = app.i18n.tr("Đồng bộ Mod FTP", "FTP Mod Sync").to_string();
    let safe_rect = crate::views::safe_content_rect(ctx);
    let init_rect = centered_window_rect(ctx, vec2(610.0, 540.0));
    egui::Window::new(title)
        .id(egui::Id::unique("thk_modal_mod_sync"))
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
                .id_salt("mod_sync_modal_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(scroll_w);
                    let tabs = [
                        (
                            ModSyncUiTab::Host,
                            VectorIcon::Upload,
                            app.i18n
                                .tr("Chia sẻ từ máy này", "Share From This Device")
                                .to_string(),
                        ),
                        (
                            ModSyncUiTab::Client,
                            VectorIcon::Download,
                            app.i18n
                                .tr("Nhận & Tự đồng bộ", "Receive & Auto-Sync")
                                .to_string(),
                        ),
                    ];
                    if let Some(next_tab) =
                        sliding_pill_tabs(ui, "mod_sync_modal_tabs", &tabs, app.mod_sync.active_tab)
                    {
                        app.click_sfx();
                        app.mod_sync.active_tab = next_tab;
                    }
                    ui.add_space(8.0);

                    match app.mod_sync.active_tab {
                        ModSyncUiTab::Host => render_host_tab(app, ui),
                        ModSyncUiTab::Client => render_client_tab(app, ui),
                    }
                });
        });
    app.show_mod_sync_modal &= open;
}

fn format_speed_limit_label(lang: Language, kbps: u64) -> String {
    if kbps == 0 {
        if lang == Language::Vi {
            "Tự động theo mạng".to_string()
        } else {
            "Auto (Adaptive)".to_string()
        }
    } else if kbps >= 1024 && kbps.is_multiple_of(1024) {
        format!("{} MB/s", kbps / 1024)
    } else {
        format!("{kbps} KB/s")
    }
}

fn render_host_tab(app: &mut LauncherAppState, ui: &mut egui::Ui) {
    let sources = app.mod_sync_host_sources();
    if sources.is_empty() {
        gaming_card_3d(
            ui,
            "mod_sync_host_empty",
            false,
            ACCENT_AMBER,
            Margin::same(14),
            |ui| {
                ui.set_width(ui.available_width());
                bounded_wrap_label(
                    ui,
                    RichText::new(app.i18n.tr(
                        "Hãy tạo một Profile hoặc Máy chủ hỗ trợ Mod trước khi chia sẻ.",
                        "Create a profile or mod-capable server first before sharing.",
                    ))
                    .color(ACCENT_AMBER),
                    ui.available_width(),
                );
            },
        );
        return;
    }

    if !sources
        .iter()
        .any(|(k, _)| k == &app.mod_sync.selected_host_source_key)
    {
        app.mod_sync.selected_host_source_key = sources[0].0.clone();
    }
    let source_key = app.mod_sync.selected_host_source_key.clone();
    let current_label = sources
        .iter()
        .find(|(k, _)| k == &source_key)
        .map(|(_, lbl)| lbl.clone())
        .unwrap_or_else(|| source_key.clone());

    let mut copy_key: Option<String> = None;
    let mut start_host = false;
    let mut stop_host = false;
    let mut rotate_key = false;
    let mut cfg_changed = false;

    let status_snapshot = app
        .mod_sync
        .host_statuses
        .get(&source_key)
        .cloned()
        .unwrap_or(ModSyncHostStatus::Idle);
    let is_running = matches!(status_snapshot, ModSyncHostStatus::Running(_));

    gaming_card_3d(
        ui,
        "mod_sync_host_card",
        is_running,
        ACCENT_EMERALD,
        Margin::same(12),
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let source_lbl = ui.label(
                    RichText::new(app.i18n.tr("Nguồn Mod chia sẻ:", "Mod Source:")).strong(),
                );
                let combo_w = (ui.available_width() - 16.0).clamp(150.0, 380.0);
                egui::ComboBox::from_id_salt("mod_sync_host_source_combo")
                    .width(combo_w)
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for (k, lbl) in &sources {
                            ui.selectable_value(
                                &mut app.mod_sync.selected_host_source_key,
                                k.clone(),
                                lbl,
                            );
                        }
                    })
                    .response
                    .labelled_by(source_lbl.id);
            });

            ui.add_space(8.0);
            match &status_snapshot {
                ModSyncHostStatus::Idle | ModSyncHostStatus::Stopped => {
                    bounded_wrap_label(
                        ui,
                        RichText::new(app.i18n.tr(
                            "Bật chia sẻ để tạo 1 Key đồng bộ cho máy khác kết nối và tự tải các mod đã thay đổi.",
                            "Start sharing to generate a single sync key so another device can connect and automatically download changed mods.",
                        ))
                        .size(12.2)
                        .weak(),
                        ui.available_width(),
                    );
                    ui.add_space(6.0);
                    if primary_icon_button(
                        ui,
                        VectorIcon::Upload,
                        app.i18n
                            .tr("Bắt đầu chia sẻ & Tạo Key", "Start Sharing & Create Key"),
                    )
                    .clicked()
                    {
                        start_host = true;
                    }
                }
                ModSyncHostStatus::Starting => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(app.i18n.tr(
                            "Đang khởi tạo máy chủ chia sẻ và tạo Key...",
                            "Starting mod share host and generating key...",
                        ));
                        if danger_icon_button(ui, VectorIcon::Close, app.i18n.t("common.cancel"))
                            .clicked()
                        {
                            stop_host = true;
                        }
                    });
                }
                ModSyncHostStatus::Error(err) => {
                    bounded_wrap_label(
                        ui,
                        RichText::new(err).size(12.2).color(ACCENT_RED),
                        ui.available_width(),
                    );
                    ui.add_space(6.0);
                    if primary_icon_button(
                        ui,
                        VectorIcon::Refresh,
                        app.i18n.tr("Thử chia sẻ lại", "Retry Sharing"),
                    )
                    .clicked()
                    {
                        start_host = true;
                    }
                }
                ModSyncHostStatus::Running(info) => {
                    ui.horizontal_wrapped(|ui| {
                        badge(
                            ui,
                            app.i18n.tr("Đang chia sẻ", "Sharing Active"),
                            ACCENT_EMERALD,
                        );
                        badge(
                            ui,
                            &format!(
                                "{} {} ({})",
                                info.mod_count,
                                app.i18n.tr("mod", "mods"),
                                format_bytes(info.total_bytes)
                            ),
                            ACCENT_CYAN,
                        );
                        if info.active_transfers > 0 {
                            badge(
                                ui,
                                &format!(
                                    "{} {} • {}/s",
                                    info.active_transfers,
                                    app.i18n.tr("đang tải", "transferring"),
                                    format_bytes(info.send_bytes_per_sec)
                                ),
                                ACCENT_BLUE,
                            );
                        }
                    });

                    ui.add_space(6.0);
                    let host_key_lbl = ui.label(
                        RichText::new(app.i18n.tr(
                            "Key đồng bộ (gửi Key này sang máy nhận):",
                            "Sync Key (paste this key on the receiving device):",
                        ))
                        .size(12.5)
                        .strong(),
                    );
                    let mut key_view = info.sync_key.clone();
                    let key_w = (ui.available_width() - 16.0).max(160.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut key_view)
                            .id_salt("mod_sync_host_key_readonly")
                            .desired_width(key_w),
                    )
                    .labelled_by(host_key_lbl.id);
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if primary_icon_button(
                            ui,
                            VectorIcon::Copy,
                            app.i18n.tr("Sao chép Key", "Copy Key"),
                        )
                        .clicked()
                        {
                            copy_key = Some(info.sync_key.clone());
                        }
                        if secondary_icon_button(
                            ui,
                            VectorIcon::KeyRotate,
                            app.i18n.tr("Đổi Key mới", "Rotate Key"),
                        )
                        .clicked()
                        {
                            rotate_key = true;
                        }
                        if danger_icon_button(
                            ui,
                            VectorIcon::Stop,
                            app.i18n.tr("Dừng chia sẻ", "Stop Sharing"),
                        )
                        .clicked()
                        {
                            stop_host = true;
                        }
                    });

                    if !info.lan_addrs.is_empty() {
                        ui.add_space(4.0);
                        bounded_wrap_label(
                            ui,
                            RichText::new(format!(
                                "{}: {} • {}: {}",
                                app.i18n.tr("Địa chỉ LAN", "LAN Address"),
                                info.lan_addrs.join(", "),
                                app.i18n.tr("Đã gửi", "Sent"),
                                format_bytes(info.total_bytes_sent)
                            ))
                            .size(11.8)
                            .weak(),
                            ui.available_width(),
                        );
                    }
                }
            }
        },
    );

    ui.add_space(8.0);
    let mut cfg: ModSyncHostStoredConfig = app
        .mod_sync
        .host_configs
        .get(&source_key)
        .cloned()
        .unwrap_or_default();
    let lang = app.settings.language;

    gaming_card_3d(
        ui,
        "mod_sync_host_settings",
        false,
        ACCENT_CYAN,
        Margin::same(12),
        |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(app.i18n.tr("Tùy chọn máy chia sẻ", "Host Transfer Options"))
                    .size(13.8)
                    .strong(),
            );
            ui.add_space(4.0);
            let auto_lbl = app
                .i18n
                .tr(
                    "Tự động chia sẻ khi mở Launcher",
                    "Auto-start sharing on launcher startup",
                )
                .to_string();
            cfg_changed |= wrapped_checkbox(ui, &mut cfg.enabled_auto_start, auto_lbl).changed();

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let host_limit_lbl = ui.label(
                    RichText::new(app.i18n.tr("Tốc độ gửi tối đa:", "Max Send Speed:")).size(12.5),
                );
                egui::ComboBox::from_id_salt("mod_sync_host_limit_combo")
                    .selected_text(format_speed_limit_label(lang, cfg.max_upload_kbps))
                    .show_ui(ui, |ui| {
                        for preset in [0u64, 1024, 5120, 10240, 25600] {
                            let lbl = format_speed_limit_label(lang, preset);
                            if ui
                                .selectable_value(&mut cfg.max_upload_kbps, preset, lbl)
                                .changed()
                            {
                                cfg_changed = true;
                            }
                        }
                    })
                    .response
                    .labelled_by(host_limit_lbl.id);
                let host_custom_lbl = ui.label(
                    RichText::new(app.i18n.tr("Tùy chỉnh (KB/s):", "Custom (KB/s):"))
                        .size(12.0)
                        .weak(),
                );
                if ui
                    .add(
                        egui::DragValue::new(&mut cfg.max_upload_kbps)
                            .range(0..=1_000_000)
                            .speed(64),
                    )
                    .labelled_by(host_custom_lbl.id)
                    .changed()
                {
                    cfg_changed = true;
                }
            });
        },
    );

    if cfg_changed {
        app.mod_sync.host_configs.insert(source_key.clone(), cfg);
        app.save_mod_sync_host_config(&source_key);
    }
    if let Some(key) = copy_key {
        app.copy_text_with_toast(ui.ctx(), key);
    }
    if start_host {
        app.start_mod_sync_host_for(&source_key);
    }
    if stop_host {
        app.stop_mod_sync_host_for(&source_key);
    }
    if rotate_key {
        app.rotate_mod_sync_host_key(&source_key);
    }
}

fn format_interval_label(lang: Language, mins: u32) -> String {
    if mins == 0 {
        if lang == Language::Vi {
            "Tắt tự đồng bộ định kỳ".to_string()
        } else {
            "Periodic sync off".to_string()
        }
    } else if lang == Language::Vi {
        format!("Mỗi {mins} phút")
    } else {
        format!("Every {mins} min")
    }
}

fn format_conn_limit_label(lang: Language, conns: usize) -> String {
    if conns == 0 {
        if lang == Language::Vi {
            "Tự động theo tốc độ mạng".to_string()
        } else {
            "Auto (Adaptive)".to_string()
        }
    } else if lang == Language::Vi {
        format!("{conns} kết nối")
    } else {
        format!("{conns} connections")
    }
}

fn render_client_tab(app: &mut LauncherAppState, ui: &mut egui::Ui) {
    let selected_profile = app.selected_profile().cloned();
    let profile_id = selected_profile
        .as_ref()
        .map(|p| p.id.clone())
        .unwrap_or_else(|| "__unlinked__".to_string());

    let mut key_buf = app
        .mod_sync
        .client_key_inputs
        .get(&profile_id)
        .cloned()
        .unwrap_or_default();
    let mut cfg: ModSyncClientStoredConfig = app
        .mod_sync
        .client_configs
        .get(&profile_id)
        .cloned()
        .unwrap_or_default();

    let is_syncing_any = app.mod_sync.client_syncing_profile_id.is_some();
    let is_linked =
        app.mod_sync.client_configs.contains_key(&profile_id) && !key_buf.trim().is_empty();
    let lang = app.settings.language;

    let mut do_save_key = false;
    let mut do_sync_now = false;
    let mut do_cancel_sync = false;
    let mut do_unlink = false;
    let mut do_create_profile = false;
    let mut cfg_changed = false;

    gaming_card_3d(
        ui,
        "mod_sync_client_card",
        is_syncing_any,
        ACCENT_BLUE,
        Margin::same(12),
        |ui| {
            ui.set_width(ui.available_width());
            if let Some(ref prof) = selected_profile {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(app.i18n.tr("Profile nhận mod:", "Target Profile:")).strong(),
                    );
                    badge(ui, &prof.name, ACCENT_EMERALD);
                    badge(
                        ui,
                        &format!("{} {}", prof.loader.display_name(), prof.game_version),
                        ACCENT_CYAN,
                    );
                });
            } else {
                bounded_wrap_label(
                    ui,
                    RichText::new(app.i18n.tr(
                        "Chưa có Profile được chọn. Bạn có thể dán Key bên dưới rồi bấm tạo Profile khớp gói mod.",
                        "No profile selected. Paste a sync key below and create a matching profile with one click.",
                    ))
                    .size(12.2)
                    .color(ACCENT_AMBER),
                    ui.available_width(),
                );
            }

            ui.add_space(6.0);
            let client_key_lbl = ui.label(
                RichText::new(app.i18n.tr(
                    "Dán Key đồng bộ từ máy kia:",
                    "Paste Sync Key from Host Machine:",
                ))
                .size(12.5)
                .strong(),
            );
            ui.horizontal_wrapped(|ui| {
                let key_w = (ui.available_width() - 96.0).max(160.0);
                let resp = ui
                    .add(
                        egui::TextEdit::singleline(&mut key_buf)
                            .id_salt("mod_sync_client_key_input")
                            .hint_text("thkftp1_...")
                            .desired_width(key_w),
                    )
                    .labelled_by(client_key_lbl.id);
                if resp.changed() {
                    app.mod_sync
                        .client_key_inputs
                        .insert(profile_id.clone(), key_buf.clone());
                }
                if !key_buf.is_empty()
                    && secondary_icon_button(ui, VectorIcon::Close, app.i18n.tr("Xóa", "Clear"))
                        .clicked()
                {
                    key_buf.clear();
                    app.mod_sync
                        .client_key_inputs
                        .insert(profile_id.clone(), String::new());
                }
            });

            let trimmed_key = key_buf.trim();
            let decoded_key = (!trimmed_key.is_empty()).then(|| decode_mod_sync_key(trimmed_key));
            if let Some(ref res) = decoded_key {
                ui.add_space(6.0);
                match res {
                    Ok(payload) => {
                        ui.horizontal_wrapped(|ui| {
                            badge(ui, &payload.label, ACCENT_EMERALD);
                            badge(ui, &format!("MC {}", payload.game_version), ACCENT_CYAN);
                            badge(ui, &payload.loader, ACCENT_BLUE);
                        });
                        let mismatch = selected_profile.as_ref().is_none_or(|prof| {
                            prof.game_version != payload.game_version
                                || !prof.loader.as_str().eq_ignore_ascii_case(&payload.loader)
                        });
                        if mismatch {
                            ui.add_space(4.0);
                            bounded_wrap_label(
                                ui,
                                RichText::new(app.i18n.tr(
                                    "Phiên bản hoặc Mod Loader của Profile hiện tại khác với máy chia sẻ.",
                                    "Current profile game version or mod loader differs from the host.",
                                ))
                                .size(11.8)
                                .color(ACCENT_AMBER),
                                ui.available_width(),
                            );
                            ui.add_space(4.0);
                            if accent_icon_button(
                                ui,
                                VectorIcon::Plus,
                                app.i18n.tr(
                                    "Tạo Profile khớp gói Mod & Đồng bộ",
                                    "Create Matching Profile & Sync",
                                ),
                            )
                            .clicked()
                            {
                                do_create_profile = true;
                            }
                        }
                    }
                    Err(err) => {
                        bounded_wrap_label(
                            ui,
                            RichText::new(err.to_string()).size(12.0).color(ACCENT_RED),
                            ui.available_width(),
                        );
                    }
                }
            }

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if is_syncing_any {
                    ui.spinner();
                    if danger_icon_button(
                        ui,
                        VectorIcon::Close,
                        app.i18n.tr("Hủy đồng bộ", "Cancel Sync"),
                    )
                    .clicked()
                    {
                        do_cancel_sync = true;
                    }
                } else if selected_profile.is_some()
                    && decoded_key.as_ref().is_some_and(Result::is_ok)
                {
                    if primary_icon_button(
                        ui,
                        VectorIcon::Download,
                        app.i18n.tr("Lưu Key & Đồng bộ ngay", "Save Key & Sync Now"),
                    )
                    .clicked()
                    {
                        do_sync_now = true;
                    }
                    if secondary_icon_button(
                        ui,
                        VectorIcon::Save,
                        app.i18n.tr("Lưu Key", "Save Key"),
                    )
                    .clicked()
                    {
                        do_save_key = true;
                    }
                }
                if selected_profile.is_some()
                    && is_linked
                    && !is_syncing_any
                    && danger_icon_button(
                        ui,
                        VectorIcon::PowerExit,
                        app.i18n.tr("Gỡ liên kết", "Unlink"),
                    )
                    .clicked()
                {
                    do_unlink = true;
                }
            });
        },
    );

    if let Some(ref prog) = app.mod_sync.client_progress {
        ui.add_space(8.0);
        gaming_card_3d(
            ui,
            "mod_sync_progress_card",
            true,
            ACCENT_EMERALD,
            Margin::same(12),
            |ui| {
                ui.set_width(ui.available_width());
                let path_lbl = match prog.transport {
                    ModSyncTransportKind::DirectLan => {
                        app.i18n.tr("Mạng nội bộ (LAN)", "Local LAN")
                    }
                    ModSyncTransportKind::InternetP2p => {
                        app.i18n.tr("Kết nối Internet", "Internet Relay")
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    badge(ui, path_lbl, ACCENT_CYAN);
                    badge(
                        ui,
                        &format!("{}/s", format_bytes(prog.bytes_per_sec)),
                        ACCENT_EMERALD,
                    );
                    badge(
                        ui,
                        &format!(
                            "{}/{} {}",
                            prog.active_connections,
                            prog.target_connections,
                            app.i18n.tr("kết nối", "conns")
                        ),
                        ACCENT_BLUE,
                    );
                    badge(
                        ui,
                        &format!(
                            "{} ms • {}",
                            prog.rtt_ms,
                            format_bytes(prog.chunk_size_bytes as u64)
                        ),
                        ACCENT_AMBER,
                    );
                });
                ui.add_space(6.0);
                let bar_w = ui.available_width().max(120.0);
                paint_glowing_progress_bar(ui, (prog.percent / 100.0).clamp(0.0, 1.0), bar_w, 10.0);
                ui.add_space(4.0);
                bounded_wrap_label(
                    ui,
                    RichText::new(format!(
                        "{} ({}/{}) • {}/{}",
                        prog.message,
                        prog.completed_files,
                        prog.total_files,
                        format_bytes(prog.downloaded_bytes),
                        format_bytes(prog.total_bytes),
                    ))
                    .size(12.0),
                    bar_w,
                );
            },
        );
    } else if let Some(report) = app.mod_sync.client_last_report.get(&profile_id) {
        ui.add_space(8.0);
        gaming_card_3d(
            ui,
            "mod_sync_report_card",
            false,
            ACCENT_EMERALD,
            Margin::same(10),
            |ui| {
                ui.set_width(ui.available_width());
                let path_lbl = match report.transport {
                    ModSyncTransportKind::DirectLan => {
                        app.i18n.tr("Mạng nội bộ (LAN)", "Local LAN")
                    }
                    ModSyncTransportKind::InternetP2p => {
                        app.i18n.tr("Kết nối Internet", "Internet Relay")
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    badge(ui, path_lbl, ACCENT_CYAN);
                    badge(ui, &format!("{} ms", report.rtt_ms), ACCENT_BLUE);
                    ui.label(
                        RichText::new(if lang == Language::Vi {
                            format!(
                                "Tải: {} ({}) • Đổi trạng thái: {} • Xóa: {} • Giữ nguyên: {}",
                                report.downloaded_files,
                                format_bytes(report.downloaded_bytes),
                                report.renamed_files,
                                report.deleted_files,
                                report.skipped_files
                            )
                        } else {
                            format!(
                                "Downloaded: {} ({}) • Toggled: {} • Removed: {} • Skipped: {}",
                                report.downloaded_files,
                                format_bytes(report.downloaded_bytes),
                                report.renamed_files,
                                report.deleted_files,
                                report.skipped_files
                            )
                        })
                        .size(12.0),
                    );
                });
            },
        );
    }

    if let Some(err) = app.mod_sync.client_last_error.get(&profile_id) {
        ui.add_space(6.0);
        bounded_wrap_label(
            ui,
            RichText::new(err).size(12.2).color(ACCENT_RED),
            ui.available_width(),
        );
    }

    if selected_profile.is_some() {
        ui.add_space(8.0);
        gaming_card_3d(
            ui,
            "mod_sync_client_settings",
            false,
            ACCENT_CYAN,
            Margin::same(12),
            |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(app.i18n.tr(
                        "Tự đồng bộ & Tốc độ mạng máy nhận",
                        "Auto-Sync & Network Speed Tuning",
                    ))
                    .size(13.8)
                    .strong(),
                );
                ui.add_space(4.0);
                let l1 = app
                    .i18n
                    .tr(
                        "Tự đồng bộ mod trước khi vào game",
                        "Auto-sync mods before launching game",
                    )
                    .to_string();
                cfg_changed |= wrapped_checkbox(ui, &mut cfg.auto_sync_before_launch, l1).changed();

                let l2 = app
                    .i18n
                    .tr(
                        "Tự đồng bộ mod khi mở Launcher",
                        "Auto-sync mods on launcher startup",
                    )
                    .to_string();
                cfg_changed |= wrapped_checkbox(ui, &mut cfg.auto_sync_on_startup, l2).changed();

                let l3 = app
                    .i18n
                    .tr(
                        "Xóa mod thừa không có trên máy chia sẻ",
                        "Remove extra mods not on host",
                    )
                    .to_string();
                cfg_changed |= wrapped_checkbox(ui, &mut cfg.mirror_delete_extra, l3).changed();

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let interval_lbl = ui.label(
                        RichText::new(app.i18n.tr("Tự đồng bộ định kỳ:", "Periodic Auto-Sync:"))
                            .size(12.5),
                    );
                    egui::ComboBox::from_id_salt("mod_sync_client_interval_combo")
                        .selected_text(format_interval_label(lang, cfg.auto_sync_interval_mins))
                        .show_ui(ui, |ui| {
                            for mins in [0u32, 5, 10, 30] {
                                let lbl = format_interval_label(lang, mins);
                                if ui
                                    .selectable_value(&mut cfg.auto_sync_interval_mins, mins, lbl)
                                    .changed()
                                {
                                    cfg_changed = true;
                                }
                            }
                        })
                        .response
                        .labelled_by(interval_lbl.id);
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let client_limit_lbl = ui.label(
                        RichText::new(app.i18n.tr("Tốc độ tải tối đa:", "Max Download Speed:"))
                            .size(12.5),
                    );
                    egui::ComboBox::from_id_salt("mod_sync_client_limit_combo")
                        .selected_text(format_speed_limit_label(lang, cfg.max_download_kbps))
                        .show_ui(ui, |ui| {
                            for preset in [0u64, 1024, 5120, 10240, 25600] {
                                let lbl = format_speed_limit_label(lang, preset);
                                if ui
                                    .selectable_value(&mut cfg.max_download_kbps, preset, lbl)
                                    .changed()
                                {
                                    cfg_changed = true;
                                }
                            }
                        })
                        .response
                        .labelled_by(client_limit_lbl.id);
                    let client_custom_lbl = ui.label(
                        RichText::new(app.i18n.tr("Tùy chỉnh (KB/s):", "Custom (KB/s):"))
                            .size(12.0)
                            .weak(),
                    );
                    if ui
                        .add(
                            egui::DragValue::new(&mut cfg.max_download_kbps)
                                .range(0..=1_000_000)
                                .speed(64),
                        )
                        .labelled_by(client_custom_lbl.id)
                        .changed()
                    {
                        cfg_changed = true;
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let conns_lbl = ui.label(
                        RichText::new(app.i18n.tr(
                            "Số kết nối tải song song:",
                            "Parallel Download Connections:",
                        ))
                        .size(12.5),
                    );
                    egui::ComboBox::from_id_salt("mod_sync_client_conns_combo")
                        .selected_text(format_conn_limit_label(lang, cfg.max_connections))
                        .show_ui(ui, |ui| {
                            for preset in [0usize, 1, 2, 4, 8, 12, 16] {
                                let lbl = format_conn_limit_label(lang, preset);
                                if ui
                                    .selectable_value(&mut cfg.max_connections, preset, lbl)
                                    .changed()
                                {
                                    cfg_changed = true;
                                }
                            }
                        })
                        .response
                        .labelled_by(conns_lbl.id);
                    if ui
                        .add(
                            egui::DragValue::new(&mut cfg.max_connections)
                                .range(0..=16)
                                .speed(1),
                        )
                        .labelled_by(conns_lbl.id)
                        .changed()
                    {
                        cfg_changed = true;
                    }
                });
            },
        );
    }

    if cfg_changed && selected_profile.is_some() {
        app.mod_sync.client_configs.insert(profile_id.clone(), cfg);
        app.save_mod_sync_client_config(&profile_id);
    }
    if do_create_profile {
        app.create_profile_from_sync_key(&key_buf);
    }
    if do_save_key && selected_profile.is_some() {
        app.save_mod_sync_client_binding(&profile_id, &key_buf, true);
    }
    if do_sync_now
        && selected_profile.is_some()
        && app.save_mod_sync_client_binding(&profile_id, &key_buf, false)
    {
        app.start_mod_sync_client_for(&profile_id, None);
    }
    if do_cancel_sync {
        app.cancel_mod_sync_client();
    }
    if do_unlink && selected_profile.is_some() {
        app.unlink_mod_sync_client(&profile_id);
    }
}

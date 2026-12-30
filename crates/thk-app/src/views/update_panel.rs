use crate::fx3d::{
    gaming_card_3d, paint_glowing_progress_bar, paint_icon_3d, Icon3dKind, RpgModalExt, VectorIcon,
};
use crate::state::{LauncherAppState, MandatoryModpackUpdate};
use crate::theme::{readable_accent_ink, ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_RED};
use crate::views::{
    badge, bounded_wrap_label, danger_icon_button, format_bytes, primary_icon_button,
    safe_content_rect, secondary_icon_button,
};
use egui::{Margin, RichText, ScrollArea};
use thk_core::models::Language;

pub fn render_mandatory_update_modal(app: &mut LauncherAppState, ctx: &egui::Context) {
    let launcher_rel = if app.has_mandatory_launcher_update() {
        app.updater.available.clone()
    } else {
        None
    };
    let modpack_updates = app.pending_mandatory_modpack_updates();
    if launcher_rel.is_none() && modpack_updates.is_empty() {
        return;
    }

    let safe_rect = safe_content_rect(ctx);
    let safe_w = safe_rect.width();
    let modal_w = (safe_w - 24.0)
        .clamp(160.0, 520.0)
        .min((safe_w - 8.0).max(120.0));
    let max_modal_h = (safe_rect.height() - 40.0).max(160.0);

    egui::Modal::new(egui::Id::unique("thk_mandatory_update_modal")).show_rpg(ctx, |ui| {
        ui.set_width(modal_w);
        ScrollArea::vertical()
            .id_salt("mandatory_update_modal_scroll")
            .max_height(max_modal_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(modal_w);
                let dark = ui.visuals().dark_mode;
                let has_launcher = launcher_rel.is_some();
                let has_modpack = !modpack_updates.is_empty();

                let (icon, accent, title) = match (has_launcher, has_modpack) {
                    (true, true) => (
                        Icon3dKind::BrandVoxelCore,
                        ACCENT_EMERALD,
                        app.i18n.tr(
                            "Cập nhật bắt buộc: Launcher & Modpack",
                            "Mandatory Update: Launcher & Modpack",
                        ),
                    ),
                    (true, false) => (
                        Icon3dKind::BrandVoxelCore,
                        ACCENT_EMERALD,
                        app.i18n.tr(
                            "Bắt buộc cập nhật TriHienKun Laucher",
                            "Mandatory Launcher Update Required",
                        ),
                    ),
                    (false, _) => (
                        Icon3dKind::GitBranch,
                        ACCENT_AMBER,
                        app.i18n.tr(
                            "Bắt buộc cập nhật Modpack",
                            "Mandatory Modpack Update Required",
                        ),
                    ),
                };

                ui.horizontal(|ui| {
                    paint_icon_3d(ui, 42.0, icon, true);
                    ui.vertical(|ui| {
                        let text_w = (modal_w - 60.0).max(96.0);
                        bounded_wrap_label(
                            ui,
                            RichText::new(title)
                                .size(17.0)
                                .strong()
                                .color(readable_accent_ink(accent, dark)),
                            text_w,
                        );
                        bounded_wrap_label(
                            ui,
                            RichText::new(app.i18n.tr(
                                "Phát hiện phiên bản mới. Vui lòng hoàn tất cập nhật để tiếp tục.",
                                "A newer version was detected. Please complete the update to continue.",
                            ))
                            .size(12.0)
                            .weak(),
                            text_w,
                        );
                    });
                });
                ui.add_space(10.0);

                if let Some(ref rel) = launcher_rel {
                    render_launcher_update_section(app, ui, rel, modal_w);
                    if has_modpack {
                        ui.add_space(10.0);
                    }
                }

                for (idx, item) in modpack_updates.iter().enumerate() {
                    render_modpack_update_section(app, ui, item, has_launcher, modal_w, idx);
                    if idx + 1 < modpack_updates.len() {
                        ui.add_space(8.0);
                    }
                }
            });
    });
}

fn render_launcher_update_section(
    app: &mut LauncherAppState,
    ui: &mut egui::Ui,
    rel: &crate::updater::UpdateReleaseInfo,
    modal_w: f32,
) {
    let dark = ui.visuals().dark_mode;
    let card_w = (modal_w - 30.0).max(110.0);
    let accent = if app.updater.downloaded_file.is_some() {
        ACCENT_EMERALD
    } else {
        ACCENT_CYAN
    };

    gaming_card_3d(
        ui,
        "mandatory_launcher_update_card",
        true,
        accent,
        Margin::same(13),
        |ui| {
            ui.set_width(ui.available_width());
            let inner_w = ui.available_width().min(card_w).max(96.0);

            bounded_wrap_label(
                ui,
                RichText::new(
                    app.i18n
                        .tr("Phiên bản Launcher mới", "New Launcher Version"),
                )
                .size(14.0)
                .strong()
                .color(readable_accent_ink(accent, dark)),
                inner_w,
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                badge(
                    ui,
                    &format!("v{} → v{}", env!("CARGO_PKG_VERSION"), rel.version),
                    ACCENT_EMERALD,
                );
                if rel.asset_size > 0 {
                    badge(ui, &format_bytes(rel.asset_size), ACCENT_CYAN);
                }
            });

            if !app.updater.downloading
                && !app.updater.applying
                && !rel.release_notes.trim().is_empty()
            {
                let summary = compact_release_notes(&rel.release_notes, 420);
                if !summary.is_empty() {
                    ui.add_space(6.0);
                    ScrollArea::vertical()
                        .id_salt("mandatory_launcher_notes_scroll")
                        .max_height(88.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            bounded_wrap_label(
                                ui,
                                RichText::new(summary).size(11.6).weak(),
                                (inner_w - 8.0).max(88.0),
                            );
                        });
                }
            }

            if app.updater.last_error {
                if let Some(ref st) = app.updater.status_line {
                    ui.add_space(6.0);
                    bounded_wrap_label(ui, RichText::new(st).size(12.0).color(ACCENT_RED), inner_w);
                }
            }

            ui.add_space(8.0);
            if app.updater.applying {
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    bounded_wrap_label(
                        ui,
                        RichText::new(
                            app.i18n
                                .tr("Đang cài đặt bản cập nhật...", "Applying update..."),
                        )
                        .size(12.5)
                        .strong(),
                        (inner_w - 28.0).max(80.0),
                    );
                });
            } else if app.updater.downloading {
                let task_prog = app.active_tasks.get("app-update").map(|t| &t.progress);
                let pct = task_prog.map(|p| p.percent).unwrap_or(0.0);
                let msg = if app.settings.language == Language::Vi {
                    format!("Đang tải bản cập nhật v{}... ({pct:.0}%)", rel.version)
                } else {
                    format!("Downloading update v{}... ({pct:.0}%)", rel.version)
                };
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    bounded_wrap_label(
                        ui,
                        RichText::new(msg).size(12.5).strong(),
                        (inner_w - 28.0).max(80.0),
                    );
                });
                ui.add_space(5.0);
                paint_glowing_progress_bar(ui, (pct / 100.0).clamp(0.0, 1.0), inner_w, 12.0);
                if let Some(prog) = task_prog {
                    let bytes_line = if prog.total_bytes > 0 {
                        format!(
                            "{} / {} • {}/s",
                            format_bytes(prog.downloaded_bytes),
                            format_bytes(prog.total_bytes),
                            format_bytes(prog.bytes_per_sec)
                        )
                    } else if prog.bytes_per_sec > 0 {
                        format!("{}/s", format_bytes(prog.bytes_per_sec))
                    } else {
                        String::new()
                    };
                    if !bytes_line.is_empty() {
                        ui.add_space(3.0);
                        bounded_wrap_label(
                            ui,
                            RichText::new(bytes_line).size(11.2).weak(),
                            inner_w,
                        );
                    }
                }
                ui.add_space(6.0);
                if danger_icon_button(ui, VectorIcon::Close, app.i18n.tr("Hủy tải", "Cancel"))
                    .clicked()
                {
                    app.click_sfx();
                    app.cancel_app_update_download();
                }
            } else if app.updater.downloaded_file.is_some() {
                let ready_msg = if let Some(deadline) = app.updater.auto_apply_deadline {
                    let secs = deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .as_secs()
                        .saturating_add(1);
                    if app.settings.language == Language::Vi {
                        format!(
                            "Bản cập nhật v{} đã sẵn sàng — Tự cập nhật sau {secs}s",
                            rel.version
                        )
                    } else {
                        format!("Update v{} ready — Restarting in {secs}s", rel.version)
                    }
                } else if app.settings.language == Language::Vi {
                    format!("Bản cập nhật v{} đã sẵn sàng cài đặt", rel.version)
                } else {
                    format!("Update v{} is ready to install", rel.version)
                };
                bounded_wrap_label(ui, RichText::new(ready_msg).size(12.5).strong(), inner_w);

                let sessions_blocking = app.has_active_sessions_blocking_app_update();
                if sessions_blocking {
                    ui.add_space(5.0);
                    bounded_wrap_label(
                        ui,
                        RichText::new(app.i18n.tr(
                            "Cần dừng game, máy chủ hoặc Phòng Online đang mở trước khi cài bản cập nhật.",
                            "Stop active game sessions, local servers, or Online Rooms before installing.",
                        ))
                        .size(11.8)
                        .color(readable_accent_ink(ACCENT_AMBER, dark)),
                        inner_w,
                    );
                }

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let apply_lbl = if cfg!(target_os = "android") {
                        app.i18n.tr("Cài đặt bản cập nhật", "Install Update")
                    } else {
                        app.i18n.tr("Cập nhật ngay", "Update Now")
                    };
                    ui.add_enabled_ui(!sessions_blocking, |ui| {
                        if primary_icon_button(ui, VectorIcon::Sparkles, apply_lbl).clicked() {
                            app.click_sfx();
                            app.apply_verified_app_update();
                        }
                    });
                    if sessions_blocking
                        && danger_icon_button(
                            ui,
                            VectorIcon::Stop,
                            app.i18n.tr("Dừng phiên đang chạy", "Stop Active Sessions"),
                        )
                        .clicked()
                    {
                        app.click_sfx();
                        app.stop_active_sessions_for_update();
                    }
                    #[cfg(not(target_os = "android"))]
                    if app.updater.last_error
                        && secondary_icon_button(
                            ui,
                            VectorIcon::Folder,
                            app.i18n.tr("Mở thư mục bản cập nhật", "Open Update Folder"),
                        )
                        .clicked()
                    {
                        app.click_sfx();
                        app.open_updates_folder();
                    }
                    if app.updater.last_error {
                        if secondary_icon_button(
                            ui,
                            VectorIcon::Sliders,
                            app.i18n.tr("Mở Cài đặt", "Open Settings"),
                        )
                        .clicked()
                        {
                            app.click_sfx();
                            app.updater.dismissed_mandatory_version = Some(rel.version.clone());
                            app.show_settings_modal = true;
                        }
                        if secondary_icon_button(
                            ui,
                            VectorIcon::Close,
                            app.i18n
                                .tr("Tiếp tục ngoại tuyến (Offline)", "Continue Offline"),
                        )
                        .clicked()
                        {
                            app.click_sfx();
                            app.updater.dismissed_mandatory_version = Some(rel.version.clone());
                        }
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    let dl_lbl = if app.updater.last_error {
                        app.i18n.tr("Thử tải lại", "Retry Download")
                    } else {
                        app.i18n.tr("Tải & Cập nhật ngay", "Download & Update Now")
                    };
                    if primary_icon_button(ui, VectorIcon::Download, dl_lbl).clicked() {
                        app.click_sfx();
                        app.download_verified_app_update();
                    }
                    if !rel.html_url.trim().is_empty()
                        && secondary_icon_button(
                            ui,
                            VectorIcon::ExternalLink,
                            app.i18n.tr("Chi tiết", "Details"),
                        )
                        .clicked()
                    {
                        if let Err(err) = crate::dialogs::open_external_url(&rel.html_url) {
                            app.push_toast(crate::state::ToastKind::Error, err.to_string());
                        }
                    }
                    if app.updater.last_error {
                        if secondary_icon_button(
                            ui,
                            VectorIcon::Sliders,
                            app.i18n.tr("Mở Cài đặt", "Open Settings"),
                        )
                        .clicked()
                        {
                            app.click_sfx();
                            app.updater.dismissed_mandatory_version = Some(rel.version.clone());
                            app.show_settings_modal = true;
                        }
                        if secondary_icon_button(
                            ui,
                            VectorIcon::Close,
                            app.i18n
                                .tr("Tiếp tục ngoại tuyến (Offline)", "Continue Offline"),
                        )
                        .clicked()
                        {
                            app.click_sfx();
                            app.updater.dismissed_mandatory_version = Some(rel.version.clone());
                        }
                    }
                });
            }
        },
    );
}

fn render_modpack_update_section(
    app: &mut LauncherAppState,
    ui: &mut egui::Ui,
    item: &MandatoryModpackUpdate,
    launcher_update_pending: bool,
    modal_w: f32,
    idx: usize,
) {
    let dark = ui.visuals().dark_mode;
    let card_w = (modal_w - 30.0).max(110.0);
    let syncing_this = app.git_pack_syncing_id.as_deref() == Some(item.target_key.as_str());
    let any_syncing = app.git_pack_syncing_id.is_some();
    let delta_total =
        item.added_files + item.updated_files + item.removed_files + item.updated_archives;

    gaming_card_3d(
        ui,
        ("mandatory_modpack_update_card", idx, &item.target_key),
        !launcher_update_pending,
        ACCENT_AMBER,
        Margin::same(13),
        |ui| {
            ui.set_width(ui.available_width());
            let inner_w = ui.available_width().min(card_w).max(96.0);

            let heading = if item.display_name == item.pack_name || item.pack_name.is_empty() {
                item.display_name.clone()
            } else {
                format!("{} ({})", item.display_name, item.pack_name)
            };
            bounded_wrap_label(
                ui,
                RichText::new(heading)
                    .size(13.8)
                    .strong()
                    .color(readable_accent_ink(ACCENT_AMBER, dark)),
                inner_w,
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let kind_lbl = if item.is_server {
                    app.i18n.tr("Máy chủ", "Server")
                } else {
                    app.i18n.tr("Profile", "Profile")
                };
                badge(ui, kind_lbl, ACCENT_CYAN);
                badge(
                    ui,
                    &format!("{} → {}", item.current_wave, item.remote_wave),
                    ACCENT_AMBER,
                );
            });

            if delta_total > 0 {
                ui.add_space(4.0);
                let details = if app.settings.language == Language::Vi {
                    format!(
                        "+{} tệp mới · {} cập nhật · -{} gỡ bỏ · {} gói cấu hình",
                        item.added_files,
                        item.updated_files,
                        item.removed_files,
                        item.updated_archives
                    )
                } else {
                    format!(
                        "+{} added · {} updated · -{} removed · {} bundle(s)",
                        item.added_files,
                        item.updated_files,
                        item.removed_files,
                        item.updated_archives
                    )
                };
                bounded_wrap_label(ui, RichText::new(details).size(11.8).weak(), inner_w);
            }

            if let Some(err_txt) = app.git_pack_sync_errors.get(&item.target_key) {
                if !syncing_this {
                    ui.add_space(5.0);
                    bounded_wrap_label(
                        ui,
                        RichText::new(err_txt).size(11.8).color(ACCENT_RED),
                        inner_w,
                    );
                }
            }

            ui.add_space(8.0);
            if syncing_this {
                let task_prog = app.active_tasks.get("git-pack-sync").map(|t| &t.progress);
                let pct = task_prog.map(|p| p.percent).unwrap_or(0.0);
                let msg = if app.settings.language == Language::Vi {
                    format!("Đang cập nhật Modpack... ({pct:.0}%)")
                } else {
                    format!("Updating Modpack... ({pct:.0}%)")
                };
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    bounded_wrap_label(
                        ui,
                        RichText::new(msg).size(12.2).strong(),
                        (inner_w - 28.0).max(80.0),
                    );
                });
                ui.add_space(4.0);
                paint_glowing_progress_bar(ui, (pct / 100.0).clamp(0.0, 1.0), inner_w, 12.0);
                if let Some(prog) = task_prog {
                    let detail = if prog.total_files > 0 {
                        format!(
                            "{} ({}/{})",
                            prog.message, prog.completed_files, prog.total_files
                        )
                    } else {
                        prog.message.clone()
                    };
                    if !detail.is_empty() {
                        ui.add_space(2.0);
                        bounded_wrap_label(ui, RichText::new(detail).size(11.2).weak(), inner_w);
                    }
                }
                ui.add_space(6.0);
                if danger_icon_button(ui, VectorIcon::Close, app.i18n.tr("Hủy đồng bộ", "Cancel"))
                    .clicked()
                {
                    app.click_sfx();
                    app.cancel_git_pack_sync();
                }
            } else if launcher_update_pending {
                bounded_wrap_label(
                    ui,
                    RichText::new(app.i18n.tr(
                        "Hãy hoàn tất cập nhật Launcher ở trên trước, sau đó cập nhật Modpack này.",
                        "Complete the Launcher update above first, then update this Modpack.",
                    ))
                    .size(11.6)
                    .weak(),
                    inner_w,
                );
            } else if item.is_running {
                bounded_wrap_label(
                    ui,
                    RichText::new(app.i18n.tr(
                        "Phiên này đang chạy — cần dừng trước khi áp dụng cập nhật Modpack.",
                        "This session is currently running — stop it before updating the Modpack.",
                    ))
                    .size(11.8)
                    .color(readable_accent_ink(ACCENT_AMBER, dark)),
                    inner_w,
                );
                ui.add_space(6.0);
                if danger_icon_button(
                    ui,
                    VectorIcon::Stop,
                    app.i18n.tr("Dừng phiên đang chạy", "Stop Running Session"),
                )
                .clicked()
                {
                    app.click_sfx();
                    app.stop_running_target_for_update(item.is_server, &item.target_id);
                }
            } else {
                ui.add_enabled_ui(!any_syncing, |ui| {
                    if primary_icon_button(
                        ui,
                        VectorIcon::GitBranch,
                        app.i18n.tr("Cập nhật Modpack ngay", "Update Modpack Now"),
                    )
                    .clicked()
                    {
                        app.click_sfx();
                        if item.is_server {
                            app.start_git_pack_sync_for_server(item.target_id.clone());
                        } else {
                            app.start_git_pack_sync_for_profile(item.target_id.clone());
                        }
                    }
                });
            }
        },
    );
}

fn compact_release_notes(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("**Full Changelog**") {
            continue;
        }
        let cleaned = trimmed.trim_start_matches('#').trim();
        if cleaned.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(cleaned);
        if out.chars().count() >= max_chars {
            let truncated: String = out.chars().take(max_chars).collect();
            return format!("{}...", truncated.trim_end());
        }
    }
    out
}

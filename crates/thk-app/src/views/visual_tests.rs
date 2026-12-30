use super::*;
use crate::state::HomeTab;
use egui_kittest::{
    kittest::{NodeT, Queryable},
    Harness, SnapshotOptions,
};
use thk_core::models::{AccentPreset, ServerEngine, ThemeMode};

// Concurrent snapshot renderers caused a native d3d10warp.dll access violation on Windows.
static VISUAL_RENDER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn harness_themed<'a>(
    width: f32,
    height: f32,
    theme: ThemeMode,
    render: impl FnMut(&mut egui::Ui) + 'a,
) -> Harness<'a> {
    let egui_theme = match theme {
        ThemeMode::Dark => egui::Theme::Dark,
        ThemeMode::Light => egui::Theme::Light,
    };
    let mut harness = Harness::builder()
        .with_size(vec2(width, height))
        .with_pixels_per_point(1.0)
        .with_theme(egui_theme)
        .with_os(egui::os::OperatingSystem::Windows)
        .with_options(SnapshotOptions::new().threshold(0.0).max_failed_pixels(0))
        .with_context_setup(move |ctx| {
            crate::theme::install_unicode_fonts(ctx);
            crate::theme::apply_theme(ctx, theme, AccentPreset::Emerald);
        })
        .build_ui(render);
    harness.input_mut().time = Some(1.0);
    harness.run_steps(3);
    harness
}

fn harness<'a>(width: f32, height: f32, render: impl FnMut(&mut egui::Ui) + 'a) -> Harness<'a> {
    harness_themed(width, height, ThemeMode::Light, render)
}

fn with_isolated_app(language: Language, test: impl FnOnce(&mut crate::state::LauncherAppState)) {
    let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("Temp/opencode")
        .join(format!("thk-scroll-test-{}", uuid::Uuid::new_v4()));
    let paths = thk_core::AppPaths::from_root(root.clone()).unwrap();
    let db = std::sync::Arc::new(thk_core::Database::open_in_memory().unwrap());
    let mut settings = db.load_settings().unwrap();
    settings.language = language;
    settings.auto_check_updates = false;
    settings.music_enabled = false;
    settings.discord_rpc_enabled = false;
    db.save_settings(&settings).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut app = crate::state::LauncherAppState::initialize(
        runtime.handle().clone(),
        egui::Context::default(),
        paths,
        db,
        None,
    )
    .unwrap();
    test(&mut app);
    app.audio.shutdown();
    drop(app);
    drop(runtime);
    std::fs::remove_dir_all(root).unwrap();
}

fn scroll_until_visible(harness: &mut Harness<'_>, label: &str, viewport: Rect) {
    // Snapshot time is fixed; wheel smoothing needs advancing frame time.
    harness.input_mut().time = None;
    assert!(harness
        .query_by_role_and_label(egui::Role::Button, label)
        .is_none_or(|node| !viewport.contains_rect(node.rect())));
    for _ in 0..30 {
        harness.input_mut().events.extend([
            egui::Event::PointerMoved(viewport.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -150.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        harness.run_steps(8);
        if harness
            .query_by_role_and_label(egui::Role::Button, label)
            .is_some_and(|node| viewport.contains_rect(node.rect()))
        {
            return;
        }
    }
    panic!("Action never became fully visible after scrolling: {label}; viewport={viewport:?}; action={:?}", harness.query_by_role_and_label(egui::Role::Button, label).map(|node| node.rect()));
}

fn ensure_button_scrolled_into_view(harness: &mut Harness<'_>, label: &str, viewport: Rect) {
    if harness
        .query_by_role_and_label(egui::Role::Button, label)
        .is_some_and(|node| viewport.contains_rect(node.rect()))
    {
        return;
    }
    scroll_until_visible(harness, label, viewport);
}

#[test]
fn accounts_pkce_disclosure_handles_accesskit_actions() {
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            let title = app
                .i18n
                .tr(
                    "Nâng cao: Đăng nhập Loopback PKCE với Azure Client ID riêng",
                    "Advanced: Loopback PKCE Sign-In with Custom Azure Client ID",
                )
                .to_owned();
            let start = app
                .i18n
                .tr("Mở cổng Loopback PKCE", "Start Loopback PKCE")
                .to_owned();
            for width in [300.0, 450.0, 710.0, 1000.0] {
                let mut harness = harness(width, 1800.0, |ui| {
                    crate::views::accounts::render_accounts_view(app, ui, None);
                    assert!(ui.min_rect().right() <= width, "Accounts overflow: {width}");
                });
                harness.input_mut().time = None;
                for (action, expanded) in [
                    (egui::accesskit::Action::Expand, true),
                    (egui::accesskit::Action::Expand, true),
                    (egui::accesskit::Action::Collapse, false),
                    (egui::accesskit::Action::Collapse, false),
                    (egui::accesskit::Action::Click, true),
                    (egui::accesskit::Action::Click, false),
                ] {
                    let (target_node, target_tree) = harness
                        .get_by_role_and_label(egui::Role::DisclosureTriangle, &title)
                        .accesskit_node()
                        .locate();
                    harness
                        .input_mut()
                        .events
                        .push(egui::Event::AccessKitActionRequest(
                            egui::accesskit::ActionRequest {
                                action,
                                target_node,
                                target_tree,
                                data: None,
                            },
                        ));
                    harness.run_steps(12);
                    let header =
                        harness.get_by_role_and_label(egui::Role::DisclosureTriangle, &title);
                    for supported in [
                        egui::accesskit::Action::Expand,
                        egui::accesskit::Action::Collapse,
                        egui::accesskit::Action::Click,
                    ] {
                        assert!(header.accesskit_node().data().supports_action(supported));
                    }
                    assert_eq!(
                        header.accesskit_node().data().is_expanded(),
                        Some(expanded),
                        "{language:?}, {width}, {action:?}"
                    );
                    assert!(
                        header.rect().right() <= width,
                        "PKCE title overflow: {width}"
                    );
                    assert_eq!(
                        harness
                            .query_by_role_and_label(egui::Role::Button, &start)
                            .is_some(),
                        expanded
                    );
                }
            }
        });
    }
}

#[test]
fn navigation_scroll_reaches_visible_settings_and_opens_modal() {
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            let label = app.i18n.t("nav.settings").to_owned();
            let mut harness = harness(600.0, 250.0, |ui| {
                crate::views::render_left_nav_rail(
                    app,
                    ui,
                    crate::views::SafeAreaInsets::default(),
                );
            });
            scroll_until_visible(
                &mut harness,
                &label,
                Rect::from_min_size(pos2(0.0, 0.0), vec2(236.0, 250.0)),
            );
            harness
                .get_by_role_and_label(egui::Role::Button, &label)
                .click();
            harness.run_steps(3);
            drop(harness);
            assert!(app.show_settings_modal);
        });
    }
}

#[test]
fn accounts_scroll_reaches_visible_selection_and_persists_isolated_account() {
    use thk_core::models::{Account, AccountType, SkinVariant};

    for language in [Language::Vi, Language::En] {
        for width in [300.0, 450.0, 710.0, 1000.0] {
            with_isolated_app(language, |app| {
                // A synthetic offline account in an isolated database; no stored credentials.
                let account = Account {
                    id: "scroll-account".into(),
                    username: "ScrollTestPlayer".into(),
                    uuid: "00000000-0000-0000-0000-000000000000".into(),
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
                    created_at: 0,
                };
                app.db.upsert_account(&account).unwrap();
                app.accounts.accounts = vec![account];
                app.accounts.selected_account_id = None;
                let label = app.i18n.tr("Chọn", "Select").to_owned();
                let mut harness = harness(width, 250.0, |ui| {
                    crate::views::accounts::render_accounts_view(app, ui, None);
                    assert!(
                        ui.min_rect().right() <= width,
                        "accounts overflow at {width}"
                    );
                });
                scroll_until_visible(
                    &mut harness,
                    &label,
                    Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 250.0)),
                );
                harness
                    .get_by_role_and_label(egui::Role::Button, &label)
                    .click();
                harness.run_steps(3);
                drop(harness);
                assert_eq!(
                    app.accounts.selected_account_id.as_deref(),
                    Some("scroll-account")
                );
                assert_eq!(
                    app.db.get_kv("selected_account_id").unwrap().as_deref(),
                    Some("scroll-account")
                );
                assert_eq!(app.db.list_accounts().unwrap().len(), 1);
            });
        }
    }
}

#[test]
fn navigation_cards_expose_named_buttons_and_activate() {
    for language in [Language::Vi, Language::En] {
        let i18n = I18n::new(language);
        for section in [
            crate::state::ActiveSection::Home,
            crate::state::ActiveSection::Modpacks,
            crate::state::ActiveSection::Servers,
            crate::state::ActiveSection::Accounts,
        ] {
            let key = match section {
                crate::state::ActiveSection::Home => "nav.home",
                crate::state::ActiveSection::Modpacks => "nav.modpacks",
                crate::state::ActiveSection::Servers => "nav.servers",
                crate::state::ActiveSection::Accounts => "nav.accounts",
            };
            let label = i18n.t(key);
            for selected in [false, true] {
                let activations = std::cell::Cell::new(0);
                let mut harness = harness(236.0, 120.0, |ui| {
                    if crate::views::section_navigation_card(
                        ui,
                        section,
                        label,
                        crate::fx3d::Icon3dKind::HomePortal,
                        crate::theme::ACCENT_EMERALD,
                        selected,
                    )
                    .clicked()
                    {
                        activations.set(activations.get() + 1);
                    }
                });
                let button = harness.get_by_role(egui::Role::Button);
                let node = button.accesskit_node();
                assert_eq!(node.label().as_deref(), Some(label));
                assert_eq!(node.toggled(), None);
                assert_eq!(
                    node.aria_current(),
                    Some(if selected {
                        egui::accesskit::AriaCurrent::Page
                    } else {
                        egui::accesskit::AriaCurrent::False
                    })
                );
                assert_eq!(node.is_selected(), None);
                assert!(node.data().supports_action(egui::accesskit::Action::Click));
                button.click();
                harness.run_steps(3);
                assert_eq!(activations.get(), 1, "pointer navigation: {label}");
                harness.get_by_role(egui::Role::Button).click_accesskit();
                harness.run_steps(3);
                assert_eq!(activations.get(), 2, "accessible navigation: {label}");
            }
        }
    }
}

#[test]
fn saved_accounts_fit_and_actions_activate_without_side_effects() {
    use crate::views::accounts::saved_account_card_ui;
    use thk_core::models::{Account, AccountType, SkinVariant};

    // Synthetic account used only to exercise rendering; no credentials or database access.
    let mut account = Account {
        id: "layout-account".into(),
        username: "LayoutTestPlayer".into(),
        uuid: "00000000-0000-0000-0000-000000000000".into(),
        account_type: AccountType::Offline,
        skin_variant: SkinVariant::Wide,
        skin_url: None,
        cape_url: None,
        custom_skin_path: None,
        custom_cape_path: Some("layout-only-cape.png".into()),
        custom_elytra_path: None,
        custom_model_path: None,
        custom_model_engine: None,
        token_expires_at: None,
        oauth_client_id: None,
        created_at: 0,
    };
    for language in [Language::Vi, Language::En] {
        let i18n = I18n::new(language);
        for account_type in [AccountType::Offline, AccountType::Microsoft] {
            account.account_type = account_type;
            for selected in [false, true] {
                for width in [300.0, 450.0, 710.0] {
                    let select = std::cell::Cell::new(0);
                    let delete = std::cell::Cell::new(0);
                    let refresh = std::cell::Cell::new(0);
                    let mut harness = harness(width, 500.0, |ui| {
                        let actions = saved_account_card_ui(ui, &account, selected, &i18n);
                        select.set(select.get() + usize::from(actions.select));
                        delete.set(delete.get() + usize::from(actions.delete));
                        refresh.set(refresh.get() + usize::from(actions.refresh));
                        assert!(
                            ui.min_rect().right() <= width,
                            "account exceeds {width}: {:?}",
                            ui.min_rect()
                        );
                    });
                    let provider_label = match account_type {
                        AccountType::Microsoft => {
                            i18n.tr("Microsoft Bản quyền", "Microsoft Official")
                        }
                        AccountType::Offline => "Offline + Skin",
                    };
                    for text in ["wide", "Cape", provider_label] {
                        let rect = harness.get_by_label(text).rect();
                        assert!(rect.right() <= width);
                        assert!(rect.height() < 30.0, "account badge wraps: {text}");
                    }
                    let label = if selected {
                        i18n.t("common.delete")
                    } else {
                        i18n.tr("Chọn", "Select")
                    };
                    let action = harness.get_by_label(label);
                    assert!(action.rect().right() <= width);
                    action.click();
                    harness.run_steps(3);
                    if selected {
                        assert_eq!(delete.get(), 1);
                    } else {
                        assert_eq!(select.get(), 1);
                    }
                    if selected && account_type == AccountType::Microsoft {
                        let sync = harness
                            .get_by_label(i18n.tr("Đồng bộ Token & Skin", "Sync Token & Skin"));
                        assert!(sync.rect().right() <= width);
                        assert!(!sync.rect().intersects(harness.get_by_label(label).rect()));
                        sync.click_accesskit();
                        harness.run_steps(3);
                        assert_eq!(refresh.get(), 1);
                    }
                    harness
                        .get_by_role(egui::Role::RadioButton)
                        .click_accesskit();
                    harness.run_steps(3);
                    assert_eq!(select.get(), if selected { 1 } else { 2 });
                }
            }
        }
    }
}

// Deliberately synthetic UI fixture; never read the user's database or start a server.
fn server_fixture() -> ManagedServer {
    ManagedServer {
        id: "visual-test-server".into(),
        name: "Visual Test SMP".into(),
        engine: ServerEngine::Paper,
        game_version: "1.21.4".into(),
        server_dir: std::path::PathBuf::from("visual-test-not-a-real-server"),
        is_custom_dir: false,
        port: 25565,
        ram_min_mb: 1024,
        ram_max_mb: 4096,
        java_path: None,
        jvm_flags: String::new(),
        jar_file: "paper-1.21.4.jar".into(),
        created_at: 0,
    }
}

#[test]
fn visual_servers_header_and_command() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let mut snapshots = egui_kittest::SnapshotResults::new();
    for (language, locale) in [(Language::Vi, "vi"), (Language::En, "en")] {
        for (width, size) in [(450.0, "minimum"), (710.0, "default")] {
            for (runtime, status) in [
                (ServerRuntimeState::Offline, "offline"),
                (ServerRuntimeState::Online, "online"),
            ] {
                let i18n = I18n::new(language);
                let server = server_fixture();
                let mut input = String::new();
                let mut harness = harness(width, 330.0, |ui| {
                    server_header_ui(ui, &server, runtime, &ServerResourceStats::default(), &i18n);
                    ui.add_space(12.0);
                    server_command_ui(ui, &mut input, &i18n);
                    assert!(ui.min_rect().right() <= ui.max_rect().right() + 0.5);
                    assert!(ui.min_rect().bottom() <= ui.max_rect().bottom() + 0.5);
                });
                let clear = harness
                    .get_by_label(i18n.tr("Xoá màn hình", "Clear"))
                    .rect();
                let send = harness.get_by_label(i18n.tr("Gửi lệnh", "Send")).rect();
                assert!(clear.right() <= width);
                assert!(clear.bottom() <= 330.0);
                assert!(!clear.intersects(send));
                let port = harness.get_by_label("Port 25565").rect();
                assert!(port.right() <= width);
                assert!(port.height() < 30.0);
                let name = harness.get_by_label("Visual Test SMP").rect();
                let folder = harness.get_by_label(i18n.tr("Thư mục", "Folder")).rect();
                assert!(folder.top() >= name.bottom());
                harness.snapshot(format!("servers_{locale}_{size}_{status}"));
                snapshots.extend(harness.take_snapshot_results());
            }
        }
    }
}

#[test]
fn visual_profile_tabs() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let mut snapshots = egui_kittest::SnapshotResults::new();
    for (language, locale) in [(Language::Vi, "vi"), (Language::En, "en")] {
        for (width, size) in [(450.0, "minimum"), (710.0, "default")] {
            let i18n = I18n::new(language);
            let mut current = HomeTab::General;
            let mut harness = harness(width, 150.0, |ui| {
                if let Some(next) = crate::views::home::profile_tabs_ui(ui, &i18n, current) {
                    current = next;
                }
                assert!(ui.min_rect().right() <= ui.max_rect().right() + 0.5);
            });
            harness.snapshot(format!("profile_tabs_{locale}_{size}"));
            snapshots.extend(harness.take_snapshot_results());
            harness.get_by_label(i18n.t("home.tab.logs")).click();
            harness.run_steps(3);
            drop(harness);
            assert_eq!(current, HomeTab::Logs);
        }
    }
}

#[test]
fn visual_profile_hero() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    use crate::views::home::{profile_hero_ui, ProfileHeroUi};
    use thk_core::models::{GameProfile, LoaderType};

    // Synthetic profile and preview geometry; no personal database or 3D renderer.
    let profile = GameProfile {
        id: "visual-profile".into(),
        name: "Visual Test Profile".into(),
        game_version: "1.21.4".into(),
        loader: LoaderType::Vanilla,
        loader_version: None,
        instance_path: "visual-test-not-a-real-profile".into(),
        is_custom_path: false,
        ram_mb: 4096,
        java_path: None,
        jvm_args: String::new(),
        auto_perf_mods: false,
        icon_url: None,
        window_width: Some(1280),
        window_height: Some(720),
        fullscreen: false,
        use_server_skin: false,
        multicore_boot_booster: true,
        total_play_seconds: 456,
        session_count: 2,
        crash_count: 0,
        last_played_at: None,
        created_at: 0,
    };
    let mut snapshots = egui_kittest::SnapshotResults::new();
    for (language, locale) in [(Language::Vi, "vi"), (Language::En, "en")] {
        for (width, size) in [(450.0, "minimum"), (710.0, "default")] {
            for is_running in [false, true] {
                let i18n = I18n::new(language);
                let mut activated = false;
                let mut harness = harness(width, 340.0, |ui| {
                    let actions = profile_hero_ui(
                        ui,
                        &ProfileHeroUi {
                            profile: &profile,
                            i18n: &i18n,
                            icon: None,
                            accounts: &[],
                            selected_account_id: None,
                            is_running,
                            live_instances: &[],
                        },
                        |ui| {
                            ui.allocate_exact_size(vec2(142.0, 154.0), egui::Sense::hover());
                            ui.add_space(8.0);
                        },
                    );
                    activated |= actions.launch_or_stop;
                    assert!(
                        ui.min_rect().right() <= width,
                        "hero bounds {:?}, width {width}",
                        ui.min_rect()
                    );
                    assert!(ui.min_rect().bottom() <= 340.0);
                });
                let action_label = i18n.t(if is_running { "home.stop" } else { "home.play" });
                let button = harness.get_by_label(action_label).rect();
                assert!(button.right() <= width);
                assert!(button.bottom() <= 340.0);
                for text in ["MC 1.21.4", "Vanilla", "4096 MB RAM", "1280×720", "7m 36s"] {
                    let badge = harness.get_by_label(text).rect();
                    assert!(badge.right() <= width, "{text} exceeds {width}");
                    assert!(badge.height() < 30.0, "{text} wraps vertically");
                    assert!(
                        button.top() >= badge.bottom(),
                        "{text} overlaps launch/stop"
                    );
                }
                let folder = harness.get_by_label(i18n.t("home.open_folder")).rect();
                assert!(button.top() >= folder.bottom());
                let status = if is_running { "running" } else { "idle" };
                harness.snapshot(format!("profile_hero_{locale}_{size}_{status}"));
                snapshots.extend(harness.take_snapshot_results());
                harness.get_by_label(action_label).click();
                harness.run_steps(3);
                drop(harness);
                assert!(activated);
            }
        }
    }
}

fn project_fixture() -> thk_mods::ProjectSummary {
    use thk_core::models::{ContentKind, ProviderSource};
    // Synthetic layout fixture, not a claim about a real catalog project.
    thk_mods::ProjectSummary {
        provider: ProviderSource::Modrinth,
        project_id: "layout-test".into(),
        slug: "layout-test".into(),
        title: "Layout Test Modpack With A Long Title".into(),
        summary: "A deliberately long test description to exercise wrapping within the result card, without moving any actions beyond its bounds.".into(),
        author: "Layout Test Author".into(),
        downloads: 1234567,
        icon_url: None,
        categories: vec!["adventure".into(), "fabric".into(), "optimization".into(), "multiplayer".into()],
        updated_at: Some("2026-11-06T00:00:00Z".into()),
        content_kind: ContentKind::Modpack,
    }
}

#[test]
fn project_list_badges_and_actions_fit_at_multiple_scales() {
    let hit = project_fixture();
    for language in [Language::Vi, Language::En] {
        let i18n = I18n::new(language);
        for scale in [1.0, 1.25, 1.5] {
            for physical_width in [450.0, 710.0] {
                let width = physical_width / scale;
                let mut activated = false;
                let mut harness = harness(width, 700.0, |ui| {
                    let (install, _) = crate::views::modpacks::project_list_card_ui(
                        ui,
                        &hit,
                        None,
                        crate::theme::ACCENT_EMERALD,
                        &i18n,
                    );
                    activated |= install;
                    assert!(
                        ui.min_rect().right() <= width,
                        "list exceeds {width}: {:?}",
                        ui.min_rect()
                    );
                });
                for label in ["adventure", "fabric", "optimization", "multiplayer"] {
                    let rect = harness.get_by_label(label).rect();
                    assert!(rect.height() < 25.0, "badge {label} wraps: {rect:?}");
                    assert!(rect.right() <= width);
                }
                let install = harness.get_by_label(i18n.tr("Cài đặt", "Install")).rect();
                let detail = harness.get_by_label(i18n.tr("Chi tiết", "Details")).rect();
                assert!(!install.intersects(detail));
                assert!(install.right() <= width && detail.right() <= width);
                harness.get_by_label(i18n.tr("Cài đặt", "Install")).click();
                harness.run_steps(3);
                drop(harness);
                assert!(activated);
            }
        }
    }
}

#[test]
fn project_grid_badges_and_install_fit_narrow_columns() {
    let hit = project_fixture();
    for language in [Language::Vi, Language::En] {
        let i18n = I18n::new(language);
        for width in [240.0, 265.0, 310.0, 450.0] {
            let mut activated = false;
            let mut harness = harness(width, 700.0, |ui| {
                let card_width = ui.available_width();
                let (install, _) = crate::views::modpacks::project_grid_card_ui(
                    ui,
                    &hit,
                    None,
                    card_width,
                    crate::theme::ACCENT_EMERALD,
                    &i18n,
                );
                activated |= install;
                assert!(
                    ui.min_rect().right() <= width,
                    "grid exceeds {width}: {:?}",
                    ui.min_rect()
                );
            });
            for label in ["adventure", "fabric"] {
                let rect = harness.get_by_label(label).rect();
                assert!(rect.height() < 25.0);
                assert!(rect.right() <= width);
            }
            harness.get_by_label(i18n.tr("Cài", "Install")).click();
            harness.run_steps(3);
            drop(harness);
            assert!(activated);
        }
    }
}

#[test]
fn workspace_panels_and_modals_support_pointer_drag_resize() {
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        let mut srv = server_fixture();
        srv.name = "Cisco's Fantasy Medieval RPG [Ultimate] Server".into();
        app.servers.selected_server_id = Some(srv.id.clone());
        app.servers.servers = vec![srv];

        let create_btn_label = app.i18n.t("server.create").to_owned();
        let mut panel_harness = harness(1240.0, 780.0, |ui| {
            crate::views::servers::render_servers_view(app, ui);
            crate::views::modals::render_all_modals(app, ui.ctx());
        });
        panel_harness.input_mut().time = None;

        let init_btn_rect = panel_harness
            .get_by_role_and_label(egui::Role::Button, &create_btn_label)
            .rect();
        assert!(init_btn_rect.right() <= 262.0);

        let start_divider = pos2(262.0, 320.0);
        let target_divider = pos2(520.0, 320.0);
        panel_harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(start_divider));
        panel_harness.run_steps(2);
        panel_harness
            .input_mut()
            .events
            .push(egui::Event::PointerButton {
                pos: start_divider,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        panel_harness.run_steps(2);
        panel_harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(target_divider));
        panel_harness.run_steps(4);
        panel_harness
            .input_mut()
            .events
            .push(egui::Event::PointerButton {
                pos: target_divider,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        panel_harness.run_steps(3);

        let stretched_btn_rect = panel_harness
            .get_by_role_and_label(egui::Role::Button, &create_btn_label)
            .rect();
        assert!(
            stretched_btn_rect.right() > 480.0,
            "sidebar failed to stretch past 350pt ceiling: {stretched_btn_rect:?}"
        );
        drop(panel_harness);

        app.show_new_server_modal = true;
        let win_title = app
            .i18n
            .tr(
                "Tạo Máy Chủ Minecraft Cục Bộ",
                "Create Local Minecraft Server",
            )
            .to_owned();
        let cancel_lbl = app.i18n.t("common.cancel").to_owned();
        let mut modal_harness = Harness::builder()
            .with_size(vec2(1240.0, 860.0))
            .with_pixels_per_point(1.0)
            .with_theme(egui::Theme::Dark)
            .with_os(egui::os::OperatingSystem::Windows)
            .with_accessibility_check(false)
            .with_context_setup(|ctx| {
                crate::theme::install_unicode_fonts(ctx);
                crate::theme::apply_theme(ctx, ThemeMode::Dark, AccentPreset::Emerald);
            })
            .build_ui(|ui| {
                crate::views::modals::render_all_modals(app, ui.ctx());
            });
        modal_harness.run_steps(3);
        modal_harness.input_mut().time = None;

        let modal_rect_init = modal_harness
            .get_by_role_and_label(egui::Role::Window, &win_title)
            .rect();
        let corner_start = modal_harness
            .get_by_role_and_label(egui::Role::Splitter, "Resize window bottom-right corner")
            .rect()
            .center();
        let corner_end = corner_start + vec2(150.0, 100.0);
        modal_harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(corner_start));
        modal_harness.run_steps(2);
        modal_harness
            .input_mut()
            .events
            .push(egui::Event::PointerButton {
                pos: corner_start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        modal_harness.run_steps(2);
        modal_harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(corner_end));
        modal_harness.run_steps(4);
        modal_harness
            .input_mut()
            .events
            .push(egui::Event::PointerButton {
                pos: corner_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        modal_harness.run_steps(3);

        let modal_rect_after = modal_harness
            .get_by_role_and_label(egui::Role::Window, &win_title)
            .rect();
        assert!(
            modal_rect_after.width() >= modal_rect_init.width() + 140.0
                && modal_rect_after.height() >= modal_rect_init.height() + 90.0,
            "modal did not resize on both axes: before={modal_rect_init:?}, after={modal_rect_after:?}"
        );
        let cancel_rect_after = modal_harness
            .get_by_role_and_label(egui::Role::Button, &cancel_lbl)
            .rect();
        assert!(
            modal_rect_after.contains_rect(cancel_rect_after),
            "cancel button escaped resized modal: modal={modal_rect_after:?}, cancel={cancel_rect_after:?}"
        );
    });
}

#[test]
fn server_network_copy_restart_and_console_command_regression() {
    use thk_network::{VirtualPortHostInfo, VirtualPortHostStatus};

    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        let srv = server_fixture();
        let srv_id = srv.id.clone();
        let room_code = format!("thk1_{}", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789".repeat(4));
        app.servers.selected_server_id = Some(srv_id.clone());
        app.servers.servers = vec![srv.clone()];
        app.servers.active_tab = ServerTab::Network;
        app.servers
            .server_states
            .insert(srv_id.clone(), ServerRuntimeState::Starting);
        app.servers.server_virtual_hosts.insert(
            srv_id,
            VirtualPortHostStatus::Running(VirtualPortHostInfo {
                local_port: 25565,
                room_code: room_code.clone(),
                node_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
                relay_connected: true,
                active_streams: 2,
            }),
        );

        let restart_lbl = app.i18n.t("server.restart").to_owned();
        let copy_lbl = app
            .i18n
            .tr("Sao chép Mã Phòng", "Copy Room Code")
            .to_owned();

        let mut net_harness = harness(1240.0, 820.0, |ui| {
            crate::views::servers::render_servers_view(app, ui);
        });
        net_harness.input_mut().time = None;

        let endpoint_rect = net_harness.get_by_label("127.0.0.1:25565").rect();
        assert!(endpoint_rect.width() > 20.0);

        let restart_rect = net_harness
            .get_by_role_and_label(egui::Role::Button, &restart_lbl)
            .rect();
        assert!(restart_rect.width() > 20.0);

        ensure_button_scrolled_into_view(
            &mut net_harness,
            &copy_lbl,
            Rect::from_min_size(pos2(240.0, 20.0), vec2(960.0, 780.0)),
        );
        let copy_pos = net_harness
            .get_by_role_and_label(egui::Role::Button, &copy_lbl)
            .rect()
            .center();
        net_harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(copy_pos));
        net_harness.run_steps(1);
        net_harness
            .input_mut()
            .events
            .push(egui::Event::PointerButton {
                pos: copy_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        net_harness.step();
        net_harness
            .input_mut()
            .events
            .push(egui::Event::PointerButton {
                pos: copy_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        net_harness.step();
        let copied = net_harness
            .output()
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(t) if t == &room_code));
        drop(net_harness);

        assert!(copied, "Copy Room Code button must emit CopyText command");
        assert!(
            app.toasts.iter().any(|t| t.text.contains("thk1_")),
            "Copy Room Code button must push confirmation toast"
        );
    });

    let i18n = I18n::new(Language::Vi);
    let mut cmd_text = "/list".to_string();
    let submitted_count = std::cell::Cell::new(0usize);
    let send_lbl = i18n.tr("Gửi lệnh", "Send").to_owned();
    let mut cmd_harness = harness(700.0, 140.0, |ui| {
        let (send, _) = server_command_ui(ui, &mut cmd_text, &i18n);
        if send {
            submitted_count.set(submitted_count.get() + 1);
        }
    });
    cmd_harness.get_by_label(&send_lbl).click();
    cmd_harness.run_steps(2);
    assert_eq!(
        submitted_count.get(),
        1,
        "Send button must trigger command submission and keep focus"
    );
    cmd_harness.key_press(egui::Key::Enter);
    cmd_harness.run_steps(2);
    drop(cmd_harness);
    assert_eq!(
        submitted_count.get(),
        2,
        "Enter key must also trigger command submission"
    );
}

#[test]
fn server_cpu_telemetry_and_cores_fit_across_widths_and_locales() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let server = server_fixture();
    let stats = ServerResourceStats {
        cpu_percent: 37.5,
        used_cores: 3.0,
        logical_cores: 8,
        allowed_cores: 8,
        cpu_model: "MediaTek MT6991".into(),
        ram_mb: 1536,
        uptime_secs: 725,
        online_players: 3,
        max_players: 20,
        ..ServerResourceStats::default()
    };

    for (language, cores_word) in [(Language::Vi, "lõi"), (Language::En, "cores")] {
        let i18n = I18n::new(language);
        let low_load = ServerResourceStats {
            cpu_percent: 0.6,
            used_cores: 0.05,
            logical_cores: 8,
            allowed_cores: 6,
            cpu_model: "AMD Ryzen 7 7840HS".into(),
            ..ServerResourceStats::default()
        };
        assert_eq!(
            format_cpu_usage_label(&low_load, &i18n),
            format!("CPU 0.6% (0.05/8 {cores_word})")
        );

        for width in [450.0, 710.0] {
            let mut input_off = String::new();
            let offline_harness = harness(width, 330.0, |ui| {
                server_header_ui(ui, &server, ServerRuntimeState::Offline, &stats, &i18n);
                ui.add_space(12.0);
                server_command_ui(ui, &mut input_off, &i18n);
                assert!(ui.min_rect().right() <= ui.max_rect().right() + 0.5);
                assert!(ui.min_rect().bottom() <= ui.max_rect().bottom() + 0.5);
            });
            let cpu_off_rect = offline_harness.get_by_label("CPU: MediaTek MT6991").rect();
            let cores_off_lbl = format!("8 {cores_word}");
            let cores_off_rect = offline_harness.get_by_label(&cores_off_lbl).rect();
            assert!(cpu_off_rect.right() <= width + 0.5);
            assert!(cores_off_rect.right() <= width + 0.5);
            drop(offline_harness);

            let mut input_on = String::new();
            let online_harness = harness(width, 330.0, |ui| {
                server_header_ui(ui, &server, ServerRuntimeState::Online, &stats, &i18n);
                ui.add_space(12.0);
                server_command_ui(ui, &mut input_on, &i18n);
                assert!(ui.min_rect().right() <= ui.max_rect().right() + 0.5);
                assert!(ui.min_rect().bottom() <= ui.max_rect().bottom() + 0.5);
            });
            let soc_badge_rect = online_harness.get_by_label("MediaTek MT6991").rect();
            let cpu_on_lbl = format!("CPU 37.5% (3.0/8 {cores_word})");
            let cpu_on_rect = online_harness.get_by_label(&cpu_on_lbl).rect();
            assert!(soc_badge_rect.right() <= width + 0.5);
            assert!(cpu_on_rect.right() <= width + 0.5);
            drop(online_harness);
        }
    }

    let desktop_cpu = CpuHardwareInfo {
        model_name: "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics".into(),
        short_model: "AMD Ryzen 7 7840HS".into(),
        logical_cores: 16,
        physical_cores: Some(8),
    };
    let affinity_stats = ServerResourceStats {
        cpu_percent: 25.0,
        used_cores: 4.0,
        logical_cores: 16,
        allowed_cores: 12,
        cpu_model: "AMD Ryzen 7 7840HS".into(),
        ..ServerResourceStats::default()
    };
    let i18n_vi = I18n::new(Language::Vi);
    let row_harness = harness(760.0, 120.0, |ui| {
        egui::Grid::new("test_cpu_row_grid")
            .num_columns(2)
            .show(ui, |ui| {
                server_system_cpu_row_ui(
                    ui,
                    &desktop_cpu,
                    ServerRuntimeState::Online,
                    Some(&affinity_stats),
                    &i18n_vi,
                );
                ui.end_row();
            });
    });
    assert!(row_harness.get_by_label("CPU hệ thống:").rect().width() > 20.0);
    assert!(
        row_harness
            .get_by_label("AMD Ryzen 7 7840HS w/ Radeon 780M Graphics")
            .rect()
            .width()
            > 40.0
    );
    assert!(row_harness.get_by_label("8 nhân / 16 luồng").rect().width() > 20.0);
    assert!(
        row_harness
            .get_by_label("CPU 25.0% (4.0/16 lõi)")
            .rect()
            .width()
            > 20.0
    );
    assert!(
        row_harness
            .get_by_label("Lõi cấp phép: 12/16")
            .rect()
            .width()
            > 20.0
    );
    drop(row_harness);
}

#[test]
fn server_ping_tps_player_config_and_mobile_orientation_regression() {
    use thk_core::models::MobileOrientationMode;
    use thk_server::{KnownPlayerEntry, OpEntry};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let server = server_fixture();
    let live_stats = ServerResourceStats {
        cpu_percent: 22.0,
        used_cores: 1.76,
        logical_cores: 8,
        allowed_cores: 8,
        cpu_model: "MediaTek MT6991".into(),
        ram_mb: 1840,
        uptime_secs: 1820,
        online_players: 2,
        max_players: 32,
        local_ping_ms: Some(1),
        public_ping_ms: Some(48),
        tps: Some(19.95),
        mspt: Some(3.4),
        online_player_names: vec!["TriHienKun".into(), "AlexBuilder".into()],
    };

    for language in [Language::Vi, Language::En] {
        let i18n = I18n::new(language);
        for width in [450.0, 710.0] {
            let hdr_harness = harness(width, 280.0, |ui| {
                server_header_ui(ui, &server, ServerRuntimeState::Online, &live_stats, &i18n);
                assert!(ui.min_rect().right() <= ui.max_rect().right() + 0.5);
            });
            for badge_txt in ["TPS 20.0 (3.4ms)", "Ping 1ms", "Internet 48ms"] {
                let rect = hdr_harness.get_by_label(badge_txt).rect();
                assert!(
                    rect.right() <= width + 0.5,
                    "{badge_txt} overflow at {width}"
                );
            }
            drop(hdr_harness);
        }
    }

    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        assert_eq!(
            app.settings.mobile_orientation,
            MobileOrientationMode::FullSensor
        );
        app.cycle_mobile_orientation();
        assert_eq!(app.settings.mobile_orientation, MobileOrientationMode::Auto);
        assert_eq!(
            app.db.load_settings().unwrap().mobile_orientation,
            MobileOrientationMode::Auto
        );

        let srv_dir = app.paths.servers_dir.join("test-player-mgmt-srv");
        std::fs::create_dir_all(&srv_dir).unwrap();
        let mut srv = server_fixture();
        srv.server_dir = srv_dir.clone();
        let srv_id = srv.id.clone();

        app.servers.selected_server_id = Some(srv_id.clone());
        app.servers.servers = vec![srv];
        app.servers.active_tab = ServerTab::AccessControl;
        app.servers
            .server_states
            .insert(srv_id.clone(), ServerRuntimeState::Online);
        app.servers.server_stats.insert(srv_id, live_stats.clone());
        app.servers.ops_list = vec![OpEntry {
            uuid: "00000000-0000-0000-0000-000000000001".into(),
            name: "TriHienKun".into(),
            level: 4,
            bypasses_player_limit: true,
        }];
        app.servers.known_players = vec![KnownPlayerEntry {
            uuid: "00000000-0000-0000-0000-000000000002".into(),
            name: "OfflineExplorer".into(),
            has_known_name: true,
            expires_on: None,
            has_playerdata: true,
            playerdata_bytes: 4096,
        }];
        app.servers.new_ban_ip = "203.0.113.45".into();
        app.servers.new_ban_ip_reason = "Packet flood".into();

        let save_lbl = app
            .i18n
            .tr("Lưu cấu hình người chơi", "Save Player Configuration")
            .to_owned();
        let ban_ip_lbl = app.i18n.tr("Cấm IP", "Ban IP").to_owned();

        let mut players_harness = harness(1240.0, 1400.0, |ui| {
            crate::views::servers::render_servers_view(app, ui);
        });
        players_harness.input_mut().time = None;
        assert_eq!(
            players_harness.query_all_by_label("TriHienKun").count(),
            2,
            "TriHienKun must appear in both Online Players card and Server Operators card"
        );
        assert!(players_harness.get_by_label("AlexBuilder").rect().width() > 20.0);
        assert!(
            players_harness
                .get_by_label("OfflineExplorer")
                .rect()
                .width()
                > 20.0
        );
        players_harness
            .get_by_role_and_label(egui::Role::Button, &save_lbl)
            .click();
        players_harness.run_steps(2);
        players_harness
            .get_by_role_and_label(egui::Role::Button, &ban_ip_lbl)
            .click();
        players_harness.run_steps(2);
        drop(players_harness);

        assert!(srv_dir.join("server.properties").is_file());
        assert_eq!(app.servers.banned_ips.len(), 1);
        assert_eq!(app.servers.banned_ips[0].ip, "203.0.113.45");
    });
}

#[test]
fn consolidated_online_room_network_and_lan_copy_regression() {
    use crate::state::VirtualPortUiMode;
    use std::net::Ipv4Addr;
    use thk_network::{ConnectedNetworkSnapshot, NetworkInterfaceEntry};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let synthetic_snapshot = ConnectedNetworkSnapshot {
        primary_ipv4: Some(Ipv4Addr::new(192, 168, 1, 5)),
        interfaces: vec![NetworkInterfaceEntry {
            name: "Wi-Fi".into(),
            ipv4: Ipv4Addr::new(192, 168, 1, 5),
            is_primary: true,
            is_virtual_hypervisor: false,
        }],
        global_ipv6: None,
        public_ipv4: None,
    };

    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            let srv = server_fixture();
            let srv_id = srv.id.clone();
            app.servers.selected_server_id = Some(srv_id);
            app.servers.servers = vec![srv];
            app.servers.active_tab = ServerTab::Network;
            app.servers.network_snapshot = synthetic_snapshot.clone();
            app.sync_selected_server_room_config();
            let expected_perm_code = app
                .selected_server_permanent_room_code()
                .expect("permanent room code")
                .0;
            app.lan_modal.primary_lan_ip = Some("192.168.1.5".into());

            let copy_lan_lbl = app.i18n.tr("Sao chép LAN", "Copy LAN").to_owned();
            let open_join_lbl = app.i18n.tr("Mở mục Vào Phòng", "Open Join Room").to_owned();
            let open_room_lbl = app
                .i18n
                .tr("Mở Phòng Online", "Open Online Room")
                .to_owned();
            let copy_room_lbl = app
                .i18n
                .tr("Sao chép Mã Phòng", "Copy Room Code")
                .to_owned();
            let new_code_lbl = app.i18n.tr("Đổi mã mới", "New Code").to_owned();
            let legacy_v6_lbl = app
                .i18n
                .tr("Sao chép Online IPv6", "Copy Online IPv6")
                .to_owned();
            let legacy_direct_lbl = app
                .i18n
                .tr("Mở Port Mạng Hiện Tại", "Open Port on Current Network")
                .to_owned();
            let legacy_bore_srv_lbl = app
                .i18n
                .tr(
                    "Mở cổng công khai cho Máy chủ này",
                    "Open Public Tunnel for This Server",
                )
                .to_owned();
            let legacy_bore_lan_lbl = app.i18n.tr("Mở đường hầm", "Open Tunnel").to_owned();

            let mut net_harness = harness(1240.0, 920.0, |ui| {
                crate::views::servers::render_servers_view(app, ui);
                assert!(ui.min_rect().right() <= 1240.5);
            });
            net_harness.input_mut().time = None;

            assert!(net_harness.get_by_label("127.0.0.1:25565").rect().width() > 30.0);
            assert!(net_harness.get_by_label("192.168.1.5:25565").rect().width() > 30.0);
            assert!(
                net_harness
                    .get_by_role_and_label(egui::Role::Button, &open_room_lbl)
                    .rect()
                    .width()
                    > 20.0
            );
            assert!(
                net_harness
                    .get_by_role_and_label(egui::Role::Button, &new_code_lbl)
                    .rect()
                    .width()
                    > 20.0
            );
            assert!(
                net_harness
                    .query_by_role_and_label(egui::Role::Button, &legacy_v6_lbl)
                    .is_none(),
                "Duplicate IPv6 direct host button must stay removed"
            );
            assert!(
                net_harness
                    .query_by_role_and_label(egui::Role::Button, &legacy_direct_lbl)
                    .is_none(),
                "Duplicate current-network port host button must stay removed"
            );
            assert!(
                net_harness
                    .query_by_role_and_label(egui::Role::Button, &legacy_bore_srv_lbl)
                    .is_none(),
                "Duplicate bore tunnel button must stay removed"
            );

            let copy_room_pos = net_harness
                .get_by_role_and_label(egui::Role::Button, &copy_room_lbl)
                .rect()
                .center();
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(copy_room_pos));
            net_harness.run_steps(1);
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: copy_room_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            net_harness.step();
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: copy_room_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            net_harness.step();
            let copied_room = net_harness.output().platform_output.commands.iter().any(
                |cmd| matches!(cmd, egui::OutputCommand::CopyText(t) if t == &expected_perm_code && t.starts_with("thk1_")),
            );
            assert!(
                copied_room,
                "Permanent Room Code Copy button must emit CopyText(thk1_...) command"
            );

            let copy_lan_pos = net_harness
                .get_by_role_and_label(egui::Role::Button, &copy_lan_lbl)
                .rect()
                .center();
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(copy_lan_pos));
            net_harness.run_steps(1);
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: copy_lan_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            net_harness.step();
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: copy_lan_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            net_harness.step();
            let copied_lan = net_harness.output().platform_output.commands.iter().any(
                |cmd| matches!(cmd, egui::OutputCommand::CopyText(t) if t == "192.168.1.5:25565"),
            );
            assert!(copied_lan, "Copy LAN button must emit CopyText command");

            let open_join_pos = net_harness
                .get_by_role_and_label(egui::Role::Button, &open_join_lbl)
                .rect()
                .center();
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(open_join_pos));
            net_harness.run_steps(1);
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: open_join_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            net_harness.step();
            net_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: open_join_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            net_harness.step();
            drop(net_harness);

            assert!(app.show_lan_modal, "Open Join Room must open LAN modal");
            assert_eq!(
                app.lan_modal.virtual_mode,
                VirtualPortUiMode::Join,
                "Open Join Room must select Join Room tab"
            );
            app.lan_modal.primary_lan_ip = Some("192.168.1.5".into());

            let lan_badge_lbl = format!("{}: 192.168.1.5", app.i18n.tr("Mạng nội bộ", "Local LAN"));
            let mut lan_harness = harness(960.0, 760.0, |ui| {
                crate::views::modals::render_all_modals(app, ui.ctx());
            });
            lan_harness.input_mut().time = None;
            assert!(lan_harness.get_by_label(&lan_badge_lbl).rect().width() > 30.0);
            assert!(
                lan_harness
                    .query_by_role_and_label(egui::Role::Button, &legacy_direct_lbl)
                    .is_none(),
                "Unified LAN modal must not render legacy DirectHost card"
            );
            assert!(
                lan_harness
                    .query_by_role_and_label(egui::Role::Button, &legacy_bore_lan_lbl)
                    .is_none(),
                "Unified LAN modal must not render legacy Bore tunnel card"
            );
            drop(lan_harness);
        });
    }
}

#[test]
fn mobile_game_screen_bedrock_controls_editor_and_floating_hub_toggle() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            app.open_mobile_game_screen(false);
            app.mobile_game.floating_menu_expanded = true;

            let open_hub_lbl = app.i18n.tr("Mở Launcher", "Open Launcher").to_owned();
            let edit_lbl = app
                .i18n
                .tr("Edit Phím Tùy Chỉnh", "Edit Custom Controls")
                .to_owned();

            let mut game_harness = harness(960.0, 540.0, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            game_harness.input_mut().time = None;
            assert!(game_harness.get_by_label(&open_hub_lbl).rect().width() > 40.0);

            game_harness.get_by_label(&edit_lbl).click();
            game_harness.run_steps(2);
            drop(game_harness);
            assert!(app.mobile_game.edit_mode);

            let add_key_lbl = app.i18n.tr("+ Thêm Phím", "+ Add Key").to_owned();
            let save_done_lbl = app.i18n.tr("Lưu & Xong", "Save & Done").to_owned();
            let initial_btn_count = app.mobile_controls.buttons.len();

            let mut edit_harness = harness(960.0, 540.0, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            edit_harness.input_mut().time = None;
            edit_harness.get_by_label(&add_key_lbl).click();
            edit_harness.run_steps(2);
            edit_harness.get_by_label(&save_done_lbl).click();
            edit_harness.run_steps(2);
            drop(edit_harness);

            assert!(!app.mobile_game.edit_mode);
            assert_eq!(app.mobile_controls.buttons.len(), initial_btn_count + 1);
            assert!(app.paths.root.join("mobile_controls.json").is_file());

            app.mobile_game.floating_menu_expanded = true;
            let mut toggle_hub_harness = harness(960.0, 540.0, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            toggle_hub_harness.input_mut().time = None;
            toggle_hub_harness.get_by_label(&open_hub_lbl).click();
            toggle_hub_harness.run_steps(2);
            drop(toggle_hub_harness);

            assert!(app.mobile_game.hub_visible_over_game);

            app.mobile_game.floating_menu_expanded = true;
            let hide_hub_lbl = app.i18n.tr("Về Game", "Back to Game").to_owned();
            let mut back_harness = harness(960.0, 540.0, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            back_harness.input_mut().time = None;
            back_harness.get_by_label(&hide_hub_lbl).click();
            back_harness.run_steps(2);
            drop(back_harness);

            assert!(!app.mobile_game.hub_visible_over_game);
        });
    }
}

#[test]
fn visual_bright_engine_portrait_and_landscape_responsive() {
    use thk_core::models::{GameProfile, LoaderType};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let mut snapshots = egui_kittest::SnapshotResults::new();

    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        let prof = GameProfile {
            id: "portrait-landscape-prof".into(),
            name: "Bright Engine Survival".into(),
            game_version: "1.21.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.16.10".into()),
            instance_path: "visual-test-not-a-real-profile".into(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: true,
            icon_url: None,
            window_width: Some(1280),
            window_height: Some(720),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 3720,
            session_count: 5,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        let prof_id = prof.id.clone();
        app.home.profiles = vec![prof];
        app.select_profile(prof_id);

        let srv = server_fixture();
        app.servers.selected_server_id = Some(srv.id.clone());
        app.servers.servers = vec![srv];

        assert!(crate::views::is_compact_portrait(Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(412.0, 892.0)
        )));
        assert!(!crate::views::is_compact_portrait(Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(960.0, 440.0)
        )));

        // 1. Mobile Portrait (412x892) in Bright Game-Engine Theme + Dark Cobalt Theme
        let nav_servers_lbl = app.i18n.t("nav.servers").to_owned();
        for theme in [ThemeMode::Light, ThemeMode::Dark] {
            app.settings.theme = theme;
            for section in [
                crate::state::ActiveSection::Home,
                crate::state::ActiveSection::Modpacks,
                crate::state::ActiveSection::Servers,
                crate::state::ActiveSection::Accounts,
            ] {
                app.section = section;
                let mut h = harness_themed(412.0, 892.0, theme, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });
                if theme == ThemeMode::Light && section == crate::state::ActiveSection::Home {
                    h.snapshot("workspace_portrait_home_light");
                    snapshots.extend(h.take_snapshot_results());
                }
                let play_or_nav = h
                    .get_by_role_and_label(egui::Role::Button, &nav_servers_lbl)
                    .rect();
                assert!(play_or_nav.right() <= 412.5 && play_or_nav.left() >= -0.5);
                drop(h);
            }
        }

        // Verify compact Modpacks filter drawer opens cleanly on Portrait
        app.settings.theme = ThemeMode::Light;
        app.section = crate::state::ActiveSection::Modpacks;
        assert!(!app.detached.compact_modpack_filters_open);
        let filter_lbl = app.i18n.tr("Bộ lọc", "Filters").to_owned();
        let mut mp_h = harness_themed(412.0, 892.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        mp_h.input_mut().time = None;
        mp_h.get_by_role_and_label(egui::Role::Button, &filter_lbl)
            .click();
        mp_h.run_steps(2);
        drop(mp_h);
        assert!(app.detached.compact_modpack_filters_open);

        // 2. Mobile Landscape (960x440) in Bright Game-Engine Theme
        app.section = crate::state::ActiveSection::Home;
        let mut land_h = harness_themed(960.0, 440.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        land_h.snapshot("workspace_landscape_home_light");
        snapshots.extend(land_h.take_snapshot_results());
        drop(land_h);

        // 3. Mobile Game Screen in Portrait (412x892) + Orientation cycle in floating HUB menu
        app.open_mobile_game_screen(false);
        app.mobile_game.floating_menu_expanded = true;
        let init_orient = app.settings.mobile_orientation;
        let orient_btn_lbl = format!(
            "{}: {}",
            app.i18n.tr("Xoay màn hình", "Orientation"),
            app.mobile_orientation_label(init_orient)
        );
        let mut mg_h = harness_themed(412.0, 892.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        mg_h.input_mut().time = None;
        let orient_rect = mg_h
            .get_by_role_and_label(egui::Role::Button, &orient_btn_lbl)
            .rect();
        assert!(orient_rect.right() <= 412.0);
        mg_h.get_by_role_and_label(egui::Role::Button, &orient_btn_lbl)
            .click();
        mg_h.run_steps(2);
        drop(mg_h);
        assert_eq!(app.settings.mobile_orientation, init_orient.next_cycle());
    });
}

#[test]
fn desktop_multi_window_detached_panels_render_cleanly() {
    use thk_core::models::{GameProfile, LoaderType};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        assert_eq!(app.settings.theme, ThemeMode::Light);

        let prof_id = "multiwin-prof".to_string();
        let prof = GameProfile {
            id: prof_id.clone(),
            name: "Multi-Window Fabric".into(),
            game_version: "1.21.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.16.10".into()),
            instance_path: "visual-test-not-a-real-profile".into(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1280),
            window_height: Some(720),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 120,
            session_count: 1,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.home.profiles = vec![prof];
        app.select_profile(prof_id.clone());
        app.home.instance_logs.insert(
            thk_launcher::InstanceKey::new(prof_id, "acct-test"),
            vec!["[Render thread/INFO]: OpenGL initialized".into()],
        );

        let srv = server_fixture();
        let srv_id = srv.id.clone();
        app.servers.selected_server_id = Some(srv_id.clone());
        app.servers.servers = vec![srv];
        app.servers
            .server_logs
            .insert(srv_id, vec!["[12:00:00 INFO]: Done (2.1s)!".into()]);

        // Toggle multi-window workspace button from desktop left navigation rail
        let multi_lbl = app.i18n.tr("Cửa sổ Đa nhiệm", "Multi-Window").to_owned();
        let mut root_h = harness_themed(1280.0, 800.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        root_h.input_mut().time = None;
        root_h
            .get_by_role_and_label(egui::Role::Button, &multi_lbl)
            .click();
        root_h.run_steps(2);
        drop(root_h);
        assert!(app.detached.secondary_workspace_open);

        // Render detached Game Session Logs panel cleanly
        app.detached.game_logs_window_open = true;
        let logs_h = harness_themed(720.0, 480.0, ThemeMode::Light, |ui| {
            crate::views::home::render_detached_game_logs_panel(app, ui);
        });
        assert!(
            logs_h
                .get_by_label("[Render thread/INFO]: OpenGL initialized")
                .rect()
                .width()
                > 40.0
        );
        drop(logs_h);

        // Render detached Server Console panel cleanly
        app.detached.server_console_window_open = true;
        let srv_h = harness_themed(780.0, 520.0, ThemeMode::Light, |ui| {
            crate::views::servers::render_detached_server_console_panel(app, ui);
        });
        assert!(
            srv_h
                .get_by_label("[12:00:00 INFO]: Done (2.1s)!")
                .rect()
                .width()
                > 40.0
        );
        drop(srv_h);
    });
}

fn harness_scaled<'a>(
    width: f32,
    height: f32,
    font_scale: f32,
    theme: ThemeMode,
    render: impl FnMut(&mut egui::Ui) + 'a,
) -> Harness<'a> {
    let egui_theme = match theme {
        ThemeMode::Dark => egui::Theme::Dark,
        ThemeMode::Light => egui::Theme::Light,
    };
    let mut harness = Harness::builder()
        .with_size(vec2(width, height))
        .with_pixels_per_point(1.0)
        .with_theme(egui_theme)
        .with_os(egui::os::OperatingSystem::Windows)
        .with_accessibility_check(false)
        .with_context_setup(move |ctx| {
            crate::theme::install_unicode_fonts(ctx);
            crate::theme::apply_font_scale(ctx, font_scale);
            crate::theme::apply_theme(ctx, theme, AccentPreset::Emerald);
        })
        .build_ui(render);
    harness.input_mut().time = Some(1.0);
    harness.run_steps(3);
    harness
}

#[test]
fn font_scale_extremes_from_min_to_max_never_break_layout() {
    use crate::state::{ActiveSection, ServerTab};
    use thk_core::models::{
        Account, AccountType, GameProfile, LoaderType, SkinVariant, MAX_FONT_SCALE, MIN_FONT_SCALE,
    };

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        let acct = Account {
            id: "scale-acct".into(),
            username: "ScaleTester".into(),
            uuid: "00000000-0000-0000-0000-000000000001".into(),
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
            created_at: 0,
        };
        app.accounts.selected_account_id = Some(acct.id.clone());
        app.accounts.accounts = vec![acct];

        let prof = GameProfile {
            id: "scale-prof".into(),
            name: "Extreme Font Scale Fabric 1.21.4".into(),
            game_version: "1.21.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.16.10".into()),
            instance_path: "visual-test-scale-profile".into(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: "-XX:+UseG1GC".into(),
            auto_perf_mods: true,
            icon_url: None,
            window_width: Some(1280),
            window_height: Some(720),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 5400,
            session_count: 3,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id);

        let srv = server_fixture();
        app.servers.selected_server_id = Some(srv.id.clone());
        app.servers.servers = vec![srv];

        let scales = [MIN_FONT_SCALE, 0.75, 1.00, 1.50, MAX_FONT_SCALE];
        let viewports = [
            ("desktop", 1280.0_f32, 800.0_f32),
            ("mobile_landscape", 924.0_f32, 426.0_f32),
            ("mobile_portrait", 412.0_f32, 892.0_f32),
        ];

        for &scale in &scales {
            app.settings.font_scale = scale;
            for &(vp_name, phys_w, phys_h) in &viewports {
                for (section, home_tab, srv_tab) in [
                    (ActiveSection::Home, HomeTab::General, ServerTab::Console),
                    (ActiveSection::Home, HomeTab::Mods, ServerTab::Console),
                    (ActiveSection::Home, HomeTab::Bookmarks, ServerTab::Console),
                    (
                        ActiveSection::Modpacks,
                        HomeTab::General,
                        ServerTab::Console,
                    ),
                    (ActiveSection::Servers, HomeTab::General, ServerTab::Console),
                    (
                        ActiveSection::Servers,
                        HomeTab::General,
                        ServerTab::Properties,
                    ),
                    (
                        ActiveSection::Servers,
                        HomeTab::General,
                        ServerTab::AccessControl,
                    ),
                    (ActiveSection::Servers, HomeTab::General, ServerTab::Network),
                    (
                        ActiveSection::Accounts,
                        HomeTab::General,
                        ServerTab::Console,
                    ),
                ] {
                    app.section = section;
                    app.home.active_tab = home_tab;
                    app.servers.active_tab = srv_tab;
                    app.mobile_game.screen_open = false;

                    let nav_srv_lbl = app.i18n.t("nav.servers").to_owned();
                    let mut observed_vp = Rect::NOTHING;
                    let h = harness_scaled(phys_w, phys_h, scale, ThemeMode::Light, |ui| {
                        assert!(
                            (ui.ctx().zoom_factor() - scale).abs() < 1e-4,
                            "zoom_factor mismatch at scale={scale}"
                        );
                        observed_vp = ui.ctx().content_rect();
                        crate::views::render_root_ui(app, ui, None);
                    });
                    let nav_btn_rect = h
                        .query_by_role_and_label(egui::Role::Button, &nav_srv_lbl)
                        .map(|n| n.rect());
                    drop(h);

                    assert!(
                        observed_vp.width() > 60.0 && observed_vp.height() > 60.0,
                        "invalid content_rect {observed_vp:?} on {vp_name}@{scale}"
                    );
                    if let Some(r) = nav_btn_rect {
                        assert!(
                            r.width() > 8.0
                                && r.height() > 8.0
                                && r.left() >= -2.0
                                && r.right() <= observed_vp.width() + 2.0,
                            "nav button overflow on {vp_name}@{scale} ({section:?}): {r:?} vs {observed_vp:?}"
                        );
                    }
                }

                // Stress modals at min/max font scale on every form factor
                app.section = ActiveSection::Home;
                for modal_case in 0..4 {
                    app.show_settings_modal = modal_case == 0;
                    app.show_new_profile_modal = modal_case == 1;
                    app.show_new_server_modal = modal_case == 2;
                    app.show_close_confirm_modal = modal_case == 3;

                    let mut vp_rect = Rect::NOTHING;
                    let mut win_rect = Rect::NOTHING;
                    let h = harness_scaled(phys_w, phys_h, scale, ThemeMode::Light, |ui| {
                        vp_rect = ui.ctx().content_rect();
                        win_rect = crate::views::centered_window_rect(ui.ctx(), vec2(650.0, 580.0));
                        crate::views::render_root_ui(app, ui, None);
                    });
                    drop(h);
                    assert!(
                        win_rect.width() <= vp_rect.width() + 1.0
                            && win_rect.height() <= vp_rect.height() + 1.0
                            && win_rect.left() >= vp_rect.left() - 1.0
                            && win_rect.right() <= vp_rect.right() + 1.0,
                        "modal window rect overflow on {vp_name}@{scale} case={modal_case}: {win_rect:?} vs {vp_rect:?}"
                    );
                }
                app.show_settings_modal = false;
                app.show_new_profile_modal = false;
                app.show_new_server_modal = false;
                app.show_close_confirm_modal = false;

                // Initial setup modal at extreme font scales
                app.settings.setup_completed = false;
                let start_lbl = app
                    .i18n
                    .tr(
                        "Bắt đầu sử dụng TriHienKun Laucher",
                        "Get Started with TriHienKun Laucher",
                    )
                    .to_owned();
                let mut setup_vp = Rect::NOTHING;
                let setup_h = harness_scaled(phys_w, phys_h, scale, ThemeMode::Light, |ui| {
                    setup_vp = ui.ctx().content_rect();
                    crate::views::render_root_ui(app, ui, None);
                });
                let start_rect = setup_h
                    .get_by_role_and_label(egui::Role::Button, &start_lbl)
                    .rect();
                drop(setup_h);
                assert!(
                    start_rect.left() >= -2.0 && start_rect.right() <= setup_vp.width() + 2.0,
                    "initial setup CTA overflow on {vp_name}@{scale}: {start_rect:?} vs {setup_vp:?}"
                );
                app.settings.setup_completed = true;
            }
        }
    });
}

#[test]
fn android_safe_area_insets_and_free_autorotate_keep_edge_buttons_clear() {
    use thk_core::mobile_controls::{
        ControlBinding, ControlShape, ControlVisibility, MobileControlButton, GLFW_KEY_E,
        GLFW_KEY_F3,
    };
    use thk_core::models::{AppSettings, MobileOrientationMode};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");

    // 1. Default orientation must be unconstrained 4-way FullSensor ("full_sensor")
    assert_eq!(
        AppSettings::default().mobile_orientation,
        MobileOrientationMode::FullSensor
    );
    assert_eq!(
        MobileOrientationMode::FullSensor.as_bridge_str(),
        "full_sensor"
    );
    assert_eq!(MobileOrientationMode::Auto.as_bridge_str(), "unspecified");

    // 2. Verify one-time migration upgrades legacy constrained SensorLandscape to FullSensor,
    //    then respects subsequent explicit user choices.
    {
        let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("Temp/opencode")
            .join(format!("thk-orient-mig-{}", uuid::Uuid::new_v4()));
        let paths = thk_core::AppPaths::from_root(root.clone()).unwrap();
        let db = std::sync::Arc::new(thk_core::Database::open_in_memory().unwrap());
        let mut legacy = db.load_settings().unwrap();
        legacy.mobile_orientation = MobileOrientationMode::SensorLandscape;
        legacy.auto_check_updates = false;
        legacy.music_enabled = false;
        legacy.discord_rpc_enabled = false;
        db.save_settings(&legacy).unwrap();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = crate::state::LauncherAppState::initialize(
            runtime.handle().clone(),
            egui::Context::default(),
            paths.clone(),
            db.clone(),
            None,
        )
        .unwrap();
        assert_eq!(
            app.settings.mobile_orientation,
            MobileOrientationMode::FullSensor,
            "legacy constrained orientation should migrate once to FullSensor"
        );
        assert_eq!(
            db.get_kv("mobile_free_orientation_v1").unwrap().as_deref(),
            Some("1")
        );
        app.settings.mobile_orientation = MobileOrientationMode::Portrait;
        app.persist_settings();
        app.audio.shutdown();
        drop(app);

        let app2 = crate::state::LauncherAppState::initialize(
            runtime.handle().clone(),
            egui::Context::default(),
            paths,
            db,
            None,
        )
        .unwrap();
        assert_eq!(
            app2.settings.mobile_orientation,
            MobileOrientationMode::Portrait,
            "explicit user orientation choice after migration must be preserved"
        );
        app2.audio.shutdown();
        drop(app2);
        drop(runtime);
        let _ = std::fs::remove_dir_all(root);
    }

    // 3. Inject realistic Android cutout + gesture bar + rounded corner insets and verify
    //    every edge bar, dock, Bedrock control, and floating HUB menu stays strictly inside safe area.
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.android_permissions.safe_inset_left_px = 42;
        app.android_permissions.safe_inset_top_px = 36;
        app.android_permissions.safe_inset_right_px = 24;
        app.android_permissions.safe_inset_bottom_px = 28;

        let nav_labels: Vec<String> = ["nav.home", "nav.modpacks", "nav.servers", "nav.accounts"]
            .into_iter()
            .map(|k| app.i18n.t(k).to_owned())
            .collect();
        let settings_lbl = app.i18n.t("nav.settings").to_owned();
        let nav_home_lbl = app.i18n.t("nav.home").to_owned();

        // 3a. Mobile Portrait (412x892): Top bar + Bottom dock buttons must clear safe area
        app.section = crate::state::ActiveSection::Home;
        let mut safe_portrait = Rect::NOTHING;
        let port_h = harness_themed(412.0, 892.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
            safe_portrait = crate::views::safe_content_rect(ui.ctx());
        });
        let dock_rects: Vec<(String, Rect)> = nav_labels
            .iter()
            .map(|lbl| {
                (
                    lbl.clone(),
                    port_h.get_by_role_and_label(egui::Role::Button, lbl).rect(),
                )
            })
            .collect();
        let top_btn_r = port_h
            .get_by_role_and_label(egui::Role::Button, &settings_lbl)
            .rect();
        drop(port_h);

        assert!((safe_portrait.left() - 42.0).abs() < 0.5);
        assert!((safe_portrait.top() - 36.0).abs() < 0.5);
        assert!((safe_portrait.right() - (412.0 - 24.0)).abs() < 0.5);
        assert!((safe_portrait.bottom() - (892.0 - 28.0)).abs() < 0.5);

        for (lbl, r) in dock_rects {
            assert!(
                r.left() >= safe_portrait.left() - 1.0
                    && r.right() <= safe_portrait.right() + 1.0
                    && r.bottom() <= safe_portrait.bottom() + 1.0,
                "portrait dock button '{lbl}' intruded into bezel/gesture inset: {r:?} vs {safe_portrait:?}"
            );
        }
        assert!(
            top_btn_r.top() >= safe_portrait.top() - 1.0
                && top_btn_r.right() <= safe_portrait.right() + 1.0,
            "portrait top bar settings button intruded into cutout inset: {top_btn_r:?} vs {safe_portrait:?}"
        );

        // 3b. Mobile Landscape (924x426): Left nav rail must clear left camera cutout
        let mut safe_landscape = Rect::NOTHING;
        let land_h = harness_themed(924.0, 426.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
            safe_landscape = crate::views::safe_content_rect(ui.ctx());
        });
        let nav_home_r = land_h
            .get_by_role_and_label(egui::Role::Button, &nav_home_lbl)
            .rect();
        drop(land_h);
        assert!(
            nav_home_r.left() >= safe_landscape.left() - 1.0
                && nav_home_r.top() >= safe_landscape.top() - 1.0,
            "landscape left nav button intruded into camera cutout: {nav_home_r:?} vs {safe_landscape:?}"
        );

        // 3c. Mobile Game Screen: extreme (0,0) and (1,1) touch buttons + corner floating HUB menu
        app.mobile_controls.buttons.push(MobileControlButton {
            id: "edge_tl".into(),
            label: "TL".into(),
            x_norm: 0.0,
            y_norm: 0.0,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.85,
            toggle_mode: false,
            visibility: ControlVisibility::Always,
            shape: ControlShape::Round,
            icon: thk_core::mobile_controls::ControlIcon::Auto,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_F3,
                secondary: 0,
            },
        });
        app.mobile_controls.buttons.push(MobileControlButton {
            id: "edge_br".into(),
            label: "BR".into(),
            x_norm: 1.0,
            y_norm: 1.0,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.85,
            toggle_mode: false,
            visibility: ControlVisibility::Always,
            shape: ControlShape::Round,
            icon: thk_core::mobile_controls::ControlIcon::Auto,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_E,
                secondary: 0,
            },
        });
        app.mobile_game.screen_open = true;
        app.mobile_game.hub_visible_over_game = false;
        app.mobile_game.floating_menu_expanded = true;

        for (fx, fy) in [
            (-50.0_f32, -50.0_f32),
            (9999.0, -50.0),
            (-50.0, 9999.0),
            (9999.0, 9999.0),
        ] {
            app.mobile_game.floating_menu_pos = Some(pos2(fx, fy));

            let mut safe_game = Rect::NOTHING;
            let hub_lbl = app.i18n.tr("Mở Launcher", "Open Launcher").to_owned();
            let game_h = harness_themed(924.0, 426.0, ThemeMode::Light, |ui| {
                crate::views::render_root_ui(app, ui, None);
                safe_game = crate::views::safe_content_rect(ui.ctx());
            });
            let hub_btn_r = game_h
                .get_by_role_and_label(egui::Role::Button, &hub_lbl)
                .rect();
            drop(game_h);

            for btn in &app.mobile_controls.buttons {
                let br = crate::views::mobile_game::button_rect_on_canvas(btn, safe_game);
                assert!(
                    br.left() >= safe_game.left() - 0.5
                        && br.right() <= safe_game.right() + 0.5
                        && br.top() >= safe_game.top() - 0.5
                        && br.bottom() <= safe_game.bottom() + 0.5,
                    "Bedrock button '{}' overflowed safe canvas: {br:?} vs {safe_game:?}",
                    btn.id
                );
            }

            let fab_r =
                crate::views::mobile_game::floating_menu_hit_rect(&app.mobile_game, safe_game);
            assert!(
                fab_r.left() >= safe_game.left() - 0.5
                    && fab_r.right() <= safe_game.right() + 0.5
                    && fab_r.top() >= safe_game.top() - 0.5
                    && fab_r.bottom() <= safe_game.bottom() + 0.5,
                "Floating HUB pill overflowed safe rect at ({fx}, {fy}): {fab_r:?} vs {safe_game:?}"
            );

            assert!(
                hub_btn_r.left() >= safe_game.left() - 1.0
                    && hub_btn_r.right() <= safe_game.right() + 1.0
                    && hub_btn_r.top() >= safe_game.top() - 1.0
                    && hub_btn_r.bottom() <= safe_game.bottom() + 1.0,
                "Expanded floating HUB menu button overflowed safe rect at ({fx}, {fy}): {hub_btn_r:?} vs {safe_game:?}"
            );
        }
    });
}

#[test]
fn servers_long_modpack_paths_and_all_tabs_never_overflow_portrait_or_landscape() {
    use crate::state::{ActiveSection, ServerTab};
    use thk_core::models::{ContentKind, ProviderSource};
    use thk_mods::{ProjectVersion, ServerAddonFile, VersionFile};
    use thk_server::{
        BannedIpEntry, BannedPlayerEntry, KnownPlayerEntry, OpEntry, ServerFileEntry,
        WhitelistEntry,
    };

    fn assert_subtree_within_horizontal_bounds(
        node: egui_kittest::Node<'_>,
        min_phys_x: f32,
        max_phys_x: f32,
        context: &str,
    ) {
        let role = node.accesskit_node().role();
        if let Some(bb) = node.accesskit_node().bounding_box() {
            let x0 = bb.x0 as f32;
            let x1 = bb.x1 as f32;
            let w = x1 - x0;
            let h = (bb.y1 - bb.y0) as f32;
            if x0.is_finite() && x1.is_finite() && w > 0.5 && h > 0.5 {
                let label = node.accesskit_node().label().unwrap_or_default();
                assert!(
                    x0 >= min_phys_x - 3.0 && x1 <= max_phys_x + 3.0,
                    "horizontal overflow in {context}: role={role:?} label={label:?} x=[{x0:.1}, {x1:.1}] bounds=[{min_phys_x:.1}, {max_phys_x:.1}]"
                );
            }
        }
        if matches!(
            role,
            egui::accesskit::Role::TextInput | egui::accesskit::Role::MultilineTextInput
        ) {
            return;
        }
        for child in node.children() {
            assert_subtree_within_horizontal_bounds(child, min_phys_x, max_phys_x, context);
        }
    }

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.section = ActiveSection::Servers;

        let mut srv = server_fixture();
        srv.name = "Cisco's Fantasy Medieval RPG [Ultimate] Server".into();
        srv.engine = ServerEngine::Forge;
        srv.game_version = "1.19.2".into();
        srv.jar_file = "@libraries/net/minecraftforge/forge/1.19.2-43.5.2/unix_args.txt".into();
        srv.jvm_flags = "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200 -XX:+UnlockExperimentalVMOptions".into();
        let srv_id = srv.id.clone();

        app.servers.selected_server_id = Some(srv_id.clone());
        app.servers.servers = vec![srv];
        app.servers.runnable_targets = vec![
            "@libraries/net/minecraftforge/forge/1.19.2-43.5.2/unix_args.txt".into(),
            "forge-1.19.2-43.5.2-shim.jar".into(),
        ];
        app.servers.server_logs.insert(
            srv_id.clone(),
            vec![
                "[21:10:01] [main/INFO] [cpw.mods.modlauncher.Launcher/MODLAUNCHER]: ModLauncher running: args [--launchTarget, forgeserver, --fml.forgeVersion, 43.5.2]".into(),
                "[21:10:15] [Server thread/INFO] [minecraft/DedicatedServer]: Done (14.218s)! For help, type \"help\"".into(),
            ],
        );
        app.servers.dir_entries = vec![
            ServerFileEntry {
                name: "libraries".into(),
                rel_path: "libraries".into(),
                is_dir: true,
                size_bytes: 0,
            },
            ServerFileEntry {
                name: "ciscos_fantasy_medieval_rpg_ultimate_server_overrides_config.toml".into(),
                rel_path: "ciscos_fantasy_medieval_rpg_ultimate_server_overrides_config.toml"
                    .into(),
                is_dir: false,
                size_bytes: 48_192,
            },
        ];
        app.servers.installed_addons = vec![ServerAddonFile {
            file_name: "ciscos_medieval_rpg_questline_core_integration-1.19.2-4.8.12-forge.jar"
                .into(),
            base_file_name:
                "ciscos_medieval_rpg_questline_core_integration-1.19.2-4.8.12-forge.jar".into(),
            folder: "mods".into(),
            enabled: true,
            size_bytes: 2_621_440,
            title: "Cisco's Medieval RPG Questline Core Integration".into(),
            version_number: "4.8.12-forge".into(),
        }];
        let addon_hit = project_fixture();
        app.servers.addon_hits = vec![addon_hit.clone()];
        app.servers.addon_total_hits = 1;
        app.servers.addon_selected = Some((
            addon_hit,
            vec![ProjectVersion {
                id: "ver-long-forge".into(),
                project_id: "layout-test".into(),
                provider: ProviderSource::Modrinth,
                name: "Release 4.8.12+mc1.19.2-forge-universal-dedicated-server".into(),
                version_number: "4.8.12+mc1.19.2-forge-universal-dedicated-server".into(),
                release_channel: "release".into(),
                published_at: None,
                game_versions: vec!["1.19.2".into()],
                loaders: vec!["forge".into()],
                files: vec![VersionFile {
                    url: "https://cdn.example.invalid/mod.jar".into(),
                    filename: "layout-test-4.8.12-forge-universal.jar".into(),
                    size: 1024,
                    sha1: None,
                    sha512: None,
                    primary: true,
                }],
                dependencies: Vec::new(),
                server_pack_file_id: None,
            }],
        ));
        app.servers.properties_map.extend([
            ("gamemode".into(), "survival".into()),
            ("difficulty".into(), "hard".into()),
            (
                "motd".into(),
                "Cisco's Fantasy Medieval RPG [Ultimate] Dedicated Server".into(),
            ),
            ("level-type".into(), "minecraft:normal".into()),
            (
                "resource-pack".into(),
                "https://cdn.example.invalid/packs/ciscos-medieval-ultimate-hd-v8e.zip".into(),
            ),
            ("online-mode".into(), "false".into()),
            ("pvp".into(), "true".into()),
        ]);
        app.servers.known_players = vec![KnownPlayerEntry {
            uuid: "00000000-0000-0000-0000-000000000099".into(),
            name: "MedievalKnightCommander".into(),
            has_known_name: true,
            expires_on: Some("2027-01-01 00:00:00 +0000".into()),
            has_playerdata: true,
            playerdata_bytes: 16_384,
        }];
        app.servers.ops_list = vec![OpEntry {
            uuid: "00000000-0000-0000-0000-000000000099".into(),
            name: "MedievalKnightCommander".into(),
            level: 4,
            bypasses_player_limit: true,
        }];
        app.servers.whitelist = vec![WhitelistEntry {
            uuid: "00000000-0000-0000-0000-000000000099".into(),
            name: "MedievalKnightCommander".into(),
        }];
        app.servers.banlist = vec![BannedPlayerEntry {
            uuid: "00000000-0000-0000-0000-000000000088".into(),
            name: "GrieferWithVeryLongUsernameAccount".into(),
            created: "2026-11-08".into(),
            source: "Server".into(),
            expires: "forever".into(),
            reason: "Repeated griefing in spawn citadel".into(),
        }];
        app.servers.banned_ips = vec![BannedIpEntry {
            ip: "203.0.113.240".into(),
            created: "2026-11-08".into(),
            source: "Server".into(),
            expires: "forever".into(),
            reason: "Automated bot flood".into(),
        }];
        app.servers.addon_kind = ContentKind::Mod;
        app.servers.server_virtual_hosts.insert(
            srv_id,
            thk_network::VirtualPortHostStatus::Running(thk_network::VirtualPortHostInfo {
                local_port: 25565,
                room_code: format!("thk1_{}", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789".repeat(4)),
                node_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
                relay_connected: true,
                active_streams: 2,
            }),
        );

        let all_tabs = [
            ServerTab::Console,
            ServerTab::Files,
            ServerTab::PluginsMods,
            ServerTab::Properties,
            ServerTab::AccessControl,
            ServerTab::Network,
        ];
        let viewports = [
            ("xiaomi_portrait_393", 393.0_f32, 852.0_f32, true),
            ("narrow_portrait_360", 360.0_f32, 800.0_f32, true),
            ("xiaomi_landscape_852", 852.0_f32, 393.0_f32, false),
            ("desktop_compact_720", 720.0_f32, 640.0_f32, false),
        ];

        for &(vp_name, phys_w, phys_h, is_portrait) in &viewports {
            if is_portrait {
                app.android_permissions.safe_inset_left_px = 0;
                app.android_permissions.safe_inset_right_px = 0;
                app.android_permissions.safe_inset_top_px = 47;
                app.android_permissions.safe_inset_bottom_px = 19;
            } else {
                app.android_permissions.safe_inset_left_px = 47;
                app.android_permissions.safe_inset_right_px = 19;
                app.android_permissions.safe_inset_top_px = 0;
                app.android_permissions.safe_inset_bottom_px = 16;
            }

            let scales: &[f32] = if vp_name == "xiaomi_portrait_393" {
                &[1.0, 1.35, 2.0]
            } else {
                &[1.0, 1.35]
            };

            for &scale in scales {
                app.settings.font_scale = scale;
                for &tab in &all_tabs {
                    app.servers.active_tab = tab;
                    app.servers.editing_file_rel = None;

                    let props_tab_lbl = app.i18n.t("server.tab.properties").to_owned();
                    let safe_rect = std::cell::Cell::new(Rect::NOTHING);
                    let eff_ppp = std::cell::Cell::new(1.0_f32);
                    let h = harness_scaled(
                        phys_w / scale,
                        phys_h / scale,
                        scale,
                        ThemeMode::Light,
                        |ui| {
                            eff_ppp.set(ui.ctx().pixels_per_point());
                            safe_rect.set(crate::views::safe_content_rect(ui.ctx()));
                            crate::views::render_root_ui(app, ui, None);
                        },
                    );

                    let sr = safe_rect.get();
                    let ppp = eff_ppp.get();
                    let ctx_desc = format!("{vp_name}@{scale} tab={tab:?}");
                    assert_subtree_within_horizontal_bounds(h.root(), 0.0, phys_w, &ctx_desc);

                    if let Some(tab_node) =
                        h.query_by_role_and_label(egui::Role::Button, &props_tab_lbl)
                    {
                        let tr = tab_node.rect();
                        assert!(
                            tr.left() >= sr.left() * ppp - 2.5
                                && tr.right() <= sr.right() * ppp + 2.5,
                            "Properties tab pill clipped in {ctx_desc}: {tr:?} vs safe={sr:?} (ppp={ppp})"
                        );
                    }
                    drop(h);
                }
            }
        }

        // Also verify inline file editor on narrow portrait stays strictly within horizontal bounds
        app.android_permissions.safe_inset_left_px = 0;
        app.android_permissions.safe_inset_right_px = 0;
        app.android_permissions.safe_inset_top_px = 47;
        app.android_permissions.safe_inset_bottom_px = 19;
        app.settings.font_scale = 1.0;
        app.servers.active_tab = ServerTab::Files;
        app.servers.editing_file_rel = Some(
            "config/fancymenu/customization/extremely_long_medieval_layout_configuration.txt"
                .into(),
        );
        app.servers.editing_file_text = "server-ip=0.0.0.0\nmotd=Cisco Medieval RPG\n".into();
        let file_content_rect = std::cell::Cell::new(Rect::NOTHING);
        let file_h = harness_scaled(393.0, 852.0, 1.0, ThemeMode::Light, |ui| {
            file_content_rect.set(ui.ctx().content_rect());
            crate::views::render_root_ui(app, ui, None);
        });
        let fcr = file_content_rect.get();
        assert_subtree_within_horizontal_bounds(
            file_h.root(),
            fcr.left(),
            fcr.right(),
            "xiaomi_portrait_393 inline_file_editor",
        );
        drop(file_h);
        app.servers.editing_file_rel = None;

        // Verify persisted off-safe-area modal window is clamped into safe_content_rect (never overlaps camera cutout)
        app.show_settings_modal = true;
        let settings_win_title = app
            .i18n
            .tr("Cài đặt Hệ thống & Cập nhật", "System Settings & Updates")
            .to_owned();
        let mut modal_safe_rect = Rect::NOTHING;
        let mut modal_seeded = false;
        let modal_h = harness_scaled(393.0, 852.0, 1.0, ThemeMode::Light, |ui| {
            if !modal_seeded {
                modal_seeded = true;
                let win_id = egui::Id::unique("thk_modal_settings");
                ui.ctx().data_mut(|d| {
                    let area = egui::AreaState {
                        pivot_pos: Some(pos2(0.0, 2.0)),
                        ..Default::default()
                    };
                    d.insert_persisted(win_id, area);
                });
            }
            crate::views::render_root_ui(app, ui, None);
            modal_safe_rect = crate::views::safe_content_rect(ui.ctx());
        });
        let win_rect = modal_h
            .get_by_role_and_label(egui::Role::Window, &settings_win_title)
            .rect();
        assert_subtree_within_horizontal_bounds(
            modal_h.root(),
            0.0,
            393.0,
            "xiaomi_portrait_393 settings_modal",
        );
        drop(modal_h);
        assert!(
            win_rect.top() >= modal_safe_rect.top() - 1.5
                && win_rect.bottom() <= modal_safe_rect.bottom() + 1.5
                && win_rect.left() >= modal_safe_rect.left() - 1.5
                && win_rect.right() <= modal_safe_rect.right() + 1.5,
            "settings modal escaped safe_content_rect (camera cutout / gesture bar): win={win_rect:?} vs safe={modal_safe_rect:?}"
        );
    });
}

#[test]
fn servers_landscape_and_portrait_never_drift_or_jitter_across_frames() {
    use crate::state::ServerTab;
    use egui_kittest::kittest::Queryable;

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.settings.theme = ThemeMode::Light;
        app.section = crate::state::ActiveSection::Servers;
        app.android_permissions.safe_inset_left_px = 47;
        app.android_permissions.safe_inset_right_px = 19;
        app.android_permissions.safe_inset_top_px = 0;
        app.android_permissions.safe_inset_bottom_px = 16;

        let nav_servers_lbl = app.i18n.t("nav.servers").to_owned();
        let create_srv_lbl = app.i18n.t("server.create").to_owned();
        let compact_new_lbl = app.i18n.tr("Tạo", "New").to_owned();
        let start_srv_lbl = app.i18n.t("server.start").to_owned();
        let props_tab_lbl = app.i18n.t("server.properties").to_owned();

        // 1. Empty Servers view in Xiaomi Landscape (1093x505 @ fractional ppp=2.535 = 3.25 * 0.78)
        // where both LeftNavRail and ServersSidebar are active simultaneously.
        app.servers.servers.clear();
        app.servers.selected_server_id = None;
        let mut empty_h = Harness::builder()
            .with_size(vec2(1093.0, 505.0))
            .with_pixels_per_point(2.535)
            .with_theme(egui::Theme::Light)
            .with_os(egui::os::OperatingSystem::Android)
            .with_accessibility_check(false)
            .with_context_setup(|ctx| {
                crate::theme::install_unicode_fonts(ctx);
                crate::theme::apply_theme(ctx, ThemeMode::Light, AccentPreset::Emerald);
            })
            .build_ui(|ui| {
                crate::views::render_root_ui(app, ui, None);
            });

        let mut sim_t = 1.0_f64;
        for _ in 0..16 {
            sim_t += 1.0 / 60.0;
            empty_h.input_mut().time = Some(sim_t);
            empty_h.step();
        }
        let base_empty_nav = empty_h
            .get_by_role_and_label(egui::Role::Button, &nav_servers_lbl)
            .rect();
        let base_empty_btns: Vec<Rect> = empty_h
            .get_all_by_role_and_label(egui::Role::Button, &create_srv_lbl)
            .map(|n| n.rect())
            .collect();
        assert_eq!(base_empty_btns.len(), 2);
        assert!(
            base_empty_btns[1].left() > base_empty_btns[0].right() + 20.0
                && base_empty_btns[1].right() < 1093.0 - 16.0,
            "empty servers main CTA was pushed off-center/right: {base_empty_btns:?}"
        );
        for frame_idx in 0..24 {
            sim_t += 1.0 / 60.0;
            empty_h.input_mut().time = Some(sim_t);
            empty_h.step();
            let cur_nav = empty_h
                .get_by_role_and_label(egui::Role::Button, &nav_servers_lbl)
                .rect();
            let cur_btns: Vec<Rect> = empty_h
                .get_all_by_role_and_label(egui::Role::Button, &create_srv_lbl)
                .map(|n| n.rect())
                .collect();
            assert!(
                (cur_nav.left() - base_empty_nav.left()).abs() < 0.01
                    && (cur_nav.right() - base_empty_nav.right()).abs() < 0.01,
                "LeftNavRail drifted at frame {frame_idx}: {cur_nav:?} vs {base_empty_nav:?}"
            );
            for (b_idx, (cur_r, base_r)) in cur_btns.iter().zip(&base_empty_btns).enumerate() {
                assert!(
                    (cur_r.left() - base_r.left()).abs() < 0.01
                        && (cur_r.right() - base_r.right()).abs() < 0.01
                        && (cur_r.top() - base_r.top()).abs() < 0.01,
                    "Servers button[{b_idx}] drifted/jittered at frame {frame_idx}: {cur_r:?} vs {base_r:?}"
                );
            }
        }
        drop(empty_h);

        // 2. Populated Servers view across tabs in dual-sidebar Landscape (1093x505),
        // compact Landscape (852x393), and Portrait (393x852) under fractional ppp=2.535.
        let mut srv = server_fixture();
        srv.name = "Cisco's Fantasy Medieval RPG [Ultimate] Dedicated Server".into();
        let srv_id = srv.id.clone();
        app.servers.selected_server_id = Some(srv_id.clone());
        app.servers.servers = vec![srv];
        app.servers
            .server_logs
            .insert(srv_id, vec!["[12:00:00 INFO]: Done (2.1s)!".into()]);

        for (vp_w, vp_h, is_port, has_dual_sidebar) in [
            (1093.0_f32, 505.0_f32, false, true),
            (852.0_f32, 393.0_f32, false, false),
            (393.0_f32, 852.0_f32, true, false),
        ] {
            if is_port {
                app.android_permissions.safe_inset_left_px = 0;
                app.android_permissions.safe_inset_right_px = 0;
                app.android_permissions.safe_inset_top_px = 47;
                app.android_permissions.safe_inset_bottom_px = 19;
            } else {
                app.android_permissions.safe_inset_left_px = 47;
                app.android_permissions.safe_inset_right_px = 19;
                app.android_permissions.safe_inset_top_px = 0;
                app.android_permissions.safe_inset_bottom_px = 16;
            }

            let switcher_btn_lbl = if has_dual_sidebar {
                &create_srv_lbl
            } else {
                &compact_new_lbl
            };

            for tab in [
                ServerTab::Console,
                ServerTab::Properties,
                ServerTab::PluginsMods,
                ServerTab::Network,
            ] {
                app.servers.active_tab = tab;
                let mut h = Harness::builder()
                    .with_size(vec2(vp_w, vp_h))
                    .with_pixels_per_point(2.535)
                    .with_theme(egui::Theme::Light)
                    .with_os(egui::os::OperatingSystem::Android)
                    .with_accessibility_check(false)
                    .with_context_setup(|ctx| {
                        crate::theme::install_unicode_fonts(ctx);
                        crate::theme::apply_theme(ctx, ThemeMode::Light, AccentPreset::Emerald);
                    })
                    .build_ui(|ui| {
                        crate::views::render_root_ui(app, ui, None);
                    });

                let mut t = 2.0_f64;
                for _ in 0..16 {
                    t += 1.0 / 60.0;
                    h.input_mut().time = Some(t);
                    h.step();
                }

                let base_start = h
                    .get_by_role_and_label(egui::Role::Button, &start_srv_lbl)
                    .rect();
                let base_prop_tab = h
                    .get_by_role_and_label(egui::Role::Tab, &props_tab_lbl)
                    .rect();
                let base_create = h
                    .get_by_role_and_label(egui::Role::Button, switcher_btn_lbl)
                    .rect();

                if has_dual_sidebar {
                    assert!(
                        base_create.right() < vp_w * 0.55 && base_start.right() <= vp_w,
                        "Landscape Servers sidebar pushed too far right on tab {tab:?}: sidebar_btn={base_create:?}, start_btn={base_start:?}"
                    );
                }

                for frame_idx in 0..24 {
                    t += 1.0 / 60.0;
                    h.input_mut().time = Some(t);
                    h.step();

                    let cur_start = h
                        .get_by_role_and_label(egui::Role::Button, &start_srv_lbl)
                        .rect();
                    let cur_prop_tab = h
                        .get_by_role_and_label(egui::Role::Tab, &props_tab_lbl)
                        .rect();
                    let cur_create = h
                        .get_by_role_and_label(egui::Role::Button, switcher_btn_lbl)
                        .rect();

                    for (name, cur_r, base_r) in [
                        ("start_btn", cur_start, base_start),
                        ("props_tab", cur_prop_tab, base_prop_tab),
                        ("create_btn", cur_create, base_create),
                    ] {
                        assert!(
                            (cur_r.left() - base_r.left()).abs() < 0.01
                                && (cur_r.right() - base_r.right()).abs() < 0.01
                                && (cur_r.top() - base_r.top()).abs() < 0.01
                                && (cur_r.bottom() - base_r.bottom()).abs() < 0.01,
                            "Servers {name} drifted/jittered at {vp_w}x{vp_h} tab={tab:?} frame={frame_idx}: {cur_r:?} vs {base_r:?}"
                        );
                    }
                }
                drop(h);
            }
        }
    });
}

#[test]
fn home_workspace_unified_scroll_reaches_bottom_actions_across_viewports_and_font_scale() {
    use thk_core::models::{GameProfile, LoaderType};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            app.section = crate::state::ActiveSection::Home;
            app.home.active_tab = HomeTab::General;

            let prof = GameProfile {
                id: "unified-scroll-prof".into(),
                name: "Unified Scroll Survival".into(),
                game_version: "1.21.4".into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.16.10".into()),
                instance_path: "visual-test-not-a-real-profile".into(),
                is_custom_path: false,
                ram_mb: 4096,
                java_path: None,
                jvm_args: String::new(),
                auto_perf_mods: true,
                icon_url: None,
                window_width: Some(1280),
                window_height: Some(720),
                fullscreen: false,
                use_server_skin: false,
                multicore_boot_booster: true,
                total_play_seconds: 1800,
                session_count: 3,
                crash_count: 0,
                last_played_at: None,
                created_at: 0,
            };
            let prof_id = prof.id.clone();
            app.home.profiles = vec![prof];
            app.select_profile(prof_id);

            let save_lbl = app.i18n.t("profile.save").to_owned();
            let delete_lbl = app.i18n.t("profile.delete").to_owned();

            for (vp_w, vp_h, font_scale) in [
                (412.0_f32, 892.0_f32, 1.0_f32),
                (960.0_f32, 440.0_f32, 1.0_f32),
                (960.0_f32, 440.0_f32, 1.50_f32),
                (412.0_f32, 892.0_f32, 1.50_f32),
            ] {
                app.settings.font_scale = font_scale;
                let safe_cell = std::cell::Cell::new(Rect::NOTHING);
                let mut h = Harness::builder()
                    .with_size(vec2(vp_w, vp_h))
                    .with_pixels_per_point(1.0)
                    .with_theme(egui::Theme::Light)
                    .with_os(egui::os::OperatingSystem::Windows)
                    .with_context_setup(move |ctx| {
                        crate::theme::install_unicode_fonts(ctx);
                        crate::theme::apply_theme_with_scale(
                            ctx,
                            ThemeMode::Light,
                            AccentPreset::Emerald,
                            font_scale,
                        );
                    })
                    .build_ui(|ui| {
                        crate::views::render_root_ui(app, ui, None);
                        safe_cell.set(crate::views::safe_content_rect(ui.ctx()));
                    });
                h.input_mut().time = None;
                h.run_steps(3);
                let safe_rect = safe_cell.get();

                let wheel_pos = pos2(
                    (safe_rect.right() - 72.0).max(safe_rect.center().x),
                    safe_rect.center().y,
                );
                let mut reached_bottom = false;
                for _ in 0..40 {
                    let save_in = h
                        .query_by_role_and_label(egui::Role::Button, &save_lbl)
                        .is_some_and(|n| safe_rect.contains_rect(n.rect()));
                    let del_in = h
                        .query_by_role_and_label(egui::Role::Button, &delete_lbl)
                        .is_some_and(|n| safe_rect.contains_rect(n.rect()));
                    if save_in && del_in {
                        reached_bottom = true;
                        break;
                    }
                    h.input_mut().events.extend([
                        egui::Event::PointerMoved(wheel_pos),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: vec2(0.0, -180.0),
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Unknown,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]);
                    h.run_steps(8);
                }
                assert!(
                    reached_bottom,
                    "Home workspace failed to scroll bottom actions into safe_rect at {vp_w}x{vp_h} scale={font_scale} ({language:?}); safe_rect={safe_rect:?}, save={:?}, delete={:?}",
                    h.query_by_role_and_label(egui::Role::Button, &save_lbl).map(|n| n.rect()),
                    h.query_by_role_and_label(egui::Role::Button, &delete_lbl).map(|n| n.rect()),
                );
                drop(h);
            }
        });
    }
}

#[test]
fn floating_quick_menu_orb_is_circular_48pt_without_hub_label() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            app.open_mobile_game_screen(false);
            app.mobile_game.floating_menu_expanded = false;
            app.mobile_game.floating_menu_pos = None;

            let quick_lbl = app.i18n.tr("Menu nhanh", "Quick Menu").to_owned();
            let open_launcher_lbl = app.i18n.tr("Mở Launcher", "Open Launcher").to_owned();

            for (vp_w, vp_h) in [(960.0_f32, 540.0_f32), (412.0_f32, 892.0_f32)] {
                app.mobile_game.floating_menu_expanded = false;
                let safe_cell = std::cell::Cell::new(Rect::NOTHING);
                let hit_cell = std::cell::Cell::new(Rect::NOTHING);
                let mut h = harness(vp_w, vp_h, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                    let sr = crate::views::safe_content_rect(ui.ctx());
                    safe_cell.set(sr);
                    if !app.mobile_game.floating_menu_expanded {
                        hit_cell.set(crate::views::mobile_game::floating_menu_hit_rect(
                            &app.mobile_game,
                            sr,
                        ));
                    }
                });
                h.input_mut().time = None;
                let safe_rect = safe_cell.get();
                let expected_hit = hit_cell.get();

                let rect = h
                    .get_by_role_and_label(egui::Role::Button, &quick_lbl)
                    .rect();
                assert!(
                    (rect.width() - 48.0).abs() < 1.0 && (rect.height() - 48.0).abs() < 1.0,
                    "collapsed floating quick menu must be 48x48pt circle, got {rect:?}"
                );
                assert!(
                    (rect.center() - expected_hit.center()).length() < 1.0
                        && safe_rect.contains_rect(rect.shrink(0.5)),
                    "orb rect {rect:?} mismatched hit rect {expected_hit:?} in {safe_rect:?}"
                );
                assert!(
                    h.query_by_label_contains("HUB").is_none(),
                    "collapsed floating orb must not display any 'HUB' text label"
                );

                h.get_by_role_and_label(egui::Role::Button, &quick_lbl)
                    .click();
                h.run_steps(2);
                let open_rect = h
                    .get_by_role_and_label(egui::Role::Button, &open_launcher_lbl)
                    .rect();
                assert!(safe_rect.contains_rect(open_rect.shrink(0.5)));
                drop(h);
                assert!(app.mobile_game.floating_menu_expanded);
            }
        });
    }
}

#[test]
fn egui_modal_short_landscape_high_font_scale_stays_in_viewport_and_scrolls_to_confirm() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = false;
            app.settings.font_scale = 1.6;

            let confirm_lbl = app
                .i18n
                .tr(
                    "Bắt đầu sử dụng TriHienKun Laucher",
                    "Get Started with TriHienKun Laucher",
                )
                .to_owned();
            let welcome_lbl = app
                .i18n
                .tr(
                    "Chào mừng đến với TriHienKun Laucher!",
                    "Welcome to TriHienKun Laucher!",
                )
                .to_owned();

            let vp_cell = std::cell::Cell::new(Rect::NOTHING);
            let mut h = Harness::builder()
                .with_size(vec2(800.0, 380.0))
                .with_pixels_per_point(1.0)
                .with_theme(egui::Theme::Light)
                .with_os(egui::os::OperatingSystem::Windows)
                .with_accessibility_check(false)
                .with_context_setup(|ctx| {
                    crate::theme::install_unicode_fonts(ctx);
                    crate::theme::apply_theme_with_scale(
                        ctx,
                        ThemeMode::Light,
                        AccentPreset::Emerald,
                        1.6,
                    );
                })
                .build_ui(|ui| {
                    crate::views::render_root_ui(app, ui, None);
                    vp_cell.set(ui.ctx().content_rect());
                });
            h.input_mut().time = None;
            h.run_steps(3);
            let viewport_rect = vp_cell.get();

            let heading_rect = h.get_by_label(&welcome_lbl).rect();
            assert!(
                viewport_rect.contains_rect(heading_rect.shrink(0.5)),
                "initial setup modal heading overflowed short viewport {viewport_rect:?}: {heading_rect:?}"
            );

            let mut confirm_visible = false;
            for _ in 0..30 {
                if h.query_by_role_and_label(egui::Role::Button, &confirm_lbl)
                    .is_some_and(|n| viewport_rect.expand(0.5).contains_rect(n.rect()))
                {
                    confirm_visible = true;
                    break;
                }
                h.input_mut().events.extend([
                    egui::Event::PointerMoved(viewport_rect.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, -140.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                h.run_steps(8);
            }
            assert!(
                confirm_visible,
                "egui::Modal confirm button never scrolled into short viewport {viewport_rect:?}: {:?}",
                h.query_by_role_and_label(egui::Role::Button, &confirm_lbl).map(|n| n.rect())
            );

            h.get_by_role_and_label(egui::Role::Button, &confirm_lbl)
                .click();
            h.run_steps(3);
            drop(h);
            assert!(app.settings.setup_completed);
        });
    }
}

#[test]
fn mod_card_narrow_portrait_and_wide_desktop_responsive_no_collision() {
    use crate::state::ActiveSection;
    use thk_core::models::{GameProfile, LoaderType, ProviderSource};
    use thk_mods::{
        ContentUpdateCandidate, LocalContentItem, ProjectSummary, ProjectVersion, VersionFile,
    };

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            let prof = GameProfile {
                id: "mod-test-prof".into(),
                name: "Responsive Mod Layout Profile".into(),
                game_version: "1.20.4".into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.15.7".into()),
                instance_path: "visual-test-mod-profile".into(),
                is_custom_path: false,
                ram_mb: 4096,
                java_path: None,
                jvm_args: String::new(),
                auto_perf_mods: false,
                icon_url: None,
                window_width: Some(1280),
                window_height: Some(720),
                fullscreen: false,
                use_server_skin: false,
                multicore_boot_booster: true,
                total_play_seconds: 1200,
                session_count: 2,
                crash_count: 0,
                last_played_at: None,
                created_at: 0,
            };
            app.home.profiles = vec![prof.clone()];
            app.select_profile(prof.id);

            let item_curse = LocalContentItem {
                file_name: "jei-1.20.4-fabric-17.3.0.49.jar".into(),
                base_file_name: "jei-1.20.4-fabric-17.3.0.49.jar".into(),
                enabled: true,
                size_bytes: 2_456_789,
                title: "Just Enough Items (JEI) Fabric Edition".into(),
                version_number: "17.3.0.49".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("jei".into()),
                icon_url: None,
            };
            let item_modrinth = LocalContentItem {
                file_name: "fabric-api-0.92.2+1.20.4.jar".into(),
                base_file_name: "fabric-api-0.92.2+1.20.4.jar".into(),
                enabled: true,
                size_bytes: 1_876_543,
                title: "Fabric API Essential Library".into(),
                version_number: "0.92.2".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("fabric-api".into()),
                icon_url: None,
            };
            app.home.local_items = vec![item_curse, item_modrinth];

            let upd = ContentUpdateCandidate {
                file_name: "fabric-api-0.92.2+1.20.4.jar".into(),
                title: "Fabric API".into(),
                current_version: "0.92.2".into(),
                latest_version: ProjectVersion {
                    id: "ver-latest".into(),
                    project_id: "fabric-api".into(),
                    provider: ProviderSource::Modrinth,
                    name: "0.97.0+1.20.4".into(),
                    version_number: "0.97.0".into(),
                    release_channel: "release".into(),
                    published_at: None,
                    game_versions: vec!["1.20.4".into()],
                    loaders: vec!["fabric".into()],
                    files: vec![VersionFile {
                        url: "https://example.com/fabric-api-0.97.0.jar".into(),
                        filename: "fabric-api-0.97.0+1.20.4.jar".into(),
                        size: 2_000_000,
                        sha1: None,
                        sha512: None,
                        primary: true,
                    }],
                    dependencies: vec![],
                    server_pack_file_id: None,
                },
                summary: ProjectSummary {
                    provider: ProviderSource::Modrinth,
                    project_id: "fabric-api".into(),
                    slug: "fabric-api".into(),
                    title: "Fabric API".into(),
                    summary: "Core API for Fabric mods".into(),
                    author: "FabricMC".into(),
                    downloads: 10_000_000,
                    icon_url: None,
                    categories: vec!["library".into()],
                    updated_at: None,
                    content_kind: thk_core::models::ContentKind::Mod,
                },
            };
            app.home.content_updates = vec![upd];

            app.section = ActiveSection::Home;
            app.home.active_tab = HomeTab::Mods;

            let delete_lbl = app.i18n.tr("Xóa", "Delete").to_owned();
            let update_word = app.i18n.t("mods.update").to_owned();

            let viewports = [
                ("mobile_portrait_360", 360.0_f32, 800.0_f32),
                ("mobile_portrait_412", 412.0_f32, 892.0_f32),
                ("desktop_wide", 1280.0_f32, 800.0_f32),
            ];

            for (vp_name, width, height) in viewports {
                let harness = harness_scaled(width, height, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });

                let delete_nodes: Vec<_> = harness
                    .query_all_by_label(&delete_lbl)
                    .map(|n| n.rect())
                    .collect();
                assert!(
                    !delete_nodes.is_empty(),
                    "Delete button must be visible on {vp_name}"
                );

                let badge_cf = harness.query_by_label("CurseForge").map(|n| n.rect());
                let badge_mr = harness.query_by_label("Modrinth").map(|n| n.rect());
                let file_jei = harness
                    .query_by_label_contains("jei-1.20.4-fabric")
                    .map(|n| n.rect());

                let update_nodes: Vec<_> = harness
                    .query_all_by_label_contains(&update_word)
                    .map(|n| n.rect())
                    .collect();

                for del_rect in &delete_nodes {
                    assert!(
                        del_rect.right() <= width + 1.0,
                        "Delete button overflowed {vp_name}: {del_rect:?}"
                    );
                    if let Some(cf) = badge_cf {
                        assert!(
                            !del_rect.intersects(cf),
                            "Delete button collided with CurseForge badge on {vp_name}: delete={del_rect:?}, badge={cf:?}"
                        );
                    }
                    if let Some(mr) = badge_mr {
                        assert!(
                            !del_rect.intersects(mr),
                            "Delete button collided with Modrinth badge on {vp_name}: delete={del_rect:?}, badge={mr:?}"
                        );
                    }
                    if let Some(fj) = file_jei {
                        assert!(
                            !del_rect.intersects(fj),
                            "Delete button collided with filename on {vp_name}: delete={del_rect:?}, file={fj:?}"
                        );
                    }
                }

                for upd_rect in &update_nodes {
                    assert!(
                        upd_rect.right() <= width + 1.0,
                        "Update button overflowed {vp_name}: {upd_rect:?}"
                    );
                    if let Some(cf) = badge_cf {
                        assert!(
                            !upd_rect.intersects(cf),
                            "Update button collided with CurseForge badge on {vp_name}: update={upd_rect:?}, badge={cf:?}"
                        );
                    }
                    if let Some(mr) = badge_mr {
                        assert!(
                            !upd_rect.intersects(mr),
                            "Update button collided with Modrinth badge on {vp_name}: update={upd_rect:?}, badge={mr:?}"
                        );
                    }
                }

                drop(harness);
            }
        });
    }
}

#[test]
fn mod_card_interactive_toggle_delete_and_online_addons_layout() {
    use crate::state::ActiveSection;
    use thk_core::models::{GameProfile, LoaderType, ProviderSource};
    use thk_mods::{
        ContentUpdateCandidate, LocalContentItem, ProjectSummary, ProjectVersion, VersionFile,
    };

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        let instance_dir = app.paths.instances_dir.join("interactive-mod-instance");
        let mods_dir = instance_dir.join("mods");
        std::fs::create_dir_all(&mods_dir).expect("create mods dir");
        let jei_file = mods_dir.join("jei-1.20.4-fabric-17.3.0.49.jar");
        let fapi_file = mods_dir.join("fabric-api-0.92.2+1.20.4.jar");
        std::fs::write(&jei_file, b"PK\x03\x04jei").expect("write jei");
        std::fs::write(&fapi_file, b"PK\x03\x04fapi").expect("write fapi");

        let prof = GameProfile {
            id: "interactive-mod-prof".into(),
            name: "Interactive Mod Test Profile".into(),
            game_version: "1.20.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.15.7".into()),
            instance_path: instance_dir,
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1280),
            window_height: Some(720),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 1200,
            session_count: 2,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.db.upsert_profile(&prof).expect("upsert profile");
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id.clone());

        let item_curse = LocalContentItem {
            file_name: "jei-1.20.4-fabric-17.3.0.49.jar".into(),
            base_file_name: "jei-1.20.4-fabric-17.3.0.49.jar".into(),
            enabled: true,
            size_bytes: 2_456_789,
            title: "Just Enough Items (JEI) Fabric Edition".into(),
            version_number: "17.3.0.49".into(),
            provider: ProviderSource::CurseForge,
            project_id: Some("jei".into()),
            icon_url: None,
        };
        let item_modrinth = LocalContentItem {
            file_name: "fabric-api-0.92.2+1.20.4.jar".into(),
            base_file_name: "fabric-api-0.92.2+1.20.4.jar".into(),
            enabled: true,
            size_bytes: 1_876_543,
            title: "Fabric API Essential Library".into(),
            version_number: "0.92.2".into(),
            provider: ProviderSource::Modrinth,
            project_id: Some("fabric-api".into()),
            icon_url: None,
        };
        app.home.local_items = vec![item_curse, item_modrinth];

        let upd = ContentUpdateCandidate {
            file_name: "fabric-api-0.92.2+1.20.4.jar".into(),
            title: "Fabric API".into(),
            current_version: "0.92.2".into(),
            latest_version: ProjectVersion {
                id: "ver-latest".into(),
                project_id: "fabric-api".into(),
                provider: ProviderSource::Modrinth,
                name: "0.97.0+1.20.4".into(),
                version_number: "0.97.0".into(),
                release_channel: "release".into(),
                published_at: None,
                game_versions: vec!["1.20.4".into()],
                loaders: vec!["fabric".into()],
                files: vec![VersionFile {
                    url: "https://example.com/fabric-api-0.97.0.jar".into(),
                    filename: "fabric-api-0.97.0+1.20.4.jar".into(),
                    size: 2_000_000,
                    sha1: None,
                    sha512: None,
                    primary: true,
                }],
                dependencies: vec![],
                server_pack_file_id: None,
            },
            summary: ProjectSummary {
                provider: ProviderSource::Modrinth,
                project_id: "fabric-api".into(),
                slug: "fabric-api".into(),
                title: "Fabric API".into(),
                summary: "Core API for Fabric mods".into(),
                author: "FabricMC".into(),
                downloads: 10_000_000,
                icon_url: None,
                categories: vec!["library".into()],
                updated_at: None,
                content_kind: thk_core::models::ContentKind::Mod,
            },
        };
        app.home.content_updates = vec![upd];

        app.section = ActiveSection::Home;
        app.home.active_tab = HomeTab::Mods;

        {
            let jei_disabled = mods_dir.join("jei-1.20.4-fabric-17.3.0.49.jar.disabled");
            assert!(jei_file.is_file());
            assert!(!jei_disabled.exists());
            assert_eq!(app.home.local_items.len(), 2);

            let mut harness_visible = harness_scaled(360.0, 1400.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            let cb_rects: Vec<_> = harness_visible
                .query_all_by_role(egui::Role::CheckBox)
                .map(|n| n.rect())
                .collect();
            assert_eq!(cb_rects.len(), 2);
            for rect in &cb_rects {
                assert!(rect.width() > 0.0 && rect.height() > 0.0 && rect.right() <= 361.0);
            }

            let cb0 = harness_visible
                .query_all_by_role(egui::Role::CheckBox)
                .next()
                .expect("first mod checkbox");
            cb0.click();
            harness_visible.run_steps(3);
            drop(harness_visible);

            assert!(!jei_file.exists());
            assert!(jei_disabled.is_file());
            assert!(!app.home.local_items[0].enabled);
            assert_eq!(
                app.home.local_items[0].file_name,
                "jei-1.20.4-fabric-17.3.0.49.jar.disabled"
            );

            let mut harness_del = harness_scaled(360.0, 1400.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            let del_btn = harness_del
                .query_all_by_label("Xóa")
                .next()
                .expect("first mod delete button");
            assert!(del_btn.rect().right() <= 361.0);
            del_btn.click();
            harness_del.run_steps(3);
            drop(harness_del);

            assert!(!jei_file.exists());
            assert!(!jei_disabled.exists());
            assert!(fapi_file.is_file());
            assert_eq!(app.home.local_items.len(), 1);
            assert_eq!(
                app.home.local_items[0].file_name,
                "fabric-api-0.92.2+1.20.4.jar"
            );
        }

        {
            app.section = ActiveSection::Home;
            app.home.active_tab = HomeTab::Mods;
            app.home.show_online_browser = true;
            app.home.online_hits = vec![ProjectSummary {
                provider: ProviderSource::Modrinth,
                project_id: "sodium".into(),
                slug: "sodium".into(),
                title: "Sodium Rendering Engine with Extended Performance Optimization Subsystems"
                    .into(),
                summary: "Modern rendering engine and client-side optimization mod for Minecraft that greatly improves frame rates and reduces micro-stutter.".into(),
                author: "CaffeineMC Team".into(),
                downloads: 25_000_000,
                icon_url: None,
                categories: vec!["optimization".into()],
                updated_at: None,
                content_kind: thk_core::models::ContentKind::Mod,
            }];

            let select_ver_label = app.i18n.tr("Chọn bản cài", "Select Version").to_owned();
            let viewports = [
                ("ultra_narrow_280", 280.0_f32, 700.0_f32),
                ("small_phone_320", 320.0_f32, 700.0_f32),
                ("standard_phone_360", 360.0_f32, 800.0_f32),
                ("large_phone_412", 412.0_f32, 892.0_f32),
                ("threshold_narrow_499", 499.0_f32, 800.0_f32),
                ("threshold_wide_500", 500.0_f32, 800.0_f32),
                ("desktop_wide_1280", 1280.0_f32, 800.0_f32),
            ];

            for (vp_name, width, height) in viewports {
                let harness = harness_scaled(width, height, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });

                let select_nodes: Vec<_> = harness
                    .query_all_by_label_contains(&select_ver_label)
                    .map(|n| n.rect())
                    .collect();
                assert!(
                    !select_nodes.is_empty(),
                    "Select Version button must be visible for online search hits on {vp_name}"
                );

                for sel_rect in &select_nodes {
                    assert!(
                        sel_rect.right() <= width + 1.0,
                        "Select Version button overflowed right viewport on {vp_name}: {sel_rect:?}"
                    );
                    assert!(
                        sel_rect.left() >= -1.0,
                        "Select Version button underflowed left viewport on {vp_name}: {sel_rect:?}"
                    );
                    assert!(
                        sel_rect.width() >= 24.0 && sel_rect.height() >= 24.0,
                        "Select Version button touch target too small on {vp_name}: {:?}",
                        sel_rect.size()
                    );
                }

                drop(harness);
            }
            app.home.show_online_browser = false;
        }

        {
            use crate::state::ServerTab;
            use thk_mods::ServerAddonFile;
            use thk_server::ServerRuntimeState;

            let srv = server_fixture();
            app.servers.servers = vec![srv.clone()];
            app.servers.selected_server_id = Some(srv.id.clone());
            app.servers
                .server_states
                .insert(srv.id.clone(), ServerRuntimeState::Online);
            app.servers.active_tab = ServerTab::PluginsMods;
            app.section = ActiveSection::Servers;

            app.servers.installed_addons = vec![
                ServerAddonFile {
                    file_name: "EssentialsX-2.20.1.jar".into(),
                    base_file_name: "EssentialsX-2.20.1.jar".into(),
                    folder: "plugins".into(),
                    enabled: true,
                    size_bytes: 4_567_890,
                    title: "EssentialsX Core Management Suite".into(),
                    version_number: "2.20.1".into(),
                },
                ServerAddonFile {
                    file_name: "dynmap-3.7-beta-3-spigot.jar".into(),
                    base_file_name: "dynmap-3.7-beta-3-spigot.jar".into(),
                    folder: "plugins".into(),
                    enabled: false,
                    size_bytes: 28_123_456,
                    title: "Dynamic Web Map Renderer".into(),
                    version_number: "3.7-beta-3".into(),
                },
            ];

            let viewports = [
                ("server_ultra_narrow_280", 280.0_f32, 700.0_f32),
                ("server_small_phone_320", 320.0_f32, 700.0_f32),
                ("server_standard_phone_360", 360.0_f32, 800.0_f32),
                ("server_threshold_narrow_499", 499.0_f32, 800.0_f32),
                ("server_threshold_wide_500", 500.0_f32, 800.0_f32),
                ("server_desktop_wide_1280", 1280.0_f32, 800.0_f32),
            ];

            for (vp_name, width, height) in viewports {
                let harness = harness_scaled(width, height, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });

                let del_nodes: Vec<_> = harness
                    .query_all_by_label("Xóa")
                    .map(|n| n.rect())
                    .collect();
                assert_eq!(
                    del_nodes.len(),
                    2,
                    "Expected 2 server addon delete buttons on {vp_name}, found {}",
                    del_nodes.len()
                );

                for del_rect in &del_nodes {
                    assert!(
                        del_rect.right() <= width + 1.0,
                        "Server delete button overflowed {vp_name}: {del_rect:?}"
                    );
                    assert!(
                        del_rect.left() >= -1.0,
                        "Server delete button underflowed {vp_name}: {del_rect:?}"
                    );
                    assert!(
                        del_rect.width() >= 24.0 && del_rect.height() >= 24.0,
                        "Server delete button touch target too small on {vp_name}: {:?}",
                        del_rect.size()
                    );
                }

                drop(harness);
            }

            app.servers.installed_addons = (0..240)
                .map(|idx| ServerAddonFile {
                    file_name: format!("server_addon_{idx:03}.jar"),
                    base_file_name: format!("server_addon_{idx:03}.jar"),
                    folder: "plugins".into(),
                    enabled: idx % 2 == 0,
                    size_bytes: 1_024_000,
                    title: if idx == 42 {
                        "Bộ Tối Ưu Máy Chủ Đỉnh Cao".into()
                    } else {
                        format!("Server Addon {idx:03}")
                    },
                    version_number: "1.0.0".into(),
                })
                .collect();

            let virt_harness = harness_scaled(800.0, 640.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            let virt_del_count = virt_harness.query_all_by_label("Xóa").count();
            assert!(
                (2..=25).contains(&virt_del_count),
                "Server addons list should virtualize 240 rows, found {virt_del_count}"
            );
            drop(virt_harness);

            app.servers.addon_filter = "đỉnh cao".into();
            let flt_harness = harness_scaled(800.0, 640.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            assert_eq!(flt_harness.query_all_by_label("Xóa").count(), 1);
            drop(flt_harness);
        }
    });
}

#[test]
fn mod_card_stress_viewport_and_extreme_content() {
    use crate::state::ActiveSection;
    use thk_core::models::{GameProfile, LoaderType, ProviderSource};
    use thk_mods::{
        ContentUpdateCandidate, LocalContentItem, ProjectSummary, ProjectVersion, VersionFile,
    };

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            let prof = GameProfile {
                id: "stress-mod-prof".into(),
                name: "Mod Card Stress Profile".into(),
                game_version: "1.20.4".into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.15.7".into()),
                instance_path: "visual-test-stress-profile".into(),
                is_custom_path: false,
                ram_mb: 4096,
                java_path: None,
                jvm_args: String::new(),
                auto_perf_mods: false,
                icon_url: None,
                window_width: Some(1920),
                window_height: Some(1080),
                fullscreen: false,
                use_server_skin: false,
                multicore_boot_booster: true,
                total_play_seconds: 5000,
                session_count: 10,
                crash_count: 0,
                last_played_at: None,
                created_at: 0,
            };
            app.home.profiles = vec![prof.clone()];
            app.select_profile(prof.id);

            let item_update_enabled = LocalContentItem {
                file_name: "super_ultra_extremely_long_unbreakable_filename_with_no_spaces_that_tests_break_anywhere_behavior_in_bounded_wrap_label_test_case_extension_version_number_final_release.jar".into(),
                base_file_name: "super_ultra_extremely_long_unbreakable_filename_with_no_spaces_that_tests_break_anywhere_behavior_in_bounded_wrap_label_test_case_extension_version_number_final_release.jar".into(),
                enabled: true,
                size_bytes: 123_456_789,
                title: "Extremely Long Mod Title Stretching Way Beyond Normal Limits Testing Maximum Bounding Box Wrap And Overflow Protection Under Heavy Stress 100+ Characters".into(),
                version_number: "1.20.4-fabric-0.92.2+build.99999.alpha-extremely-long-custom-build-metadata-version-string-overflow-check".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("curse-stress-mod".into()),
                icon_url: None,
            };

            let item_no_update_disabled = LocalContentItem {
                file_name: "second_ultra_super_long_unbreakable_filename_without_spaces_testing_disabled_state_and_safe_wrap_boundary_conditions_in_mod_manager_test_suite_target_jar.jar".into(),
                base_file_name: "second_ultra_super_long_unbreakable_filename_without_spaces_testing_disabled_state_and_safe_wrap_boundary_conditions_in_mod_manager_test_suite_target_jar.jar".into(),
                enabled: false,
                size_bytes: 45_678_901,
                title: "Another Very Massive Mod Name Designed To Challenge Space Allocation Without Update Candidate And In Disabled State 100+ Chars Length".into(),
                version_number: "v99.88.77-release-channel-candidate-extreme-version-length-string".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("modrinth-stress-mod".into()),
                icon_url: None,
            };

            let item_update_disabled = LocalContentItem {
                file_name: "third_extremely_long_unbreakable_mod_file_name_designed_to_verify_no_overlap_with_delete_buttons_on_mobile_portrait_and_desktop_screens_verified_release.jar".into(),
                base_file_name: "third_extremely_long_unbreakable_mod_file_name_designed_to_verify_no_overlap_with_delete_buttons_on_mobile_portrait_and_desktop_screens_verified_release.jar".into(),
                enabled: false,
                size_bytes: 8_900_000,
                title: "Sodium PBR Ambient Occlusion And Dynamic Lights Extra Extended Edition Version 4.0 Testing Boundary In Disabled State 100+ Chars".into(),
                version_number: "4.0.0-preview.8.build.12345".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("sodium-extra-stress".into()),
                icon_url: None,
            };

            let item_no_update_enabled = LocalContentItem {
                file_name: "fourth_extremely_unbreakable_performance_enhancement_and_shader_compatibility_mod_file_name_stretching_over_one_hundred_and_fifty_characters_in_length.jar".into(),
                base_file_name: "fourth_extremely_unbreakable_performance_enhancement_and_shader_compatibility_mod_file_name_stretching_over_one_hundred_and_fifty_characters_in_length.jar".into(),
                enabled: true,
                size_bytes: 3_500_000,
                title: "OptiFabric Performance Enhancer And Shader Compatibility Layer For Modern High-Resolution Texture Packs And Massive Shaders 100+ Chars".into(),
                version_number: "1.14.0-beta.2".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("optifabric-stress".into()),
                icon_url: None,
            };

            app.home.local_items = vec![
                item_update_enabled.clone(),
                item_no_update_disabled.clone(),
                item_update_disabled.clone(),
                item_no_update_enabled.clone(),
            ];

            let upd1 = ContentUpdateCandidate {
                file_name: item_update_enabled.file_name.clone(),
                title: item_update_enabled.title.clone(),
                current_version: item_update_enabled.version_number.clone(),
                latest_version: ProjectVersion {
                    id: "ver-latest-1".into(),
                    project_id: "curse-stress-mod".into(),
                    provider: ProviderSource::CurseForge,
                    name: "2.0.0-massive-update-candidate-version-number-exceeding-any-standard-release-tag-string-boundary".into(),
                    version_number: "2.0.0-massive-update-candidate-version-number-exceeding-any-standard-release-tag-string-boundary".into(),
                    release_channel: "release".into(),
                    published_at: None,
                    game_versions: vec!["1.20.4".into()],
                    loaders: vec!["fabric".into()],
                    files: vec![VersionFile {
                        url: "https://example.com/file1.jar".into(),
                        filename: "file1.jar".into(),
                        size: 5_000_000,
                        sha1: None,
                        sha512: None,
                        primary: true,
                    }],
                    dependencies: vec![],
                    server_pack_file_id: None,
                },
                summary: ProjectSummary {
                    provider: ProviderSource::CurseForge,
                    project_id: "curse-stress-mod".into(),
                    slug: "curse-stress-mod".into(),
                    title: "Curse Stress Mod".into(),
                    summary: "Summary".into(),
                    author: "Tester".into(),
                    downloads: 1000,
                    icon_url: None,
                    categories: vec![],
                    updated_at: None,
                    content_kind: thk_core::models::ContentKind::Mod,
                },
            };

            let upd3 = ContentUpdateCandidate {
                file_name: item_update_disabled.file_name.clone(),
                title: item_update_disabled.title.clone(),
                current_version: item_update_disabled.version_number.clone(),
                latest_version: ProjectVersion {
                    id: "ver-latest-3".into(),
                    project_id: "sodium-extra-stress".into(),
                    provider: ProviderSource::CurseForge,
                    name: "4.1.0-hotfix.1".into(),
                    version_number: "4.1.0-hotfix.1".into(),
                    release_channel: "release".into(),
                    published_at: None,
                    game_versions: vec!["1.20.4".into()],
                    loaders: vec!["fabric".into()],
                    files: vec![VersionFile {
                        url: "https://example.com/file3.jar".into(),
                        filename: "file3.jar".into(),
                        size: 9_000_000,
                        sha1: None,
                        sha512: None,
                        primary: true,
                    }],
                    dependencies: vec![],
                    server_pack_file_id: None,
                },
                summary: ProjectSummary {
                    provider: ProviderSource::CurseForge,
                    project_id: "sodium-extra-stress".into(),
                    slug: "sodium-extra-stress".into(),
                    title: "Sodium Extra Stress".into(),
                    summary: "Summary".into(),
                    author: "Tester".into(),
                    downloads: 2000,
                    icon_url: None,
                    categories: vec![],
                    updated_at: None,
                    content_kind: thk_core::models::ContentKind::Mod,
                },
            };

            app.home.content_updates = vec![upd1, upd3];

            app.section = ActiveSection::Home;
            app.home.active_tab = HomeTab::Mods;

            let delete_lbl = app.i18n.tr("Xóa", "Delete").to_owned();
            let update_word = app.i18n.t("mods.update").to_owned();

            let viewports = [
                ("ultra_narrow_320", 320.0_f32, 1200.0_f32),
                ("narrow_android_360", 360.0_f32, 1200.0_f32),
                ("iphone_narrow_390", 390.0_f32, 1200.0_f32),
                ("pixel_narrow_412", 412.0_f32, 1200.0_f32),
                ("wide_mobile_480", 480.0_f32, 1200.0_f32),
                ("threshold_narrow_499", 499.0_f32, 1200.0_f32),
                ("threshold_wide_501", 501.0_f32, 1200.0_f32),
                ("threshold_panel_499", 519.0_f32, 1200.0_f32),
                ("threshold_panel_501", 521.0_f32, 1200.0_f32),
                ("desktop_1080p", 1920.0_f32, 1080.0_f32),
                ("desktop_1440p", 2560.0_f32, 1440.0_f32),
                ("desktop_4k", 3840.0_f32, 2160.0_f32),
            ];

            for (vp_name, width, height) in viewports {
                let harness = harness_scaled(width, height, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });

                let delete_nodes: Vec<_> = harness
                    .query_all_by_label(&delete_lbl)
                    .map(|n| n.rect())
                    .collect();
                assert_eq!(
                    delete_nodes.len(),
                    4,
                    "Expected 4 delete buttons for 4 mod cards on {vp_name}, found {}",
                    delete_nodes.len()
                );

                let badge_cf_nodes: Vec<_> = harness
                    .query_all_by_label("CurseForge")
                    .map(|n| n.rect())
                    .collect();
                let badge_mr_nodes: Vec<_> = harness
                    .query_all_by_label("Modrinth")
                    .map(|n| n.rect())
                    .collect();

                let update_badge_nodes: Vec<_> = harness
                    .query_all_by_label_contains(&update_word)
                    .filter(|n| n.accesskit_node().role() != egui::accesskit::Role::Button)
                    .map(|n| n.rect())
                    .collect();
                assert!(
                    update_badge_nodes.len() >= 2,
                    "Expected at least 2 update badges on {vp_name}, found {}",
                    update_badge_nodes.len()
                );

                let all_badges: Vec<_> = badge_cf_nodes
                    .iter()
                    .chain(badge_mr_nodes.iter())
                    .chain(update_badge_nodes.iter())
                    .copied()
                    .collect();
                assert!(
                    !all_badges.is_empty(),
                    "Badges must be present on {vp_name}"
                );

                let file_label_nodes: Vec<_> = harness
                    .query_all_by_label_contains(".jar")
                    .map(|n| n.rect())
                    .collect();
                assert_eq!(
                    file_label_nodes.len(),
                    4,
                    "Expected 4 .jar file labels on {vp_name}, found {}",
                    file_label_nodes.len()
                );

                let update_btn_nodes: Vec<_> = harness
                    .query_all_by_label_contains(&update_word)
                    .filter(|n| {
                        let a_node = n.accesskit_node();
                        if a_node.role() != egui::accesskit::Role::Button {
                            return false;
                        }
                        let a_label = a_node.label();
                        let lbl = a_label.as_deref().unwrap_or_default();
                        !lbl.contains('→')
                            && !lbl.contains("->")
                            && !lbl.contains("All")
                            && !lbl.contains("tất cả")
                            && !lbl.contains("Check")
                            && !lbl.contains("Kiểm tra")
                    })
                    .map(|n| n.rect())
                    .collect();
                assert_eq!(
                    update_btn_nodes.len(),
                    2,
                    "Expected 2 update buttons for 2 candidates on {vp_name}, found {}",
                    update_btn_nodes.len()
                );

                for del_rect in &delete_nodes {
                    assert!(
                        del_rect.right() <= width + 1.0,
                        "Delete button overflowed right viewport on {vp_name}: {del_rect:?}"
                    );
                    assert!(
                        del_rect.left() >= -1.0,
                        "Delete button underflowed left viewport on {vp_name}: {del_rect:?}"
                    );
                    for b_rect in &all_badges {
                        assert!(
                            !del_rect.intersects(*b_rect),
                            "Delete button collided with badge on {vp_name}: delete={del_rect:?}, badge={b_rect:?}"
                        );
                    }
                    for f_rect in &file_label_nodes {
                        assert!(
                            !del_rect.intersects(*f_rect),
                            "Delete button collided with file label on {vp_name}: delete={del_rect:?}, file={f_rect:?}"
                        );
                    }
                }

                for upd_rect in &update_btn_nodes {
                    assert!(
                        upd_rect.right() <= width + 1.0,
                        "Update button overflowed right viewport on {vp_name}: {upd_rect:?}"
                    );
                    assert!(
                        upd_rect.left() >= -1.0,
                        "Update button underflowed left viewport on {vp_name}: {upd_rect:?}"
                    );
                    for b_rect in &all_badges {
                        assert!(
                            !upd_rect.intersects(*b_rect),
                            "Update button collided with badge on {vp_name}: update={upd_rect:?}, badge={b_rect:?}"
                        );
                    }
                    for f_rect in &file_label_nodes {
                        assert!(
                            !upd_rect.intersects(*f_rect),
                            "Update button collided with file label on {vp_name}: update={upd_rect:?}, file={f_rect:?}"
                        );
                    }
                    for del_rect in &delete_nodes {
                        assert!(
                            !upd_rect.intersects(*del_rect),
                            "Update button collided with delete button on {vp_name}: update={upd_rect:?}, delete={del_rect:?}"
                        );
                    }
                }

                for f_rect in &file_label_nodes {
                    assert!(
                        f_rect.right() <= width + 1.0,
                        "File label overflowed right viewport on {vp_name}: {f_rect:?}"
                    );
                    assert!(
                        f_rect.left() >= -1.0,
                        "File label underflowed left viewport on {vp_name}: {f_rect:?}"
                    );
                }

                for b_rect in &all_badges {
                    assert!(
                        b_rect.right() <= width + 1.0,
                        "Badge overflowed right viewport on {vp_name}: {b_rect:?}"
                    );
                    assert!(
                        b_rect.left() >= -1.0,
                        "Badge underflowed left viewport on {vp_name}: {b_rect:?}"
                    );
                }

                drop(harness);
            }
        });
    }
}

#[test]
fn mod_list_virtualization_renders_only_visible_slice_with_300_items() {
    let _lock = VISUAL_RENDER_LOCK.lock().unwrap();
    with_isolated_app(Language::Vi, |app| {
        use crate::state::ActiveSection;
        use thk_core::models::{GameProfile, LoaderType};
        use thk_mods::LocalContentItem;

        app.settings.setup_completed = true;
        let prof = GameProfile {
            id: "profile-virt-300".into(),
            name: "Virtualization Stress 300".into(),
            game_version: "1.20.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.15.7".into()),
            instance_path: "instances/virt-300".into(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1920),
            window_height: Some(1080),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 5000,
            session_count: 10,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id);

        app.home.local_items = (0..300)
            .map(|i| LocalContentItem {
                file_name: format!("mod_virtual_entry_{i:03}.jar"),
                base_file_name: format!("mod_virtual_entry_{i:03}.jar"),
                enabled: i % 2 == 0,
                size_bytes: 1_000_000 + (i as u64 * 10_000),
                title: format!("Virtualized Test Mod {i:03}"),
                version_number: format!("1.{i}.0"),
                provider: if i % 2 == 0 {
                    ProviderSource::CurseForge
                } else {
                    ProviderSource::Modrinth
                },
                project_id: Some(format!("proj-{i}")),
                icon_url: None,
            })
            .collect();

        assert_eq!(app.home.local_items.len(), 300);

        app.section = ActiveSection::Home;
        app.home.active_tab = HomeTab::Mods;

        let delete_lbl = app.i18n.tr("Xóa", "Delete").to_owned();

        let harness = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let rendered_delete_buttons: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
        assert!(
            rendered_delete_buttons.len() <= 15,
            "Virtualization failed: expected at most 15 rendered cards in 700pt viewport, found {}",
            rendered_delete_buttons.len()
        );
        assert!(
            rendered_delete_buttons.len() >= 2,
            "Expected at least 2 rendered cards in 700pt viewport, found {}",
            rendered_delete_buttons.len()
        );
        drop(harness);

        let harness_desktop = harness_scaled(1000.0, 1200.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let rendered_desktop: Vec<_> = harness_desktop.query_all_by_label(&delete_lbl).collect();
        assert!(
            rendered_desktop.len() <= 20,
            "Virtualization failed on desktop 1200pt viewport: found {} cards",
            rendered_desktop.len()
        );
        assert!(
            rendered_desktop.len() >= 6,
            "Expected at least 6 rendered cards on desktop 1200pt viewport, found {}",
            rendered_desktop.len()
        );
        drop(harness_desktop);

        let harness_narrow = harness_scaled(360.0, 800.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let rendered_narrow: Vec<_> = harness_narrow.query_all_by_label(&delete_lbl).collect();
        assert!(
            rendered_narrow.len() <= 15,
            "Virtualization failed on mobile narrow viewport: found {} cards",
            rendered_narrow.len()
        );
        assert!(
            rendered_narrow.len() >= 2,
            "Expected at least 2 rendered cards on mobile viewport, found {}",
            rendered_narrow.len()
        );
        drop(harness_narrow);

        app.home.local_filter = "042".into();
        let harness_filter = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let filtered_delete: Vec<_> = harness_filter.query_all_by_label(&delete_lbl).collect();
        assert_eq!(
            filtered_delete.len(),
            1,
            "Expected exactly 1 card rendered for filter '042', found {}",
            filtered_delete.len()
        );
        drop(harness_filter);
    });
}

#[test]
fn mod_list_virtualization_scales_to_1000_mods() {
    let _lock = VISUAL_RENDER_LOCK.lock().unwrap();
    with_isolated_app(Language::Vi, |app| {
        use crate::state::ActiveSection;
        use std::time::Instant;
        use thk_core::models::{GameProfile, LoaderType};
        use thk_mods::LocalContentItem;

        app.settings.setup_completed = true;
        let prof = GameProfile {
            id: "profile-stress-extreme".into(),
            name: "Mod Scale Test Profile".into(),
            game_version: "1.20.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.15.7".into()),
            instance_path: "instances/stress-extreme".into(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1920),
            window_height: Some(1080),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 5000,
            session_count: 10,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id);
        app.section = ActiveSection::Home;
        app.home.active_tab = HomeTab::Mods;

        let delete_lbl = app.i18n.tr("Xóa", "Delete").to_owned();

        let generate_mods = |count: usize| -> Vec<LocalContentItem> {
            (0..count)
                .map(|i| LocalContentItem {
                    file_name: format!("mod_virtual_extreme_{i:04}.jar"),
                    base_file_name: format!("mod_virtual_extreme_{i:04}.jar"),
                    enabled: i % 2 == 0,
                    size_bytes: 1_000_000 + (i as u64 * 15_000),
                    title: format!("Stress Mod #{i:04} Optimization Engine"),
                    version_number: format!("3.{i}.0"),
                    provider: if i % 2 == 0 {
                        ProviderSource::CurseForge
                    } else {
                        ProviderSource::Modrinth
                    },
                    project_id: Some(format!("proj-extreme-{i}")),
                    icon_url: None,
                })
                .collect()
        };

        for count in [100, 300, 500, 1000] {
            app.home.local_items = generate_mods(count);
            assert_eq!(app.home.local_items.len(), count);

            {
                let harness = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });
                let rendered: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
                assert!(
                    rendered.len() <= 20,
                    "Virtualization failed for {} mods on Desktop: expected <= 20, found {}",
                    count,
                    rendered.len()
                );
                assert!(
                    rendered.len() >= 2,
                    "Expected at least 2 cards rendered for {} mods on Desktop, found {}",
                    count,
                    rendered.len()
                );
            }

            {
                let harness = harness_scaled(360.0, 800.0, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });
                let rendered: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
                assert!(
                    rendered.len() <= 20,
                    "Virtualization failed for {} mods on Mobile: expected <= 20, found {}",
                    count,
                    rendered.len()
                );
                assert!(
                    rendered.len() >= 2,
                    "Expected at least 2 cards rendered for {} mods on Mobile, found {}",
                    count,
                    rendered.len()
                );
            }

            {
                let harness = harness_scaled(1000.0, 1200.0, 1.0, ThemeMode::Dark, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });
                let rendered: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
                assert!(
                    rendered.len() <= 25,
                    "Virtualization failed for {} mods on 1200pt: expected <= 25, found {}",
                    count,
                    rendered.len()
                );
                assert!(
                    rendered.len() >= 5,
                    "Expected at least 5 cards rendered for {} mods on 1200pt, found {}",
                    count,
                    rendered.len()
                );
            }
        }

        {
            app.home.local_items = generate_mods(1000);
            assert_eq!(app.home.local_items.len(), 1000);

            let viewport_w = 540.0;
            let viewport_h = 700.0;
            let center = pos2(viewport_w / 2.0, viewport_h / 2.0);

            let mut harness = harness_scaled(viewport_w, viewport_h, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            harness.input_mut().time = None;

            let top_cards: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert!(top_cards.len() <= 20);
            assert!(harness
                .query_by_label("Stress Mod #0000 Optimization Engine")
                .is_some());
            assert!(harness
                .query_by_label("Stress Mod #0500 Optimization Engine")
                .is_none());
            assert!(harness
                .query_by_label("Stress Mod #0999 Optimization Engine")
                .is_none());

            for _ in 0..10 {
                harness.input_mut().events.extend([
                    egui::Event::PointerMoved(center),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, -3600.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                harness.run_steps(4);
            }

            let mid_cards: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert!(
                mid_cards.len() <= 20,
                "Middle scroll cards exceeded 20: found {}",
                mid_cards.len()
            );
            assert!(
                mid_cards.len() >= 2,
                "Middle scroll cards too few: found {}",
                mid_cards.len()
            );
            assert!(
                harness
                    .query_by_label("Stress Mod #0000 Optimization Engine")
                    .is_none(),
                "Mod #0000 should have scrolled off-screen"
            );

            for _ in 0..15 {
                harness.input_mut().events.extend([
                    egui::Event::PointerMoved(center),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, -5000.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                harness.run_steps(4);
            }

            let bot_cards: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert!(
                bot_cards.len() <= 20,
                "Bottom scroll cards exceeded 20: found {}",
                bot_cards.len()
            );
            assert!(
                bot_cards.len() >= 2,
                "Bottom scroll cards too few: found {}",
                bot_cards.len()
            );
            assert!(
                harness
                    .query_by_label("Stress Mod #0999 Optimization Engine")
                    .is_some(),
                "Last mod #0999 must be rendered when scrolled to bottom"
            );
            assert!(harness
                .query_by_label("Stress Mod #0000 Optimization Engine")
                .is_none());

            for _ in 0..15 {
                harness.input_mut().events.extend([
                    egui::Event::PointerMoved(center),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, 10000.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                harness.run_steps(4);
            }

            let returned_top_cards: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert!(returned_top_cards.len() <= 20);
            assert!(harness
                .query_by_label("Stress Mod #0000 Optimization Engine")
                .is_some());
            assert!(harness
                .query_by_label("Stress Mod #0999 Optimization Engine")
                .is_none());

            drop(harness);
        }

        {
            app.home.local_items = generate_mods(1000);
            assert_eq!(app.home.local_items.len(), 1000);

            use std::sync::{Arc, Mutex};
            let durations = Arc::new(Mutex::new(Vec::with_capacity(30)));
            let dur_clone = durations.clone();

            let mut frame_count = 0usize;
            let mut harness = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, move |ui| {
                frame_count += 1;
                let t0 = Instant::now();
                crate::views::render_root_ui(app, ui, None);
                let elapsed = t0.elapsed();
                if frame_count > 3 {
                    dur_clone.lock().unwrap().push(elapsed);
                }
            });

            harness.run_steps(20);
            drop(harness);

            let recorded = durations.lock().unwrap().clone();
            assert!(!recorded.is_empty(), "No frame samples recorded");
            let total_dur: std::time::Duration = recorded.iter().copied().sum();
            let avg_dur = total_dur / recorded.len() as u32;
            assert!(
                avg_dur < std::time::Duration::from_millis(100),
                "Average virtualized frame render time exceeded 100ms guard: {avg_dur:?}"
            );
        }
    });
}

#[test]
fn mods_tab_refresh_skips_disk_world_scans() {
    let _lock = VISUAL_RENDER_LOCK.lock().unwrap();
    with_isolated_app(Language::Vi, |app| {
        use crate::state::ActiveSection;
        use thk_core::models::{GameProfile, LoaderType};

        app.settings.setup_completed = true;
        let prof_id = "prof-tab-bench";
        let inst_dir = app.paths.root.join("instances/tab-bench");
        std::fs::create_dir_all(&inst_dir).unwrap();

        let prof = GameProfile {
            id: prof_id.into(),
            name: "Tab Switch Bench".into(),
            game_version: "1.20.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.15.7".into()),
            instance_path: inst_dir.clone(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1920),
            window_height: Some(1080),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 1000,
            session_count: 5,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.db.upsert_profile(&prof).unwrap();
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id.clone());

        let saves_dir = inst_dir.join("saves");
        for w_idx in 0..5 {
            let world_dir = saves_dir.join(format!("World_Heavy_{w_idx}"));
            let region_dir = world_dir.join("region");
            let entities_dir = world_dir.join("entities");
            std::fs::create_dir_all(&region_dir).unwrap();
            std::fs::create_dir_all(&entities_dir).unwrap();
            std::fs::write(world_dir.join("level.dat"), b"DUMMY_NBT_WORLD_DATA").unwrap();
            std::fs::write(world_dir.join("icon.png"), b"DUMMY_PNG").unwrap();
            for r_idx in 0..30 {
                std::fs::write(
                    region_dir.join(format!("r.0.{r_idx}.mca")),
                    vec![0xAA; 8192],
                )
                .unwrap();
            }
            for e_idx in 0..20 {
                std::fs::write(
                    entities_dir.join(format!("r.0.{e_idx}.mca")),
                    vec![0xBB; 4096],
                )
                .unwrap();
            }
        }

        let mods_dir = inst_dir.join("mods");
        std::fs::create_dir_all(&mods_dir).unwrap();
        for m_idx in 0..50 {
            let mod_name = format!("bench_mod_{m_idx:02}.jar");
            std::fs::write(mods_dir.join(&mod_name), vec![0x50, 0x4B, 0x03, 0x04]).unwrap();
            let rec = thk_core::models::InstalledContentRecord {
                profile_id: prof_id.into(),
                content_kind: ContentKind::Mod,
                file_name: mod_name.clone(),
                sha1: "da39a3ee5e6b4b0d3255bfef95601890afd80709".into(),
                provider: ProviderSource::CurseForge,
                project_id: format!("proj-{m_idx}"),
                version_id: format!("ver-{m_idx}"),
                title: format!("Bench Mod {m_idx:02}"),
                version_number: format!("1.{m_idx}.0"),
                icon_url: None,
                enabled: true,
                installed_at: 0,
            };
            let _ = app.db.upsert_installed_content(&rec);
        }

        app.section = ActiveSection::Home;

        app.home.active_tab = HomeTab::Worlds;
        app.refresh_selected_profile_tabs();
        assert_eq!(
            app.home.worlds.len(),
            5,
            "Worlds tab must load the 5 worlds"
        );

        app.home.worlds.clear();
        app.home.active_tab = HomeTab::Mods;

        let mut total_duration = std::time::Duration::ZERO;
        let iterations = 20;

        for _ in 0..iterations {
            app.home.worlds.clear();
            let t0 = std::time::Instant::now();
            app.refresh_selected_profile_tabs();
            total_duration += t0.elapsed();
            assert_eq!(
                app.home.worlds.len(),
                0,
                "Mods tab must not trigger disk world scanning"
            );
            assert_eq!(
                app.home.local_items.len(),
                50,
                "Mods tab must load the 50 mod items"
            );
        }

        let avg_duration = total_duration / iterations;
        assert!(
            avg_duration < std::time::Duration::from_millis(100),
            "Average tab refresh duration {avg_duration:?} exceeded 100ms guard"
        );
    });
}

#[test]
fn mod_list_rapid_toggles_and_deletion_consistency() {
    let _lock = VISUAL_RENDER_LOCK.lock().unwrap();
    with_isolated_app(Language::Vi, |app| {
        use crate::state::ActiveSection;
        use thk_core::models::{GameProfile, LoaderType};

        app.settings.setup_completed = true;
        let prof_id = "prof-toggle-stress";
        let inst_dir = app.paths.root.join("instances/toggle-stress");
        let mods_dir = inst_dir.join("mods");
        std::fs::create_dir_all(&mods_dir).unwrap();

        let prof = GameProfile {
            id: prof_id.into(),
            name: "Toggle Stress".into(),
            game_version: "1.20.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.15.7".into()),
            instance_path: inst_dir.clone(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1920),
            window_height: Some(1080),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 100,
            session_count: 1,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.db.upsert_profile(&prof).unwrap();
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id.clone());

        for name in &["mod_alpha.jar", "mod_beta.jar", "mod_gamma.jar"] {
            std::fs::write(mods_dir.join(name), b"PK\x03\x04testmodcontent").unwrap();
            let rec = thk_core::models::InstalledContentRecord {
                profile_id: prof_id.into(),
                content_kind: ContentKind::Mod,
                file_name: name.to_string(),
                sha1: "da39a3ee5e6b4b0d3255bfef95601890afd80709".into(),
                provider: ProviderSource::CurseForge,
                project_id: "proj-1".into(),
                version_id: "ver-1".into(),
                title: name.to_string(),
                version_number: "1.0.0".into(),
                icon_url: None,
                enabled: true,
                installed_at: 0,
            };
            let _ = app.db.upsert_installed_content(&rec);
        }

        app.section = ActiveSection::Home;
        app.home.active_tab = HomeTab::Mods;
        app.refresh_selected_profile_tabs();
        assert_eq!(app.home.local_items.len(), 3);

        for step in 1..=50 {
            let target_enabled = step % 2 == 0;
            let current_name = {
                let item = app
                    .home
                    .local_items
                    .iter()
                    .find(|i| i.base_file_name == "mod_alpha.jar")
                    .expect("mod_alpha must exist in local_items");
                item.file_name.clone()
            };

            app.toggle_local_item(ContentKind::Mod, &current_name, target_enabled);

            let item = app
                .home
                .local_items
                .iter()
                .find(|i| i.base_file_name == "mod_alpha.jar")
                .unwrap();
            assert_eq!(
                item.enabled, target_enabled,
                "Step {step}: In-memory enabled state mismatch!"
            );
            let expected_file_name = if target_enabled {
                "mod_alpha.jar"
            } else {
                "mod_alpha.jar.disabled"
            };
            assert_eq!(
                item.file_name, expected_file_name,
                "Step {step}: In-memory file_name mismatch!"
            );

            let normal_path = mods_dir.join("mod_alpha.jar");
            let disabled_path = mods_dir.join("mod_alpha.jar.disabled");
            if target_enabled {
                assert!(
                    normal_path.is_file(),
                    "Step {step}: normal jar must exist on disk"
                );
                assert!(
                    !disabled_path.exists(),
                    "Step {step}: disabled jar must not exist"
                );
            } else {
                assert!(
                    !normal_path.exists(),
                    "Step {step}: normal jar must not exist on disk"
                );
                assert!(
                    disabled_path.is_file(),
                    "Step {step}: disabled jar must exist"
                );
            }

            let db_record = app
                .db
                .list_installed_content(prof_id, ContentKind::Mod)
                .unwrap()
                .into_iter()
                .find(|r| r.file_name == "mod_alpha.jar")
                .expect("DB record must exist");
            assert_eq!(
                db_record.enabled, target_enabled,
                "Step {step}: Database enabled column mismatch!"
            );
        }

        let harness = harness_scaled(360.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let enabled_labels: Vec<_> = harness.query_all_by_label("Đã bật").collect();
        assert!(
            !enabled_labels.is_empty(),
            "UI must render 'Đã bật' for enabled mod_alpha"
        );
        drop(harness);

        for i in 0..50 {
            let name = format!("virt_del_{i:02}.jar");
            std::fs::write(mods_dir.join(&name), b"PK\x03\x04").unwrap();
            let rec = thk_core::models::InstalledContentRecord {
                profile_id: prof_id.into(),
                content_kind: ContentKind::Mod,
                file_name: name.clone(),
                sha1: "da39a3ee5e6b4b0d3255bfef95601890afd80709".into(),
                provider: ProviderSource::Modrinth,
                project_id: format!("proj-del-{i}"),
                version_id: format!("ver-del-{i}"),
                title: name.clone(),
                version_number: "1.0.0".into(),
                icon_url: None,
                enabled: true,
                installed_at: 0,
            };
            let _ = app.db.upsert_installed_content(&rec);
        }
        app.refresh_selected_profile_tabs();
        let total_before = app.home.local_items.len();
        assert_eq!(total_before, 53);

        let del_target_top = app.home.local_items[0].file_name.clone();
        app.delete_local_item(ContentKind::Mod, &del_target_top);
        assert_eq!(app.home.local_items.len(), total_before - 1);
        assert!(!mods_dir.join(&del_target_top).exists());

        let mid_idx = app.home.local_items.len() / 2;
        let del_target_mid = app.home.local_items[mid_idx].file_name.clone();
        app.delete_local_item(ContentKind::Mod, &del_target_mid);
        assert_eq!(app.home.local_items.len(), total_before - 2);
        assert!(!mods_dir.join(&del_target_mid).exists());

        let last_idx = app.home.local_items.len() - 1;
        let del_target_bottom = app.home.local_items[last_idx].file_name.clone();
        app.delete_local_item(ContentKind::Mod, &del_target_bottom);
        assert_eq!(app.home.local_items.len(), total_before - 3);
        assert!(!mods_dir.join(&del_target_bottom).exists());

        let harness_after_del = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        drop(harness_after_del);
    });
}

#[test]
fn mod_list_virtualized_filtering_unicode_literal_and_empty_queries() {
    let _lock = VISUAL_RENDER_LOCK.lock().unwrap();
    with_isolated_app(Language::Vi, |app| {
        use crate::state::ActiveSection;
        use thk_core::models::{GameProfile, LoaderType};
        use thk_mods::LocalContentItem;

        app.settings.setup_completed = true;
        let prof = GameProfile {
            id: "prof-filter-stress".into(),
            name: "Filter Stress".into(),
            game_version: "1.20.4".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.15.7".into()),
            instance_path: "instances/filter-stress".into(),
            is_custom_path: false,
            ram_mb: 4096,
            java_path: None,
            jvm_args: String::new(),
            auto_perf_mods: false,
            icon_url: None,
            window_width: Some(1920),
            window_height: Some(1080),
            fullscreen: false,
            use_server_skin: false,
            multicore_boot_booster: true,
            total_play_seconds: 100,
            session_count: 1,
            crash_count: 0,
            last_played_at: None,
            created_at: 0,
        };
        app.home.profiles = vec![prof.clone()];
        app.select_profile(prof.id);
        app.section = ActiveSection::Home;
        app.home.active_tab = HomeTab::Mods;

        let mut items = vec![
            LocalContentItem {
                file_name: "TiengViet_Full_1.20.4.jar".into(),
                base_file_name: "TiengViet_Full_1.20.4.jar".into(),
                enabled: true,
                size_bytes: 500_000,
                title: "Bản dịch Tiếng Việt Hoàn Chỉnh".into(),
                version_number: "1.2.0".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("proj-vn".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "Toi_Uu_FPS_Cao.jar".into(),
                base_file_name: "Toi_Uu_FPS_Cao.jar".into(),
                enabled: true,
                size_bytes: 1_200_000,
                title: "Tối ưu hóa FPS Đỉnh Cao".into(),
                version_number: "2.0.0".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("proj-opti".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "Hoa_Am_Shader.jar".into(),
                base_file_name: "Hoa_Am_Shader.jar".into(),
                enabled: false,
                size_bytes: 2_000_000,
                title: "Hòa âm ánh sáng Shaders".into(),
                version_number: "1.0.0".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("proj-shader".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "regex_all_.*.jar".into(),
                base_file_name: "regex_all_.*.jar".into(),
                enabled: true,
                size_bytes: 800_000,
                title: "Wildcard .* Everywhere".into(),
                version_number: "0.1.0".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("proj-wildcard".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "regex_[test]+.jar".into(),
                base_file_name: "regex_[test]+.jar".into(),
                enabled: true,
                size_bytes: 850_000,
                title: "Regex Bracket [test]+ Matcher".into(),
                version_number: "0.2.0".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("proj-brackets".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "regex_(a|b).jar".into(),
                base_file_name: "regex_(a|b).jar".into(),
                enabled: false,
                size_bytes: 900_000,
                title: "Regex Group (a|b)".into(),
                version_number: "0.3.0".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("proj-group".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "regex_^start$end.jar".into(),
                base_file_name: "regex_^start$end.jar".into(),
                enabled: true,
                size_bytes: 950_000,
                title: "Anchor ^start$end Mod".into(),
                version_number: "0.4.0".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("proj-anchor".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "regex_{1,3}_quant.jar".into(),
                base_file_name: "regex_{1,3}_quant.jar".into(),
                enabled: true,
                size_bytes: 700_000,
                title: "Quantifier {1,3} Mod".into(),
                version_number: "0.5.0".into(),
                provider: ProviderSource::CurseForge,
                project_id: Some("proj-quant".into()),
                icon_url: None,
            },
            LocalContentItem {
                file_name: "regex_slash_\\\\.jar".into(),
                base_file_name: "regex_slash_\\\\.jar".into(),
                enabled: false,
                size_bytes: 650_000,
                title: "Backslash \\ Mod".into(),
                version_number: "0.6.0".into(),
                provider: ProviderSource::Modrinth,
                project_id: Some("proj-slash".into()),
                icon_url: None,
            },
        ];

        for i in 10..51 {
            items.push(LocalContentItem {
                file_name: format!("mod_standard_{i:03}.jar"),
                base_file_name: format!("mod_standard_{i:03}.jar"),
                enabled: i % 2 == 0,
                size_bytes: 1_000_000 + (i as u64 * 5_000),
                title: format!("Standard Utility Mod {i:03}"),
                version_number: format!("1.{i}.0"),
                provider: ProviderSource::CurseForge,
                project_id: Some(format!("proj-std-{i}")),
                icon_url: None,
            });
        }

        assert_eq!(items.len(), 50);
        app.home.local_items = items;

        let delete_lbl = app.i18n.tr("Xóa", "Delete").to_owned();

        for empty_q in ["", "   ", "\t\t", "  \n  "] {
            app.home.local_filter = empty_q.into();
            let harness = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            let rendered: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert!(
                rendered.len() >= 2 && rendered.len() <= 15,
                "Query '{empty_q}': expected virtualized slice (2..15), found {}",
                rendered.len()
            );
            drop(harness);
        }

        let regex_queries = [
            (".*", 1),
            ("[test]+", 1),
            ("(a|b)", 1),
            ("^start$end", 1),
            ("{1,3}", 1),
            ("\\", 1),
            ("(?i)", 0),
            ("([a-z]+)", 0),
            ("+", 1),
        ];
        for (q, expected_matches) in regex_queries {
            app.home.local_filter = q.into();
            let harness = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            let rendered: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert_eq!(
                rendered.len(),
                expected_matches,
                "Literal query '{q}' expected {expected_matches} rendered cards, found {}",
                rendered.len()
            );
            drop(harness);
        }

        let vn_queries = [
            ("Tiếng Việt", 1),
            ("tiếng việt", 1),
            ("TIẾNG VIỆT", 1),
            ("Tối ưu", 1),
            ("tối ưu", 1),
            ("đỉnh cao", 1),
            ("ĐỈNH CAO", 1),
            ("Hòa âm", 1),
            ("hòa âm", 1),
            ("KhôngTồnTại", 0),
        ];
        for (q, expected_matches) in vn_queries {
            app.home.local_filter = q.into();
            let harness = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
                crate::views::render_root_ui(app, ui, None);
            });
            let rendered: Vec<_> = harness.query_all_by_label(&delete_lbl).collect();
            assert_eq!(
                rendered.len(),
                expected_matches,
                "Vietnamese query '{q}' expected {expected_matches} rendered cards, found {}",
                rendered.len()
            );
            drop(harness);
        }

        app.home.local_filter = "".into();
        let harness_before = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        drop(harness_before);

        app.home.local_filter = "Wildcard .* Everywhere".into();
        let harness_after = harness_scaled(540.0, 700.0, 1.0, ThemeMode::Dark, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let rendered_after: Vec<_> = harness_after.query_all_by_label(&delete_lbl).collect();
        assert_eq!(
            rendered_after.len(),
            1,
            "Filter transition must cleanly render 1 matching item"
        );
        drop(harness_after);
    });
}

fn make_mock_icon_image(primary: egui::Color32, accent: egui::Color32) -> egui::ColorImage {
    let mut pixels = Vec::with_capacity(16 * 16);
    for y in 0..16 {
        for x in 0..16 {
            let border = x < 2 || y < 2 || x >= 14 || y >= 14;
            pixels.push(if border { accent } else { primary });
        }
    }
    egui::ColorImage::new([16, 16], pixels)
}

#[test]
fn create_modals_render_visible_optimization_suggestions_and_toggle_actions() {
    use crate::state::{NewServerSourceMode, OptimizationQueryKey};
    use thk_core::models::{ContentKind, LoaderType, ProviderSource, ServerEngine};
    use thk_mods::{
        OptimizationTarget, ProjectSummary, ProjectVersion, ResolvedOptimizationSuggestion,
        VersionFile,
    };

    fn seed_mock_textures(
        app: &mut crate::state::LauncherAppState,
        ctx: &egui::Context,
        entries: &[(&str, egui::Color32, egui::Color32)],
    ) {
        for &(url, primary, accent) in entries {
            let key = format!("64:{url}");
            let tex = ctx.load_texture(
                key.clone(),
                make_mock_icon_image(primary, accent),
                egui::TextureOptions::LINEAR,
            );
            app.modpacks.textures.insert(key, tex);
        }
    }

    fn make_suggestion(
        id: &str,
        title: &str,
        kind: ContentKind,
        loader: &str,
        recommended: bool,
        version_number: Option<&str>,
        icon_url: Option<&str>,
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
            loaders: vec![loader.to_string()],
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
        let project_summary = Some(ProjectSummary {
            provider: ProviderSource::Modrinth,
            project_id: id.to_string(),
            slug: id.to_string(),
            title: title.to_string(),
            summary: format!("Optimize with {title}"),
            author: "Modrinth".to_string(),
            downloads: 100_000,
            icon_url: icon_url.map(str::to_string),
            categories: vec!["optimization".to_string()],
            updated_at: None,
            content_kind: kind,
        });
        ResolvedOptimizationSuggestion {
            project_id: id.to_string(),
            slug: id.to_string(),
            title: title.to_string(),
            content_kind: kind,
            summary_vi: format!("Tối ưu {title}"),
            summary_en: format!("Optimize with {title}"),
            recommended_by_default: recommended,
            project_summary,
            compatible_version,
            error: None,
        }
    }

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");

    let prof_mock_icons = [
        (
            "https://cdn.modrinth.com/mock/sodium.png",
            egui::Color32::from_rgb(38, 166, 255),
            egui::Color32::from_rgb(16, 92, 180),
        ),
        (
            "https://cdn.modrinth.com/mock/lithium.png",
            egui::Color32::from_rgb(235, 110, 52),
            egui::Color32::from_rgb(160, 58, 22),
        ),
    ];

    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.home.new_draft.name = "Fabric Opt 1.21.4".into();
        app.home.new_draft.loader = LoaderType::Fabric;
        app.home.new_draft.game_version = "1.21.4".into();
        app.home.new_draft.auto_perf_mods = true;
        let prof_key = OptimizationQueryKey {
            target: OptimizationTarget::Client(LoaderType::Fabric),
            game_version: "1.21.4".into(),
        };
        app.home.new_draft.optimizations.apply_resolved(
            &prof_key,
            Ok(vec![
                make_suggestion(
                    "sodium",
                    "Sodium",
                    ContentKind::Mod,
                    "fabric",
                    true,
                    Some("mc1.21.4-0.6.13-fabric"),
                    Some("https://cdn.modrinth.com/mock/sodium.png"),
                ),
                make_suggestion(
                    "lithium",
                    "Lithium",
                    ContentKind::Mod,
                    "fabric",
                    true,
                    Some("mc1.21.4-0.14.8-fabric"),
                    Some("https://cdn.modrinth.com/mock/lithium.png"),
                ),
                make_suggestion(
                    "ferrite-core",
                    "FerriteCore",
                    ContentKind::Mod,
                    "fabric",
                    true,
                    Some("7.1.0-fabric"),
                    None,
                ),
                make_suggestion(
                    "c2me-fabric",
                    "C2ME",
                    ContentKind::Mod,
                    "fabric",
                    false,
                    Some("0.3.0+1.21.4"),
                    None,
                ),
                make_suggestion(
                    "krypton",
                    "Krypton",
                    ContentKind::Mod,
                    "fabric",
                    false,
                    None,
                    None,
                ),
            ]),
        );
        app.show_new_profile_modal = true;

        let win_title = app
            .i18n
            .tr("Tạo Profile Minecraft Mới", "Create New Minecraft Profile")
            .to_string();
        let rec_lbl = app.i18n.tr("Mặc định", "Recommended").to_string();
        let all_lbl = app.i18n.tr("Chọn tất cả", "All").to_string();
        let none_lbl = app.i18n.tr("Bỏ chọn", "None").to_string();

        {
            let mut seeded = false;
            let mut h = harness_scaled(1280.0, 800.0, 1.0, ThemeMode::Dark, |ui| {
                if !seeded {
                    seeded = true;
                    seed_mock_textures(app, ui.ctx(), &prof_mock_icons);
                }
                crate::views::render_root_ui(app, ui, None);
            });
            h.input_mut().time = None;
            let modal_rect = h
                .get_by_role_and_label(egui::Role::Window, &win_title)
                .rect();
            assert!(modal_rect.width() >= 540.0 && modal_rect.height() >= 600.0);

            for expected_lbl in [
                "Đề xuất tối ưu (MC 1.21.4)",
                "Sodium",
                "mc1.21.4-0.6.13-fabric",
                "Lithium",
            ] {
                let r = h.get_by_label(expected_lbl).rect();
                assert!(
                    r.width() > 20.0 && r.height() > 10.0,
                    "label '{expected_lbl}' collapsed: {r:?}"
                );
                assert!(
                    modal_rect.contains_rect(r),
                    "label '{expected_lbl}' clipped outside initial modal viewport: modal={modal_rect:?}, item={r:?}"
                );
            }
            for btn_lbl in [&rec_lbl, &all_lbl, &none_lbl] {
                let r = h.get_by_role_and_label(egui::Role::Button, btn_lbl).rect();
                assert!(
                    modal_rect.contains_rect(r),
                    "button '{btn_lbl}' escaped modal bounds: modal={modal_rect:?}, btn={r:?}"
                );
            }

            h.get_by_role_and_label(egui::Role::Button, &all_lbl)
                .click();
            h.run_steps(2);
        }
        assert!(app
            .modpacks
            .textures
            .contains_key("64:https://cdn.modrinth.com/mock/sodium.png"));
        assert_eq!(
            app.home.new_draft.optimizations.selected_ids.len(),
            4,
            "Select All must select all 4 compatible mods and skip unavailable Krypton"
        );

        {
            let mut seeded = false;
            let mut h = harness_scaled(1280.0, 800.0, 1.0, ThemeMode::Dark, |ui| {
                if !seeded {
                    seeded = true;
                    seed_mock_textures(app, ui.ctx(), &prof_mock_icons);
                }
                crate::views::render_root_ui(app, ui, None);
            });
            h.get_by_role_and_label(egui::Role::Button, &none_lbl)
                .click();
            h.run_steps(2);
        }
        assert!(app.home.new_draft.optimizations.selected_ids.is_empty());

        {
            let mut seeded = false;
            let mut h = harness_scaled(1280.0, 800.0, 1.0, ThemeMode::Dark, |ui| {
                if !seeded {
                    seeded = true;
                    seed_mock_textures(app, ui.ctx(), &prof_mock_icons);
                }
                crate::views::render_root_ui(app, ui, None);
            });
            h.get_by_role_and_label(egui::Role::Button, &rec_lbl)
                .click();
            h.run_steps(2);
        }
        assert_eq!(app.home.new_draft.optimizations.selected_ids.len(), 3);
        assert!(!app
            .home
            .new_draft
            .optimizations
            .selected_ids
            .contains("c2me-fabric"));
    });

    let srv_mock_icons = [(
        "https://cdn.modrinth.com/mock/chunky.png",
        egui::Color32::from_rgb(52, 201, 132),
        egui::Color32::from_rgb(20, 128, 76),
    )];

    with_isolated_app(Language::En, |app| {
        app.settings.setup_completed = true;
        app.servers.new_draft.name = "Paper Opt 1.21.4".into();
        app.servers.new_draft.source_mode = NewServerSourceMode::StandardEngine;
        app.servers.new_draft.engine = ServerEngine::Paper;
        app.servers.new_draft.game_version = "1.21.4".into();
        let srv_key = OptimizationQueryKey {
            target: OptimizationTarget::Server {
                engine: ServerEngine::Paper,
                mod_loader: None,
            },
            game_version: "1.21.4".into(),
        };
        app.servers.new_draft.optimizations.apply_resolved(
            &srv_key,
            Ok(vec![
                make_suggestion(
                    "chunky",
                    "Chunky",
                    ContentKind::Plugin,
                    "paper",
                    true,
                    Some("1.4.27"),
                    Some("https://cdn.modrinth.com/mock/chunky.png"),
                ),
                make_suggestion(
                    "viewdistance",
                    "ViewDistanceTweaks",
                    ContentKind::Plugin,
                    "paper",
                    false,
                    Some("1.5.4"),
                    None,
                ),
                make_suggestion(
                    "villageropt",
                    "VillagerOptimizer",
                    ContentKind::Plugin,
                    "paper",
                    false,
                    None,
                    None,
                ),
            ]),
        );
        app.show_new_server_modal = true;

        let win_title = app
            .i18n
            .tr(
                "Tạo Máy Chủ Minecraft Cục Bộ",
                "Create Local Minecraft Server",
            )
            .to_string();
        let rec_lbl = app.i18n.tr("Mặc định", "Recommended").to_string();
        let all_lbl = app.i18n.tr("Chọn tất cả", "All").to_string();
        let none_lbl = app.i18n.tr("Bỏ chọn", "None").to_string();

        {
            let mut seeded = false;
            let mut h = harness_scaled(1280.0, 800.0, 1.0, ThemeMode::Light, |ui| {
                if !seeded {
                    seeded = true;
                    seed_mock_textures(app, ui.ctx(), &srv_mock_icons);
                }
                crate::views::render_root_ui(app, ui, None);
            });
            h.input_mut().time = None;
            let modal_rect = h
                .get_by_role_and_label(egui::Role::Window, &win_title)
                .rect();
            assert!(modal_rect.width() >= 580.0 && modal_rect.height() >= 600.0);

            for expected_lbl in [
                "Optimization Suggestions (MC 1.21.4)",
                "Chunky",
                "1.4.27",
                "No build for MC 1.21.4",
            ] {
                let r = h.get_by_label(expected_lbl).rect();
                assert!(
                    r.width() > 20.0 && r.height() > 10.0,
                    "label '{expected_lbl}' collapsed: {r:?}"
                );
                assert!(
                    modal_rect.contains_rect(r),
                    "label '{expected_lbl}' clipped outside server modal: modal={modal_rect:?}, item={r:?}"
                );
            }
            for btn_lbl in [&rec_lbl, &all_lbl, &none_lbl] {
                let r = h.get_by_role_and_label(egui::Role::Button, btn_lbl).rect();
                assert!(
                    modal_rect.contains_rect(r),
                    "button '{btn_lbl}' escaped server modal: modal={modal_rect:?}, btn={r:?}"
                );
            }

            h.get_by_role_and_label(egui::Role::Button, &all_lbl)
                .click();
            h.run_steps(2);
        }
        assert!(app
            .modpacks
            .textures
            .contains_key("64:https://cdn.modrinth.com/mock/chunky.png"));
        assert_eq!(app.servers.new_draft.optimizations.selected_ids.len(), 2);

        {
            let mut seeded = false;
            let mut h = harness_scaled(1280.0, 800.0, 1.0, ThemeMode::Light, |ui| {
                if !seeded {
                    seeded = true;
                    seed_mock_textures(app, ui.ctx(), &srv_mock_icons);
                }
                crate::views::render_root_ui(app, ui, None);
            });
            h.get_by_role_and_label(egui::Role::Button, &none_lbl)
                .click();
            h.run_steps(2);
        }
        assert!(app.servers.new_draft.optimizations.selected_ids.is_empty());

        {
            let mut seeded = false;
            let mut h = harness_scaled(1280.0, 800.0, 1.0, ThemeMode::Light, |ui| {
                if !seeded {
                    seeded = true;
                    seed_mock_textures(app, ui.ctx(), &srv_mock_icons);
                }
                crate::views::render_root_ui(app, ui, None);
            });
            h.get_by_role_and_label(egui::Role::Button, &rec_lbl)
                .click();
            h.run_steps(2);
        }
        assert_eq!(app.servers.new_draft.optimizations.selected_ids.len(), 1);
        assert!(app
            .servers
            .new_draft
            .optimizations
            .selected_ids
            .contains("chunky"));
    });
}

#[test]
fn modpacks_grid_and_gallery_rows_align_without_staircase() {
    use crate::state::{ActiveSection, ModpackDetailTab};
    use thk_core::models::{ContentKind, ProviderSource};
    use thk_mods::{GalleryImage, ProjectDetail, ProjectSummary};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.section = ActiveSection::Modpacks;
        app.modpacks.view_grid = true;
        app.modpacks.searching = false;
        app.modpacks.last_error = None;
        app.modpacks.show_filter_sidebar = true;

        let sample_cards = [
            (
                "grid-1",
                "Fabulously Optimized",
                "Beautiful graphics, speedy performance and familiar features in a simple package.",
                19_300_000,
                vec!["fabric".to_string(), "lightweight".to_string()],
                "https://cdn.modrinth.com/mock/fo.png",
            ),
            (
                "grid-2",
                "Zombie Invade 100 Days",
                "Survive 100 days of zombie apocalypse with custom waves and bosses.",
                15_300_000,
                vec!["challenging".to_string(), "combat".to_string()],
                "https://cdn.modrinth.com/mock/zi.png",
            ),
            (
                "grid-3",
                "Cobblemon Official Modpack",
                "The official modpack for Fabric!",
                11_400_000,
                vec!["adventure".to_string(), "fabric".to_string()],
                "https://cdn.modrinth.com/mock/cm.png",
            ),
            (
                "grid-4",
                "COBBLEVERSE Adventure [Fabric]",
                "Start a true creature adventure across multiple regions with progression.",
                7_200_000,
                vec!["adventure".to_string(), "challenging".to_string()],
                "https://cdn.modrinth.com/mock/cv.png",
            ),
            (
                "grid-5",
                "BattleArmory TACZ",
                "Fast-paced tactical combat modpack with upgraded weapons, armor, bosses and optimization.",
                3_800_000,
                vec!["combat".to_string(), "forge".to_string()],
                "https://cdn.modrinth.com/mock/ba.png",
            ),
            (
                "grid-6",
                "Better MC [FABRIC] - BMC2",
                "Version 1.20 proper Vanilla+ modpack.",
                3_700_000,
                vec!["adventure".to_string(), "combat".to_string()],
                "https://cdn.modrinth.com/mock/bm.png",
            ),
        ];

        app.modpacks.hits = sample_cards
            .iter()
            .map(|(id, title, summary, dl, cats, icon)| ProjectSummary {
                provider: ProviderSource::Modrinth,
                project_id: (*id).into(),
                slug: (*id).into(),
                title: (*title).into(),
                summary: (*summary).into(),
                author: "Creator".into(),
                downloads: *dl,
                icon_url: Some((*icon).into()),
                categories: cats.clone(),
                updated_at: Some("2026-11-10T00:00:00Z".into()),
                content_kind: ContentKind::Modpack,
            })
            .collect();
        app.modpacks.total_hits = 19_300;

        let mut grid_seeded = false;
        let mut h = harness_scaled(1500.0, 860.0, 1.0, ThemeMode::Light, |ui| {
            if !grid_seeded {
                grid_seeded = true;
                for (i, (_, _, _, _, _, url)) in sample_cards.iter().enumerate() {
                    let key = format!("128:{url}");
                    let primary = match i % 3 {
                        0 => crate::theme::ACCENT_EMERALD,
                        1 => crate::theme::ACCENT_RED,
                        _ => crate::theme::ACCENT_BLUE,
                    };
                    let tex = ui.ctx().load_texture(
                        key.clone(),
                        make_mock_icon_image(primary, crate::theme::ACCENT_AMBER),
                        egui::TextureOptions::LINEAR,
                    );
                    app.modpacks.textures.insert(key, tex);
                }
            }
            crate::views::render_root_ui(app, ui, None);
        });
        h.input_mut().time = None;
        h.run_steps(2);
        let _ = h.render().expect("render modpack grid visual test");

        let row1_rects: Vec<egui::Rect> = [
            "Fabulously Optimized",
            "Zombie Invade 100 Days",
            "Cobblemon Official Modpack",
        ]
        .iter()
        .map(|lbl| h.get_by_label(lbl).rect())
        .collect();
        for w in row1_rects.windows(2) {
            assert!(
                w[0].left() < w[1].left(),
                "row 1 cards should go left-to-right: {:?} vs {:?}",
                w[0],
                w[1]
            );
            assert!(
                (w[0].top() - w[1].top()).abs() <= 2.0,
                "row 1 staircase regression detected: {:?} vs {:?}",
                w[0],
                w[1]
            );
            assert!(!w[0].intersects(w[1]));
        }

        let row2_rects: Vec<egui::Rect> = [
            "COBBLEVERSE Adventure [Fabric]",
            "BattleArmory TACZ",
            "Better MC [FABRIC] - BMC2",
        ]
        .iter()
        .map(|lbl| h.get_by_label(lbl).rect())
        .collect();
        for w in row2_rects.windows(2) {
            assert!(
                w[0].left() < w[1].left(),
                "row 2 cards should go left-to-right: {:?} vs {:?}",
                w[0],
                w[1]
            );
            assert!(
                (w[0].top() - w[1].top()).abs() <= 2.0,
                "row 2 staircase regression detected: {:?} vs {:?}",
                w[0],
                w[1]
            );
            assert!(!w[0].intersects(w[1]));
        }
        assert!(
            row2_rects[0].top() > row1_rects[0].bottom() + 40.0,
            "row 2 must sit cleanly below row 1: row1={:?}, row2={:?}",
            row1_rects[0],
            row2_rects[0]
        );
        drop(h);

        app.modpacks.selected = Some((
            ProjectDetail {
                summary: app.modpacks.hits[0].clone(),
                body_markdown: "Overview body".into(),
                gallery: vec![
                    GalleryImage {
                        url: "https://cdn.modrinth.com/mock/gal-1.png".into(),
                        title: "Gallery Shot 1".into(),
                    },
                    GalleryImage {
                        url: "https://cdn.modrinth.com/mock/gal-2.png".into(),
                        title: "Gallery Shot 2".into(),
                    },
                    GalleryImage {
                        url: "https://cdn.modrinth.com/mock/gal-3.png".into(),
                        title: "Gallery Shot 3".into(),
                    },
                ],
                source_url: None,
                game_versions: vec!["1.21.4".into()],
                loaders: vec!["fabric".into()],
            },
            Vec::new(),
        ));
        app.modpacks.detail_tab = ModpackDetailTab::Gallery;

        let mut gal_seeded = false;
        let mut h_gal = harness_scaled(1280.0, 820.0, 1.0, ThemeMode::Light, |ui| {
            if !gal_seeded {
                gal_seeded = true;
                for (idx, url) in [
                    "https://cdn.modrinth.com/mock/gal-1.png",
                    "https://cdn.modrinth.com/mock/gal-2.png",
                    "https://cdn.modrinth.com/mock/gal-3.png",
                ]
                .iter()
                .enumerate()
                {
                    let key = format!("960:{url}");
                    let col = if idx == 0 {
                        crate::theme::ACCENT_CYAN
                    } else if idx == 1 {
                        crate::theme::ACCENT_EMERALD
                    } else {
                        crate::theme::ACCENT_VIOLET
                    };
                    let tex = ui.ctx().load_texture(
                        key.clone(),
                        make_mock_icon_image(col, crate::theme::ACCENT_BLUE),
                        egui::TextureOptions::LINEAR,
                    );
                    app.modpacks.textures.insert(key, tex);
                }
            }
            crate::views::render_root_ui(app, ui, None);
        });
        h_gal.input_mut().time = None;
        h_gal.run_steps(2);
        let _ = h_gal.render().expect("render modpack gallery visual test");

        let g1 = h_gal.get_by_label("Gallery Shot 1").rect();
        let g2 = h_gal.get_by_label("Gallery Shot 2").rect();
        let g3 = h_gal.get_by_label("Gallery Shot 3").rect();
        assert!(g1.left() < g2.left());
        assert!(
            (g1.top() - g2.top()).abs() <= 2.0,
            "gallery row 1 staircase regression detected: {g1:?} vs {g2:?}"
        );
        assert!(g3.top() > g1.bottom() + 40.0);
    });
}

#[test]
fn virtual_port_host_and_join_ui_and_copy_regression() {
    use crate::state::VirtualPortUiMode;
    use thk_network::{
        VirtualPortClientInfo, VirtualPortClientStatus, VirtualPortHostInfo, VirtualPortHostStatus,
    };

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    let full_room_code = format!("thk1_{}", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789".repeat(5));

    let vhost_info = VirtualPortHostInfo {
        local_port: 25565,
        room_code: full_room_code.clone(),
        node_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
        relay_connected: true,
        active_streams: 3,
    };
    let vclient_info = VirtualPortClientInfo {
        bound_port: 25599,
        local_endpoint: "127.0.0.1:25599".into(),
        motd: "Virtual Friend World".into(),
        remote_node_id: vhost_info.node_id.clone(),
        announcing_lan: true,
        active_streams: 1,
    };

    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            let srv = server_fixture();
            let srv_id = srv.id.clone();
            app.servers.selected_server_id = Some(srv_id.clone());
            app.servers.servers = vec![srv];
            app.servers.active_tab = ServerTab::Network;
            app.servers
                .server_virtual_hosts
                .insert(srv_id, VirtualPortHostStatus::Running(vhost_info.clone()));

            let copy_code_lbl = app
                .i18n
                .tr("Sao chép Mã Phòng", "Copy Room Code")
                .to_owned();
            let close_vport_lbl = app.i18n.tr("Đóng Phòng", "Close Room").to_owned();
            let join_tab_lbl = app.i18n.tr("Vào Phòng", "Join Room").to_owned();
            let copy_join_ep_lbl = app.i18n.tr("Sao chép địa chỉ", "Copy Address").to_owned();

            let mut srv_harness = harness(1240.0, 920.0, |ui| {
                crate::views::servers::render_servers_view(app, ui);
                assert!(ui.min_rect().right() <= 1240.5);
            });
            srv_harness.input_mut().time = None;
            assert!(
                srv_harness
                    .get_by_role_and_label(egui::Role::Button, &close_vport_lbl)
                    .rect()
                    .width()
                    > 20.0
            );

            let copy_btn_pos = srv_harness
                .get_by_role_and_label(egui::Role::Button, &copy_code_lbl)
                .rect()
                .center();
            srv_harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(copy_btn_pos));
            srv_harness.run_steps(1);
            srv_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: copy_btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            srv_harness.step();
            srv_harness
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: copy_btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            srv_harness.step();
            let copied_full_code =
                srv_harness.output().platform_output.commands.iter().any(
                    |cmd| matches!(cmd, egui::OutputCommand::CopyText(t) if t == &full_room_code),
                );
            drop(srv_harness);
            assert!(
                copied_full_code,
                "Copy Room Code must copy full ticket even when badge is truncated"
            );

            app.show_lan_modal = true;
            app.lan_modal.virtual_mode = VirtualPortUiMode::Host;
            app.lan_modal.virtual_host_status = VirtualPortHostStatus::Running(vhost_info.clone());
            app.lan_modal.virtual_client_status =
                VirtualPortClientStatus::Running(vclient_info.clone());

            let mut lan_narrow = harness(390.0, 820.0, |ui| {
                crate::views::modals::render_all_modals(app, ui.ctx());
            });
            lan_narrow.input_mut().time = None;
            let host_copy_rect = lan_narrow
                .get_by_role_and_label(egui::Role::Button, &copy_code_lbl)
                .rect();
            assert!(
                host_copy_rect.right() <= 390.5,
                "narrow virtual host UI overflows 390pt: {host_copy_rect:?}"
            );
            let join_tab_pos = lan_narrow.get_by_label(&join_tab_lbl).rect().center();
            lan_narrow
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(join_tab_pos));
            lan_narrow.run_steps(1);
            lan_narrow
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: join_tab_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            lan_narrow.step();
            lan_narrow
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: join_tab_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            lan_narrow.step();
            let ep_badge = lan_narrow.get_by_label("127.0.0.1:25599").rect();
            assert!(
                ep_badge.right() <= 390.5,
                "narrow virtual client endpoint overflows 390pt: {ep_badge:?}"
            );
            ensure_button_scrolled_into_view(
                &mut lan_narrow,
                &copy_join_ep_lbl,
                Rect::from_min_size(pos2(20.0, 150.0), vec2(350.0, 520.0)),
            );
            let join_copy_pos = lan_narrow
                .get_by_role_and_label(egui::Role::Button, &copy_join_ep_lbl)
                .rect()
                .center();
            lan_narrow
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(join_copy_pos));
            lan_narrow.run_steps(1);
            lan_narrow
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: join_copy_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            lan_narrow.step();
            lan_narrow
                .input_mut()
                .events
                .push(egui::Event::PointerButton {
                    pos: join_copy_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            lan_narrow.step();
            let copied_join_ep = lan_narrow.output().platform_output.commands.iter().any(
                |cmd| matches!(cmd, egui::OutputCommand::CopyText(t) if t == "127.0.0.1:25599"),
            );
            drop(lan_narrow);
            assert_eq!(app.lan_modal.virtual_mode, VirtualPortUiMode::Join);
            assert!(
                copied_join_ep,
                "Copy Address must emit CopyText(127.0.0.1:25599)"
            );
        });
    }
}

#[test]
fn mandatory_update_panel_renders_launcher_and_modpack_states_without_dismiss() {
    use crate::updater::{UpdateReleaseInfo, VerifiedUpdate};
    use std::collections::BTreeMap;
    use thk_core::models::{GameProfile, LoaderType};
    use thk_mods::{GitModpackBinding, GitModpackTargetSide, GitModpackUpdateCheck};

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.updater.available = Some(UpdateReleaseInfo {
            version: "1.9.9".into(),
            tag_name: "v1.9.9".into(),
            html_url: "https://github.com/PhamTriHien/TriHienKun_Laucher".into(),
            release_notes: "## What's Changed\n- Mandatory update panel".into(),
            asset_name: "trihienkun-laucher-windows-x64.exe".into(),
            asset_url: "https://example.invalid/app.exe".into(),
            asset_size: 12_500_000,
            sha256: Some("a".repeat(64)),
            sha256sums_url: None,
        });

        // 1. Available state — mandatory modal shown with zero Later/dismiss button
        assert!(app.has_mandatory_update_panel());
        assert!(app.is_idle_for_auto_update());
        let h_avail = harness(1080.0, 720.0, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        assert!(h_avail
            .query_by_label("Bắt buộc cập nhật TriHienKun Laucher")
            .is_some());
        assert!(
            h_avail
                .query_by_role_and_label(egui::Role::Button, "Để sau")
                .is_none(),
            "mandatory update panel must not expose a dismiss/Later button"
        );
        let dl_btn_rect = h_avail
            .get_by_role_and_label(egui::Role::Button, "Tải & Cập nhật ngay")
            .rect();
        assert!(
            dl_btn_rect.right() <= 1080.5 && dl_btn_rect.left() >= 0.0,
            "mandatory update button overflows desktop: {dl_btn_rect:?}"
        );
        drop(h_avail);

        // 2. Downloading state at narrow portrait 393pt
        app.updater.downloading = true;
        let h_dl = harness(393.0, 852.0, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        assert!(h_dl
            .query_by_label("Đang tải bản cập nhật v1.9.9... (0%)")
            .is_some());
        assert!(
            h_dl.query_by_role_and_label(egui::Role::Button, "Để sau")
                .is_none(),
            "downloading state must not expose a dismiss/Later button"
        );
        drop(h_dl);

        // 3. Ready countdown state — Update Now button present, zero Later button
        app.updater.downloading = false;
        app.updater.downloaded_file = Some(VerifiedUpdate::for_test(
            app.paths.cache_dir.join("updates/test.exe"),
            "a".repeat(64),
        ));
        app.updater.auto_apply_deadline =
            Some(std::time::Instant::now() + std::time::Duration::from_secs(8));

        let h_ready = harness(1080.0, 720.0, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        let now_btn = h_ready
            .get_by_role_and_label(egui::Role::Button, "Cập nhật ngay")
            .rect();
        assert!(now_btn.right() <= 1080.5 && now_btn.left() >= 0.0);
        assert!(
            h_ready
                .query_by_role_and_label(egui::Role::Button, "Để sau")
                .is_none(),
            "ready state must not expose a dismiss/Later button"
        );
        drop(h_ready);

        // 4. Modpack mandatory update state (both desktop & portrait 393pt)
        app.updater.available = None;
        app.updater.downloaded_file = None;
        app.updater.auto_apply_deadline = None;
        let prof = GameProfile {
            id: "mp-prof-1".into(),
            name: "Prominence II: RPG".into(),
            game_version: "26.4.1".into(),
            loader: LoaderType::Fabric,
            loader_version: Some("0.20.1".into()),
            instance_path: app.paths.instances_dir.join("mp-prof-1"),
            is_custom_path: false,
            ram_mb: 6144,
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
        let binding = GitModpackBinding {
            repo: "PhamTriHien/TriHienKun_Modpack".into(),
            branch: "trihienkun-modpack".into(),
            manifest_url: "https://example.invalid/modpack-manifest.json".into(),
            side: GitModpackTargetSide::Client,
            pack_id: "prominence-ii".into(),
            pack_name: "Prominence II: RPG".into(),
            installed_wave: "26.4.1-v66".into(),
            installed_version: "26.4.1-v66".into(),
            installed_mc_version: Some("26.4.1".into()),
            installed_loader: Some("fabric".into()),
            installed_loader_version: Some("0.20.1".into()),
            installed_archives: BTreeMap::new(),
            installed_archive_files: BTreeMap::new(),
            managed_files: BTreeMap::new(),
            last_synced_at: 100,
            auto_sync_before_launch: true,
        };
        app.git_pack_bindings
            .insert("profile:mp-prof-1".into(), binding);
        app.git_pack_updates.insert(
            "profile:mp-prof-1".into(),
            GitModpackUpdateCheck {
                current_wave: "26.4.1-v66".into(),
                remote_wave: "26.4.1-v67".into(),
                current_version: "26.4.1-v66".into(),
                remote_version: "26.4.1-v67".into(),
                added_files: 1,
                updated_files: 11,
                removed_files: 0,
                updated_archives: 2,
                has_updates: true,
                checked_at: 200,
            },
        );
        assert!(app.has_mandatory_update_panel());

        let h_mp = harness(393.0, 852.0, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        assert!(h_mp.query_by_label("Bắt buộc cập nhật Modpack").is_some());
        let mp_btn = h_mp
            .get_by_role_and_label(egui::Role::Button, "Cập nhật Modpack ngay")
            .rect();
        assert!(
            mp_btn.right() <= 393.5 && mp_btn.left() >= 0.0,
            "modpack update button overflows portrait 393pt: {mp_btn:?}"
        );
        assert!(
            h_mp.query_by_role_and_label(egui::Role::Button, "Để sau")
                .is_none(),
            "modpack mandatory update panel must not expose a dismiss/Later button"
        );
        drop(h_mp);
    });
}

#[test]
fn settings_modal_toggles_auto_download_and_auto_apply_and_persists() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.show_settings_modal = true;
        assert!(app.settings.auto_download_updates);
        assert!(app.settings.auto_apply_updates);

        let mut h = Harness::builder()
            .with_size(vec2(980.0, 760.0))
            .with_pixels_per_point(1.0)
            .with_theme(egui::Theme::Light)
            .with_os(egui::os::OperatingSystem::Windows)
            .with_accessibility_check(false)
            .with_context_setup(|ctx| {
                crate::theme::install_unicode_fonts(ctx);
                crate::theme::apply_theme(ctx, ThemeMode::Light, AccentPreset::Emerald);
            })
            .build_ui(|ui| {
                crate::views::render_root_ui(app, ui, None);
            });
        h.input_mut().time = Some(1.0);
        h.run_steps(3);

        let scroll_rect = Rect::from_min_size(pos2(160.0, 120.0), vec2(620.0, 520.0));
        ensure_button_scrolled_into_view(&mut h, "Kiểm tra bản cập nhật mới", scroll_rect);

        assert!(
            h.query_by_label("Tự động cài & khởi động lại khi rảnh")
                .is_some(),
            "auto-apply checkbox must render"
        );
        let auto_dl_node = h
            .query_by_label("Tự động tải khi có bản mới")
            .expect("auto-download checkbox must render");
        assert!(auto_dl_node.rect().right() <= 980.5);
        let dl_center = auto_dl_node.rect().center();
        h.input_mut()
            .events
            .push(egui::Event::PointerMoved(dl_center));
        h.run_steps(2);
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: dl_center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: dl_center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
        drop(h);

        assert!(!app.settings.auto_download_updates);
        let reloaded = app.db.load_settings().unwrap();
        assert!(!reloaded.auto_download_updates);
        assert!(reloaded.auto_apply_updates);
    });
}

#[test]
fn mod_sync_modal_renders_host_and_client_tabs_without_overflow_across_locales_and_widths() {
    use crate::state::ModSyncUiTab;
    use thk_core::models::{GameProfile, LoaderType};
    use thk_network::{
        encode_mod_sync_key, generate_auth_token, ModSyncClientProgress, ModSyncHostInfo,
        ModSyncHostStatus, ModSyncKeyPayload, ModSyncTransportKind, MOD_SYNC_KEY_VERSION,
    };

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for locale in [Language::Vi, Language::En] {
        with_isolated_app(locale, |app| {
            app.settings.setup_completed = true;
            let pid = "prof-sync-ui".to_string();
            let inst_dir = app.paths.instances_dir.join("sync-ui-prof");
            std::fs::create_dir_all(inst_dir.join("mods")).unwrap();
            let prof = GameProfile {
                id: pid.clone(),
                name: "Sync Pack".into(),
                game_version: "1.21.1".into(),
                loader: LoaderType::Fabric,
                loader_version: Some("0.16.5".into()),
                instance_path: inst_dir,
                is_custom_path: false,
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
            app.db.upsert_profile(&prof).unwrap();
            app.home.profiles = vec![prof];
            app.home.selected_profile_id = Some(pid.clone());

            let sync_key = encode_mod_sync_key(&ModSyncKeyPayload {
                v: MOD_SYNC_KEY_VERSION,
                sync_id: "sync-ui-1".into(),
                label: "Sync Pack".into(),
                game_version: "1.21.1".into(),
                loader: "fabric".into(),
                loader_version: Some("0.16.5".into()),
                p2p_addr: None,
                lan_addrs: vec!["192.168.1.50:25999".into()],
                username: "thk_sync".into(),
                token: generate_auth_token(),
            })
            .unwrap();

            let host_key = format!("profile:{pid}");
            app.mod_sync.host_statuses.insert(
                host_key.clone(),
                ModSyncHostStatus::Running(Box::new(ModSyncHostInfo {
                    sync_id: "sync-ui-1".into(),
                    source_name: "Sync Pack".into(),
                    game_version: "1.21.1".into(),
                    loader: "fabric".into(),
                    loader_version: Some("0.16.5".into()),
                    sync_key: sync_key.clone(),
                    ftp_port: 25999,
                    lan_addrs: vec!["192.168.1.50:25999".into()],
                    node_id: "node-abc".into(),
                    relay_connected: true,
                    mod_count: 42,
                    total_bytes: 98_500_000,
                    active_transfers: 2,
                    send_bytes_per_sec: 4_200_000,
                    total_bytes_sent: 12_000_000,
                })),
            );
            app.mod_sync.client_key_inputs.insert(pid.clone(), sync_key);
            app.mod_sync.client_syncing_profile_id = Some(pid.clone());
            app.mod_sync.client_progress = Some(ModSyncClientProgress {
                phase: "downloading".into(),
                message: "Syncing sodium-0.6.5.jar".into(),
                transport: ModSyncTransportKind::DirectLan,
                completed_files: 12,
                total_files: 42,
                downloaded_bytes: 32_000_000,
                total_bytes: 98_500_000,
                bytes_per_sec: 8_400_000,
                active_connections: 4,
                target_connections: 6,
                chunk_size_bytes: 128 * 1024,
                rtt_ms: 4,
                percent: 32.5,
            });

            for (w, h) in [(1080.0, 720.0), (393.0, 852.0)] {
                app.open_mod_sync_modal_for_profile(pid.clone(), ModSyncUiTab::Host);
                let h_host = harness(w, h, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });
                let copy_lbl = if locale == Language::Vi {
                    "Sao chép Key"
                } else {
                    "Copy Key"
                };
                let copy_rect = h_host
                    .get_by_role_and_label(egui::Role::Button, copy_lbl)
                    .rect();
                assert!(
                    copy_rect.right() <= w + 0.5 && copy_rect.left() >= 0.0,
                    "host modal button overflows {w}x{h}: {copy_rect:?}"
                );
                drop(h_host);

                app.mod_sync.active_tab = ModSyncUiTab::Client;
                let h_client = harness(w, h, |ui| {
                    crate::views::render_root_ui(app, ui, None);
                });
                let cancel_lbl = if locale == Language::Vi {
                    "Hủy đồng bộ"
                } else {
                    "Cancel Sync"
                };
                let cancel_rect = h_client
                    .get_by_role_and_label(egui::Role::Button, cancel_lbl)
                    .rect();
                assert!(
                    cancel_rect.right() <= w + 0.5 && cancel_rect.left() >= 0.0,
                    "client modal button overflows {w}x{h}: {cancel_rect:?}"
                );
                drop(h_client);
            }
        });
    }
}

#[test]
fn lan_modal_error_states_keep_inputs_editable_and_running_client_exposes_quick_play() {
    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    for language in [Language::Vi, Language::En] {
        with_isolated_app(language, |app| {
            app.settings.setup_completed = true;
            app.show_lan_modal = true;
            app.lan_modal.primary_lan_ip = Some("192.168.1.5".into());

            // Join Error state must keep room-code input, Clear, and Reconnect buttons accessible.
            app.lan_modal.virtual_mode = VirtualPortUiMode::Join;
            app.lan_modal.virtual_join_code_input = "bad_code".into();
            app.lan_modal.virtual_client_status =
                thk_network::VirtualPortClientStatus::Error("Invalid code".into());

            let code_lbl = app.i18n.tr("Mã Phòng:", "Room Code:").to_owned();
            let clear_lbl = app.i18n.tr("Xóa", "Clear").to_owned();
            let reconnect_lbl = app.i18n.tr("Kết nối lại", "Reconnect").to_owned();
            let join_err_harness = harness(960.0, 760.0, |ui| {
                crate::views::modals::render_all_modals(app, ui.ctx());
            });
            assert!(
                join_err_harness
                    .get_by_role_and_label(egui::Role::TextInput, &code_lbl)
                    .rect()
                    .width()
                    > 60.0
            );
            assert!(join_err_harness.get_by_label("Invalid code").rect().width() > 20.0);
            assert!(
                join_err_harness
                    .get_by_role_and_label(egui::Role::Button, &clear_lbl)
                    .rect()
                    .width()
                    > 20.0
            );
            assert!(
                join_err_harness
                    .get_by_role_and_label(egui::Role::Button, &reconnect_lbl)
                    .rect()
                    .width()
                    > 20.0
            );
            drop(join_err_harness);

            // Host Error state must keep local-port input and Retry button accessible.
            app.lan_modal.virtual_mode = VirtualPortUiMode::Host;
            app.lan_modal.virtual_host_status =
                thk_network::VirtualPortHostStatus::Error("Port closed".into());

            let port_lbl = app.i18n.tr("Cổng nội bộ:", "Local Port:").to_owned();
            let retry_lbl = app
                .i18n
                .tr("Tạo lại Mã Phòng", "Retry Room Code")
                .to_owned();
            let host_err_harness = harness(960.0, 760.0, |ui| {
                crate::views::modals::render_all_modals(app, ui.ctx());
            });
            assert!(
                host_err_harness
                    .get_by_role_and_label(egui::Role::TextInput, &port_lbl)
                    .rect()
                    .width()
                    > 40.0
            );
            assert!(host_err_harness.get_by_label("Port closed").rect().width() > 20.0);
            assert!(
                host_err_harness
                    .get_by_role_and_label(egui::Role::Button, &retry_lbl)
                    .rect()
                    .width()
                    > 20.0
            );
            drop(host_err_harness);

            // Running Guest UI must expose both Copy Address and Play Now without horizontal overflow.
            app.lan_modal.virtual_mode = VirtualPortUiMode::Join;
            app.lan_modal.virtual_client_status =
                thk_network::VirtualPortClientStatus::Running(thk_network::VirtualPortClientInfo {
                    bound_port: 41234,
                    local_endpoint: "127.0.0.1:41234".into(),
                    motd: "Friend World".into(),
                    remote_node_id: "0".repeat(64),
                    announcing_lan: true,
                    active_streams: 0,
                });
            let copy_lbl = app.i18n.tr("Sao chép địa chỉ", "Copy Address").to_owned();
            let play_lbl = app.i18n.tr("Vào Game Ngay", "Play Now").to_owned();
            let run_harness = harness(960.0, 760.0, |ui| {
                crate::views::modals::render_all_modals(app, ui.ctx());
            });
            let copy_rect = run_harness
                .get_by_role_and_label(egui::Role::Button, &copy_lbl)
                .rect();
            let play_rect = run_harness
                .get_by_role_and_label(egui::Role::Button, &play_lbl)
                .rect();
            assert!(copy_rect.right() <= 960.5 && play_rect.right() <= 960.5);
            assert!(copy_rect.width() > 20.0 && play_rect.width() > 20.0);
            drop(run_harness);
        });
    }
}

#[test]
fn settings_modal_hides_floating_orb_and_update_banner_and_fits_portrait_393() {
    use crate::state::ToastKind;
    use crate::updater::{UpdateReleaseInfo, VerifiedUpdate};
    use egui_kittest::kittest::Queryable;

    fn assert_nodes_within_x(node: egui_kittest::Node<'_>, max_x: f32) {
        if let Some(bb) = node.accesskit_node().bounding_box() {
            let x0 = bb.x0 as f32;
            let x1 = bb.x1 as f32;
            if x0.is_finite() && x1.is_finite() && (x1 - x0) > 0.5 && (bb.y1 - bb.y0) > 0.5 {
                let label = node.accesskit_node().label().unwrap_or_default();
                assert!(
                    x0 >= -3.0 && x1 <= max_x + 3.0,
                    "horizontal overflow in portrait_393 settings_updater_and_toast: label={label:?} x=[{x0:.1}, {x1:.1}]"
                );
            }
        }
        for child in node.children() {
            assert_nodes_within_x(child, max_x);
        }
    }

    let _render_guard = VISUAL_RENDER_LOCK.lock().expect("visual renderer lock");
    with_isolated_app(Language::Vi, |app| {
        app.settings.setup_completed = true;
        app.settings.theme = ThemeMode::Light;
        app.mobile_game.screen_open = true;
        app.mobile_game.hub_visible_over_game = true;
        app.mobile_game.floating_menu_expanded = true;
        app.show_settings_modal = true;
        app.updater.available = Some(UpdateReleaseInfo {
            version: "1.9.9".into(),
            tag_name: "v1.9.9".into(),
            html_url: "https://github.com/PhamTriHien/TriHienKun_Laucher/releases/tag/v1.9.9"
                .into(),
            release_notes: "## What's Changed\n- Fix Android PackageInstaller\n**Full Changelog**: https://github.com/PhamTriHien/TriHienKun_Laucher/compare/v1.0.17...v1.9.9"
                .into(),
            asset_name: "trihienkun-laucher-android-arm64.apk".into(),
            asset_url: "https://example.invalid/app.apk".into(),
            asset_size: 64_100_000,
            sha256: Some("a".repeat(64)),
            sha256sums_url: None,
        });
        app.updater.downloaded_file = Some(VerifiedUpdate::for_test(
            app.paths
                .cache_dir
                .join("updates/trihienkun-laucher-android-arm64.apk"),
            "a".repeat(64),
        ));
        app.updater.status_line = Some("Đã sẵn sàng cài đặt bản v1.9.9.".into());
        app.push_toast(
            ToastKind::Error,
            "Process execution error: /data/user/0/com.trihienkun.laucher/files/.TriHienKunLaucher/cache/updates/trihienkun-laucher-android-arm64.apk",
        );

        assert!(app.has_open_modal());
        assert!(!app.is_idle_for_auto_update());

        let h = harness_scaled(393.0, 852.0, 1.0, ThemeMode::Light, |ui| {
            crate::views::render_root_ui(app, ui, None);
        });
        assert!(
            h.query_by_role_and_label(egui::Role::Button, "Menu nhanh")
                .is_none(),
            "floating grass-block orb must not render over open Settings modal"
        );
        assert!(
            h.query_by_label("Bản cập nhật v1.9.9 đã sẵn sàng cài đặt")
                .is_none(),
            "floating auto-update banner must not overlap open Settings modal"
        );
        assert!(
            h.query_by_role_and_label(egui::Role::Button, "Tải bản cập nhật")
                .is_none(),
            "Download button must not duplicate Install button once update is downloaded"
        );
        assert_nodes_within_x(h.root(), 393.0);
        drop(h);
        assert!(!app.mobile_game.floating_menu_expanded);

        app.updater.applying = true;
        app.apply_android_apk_install_event(&thk_core::AndroidApkInstallEvent {
            status: "conflict".into(),
            detail: String::new(),
        });
        assert!(!app.updater.applying);
        assert!(app.updater.last_error);
        assert!(app
            .updater
            .status_line
            .as_deref()
            .unwrap_or("")
            .contains("Chữ ký"));
    });
}

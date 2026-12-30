use egui::{
    epaint::{Mesh, Vertex},
    pos2, vec2, Color32, ColorImage, Context, Id, Pos2, Rect, Shape, TextureHandle, TextureOptions,
    TextureWrapMode,
};
use glam::{Mat3, Vec3};
use std::sync::{Arc, OnceLock};
use thk_core::models::AccentPreset;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiButtonPlate {
    Emerald,
    Sky,
    Amber,
    Ruby,
    Cerulean,
    Violet,
}

impl UiButtonPlate {
    pub fn for_accent(preset: AccentPreset) -> Self {
        match preset {
            AccentPreset::Emerald => Self::Emerald,
            AccentPreset::Cyan | AccentPreset::Blue => Self::Cerulean,
            AccentPreset::Violet => Self::Violet,
            AccentPreset::Amber => Self::Amber,
            AccentPreset::Crimson => Self::Ruby,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RpgPanelPlate {
    CardLight,
    CardDark,
    CardActiveLight,
    CardActiveDark,
    RailLight,
    RailDark,
    ModalLight,
    ModalDark,
    SlotLight,
    SlotDark,
    BadgePlate,
    ProgressTrack,
    ProgressFill,
}

impl RpgPanelPlate {
    pub fn card(dark_mode: bool, selected: bool) -> Self {
        match (dark_mode, selected) {
            (false, false) => Self::CardLight,
            (true, false) => Self::CardDark,
            (false, true) => Self::CardActiveLight,
            (true, true) => Self::CardActiveDark,
        }
    }

    pub fn rail(dark_mode: bool) -> Self {
        if dark_mode {
            Self::RailDark
        } else {
            Self::RailLight
        }
    }

    pub fn modal(dark_mode: bool) -> Self {
        if dark_mode {
            Self::ModalDark
        } else {
            Self::ModalLight
        }
    }

    pub fn slot(dark_mode: bool) -> Self {
        if dark_mode {
            Self::SlotDark
        } else {
            Self::SlotLight
        }
    }

    /// Source dimensions `(w, h)` and 9-slice border cuts `[left, top, right, bottom]` in source pixels,
    /// plus default rendered corner caps `[left, top, right, bottom]` in logical points.
    fn slice_spec(self) -> ([f32; 2], [f32; 4], [f32; 4]) {
        match self {
            Self::CardLight | Self::CardDark => (
                [192.0, 192.0],
                [36.0, 36.0, 36.0, 36.0],
                [16.0, 16.0, 16.0, 16.0],
            ),
            Self::CardActiveLight | Self::CardActiveDark => (
                [192.0, 192.0],
                [40.0, 40.0, 40.0, 40.0],
                [18.0, 18.0, 18.0, 18.0],
            ),
            Self::RailLight | Self::RailDark => (
                [192.0, 192.0],
                [34.0, 34.0, 34.0, 34.0],
                [15.0, 15.0, 15.0, 15.0],
            ),
            Self::ModalLight | Self::ModalDark => (
                [224.0, 224.0],
                [42.0, 42.0, 42.0, 42.0],
                [18.0, 18.0, 18.0, 18.0],
            ),
            Self::SlotLight | Self::SlotDark => (
                [128.0, 128.0],
                [24.0, 24.0, 24.0, 24.0],
                [10.0, 10.0, 10.0, 10.0],
            ),
            Self::BadgePlate => (
                [128.0, 40.0],
                [20.0, 10.0, 20.0, 10.0],
                [9.0, 5.0, 9.0, 5.0],
            ),
            Self::ProgressTrack => (
                [240.0, 40.0],
                [24.0, 10.0, 24.0, 10.0],
                [12.0, 5.0, 12.0, 5.0],
            ),
            Self::ProgressFill => ([240.0, 28.0], [12.0, 6.0, 12.0, 6.0], [6.0, 3.0, 6.0, 3.0]),
        }
    }
}

macro_rules! define_ui_asset_icons {
    ($($variant:ident => $file:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(usize)]
        pub enum UiAssetIcon {
            $($variant,)+
        }

        impl UiAssetIcon {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            fn png_bytes(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!("../../../assets/ui/", $file)),)+
                }
            }

            fn texture_name(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("thk_ui_", $file),)+
                }
            }
        }
    };
}

define_ui_asset_icons! {
    Brand => "icon_brand.png",
    Home => "icon_home.png",
    Modpacks => "icon_modpacks.png",
    Servers => "icon_servers.png",
    Accounts => "icon_accounts.png",
    Java => "icon_java.png",
    Lan => "icon_lan.png",
    Settings => "icon_settings.png",
    Play => "icon_play.png",
    MultiWindow => "icon_multiwindow.png",
    Gamepad => "icon_gamepad.png",
    Rotate => "icon_rotate.png",
    Folder => "icon_folder.png",
    Download => "icon_download.png",
    Refresh => "icon_refresh.png",
    Trash => "icon_trash.png",
    Profile => "icon_profile.png",
    World => "icon_world.png",
    Git => "icon_git.png",
    ArchiveImport => "icon_archive_import.png",
    FtpSync => "icon_ftp_sync.png",
    Eula => "icon_eula.png",
    Mod => "icon_mod.png",
    Plugin => "icon_plugin.png",
    Shader => "icon_shader.png",
    ResourcePack => "icon_resource_pack.png",
    ProviderModrinth => "icon_provider_modrinth.png",
    ProviderCurseForge => "icon_provider_curseforge.png",
    ProviderFtb => "icon_provider_ftb.png",
    ProviderTechnic => "icon_provider_technic.png",
    Document => "icon_document.png",
    Versions => "icon_versions.png",
    Bookmark => "icon_bookmark.png",
    RoomSignal => "icon_room_signal.png",
    Copy => "icon_copy.png",
    Paste => "icon_paste.png",
    Duplicate => "icon_duplicate.png",
    Edit => "icon_edit.png",
    ZipCompress => "icon_zip_compress.png",
    ZipExtract => "icon_zip_extract.png",
    RootDir => "icon_root_dir.png",
    ArrowUp => "icon_arrow_up.png",
    ExternalLink => "icon_external_link.png",
    Upload => "icon_upload.png",
    Stop => "icon_stop.png",
    Plus => "icon_plus.png",
    Save => "icon_save.png",
    Search => "icon_search.png",
    Key => "icon_key.png",
    RotateKey => "icon_rotate_key.png",
    Reset => "icon_reset.png",
    Minimize => "icon_minimize.png",
    Close => "icon_close.png",
    PowerExit => "icon_power_exit.png",
    Send => "icon_send.png",
    Ping => "icon_ping.png",
    Skin => "icon_skin.png",
    Cape => "icon_cape.png",
    Elytra => "icon_elytra.png",
    Users => "icon_users.png",
    Ban => "icon_ban.png",
    Kick => "icon_kick.png",
    Pardon => "icon_pardon.png",
    CheckCircle => "icon_check_circle.png",
    ErrorCircle => "icon_error_circle.png",
    InfoCircle => "icon_info_circle.png",
    Terminal => "icon_terminal.png",
    Sliders => "icon_sliders.png",
    Wrench => "icon_wrench.png",
    Chart => "icon_chart.png",
    Image => "icon_image.png",
    Sparkles => "icon_sparkles.png",
    Globe => "icon_globe.png",
    ArrowLeft => "icon_arrow_left.png",
    ArrowRight => "icon_arrow_right.png",
    Grid => "icon_grid.png",
    List => "icon_list.png",
    Shield => "icon_shield.png",
    Cube => "icon_cube.png",
}

pub struct LoadedUiTextures {
    btn_emerald: OnceLock<TextureHandle>,
    btn_sky: OnceLock<TextureHandle>,
    btn_amber: OnceLock<TextureHandle>,
    btn_ruby: OnceLock<TextureHandle>,
    btn_cerulean: OnceLock<TextureHandle>,
    btn_violet: OnceLock<TextureHandle>,
    panel_card_light: OnceLock<TextureHandle>,
    panel_card_dark: OnceLock<TextureHandle>,
    panel_card_active_light: OnceLock<TextureHandle>,
    panel_card_active_dark: OnceLock<TextureHandle>,
    panel_rail_light: OnceLock<TextureHandle>,
    panel_rail_dark: OnceLock<TextureHandle>,
    panel_modal_light: OnceLock<TextureHandle>,
    panel_modal_dark: OnceLock<TextureHandle>,
    panel_slot_light: OnceLock<TextureHandle>,
    panel_slot_dark: OnceLock<TextureHandle>,
    badge_plate: OnceLock<TextureHandle>,
    bar_progress_track: OnceLock<TextureHandle>,
    bar_progress_fill: OnceLock<TextureHandle>,
    divider_rpg: OnceLock<TextureHandle>,
    bg_rpg_light: OnceLock<TextureHandle>,
    bg_rpg_dark: OnceLock<TextureHandle>,
    icons: Vec<OnceLock<TextureHandle>>,
}

impl LoadedUiTextures {
    fn get_or_upload<'a>(
        &'a self,
        ctx: &Context,
        slot: &'a OnceLock<TextureHandle>,
        name: &str,
        bytes: &[u8],
    ) -> &'a TextureHandle {
        slot.get_or_init(|| ctx.load_texture(name, decode_png_rgba(bytes), TextureOptions::LINEAR))
    }

    pub fn button(&self, ctx: &Context, plate: UiButtonPlate) -> &TextureHandle {
        match plate {
            UiButtonPlate::Emerald => self.get_or_upload(
                ctx,
                &self.btn_emerald,
                "thk_ui_btn_emerald",
                include_bytes!("../../../assets/ui/btn_emerald.png"),
            ),
            UiButtonPlate::Sky => self.get_or_upload(
                ctx,
                &self.btn_sky,
                "thk_ui_btn_sky",
                include_bytes!("../../../assets/ui/btn_sky.png"),
            ),
            UiButtonPlate::Amber => self.get_or_upload(
                ctx,
                &self.btn_amber,
                "thk_ui_btn_amber",
                include_bytes!("../../../assets/ui/btn_amber.png"),
            ),
            UiButtonPlate::Ruby => self.get_or_upload(
                ctx,
                &self.btn_ruby,
                "thk_ui_btn_ruby",
                include_bytes!("../../../assets/ui/btn_ruby.png"),
            ),
            UiButtonPlate::Cerulean => self.get_or_upload(
                ctx,
                &self.btn_cerulean,
                "thk_ui_btn_cerulean",
                include_bytes!("../../../assets/ui/btn_cerulean.png"),
            ),
            UiButtonPlate::Violet => self.get_or_upload(
                ctx,
                &self.btn_violet,
                "thk_ui_btn_violet",
                include_bytes!("../../../assets/ui/btn_violet.png"),
            ),
        }
    }

    pub fn panel(&self, ctx: &Context, plate: RpgPanelPlate) -> &TextureHandle {
        match plate {
            RpgPanelPlate::CardLight => self.get_or_upload(
                ctx,
                &self.panel_card_light,
                "thk_ui_panel_card_light",
                include_bytes!("../../../assets/ui/panel_card_light.png"),
            ),
            RpgPanelPlate::CardDark => self.get_or_upload(
                ctx,
                &self.panel_card_dark,
                "thk_ui_panel_card_dark",
                include_bytes!("../../../assets/ui/panel_card_dark.png"),
            ),
            RpgPanelPlate::CardActiveLight => self.get_or_upload(
                ctx,
                &self.panel_card_active_light,
                "thk_ui_panel_card_active_light",
                include_bytes!("../../../assets/ui/panel_card_active_light.png"),
            ),
            RpgPanelPlate::CardActiveDark => self.get_or_upload(
                ctx,
                &self.panel_card_active_dark,
                "thk_ui_panel_card_active_dark",
                include_bytes!("../../../assets/ui/panel_card_active_dark.png"),
            ),
            RpgPanelPlate::RailLight => self.get_or_upload(
                ctx,
                &self.panel_rail_light,
                "thk_ui_panel_rail_light",
                include_bytes!("../../../assets/ui/panel_rail_light.png"),
            ),
            RpgPanelPlate::RailDark => self.get_or_upload(
                ctx,
                &self.panel_rail_dark,
                "thk_ui_panel_rail_dark",
                include_bytes!("../../../assets/ui/panel_rail_dark.png"),
            ),
            RpgPanelPlate::ModalLight => self.get_or_upload(
                ctx,
                &self.panel_modal_light,
                "thk_ui_panel_modal_light",
                include_bytes!("../../../assets/ui/panel_modal_light.png"),
            ),
            RpgPanelPlate::ModalDark => self.get_or_upload(
                ctx,
                &self.panel_modal_dark,
                "thk_ui_panel_modal_dark",
                include_bytes!("../../../assets/ui/panel_modal_dark.png"),
            ),
            RpgPanelPlate::SlotLight => self.get_or_upload(
                ctx,
                &self.panel_slot_light,
                "thk_ui_panel_slot_light",
                include_bytes!("../../../assets/ui/panel_slot_light.png"),
            ),
            RpgPanelPlate::SlotDark => self.get_or_upload(
                ctx,
                &self.panel_slot_dark,
                "thk_ui_panel_slot_dark",
                include_bytes!("../../../assets/ui/panel_slot_dark.png"),
            ),
            RpgPanelPlate::BadgePlate => self.get_or_upload(
                ctx,
                &self.badge_plate,
                "thk_ui_badge_plate",
                include_bytes!("../../../assets/ui/badge_plate.png"),
            ),
            RpgPanelPlate::ProgressTrack => self.get_or_upload(
                ctx,
                &self.bar_progress_track,
                "thk_ui_bar_progress_track",
                include_bytes!("../../../assets/ui/bar_progress_track.png"),
            ),
            RpgPanelPlate::ProgressFill => self.get_or_upload(
                ctx,
                &self.bar_progress_fill,
                "thk_ui_bar_progress_fill",
                include_bytes!("../../../assets/ui/bar_progress_fill.png"),
            ),
        }
    }

    pub fn divider(&self, ctx: &Context) -> &TextureHandle {
        self.get_or_upload(
            ctx,
            &self.divider_rpg,
            "thk_ui_divider_rpg",
            include_bytes!("../../../assets/ui/divider_rpg.png"),
        )
    }

    pub fn backdrop(&self, ctx: &Context, dark_mode: bool) -> &TextureHandle {
        let repeat_opts = TextureOptions {
            wrap_mode: TextureWrapMode::Repeat,
            ..TextureOptions::LINEAR
        };
        if dark_mode {
            self.bg_rpg_dark.get_or_init(|| {
                let img = decode_png_rgba(include_bytes!("../../../assets/ui/bg_rpg_dark.png"));
                ctx.load_texture("thk_ui_bg_rpg_dark", img, repeat_opts)
            })
        } else {
            self.bg_rpg_light.get_or_init(|| {
                let img = decode_png_rgba(include_bytes!("../../../assets/ui/bg_rpg_light.png"));
                ctx.load_texture("thk_ui_bg_rpg_light", img, repeat_opts)
            })
        }
    }

    pub fn icon(&self, ctx: &Context, kind: UiAssetIcon) -> &TextureHandle {
        let slot = &self.icons[kind as usize];
        self.get_or_upload(ctx, slot, kind.texture_name(), kind.png_bytes())
    }
}

fn decode_png_rgba(bytes: &[u8]) -> ColorImage {
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            let dims = [rgba.width() as usize, rgba.height() as usize];
            ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw())
        }
        Err(_) => ColorImage::filled([4, 4], Color32::TRANSPARENT),
    }
}

pub fn ui_textures(ctx: &Context) -> Arc<LoadedUiTextures> {
    let cache_id = Id::unique("thk_loaded_ui_textures_v3_rpg");
    if let Some(existing) = ctx.data_mut(|d| d.get_temp::<Arc<LoadedUiTextures>>(cache_id)) {
        return existing;
    }

    let icons = (0..UiAssetIcon::ALL.len())
        .map(|_| OnceLock::new())
        .collect();
    let loaded = Arc::new(LoadedUiTextures {
        btn_emerald: OnceLock::new(),
        btn_sky: OnceLock::new(),
        btn_amber: OnceLock::new(),
        btn_ruby: OnceLock::new(),
        btn_cerulean: OnceLock::new(),
        btn_violet: OnceLock::new(),
        panel_card_light: OnceLock::new(),
        panel_card_dark: OnceLock::new(),
        panel_card_active_light: OnceLock::new(),
        panel_card_active_dark: OnceLock::new(),
        panel_rail_light: OnceLock::new(),
        panel_rail_dark: OnceLock::new(),
        panel_modal_light: OnceLock::new(),
        panel_modal_dark: OnceLock::new(),
        panel_slot_light: OnceLock::new(),
        panel_slot_dark: OnceLock::new(),
        badge_plate: OnceLock::new(),
        bar_progress_track: OnceLock::new(),
        bar_progress_fill: OnceLock::new(),
        divider_rpg: OnceLock::new(),
        bg_rpg_light: OnceLock::new(),
        bg_rpg_dark: OnceLock::new(),
        icons,
    });

    ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
    loaded
}

pub(crate) fn evict_ui_textures(ctx: &Context) {
    let cache_id = Id::unique("thk_loaded_ui_textures_v3_rpg");
    ctx.data_mut(|d| d.remove::<Arc<LoadedUiTextures>>(cache_id));
}

fn build_nine_slice_shape(
    tex_id: egui::TextureId,
    rect: Rect,
    src_size: [f32; 2],
    src_borders: [f32; 4],
    dst_caps: [f32; 4],
    tint: Color32,
    border_only: bool,
) -> Shape {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return Shape::Noop;
    }

    let [sw, sh] = src_size;
    let [bl, bt, br, bb] = src_borders;
    let u = [0.0_f32, bl / sw, (sw - br) / sw, 1.0];
    let v = [0.0_f32, bt / sh, (sh - bb) / sh, 1.0];

    let max_cx = rect.width() * 0.45;
    let max_cy = rect.height() * 0.45;
    let cl = dst_caps[0].min(max_cx);
    let ct = dst_caps[1].min(max_cy);
    let cr = dst_caps[2].min(max_cx);
    let cb = dst_caps[3].min(max_cy);

    let xs = [
        rect.left(),
        rect.left() + cl,
        rect.right() - cr,
        rect.right(),
    ];
    let ys = [
        rect.top(),
        rect.top() + ct,
        rect.bottom() - cb,
        rect.bottom(),
    ];

    let mut mesh = Mesh::with_texture(tex_id);
    mesh.vertices.reserve(16);
    mesh.indices.reserve(if border_only { 48 } else { 54 });

    for ry in 0..4 {
        for rx in 0..4 {
            mesh.vertices.push(Vertex {
                pos: pos2(xs[rx], ys[ry]),
                uv: pos2(u[rx], v[ry]),
                color: tint,
            });
        }
    }

    for ry in 0..3_u32 {
        for rx in 0..3_u32 {
            if border_only && rx == 1 && ry == 1 {
                continue;
            }
            let i00 = ry * 4 + rx;
            let i10 = i00 + 1;
            let i01 = i00 + 4;
            let i11 = i01 + 1;
            mesh.indices
                .extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
        }
    }

    Shape::mesh(mesh)
}

/// Builds a 9-slice RPG panel mesh ready for deferred `painter.set(bg_idx, ...)` insertion.
pub fn rpg_panel_shape(ctx: &Context, rect: Rect, plate: RpgPanelPlate, tint: Color32) -> Shape {
    let atlas = ui_textures(ctx);
    let tex = atlas.panel(ctx, plate);
    let (src_size, src_borders, dst_caps) = plate.slice_spec();
    build_nine_slice_shape(tex.id(), rect, src_size, src_borders, dst_caps, tint, false)
}

/// Builds a hollow 8-quad RPG border frame (skipping the center fill) so native `egui::Window`
/// titlebars and body contents remain unoccluded while framed in carved stone & bronze corners.
pub fn rpg_panel_border_shape(
    ctx: &Context,
    rect: Rect,
    plate: RpgPanelPlate,
    border_cap_pt: f32,
    tint: Color32,
) -> Shape {
    let atlas = ui_textures(ctx);
    let tex = atlas.panel(ctx, plate);
    let (src_size, src_borders, _) = plate.slice_spec();
    let caps = [border_cap_pt; 4];
    build_nine_slice_shape(tex.id(), rect, src_size, src_borders, caps, tint, true)
}

/// Paints a 9-slice RPG panel directly onto `painter`.
pub fn paint_rpg_panel(painter: &egui::Painter, rect: Rect, plate: RpgPanelPlate, tint: Color32) {
    let shape = rpg_panel_shape(painter.ctx(), rect, plate, tint);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Paints a seamlessly tiled 512x512 painterly RPG stone/parchment backdrop across `rect`.
pub fn paint_tiled_rpg_backdrop(
    painter: &egui::Painter,
    rect: Rect,
    dark_mode: bool,
    tint: Color32,
) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let atlas = ui_textures(painter.ctx());
    let tex = atlas.backdrop(painter.ctx(), dark_mode);
    let tile_pt = 420.0_f32;
    let u0 = rect.left() / tile_pt;
    let v0 = rect.top() / tile_pt;
    let u1 = rect.right() / tile_pt;
    let v1 = rect.bottom() / tile_pt;
    let mut mesh = Mesh::with_texture(tex.id());
    mesh.vertices.extend_from_slice(&[
        Vertex {
            pos: rect.left_top(),
            uv: pos2(u0, v0),
            color: tint,
        },
        Vertex {
            pos: rect.right_top(),
            uv: pos2(u1, v0),
            color: tint,
        },
        Vertex {
            pos: rect.right_bottom(),
            uv: pos2(u1, v1),
            color: tint,
        },
        Vertex {
            pos: rect.left_bottom(),
            uv: pos2(u0, v1),
            color: tint,
        },
    ]);
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

/// Paints the hammered-bronze diamond filigree divider centered horizontally across `rect`
/// without distorting the central diamond crest (3-slice horizontal mesh).
pub fn paint_rpg_divider(painter: &egui::Painter, rect: Rect, tint: Color32) {
    if rect.width() < 16.0 || rect.height() < 2.0 {
        return;
    }
    let atlas = ui_textures(painter.ctx());
    let tex = atlas.divider(painter.ctx());
    let h = rect.height().clamp(8.0, 14.0);
    let draw_rect = Rect::from_center_size(rect.center(), vec2(rect.width(), h));

    // Source 320x24: keep center diamond [136..184] (48px wide) aspect-locked in the middle.
    let u = [0.0_f32, 136.0 / 320.0, 184.0 / 320.0, 1.0];
    let center_w = (h * (48.0 / 24.0)).min(draw_rect.width() * 0.40);
    let cx = draw_rect.center().x;
    let xs = [
        draw_rect.left(),
        cx - center_w * 0.5,
        cx + center_w * 0.5,
        draw_rect.right(),
    ];
    let ys = [draw_rect.top(), draw_rect.bottom()];

    let mut mesh = Mesh::with_texture(tex.id());
    mesh.vertices.reserve(8);
    mesh.indices.reserve(18);
    for (ry, &y) in ys.iter().enumerate() {
        let v = ry as f32;
        for rx in 0..4 {
            mesh.vertices.push(Vertex {
                pos: pos2(xs[rx], y),
                uv: pos2(u[rx], v),
                color: tint,
            });
        }
    }
    for rx in 0..3_u32 {
        let i00 = rx;
        let i10 = rx + 1;
        let i01 = rx + 4;
        let i11 = rx + 5;
        mesh.indices
            .extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
    }
    painter.add(Shape::mesh(mesh));
}

/// Renders a 9-slice forged RPG button plate (`240x64` source) with zero corner distortion.
pub fn paint_nine_slice_button(
    painter: &egui::Painter,
    rect: Rect,
    plate: UiButtonPlate,
    tint: Color32,
) {
    if rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let atlas = ui_textures(painter.ctx());
    let tex = atlas.button(painter.ctx(), plate);

    let scale = (rect.height() / 42.0).clamp(0.45, 1.25);
    let cap_x = (17.0 * scale).min(rect.width() * 0.42);
    let cap_y = (10.5 * scale).min(rect.height() * 0.42);

    let shape = build_nine_slice_shape(
        tex.id(),
        rect,
        [240.0, 64.0],
        [32.0, 16.0, 32.0, 16.0],
        [cap_x, cap_y, cap_x, cap_y],
        tint,
        false,
    );
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Projects a stylized 3D icon onto a real-time 3D perspective-tilted quad with floating motion.
pub fn paint_tilted_ai_icon(
    painter: &egui::Painter,
    rect: Rect,
    icon: UiAssetIcon,
    pitch_rad: f32,
    yaw_rad: f32,
    bob_px: f32,
    tint: Color32,
) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let atlas = ui_textures(painter.ctx());
    let tex = atlas.icon(painter.ctx(), icon);

    let center = rect.center() + vec2(0.0, bob_px);
    let half_w = rect.width() * 0.5;
    let half_h = rect.height() * 0.5;

    let rot = Mat3::from_euler(glam::EulerRot::YXZ, yaw_rad, pitch_rad, 0.0);
    let cam_dist = 3.6_f32;

    let project_corner = |lx: f32, ly: f32| -> Pos2 {
        let p = rot * Vec3::new(lx, ly, 0.0);
        let persp = cam_dist / (cam_dist + p.z).max(1.2);
        pos2(
            center.x + p.x * half_w * persp,
            center.y + p.y * half_h * persp,
        )
    };

    let p00 = project_corner(-1.0, -1.0);
    let p10 = project_corner(1.0, -1.0);
    let p11 = project_corner(1.0, 1.0);
    let p01 = project_corner(-1.0, 1.0);

    let mut mesh = Mesh::with_texture(tex.id());
    mesh.vertices.extend_from_slice(&[
        Vertex {
            pos: p00,
            uv: pos2(0.0, 0.0),
            color: tint,
        },
        Vertex {
            pos: p10,
            uv: pos2(1.0, 0.0),
            color: tint,
        },
        Vertex {
            pos: p11,
            uv: pos2(1.0, 1.0),
            color: tint,
        },
        Vertex {
            pos: p01,
            uv: pos2(0.0, 1.0),
            color: tint,
        },
    ]);
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

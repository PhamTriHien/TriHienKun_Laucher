use egui::{
    epaint::{Mesh, Vertex},
    pos2, vec2, Color32, ColorImage, Context, Id, Pos2, Rect, TextureHandle, TextureOptions,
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

struct DecodedUiSprites {
    btn_emerald: ColorImage,
    btn_sky: ColorImage,
    btn_amber: ColorImage,
    btn_ruby: ColorImage,
    btn_cerulean: ColorImage,
    btn_violet: ColorImage,
    icons: Vec<ColorImage>,
}

pub struct LoadedUiTextures {
    btn_emerald: TextureHandle,
    btn_sky: TextureHandle,
    btn_amber: TextureHandle,
    btn_ruby: TextureHandle,
    btn_cerulean: TextureHandle,
    btn_violet: TextureHandle,
    icons: Vec<TextureHandle>,
}

impl LoadedUiTextures {
    pub fn button(&self, plate: UiButtonPlate) -> &TextureHandle {
        match plate {
            UiButtonPlate::Emerald => &self.btn_emerald,
            UiButtonPlate::Sky => &self.btn_sky,
            UiButtonPlate::Amber => &self.btn_amber,
            UiButtonPlate::Ruby => &self.btn_ruby,
            UiButtonPlate::Cerulean => &self.btn_cerulean,
            UiButtonPlate::Violet => &self.btn_violet,
        }
    }

    pub fn icon(&self, kind: UiAssetIcon) -> &TextureHandle {
        &self.icons[kind as usize]
    }
}

fn decode_png_rgba(bytes: &[u8]) -> ColorImage {
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let dims = [rgba.width() as usize, rgba.height() as usize];
            ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw())
        }
        Err(_) => ColorImage::filled([4, 4], Color32::TRANSPARENT),
    }
}

fn decoded_sprites() -> &'static DecodedUiSprites {
    static DECODED: OnceLock<DecodedUiSprites> = OnceLock::new();
    DECODED.get_or_init(|| DecodedUiSprites {
        btn_emerald: decode_png_rgba(include_bytes!("../../../assets/ui/btn_emerald.png")),
        btn_sky: decode_png_rgba(include_bytes!("../../../assets/ui/btn_sky.png")),
        btn_amber: decode_png_rgba(include_bytes!("../../../assets/ui/btn_amber.png")),
        btn_ruby: decode_png_rgba(include_bytes!("../../../assets/ui/btn_ruby.png")),
        btn_cerulean: decode_png_rgba(include_bytes!("../../../assets/ui/btn_cerulean.png")),
        btn_violet: decode_png_rgba(include_bytes!("../../../assets/ui/btn_violet.png")),
        icons: UiAssetIcon::ALL
            .iter()
            .map(|&icon| decode_png_rgba(icon.png_bytes()))
            .collect(),
    })
}

pub fn ui_textures(ctx: &Context) -> Arc<LoadedUiTextures> {
    let cache_id = Id::unique("thk_loaded_ui_textures_v2");
    if let Some(existing) = ctx.data_mut(|d| d.get_temp::<Arc<LoadedUiTextures>>(cache_id)) {
        return existing;
    }

    let s = decoded_sprites();
    let opts = TextureOptions::LINEAR;
    let upload = |name: &str, img: &ColorImage| ctx.load_texture(name, img.clone(), opts);

    let loaded = Arc::new(LoadedUiTextures {
        btn_emerald: upload("thk_ui_btn_emerald", &s.btn_emerald),
        btn_sky: upload("thk_ui_btn_sky", &s.btn_sky),
        btn_amber: upload("thk_ui_btn_amber", &s.btn_amber),
        btn_ruby: upload("thk_ui_btn_ruby", &s.btn_ruby),
        btn_cerulean: upload("thk_ui_btn_cerulean", &s.btn_cerulean),
        btn_violet: upload("thk_ui_btn_violet", &s.btn_violet),
        icons: UiAssetIcon::ALL
            .iter()
            .zip(s.icons.iter())
            .map(|(&icon, img)| upload(icon.texture_name(), img))
            .collect(),
    });

    ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
    loaded
}

/// Renders a 9-slice scaled tactile game-engine button plate (`240x64` source) with zero corner distortion.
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
    let tex = atlas.button(plate);

    // Source 240x64: left/right corner bevel = 28px, top rim = 20px, bottom 3D lip = 22px
    let u = [0.0_f32, 28.0 / 240.0, (240.0 - 28.0) / 240.0, 1.0];
    let v = [0.0_f32, 20.0 / 64.0, (64.0 - 22.0) / 64.0, 1.0];

    let scale = (rect.height() / 44.0).clamp(0.42, 1.32);
    let cap_x = (20.0 * scale).min(rect.width() * 0.45);
    let cap_top = (13.5 * scale).min(rect.height() * 0.42);
    let cap_bot = (15.0 * scale).min(rect.height() * 0.45);

    let xs = [
        rect.left(),
        rect.left() + cap_x,
        rect.right() - cap_x,
        rect.right(),
    ];
    let ys = [
        rect.top(),
        rect.top() + cap_top,
        rect.bottom() - cap_bot,
        rect.bottom(),
    ];

    let mut mesh = Mesh::with_texture(tex.id());
    mesh.vertices.reserve(16);
    mesh.indices.reserve(54);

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
            let i00 = ry * 4 + rx;
            let i10 = i00 + 1;
            let i01 = i00 + 4;
            let i11 = i01 + 1;
            mesh.indices
                .extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
        }
    }

    painter.add(egui::Shape::mesh(mesh));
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
    let tex = atlas.icon(icon);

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
    painter.add(egui::Shape::mesh(mesh));
}

use egui::{
    pos2, Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2,
};
use image::imageops::FilterType;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

static NEXT_CTX_TAG: AtomicU64 = AtomicU64::new(1);

fn context_tag(ctx: &Context) -> u64 {
    let key = Id::unique("thk_rpg_bg_ctx_tag");
    if let Some(tag) = ctx.data(|d| d.get_temp::<u64>(key)) {
        return tag;
    }
    let tag = NEXT_CTX_TAG.fetch_add(1, Ordering::Relaxed);
    ctx.data_mut(|d| d.insert_temp(key, tag));
    tag
}

/// Duration each 4K Minecraft RPG backdrop remains on screen before smoothly crossfading.
pub const RPG_SLIDE_HOLD_SECS: f64 = 18.0;

/// Duration of the smooth GPU alpha crossfade between consecutive 4K RPG scenes.
pub const RPG_SLIDE_FADE_SECS: f64 = 1.8;

/// Lead time before the end of a hold interval to begin decoding the next slide off-thread.
const PRELOAD_LEAD_SECS: f64 = 3.5;

pub struct RpgBackdropSlide {
    pub id: &'static str,
    pub bytes: &'static [u8],
}

/// Curated 4K (3840x2160) authentic Minecraft RPG scenes bundled offline:
/// indices 0..4 are bright daylight/golden-hour RPG worlds; indices 4..8 are night/twilight worlds.
pub const RPG_BACKDROP_SLIDES: &[RpgBackdropSlide] = &[
    RpgBackdropSlide {
        id: "medieval_riverside_castle",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_01.webp"),
    },
    RpgBackdropSlide {
        id: "cliffside_rpg_village",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_02.webp"),
    },
    RpgBackdropSlide {
        id: "cherry_blossom_valley",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_03.webp"),
    },
    RpgBackdropSlide {
        id: "medieval_kingdom_island",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_04.webp"),
    },
    RpgBackdropSlide {
        id: "moonlit_fantasy_castle",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_05.webp"),
    },
    RpgBackdropSlide {
        id: "northern_aurora_taiga",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_06.webp"),
    },
    RpgBackdropSlide {
        id: "sunset_ancient_tower",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_07.webp"),
    },
    RpgBackdropSlide {
        id: "torchlit_medieval_village",
        bytes: include_bytes!("../../../assets/ui/bg_mc_rpg_08.webp"),
    },
];

pub fn initial_slide_for_theme(dark_mode: bool) -> usize {
    if dark_mode {
        4
    } else {
        0
    }
}

/// Safe maximum texture edge for custom user wallpapers, respecting the live GPU limit
/// and keeping memory lean (max 2560px Desktop, 1920px Android).
pub fn max_backdrop_dimension(ctx: &Context) -> u32 {
    let gpu_max = ctx.input(|i| i.max_texture_side).clamp(512, 8192) as u32;
    let platform_cap = if cfg!(target_os = "android") {
        1920
    } else {
        2560
    };
    gpu_max.min(platform_cap)
}

/// Computes an optimal backdrop decode dimension matched to the live viewport's physical
/// pixel span so 1080p/1240px windows don't waste 31+ MiB VRAM on oversampled 4K buffers,
/// while 4K fullscreen displays still decode crisp high-resolution textures.
pub fn viewport_backdrop_dimension(ctx: &Context, rect: Rect) -> u32 {
    let gpu_max = ctx.input(|i| i.max_texture_side).clamp(512, 8192) as u32;
    let ppp = ctx.pixels_per_point().max(1.0);
    let needed = (rect.width().max(rect.height()) * ppp).ceil() as u32;
    let bucket = if cfg!(target_os = "android") {
        if needed <= 1024 {
            1024
        } else {
            1600
        }
    } else if needed <= 1280 {
        1280
    } else if needed <= 1920 {
        1920
    } else if needed <= 2560 {
        2560
    } else {
        3840
    };
    gpu_max.min(bucket)
}

/// Decodes a PNG/JPEG/WEBP backdrop into an `egui::ColorImage`, downscaling cleanly only if
/// the image exceeds `max_dim` on either axis while minimizing transient peak allocations.
pub fn decode_backdrop_color_image(
    bytes: &[u8],
    max_dim: u32,
) -> Result<ColorImage, image::ImageError> {
    let mut img = image::load_from_memory(bytes)?;
    let (w, h) = (img.width(), img.height());
    if max_dim > 0 && (w > max_dim || h > max_dim) {
        img = img.resize(max_dim, max_dim, FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    let (rw, rh) = rgba.dimensions();
    let raw = rgba.into_raw();
    Ok(ColorImage::from_rgba_unmultiplied(
        [rw as usize, rh as usize],
        &raw,
    ))
}

/// Computes an aspect-ratio-preserving `object-fit: cover` UV rectangle so 16:9 4K backdrops
/// fill ultrawide desktop monitors and portrait Android screens without stretching.
pub fn compute_cover_uv(tex_size: Vec2, target_size: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || target_size.x <= 0.0 || target_size.y <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let tex_aspect = tex_size.x / tex_size.y;
    let target_aspect = target_size.x / target_size.y;
    if tex_aspect > target_aspect {
        let keep_u = (target_aspect / tex_aspect).clamp(0.01, 1.0);
        let pad_u = (1.0 - keep_u) * 0.5;
        Rect::from_min_max(pos2(pad_u, 0.0), pos2(1.0 - pad_u, 1.0))
    } else {
        let keep_v = (tex_aspect / target_aspect).clamp(0.01, 1.0);
        let pad_v = (1.0 - keep_v) * 0.5;
        Rect::from_min_max(pos2(0.0, pad_v), pos2(1.0, 1.0 - pad_v))
    }
}

pub fn paint_cover_backdrop(painter: &Painter, rect: Rect, tex: &TextureHandle, alpha: f32) {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 0 {
        return;
    }
    let uv = compute_cover_uv(tex.size_vec2(), rect.size());
    painter.image(
        tex.id(),
        rect,
        uv,
        Color32::from_rgba_unmultiplied(255, 255, 255, a),
    );
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SlideshowStep {
    Hold {
        remaining_secs: f64,
        should_preload: bool,
    },
    StartFade,
    Fading {
        alpha: f32,
    },
    FinishFade,
}

fn evaluate_slideshow_step(
    hold_elapsed: f64,
    fade_elapsed: Option<f64>,
    next_ready: bool,
    immediate_swap: bool,
) -> SlideshowStep {
    if let Some(f_el) = fade_elapsed {
        if f_el >= RPG_SLIDE_FADE_SECS {
            return SlideshowStep::FinishFade;
        }
        let t = (f_el / RPG_SLIDE_FADE_SECS).clamp(0.0, 1.0) as f32;
        let smooth = t * t * (3.0 - 2.0 * t);
        return SlideshowStep::Fading { alpha: smooth };
    }

    if (immediate_swap || hold_elapsed >= RPG_SLIDE_HOLD_SECS) && next_ready {
        return SlideshowStep::StartFade;
    }

    let remaining = (RPG_SLIDE_HOLD_SECS - hold_elapsed).max(0.0);
    let should_preload =
        immediate_swap || hold_elapsed >= (RPG_SLIDE_HOLD_SECS - PRELOAD_LEAD_SECS);
    SlideshowStep::Hold {
        remaining_secs: remaining,
        should_preload,
    }
}

fn decode_slide_image(idx: usize, bytes: &[u8], max_dim: u32) -> Option<ColorImage> {
    #[cfg(test)]
    {
        use std::collections::HashMap;
        use std::sync::{Mutex, OnceLock};
        static TEST_DECODE_CACHE: OnceLock<Mutex<HashMap<(usize, u32), ColorImage>>> =
            OnceLock::new();
        let cache = TEST_DECODE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(hit) = cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(idx, max_dim))
            .cloned()
        {
            return Some(hit);
        }
        let decoded = decode_backdrop_color_image(bytes, max_dim).ok()?;
        cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((idx, max_dim), decoded.clone());
        Some(decoded)
    }
    #[cfg(not(test))]
    {
        let _ = idx;
        decode_backdrop_color_image(bytes, max_dim).ok()
    }
}

/// Live auto-rotating 4K Minecraft RPG backdrop slideshow.
/// Cycles automatically on a timer with smooth GPU crossfades without requiring tab switches
/// or app restarts, while keeping at most two GPU textures resident in VRAM.
pub struct RpgBackdropSlideshow {
    bound_ctx_tag: Option<u64>,
    initialized_dark: Option<bool>,
    current_idx: usize,
    current_tex: Option<TextureHandle>,
    next_idx: Option<usize>,
    next_tex: Option<TextureHandle>,
    slot_flip: bool,
    slide_started_at: Option<Instant>,
    fade_started_at: Option<Instant>,
    immediate_theme_target: Option<usize>,
    pending_decode_idx: Option<usize>,
    decode_rx: Option<Receiver<(usize, Option<ColorImage>)>>,
    failed_slides: std::collections::HashSet<usize>,
}

impl Default for RpgBackdropSlideshow {
    fn default() -> Self {
        Self::new()
    }
}

impl RpgBackdropSlideshow {
    pub fn new() -> Self {
        Self {
            bound_ctx_tag: None,
            initialized_dark: None,
            current_idx: 0,
            current_tex: None,
            next_idx: None,
            next_tex: None,
            slot_flip: false,
            slide_started_at: None,
            fade_started_at: None,
            immediate_theme_target: None,
            pending_decode_idx: None,
            decode_rx: None,
            failed_slides: std::collections::HashSet::new(),
        }
    }

    /// Releases GPU backdrop textures (used when low-RAM mode or a custom user wallpaper is active).
    pub fn clear(&mut self) {
        self.bound_ctx_tag = None;
        self.initialized_dark = None;
        self.current_tex = None;
        self.next_idx = None;
        self.next_tex = None;
        self.slide_started_at = None;
        self.fade_started_at = None;
        self.immediate_theme_target = None;
        self.pending_decode_idx = None;
        self.decode_rx = None;
        self.failed_slides.clear();
    }

    pub fn active_slide_count() -> usize {
        RPG_BACKDROP_SLIDES.len()
    }

    fn alloc_slot_name(&mut self) -> &'static str {
        self.slot_flip = !self.slot_flip;
        if self.slot_flip {
            "thk_rpg_bg_slot_a"
        } else {
            "thk_rpg_bg_slot_b"
        }
    }

    fn poll_background_decode(&mut self, ctx: &Context) {
        let arrived = self.decode_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some((idx, img_opt)) = arrived {
            self.decode_rx = None;
            if self.pending_decode_idx == Some(idx) {
                self.pending_decode_idx = None;
            }
            if let Some(color_img) = img_opt {
                self.failed_slides.remove(&idx);
                let slot_name = self.alloc_slot_name();
                let tex = ctx.load_texture(slot_name, color_img, TextureOptions::LINEAR);
                if self.current_tex.is_none() {
                    self.current_idx = idx;
                    self.current_tex = Some(tex);
                    self.slide_started_at = Some(Instant::now());
                } else {
                    self.next_idx = Some(idx);
                    self.next_tex = Some(tex);
                }
            } else {
                self.failed_slides.insert(idx);
            }
        }
    }

    fn spawn_async_decode(&mut self, ctx: &Context, target_idx: usize, max_dim: u32) {
        if self.failed_slides.contains(&target_idx) {
            return;
        }
        if self.next_idx == Some(target_idx) && self.next_tex.is_some() {
            return;
        }
        if self.pending_decode_idx == Some(target_idx) {
            return;
        }
        let Some(slide) = RPG_BACKDROP_SLIDES.get(target_idx) else {
            return;
        };
        let bytes = slide.bytes;
        let slide_id = slide.id;
        let (tx, rx) = mpsc::channel();
        let repaint_ctx = ctx.clone();
        self.pending_decode_idx = Some(target_idx);
        self.decode_rx = Some(rx);
        std::thread::Builder::new()
            .name(format!("thk-bg-{slide_id}"))
            .spawn(move || {
                let decoded = decode_slide_image(target_idx, bytes, max_dim);
                let _ = tx.send((target_idx, decoded));
                repaint_ctx.request_repaint();
            })
            .ok();
    }

    /// Advances the live slideshow timer and paints the active 4K Minecraft RPG backdrop
    /// (plus smooth crossfade when transitioning). Returns `true` if a scenic frame was painted.
    pub fn paint(&mut self, ctx: &Context, painter: &Painter, rect: Rect, dark_mode: bool) -> bool {
        if RPG_BACKDROP_SLIDES.is_empty() {
            return false;
        }

        let tag = context_tag(ctx);
        if self.bound_ctx_tag != Some(tag) {
            self.clear();
            self.bound_ctx_tag = Some(tag);
        }

        self.poll_background_decode(ctx);
        let now = Instant::now();
        let target_dim = viewport_backdrop_dimension(ctx, rect);

        // First initialization: decode the theme-matched hero scene matched to viewport size
        // so the very first rendered frame (and visual tests) never flash an empty background.
        if self.current_tex.is_none() {
            let start_idx = initial_slide_for_theme(dark_mode);
            if let Some(slide) = RPG_BACKDROP_SLIDES.get(start_idx) {
                if let Some(color_img) = decode_slide_image(start_idx, slide.bytes, target_dim) {
                    let slot_name = self.alloc_slot_name();
                    let tex = ctx.load_texture(slot_name, color_img, TextureOptions::LINEAR);
                    self.current_idx = start_idx;
                    self.current_tex = Some(tex);
                    self.initialized_dark = Some(dark_mode);
                    self.slide_started_at = Some(now);
                }
            }
        }

        // Pause background cycling & off-thread decoding when window is unfocused/minimized
        // (unless actively finishing an already-started crossfade or toggling Light <-> Dark).
        let is_focused = ctx.input(|i| i.focused);
        if !is_focused && self.fade_started_at.is_none() && self.initialized_dark == Some(dark_mode)
        {
            if let Some(ref curr) = self.current_tex {
                paint_cover_backdrop(painter, rect, curr, 1.0);
                return true;
            }
            return false;
        }

        // If user toggled Light <-> Dark mode, smoothly crossfade right into the matching hero scene.
        if self.initialized_dark != Some(dark_mode) {
            self.initialized_dark = Some(dark_mode);
            let theme_hero = initial_slide_for_theme(dark_mode);
            if theme_hero != self.current_idx {
                self.fade_started_at = None;
                self.next_tex = None;
                self.next_idx = None;
                self.immediate_theme_target = Some(theme_hero);
            }
        }

        let target_idx = self
            .immediate_theme_target
            .unwrap_or_else(|| (self.current_idx + 1) % RPG_BACKDROP_SLIDES.len());
        let hold_elapsed = self
            .slide_started_at
            .map(|t0| now.duration_since(t0).as_secs_f64())
            .unwrap_or(0.0);
        let fade_elapsed = self
            .fade_started_at
            .map(|t0| now.duration_since(t0).as_secs_f64());
        let next_ready = self.next_idx == Some(target_idx) && self.next_tex.is_some();

        let step = evaluate_slideshow_step(
            hold_elapsed,
            fade_elapsed,
            next_ready,
            self.immediate_theme_target.is_some(),
        );

        let mut fade_alpha: Option<f32> = None;
        match step {
            SlideshowStep::Hold {
                remaining_secs,
                should_preload,
            } => {
                if should_preload {
                    self.spawn_async_decode(ctx, target_idx, target_dim);
                }
                let wake_ms = if should_preload && !self.failed_slides.contains(&target_idx) {
                    120
                } else {
                    ((remaining_secs - PRELOAD_LEAD_SECS).max(0.25) * 1000.0) as u64
                };
                ctx.request_repaint_after(Duration::from_millis(wake_ms));
            }
            SlideshowStep::StartFade => {
                self.fade_started_at = Some(now);
                self.immediate_theme_target = None;
                fade_alpha = Some(0.0);
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            SlideshowStep::Fading { alpha } => {
                fade_alpha = Some(alpha);
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            SlideshowStep::FinishFade => {
                if let (Some(idx), Some(tex)) = (self.next_idx.take(), self.next_tex.take()) {
                    self.current_idx = idx;
                    self.current_tex = Some(tex);
                }
                self.fade_started_at = None;
                self.immediate_theme_target = None;
                self.slide_started_at = Some(now);
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        let Some(ref curr) = self.current_tex else {
            return false;
        };
        paint_cover_backdrop(painter, rect, curr, 1.0);
        if let (Some(alpha), Some(ref next)) = (fade_alpha, &self.next_tex) {
            paint_cover_backdrop(painter, rect, next, alpha);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn all_bundled_4k_minecraft_rpg_backdrops_decode_at_full_uhd() {
        assert_eq!(RPG_BACKDROP_SLIDES.len(), 8);
        for slide in RPG_BACKDROP_SLIDES {
            let img = decode_backdrop_color_image(slide.bytes, 3840)
                .unwrap_or_else(|e| panic!("failed decoding {}: {e}", slide.id));
            assert_eq!(
                img.size,
                [3840, 2160],
                "slide {} must be native 4K 3840x2160",
                slide.id
            );
        }
    }

    #[test]
    fn cover_uv_preserves_aspect_ratio_for_desktop_ultrawide_and_portrait() {
        // Exact 16:9 match -> full frame [0..1]
        let uv_16_9 = compute_cover_uv(vec2(3840.0, 2160.0), vec2(1920.0, 1080.0));
        assert!((uv_16_9.min.x - 0.0).abs() < 1e-4 && (uv_16_9.max.x - 1.0).abs() < 1e-4);
        assert!((uv_16_9.min.y - 0.0).abs() < 1e-4 && (uv_16_9.max.y - 1.0).abs() < 1e-4);

        // Portrait phone (9:19) -> crops horizontally symmetrically, keeps full height
        let uv_port = compute_cover_uv(vec2(3840.0, 2160.0), vec2(440.0, 920.0));
        assert!(uv_port.min.x > 0.35 && uv_port.max.x < 0.65);
        assert!((uv_port.min.x + uv_port.max.x - 1.0).abs() < 1e-4);
        assert!((uv_port.min.y - 0.0).abs() < 1e-4 && (uv_port.max.y - 1.0).abs() < 1e-4);

        // Ultrawide (21:9) -> crops vertically symmetrically, keeps full width
        let uv_wide = compute_cover_uv(vec2(3840.0, 2160.0), vec2(3440.0, 1440.0));
        assert!((uv_wide.min.x - 0.0).abs() < 1e-4 && (uv_wide.max.x - 1.0).abs() < 1e-4);
        assert!(uv_wide.min.y > 0.1 && uv_wide.max.y < 0.9);
        assert!((uv_wide.min.y + uv_wide.max.y - 1.0).abs() < 1e-4);
    }

    #[test]
    fn slideshow_state_machine_auto_preloads_fades_and_advances() {
        // Early hold: no preload yet
        assert!(matches!(
            evaluate_slideshow_step(2.0, None, false, false),
            SlideshowStep::Hold {
                should_preload: false,
                ..
            }
        ));
        // Approaching end of hold: triggers background preload
        assert!(matches!(
            evaluate_slideshow_step(RPG_SLIDE_HOLD_SECS - 1.0, None, false, false),
            SlideshowStep::Hold {
                should_preload: true,
                ..
            }
        ));
        // Hold expired and next decoded: starts crossfade automatically
        assert_eq!(
            evaluate_slideshow_step(RPG_SLIDE_HOLD_SECS + 0.1, None, true, false),
            SlideshowStep::StartFade
        );
        // Mid-crossfade: smoothstep alpha ~0.5
        match evaluate_slideshow_step(
            RPG_SLIDE_HOLD_SECS,
            Some(RPG_SLIDE_FADE_SECS * 0.5),
            true,
            false,
        ) {
            SlideshowStep::Fading { alpha } => assert!((alpha - 0.5).abs() < 0.01),
            other => panic!("expected Fading, got {other:?}"),
        }
        // Fade complete: swaps slide cleanly
        assert_eq!(
            evaluate_slideshow_step(
                RPG_SLIDE_HOLD_SECS,
                Some(RPG_SLIDE_FADE_SECS + 0.05),
                true,
                false
            ),
            SlideshowStep::FinishFade
        );
    }
}

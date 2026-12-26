use crate::fx3d::{paint_icon_3d, Icon3dKind};
use crate::state::{LauncherAppState, ToastKind};
use crate::theme::{
    accent_palette, readable_accent_ink, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_EMERALD,
    ACCENT_RED, BG_CARD_LIGHT, BG_SKY_LIGHT, BORDER_DARK_CONTOUR, TEXT_INK_LIGHT, TEXT_MUTED_LIGHT,
};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Order, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TouchPhase,
};
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use thk_core::mobile_controls::{
    bindable_catalog, BedrockControlPreset, ControlBinding, ControlIcon, ControlShape,
    ControlVisibility, MobileControlButton, MobileControlLayout, GLFW_KEY_0, GLFW_KEY_1,
    GLFW_KEY_2, GLFW_KEY_3, GLFW_KEY_4, GLFW_KEY_5, GLFW_KEY_6, GLFW_KEY_7, GLFW_KEY_8, GLFW_KEY_9,
    GLFW_KEY_A, GLFW_KEY_APOSTROPHE, GLFW_KEY_B, GLFW_KEY_BACKSLASH, GLFW_KEY_BACKSPACE,
    GLFW_KEY_C, GLFW_KEY_COMMA, GLFW_KEY_D, GLFW_KEY_DELETE, GLFW_KEY_DOWN, GLFW_KEY_E,
    GLFW_KEY_END, GLFW_KEY_ENTER, GLFW_KEY_EQUAL, GLFW_KEY_ESCAPE, GLFW_KEY_F, GLFW_KEY_F1,
    GLFW_KEY_F10, GLFW_KEY_F11, GLFW_KEY_F12, GLFW_KEY_F2, GLFW_KEY_F3, GLFW_KEY_F4, GLFW_KEY_F5,
    GLFW_KEY_F6, GLFW_KEY_F7, GLFW_KEY_F8, GLFW_KEY_F9, GLFW_KEY_G, GLFW_KEY_GRAVE_ACCENT,
    GLFW_KEY_H, GLFW_KEY_HOME, GLFW_KEY_I, GLFW_KEY_INSERT, GLFW_KEY_J, GLFW_KEY_K, GLFW_KEY_L,
    GLFW_KEY_LEFT, GLFW_KEY_LEFT_ALT, GLFW_KEY_LEFT_BRACKET, GLFW_KEY_LEFT_CONTROL,
    GLFW_KEY_LEFT_SHIFT, GLFW_KEY_M, GLFW_KEY_MINUS, GLFW_KEY_N, GLFW_KEY_O, GLFW_KEY_P,
    GLFW_KEY_PAGE_DOWN, GLFW_KEY_PAGE_UP, GLFW_KEY_PERIOD, GLFW_KEY_Q, GLFW_KEY_R, GLFW_KEY_RIGHT,
    GLFW_KEY_RIGHT_BRACKET, GLFW_KEY_S, GLFW_KEY_SEMICOLON, GLFW_KEY_SLASH, GLFW_KEY_SPACE,
    GLFW_KEY_T, GLFW_KEY_TAB, GLFW_KEY_U, GLFW_KEY_UP, GLFW_KEY_V, GLFW_KEY_W, GLFW_KEY_X,
    GLFW_KEY_Y, GLFW_KEY_Z, GLFW_MOUSE_BUTTON_LEFT, GLFW_MOUSE_BUTTON_RIGHT,
};
use thk_launcher::{MobileInputEvent, MobileSessionHandle};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum StickyModState {
    #[default]
    Off,
    OneShot,
    Locked,
}

impl StickyModState {
    fn is_active(self) -> bool {
        self != Self::Off
    }

    fn cycle(self) -> Self {
        match self {
            Self::Off => Self::OneShot,
            Self::OneShot => Self::Locked,
            Self::Locked => Self::Off,
        }
    }

    fn consume_oneshot(&mut self) {
        if *self == Self::OneShot {
            *self = Self::Off;
        }
    }
}

#[derive(Debug, Clone)]
enum TouchRole {
    Control {
        button_idx: usize,
        last_pos: Pos2,
        started_in_dpad_center: bool,
    },
    GuiDirectTouch {
        start_pos: Pos2,
        last_pos: Pos2,
        started_at: Instant,
        dragging_left: bool,
        holding_right: bool,
    },
    Trackpad {
        start_pos: Pos2,
        last_pos: Pos2,
        started_at: Instant,
        hold_triggered: bool,
        holding_left_break: bool,
    },
}

pub struct MobileGameUiState {
    pub screen_open: bool,
    pub hub_visible_over_game: bool,
    pub controls_hidden: bool,
    pub edit_mode: bool,
    pub editor_toolbar_bottom: bool,
    pub selected_btn_idx: Option<usize>,
    pub virtual_mouse_forced: bool,
    pub cursor_norm: (f32, f32),
    pub camera_accum_px: (f32, f32),
    pub mouse_drag_lock: bool,
    pub chat_bar_open: bool,
    pub chat_bar_just_opened: bool,
    pub chat_send_enter: bool,
    pub chat_draft: String,
    pub virtual_keyboard_open: bool,
    pub kb_fn_layer: bool,
    kb_shift: StickyModState,
    kb_ctrl: StickyModState,
    kb_alt: StickyModState,
    pub inline_log_open: bool,
    pub floating_menu_pos: Option<Pos2>,
    pub floating_menu_expanded: bool,
    active_touches: HashMap<u64, TouchRole>,
    pointer_fallback_active: bool,
    prev_is_grabbing: Option<bool>,
    prev_held_keys: HashSet<i32>,
    prev_held_mouse: HashSet<i32>,
    joystick_knob_offset: (f32, f32),
    toggled_button_ids: HashSet<String>,
    crouch_toggled: bool,
    crouch_touch_latch: bool,
    toggle_press_latches: HashSet<String>,
    pending_release_keys: Vec<i32>,
    pending_release_mouse: Vec<i32>,
    last_sent_window_size: (u32, u32),
}

impl Default for MobileGameUiState {
    fn default() -> Self {
        Self {
            screen_open: false,
            hub_visible_over_game: false,
            controls_hidden: false,
            edit_mode: false,
            editor_toolbar_bottom: false,
            selected_btn_idx: None,
            virtual_mouse_forced: false,
            cursor_norm: (0.5, 0.5),
            camera_accum_px: (640.0, 360.0),
            mouse_drag_lock: false,
            chat_bar_open: false,
            chat_bar_just_opened: false,
            chat_send_enter: true,
            chat_draft: String::new(),
            virtual_keyboard_open: false,
            kb_fn_layer: false,
            kb_shift: StickyModState::Off,
            kb_ctrl: StickyModState::Off,
            kb_alt: StickyModState::Off,
            inline_log_open: false,
            floating_menu_pos: None,
            floating_menu_expanded: false,
            active_touches: HashMap::new(),
            pointer_fallback_active: false,
            prev_is_grabbing: None,
            prev_held_keys: HashSet::new(),
            prev_held_mouse: HashSet::new(),
            joystick_knob_offset: (0.0, 0.0),
            toggled_button_ids: HashSet::new(),
            crouch_toggled: false,
            crouch_touch_latch: false,
            toggle_press_latches: HashSet::new(),
            pending_release_keys: Vec::new(),
            pending_release_mouse: Vec::new(),
            last_sent_window_size: (0, 0),
        }
    }
}

impl MobileGameUiState {
    pub fn reset_transient_inputs(&mut self, session: Option<&MobileSessionHandle>) {
        if let Some(sess) = session {
            for &k in &self.prev_held_keys {
                sess.send(MobileInputEvent::Key {
                    keycode: k,
                    down: false,
                });
            }
            for &m in &self.prev_held_mouse {
                sess.send(MobileInputEvent::MouseButton {
                    button: m,
                    down: false,
                });
            }
        }
        self.active_touches.clear();
        self.pointer_fallback_active = false;
        self.prev_held_keys.clear();
        self.prev_held_mouse.clear();
        self.joystick_knob_offset = (0.0, 0.0);
        self.toggled_button_ids.clear();
        self.crouch_toggled = false;
        self.crouch_touch_latch = false;
        self.toggle_press_latches.clear();
        self.mouse_drag_lock = false;
        self.kb_shift = StickyModState::Off;
        self.kb_ctrl = StickyModState::Off;
        self.kb_alt = StickyModState::Off;
    }
}

fn dpad_swaps_jump_and_sneak(layout: &MobileControlLayout) -> bool {
    layout.swap_jump_sneak && !layout.buttons.iter().any(|b| b.id == "sneak")
}

fn portrait_builtin_rect(
    btn: &MobileControlButton,
    layout: Option<&MobileControlLayout>,
    canvas: Rect,
) -> Option<Rect> {
    if canvas.height() <= canvas.width() * 1.05 {
        return None;
    }
    let scale = btn.scale.clamp(0.5, 2.2);
    let top_ids = [
        "pause_esc",
        "open_chat",
        "camera_f5",
        "virtual_kb",
        "system_ime",
        "debug_f3",
        "player_tab",
        "virtual_mouse",
    ];
    if let Some(idx) = top_ids.iter().position(|&id| id == btn.id) {
        let row = idx / 4;
        let col = idx % 4;
        let start_x = canvas.left() + FLOATING_ORB_DIAMETER + 18.0;
        let avail_w = (canvas.right() - 8.0 - start_x).max(160.0);
        let gap = 5.0;
        let cell_w = ((avail_w - 3.0 * gap) / 4.0).clamp(38.0, 74.0);
        let w = (cell_w * scale.min(1.15)).min(cell_w);
        let h = (30.0 * scale.min(1.2)).clamp(24.0, 36.0);
        let cx = start_x + (col as f32) * (cell_w + gap) + cell_w * 0.5;
        let cy = canvas.top() + 20.0 + (row as f32) * 35.0;
        return Some(Rect::from_center_size(pos2(cx, cy), vec2(w, h)));
    }

    let hotbar_slot = btn
        .id
        .strip_prefix("hotbar_")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| (1..=9).contains(&n))
        .map(|n| n - 1)
        .or_else(|| (btn.id == "inventory").then_some(9));
    if let Some(slot) = hotbar_slot {
        let margin_x = 8.0;
        let avail_w = (canvas.width() - margin_x * 2.0).max(200.0);
        let gap = 2.0;
        let slot_w = ((avail_w - 9.0 * gap) / 10.0).clamp(22.0, 38.0);
        let w = (slot_w * scale.min(1.05)).min(slot_w);
        let h = (32.0 * scale.min(1.15)).clamp(24.0, 36.0);
        let cx = canvas.left() + margin_x + (slot as f32) * (slot_w + gap) + slot_w * 0.5;
        let cy = canvas.bottom() - h * 0.5 - 10.0;
        return Some(Rect::from_center_size(pos2(cx, cy), vec2(w, h)));
    }

    let hotbar_top = canvas.bottom() - 52.0;
    let dpad_sz = (134.0 * scale).clamp(96.0, (canvas.width() * 0.36).max(96.0));
    let swap_pair =
        layout.is_some_and(|l| l.swap_jump_sneak && l.buttons.iter().any(|b| b.id == "sneak"));
    let effective_id = if swap_pair {
        match btn.id.as_str() {
            "jump" => "sneak",
            "sneak" => "jump",
            other => other,
        }
    } else {
        btn.id.as_str()
    };
    match effective_id {
        "bedrock_dpad" => Some(Rect::from_center_size(
            pos2(
                canvas.left() + dpad_sz * 0.5 + 10.0,
                hotbar_top - dpad_sz * 0.5 - 14.0,
            ),
            vec2(dpad_sz, dpad_sz),
        )),
        "sprint" => {
            let sz = (44.0 * scale).clamp(34.0, 56.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.left() + 12.0 + sz * 0.5,
                    hotbar_top - dpad_sz - sz * 0.5 - 24.0,
                ),
                vec2(sz, sz),
            ))
        }
        "drop" => {
            let sz = (42.0 * scale).clamp(34.0, 54.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.left() + 12.0 + sz * 1.5 + 12.0,
                    hotbar_top - dpad_sz - sz * 0.5 - 24.0,
                ),
                vec2(sz, sz),
            ))
        }
        "jump" => {
            let sz = (58.0 * scale).clamp(42.0, 72.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.right() - sz * 0.5 - 12.0,
                    hotbar_top - sz * 0.5 - 14.0,
                ),
                vec2(sz, sz),
            ))
        }
        "sneak" => {
            let sz = (48.0 * scale).clamp(38.0, 62.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.right() - sz * 0.5 - 16.0,
                    hotbar_top - sz * 0.5 - 88.0,
                ),
                vec2(sz, sz),
            ))
        }
        "attack" => {
            let sz = (54.0 * scale).clamp(40.0, 68.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.right() - sz * 0.5 - 86.0,
                    hotbar_top - sz * 0.5 - 20.0,
                ),
                vec2(sz, sz),
            ))
        }
        "use_item" => {
            let sz = (54.0 * scale).clamp(40.0, 68.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.right() - sz * 0.5 - 86.0,
                    hotbar_top - sz * 0.5 - 90.0,
                ),
                vec2(sz, sz),
            ))
        }
        "offhand" => {
            let sz = (42.0 * scale).clamp(34.0, 54.0);
            Some(Rect::from_center_size(
                pos2(
                    canvas.right() - sz * 0.5 - 92.0,
                    hotbar_top - sz * 0.5 - 158.0,
                ),
                vec2(sz, sz),
            ))
        }
        _ => None,
    }
}

fn button_rect_for_layout(
    btn: &MobileControlButton,
    layout: Option<&MobileControlLayout>,
    canvas: Rect,
) -> Rect {
    if let Some(rect) = portrait_builtin_rect(btn, layout, canvas) {
        return clamp_rect_inside_canvas(rect, canvas);
    }
    button_rect_raw_on_canvas(btn, canvas)
}

#[cfg(all(test, target_os = "windows"))]
pub(crate) fn button_rect_on_canvas(btn: &MobileControlButton, canvas: Rect) -> Rect {
    button_rect_for_layout(btn, None, canvas)
}

fn button_rect_raw_on_canvas(btn: &MobileControlButton, canvas: Rect) -> Rect {
    let narrow_scale = (canvas.width() / 720.0).clamp(0.72, 1.0);
    let w =
        (btn.width_dp * btn.scale * narrow_scale).clamp(22.0, (canvas.width() * 0.62).max(24.0));
    let h =
        (btn.height_dp * btn.scale * narrow_scale).clamp(22.0, (canvas.height() * 0.62).max(24.0));
    let raw_cx = canvas.left() + btn.x_norm.clamp(0.0, 1.0) * canvas.width();
    let raw_cy = canvas.top() + btn.y_norm.clamp(0.0, 1.0) * canvas.height();
    clamp_rect_inside_canvas(
        Rect::from_center_size(pos2(raw_cx, raw_cy), vec2(w, h)),
        canvas,
    )
}

fn clamp_rect_inside_canvas(rect: Rect, canvas: Rect) -> Rect {
    let w = rect.width();
    let h = rect.height();
    let edge_pad = 4.0;
    let min_cx = canvas.left() + w * 0.5 + edge_pad;
    let max_cx = (canvas.right() - w * 0.5 - edge_pad).max(min_cx);
    let min_cy = canvas.top() + h * 0.5 + edge_pad;
    let max_cy = (canvas.bottom() - h * 0.5 - edge_pad).max(min_cy);
    let c = rect.center();
    Rect::from_center_size(
        pos2(c.x.clamp(min_cx, max_cx), c.y.clamp(min_cy, max_cy)),
        vec2(w, h),
    )
}

fn hit_test_control(
    pos: Pos2,
    layout: &MobileControlLayout,
    canvas: Rect,
    in_gui: bool,
) -> Option<usize> {
    for (idx, btn) in layout.buttons.iter().enumerate().rev() {
        if !btn.is_visible_for_mode(in_gui) {
            continue;
        }
        let rect = button_rect_for_layout(btn, Some(layout), canvas);
        match btn.shape {
            ControlShape::Round | ControlShape::Joystick => {
                let radius = rect.width().min(rect.height()) * 0.54;
                if rect.center().distance(pos) <= radius {
                    return Some(idx);
                }
            }
            ControlShape::Rect | ControlShape::Dpad => {
                if rect.expand(3.0).contains(pos) {
                    return Some(idx);
                }
            }
        }
    }
    None
}

fn dpad_cell_clamped(pos: Pos2, dpad_rect: Rect) -> (usize, usize) {
    let rel_x = ((pos.x - dpad_rect.left()) / dpad_rect.width().max(1.0)).clamp(0.0, 0.999);
    let rel_y = ((pos.y - dpad_rect.top()) / dpad_rect.height().max(1.0)).clamp(0.0, 0.999);
    let col = ((rel_x * 3.0) as usize).min(2);
    let row = ((rel_y * 3.0) as usize).min(2);
    (row, col)
}

fn virtual_keyboard_rect(canvas: Rect) -> Rect {
    let w = (canvas.width() - 12.0).clamp(240.0_f32.min(canvas.width()), 780.0);
    let h = (canvas.height() * 0.42).clamp(168.0, 246.0);
    let x = canvas.center().x - w * 0.5;
    let y = (canvas.bottom() - h - 4.0).max(canvas.top() + 4.0);
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

pub fn render_mobile_game_screen(app: &mut LauncherAppState, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let active_session = app.instance_supervisor.active_mobile_session();
    let session_handle = active_session.as_ref().map(|(_, s)| s.clone());
    let game_running = session_handle.is_some();

    let central_frame = if game_running {
        Frame::NONE
    } else if ui.visuals().dark_mode {
        Frame::NONE.fill(Color32::from_rgb(11, 15, 24))
    } else {
        Frame::NONE.fill(BG_SKY_LIGHT)
    };

    egui::CentralPanel::default()
        .frame(central_frame)
        .show(ui, |ui| {
            let full_canvas = ui.max_rect();
            let canvas = crate::views::apply_safe_area_to_rect(
                full_canvas,
                crate::views::current_safe_area_insets(&ctx),
            );
            let ppp = ctx.pixels_per_point().max(1.0);
            let scale_pct = thk_core::models::sanitize_mobile_render_scale_pct(
                app.settings.mobile_render_scale_pct,
            );
            let target_fb_w =
                (((full_canvas.width() * ppp) as u32 * scale_pct / 100).max(320)) & !1;
            let target_fb_h =
                (((full_canvas.height() * ppp) as u32 * scale_pct / 100).max(240)) & !1;

            if let Some(ref sess) = session_handle {
                if app.mobile_game.last_sent_window_size != (target_fb_w, target_fb_h) {
                    app.mobile_game.last_sent_window_size = (target_fb_w, target_fb_h);
                    sess.send(MobileInputEvent::WindowSize {
                        width: target_fb_w,
                        height: target_fb_h,
                    });
                }
            }

            flush_pending_pulse_releases(&mut app.mobile_game, session_handle.as_ref());

            if !game_running {
                paint_preview_backdrop(app, ui, full_canvas, canvas);
            }

            let is_grabbing = session_handle
                .as_ref()
                .is_some_and(MobileSessionHandle::is_grabbing);
            let fb_size = (target_fb_w.max(1) as f32, target_fb_h.max(1) as f32);

            if app.mobile_game.prev_is_grabbing != Some(is_grabbing) {
                let prev = app.mobile_game.prev_is_grabbing;
                app.mobile_game.prev_is_grabbing = Some(is_grabbing);
                if prev == Some(true) && !is_grabbing {
                    app.mobile_game
                        .reset_transient_inputs(session_handle.as_ref());
                } else if prev == Some(false) && is_grabbing {
                    app.mobile_game.mouse_drag_lock = false;
                    app.mobile_game.virtual_keyboard_open = false;
                    app.mobile_game.chat_bar_open = false;
                    app.mobile_game.camera_accum_px = (
                        app.mobile_game.cursor_norm.0 * fb_size.0,
                        app.mobile_game.cursor_norm.1 * fb_size.1,
                    );
                }
            }

            let in_gui = session_handle.as_ref().is_some_and(|s| !s.is_grabbing());
            let direct_touch_active = !app.mobile_game.edit_mode
                && in_gui
                && !app.mobile_game.virtual_mouse_forced
                && app.mobile_controls.direct_touch_gui;
            let virtual_mouse_active = !app.mobile_game.edit_mode
                && ((in_gui && !direct_touch_active) || app.mobile_game.virtual_mouse_forced);

            let mut reserved_rects = Vec::with_capacity(6);
            if app.mobile_game.edit_mode {
                let bar_h = 88.0;
                let bar_y = if app.mobile_game.editor_toolbar_bottom {
                    (canvas.bottom() - bar_h).max(canvas.top())
                } else {
                    canvas.top()
                };
                reserved_rects.push(Rect::from_min_size(
                    pos2(canvas.left(), bar_y),
                    vec2(canvas.width(), bar_h),
                ));
            }
            if app.mobile_game.chat_bar_open {
                let chat_x = if canvas.width() < 520.0 {
                    canvas.left() + 8.0
                } else {
                    canvas.left() + canvas.width() * 0.16
                };
                let chat_w = if canvas.width() < 520.0 {
                    (canvas.width() - 16.0).max(120.0)
                } else {
                    canvas.width() * 0.68
                };
                let chat_rect =
                    Rect::from_min_size(pos2(chat_x, canvas.top() + 44.0), vec2(chat_w, 54.0));
                reserved_rects.push(chat_rect);
            }
            if virtual_mouse_active && !app.mobile_game.controls_hidden {
                let dock_rect = virtual_mouse_dock_rect(canvas);
                reserved_rects.push(dock_rect);
            }
            if app.mobile_game.virtual_keyboard_open && !app.mobile_game.edit_mode {
                reserved_rects.push(virtual_keyboard_rect(canvas));
            }

            if app.mobile_game.edit_mode {
                render_edit_mode_canvas(app, ui, canvas);
            } else {
                process_live_touch_and_controls(
                    app,
                    ui,
                    canvas,
                    &reserved_rects,
                    session_handle.as_ref(),
                    in_gui,
                    virtual_mouse_active,
                    direct_touch_active,
                    fb_size,
                );
            }

            if virtual_mouse_active {
                paint_virtual_mouse_cursor(ui, full_canvas, app.mobile_game.cursor_norm);
                if !app.mobile_game.controls_hidden {
                    render_virtual_mouse_dock(app, &ctx, canvas, session_handle.as_ref(), fb_size);
                }
            }

            if app.mobile_game.virtual_keyboard_open && !app.mobile_game.edit_mode {
                render_virtual_keyboard_panel(app, &ctx, canvas, session_handle.as_ref());
            }

            if app.mobile_game.chat_bar_open {
                render_inline_chat_bar(app, &ctx, canvas, session_handle.as_ref());
            }

            if app.mobile_game.inline_log_open {
                render_inline_log_overlay(app, &ctx, canvas);
            }
        });

    if !app.has_open_modal() {
        render_mobile_floating_menu(app, &ctx);
    }

    let need_active_repaint = if cfg!(target_os = "android") {
        app.mobile_game.edit_mode || app.mobile_game.inline_log_open
    } else {
        game_running
    };
    if need_active_repaint {
        ctx.request_repaint();
    }
}

fn flush_pending_pulse_releases(
    state: &mut MobileGameUiState,
    session: Option<&MobileSessionHandle>,
) {
    if let Some(sess) = session {
        for keycode in state.pending_release_keys.drain(..) {
            sess.send(MobileInputEvent::Key {
                keycode,
                down: false,
            });
        }
        for button in state.pending_release_mouse.drain(..) {
            sess.send(MobileInputEvent::MouseButton {
                button,
                down: false,
            });
        }
    } else {
        state.pending_release_keys.clear();
        state.pending_release_mouse.clear();
    }
}

fn paint_preview_backdrop(
    app: &mut LauncherAppState,
    ui: &mut egui::Ui,
    full_canvas: Rect,
    safe_canvas: Rect,
) {
    let dark = ui.visuals().dark_mode;
    let painter = ui.painter();
    let grid_stroke = if dark {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(45, 212, 191, 22))
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 130, 246, 36))
    };
    let step = 48.0;
    let mut x = full_canvas.left();
    while x <= full_canvas.right() {
        painter.line_segment(
            [pos2(x, full_canvas.top()), pos2(x, full_canvas.bottom())],
            grid_stroke,
        );
        x += step;
    }
    let mut y = full_canvas.top();
    while y <= full_canvas.bottom() {
        painter.line_segment(
            [pos2(full_canvas.left(), y), pos2(full_canvas.right(), y)],
            grid_stroke,
        );
        y += step;
    }

    let center = safe_canvas.center();
    let cross_col = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 110)
    } else {
        Color32::from_rgba_unmultiplied(27, 40, 56, 135)
    };
    painter.line_segment(
        [
            pos2(center.x - 9.0, center.y),
            pos2(center.x + 9.0, center.y),
        ],
        Stroke::new(1.6, cross_col),
    );
    painter.line_segment(
        [
            pos2(center.x, center.y - 9.0),
            pos2(center.x, center.y + 9.0),
        ],
        Stroke::new(1.6, cross_col),
    );

    if !app.mobile_game.edit_mode {
        let is_portrait = safe_canvas.height() > safe_canvas.width() * 1.05;
        let has_progress = app.active_progress.is_some();
        let max_bw = (safe_canvas.width() - 16.0).max(116.0);
        let banner_w = (safe_canvas.width() * 0.88)
            .min(max_bw)
            .clamp(250.0_f32.min(max_bw), 520.0_f32.min(max_bw));
        let target_bh = if has_progress { 88.0_f32 } else { 68.0_f32 };
        let banner_h = target_bh.min((safe_canvas.height() - 48.0).max(58.0));
        let top_clearance = if is_portrait { 78.0 } else { 44.0 };
        let min_cy = safe_canvas.top() + banner_h * 0.5 + top_clearance;
        let max_cy = (safe_canvas.bottom() - banner_h * 0.5 - 8.0).max(min_cy);
        let preferred_cy = safe_canvas.top() + if is_portrait { 120.0 } else { 90.0 };
        let banner_cy = preferred_cy.clamp(min_cy, max_cy);
        let banner_rect = Rect::from_center_size(
            pos2(safe_canvas.center().x, banner_cy),
            vec2(banner_w, banner_h),
        );
        let (banner_fill, banner_stroke, title_col, sub_col) = if dark {
            (
                Color32::from_rgba_unmultiplied(15, 23, 38, 222),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(16, 185, 129, 130)),
                Color32::WHITE,
                Color32::from_rgb(176, 192, 214),
            )
        } else {
            (
                BG_CARD_LIGHT,
                Stroke::new(1.6, BORDER_DARK_CONTOUR),
                TEXT_INK_LIGHT,
                TEXT_MUTED_LIGHT,
            )
        };
        painter.rect(
            banner_rect,
            CornerRadius::same(12),
            banner_fill,
            banner_stroke,
            StrokeKind::Inside,
        );

        let banner_painter = painter.with_clip_rect(
            ui.clip_rect()
                .intersect(banner_rect.shrink2(vec2(6.0, 2.0))),
        );
        let prof_name = app
            .selected_profile()
            .map(|p| format!("{} ({})", p.name, p.game_version))
            .unwrap_or_else(|| {
                app.i18n
                    .tr("Chưa chọn Profile", "No Profile Selected")
                    .to_string()
            });
        banner_painter.text(
            pos2(banner_rect.center().x, banner_rect.top() + 18.0),
            Align2::CENTER_CENTER,
            format!(
                "{}: {prof_name}",
                app.i18n.tr("Màn hình Run Game", "Mobile Game Screen")
            ),
            FontId::proportional(14.0),
            title_col,
        );

        if let Some(ref p) = app.active_progress {
            banner_painter.text(
                pos2(banner_rect.center().x, banner_rect.top() + 39.0),
                Align2::CENTER_CENTER,
                format!("{} ({:.0}%)", p.message, p.percent),
                FontId::proportional(11.5),
                sub_col,
            );
        }

        let btn_w = 168.0_f32.min((banner_w - 16.0).max(96.0));
        let btn_rect = Rect::from_center_size(
            pos2(banner_rect.center().x, banner_rect.bottom() - 16.0),
            vec2(btn_w, 26.0),
        );
        let btn_resp = ui.interact(
            btn_rect,
            ui.make_persistent_id("mobile_preview_launch_btn"),
            Sense::click(),
        );
        let btn_fill = if btn_resp.hovered() {
            Color32::from_rgb(34, 211, 102)
        } else {
            ACCENT_EMERALD
        };
        painter.rect(
            btn_rect,
            CornerRadius::same(7),
            btn_fill,
            Stroke::new(1.2, BORDER_DARK_CONTOUR),
            StrokeKind::Inside,
        );
        let btn_painter =
            painter.with_clip_rect(ui.clip_rect().intersect(btn_rect.shrink2(vec2(4.0, 1.0))));
        btn_painter.text(
            btn_rect.center(),
            Align2::CENTER_CENTER,
            app.i18n.tr("Chạy Game Ngay", "Launch Game Now"),
            FontId::proportional(12.5),
            Color32::WHITE,
        );
        if btn_resp.clicked() {
            app.click_sfx();
            app.launch_selected_profile(None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_live_touch_and_controls(
    app: &mut LauncherAppState,
    ui: &mut egui::Ui,
    canvas: Rect,
    reserved_rects: &[Rect],
    session: Option<&MobileSessionHandle>,
    in_gui: bool,
    virtual_mouse_active: bool,
    direct_touch_active: bool,
    fb_size: (f32, f32),
) {
    let menu_rect_guard = floating_menu_hit_rect(&app.mobile_game, canvas);
    let controls_visible = !app.mobile_game.controls_hidden;
    let sensitivity = app.mobile_controls.mouse_sensitivity.clamp(0.25, 4.0);

    let mut touch_events = Vec::new();
    let mut primary_down = false;
    let mut primary_pressed = false;
    let mut primary_released = false;
    let mut primary_pos = None;

    ui.ctx().input(|i| {
        for ev in &i.events {
            if let egui::Event::Touch { id, phase, pos, .. } = ev {
                touch_events.push((id.0, *phase, *pos));
            }
        }
        primary_down = i.pointer.primary_down();
        primary_pressed = i.pointer.primary_pressed();
        primary_released = i.pointer.primary_released();
        primary_pos = i.pointer.interact_pos();
    });

    let synthetic_mouse_id: u64 = u64::MAX - 7;
    if touch_events.is_empty() {
        if let Some(pos) = primary_pos {
            if primary_pressed {
                app.mobile_game.pointer_fallback_active = true;
                touch_events.push((synthetic_mouse_id, TouchPhase::Start, pos));
            } else if primary_down && app.mobile_game.pointer_fallback_active {
                touch_events.push((synthetic_mouse_id, TouchPhase::Move, pos));
            }
        }
        if primary_released && app.mobile_game.pointer_fallback_active {
            app.mobile_game.pointer_fallback_active = false;
            let release_pos = primary_pos.unwrap_or(canvas.center());
            touch_events.push((synthetic_mouse_id, TouchPhase::End, release_pos));
        }
    }

    let mut tap_left_click = false;
    let mut tap_right_click = false;

    for (tid, phase, pos) in touch_events {
        match phase {
            TouchPhase::Start => {
                if menu_rect_guard.contains(pos) || reserved_rects.iter().any(|r| r.contains(pos)) {
                    continue;
                }
                if controls_visible {
                    if let Some(hit_idx) =
                        hit_test_control(pos, &app.mobile_controls, canvas, in_gui)
                    {
                        let started_in_dpad_center = app
                            .mobile_controls
                            .buttons
                            .get(hit_idx)
                            .filter(|b| b.shape == ControlShape::Dpad)
                            .is_some_and(|b| {
                                dpad_cell_clamped(
                                    pos,
                                    button_rect_for_layout(b, Some(&app.mobile_controls), canvas),
                                ) == (1, 1)
                            });
                        app.mobile_game.active_touches.insert(
                            tid,
                            TouchRole::Control {
                                button_idx: hit_idx,
                                last_pos: pos,
                                started_in_dpad_center,
                            },
                        );
                        continue;
                    }
                }
                if direct_touch_active {
                    let nx = ((pos.x - canvas.left()) / canvas.width().max(1.0)).clamp(0.0, 1.0);
                    let ny = ((pos.y - canvas.top()) / canvas.height().max(1.0)).clamp(0.0, 1.0);
                    app.mobile_game.cursor_norm = (nx, ny);
                    if let Some(sess) = session {
                        sess.send(MobileInputEvent::CursorPos {
                            x: nx * fb_size.0,
                            y: ny * fb_size.1,
                        });
                    }
                    app.mobile_game.active_touches.insert(
                        tid,
                        TouchRole::GuiDirectTouch {
                            start_pos: pos,
                            last_pos: pos,
                            started_at: Instant::now(),
                            dragging_left: false,
                            holding_right: false,
                        },
                    );
                } else {
                    app.mobile_game.active_touches.insert(
                        tid,
                        TouchRole::Trackpad {
                            start_pos: pos,
                            last_pos: pos,
                            started_at: Instant::now(),
                            hold_triggered: false,
                            holding_left_break: false,
                        },
                    );
                }
            }
            TouchPhase::Move => {
                if let Some(role) = app.mobile_game.active_touches.get_mut(&tid) {
                    match role {
                        TouchRole::Control {
                            button_idx,
                            last_pos,
                            ..
                        } => {
                            *last_pos = pos;
                            let is_movement_pad = app
                                .mobile_controls
                                .buttons
                                .get(*button_idx)
                                .is_some_and(|b| {
                                    matches!(b.shape, ControlShape::Dpad | ControlShape::Joystick)
                                });
                            if !is_movement_pad {
                                if let Some(new_idx) =
                                    hit_test_control(pos, &app.mobile_controls, canvas, in_gui)
                                {
                                    *button_idx = new_idx;
                                }
                            }
                        }
                        TouchRole::GuiDirectTouch {
                            start_pos,
                            last_pos,
                            dragging_left,
                            holding_right,
                            ..
                        } => {
                            *last_pos = pos;
                            let nx =
                                ((pos.x - canvas.left()) / canvas.width().max(1.0)).clamp(0.0, 1.0);
                            let ny =
                                ((pos.y - canvas.top()) / canvas.height().max(1.0)).clamp(0.0, 1.0);
                            app.mobile_game.cursor_norm = (nx, ny);
                            if !*dragging_left && !*holding_right && start_pos.distance(pos) > 10.0
                            {
                                *dragging_left = true;
                            }
                            if let Some(sess) = session {
                                sess.send(MobileInputEvent::CursorPos {
                                    x: nx * fb_size.0,
                                    y: ny * fb_size.1,
                                });
                            }
                        }
                        TouchRole::Trackpad { last_pos, .. } => {
                            let delta = pos - *last_pos;
                            *last_pos = pos;
                            if delta.length_sq() > 0.01 {
                                if virtual_mouse_active {
                                    let nx = (app.mobile_game.cursor_norm.0
                                        + (delta.x / canvas.width().max(1.0)) * sensitivity)
                                        .clamp(0.0, 1.0);
                                    let ny = (app.mobile_game.cursor_norm.1
                                        + (delta.y / canvas.height().max(1.0)) * sensitivity)
                                        .clamp(0.0, 1.0);
                                    app.mobile_game.cursor_norm = (nx, ny);
                                    if let Some(sess) = session {
                                        sess.send(MobileInputEvent::CursorPos {
                                            x: nx * fb_size.0,
                                            y: ny * fb_size.1,
                                        });
                                    }
                                } else {
                                    let scale_x =
                                        (fb_size.0 / canvas.width().max(1.0)) * sensitivity;
                                    let scale_y =
                                        (fb_size.1 / canvas.height().max(1.0)) * sensitivity;
                                    app.mobile_game.camera_accum_px.0 += delta.x * scale_x;
                                    app.mobile_game.camera_accum_px.1 += delta.y * scale_y;
                                    if let Some(sess) = session {
                                        sess.send(MobileInputEvent::CursorPos {
                                            x: app.mobile_game.camera_accum_px.0,
                                            y: app.mobile_game.camera_accum_px.1,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                match app.mobile_game.active_touches.remove(&tid) {
                    Some(TouchRole::GuiDirectTouch {
                        start_pos,
                        started_at,
                        dragging_left,
                        holding_right,
                        ..
                    }) => {
                        if phase == TouchPhase::End
                            && !dragging_left
                            && !holding_right
                            && start_pos.distance(pos) <= 14.0
                            && started_at.elapsed().as_millis() <= 240
                        {
                            let nx =
                                ((pos.x - canvas.left()) / canvas.width().max(1.0)).clamp(0.0, 1.0);
                            let ny =
                                ((pos.y - canvas.top()) / canvas.height().max(1.0)).clamp(0.0, 1.0);
                            app.mobile_game.cursor_norm = (nx, ny);
                            if let Some(sess) = session {
                                sess.send(MobileInputEvent::CursorPos {
                                    x: nx * fb_size.0,
                                    y: ny * fb_size.1,
                                });
                            }
                            tap_left_click = true;
                        }
                    }
                    Some(TouchRole::Trackpad {
                        start_pos,
                        started_at,
                        hold_triggered,
                        ..
                    }) => {
                        let travel = start_pos.distance(pos);
                        let elapsed_ms = started_at.elapsed().as_millis();
                        if phase == TouchPhase::End
                            && !hold_triggered
                            && travel <= 10.0
                            && elapsed_ms <= 220
                        {
                            if virtual_mouse_active {
                                tap_left_click = true;
                            } else {
                                tap_right_click = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let mut trackpad_holding_left = false;
    let mut gui_holding_right = false;
    for role in app.mobile_game.active_touches.values_mut() {
        match role {
            TouchRole::GuiDirectTouch {
                start_pos,
                last_pos,
                started_at,
                dragging_left,
                holding_right,
            } => {
                if !*dragging_left
                    && !*holding_right
                    && start_pos.distance(*last_pos) <= 10.0
                    && started_at.elapsed().as_millis() >= 300
                {
                    *holding_right = true;
                }
                if *dragging_left {
                    trackpad_holding_left = true;
                }
                if *holding_right {
                    gui_holding_right = true;
                }
            }
            TouchRole::Trackpad {
                start_pos,
                last_pos,
                started_at,
                hold_triggered,
                holding_left_break,
            } => {
                if !*hold_triggered
                    && start_pos.distance(*last_pos) <= 10.0
                    && started_at.elapsed().as_millis() >= 300
                {
                    *hold_triggered = true;
                    if virtual_mouse_active {
                        tap_right_click = true;
                    } else {
                        *holding_left_break = true;
                    }
                }
                if *holding_left_break {
                    trackpad_holding_left = true;
                }
            }
            TouchRole::Control { .. } => {}
        }
    }

    let mut active_touch_positions_by_btn: HashMap<usize, Vec<(Pos2, bool)>> = HashMap::new();
    for role in app.mobile_game.active_touches.values() {
        if let TouchRole::Control {
            button_idx,
            last_pos,
            started_in_dpad_center,
        } = role
        {
            active_touch_positions_by_btn
                .entry(*button_idx)
                .or_default()
                .push((*last_pos, *started_in_dpad_center));
        }
    }

    let mut next_keys = HashSet::new();
    let mut next_mouse = HashSet::new();
    let mut active_dpad_cells = HashSet::new();
    let mut currently_touched_toggle_ids = HashSet::new();
    let mut currently_touched_action_ids = HashSet::new();
    let mut crouch_touched_now = false;
    let mut trigger_chat = false;
    let mut trigger_vmouse = false;
    let mut trigger_keyboard = false;
    let mut scroll_delta_y = 0.0_f64;
    app.mobile_game.joystick_knob_offset = (0.0, 0.0);

    let dpad_swaps = dpad_swaps_jump_and_sneak(&app.mobile_controls);
    if controls_visible {
        for (idx, btn) in app.mobile_controls.buttons.iter().enumerate() {
            if !btn.is_visible_for_mode(in_gui) {
                continue;
            }
            let rect = button_rect_for_layout(btn, Some(&app.mobile_controls), canvas);
            let touches = active_touch_positions_by_btn.get(&idx);
            let is_touched = touches.is_some_and(|v| !v.is_empty());

            if btn.shape == ControlShape::Dpad {
                if let Some(pts) = touches {
                    for &(pt, started_center) in pts {
                        let (r, c) = dpad_cell_clamped(pt, rect);
                        if (r, c) == (1, 1) && !started_center {
                            continue;
                        }
                        active_dpad_cells.insert((r, c));
                        match (r, c) {
                            (0, 0) => {
                                next_keys.insert(GLFW_KEY_W);
                                next_keys.insert(GLFW_KEY_A);
                            }
                            (0, 1) => {
                                next_keys.insert(GLFW_KEY_W);
                            }
                            (0, 2) => {
                                next_keys.insert(GLFW_KEY_W);
                                next_keys.insert(GLFW_KEY_D);
                            }
                            (1, 0) => {
                                next_keys.insert(GLFW_KEY_A);
                            }
                            (1, 1) => {
                                if dpad_swaps {
                                    next_keys.insert(GLFW_KEY_SPACE);
                                } else {
                                    crouch_touched_now = true;
                                }
                            }
                            (1, 2) => {
                                next_keys.insert(GLFW_KEY_D);
                            }
                            (2, 0) => {
                                next_keys.insert(GLFW_KEY_S);
                                next_keys.insert(GLFW_KEY_A);
                            }
                            (2, 1) => {
                                next_keys.insert(GLFW_KEY_S);
                            }
                            (2, 2) => {
                                next_keys.insert(GLFW_KEY_S);
                                next_keys.insert(GLFW_KEY_D);
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }

            if btn.id == "jump" && dpad_swaps {
                if is_touched {
                    crouch_touched_now = true;
                    currently_touched_action_ids.insert(btn.id.clone());
                }
                continue;
            }

            if btn.shape == ControlShape::Joystick {
                if let Some(pts) = touches {
                    if let Some(&(pt, _)) = pts.first() {
                        let center = rect.center();
                        let max_r = (rect.width().min(rect.height()) * 0.44).max(16.0);
                        let dx = pt.x - center.x;
                        let dy = pt.y - center.y;
                        let dist = (dx * dx + dy * dy).sqrt();
                        let (nx, ny) = if dist > 0.001 {
                            let clamped = dist.min(max_r);
                            (
                                (dx / dist) * (clamped / max_r),
                                (dy / dist) * (clamped / max_r),
                            )
                        } else {
                            (0.0, 0.0)
                        };
                        app.mobile_game.joystick_knob_offset = (nx, ny);
                        let deadzone = 0.22;
                        if ny < -deadzone {
                            next_keys.insert(GLFW_KEY_W);
                            if ny < -0.84 && nx.abs() < 0.45 {
                                next_keys.insert(GLFW_KEY_LEFT_CONTROL);
                            }
                        } else if ny > deadzone {
                            next_keys.insert(GLFW_KEY_S);
                        }
                        if nx < -deadzone {
                            next_keys.insert(GLFW_KEY_A);
                        } else if nx > deadzone {
                            next_keys.insert(GLFW_KEY_D);
                        }
                    }
                }
                continue;
            }

            let effective_active = if btn.toggle_mode {
                if is_touched {
                    currently_touched_toggle_ids.insert(btn.id.clone());
                    if !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        if !app.mobile_game.toggled_button_ids.remove(&btn.id) {
                            app.mobile_game.toggled_button_ids.insert(btn.id.clone());
                        }
                    }
                }
                app.mobile_game.toggled_button_ids.contains(&btn.id)
            } else {
                is_touched
            };

            if is_touched {
                currently_touched_action_ids.insert(btn.id.clone());
            }

            match btn.binding {
                ControlBinding::Key { primary, secondary } => {
                    if effective_active {
                        if primary > 0 {
                            next_keys.insert(primary);
                        }
                        if secondary > 0 {
                            next_keys.insert(secondary);
                        }
                    }
                }
                ControlBinding::MouseButton { button } => {
                    if effective_active {
                        next_mouse.insert(button);
                    }
                }
                ControlBinding::ScrollUp => {
                    if is_touched && !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        scroll_delta_y += 1.0;
                    }
                    if is_touched {
                        currently_touched_toggle_ids.insert(btn.id.clone());
                    }
                }
                ControlBinding::ScrollDown => {
                    if is_touched && !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        scroll_delta_y -= 1.0;
                    }
                    if is_touched {
                        currently_touched_toggle_ids.insert(btn.id.clone());
                    }
                }
                ControlBinding::OpenChat => {
                    if is_touched && !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        trigger_chat = true;
                    }
                    if is_touched {
                        currently_touched_toggle_ids.insert(btn.id.clone());
                    }
                }
                ControlBinding::ToggleVirtualMouse => {
                    if is_touched && !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        trigger_vmouse = true;
                    }
                    if is_touched {
                        currently_touched_toggle_ids.insert(btn.id.clone());
                    }
                }
                ControlBinding::ToggleKeyboard => {
                    if is_touched && !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        trigger_keyboard = true;
                    }
                    if is_touched {
                        currently_touched_toggle_ids.insert(btn.id.clone());
                    }
                }
                ControlBinding::OpenIme => {
                    if is_touched && !app.mobile_game.toggle_press_latches.contains(&btn.id) {
                        app.mobile_game.toggle_press_latches.insert(btn.id.clone());
                        trigger_chat = true;
                    }
                    if is_touched {
                        currently_touched_toggle_ids.insert(btn.id.clone());
                    }
                }
            }
        }
    }

    app.mobile_game
        .toggle_press_latches
        .retain(|id| currently_touched_toggle_ids.contains(id));

    if crouch_touched_now {
        if !app.mobile_game.crouch_touch_latch {
            app.mobile_game.crouch_touch_latch = true;
            app.mobile_game.crouch_toggled = !app.mobile_game.crouch_toggled;
        }
    } else {
        app.mobile_game.crouch_touch_latch = false;
    }
    if app.mobile_game.crouch_toggled {
        next_keys.insert(GLFW_KEY_LEFT_SHIFT);
    }

    if trackpad_holding_left || app.mobile_game.mouse_drag_lock {
        next_mouse.insert(GLFW_MOUSE_BUTTON_LEFT);
    }
    if gui_holding_right {
        next_mouse.insert(GLFW_MOUSE_BUTTON_RIGHT);
    }

    if trigger_chat {
        app.click_sfx();
        app.mobile_game.chat_bar_open = !app.mobile_game.chat_bar_open;
        if app.mobile_game.chat_bar_open {
            app.mobile_game.chat_bar_just_opened = true;
            if !in_gui {
                if let Some(sess) = session {
                    sess.send(MobileInputEvent::Key {
                        keycode: GLFW_KEY_T,
                        down: true,
                    });
                    app.mobile_game.pending_release_keys.push(GLFW_KEY_T);
                }
            }
        }
    }
    if trigger_vmouse {
        app.click_sfx();
        app.mobile_game.virtual_mouse_forced = !app.mobile_game.virtual_mouse_forced;
    }
    if trigger_keyboard {
        app.click_sfx();
        app.mobile_game.virtual_keyboard_open = !app.mobile_game.virtual_keyboard_open;
    }

    if let Some(sess) = session {
        for &old_k in &app.mobile_game.prev_held_keys {
            if !next_keys.contains(&old_k) {
                sess.send(MobileInputEvent::Key {
                    keycode: old_k,
                    down: false,
                });
            }
        }
        for &new_k in &next_keys {
            if !app.mobile_game.prev_held_keys.contains(&new_k) {
                sess.send(MobileInputEvent::Key {
                    keycode: new_k,
                    down: true,
                });
            }
        }

        for &old_m in &app.mobile_game.prev_held_mouse {
            if !next_mouse.contains(&old_m) {
                sess.send(MobileInputEvent::MouseButton {
                    button: old_m,
                    down: false,
                });
            }
        }
        for &new_m in &next_mouse {
            if !app.mobile_game.prev_held_mouse.contains(&new_m) {
                sess.send(MobileInputEvent::MouseButton {
                    button: new_m,
                    down: true,
                });
            }
        }

        if tap_left_click && !next_mouse.contains(&GLFW_MOUSE_BUTTON_LEFT) {
            sess.send(MobileInputEvent::MouseButton {
                button: GLFW_MOUSE_BUTTON_LEFT,
                down: true,
            });
            app.mobile_game
                .pending_release_mouse
                .push(GLFW_MOUSE_BUTTON_LEFT);
        }
        if tap_right_click && !next_mouse.contains(&GLFW_MOUSE_BUTTON_RIGHT) {
            sess.send(MobileInputEvent::MouseButton {
                button: GLFW_MOUSE_BUTTON_RIGHT,
                down: true,
            });
            app.mobile_game
                .pending_release_mouse
                .push(GLFW_MOUSE_BUTTON_RIGHT);
        }
        if scroll_delta_y.abs() > 0.01 {
            sess.send(MobileInputEvent::Scroll {
                dx: 0.0,
                dy: scroll_delta_y,
            });
        }
    }

    app.mobile_game.prev_held_keys = next_keys;
    app.mobile_game.prev_held_mouse = next_mouse;

    if controls_visible {
        let use_icons = app.mobile_controls.bedrock_icon_style;
        for btn in &app.mobile_controls.buttons {
            if !btn.is_visible_for_mode(in_gui) {
                continue;
            }
            let rect = button_rect_for_layout(btn, Some(&app.mobile_controls), canvas);
            if btn.shape == ControlShape::Dpad {
                paint_bedrock_dpad(
                    ui,
                    rect,
                    btn.opacity,
                    &active_dpad_cells,
                    app.mobile_game.crouch_toggled,
                    dpad_swaps,
                    false,
                );
            } else if btn.shape == ControlShape::Joystick {
                paint_virtual_joystick(
                    ui,
                    rect,
                    btn.opacity,
                    app.mobile_game.joystick_knob_offset,
                    false,
                );
            } else {
                let is_pressed = currently_touched_action_ids.contains(&btn.id);
                let is_toggled = app.mobile_game.toggled_button_ids.contains(&btn.id)
                    || (btn.id == "jump" && dpad_swaps && app.mobile_game.crouch_toggled)
                    || (matches!(btn.binding, ControlBinding::ToggleVirtualMouse)
                        && app.mobile_game.virtual_mouse_forced)
                    || (matches!(btn.binding, ControlBinding::ToggleKeyboard)
                        && app.mobile_game.virtual_keyboard_open)
                    || (matches!(
                        btn.binding,
                        ControlBinding::OpenChat | ControlBinding::OpenIme
                    ) && app.mobile_game.chat_bar_open);
                paint_bedrock_button(
                    ui, btn, rect, is_pressed, is_toggled, false, use_icons, dpad_swaps,
                );
            }
        }
    }
}

fn bedrock_egui_palette(
    opacity: f32,
    pressed: bool,
    toggled: bool,
) -> (Color32, Color32, Color32, Color32) {
    let alpha = (opacity.clamp(0.15, 1.0) * 255.0) as u8;
    if pressed {
        (
            Color32::from_rgba_unmultiplied(228, 234, 242, alpha.max(215)),
            Color32::from_rgba_unmultiplied(255, 255, 255, 248),
            Color32::from_rgba_unmultiplied(255, 255, 255, 120),
            Color32::from_rgba_unmultiplied(24, 28, 34, 248),
        )
    } else if toggled {
        (
            Color32::from_rgba_unmultiplied(236, 226, 194, alpha.max(205)),
            Color32::from_rgba_unmultiplied(253, 224, 71, 246),
            Color32::from_rgba_unmultiplied(255, 255, 255, 100),
            Color32::from_rgba_unmultiplied(28, 24, 16, 248),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(40, 44, 52, (alpha as f32 * 0.66) as u8),
            Color32::from_rgba_unmultiplied(224, 230, 238, (alpha as f32 * 0.84) as u8),
            Color32::from_rgba_unmultiplied(255, 255, 255, (alpha as f32 * 0.28) as u8),
            Color32::from_rgba_unmultiplied(244, 247, 250, 242),
        )
    }
}

fn paint_virtual_joystick(
    ui: &mut egui::Ui,
    rect: Rect,
    opacity: f32,
    knob_norm: (f32, f32),
    selected_in_editor: bool,
) {
    let painter = ui.painter();
    let alpha = (opacity.clamp(0.15, 1.0) * 255.0) as u8;
    let center = rect.center();
    let outer_r = (rect.width().min(rect.height()) * 0.48).max(20.0);
    let inner_r = (outer_r * 0.34).max(10.0);
    let active = knob_norm.0.abs() > 0.05 || knob_norm.1.abs() > 0.05;
    let sprint_zone = knob_norm.1 <= -0.84 && knob_norm.0.abs() <= 0.45;

    let outer_stroke = if selected_in_editor {
        Stroke::new(2.2, ACCENT_AMBER)
    } else if sprint_zone {
        Stroke::new(1.8, Color32::from_rgba_unmultiplied(253, 224, 71, 240))
    } else {
        Stroke::new(
            1.5,
            Color32::from_rgba_unmultiplied(226, 232, 240, (alpha as f32 * 0.78) as u8),
        )
    };
    painter.circle(
        center,
        outer_r,
        Color32::from_rgba_unmultiplied(36, 40, 46, (alpha as f32 * 0.44) as u8),
        outer_stroke,
    );
    painter.circle_stroke(
        center,
        (outer_r - 2.4).max(4.0),
        Stroke::new(
            0.9,
            Color32::from_rgba_unmultiplied(255, 255, 255, (alpha as f32 * 0.22) as u8),
        ),
    );
    let tick_r = outer_r * 0.78;
    let tick_col = Color32::from_rgba_unmultiplied(238, 242, 247, (alpha as f32 * 0.65) as u8);
    for (dx, dy) in [(0.0_f32, -1.0_f32), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
        let dir = vec2(dx, dy);
        let perp = vec2(-dy, dx);
        let c = center + dir * tick_r;
        let rad = outer_r * 0.09;
        let col = if dy < -0.5 && sprint_zone {
            Color32::from_rgba_unmultiplied(253, 224, 71, 245)
        } else {
            tick_col
        };
        painter.add(egui::Shape::convex_polygon(
            vec![
                c + dir * rad,
                c - dir * (rad * 0.65) + perp * (rad * 0.82),
                c - dir * (rad * 0.65) - perp * (rad * 0.82),
            ],
            col,
            Stroke::NONE,
        ));
    }

    let knob_center = pos2(
        center.x + knob_norm.0.clamp(-1.0, 1.0) * (outer_r - inner_r * 0.65),
        center.y + knob_norm.1.clamp(-1.0, 1.0) * (outer_r - inner_r * 0.65),
    );
    let (k_fill, k_stroke, _, _) = bedrock_egui_palette(opacity.max(0.84), active, sprint_zone);
    painter.circle(knob_center, inner_r, k_fill, Stroke::new(1.6, k_stroke));
    painter.circle_stroke(
        knob_center,
        inner_r * 0.62,
        Stroke::new(0.9, Color32::from_rgba_unmultiplied(255, 255, 255, 90)),
    );
}

fn paint_bedrock_dpad(
    ui: &mut egui::Ui,
    rect: Rect,
    opacity: f32,
    active_cells: &HashSet<(usize, usize)>,
    crouch_toggled: bool,
    dpad_swaps: bool,
    selected_in_editor: bool,
) {
    let painter = ui.painter();
    let cell_w = rect.width() / 3.0;
    let cell_h = rect.height() / 3.0;
    let gap = 1.6;
    let moving_forward = active_cells.contains(&(0, 1))
        || active_cells.contains(&(0, 0))
        || active_cells.contains(&(0, 2));

    for r in 0..3 {
        for c in 0..3 {
            let is_upper_diag = r == 0 && (c == 0 || c == 2);
            let is_lower_diag = r == 2 && (c == 0 || c == 2);
            if is_lower_diag {
                continue;
            }
            if is_upper_diag && !moving_forward && !selected_in_editor {
                continue;
            }
            let cell_rect = Rect::from_min_size(
                pos2(
                    rect.left() + (c as f32) * cell_w,
                    rect.top() + (r as f32) * cell_h,
                ),
                vec2(cell_w, cell_h),
            )
            .shrink(gap);

            let is_center = r == 1 && c == 1;
            let pressed = active_cells.contains(&(r, c));
            let toggled = is_center && !dpad_swaps && crouch_toggled;
            let eff_opacity = if is_upper_diag && !pressed {
                opacity * 0.60
            } else {
                opacity
            };
            let (fill, border_col, bevel_col, glyph_col) =
                bedrock_egui_palette(eff_opacity, pressed, toggled);

            painter.rect(
                cell_rect,
                CornerRadius::same(3),
                fill,
                Stroke::new(1.3, border_col),
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                cell_rect.shrink(1.6),
                CornerRadius::same(2),
                Stroke::new(0.85, bevel_col),
                StrokeKind::Inside,
            );
            if is_center {
                let icon = if dpad_swaps {
                    ControlIcon::Jump
                } else {
                    ControlIcon::Sneak
                };
                paint_bedrock_icon_egui(
                    painter,
                    icon,
                    cell_rect.center(),
                    cell_w.min(cell_h) * 0.68,
                    glyph_col,
                );
            } else {
                paint_dpad_cell_symbol(painter, cell_rect, r, c, glyph_col);
            }
        }
    }

    if selected_in_editor {
        painter.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(6),
            Stroke::new(2.2, ACCENT_AMBER),
            StrokeKind::Outside,
        );
    }
}

fn paint_dpad_cell_symbol(
    painter: &egui::Painter,
    cell: Rect,
    row: usize,
    col: usize,
    color: Color32,
) {
    let center = cell.center();
    let rad = (cell.width().min(cell.height()) * 0.22).clamp(4.0, 11.0);
    let dx = (col as f32) - 1.0;
    let dy = (row as f32) - 1.0;
    let dir = vec2(dx, dy).normalized();
    let perp = vec2(-dir.y, dir.x);
    let tip = center + dir * rad;
    let base_l = center - dir * (rad * 0.65) + perp * (rad * 0.82);
    let base_r = center - dir * (rad * 0.65) - perp * (rad * 0.82);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, base_l, base_r],
        color,
        Stroke::NONE,
    ));
}

fn paint_bedrock_icon_egui(
    painter: &egui::Painter,
    icon: ControlIcon,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let r = size * 0.5;
    let sw = (size * 0.095).clamp(1.6, 3.2);
    let st = Stroke::new(sw, color);
    match icon {
        ControlIcon::Jump => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x, center.y - r * 0.82),
                    pos2(center.x - r * 0.66, center.y - r * 0.04),
                    pos2(center.x + r * 0.66, center.y - r * 0.04),
                ],
                color,
                Stroke::NONE,
            ));
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(center.x, center.y + r * 0.24),
                    vec2(r * 0.44, r * 0.56),
                ),
                CornerRadius::same(1),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(center.x, center.y + r * 0.72),
                    vec2(r * 1.24, sw * 1.15),
                ),
                CornerRadius::same(1),
                color,
            );
        }
        ControlIcon::Sneak => {
            let d = r * 0.72;
            let p_top = pos2(center.x, center.y - d);
            let p_right = pos2(center.x + d, center.y);
            let p_bot = pos2(center.x, center.y + d);
            let p_left = pos2(center.x - d, center.y);
            painter.line_segment([p_top, p_right], st);
            painter.line_segment([p_right, p_bot], st);
            painter.line_segment([p_bot, p_left], st);
            painter.line_segment([p_left, p_top], st);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x, center.y + r * 0.42),
                    pos2(center.x - r * 0.34, center.y - r * 0.14),
                    pos2(center.x + r * 0.34, center.y - r * 0.14),
                ],
                color,
                Stroke::NONE,
            ));
        }
        ControlIcon::Sprint => {
            let st_bold = Stroke::new(sw * 1.1, color);
            for off in [-r * 0.28, r * 0.24] {
                let x0 = center.x + off - r * 0.24;
                let x1 = center.x + off + r * 0.26;
                painter.line_segment([pos2(x0, center.y - r * 0.52), pos2(x1, center.y)], st_bold);
                painter.line_segment([pos2(x1, center.y), pos2(x0, center.y + r * 0.52)], st_bold);
            }
        }
        ControlIcon::Attack => {
            painter.line_segment(
                [
                    pos2(center.x - r * 0.30, center.y + r * 0.30),
                    pos2(center.x + r * 0.64, center.y - r * 0.64),
                ],
                Stroke::new(sw * 1.65, color),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x + r * 0.78, center.y - r * 0.78),
                    pos2(center.x + r * 0.34, center.y - r * 0.68),
                    pos2(center.x + r * 0.68, center.y - r * 0.34),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment(
                [
                    pos2(center.x - r * 0.56, center.y + r * 0.04),
                    pos2(center.x - r * 0.04, center.y + r * 0.56),
                ],
                Stroke::new(sw * 1.3, color),
            );
            painter.line_segment(
                [
                    pos2(center.x - r * 0.32, center.y + r * 0.32),
                    pos2(center.x - r * 0.68, center.y + r * 0.68),
                ],
                Stroke::new(sw * 1.25, color),
            );
            painter.circle_filled(
                pos2(center.x - r * 0.70, center.y + r * 0.70),
                sw * 0.9,
                color,
            );
        }
        ControlIcon::UseItem => {
            let top = pos2(center.x, center.y - r * 0.76);
            let tr = pos2(center.x + r * 0.68, center.y - r * 0.36);
            let br = pos2(center.x + r * 0.68, center.y + r * 0.38);
            let bot = pos2(center.x, center.y + r * 0.78);
            let bl = pos2(center.x - r * 0.68, center.y + r * 0.38);
            let tl = pos2(center.x - r * 0.68, center.y - r * 0.36);
            let mid = pos2(center.x, center.y + r * 0.02);
            let top_fill =
                Color32::from_rgba_unmultiplied(255, 255, 255, (color.a() as f32 * 0.28) as u8);
            painter.add(egui::Shape::convex_polygon(
                vec![top, tr, mid, tl],
                top_fill,
                Stroke::NONE,
            ));
            for (a, b) in [
                (top, tr),
                (tr, br),
                (br, bot),
                (bot, bl),
                (bl, tl),
                (tl, top),
                (tl, mid),
                (tr, mid),
                (mid, bot),
            ] {
                painter.line_segment([a, b], st);
            }
        }
        ControlIcon::Drop => {
            painter.line_segment(
                [
                    pos2(center.x, center.y - r * 0.70),
                    pos2(center.x, center.y + r * 0.22),
                ],
                Stroke::new(sw * 1.1, color),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x, center.y + r * 0.44),
                    pos2(center.x - r * 0.42, center.y - r * 0.04),
                    pos2(center.x + r * 0.42, center.y - r * 0.04),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment(
                [
                    pos2(center.x - r * 0.64, center.y + r * 0.36),
                    pos2(center.x - r * 0.64, center.y + r * 0.70),
                ],
                st,
            );
            painter.line_segment(
                [
                    pos2(center.x - r * 0.64, center.y + r * 0.70),
                    pos2(center.x + r * 0.64, center.y + r * 0.70),
                ],
                st,
            );
            painter.line_segment(
                [
                    pos2(center.x + r * 0.64, center.y + r * 0.70),
                    pos2(center.x + r * 0.64, center.y + r * 0.36),
                ],
                st,
            );
        }
        ControlIcon::Offhand => {
            painter.line_segment(
                [
                    pos2(center.x - r * 0.56, center.y - r * 0.28),
                    pos2(center.x + r * 0.34, center.y - r * 0.28),
                ],
                st,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x + r * 0.66, center.y - r * 0.28),
                    pos2(center.x + r * 0.20, center.y - r * 0.60),
                    pos2(center.x + r * 0.20, center.y + r * 0.04),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment(
                [
                    pos2(center.x + r * 0.56, center.y + r * 0.28),
                    pos2(center.x - r * 0.34, center.y + r * 0.28),
                ],
                st,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x - r * 0.66, center.y + r * 0.28),
                    pos2(center.x - r * 0.20, center.y - r * 0.04),
                    pos2(center.x - r * 0.20, center.y + r * 0.60),
                ],
                color,
                Stroke::NONE,
            ));
        }
        ControlIcon::Pause => {
            let bar_w = (r * 0.38).max(2.6);
            let bar_h = r * 1.32;
            painter.rect_filled(
                Rect::from_center_size(pos2(center.x - r * 0.34, center.y), vec2(bar_w, bar_h)),
                CornerRadius::same(1),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pos2(center.x + r * 0.34, center.y), vec2(bar_w, bar_h)),
                CornerRadius::same(1),
                color,
            );
        }
        ControlIcon::Chat => {
            painter.rect_stroke(
                Rect::from_center_size(
                    pos2(center.x, center.y - r * 0.10),
                    vec2(r * 1.44, r * 1.06),
                ),
                CornerRadius::same(2),
                st,
                StrokeKind::Inside,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(center.x - r * 0.48, center.y + r * 0.74),
                    pos2(center.x - r * 0.44, center.y + r * 0.36),
                    pos2(center.x - r * 0.04, center.y + r * 0.38),
                ],
                color,
                Stroke::NONE,
            ));
            let thin = Stroke::new(sw * 0.85, color);
            painter.line_segment(
                [
                    pos2(center.x - r * 0.42, center.y - r * 0.22),
                    pos2(center.x + r * 0.42, center.y - r * 0.22),
                ],
                thin,
            );
            painter.line_segment(
                [
                    pos2(center.x - r * 0.42, center.y + r * 0.06),
                    pos2(center.x + r * 0.18, center.y + r * 0.06),
                ],
                thin,
            );
        }
        ControlIcon::Perspective => {
            painter.rect_stroke(
                Rect::from_center_size(
                    pos2(center.x, center.y + r * 0.08),
                    vec2(r * 1.48, r * 0.98),
                ),
                CornerRadius::same(2),
                st,
                StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(center.x, center.y - r * 0.52),
                    vec2(r * 0.62, r * 0.26),
                ),
                CornerRadius::same(1),
                color,
            );
            painter.circle_stroke(pos2(center.x, center.y + r * 0.08), r * 0.28, st);
        }
        ControlIcon::Inventory => {
            let dot_r = (r * 0.22).clamp(2.2, 4.4);
            let step = r * 0.56;
            for off in [-step, 0.0, step] {
                painter.circle_filled(pos2(center.x + off, center.y), dot_r, color);
            }
        }
        ControlIcon::Keyboard => {
            painter.rect_stroke(
                Rect::from_center_size(center, vec2(r * 1.56, r * 1.04)),
                CornerRadius::same(2),
                Stroke::new(sw * 0.9, color),
                StrokeKind::Inside,
            );
            let dot = (r * 0.11).max(1.2);
            for ry in [-r * 0.20, r * 0.18] {
                for rx in [-r * 0.46, -r * 0.16, r * 0.16, r * 0.46] {
                    painter.circle_filled(pos2(center.x + rx, center.y + ry), dot, color);
                }
            }
        }
        ControlIcon::Ime => {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                "VN",
                FontId::proportional((size * 0.52).clamp(9.0, 13.0)),
                color,
            );
        }
        ControlIcon::Mouse => {
            painter.rect_stroke(
                Rect::from_center_size(center, vec2(r * 0.96, r * 1.44)),
                CornerRadius::same((r * 0.46).round() as u8),
                st,
                StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    pos2(center.x, center.y - r * 0.46),
                    pos2(center.x, center.y - r * 0.06),
                ],
                st,
            );
        }
        ControlIcon::Auto | ControlIcon::TextOnly => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_bedrock_button(
    ui: &mut egui::Ui,
    btn: &MobileControlButton,
    rect: Rect,
    is_pressed: bool,
    is_toggled: bool,
    selected_in_editor: bool,
    use_icons: bool,
    dpad_swaps: bool,
) {
    let painter = ui.painter();
    let (fill, border_col, bevel_col, glyph_col) =
        bedrock_egui_palette(btn.opacity, is_pressed, is_toggled);
    let stroke = if selected_in_editor {
        Stroke::new(2.2, ACCENT_AMBER)
    } else {
        Stroke::new(1.4, border_col)
    };
    let is_hotbar = btn.id.starts_with("hotbar_") || btn.id == "inventory";

    match btn.shape {
        ControlShape::Round | ControlShape::Joystick => {
            let radius = rect.width().min(rect.height()) * 0.5;
            painter.circle(rect.center(), radius, fill, stroke);
            painter.circle_stroke(
                rect.center(),
                (radius - 2.0).max(2.0),
                Stroke::new(0.85, bevel_col),
            );
        }
        ControlShape::Rect | ControlShape::Dpad => {
            let cr = CornerRadius::same(if is_hotbar { 3 } else { 4 });
            painter.rect(rect, cr, fill, stroke, StrokeKind::Inside);
            painter.rect_stroke(
                rect.shrink(1.5),
                CornerRadius::same(2),
                Stroke::new(0.8, bevel_col),
                StrokeKind::Inside,
            );
        }
    }

    let resolved_icon = if btn.id == "jump" && dpad_swaps {
        ControlIcon::Sneak
    } else {
        btn.icon.resolve(&btn.id, btn.binding)
    };
    if use_icons && resolved_icon != ControlIcon::TextOnly {
        let icon_sz = match btn.shape {
            ControlShape::Round | ControlShape::Joystick => rect.width().min(rect.height()) * 0.56,
            ControlShape::Rect | ControlShape::Dpad => rect.width().min(rect.height()) * 0.68,
        };
        paint_bedrock_icon_egui(painter, resolved_icon, rect.center(), icon_sz, glyph_col);
    } else {
        let char_count = btn.label.chars().count().max(1) as f32;
        let max_by_w = (rect.width() * 0.78) / (char_count * 0.56).max(1.0);
        let font_sz = (rect.height() * 0.40).min(max_by_w).clamp(9.0, 14.5);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            &btn.label,
            FontId::proportional(font_sz),
            glyph_col,
        );
    }
}

fn paint_virtual_mouse_cursor(ui: &mut egui::Ui, canvas: Rect, cursor_norm: (f32, f32)) {
    let painter = ui.painter();
    let tip = pos2(
        canvas.left() + cursor_norm.0.clamp(0.0, 1.0) * canvas.width(),
        canvas.top() + cursor_norm.1.clamp(0.0, 1.0) * canvas.height(),
    );
    let pts = vec![
        tip,
        pos2(tip.x, tip.y + 18.0),
        pos2(tip.x + 5.0, tip.y + 14.0),
        pos2(tip.x + 9.5, tip.y + 21.0),
        pos2(tip.x + 12.5, tip.y + 19.2),
        pos2(tip.x + 8.0, tip.y + 12.2),
        pos2(tip.x + 14.0, tip.y + 12.2),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        Color32::WHITE,
        Stroke::new(1.5, Color32::from_rgb(10, 16, 26)),
    ));
}

fn virtual_mouse_dock_rect(canvas: Rect) -> Rect {
    let is_portrait = canvas.height() > canvas.width() * 1.05;
    let w = 258.0_f32.min((canvas.width() - 12.0).max(112.0));
    let x = (canvas.left() + 10.0).min((canvas.right() - w - 4.0).max(canvas.left() + 4.0));
    let top_off = if is_portrait { 78.0 } else { 44.0 };
    let y = (canvas.top() + top_off).min((canvas.bottom() - 38.0).max(canvas.top() + 4.0));
    Rect::from_min_size(pos2(x, y), vec2(w, 34.0))
}

fn render_virtual_mouse_dock(
    app: &mut LauncherAppState,
    ctx: &egui::Context,
    canvas: Rect,
    session: Option<&MobileSessionHandle>,
    fb_size: (f32, f32),
) {
    let dock_rect = virtual_mouse_dock_rect(canvas);
    let max_dock_w = (canvas.width() - 16.0).max(108.0);
    egui::Area::new(Id::unique("thk_virtual_mouse_dock"))
        .order(Order::Foreground)
        .fixed_pos(dock_rect.min)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            let (fill, stroke, hold_idle_col) = if dark {
                (
                    Color32::from_rgba_unmultiplied(13, 19, 31, 218),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(56, 189, 248, 145)),
                    Color32::WHITE,
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(245, 250, 255, 238),
                    Stroke::new(1.5, BORDER_DARK_CONTOUR),
                    TEXT_INK_LIGHT,
                )
            };
            Frame::NONE
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_max_width(max_dock_w);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                        if ui
                            .button(
                                RichText::new(app.i18n.tr("Trái", "Left"))
                                    .size(11.5)
                                    .strong(),
                            )
                            .clicked()
                        {
                            if let Some(sess) = session {
                                sess.send(MobileInputEvent::CursorPos {
                                    x: app.mobile_game.cursor_norm.0 * fb_size.0,
                                    y: app.mobile_game.cursor_norm.1 * fb_size.1,
                                });
                                sess.send(MobileInputEvent::MouseButton {
                                    button: GLFW_MOUSE_BUTTON_LEFT,
                                    down: true,
                                });
                                app.mobile_game
                                    .pending_release_mouse
                                    .push(GLFW_MOUSE_BUTTON_LEFT);
                            }
                        }
                        if ui
                            .button(
                                RichText::new(app.i18n.tr("Phải", "Right"))
                                    .size(11.5)
                                    .strong(),
                            )
                            .clicked()
                        {
                            if let Some(sess) = session {
                                sess.send(MobileInputEvent::CursorPos {
                                    x: app.mobile_game.cursor_norm.0 * fb_size.0,
                                    y: app.mobile_game.cursor_norm.1 * fb_size.1,
                                });
                                sess.send(MobileInputEvent::MouseButton {
                                    button: GLFW_MOUSE_BUTTON_RIGHT,
                                    down: true,
                                });
                                app.mobile_game
                                    .pending_release_mouse
                                    .push(GLFW_MOUSE_BUTTON_RIGHT);
                            }
                        }
                        let drag_lbl = RichText::new(app.i18n.tr("Giữ Kéo", "Hold"))
                            .size(11.5)
                            .strong()
                            .color(if app.mobile_game.mouse_drag_lock {
                                readable_accent_ink(ACCENT_EMERALD, dark)
                            } else {
                                hold_idle_col
                            });
                        if ui
                            .selectable_label(app.mobile_game.mouse_drag_lock, drag_lbl)
                            .clicked()
                        {
                            app.mobile_game.mouse_drag_lock = !app.mobile_game.mouse_drag_lock;
                        }
                        if ui
                            .button(RichText::new(app.i18n.tr("Lên", "Up")).size(11.5))
                            .clicked()
                        {
                            if let Some(sess) = session {
                                sess.send(MobileInputEvent::Scroll { dx: 0.0, dy: 1.0 });
                            }
                        }
                        if ui
                            .button(RichText::new(app.i18n.tr("Xuống", "Down")).size(11.5))
                            .clicked()
                        {
                            if let Some(sess) = session {
                                sess.send(MobileInputEvent::Scroll { dx: 0.0, dy: -1.0 });
                            }
                        }
                    });
                });
        });
}

fn render_edit_mode_canvas(app: &mut LauncherAppState, ui: &mut egui::Ui, canvas: Rect) {
    let painter = ui.painter();
    let guide_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(251, 191, 36, 38));
    for step in 1..10 {
        let t = (step as f32) * 0.1;
        let x = canvas.left() + canvas.width() * t;
        let y = canvas.top() + canvas.height() * t;
        painter.line_segment(
            [pos2(x, canvas.top()), pos2(x, canvas.bottom())],
            guide_stroke,
        );
        painter.line_segment(
            [pos2(canvas.left(), y), pos2(canvas.right(), y)],
            guide_stroke,
        );
    }

    let empty_cells = HashSet::new();
    let num_buttons = app.mobile_controls.buttons.len();
    let use_icons = app.mobile_controls.bedrock_icon_style;
    let dpad_swaps = dpad_swaps_jump_and_sneak(&app.mobile_controls);

    for idx in 0..num_buttons {
        let rect = button_rect_raw_on_canvas(&app.mobile_controls.buttons[idx], canvas);
        let resp = ui.interact(
            rect,
            ui.make_persistent_id(("thk_mobile_ctrl_edit_item", idx)),
            Sense::click_and_drag(),
        );
        if resp.clicked() || resp.drag_started() {
            app.mobile_game.selected_btn_idx = Some(idx);
        }
        if resp.dragged() {
            app.mobile_game.selected_btn_idx = Some(idx);
            let delta = resp.drag_delta();
            let btn = &mut app.mobile_controls.buttons[idx];
            btn.x_norm = (btn.x_norm + delta.x / canvas.width().max(1.0)).clamp(0.03, 0.97);
            btn.y_norm = (btn.y_norm + delta.y / canvas.height().max(1.0)).clamp(0.04, 0.96);
        }

        let is_selected = app.mobile_game.selected_btn_idx == Some(idx);
        let btn = &app.mobile_controls.buttons[idx];
        let updated_rect = button_rect_raw_on_canvas(btn, canvas);
        if btn.shape == ControlShape::Dpad {
            paint_bedrock_dpad(
                ui,
                updated_rect,
                btn.opacity,
                &empty_cells,
                false,
                dpad_swaps,
                is_selected,
            );
        } else if btn.shape == ControlShape::Joystick {
            paint_virtual_joystick(ui, updated_rect, btn.opacity, (0.0, 0.0), is_selected);
        } else {
            paint_bedrock_button(
                ui,
                btn,
                updated_rect,
                false,
                false,
                is_selected,
                use_icons,
                dpad_swaps,
            );
        }
    }

    let ctx = ui.ctx().clone();
    let toolbar_anchor = if app.mobile_game.editor_toolbar_bottom {
        egui::Align2::LEFT_BOTTOM
    } else {
        egui::Align2::LEFT_TOP
    };
    let toolbar_offset = if app.mobile_game.editor_toolbar_bottom {
        vec2(
            canvas.left() + 8.0,
            canvas.bottom() - ctx.content_rect().bottom() - 6.0,
        )
    } else {
        vec2(canvas.left() + 8.0, canvas.top() + 6.0)
    };
    egui::Area::new(Id::unique("thk_mobile_key_editor_toolbar"))
        .order(Order::Foreground)
        .anchor(toolbar_anchor, toolbar_offset)
        .show(&ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            let fill = if dark {
                Color32::from_rgba_unmultiplied(12, 18, 30, 240)
            } else {
                Color32::from_rgba_unmultiplied(245, 250, 255, 244)
            };
            Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(
                    1.4,
                    if dark {
                        ACCENT_AMBER
                    } else {
                        BORDER_DARK_CONTOUR
                    },
                ))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let toolbar_max_w = (canvas.width() - 36.0).max(120.0);
                    ui.set_max_width(toolbar_max_w);
                    ScrollArea::vertical()
                        .id_salt("mobile_key_editor_toolbar_scroll")
                        .max_height((canvas.height() * 0.36).max(64.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(toolbar_max_w);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(
                                        app.i18n.tr("Chỉnh Phím Cảm Ứng", "Edit Touch Controls"),
                                    )
                                    .color(readable_accent_ink(ACCENT_AMBER, dark))
                                    .strong(),
                                );

                                let dock_lbl = if app.mobile_game.editor_toolbar_bottom {
                                    app.i18n.tr("Đẩy lên trên", "Dock Top")
                                } else {
                                    app.i18n.tr("Đẩy xuống dưới", "Dock Bottom")
                                };
                                if ui.button(dock_lbl).clicked() {
                                    app.click_sfx();
                                    app.mobile_game.editor_toolbar_bottom =
                                        !app.mobile_game.editor_toolbar_bottom;
                                }

                                if ui
                                    .button(
                                        RichText::new(app.i18n.tr("+ Thêm Phím", "+ Add Key"))
                                            .color(readable_accent_ink(ACCENT_EMERALD, dark))
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    app.click_sfx();
                                    let new_btn = MobileControlButton {
                                        id: format!("custom_{}", Uuid::new_v4().simple()),
                                        label: "F3".into(),
                                        x_norm: 0.50,
                                        y_norm: 0.48,
                                        width_dp: 50.0,
                                        height_dp: 50.0,
                                        scale: 1.0,
                                        opacity: 0.80,
                                        toggle_mode: false,
                                        visibility: ControlVisibility::Always,
                                        shape: ControlShape::Round,
                                        icon: ControlIcon::Auto,
                                        binding: thk_core::mobile_controls::ControlBinding::Key {
                                            primary: thk_core::mobile_controls::GLFW_KEY_F3,
                                            secondary: 0,
                                        },
                                    };
                                    app.mobile_controls.buttons.push(new_btn);
                                    app.mobile_game.selected_btn_idx =
                                        Some(app.mobile_controls.buttons.len() - 1);
                                }

                                let is_vi = app.settings.language == thk_core::models::Language::Vi;
                                for preset in BedrockControlPreset::ALL {
                                    let active_p = app.mobile_controls.preset == preset;
                                    if ui.selectable_label(active_p, preset.label(is_vi)).clicked()
                                    {
                                        app.click_sfx();
                                        let sens = app.mobile_controls.mouse_sensitivity;
                                        let direct_gui = app.mobile_controls.direct_touch_gui;
                                        let icon_style = app.mobile_controls.bedrock_icon_style;
                                        let mut next = MobileControlLayout::from_preset(preset);
                                        next.mouse_sensitivity = sens;
                                        next.direct_touch_gui = direct_gui;
                                        next.bedrock_icon_style = icon_style;
                                        app.mobile_controls = next;
                                        app.mobile_game.selected_btn_idx = Some(0);
                                        let _ = app.mobile_controls.save(&app.paths.root);
                                        app.notify_mobile_controls_reloaded();
                                    }
                                }

                                if ui
                                    .selectable_label(
                                        app.mobile_controls.swap_jump_sneak,
                                        app.i18n.tr("Đổi Nhảy/Ngồi", "Swap Jump/Sneak"),
                                    )
                                    .clicked()
                                {
                                    app.click_sfx();
                                    app.mobile_controls.toggle_swap_jump_sneak();
                                    let _ = app.mobile_controls.save(&app.paths.root);
                                    app.notify_mobile_controls_reloaded();
                                }

                                ui.checkbox(
                                    &mut app.mobile_controls.bedrock_icon_style,
                                    app.i18n.tr("Icon Bedrock", "Bedrock Icons"),
                                );

                                ui.checkbox(
                                    &mut app.mobile_controls.direct_touch_gui,
                                    app.i18n.tr("Chạm trực tiếp trong GUI", "Direct GUI Touch"),
                                );

                                if ui
                                    .button(
                                        RichText::new(app.i18n.tr("Lưu & Xong", "Save & Done"))
                                            .color(ACCENT_CYAN)
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    app.click_sfx();
                                    app.save_mobile_controls_with_toast();
                                    app.mobile_game.edit_mode = false;
                                    if !app.instance_supervisor.running_keys().is_empty()
                                        && !app.mobile_game.hub_visible_over_game
                                    {
                                        crate::dialogs::sync_mobile_game_surface_front(true);
                                    }
                                }
                            });

                            if let Some(sel_idx) = app
                                .mobile_game
                                .selected_btn_idx
                                .filter(|&i| i < app.mobile_controls.buttons.len())
                            {
                                ui.separator();
                                let is_movement = matches!(
                                    app.mobile_controls.buttons[sel_idx].shape,
                                    ControlShape::Dpad | ControlShape::Joystick
                                );
                                let can_delete =
                                    app.mobile_controls.buttons[sel_idx].id != "bedrock_dpad";
                                let mut delete_clicked = false;

                                ui.horizontal_wrapped(|ui| {
                                    let adaptive_sw = (toolbar_max_w - 64.0).clamp(48.0, 110.0);
                                    if ui.spacing().slider_width > adaptive_sw {
                                        ui.spacing_mut().slider_width = adaptive_sw;
                                    }
                                    let btn = &mut app.mobile_controls.buttons[sel_idx];
                                    if !is_movement {
                                        let name_lbl = ui.label(app.i18n.tr("Nhãn:", "Label:"));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut btn.label)
                                                .desired_width(
                                                    68.0_f32.min((toolbar_max_w - 48.0).max(42.0)),
                                                ),
                                        )
                                        .labelled_by(name_lbl.id);

                                        egui::ComboBox::from_id_salt("mobile_ctrl_binding_combo")
                                            .width(168.0_f32.min((toolbar_max_w - 20.0).max(84.0)))
                                            .truncate()
                                            .selected_text(btn.binding.display_label())
                                            .show_ui(ui, |ui| {
                                                for opt in bindable_catalog() {
                                                    if ui
                                                        .selectable_label(
                                                            btn.binding == opt.binding,
                                                            opt.label,
                                                        )
                                                        .clicked()
                                                    {
                                                        btn.binding = opt.binding;
                                                        btn.label = opt.short_name.to_string();
                                                    }
                                                }
                                            })
                                            .response
                                            .widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::ComboBox,
                                                    ui.is_enabled(),
                                                    btn.binding.display_label(),
                                                )
                                            });

                                        ui.selectable_value(
                                            &mut btn.shape,
                                            ControlShape::Round,
                                            app.i18n.tr("Tròn", "Round"),
                                        );
                                        ui.selectable_value(
                                            &mut btn.shape,
                                            ControlShape::Rect,
                                            app.i18n.tr("Vuông", "Rect"),
                                        );
                                        ui.selectable_value(
                                            &mut btn.icon,
                                            ControlIcon::Auto,
                                            app.i18n.tr("Biểu tượng", "Icon"),
                                        );
                                        ui.selectable_value(
                                            &mut btn.icon,
                                            ControlIcon::TextOnly,
                                            app.i18n.tr("Chữ", "Text"),
                                        );
                                        ui.checkbox(
                                            &mut btn.toggle_mode,
                                            app.i18n.tr("Giữ phím", "Toggle"),
                                        );
                                    } else {
                                        ui.selectable_value(
                                            &mut btn.shape,
                                            ControlShape::Dpad,
                                            "D-Pad",
                                        );
                                        ui.selectable_value(
                                            &mut btn.shape,
                                            ControlShape::Joystick,
                                            "Joystick",
                                        );
                                    }

                                    ui.selectable_value(
                                        &mut btn.visibility,
                                        ControlVisibility::Always,
                                        app.i18n.tr("Luôn hiện", "Always"),
                                    );
                                    ui.selectable_value(
                                        &mut btn.visibility,
                                        ControlVisibility::InGameOnly,
                                        app.i18n.tr("Trong game", "In-Game"),
                                    );
                                    ui.selectable_value(
                                        &mut btn.visibility,
                                        ControlVisibility::GuiOnly,
                                        app.i18n.tr("Trong GUI", "GUI Only"),
                                    );

                                    let size_lbl = ui.label(app.i18n.tr("Cỡ:", "Size:"));
                                    ui.add(
                                        egui::Slider::new(&mut btn.scale, 0.5..=2.2)
                                            .max_decimals(2)
                                            .suffix("x"),
                                    )
                                    .labelled_by(size_lbl.id);

                                    let opacity_lbl = ui.label(app.i18n.tr("Độ mờ:", "Opacity:"));
                                    let mut pct = (btn.opacity * 100.0).round();
                                    let opacity_resp = ui
                                        .add(egui::Slider::new(&mut pct, 15.0..=100.0).suffix("%"));
                                    let opacity_changed = opacity_resp.changed();
                                    opacity_resp.labelled_by(opacity_lbl.id);
                                    if opacity_changed {
                                        btn.opacity = (pct / 100.0).clamp(0.15, 1.0);
                                    }

                                    if can_delete
                                        && ui
                                            .button(
                                                RichText::new(app.i18n.tr("Xóa", "Delete"))
                                                    .color(ACCENT_RED),
                                            )
                                            .clicked()
                                    {
                                        delete_clicked = true;
                                    }
                                });

                                if delete_clicked {
                                    app.click_sfx();
                                    app.mobile_controls.buttons.remove(sel_idx);
                                    app.mobile_game.selected_btn_idx = None;
                                }
                            } else {
                                ui.label(
                                    RichText::new(app.i18n.tr(
                                        "Chạm vào phím để tuỳ chỉnh",
                                        "Tap a key to customize",
                                    ))
                                    .size(11.3)
                                    .weak(),
                                );
                            }
                        });
                });
        });
}

fn send_vk_key_press(
    app: &mut LauncherAppState,
    session: Option<&MobileSessionHandle>,
    keycode: i32,
    normal_ch: Option<char>,
    shifted_ch: Option<char>,
) {
    let shift = app.mobile_game.kb_shift.is_active();
    let ctrl = app.mobile_game.kb_ctrl.is_active();
    let alt = app.mobile_game.kb_alt.is_active();
    if let Some(sess) = session {
        if shift {
            sess.send(MobileInputEvent::Key {
                keycode: GLFW_KEY_LEFT_SHIFT,
                down: true,
            });
        }
        if ctrl {
            sess.send(MobileInputEvent::Key {
                keycode: GLFW_KEY_LEFT_CONTROL,
                down: true,
            });
        }
        if alt {
            sess.send(MobileInputEvent::Key {
                keycode: GLFW_KEY_LEFT_ALT,
                down: true,
            });
        }
        sess.send(MobileInputEvent::Key {
            keycode,
            down: true,
        });
        if !ctrl && !alt {
            let chosen = if shift {
                shifted_ch.or(normal_ch)
            } else {
                normal_ch
            };
            if let Some(ch) = chosen {
                let mods = if shift { 1 } else { 0 };
                sess.send(MobileInputEvent::Char { ch, mods });
            }
        }
        app.mobile_game.pending_release_keys.push(keycode);
        if shift {
            app.mobile_game
                .pending_release_keys
                .push(GLFW_KEY_LEFT_SHIFT);
        }
        if ctrl {
            app.mobile_game
                .pending_release_keys
                .push(GLFW_KEY_LEFT_CONTROL);
        }
        if alt {
            app.mobile_game.pending_release_keys.push(GLFW_KEY_LEFT_ALT);
        }
    }
    app.mobile_game.kb_shift.consume_oneshot();
    app.mobile_game.kb_ctrl.consume_oneshot();
    app.mobile_game.kb_alt.consume_oneshot();
}

fn send_vk_combo(
    app: &mut LauncherAppState,
    session: Option<&MobileSessionHandle>,
    mod_key: i32,
    key: i32,
) {
    if let Some(sess) = session {
        sess.send(MobileInputEvent::Key {
            keycode: mod_key,
            down: true,
        });
        sess.send(MobileInputEvent::Key {
            keycode: key,
            down: true,
        });
        app.mobile_game.pending_release_keys.push(key);
        app.mobile_game.pending_release_keys.push(mod_key);
    }
}

fn vk_key_button(
    ui: &mut egui::Ui,
    w: f32,
    h: f32,
    label: &str,
    selected: bool,
    dark: bool,
) -> egui::Response {
    let chars = label.chars().count().max(1) as f32;
    let font_sz = ((w * 0.82) / (chars * 0.58).max(1.0))
        .min(h * 0.42)
        .clamp(8.5, 13.0);
    let fill = if selected {
        ACCENT_CYAN
    } else if dark {
        Color32::from_rgb(28, 39, 58)
    } else {
        Color32::from_rgb(226, 236, 248)
    };
    let text_col = if selected {
        Color32::from_rgb(8, 16, 24)
    } else if dark {
        Color32::from_rgb(241, 245, 249)
    } else {
        TEXT_INK_LIGHT
    };
    ui.add_sized(
        [w, h],
        egui::Button::new(RichText::new(label).size(font_sz).strong().color(text_col))
            .fill(fill)
            .corner_radius(CornerRadius::same(6)),
    )
}

fn render_virtual_keyboard_panel(
    app: &mut LauncherAppState,
    ctx: &egui::Context,
    canvas: Rect,
    session: Option<&MobileSessionHandle>,
) {
    let kb_rect = virtual_keyboard_rect(canvas);
    egui::Area::new(Id::unique("thk_mobile_virtual_keyboard"))
        .order(Order::Foreground)
        .fixed_pos(kb_rect.min)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            let fill = if dark {
                Color32::from_rgba_unmultiplied(11, 17, 29, 242)
            } else {
                Color32::from_rgba_unmultiplied(245, 250, 255, 246)
            };
            Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(
                    1.3,
                    if dark {
                        ACCENT_CYAN
                    } else {
                        BORDER_DARK_CONTOUR
                    },
                ))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(5))
                .show(ui, |ui| {
                    ui.set_min_size(kb_rect.size() - vec2(10.0, 10.0));
                    ui.set_max_size(kb_rect.size() - vec2(10.0, 10.0));
                    ui.spacing_mut().item_spacing = vec2(2.5, 3.5);
                    ui.spacing_mut().button_padding = vec2(1.0, 1.0);

                    let row_h = ((kb_rect.height() - 26.0) / 5.0).clamp(26.0, 40.0);
                    let inner_w = (kb_rect.width() - 14.0).max(200.0);
                    let gap = 2.5;

                    if !app.mobile_game.kb_fn_layer {
                        const ROW1: &[(&str, &str, i32, char, char)] = &[
                            ("1", "!", GLFW_KEY_1, '1', '!'),
                            ("2", "@", GLFW_KEY_2, '2', '@'),
                            ("3", "#", GLFW_KEY_3, '3', '#'),
                            ("4", "$", GLFW_KEY_4, '4', '$'),
                            ("5", "%", GLFW_KEY_5, '5', '%'),
                            ("6", "^", GLFW_KEY_6, '6', '^'),
                            ("7", "&", GLFW_KEY_7, '7', '&'),
                            ("8", "*", GLFW_KEY_8, '8', '*'),
                            ("9", "(", GLFW_KEY_9, '9', '('),
                            ("0", ")", GLFW_KEY_0, '0', ')'),
                            ("-", "_", GLFW_KEY_MINUS, '-', '_'),
                            ("=", "+", GLFW_KEY_EQUAL, '=', '+'),
                        ];
                        const ROW2: &[(&str, i32, char, char)] = &[
                            ("q", GLFW_KEY_Q, 'q', 'Q'),
                            ("w", GLFW_KEY_W, 'w', 'W'),
                            ("e", GLFW_KEY_E, 'e', 'E'),
                            ("r", GLFW_KEY_R, 'r', 'R'),
                            ("t", GLFW_KEY_T, 't', 'T'),
                            ("y", GLFW_KEY_Y, 'y', 'Y'),
                            ("u", GLFW_KEY_U, 'u', 'U'),
                            ("i", GLFW_KEY_I, 'i', 'I'),
                            ("o", GLFW_KEY_O, 'o', 'O'),
                            ("p", GLFW_KEY_P, 'p', 'P'),
                        ];
                        const ROW3: &[(&str, i32, char, char)] = &[
                            ("a", GLFW_KEY_A, 'a', 'A'),
                            ("s", GLFW_KEY_S, 's', 'S'),
                            ("d", GLFW_KEY_D, 'd', 'D'),
                            ("f", GLFW_KEY_F, 'f', 'F'),
                            ("g", GLFW_KEY_G, 'g', 'G'),
                            ("h", GLFW_KEY_H, 'h', 'H'),
                            ("j", GLFW_KEY_J, 'j', 'J'),
                            ("k", GLFW_KEY_K, 'k', 'K'),
                            ("l", GLFW_KEY_L, 'l', 'L'),
                            ("/", GLFW_KEY_SLASH, '/', '?'),
                        ];
                        const ROW4: &[(&str, i32, char, char)] = &[
                            ("z", GLFW_KEY_Z, 'z', 'Z'),
                            ("x", GLFW_KEY_X, 'x', 'X'),
                            ("c", GLFW_KEY_C, 'c', 'C'),
                            ("v", GLFW_KEY_V, 'v', 'V'),
                            ("b", GLFW_KEY_B, 'b', 'B'),
                            ("n", GLFW_KEY_N, 'n', 'N'),
                            ("m", GLFW_KEY_M, 'm', 'M'),
                            (",", GLFW_KEY_COMMA, ',', '<'),
                            (".", GLFW_KEY_PERIOD, '.', '>'),
                        ];

                        let shifted = app.mobile_game.kb_shift.is_active();
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 12.0) / 13.3;
                            if vk_key_button(ui, kw * 1.3, row_h, "ESC", false, dark).clicked() {
                                send_vk_key_press(app, session, GLFW_KEY_ESCAPE, None, None);
                            }
                            for &(lo, hi, kc, c_lo, c_hi) in ROW1 {
                                let lbl = if shifted { hi } else { lo };
                                if vk_key_button(ui, kw, row_h, lbl, false, dark).clicked() {
                                    send_vk_key_press(app, session, kc, Some(c_lo), Some(c_hi));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 10.0) / 11.2;
                            if vk_key_button(ui, kw * 1.2, row_h, "Tab", false, dark).clicked() {
                                send_vk_key_press(app, session, GLFW_KEY_TAB, None, None);
                            }
                            for &(_, kc, c_lo, c_hi) in ROW2 {
                                let lbl = if shifted {
                                    c_hi.to_string()
                                } else {
                                    c_lo.to_string()
                                };
                                if vk_key_button(ui, kw, row_h, &lbl, false, dark).clicked() {
                                    send_vk_key_press(app, session, kc, Some(c_lo), Some(c_hi));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 10.0) / 11.3;
                            for &(_, kc, c_lo, c_hi) in ROW3 {
                                let lbl = if shifted {
                                    c_hi.to_string()
                                } else {
                                    c_lo.to_string()
                                };
                                if vk_key_button(ui, kw, row_h, &lbl, false, dark).clicked() {
                                    send_vk_key_press(app, session, kc, Some(c_lo), Some(c_hi));
                                }
                            }
                            if vk_key_button(ui, kw * 1.3, row_h, "BKSP", false, dark).clicked() {
                                send_vk_key_press(app, session, GLFW_KEY_BACKSPACE, None, None);
                            }
                        });
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 10.0) / 11.6;
                            let shift_lbl = match app.mobile_game.kb_shift {
                                StickyModState::Off => "Shift",
                                StickyModState::OneShot => "SHIFT",
                                StickyModState::Locked => "CAPS",
                            };
                            if vk_key_button(ui, kw * 1.35, row_h, shift_lbl, shifted, dark)
                                .clicked()
                            {
                                app.mobile_game.kb_shift = app.mobile_game.kb_shift.cycle();
                            }
                            for &(_, kc, c_lo, c_hi) in ROW4 {
                                let lbl = if shifted {
                                    c_hi.to_string()
                                } else {
                                    c_lo.to_string()
                                };
                                if vk_key_button(ui, kw, row_h, &lbl, false, dark).clicked() {
                                    send_vk_key_press(app, session, kc, Some(c_lo), Some(c_hi));
                                }
                            }
                            if vk_key_button(ui, kw * 1.25, row_h, "Enter", false, dark).clicked() {
                                send_vk_key_press(app, session, GLFW_KEY_ENTER, None, None);
                            }
                        });
                    } else {
                        const FN_ROW: &[(&str, i32)] = &[
                            ("F1", GLFW_KEY_F1),
                            ("F2", GLFW_KEY_F2),
                            ("F3", GLFW_KEY_F3),
                            ("F4", GLFW_KEY_F4),
                            ("F5", GLFW_KEY_F5),
                            ("F6", GLFW_KEY_F6),
                            ("F7", GLFW_KEY_F7),
                            ("F8", GLFW_KEY_F8),
                            ("F9", GLFW_KEY_F9),
                            ("F10", GLFW_KEY_F10),
                            ("F11", GLFW_KEY_F11),
                            ("F12", GLFW_KEY_F12),
                        ];
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 11.0) / 12.0;
                            for &(lbl, kc) in FN_ROW {
                                if vk_key_button(ui, kw, row_h, lbl, false, dark).clicked() {
                                    send_vk_key_press(app, session, kc, None, None);
                                }
                            }
                        });
                        const SYM_ROW: &[(&str, i32, char, char)] = &[
                            ("`", GLFW_KEY_GRAVE_ACCENT, '`', '~'),
                            ("[", GLFW_KEY_LEFT_BRACKET, '[', '{'),
                            ("]", GLFW_KEY_RIGHT_BRACKET, ']', '}'),
                            ("\\", GLFW_KEY_BACKSLASH, '\\', '|'),
                            (";", GLFW_KEY_SEMICOLON, ';', ':'),
                            ("'", GLFW_KEY_APOSTROPHE, '\'', '"'),
                            ("Ins", GLFW_KEY_INSERT, '\0', '\0'),
                            ("Del", GLFW_KEY_DELETE, '\0', '\0'),
                            ("Home", GLFW_KEY_HOME, '\0', '\0'),
                            ("End", GLFW_KEY_END, '\0', '\0'),
                        ];
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 9.0) / 10.0;
                            for &(lbl, kc, c_lo, c_hi) in SYM_ROW {
                                if vk_key_button(ui, kw, row_h, lbl, false, dark).clicked() {
                                    let opt_lo = (c_lo != '\0').then_some(c_lo);
                                    let opt_hi = (c_hi != '\0').then_some(c_hi);
                                    send_vk_key_press(app, session, kc, opt_lo, opt_hi);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 7.0) / 8.0;
                            for (lbl, m, k) in [
                                ("F3+G", GLFW_KEY_F3, GLFW_KEY_G),
                                ("F3+B", GLFW_KEY_F3, GLFW_KEY_B),
                                ("F3+H", GLFW_KEY_F3, GLFW_KEY_H),
                                ("F3+A", GLFW_KEY_F3, GLFW_KEY_A),
                                ("Ctrl+A", GLFW_KEY_LEFT_CONTROL, GLFW_KEY_A),
                                ("Ctrl+C", GLFW_KEY_LEFT_CONTROL, GLFW_KEY_C),
                                ("Ctrl+V", GLFW_KEY_LEFT_CONTROL, GLFW_KEY_V),
                            ] {
                                if vk_key_button(ui, kw, row_h, lbl, false, dark).clicked() {
                                    send_vk_combo(app, session, m, k);
                                }
                            }
                            if vk_key_button(ui, kw, row_h, "BKSP", false, dark).clicked() {
                                send_vk_key_press(app, session, GLFW_KEY_BACKSPACE, None, None);
                            }
                        });
                        ui.horizontal(|ui| {
                            let kw = (inner_w - gap * 6.0) / 7.0;
                            for (lbl, kc) in [
                                ("PgUp", GLFW_KEY_PAGE_UP),
                                ("PgDn", GLFW_KEY_PAGE_DOWN),
                                ("←", GLFW_KEY_LEFT),
                                ("↑", GLFW_KEY_UP),
                                ("↓", GLFW_KEY_DOWN),
                                ("→", GLFW_KEY_RIGHT),
                                ("Enter", GLFW_KEY_ENTER),
                            ] {
                                if vk_key_button(ui, kw, row_h, lbl, false, dark).clicked() {
                                    send_vk_key_press(app, session, kc, None, None);
                                }
                            }
                        });
                    }

                    ui.horizontal(|ui| {
                        let unit = (inner_w - gap * 5.0) / 10.0;
                        let layer_lbl = if app.mobile_game.kb_fn_layer {
                            "ABC"
                        } else {
                            "Fn/Sym"
                        };
                        if vk_key_button(
                            ui,
                            unit * 1.4,
                            row_h,
                            layer_lbl,
                            app.mobile_game.kb_fn_layer,
                            dark,
                        )
                        .clicked()
                        {
                            app.mobile_game.kb_fn_layer = !app.mobile_game.kb_fn_layer;
                        }
                        if vk_key_button(
                            ui,
                            unit * 1.2,
                            row_h,
                            "Ctrl",
                            app.mobile_game.kb_ctrl.is_active(),
                            dark,
                        )
                        .clicked()
                        {
                            app.mobile_game.kb_ctrl = app.mobile_game.kb_ctrl.cycle();
                        }
                        if vk_key_button(
                            ui,
                            unit * 1.1,
                            row_h,
                            "Alt",
                            app.mobile_game.kb_alt.is_active(),
                            dark,
                        )
                        .clicked()
                        {
                            app.mobile_game.kb_alt = app.mobile_game.kb_alt.cycle();
                        }
                        if vk_key_button(ui, unit * 3.8, row_h, "Space", false, dark).clicked() {
                            send_vk_key_press(app, session, GLFW_KEY_SPACE, Some(' '), Some(' '));
                        }
                        if vk_key_button(
                            ui,
                            unit * 1.3,
                            row_h,
                            "Chat",
                            app.mobile_game.chat_bar_open,
                            dark,
                        )
                        .clicked()
                        {
                            app.mobile_game.chat_bar_open = !app.mobile_game.chat_bar_open;
                            if app.mobile_game.chat_bar_open {
                                app.mobile_game.chat_bar_just_opened = true;
                            }
                        }
                        if vk_key_button(ui, unit * 1.2, row_h, "Đóng", false, dark).clicked() {
                            app.mobile_game.virtual_keyboard_open = false;
                        }
                    });
                });
        });
}

fn render_inline_chat_bar(
    app: &mut LauncherAppState,
    ctx: &egui::Context,
    canvas: Rect,
    session: Option<&MobileSessionHandle>,
) {
    let pos_x = if canvas.width() < 520.0 {
        canvas.left() + 8.0
    } else {
        canvas.left() + canvas.width() * 0.16
    };
    let max_bar_w = (canvas.width() - 16.0).max(116.0);
    let pos_y = (canvas.top() + 44.0).min((canvas.bottom() - 46.0).max(canvas.top() + 4.0));
    let pos = pos2(pos_x, pos_y);
    egui::Area::new(Id::unique("thk_mobile_inline_chat"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            let fill = if dark {
                Color32::from_rgba_unmultiplied(12, 18, 30, 236)
            } else {
                Color32::from_rgba_unmultiplied(245, 250, 255, 242)
            };
            Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(
                    1.2,
                    if dark {
                        ACCENT_CYAN
                    } else {
                        BORDER_DARK_CONTOUR
                    },
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_max_width(max_bar_w);
                    ui.horizontal_wrapped(|ui| {
                        let width = if canvas.width() < 520.0 {
                            (max_bar_w - 102.0).clamp(64.0, 320.0)
                        } else {
                            (canvas.width() * 0.46).clamp(140.0, 420.0)
                        };
                        let edit_resp =
                            ui.add(
                                egui::TextEdit::singleline(&mut app.mobile_game.chat_draft)
                                    .hint_text(app.i18n.tr(
                                        "Nhập văn bản hoặc /lệnh...",
                                        "Type text or /command...",
                                    ))
                                    .desired_width(width),
                            );
                        if app.mobile_game.chat_bar_just_opened {
                            edit_resp.request_focus();
                            app.mobile_game.chat_bar_just_opened = false;
                        }
                        let enter_pressed =
                            edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let send_clicked = ui
                            .button(
                                RichText::new(app.i18n.tr("Gửi", "Send"))
                                    .color(readable_accent_ink(ACCENT_EMERALD, dark))
                                    .strong(),
                            )
                            .clicked();
                        ui.checkbox(
                            &mut app.mobile_game.chat_send_enter,
                            app.i18n.tr("Enter", "Enter"),
                        );

                        if (enter_pressed || send_clicked) && !app.mobile_game.chat_draft.is_empty()
                        {
                            let msg = std::mem::take(&mut app.mobile_game.chat_draft);
                            if let Some(sess) = session {
                                for ch in msg.chars() {
                                    sess.send(MobileInputEvent::Char { ch, mods: 0 });
                                }
                                if app.mobile_game.chat_send_enter {
                                    sess.send(MobileInputEvent::Key {
                                        keycode: GLFW_KEY_ENTER,
                                        down: true,
                                    });
                                    app.mobile_game.pending_release_keys.push(GLFW_KEY_ENTER);
                                }
                            }
                            if app.mobile_game.chat_send_enter {
                                app.mobile_game.chat_bar_open = false;
                            }
                        }

                        if ui.button("X").clicked() {
                            app.mobile_game.chat_bar_open = false;
                        }
                    });
                });
        });
}

fn render_inline_log_overlay(app: &LauncherAppState, ctx: &egui::Context, canvas: Rect) {
    let max_w = (canvas.width() - 16.0).max(116.0);
    let max_h = (canvas.height() - 56.0).max(76.0);
    let box_size = vec2(
        (canvas.width() * 0.56).clamp(240.0_f32.min(max_w), 560.0_f32.min(max_w)),
        (canvas.height() * 0.36).clamp(130.0_f32.min(max_h), 240.0_f32.min(max_h)),
    );
    let pos = pos2(
        (canvas.right() - box_size.x - 8.0).max(canvas.left() + 8.0),
        (canvas.top() + 50.0).min((canvas.bottom() - box_size.y - 6.0).max(canvas.top() + 6.0)),
    );
    egui::Area::new(Id::unique("thk_mobile_inline_logs"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            let (fill, stroke, line_col) = if dark {
                (
                    Color32::from_rgba_unmultiplied(9, 13, 22, 224),
                    Stroke::new(1.0, ACCENT_BLUE),
                    Color32::from_rgb(206, 218, 235),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(245, 250, 255, 240),
                    Stroke::new(1.4, BORDER_DARK_CONTOUR),
                    TEXT_INK_LIGHT,
                )
            };
            Frame::NONE
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_size(box_size);
                    ui.set_max_size(box_size);
                    ui.label(
                        RichText::new(app.i18n.tr("Nhật ký phiên Game", "Live Session Logs"))
                            .size(11.8)
                            .color(readable_accent_ink(ACCENT_CYAN, dark))
                            .strong(),
                    );
                    ScrollArea::vertical()
                        .id_salt("mobile_inline_log_scroll")
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            let active_key = app
                                .instance_supervisor
                                .active_mobile_session()
                                .map(|(k, _)| k);
                            let lines_opt = active_key
                                .as_ref()
                                .and_then(|k| app.home.instance_logs.get(k))
                                .or_else(|| {
                                    app.home.selected_profile_id.as_deref().and_then(|pid| {
                                        app.home
                                            .instance_logs
                                            .iter()
                                            .find(|(k, _)| k.profile_id == pid)
                                            .map(|(_, v)| v)
                                    })
                                });
                            if let Some(lines) = lines_opt {
                                let start = lines.len().saturating_sub(80);
                                for line in &lines[start..] {
                                    ui.label(
                                        RichText::new(line).monospace().size(10.2).color(line_col),
                                    );
                                }
                            } else {
                                ui.label(
                                    RichText::new(
                                        app.i18n.tr("Chưa có dòng nhật ký.", "No log lines yet."),
                                    )
                                    .size(11.0)
                                    .weak(),
                                );
                            }
                        });
                });
        });
}

pub const FLOATING_ORB_DIAMETER: f32 = 48.0;

pub(crate) fn floating_menu_hit_rect(state: &MobileGameUiState, screen: Rect) -> Rect {
    let default_pos = pos2(screen.left() + 10.0, screen.top() + 8.0);
    let mut orb_pos = state.floating_menu_pos.unwrap_or(default_pos);
    orb_pos.x = orb_pos.x.clamp(
        screen.left() + 4.0,
        (screen.right() - FLOATING_ORB_DIAMETER - 4.0).max(screen.left() + 4.0),
    );
    orb_pos.y = orb_pos.y.clamp(
        screen.top() + 4.0,
        (screen.bottom() - FLOATING_ORB_DIAMETER - 4.0).max(screen.top() + 4.0),
    );
    if state.floating_menu_expanded {
        let card_outer_w = 224.0_f32.min((screen.width() - 8.0).max(112.0));
        let full_h = 388.0_f32.min((screen.height() - 8.0).max(112.0));
        let draw_x = orb_pos.x.clamp(
            screen.left() + 4.0,
            (screen.right() - card_outer_w - 4.0).max(screen.left() + 4.0),
        );
        let draw_y = orb_pos.y.clamp(
            screen.top() + 4.0,
            (screen.bottom() - full_h - 4.0).max(screen.top() + 4.0),
        );
        Rect::from_min_size(pos2(draw_x, draw_y), vec2(card_outer_w, full_h))
    } else {
        Rect::from_min_size(orb_pos, vec2(FLOATING_ORB_DIAMETER, FLOATING_ORB_DIAMETER))
    }
}

pub fn render_mobile_floating_menu(app: &mut LauncherAppState, ctx: &egui::Context) {
    let screen = crate::views::safe_content_rect(ctx);
    let default_pos = pos2(screen.left() + 10.0, screen.top() + 8.0);
    let mut current_pos = app.mobile_game.floating_menu_pos.unwrap_or(default_pos);
    current_pos.x = current_pos.x.clamp(
        screen.left() + 4.0,
        (screen.right() - FLOATING_ORB_DIAMETER - 4.0).max(screen.left() + 4.0),
    );
    current_pos.y = current_pos.y.clamp(
        screen.top() + 4.0,
        (screen.bottom() - FLOATING_ORB_DIAMETER - 4.0).max(screen.top() + 4.0),
    );
    app.mobile_game.floating_menu_pos = Some(current_pos);

    let card_outer_w = 224.0_f32.min((screen.width() - 8.0).max(112.0));
    let popup_w = (card_outer_w - 20.0).max(92.0);
    let full_h = 388.0_f32.min((screen.height() - 8.0).max(112.0));
    let draw_pos = if app.mobile_game.floating_menu_expanded {
        pos2(
            current_pos.x.clamp(
                screen.left() + 4.0,
                (screen.right() - card_outer_w - 4.0).max(screen.left() + 4.0),
            ),
            current_pos.y.clamp(
                screen.top() + 4.0,
                (screen.bottom() - full_h - 4.0).max(screen.top() + 4.0),
            ),
        )
    } else {
        current_pos
    };

    let primary_accent = accent_palette(app.settings.accent_preset).0;
    let game_running = !app.instance_supervisor.running_keys().is_empty();

    egui::Area::new(Id::unique("thk_mobile_floating_hub_menu"))
        .order(Order::Foreground)
        .fixed_pos(draw_pos)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            let (menu_fill, menu_stroke) = if dark {
                (
                    Color32::from_rgba_unmultiplied(12, 18, 30, 236),
                    Stroke::new(1.6, primary_accent),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(245, 250, 255, 246),
                    Stroke::new(1.8, BORDER_DARK_CONTOUR),
                )
            };
            let hub_btn_fg = if (primary_accent.r() as u16
                + primary_accent.g() as u16 * 2
                + primary_accent.b() as u16)
                > 520
            {
                Color32::from_rgb(12, 22, 18)
            } else {
                Color32::WHITE
            };

            ui.spacing_mut().item_spacing.y = 6.0;
            let (orb_rect, orb_resp) = ui.allocate_exact_size(
                vec2(FLOATING_ORB_DIAMETER, FLOATING_ORB_DIAMETER),
                Sense::click_and_drag(),
            );
            let quick_menu_lbl = app.i18n.tr("Menu nhanh", "Quick Menu").to_string();
            orb_resp.widget_info(move || {
                egui::WidgetInfo::labeled(egui::Role::Button, true, &quick_menu_lbl)
            });

            let orb_fill = if orb_resp.hovered() || app.mobile_game.floating_menu_expanded {
                if dark {
                    Color32::from_rgba_unmultiplied(20, 30, 48, 248)
                } else {
                    Color32::from_rgba_unmultiplied(252, 254, 255, 252)
                }
            } else {
                menu_fill
            };
            let center = orb_rect.center();
            let radius = FLOATING_ORB_DIAMETER * 0.5;
            {
                let painter = ui.painter();
                painter.circle_filled(
                    center + vec2(0.0, 2.5),
                    radius + 0.5,
                    Color32::from_black_alpha(if dark { 112 } else { 58 }),
                );
                painter.circle_filled(center, radius, orb_fill);
                painter.circle_stroke(center, radius - 0.9, menu_stroke);
            }
            let icon_size = 26.0;
            let icon_rect = Rect::from_center_size(center, vec2(icon_size, icon_size));
            let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
            paint_icon_3d(
                &mut icon_ui,
                icon_size,
                Icon3dKind::BrandVoxelCore,
                game_running,
            );

            if orb_resp.dragged() {
                let next = current_pos + orb_resp.drag_delta();
                app.mobile_game.floating_menu_pos = Some(next);
            } else if orb_resp.clicked() {
                app.click_sfx();
                app.mobile_game.floating_menu_expanded = !app.mobile_game.floating_menu_expanded;
            }

            if app.mobile_game.floating_menu_expanded {
                Frame::NONE
                    .fill(menu_fill)
                    .stroke(menu_stroke)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_min_width(popup_w);
                        ui.set_max_width(popup_w);
                        ScrollArea::vertical()
                            .id_salt("thk_hub_popup_scroll")
                            .max_height((full_h - FLOATING_ORB_DIAMETER - 26.0).max(52.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 5.0;

                                    let hub_lbl = if app.mobile_game.hub_visible_over_game {
                                        app.i18n.tr("Về Game", "Back to Game")
                                    } else {
                                        app.i18n.tr("Mở Launcher", "Open Launcher")
                                    };
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 28.0],
                                            egui::Button::new(
                                                RichText::new(hub_lbl).strong().color(hub_btn_fg),
                                            )
                                            .fill(primary_accent),
                                        )
                                        .clicked()
                                    {
                                        app.click_sfx();
                                        let next_hub_visible =
                                            !app.mobile_game.hub_visible_over_game;
                                        app.set_mobile_hub_visible(next_hub_visible);
                                        app.mobile_game.floating_menu_expanded = false;
                                    }

                                    #[cfg(any(target_os = "android", test))]
                                    {
                                        let orient_short = app.mobile_orientation_label(
                                            app.settings.mobile_orientation,
                                        );
                                        let orient_lbl = format!(
                                            "{}: {orient_short}",
                                            app.i18n.tr("Xoay màn hình", "Orientation")
                                        );
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(orient_lbl),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            app.cycle_mobile_orientation();
                                        }
                                    }

                                    if !app.mobile_game.hub_visible_over_game {
                                        let keys_lbl = if app.mobile_game.controls_hidden {
                                            app.i18n.tr("Hiện Phím Bedrock", "Show Bedrock Keys")
                                        } else {
                                            app.i18n.tr("Ẩn Phím Bedrock", "Hide Bedrock Keys")
                                        };
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(keys_lbl),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            app.mobile_game.controls_hidden =
                                                !app.mobile_game.controls_hidden;
                                        }

                                        let is_vi =
                                            app.settings.language == thk_core::models::Language::Vi;
                                        let preset_lbl = format!(
                                            "{}: {}",
                                            app.i18n.tr("Kiểu phím", "Controls"),
                                            app.mobile_controls.preset.label(is_vi)
                                        );
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(preset_lbl),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            let next_preset = match app.mobile_controls.preset {
                                                BedrockControlPreset::JoystickAim => {
                                                    BedrockControlPreset::DpadAction
                                                }
                                                BedrockControlPreset::DpadAction => {
                                                    BedrockControlPreset::ClassicTouch
                                                }
                                                BedrockControlPreset::ClassicTouch => {
                                                    BedrockControlPreset::JoystickAim
                                                }
                                            };
                                            let sens = app.mobile_controls.mouse_sensitivity;
                                            let direct_gui = app.mobile_controls.direct_touch_gui;
                                            let icon_style = app.mobile_controls.bedrock_icon_style;
                                            let mut next =
                                                MobileControlLayout::from_preset(next_preset);
                                            next.mouse_sensitivity = sens;
                                            next.direct_touch_gui = direct_gui;
                                            next.bedrock_icon_style = icon_style;
                                            app.mobile_controls = next;
                                            let _ = app.mobile_controls.save(&app.paths.root);
                                            app.notify_mobile_controls_reloaded();
                                        }

                                        let mouse_lbl = if app.mobile_game.virtual_mouse_forced {
                                            app.i18n.tr(
                                                "Chuột Ảo: Luôn bật",
                                                "Virtual Mouse: Forced ON",
                                            )
                                        } else {
                                            app.i18n.tr("Chuột Ảo: Tự động", "Virtual Mouse: Auto")
                                        };
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(mouse_lbl),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            app.mobile_game.virtual_mouse_forced =
                                                !app.mobile_game.virtual_mouse_forced;
                                        }

                                        ui.horizontal_wrapped(|ui| {
                                            let sw = (popup_w - 76.0).clamp(42.0, 118.0);
                                            if ui.spacing().slider_width > sw {
                                                ui.spacing_mut().slider_width = sw;
                                            }
                                            let sens_lbl = ui.label(
                                                RichText::new(app.i18n.tr("Độ nhạy:", "Sens:"))
                                                    .size(11.3),
                                            );
                                            let sens_resp = ui.add(
                                                egui::Slider::new(
                                                    &mut app.mobile_controls.mouse_sensitivity,
                                                    0.25..=4.0,
                                                )
                                                .max_decimals(2),
                                            );
                                            let stopped = sens_resp.drag_stopped();
                                            sens_resp.labelled_by(sens_lbl.id);
                                            if stopped {
                                                let _ = app.mobile_controls.save(&app.paths.root);
                                                app.notify_mobile_controls_reloaded();
                                            }
                                        });

                                        let kb_lbl = if app.mobile_game.virtual_keyboard_open {
                                            app.i18n.tr("Ẩn Bàn Phím Ảo", "Hide Virtual Keyboard")
                                        } else {
                                            app.i18n.tr("Bàn Phím Ảo", "Virtual Keyboard")
                                        };
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(kb_lbl),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            app.mobile_game.virtual_keyboard_open =
                                                !app.mobile_game.virtual_keyboard_open;
                                            app.mobile_game.floating_menu_expanded = false;
                                        }

                                        let edit_lbl = if app.mobile_game.edit_mode {
                                            app.i18n.tr(
                                                "Lưu & Đóng Edit Phím",
                                                "Save & Exit Key Editor",
                                            )
                                        } else {
                                            app.i18n
                                                .tr("Edit Phím Tùy Chỉnh", "Edit Custom Controls")
                                        };
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(edit_lbl),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            if app.mobile_game.edit_mode {
                                                app.save_mobile_controls_with_toast();
                                                app.mobile_game.edit_mode = false;
                                                if game_running {
                                                    crate::dialogs::sync_mobile_game_surface_front(
                                                        true,
                                                    );
                                                }
                                            } else {
                                                app.mobile_game.controls_hidden = false;
                                                app.mobile_game.edit_mode = true;
                                                app.mobile_game.selected_btn_idx = Some(0);
                                                crate::dialogs::sync_mobile_game_surface_front(
                                                    false,
                                                );
                                            }
                                            app.mobile_game.floating_menu_expanded = false;
                                        }

                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(
                                                    app.i18n.tr(
                                                        "Khung Chat / Lệnh",
                                                        "Chat / Command Bar",
                                                    ),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            app.mobile_game.chat_bar_open =
                                                !app.mobile_game.chat_bar_open;
                                            app.mobile_game.floating_menu_expanded = false;
                                        }

                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(
                                                    app.i18n
                                                        .tr("Nhật ký Phiên Game", "Live Game Log"),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            app.mobile_game.inline_log_open =
                                                !app.mobile_game.inline_log_open;
                                            app.mobile_game.floating_menu_expanded = false;
                                        }
                                    }

                                    if game_running {
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::new(
                                                    RichText::new(
                                                        app.i18n.tr("Đóng Game", "Stop Game"),
                                                    )
                                                    .color(ACCENT_RED)
                                                    .strong(),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            app.click_sfx();
                                            for key in app.instance_supervisor.running_keys() {
                                                app.instance_supervisor.stop_instance(&key);
                                            }
                                            app.mobile_game.floating_menu_expanded = false;
                                        }
                                    } else if ui
                                        .add_sized(
                                            [ui.available_width(), 26.0],
                                            egui::Button::new(
                                                app.i18n
                                                    .tr("Thoát Màn Hình Game", "Exit Game Screen"),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        app.click_sfx();
                                        app.mobile_game.edit_mode = false;
                                        app.mobile_game.screen_open = false;
                                        app.mobile_game.hub_visible_over_game = false;
                                        app.mobile_game.floating_menu_expanded = false;
                                    }
                                });
                            });
                    });
            }
        });
}

impl LauncherAppState {
    pub fn notify_mobile_controls_reloaded(&self) {
        if let Some((_, sess)) = self.instance_supervisor.active_mobile_session() {
            sess.notify_overlay_reload();
        }
        #[cfg(target_os = "android")]
        {
            let _ = thk_core::android_bridge_send_cmd(&serde_json::json!({
                "op": "reload_mobile_controls"
            }));
        }
    }

    pub fn save_mobile_controls_with_toast(&mut self) {
        match self.mobile_controls.save(&self.paths.root) {
            Ok(()) => {
                self.notify_mobile_controls_reloaded();
                let msg = self
                    .i18n
                    .tr(
                        "Đã lưu bố cục phím điều khiển trên di động.",
                        "Saved custom mobile control layout.",
                    )
                    .to_string();
                self.push_toast(ToastKind::Success, msg);
            }
            Err(e) => self.push_toast(ToastKind::Error, e.to_string()),
        }
    }

    pub fn set_mobile_hub_visible(&mut self, hub_visible: bool) {
        let session = self
            .instance_supervisor
            .active_mobile_session()
            .map(|(_, s)| s);
        self.mobile_game.reset_transient_inputs(session.as_ref());
        if cfg!(target_os = "android") && hub_visible && session.is_none() {
            self.mobile_game.edit_mode = false;
            self.mobile_game.screen_open = false;
            self.mobile_game.hub_visible_over_game = false;
            crate::dialogs::sync_mobile_game_surface_front(false);
            return;
        }
        self.mobile_game.hub_visible_over_game = hub_visible;
        crate::dialogs::sync_mobile_game_surface_front(!hub_visible && !self.mobile_game.edit_mode);
    }

    pub fn open_mobile_game_screen(&mut self, edit_immediately: bool) {
        self.mobile_game.screen_open = true;
        self.mobile_game.hub_visible_over_game = false;
        self.mobile_game.edit_mode = edit_immediately;
        if edit_immediately {
            self.mobile_game.controls_hidden = false;
            self.mobile_game.selected_btn_idx = Some(0);
        }
        crate::dialogs::sync_mobile_game_surface_front(!edit_immediately);
    }

    pub fn is_mobile_game_viewport_transparent(&self) -> bool {
        self.mobile_game.screen_open
            && !self.mobile_game.hub_visible_over_game
            && self.instance_supervisor.active_mobile_session().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_controls_have_zero_pairwise_overlap_in_portrait_and_landscape() {
        for preset in BedrockControlPreset::ALL {
            for swap in [false, true] {
                let mut layout = MobileControlLayout::from_preset(preset);
                if swap {
                    layout.toggle_swap_jump_sneak();
                }
                for (name, canvas) in [
                    (
                        "portrait_phone",
                        Rect::from_min_size(pos2(0.0, 0.0), vec2(412.0, 850.0)),
                    ),
                    (
                        "landscape_phone",
                        Rect::from_min_size(pos2(0.0, 0.0), vec2(850.0, 412.0)),
                    ),
                ] {
                    let rects: Vec<(&str, Rect)> = layout
                        .buttons
                        .iter()
                        .map(|b| {
                            (
                                b.id.as_str(),
                                button_rect_for_layout(b, Some(&layout), canvas),
                            )
                        })
                        .collect();
                    for i in 0..rects.len() {
                        let (id_a, ra) = rects[i];
                        assert!(
                            canvas.contains_rect(ra),
                            "{preset:?} swap={swap} {name}: button '{id_a}' out of bounds: {ra:?} vs {canvas:?}"
                        );
                        for &(id_b, rb) in &rects[(i + 1)..] {
                            let inter = ra.intersect(rb);
                            assert!(
                                inter.width() <= 0.5 || inter.height() <= 0.5,
                                "{preset:?} swap={swap} {name}: button '{id_a}' ({ra:?}) overlaps '{id_b}' ({rb:?})"
                            );
                        }
                    }
                }
            }
        }
    }
}

use crate::protocol::{OverlaySessionInfoJson, GLFW_MOD_ALT, GLFW_MOD_CONTROL, GLFW_MOD_SHIFT};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

// Action flags returned to Android UI thread from JNI overlay calls.
pub const OVERLAY_ACTION_REDRAW: i32 = 1 << 0;
pub const OVERLAY_ACTION_OPEN_IME: i32 = 1 << 1;
pub const OVERLAY_ACTION_CLOSE_IME: i32 = 1 << 2;
pub const OVERLAY_ACTION_TOGGLE_HUB: i32 = 1 << 3;
pub const OVERLAY_ACTION_OPEN_EDITOR: i32 = 1 << 4;
pub const OVERLAY_ACTION_STOP_GAME: i32 = 1 << 5;
pub const OVERLAY_ACTION_SCHEDULE_TICK: i32 = 1 << 6;

// Render opcodes consumed by thin Android Canvas renderer.
pub const DRAW_OP_ROUND_RECT: i32 = 1;
pub const DRAW_OP_CIRCLE: i32 = 2;
pub const DRAW_OP_LINE: i32 = 3;
pub const DRAW_OP_CURSOR_ARROW: i32 = 4;
pub const DRAW_OP_TEXT: i32 = 5;
pub const DRAW_OP_TRIANGLE: i32 = 6;

// Android MotionEvent actionMasked constants (android.view.MotionEvent).
pub const MOTION_ACTION_DOWN: i32 = 0;
pub const MOTION_ACTION_UP: i32 = 1;
pub const MOTION_ACTION_MOVE: i32 = 2;
pub const MOTION_ACTION_CANCEL: i32 = 3;
pub const MOTION_ACTION_POINTER_DOWN: i32 = 5;
pub const MOTION_ACTION_POINTER_UP: i32 = 6;
pub const MOTION_ACTION_HOVER_MOVE: i32 = 7;
pub const MOTION_ACTION_SCROLL: i32 = 8;

// GLFW constants matching lwjgl-glfw.jar.
const GLFW_MOUSE_LEFT: i32 = 0;
const GLFW_MOUSE_RIGHT: i32 = 1;

const GLFW_KEY_SPACE: i32 = 32;
const GLFW_KEY_APOSTROPHE: i32 = 39;
const GLFW_KEY_COMMA: i32 = 44;
const GLFW_KEY_MINUS: i32 = 45;
const GLFW_KEY_PERIOD: i32 = 46;
const GLFW_KEY_SLASH: i32 = 47;
const GLFW_KEY_0: i32 = 48;
const GLFW_KEY_1: i32 = 49;
const GLFW_KEY_2: i32 = 50;
const GLFW_KEY_3: i32 = 51;
const GLFW_KEY_4: i32 = 52;
const GLFW_KEY_5: i32 = 53;
const GLFW_KEY_6: i32 = 54;
const GLFW_KEY_7: i32 = 55;
const GLFW_KEY_8: i32 = 56;
const GLFW_KEY_9: i32 = 57;
const GLFW_KEY_SEMICOLON: i32 = 59;
const GLFW_KEY_EQUAL: i32 = 61;

const GLFW_KEY_A: i32 = 65;
const GLFW_KEY_B: i32 = 66;
const GLFW_KEY_C: i32 = 67;
const GLFW_KEY_D: i32 = 68;
const GLFW_KEY_E: i32 = 69;
const GLFW_KEY_F: i32 = 70;
const GLFW_KEY_G: i32 = 71;
const GLFW_KEY_H: i32 = 72;
const GLFW_KEY_I: i32 = 73;
const GLFW_KEY_J: i32 = 74;
const GLFW_KEY_K: i32 = 75;
const GLFW_KEY_L: i32 = 76;
const GLFW_KEY_M: i32 = 77;
const GLFW_KEY_N: i32 = 78;
const GLFW_KEY_O: i32 = 79;
const GLFW_KEY_P: i32 = 80;
const GLFW_KEY_Q: i32 = 81;
const GLFW_KEY_R: i32 = 82;
const GLFW_KEY_S: i32 = 83;
const GLFW_KEY_T: i32 = 84;
const GLFW_KEY_U: i32 = 85;
const GLFW_KEY_V: i32 = 86;
const GLFW_KEY_W: i32 = 87;
const GLFW_KEY_X: i32 = 88;
const GLFW_KEY_Y: i32 = 89;
const GLFW_KEY_Z: i32 = 90;
const GLFW_KEY_LEFT_BRACKET: i32 = 91;
const GLFW_KEY_BACKSLASH: i32 = 92;
const GLFW_KEY_RIGHT_BRACKET: i32 = 93;
const GLFW_KEY_GRAVE_ACCENT: i32 = 96;

const GLFW_KEY_ESCAPE: i32 = 256;
const GLFW_KEY_ENTER: i32 = 257;
const GLFW_KEY_TAB: i32 = 258;
const GLFW_KEY_BACKSPACE: i32 = 259;
const GLFW_KEY_INSERT: i32 = 260;
const GLFW_KEY_DELETE: i32 = 261;
const GLFW_KEY_RIGHT: i32 = 262;
const GLFW_KEY_LEFT: i32 = 263;
const GLFW_KEY_DOWN: i32 = 264;
const GLFW_KEY_UP: i32 = 265;
const GLFW_KEY_PAGE_UP: i32 = 266;
const GLFW_KEY_PAGE_DOWN: i32 = 267;
const GLFW_KEY_HOME: i32 = 268;
const GLFW_KEY_END: i32 = 269;
const GLFW_KEY_CAPS_LOCK: i32 = 280;

const GLFW_KEY_F1: i32 = 290;
const GLFW_KEY_F2: i32 = 291;
const GLFW_KEY_F3: i32 = 292;
const GLFW_KEY_F4: i32 = 293;
const GLFW_KEY_F5: i32 = 294;
const GLFW_KEY_F6: i32 = 295;
const GLFW_KEY_F7: i32 = 296;
const GLFW_KEY_F8: i32 = 297;
const GLFW_KEY_F9: i32 = 298;
const GLFW_KEY_F10: i32 = 299;
const GLFW_KEY_F11: i32 = 300;
const GLFW_KEY_F12: i32 = 301;

const GLFW_KEY_LEFT_SHIFT: i32 = 340;
const GLFW_KEY_LEFT_CONTROL: i32 = 341;
const GLFW_KEY_LEFT_ALT: i32 = 342;
const GLFW_KEY_RIGHT_SHIFT: i32 = 344;
const GLFW_KEY_RIGHT_CONTROL: i32 = 345;
const GLFW_KEY_RIGHT_ALT: i32 = 346;

const PULSE_HOLD_MS: i64 = 55;
const LONG_PRESS_MS: i64 = 300;
const SHORT_TAP_MAX_MS: i64 = 240;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayPreset {
    #[default]
    JoystickAim,
    DpadAction,
    ClassicTouch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayIcon {
    #[default]
    Auto,
    TextOnly,
    Jump,
    Sneak,
    Sprint,
    Attack,
    UseItem,
    Drop,
    Offhand,
    Pause,
    Chat,
    Perspective,
    Inventory,
    Keyboard,
    Ime,
    Mouse,
}

impl OverlayIcon {
    fn resolve(self, btn_id: &str, binding: OverlayBinding) -> Self {
        if self != Self::Auto {
            return self;
        }
        match btn_id {
            "jump" => return Self::Jump,
            "sneak" => return Self::Sneak,
            "sprint" => return Self::Sprint,
            "attack" => return Self::Attack,
            "use_item" => return Self::UseItem,
            "drop" => return Self::Drop,
            "offhand" => return Self::Offhand,
            "pause_esc" => return Self::Pause,
            "open_chat" => return Self::Chat,
            "camera_f5" => return Self::Perspective,
            "inventory" => return Self::Inventory,
            "virtual_kb" => return Self::Keyboard,
            "system_ime" => return Self::Ime,
            "virtual_mouse" => return Self::Mouse,
            _ => {}
        }
        match binding {
            OverlayBinding::Key {
                primary: GLFW_KEY_SPACE,
                ..
            } => Self::Jump,
            OverlayBinding::Key {
                primary: GLFW_KEY_LEFT_SHIFT | GLFW_KEY_RIGHT_SHIFT,
                ..
            } => Self::Sneak,
            OverlayBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL | GLFW_KEY_RIGHT_CONTROL,
                ..
            } => Self::Sprint,
            OverlayBinding::MouseButton {
                button: GLFW_MOUSE_LEFT,
            } => Self::Attack,
            OverlayBinding::MouseButton {
                button: GLFW_MOUSE_RIGHT,
            } => Self::UseItem,
            OverlayBinding::Key {
                primary: GLFW_KEY_Q,
                ..
            } => Self::Drop,
            OverlayBinding::Key {
                primary: GLFW_KEY_F,
                ..
            } => Self::Offhand,
            OverlayBinding::Key {
                primary: GLFW_KEY_ESCAPE,
                ..
            } => Self::Pause,
            OverlayBinding::OpenChat => Self::Chat,
            OverlayBinding::Key {
                primary: GLFW_KEY_F5,
                ..
            } => Self::Perspective,
            OverlayBinding::Key {
                primary: GLFW_KEY_E,
                ..
            } => Self::Inventory,
            OverlayBinding::ToggleKeyboard => Self::Keyboard,
            OverlayBinding::OpenIme => Self::Ime,
            OverlayBinding::ToggleVirtualMouse => Self::Mouse,
            _ => Self::TextOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayShape {
    Dpad,
    Joystick,
    Round,
    Rect,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayVisibility {
    #[default]
    Always,
    InGameOnly,
    GuiOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlayBinding {
    Key {
        primary: i32,
        #[serde(default)]
        secondary: i32,
    },
    MouseButton {
        button: i32,
    },
    ScrollUp,
    ScrollDown,
    OpenChat,
    ToggleVirtualMouse,
    ToggleKeyboard,
    OpenIme,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlayButton {
    pub id: String,
    pub label: String,
    pub x_norm: f32,
    pub y_norm: f32,
    pub width_dp: f32,
    pub height_dp: f32,
    pub scale: f32,
    pub opacity: f32,
    #[serde(default)]
    pub toggle_mode: bool,
    #[serde(default)]
    pub visibility: OverlayVisibility,
    pub shape: OverlayShape,
    #[serde(default)]
    pub icon: OverlayIcon,
    pub binding: OverlayBinding,
}

impl OverlayButton {
    fn is_visible_for_mode(&self, in_gui: bool) -> bool {
        match self.visibility {
            OverlayVisibility::Always => true,
            OverlayVisibility::InGameOnly => !in_gui,
            OverlayVisibility::GuiOnly => in_gui,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlayLayout {
    pub version: u32,
    pub mouse_sensitivity: f32,
    #[serde(default = "default_true")]
    pub direct_touch_gui: bool,
    #[serde(default)]
    pub preset: OverlayPreset,
    #[serde(default = "default_true")]
    pub bedrock_icon_style: bool,
    #[serde(default)]
    pub swap_jump_sneak: bool,
    pub buttons: Vec<OverlayButton>,
}

impl Default for OverlayLayout {
    fn default() -> Self {
        Self::bedrock_default()
    }
}

impl OverlayLayout {
    pub fn bedrock_default() -> Self {
        Self::from_preset(OverlayPreset::JoystickAim)
    }

    pub fn from_preset(preset: OverlayPreset) -> Self {
        match preset {
            OverlayPreset::JoystickAim => Self::bedrock_joystick_default(),
            OverlayPreset::DpadAction => Self::bedrock_dpad_default(),
            OverlayPreset::ClassicTouch => Self::bedrock_classic_touch_default(),
        }
    }

    fn push_bedrock_hotbar(buttons: &mut Vec<OverlayButton>) {
        let hotbar_start_x = 0.25_f32;
        let hotbar_step_x = 0.052_f32;
        for idx in 0..9_i32 {
            let slot_num = idx + 1;
            buttons.push(OverlayButton {
                id: format!("hotbar_{slot_num}"),
                label: slot_num.to_string(),
                x_norm: hotbar_start_x + (idx as f32) * hotbar_step_x,
                y_norm: 0.935,
                width_dp: 32.0,
                height_dp: 30.0,
                scale: 1.0,
                opacity: 0.78,
                toggle_mode: false,
                visibility: OverlayVisibility::InGameOnly,
                shape: OverlayShape::Rect,
                icon: OverlayIcon::TextOnly,
                binding: OverlayBinding::Key {
                    primary: GLFW_KEY_1 + idx,
                    secondary: 0,
                },
            });
        }
        buttons.push(OverlayButton {
            id: "inventory".into(),
            label: "•••".into(),
            x_norm: hotbar_start_x + 9.0 * hotbar_step_x + 0.008,
            y_norm: 0.935,
            width_dp: 38.0,
            height_dp: 30.0,
            scale: 1.0,
            opacity: 0.84,
            toggle_mode: false,
            visibility: OverlayVisibility::Always,
            shape: OverlayShape::Rect,
            icon: OverlayIcon::Inventory,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_E,
                secondary: 0,
            },
        });
    }

    fn push_bedrock_top_bar(buttons: &mut Vec<OverlayButton>, minimal: bool) {
        let full_items: &[(&str, &str, f32, OverlayIcon, OverlayBinding)] = &[
            (
                "pause_esc",
                "ESC",
                0.22,
                OverlayIcon::Pause,
                OverlayBinding::Key {
                    primary: GLFW_KEY_ESCAPE,
                    secondary: 0,
                },
            ),
            (
                "open_chat",
                "Chat",
                0.30,
                OverlayIcon::Chat,
                OverlayBinding::OpenChat,
            ),
            (
                "camera_f5",
                "F5",
                0.38,
                OverlayIcon::Perspective,
                OverlayBinding::Key {
                    primary: GLFW_KEY_F5,
                    secondary: 0,
                },
            ),
            (
                "virtual_kb",
                "KB",
                0.46,
                OverlayIcon::Keyboard,
                OverlayBinding::ToggleKeyboard,
            ),
            (
                "system_ime",
                "IME",
                0.54,
                OverlayIcon::Ime,
                OverlayBinding::OpenIme,
            ),
            (
                "debug_f3",
                "F3",
                0.62,
                OverlayIcon::TextOnly,
                OverlayBinding::Key {
                    primary: GLFW_KEY_F3,
                    secondary: 0,
                },
            ),
            (
                "player_tab",
                "Tab",
                0.70,
                OverlayIcon::TextOnly,
                OverlayBinding::Key {
                    primary: GLFW_KEY_TAB,
                    secondary: 0,
                },
            ),
            (
                "virtual_mouse",
                "Chuột",
                0.78,
                OverlayIcon::Mouse,
                OverlayBinding::ToggleVirtualMouse,
            ),
        ];
        let minimal_items: &[(&str, &str, f32, OverlayIcon, OverlayBinding)] = &[
            (
                "pause_esc",
                "ESC",
                0.30,
                OverlayIcon::Pause,
                OverlayBinding::Key {
                    primary: GLFW_KEY_ESCAPE,
                    secondary: 0,
                },
            ),
            (
                "open_chat",
                "Chat",
                0.38,
                OverlayIcon::Chat,
                OverlayBinding::OpenChat,
            ),
            (
                "camera_f5",
                "F5",
                0.46,
                OverlayIcon::Perspective,
                OverlayBinding::Key {
                    primary: GLFW_KEY_F5,
                    secondary: 0,
                },
            ),
            (
                "virtual_kb",
                "KB",
                0.54,
                OverlayIcon::Keyboard,
                OverlayBinding::ToggleKeyboard,
            ),
            (
                "system_ime",
                "IME",
                0.62,
                OverlayIcon::Ime,
                OverlayBinding::OpenIme,
            ),
            (
                "virtual_mouse",
                "Chuột",
                0.70,
                OverlayIcon::Mouse,
                OverlayBinding::ToggleVirtualMouse,
            ),
        ];
        let items = if minimal { minimal_items } else { full_items };
        for (id, label, x_norm, icon, binding) in items {
            buttons.push(OverlayButton {
                id: (*id).into(),
                label: (*label).into(),
                x_norm: *x_norm,
                y_norm: 0.065,
                width_dp: 38.0,
                height_dp: 30.0,
                scale: 1.0,
                opacity: 0.78,
                toggle_mode: false,
                visibility: OverlayVisibility::Always,
                shape: OverlayShape::Rect,
                icon: *icon,
                binding: *binding,
            });
        }
    }

    pub fn bedrock_joystick_default() -> Self {
        let mut buttons = Vec::with_capacity(28);
        buttons.push(OverlayButton {
            id: "bedrock_dpad".into(),
            label: "Di chuyển".into(),
            x_norm: 0.125,
            y_norm: 0.65,
            width_dp: 134.0,
            height_dp: 134.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Joystick,
            icon: OverlayIcon::Auto,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_W,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "sprint".into(),
            label: "Chạy".into(),
            x_norm: 0.24,
            y_norm: 0.44,
            width_dp: 44.0,
            height_dp: 44.0,
            scale: 1.0,
            opacity: 0.78,
            toggle_mode: true,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Sprint,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "drop".into(),
            label: "Vứt".into(),
            x_norm: 0.08,
            y_norm: 0.39,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Drop,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_Q,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "jump".into(),
            label: "Nhảy".into(),
            x_norm: 0.90,
            y_norm: 0.72,
            width_dp: 62.0,
            height_dp: 62.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Jump,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_SPACE,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "sneak".into(),
            label: "Ngồi".into(),
            x_norm: 0.90,
            y_norm: 0.50,
            width_dp: 50.0,
            height_dp: 50.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: true,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Sneak,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_LEFT_SHIFT,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "attack".into(),
            label: "Đánh".into(),
            x_norm: 0.785,
            y_norm: 0.74,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Attack,
            binding: OverlayBinding::MouseButton {
                button: GLFW_MOUSE_LEFT,
            },
        });
        buttons.push(OverlayButton {
            id: "use_item".into(),
            label: "Đặt".into(),
            x_norm: 0.795,
            y_norm: 0.53,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::UseItem,
            binding: OverlayBinding::MouseButton {
                button: GLFW_MOUSE_RIGHT,
            },
        });
        buttons.push(OverlayButton {
            id: "offhand".into(),
            label: "Tay phụ".into(),
            x_norm: 0.70,
            y_norm: 0.54,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Offhand,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_F,
                secondary: 0,
            },
        });
        Self::push_bedrock_hotbar(&mut buttons);
        Self::push_bedrock_top_bar(&mut buttons, false);
        Self {
            version: 3,
            mouse_sensitivity: 1.35,
            direct_touch_gui: true,
            preset: OverlayPreset::JoystickAim,
            bedrock_icon_style: true,
            swap_jump_sneak: false,
            buttons,
        }
    }

    pub fn bedrock_dpad_default() -> Self {
        let mut buttons = Vec::with_capacity(28);
        buttons.push(OverlayButton {
            id: "bedrock_dpad".into(),
            label: "Di chuyển".into(),
            x_norm: 0.12,
            y_norm: 0.65,
            width_dp: 144.0,
            height_dp: 144.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Dpad,
            icon: OverlayIcon::Auto,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_W,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "sprint".into(),
            label: "Chạy".into(),
            x_norm: 0.24,
            y_norm: 0.45,
            width_dp: 44.0,
            height_dp: 44.0,
            scale: 1.0,
            opacity: 0.78,
            toggle_mode: true,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Sprint,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "jump".into(),
            label: "Nhảy".into(),
            x_norm: 0.90,
            y_norm: 0.72,
            width_dp: 62.0,
            height_dp: 62.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Jump,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_SPACE,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "attack".into(),
            label: "Đánh".into(),
            x_norm: 0.785,
            y_norm: 0.75,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Attack,
            binding: OverlayBinding::MouseButton {
                button: GLFW_MOUSE_LEFT,
            },
        });
        buttons.push(OverlayButton {
            id: "use_item".into(),
            label: "Đặt".into(),
            x_norm: 0.84,
            y_norm: 0.53,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::UseItem,
            binding: OverlayBinding::MouseButton {
                button: GLFW_MOUSE_RIGHT,
            },
        });
        buttons.push(OverlayButton {
            id: "drop".into(),
            label: "Vứt".into(),
            x_norm: 0.73,
            y_norm: 0.55,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Drop,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_Q,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "offhand".into(),
            label: "Tay phụ".into(),
            x_norm: 0.92,
            y_norm: 0.45,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Offhand,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_F,
                secondary: 0,
            },
        });
        Self::push_bedrock_hotbar(&mut buttons);
        Self::push_bedrock_top_bar(&mut buttons, false);
        Self {
            version: 3,
            mouse_sensitivity: 1.35,
            direct_touch_gui: true,
            preset: OverlayPreset::DpadAction,
            bedrock_icon_style: true,
            swap_jump_sneak: false,
            buttons,
        }
    }

    pub fn bedrock_classic_touch_default() -> Self {
        let mut buttons = Vec::with_capacity(22);
        buttons.push(OverlayButton {
            id: "bedrock_dpad".into(),
            label: "Di chuyển".into(),
            x_norm: 0.125,
            y_norm: 0.66,
            width_dp: 150.0,
            height_dp: 150.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Dpad,
            icon: OverlayIcon::Auto,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_W,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "jump".into(),
            label: "Nhảy".into(),
            x_norm: 0.89,
            y_norm: 0.70,
            width_dp: 66.0,
            height_dp: 66.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Jump,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_SPACE,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "sprint".into(),
            label: "Chạy".into(),
            x_norm: 0.89,
            y_norm: 0.48,
            width_dp: 46.0,
            height_dp: 46.0,
            scale: 1.0,
            opacity: 0.78,
            toggle_mode: true,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Sprint,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL,
                secondary: 0,
            },
        });
        buttons.push(OverlayButton {
            id: "drop".into(),
            label: "Vứt".into(),
            x_norm: 0.77,
            y_norm: 0.73,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.75,
            toggle_mode: false,
            visibility: OverlayVisibility::InGameOnly,
            shape: OverlayShape::Round,
            icon: OverlayIcon::Drop,
            binding: OverlayBinding::Key {
                primary: GLFW_KEY_Q,
                secondary: 0,
            },
        });
        Self::push_bedrock_hotbar(&mut buttons);
        Self::push_bedrock_top_bar(&mut buttons, true);
        Self {
            version: 3,
            mouse_sensitivity: 1.35,
            direct_touch_gui: true,
            preset: OverlayPreset::ClassicTouch,
            bedrock_icon_style: true,
            swap_jump_sneak: false,
            buttons,
        }
    }

    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::bedrock_default();
        };
        let Ok(mut parsed) = serde_json::from_str::<Self>(&raw) else {
            return Self::bedrock_default();
        };
        if parsed.version < 2 {
            for btn in &mut parsed.buttons {
                if matches!(
                    btn.id.as_str(),
                    "bedrock_dpad" | "sprint" | "jump" | "attack" | "use_item" | "drop" | "offhand"
                ) || btn.id.starts_with("hotbar_")
                {
                    btn.visibility = OverlayVisibility::InGameOnly;
                }
            }
            if !parsed
                .buttons
                .iter()
                .any(|b| matches!(b.binding, OverlayBinding::ToggleKeyboard))
            {
                parsed.buttons.push(OverlayButton {
                    id: "virtual_kb".into(),
                    label: "KB".into(),
                    x_norm: 0.46,
                    y_norm: 0.065,
                    width_dp: 38.0,
                    height_dp: 30.0,
                    scale: 1.0,
                    opacity: 0.78,
                    toggle_mode: false,
                    visibility: OverlayVisibility::Always,
                    shape: OverlayShape::Rect,
                    icon: OverlayIcon::Keyboard,
                    binding: OverlayBinding::ToggleKeyboard,
                });
            }
            if !parsed
                .buttons
                .iter()
                .any(|b| matches!(b.binding, OverlayBinding::OpenIme))
            {
                parsed.buttons.push(OverlayButton {
                    id: "system_ime".into(),
                    label: "IME".into(),
                    x_norm: 0.54,
                    y_norm: 0.065,
                    width_dp: 38.0,
                    height_dp: 30.0,
                    scale: 1.0,
                    opacity: 0.78,
                    toggle_mode: false,
                    visibility: OverlayVisibility::Always,
                    shape: OverlayShape::Rect,
                    icon: OverlayIcon::Ime,
                    binding: OverlayBinding::OpenIme,
                });
            }
            parsed.version = 2;
        }
        if parsed.version < 3 {
            parsed.bedrock_icon_style = true;
            parsed.preset = if parsed
                .buttons
                .iter()
                .any(|b| b.id == "bedrock_dpad" && b.shape == OverlayShape::Joystick)
            {
                OverlayPreset::JoystickAim
            } else if parsed.buttons.iter().any(|b| b.id == "attack") {
                OverlayPreset::DpadAction
            } else {
                OverlayPreset::ClassicTouch
            };
            parsed.version = 3;
        }
        if !parsed.mouse_sensitivity.is_finite() {
            parsed.mouse_sensitivity = 1.35;
        }
        parsed.mouse_sensitivity = parsed.mouse_sensitivity.clamp(0.25, 4.0);
        if parsed.buttons.is_empty() {
            return Self::bedrock_default();
        }
        parsed
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RectPx {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl RectPx {
    fn from_center(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self {
            l: cx - w * 0.5,
            t: cy - h * 0.5,
            r: cx + w * 0.5,
            b: cy + h * 0.5,
        }
    }

    fn width(self) -> f32 {
        (self.r - self.l).max(0.0)
    }

    fn height(self) -> f32 {
        (self.b - self.t).max(0.0)
    }

    fn center(self) -> (f32, f32) {
        ((self.l + self.r) * 0.5, (self.t + self.b) * 0.5)
    }

    fn expand(self, pad: f32) -> Self {
        Self {
            l: self.l - pad,
            t: self.t - pad,
            r: self.r + pad,
            b: self.b + pad,
        }
    }

    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.l && x <= self.r && y >= self.t && y <= self.b
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StickyModState {
    Off,
    OneShot,
    Locked,
}

impl StickyModState {
    fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    fn cycle(self) -> Self {
        match self {
            Self::Off => Self::OneShot,
            Self::OneShot => Self::Locked,
            Self::Locked => Self::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KbLayer {
    Abc,
    FnSym,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VKeyAction {
    Key {
        keycode: i32,
        normal: Option<char>,
        shifted: Option<char>,
    },
    Combo {
        mod_key: i32,
        key: i32,
    },
    StickyShift,
    StickyCtrl,
    StickyAlt,
    SwitchLayer(KbLayer),
    OpenIme,
    CloseKeyboard,
}

#[derive(Debug, Clone, Copy)]
struct VKeySpec {
    label: &'static str,
    shifted_label: Option<&'static str>,
    weight: f32,
    action: VKeyAction,
}

const fn vk_char(
    label: &'static str,
    shifted_label: &'static str,
    keycode: i32,
    normal: char,
    shifted: char,
) -> VKeySpec {
    VKeySpec {
        label,
        shifted_label: Some(shifted_label),
        weight: 1.0,
        action: VKeyAction::Key {
            keycode,
            normal: Some(normal),
            shifted: Some(shifted),
        },
    }
}

const fn vk_sym(label: &'static str, keycode: i32, ch: char) -> VKeySpec {
    VKeySpec {
        label,
        shifted_label: None,
        weight: 1.0,
        action: VKeyAction::Key {
            keycode,
            normal: Some(ch),
            shifted: Some(ch),
        },
    }
}

const fn vk_special(label: &'static str, weight: f32, keycode: i32) -> VKeySpec {
    VKeySpec {
        label,
        shifted_label: None,
        weight,
        action: VKeyAction::Key {
            keycode,
            normal: None,
            shifted: None,
        },
    }
}

const fn vk_combo(label: &'static str, weight: f32, mod_key: i32, key: i32) -> VKeySpec {
    VKeySpec {
        label,
        shifted_label: None,
        weight,
        action: VKeyAction::Combo { mod_key, key },
    }
}

const ABC_ROWS: &[&[VKeySpec]] = &[
    &[
        vk_special("ESC", 1.1, GLFW_KEY_ESCAPE),
        vk_special("TAB", 1.1, GLFW_KEY_TAB),
        vk_special("F1", 0.9, GLFW_KEY_F1),
        vk_special("F2", 0.9, GLFW_KEY_F2),
        vk_special("F3", 0.9, GLFW_KEY_F3),
        vk_special("F5", 0.9, GLFW_KEY_F5),
        vk_special("F11", 1.0, GLFW_KEY_F11),
        vk_special("↑", 0.9, GLFW_KEY_UP),
        vk_special("↓", 0.9, GLFW_KEY_DOWN),
        vk_special("←", 0.9, GLFW_KEY_LEFT),
        vk_special("→", 0.9, GLFW_KEY_RIGHT),
        VKeySpec {
            label: "IME",
            shifted_label: None,
            weight: 1.1,
            action: VKeyAction::OpenIme,
        },
        VKeySpec {
            label: "✕",
            shifted_label: None,
            weight: 0.9,
            action: VKeyAction::CloseKeyboard,
        },
    ],
    &[
        vk_char("1", "!", GLFW_KEY_1, '1', '!'),
        vk_char("2", "@", GLFW_KEY_2, '2', '@'),
        vk_char("3", "#", GLFW_KEY_3, '3', '#'),
        vk_char("4", "$", GLFW_KEY_4, '4', '$'),
        vk_char("5", "%", GLFW_KEY_5, '5', '%'),
        vk_char("6", "^", GLFW_KEY_6, '6', '^'),
        vk_char("7", "&", GLFW_KEY_7, '7', '&'),
        vk_char("8", "*", GLFW_KEY_8, '8', '*'),
        vk_char("9", "(", GLFW_KEY_9, '9', '('),
        vk_char("0", ")", GLFW_KEY_0, '0', ')'),
        vk_char("-", "_", GLFW_KEY_MINUS, '-', '_'),
        vk_char("=", "+", GLFW_KEY_EQUAL, '=', '+'),
        vk_special("⌫", 1.5, GLFW_KEY_BACKSPACE),
    ],
    &[
        vk_char("q", "Q", GLFW_KEY_Q, 'q', 'Q'),
        vk_char("w", "W", GLFW_KEY_W, 'w', 'W'),
        vk_char("e", "E", GLFW_KEY_E, 'e', 'E'),
        vk_char("r", "R", GLFW_KEY_R, 'r', 'R'),
        vk_char("t", "T", GLFW_KEY_T, 't', 'T'),
        vk_char("y", "Y", GLFW_KEY_Y, 'y', 'Y'),
        vk_char("u", "U", GLFW_KEY_U, 'u', 'U'),
        vk_char("i", "I", GLFW_KEY_I, 'i', 'I'),
        vk_char("o", "O", GLFW_KEY_O, 'o', 'O'),
        vk_char("p", "P", GLFW_KEY_P, 'p', 'P'),
        vk_char("/", "?", GLFW_KEY_SLASH, '/', '?'),
    ],
    &[
        VKeySpec {
            label: "⇧",
            shifted_label: None,
            weight: 1.4,
            action: VKeyAction::StickyShift,
        },
        vk_char("a", "A", GLFW_KEY_A, 'a', 'A'),
        vk_char("s", "S", GLFW_KEY_S, 's', 'S'),
        vk_char("d", "D", GLFW_KEY_D, 'd', 'D'),
        vk_char("f", "F", GLFW_KEY_F, 'f', 'F'),
        vk_char("g", "G", GLFW_KEY_G, 'g', 'G'),
        vk_char("h", "H", GLFW_KEY_H, 'h', 'H'),
        vk_char("j", "J", GLFW_KEY_J, 'j', 'J'),
        vk_char("k", "K", GLFW_KEY_K, 'k', 'K'),
        vk_char("l", "L", GLFW_KEY_L, 'l', 'L'),
        vk_special("↵", 1.6, GLFW_KEY_ENTER),
    ],
    &[
        VKeySpec {
            label: "CTRL",
            shifted_label: None,
            weight: 1.3,
            action: VKeyAction::StickyCtrl,
        },
        VKeySpec {
            label: "ALT",
            shifted_label: None,
            weight: 1.1,
            action: VKeyAction::StickyAlt,
        },
        VKeySpec {
            label: "Fn/Sym",
            shifted_label: None,
            weight: 1.4,
            action: VKeyAction::SwitchLayer(KbLayer::FnSym),
        },
        vk_char("z", "Z", GLFW_KEY_Z, 'z', 'Z'),
        vk_char("x", "X", GLFW_KEY_X, 'x', 'X'),
        vk_char("c", "C", GLFW_KEY_C, 'c', 'C'),
        vk_char("v", "V", GLFW_KEY_V, 'v', 'V'),
        vk_char("b", "B", GLFW_KEY_B, 'b', 'B'),
        vk_char("n", "N", GLFW_KEY_N, 'n', 'N'),
        vk_char("m", "M", GLFW_KEY_M, 'm', 'M'),
        vk_char(".", ">", GLFW_KEY_PERIOD, '.', '>'),
        vk_special("DEL", 1.1, GLFW_KEY_DELETE),
    ],
    &[
        vk_char(",", "<", GLFW_KEY_COMMA, ',', '<'),
        vk_char(":", ";", GLFW_KEY_SEMICOLON, ':', ';'),
        VKeySpec {
            label: "SPACE",
            shifted_label: None,
            weight: 5.5,
            action: VKeyAction::Key {
                keycode: GLFW_KEY_SPACE,
                normal: Some(' '),
                shifted: Some(' '),
            },
        },
        vk_char("_", "-", GLFW_KEY_MINUS, '_', '-'),
        vk_char("/", "?", GLFW_KEY_SLASH, '/', '?'),
        vk_special("↵", 1.8, GLFW_KEY_ENTER),
    ],
];

const FN_SYM_ROWS: &[&[VKeySpec]] = &[
    &[
        vk_special("F1", 1.0, GLFW_KEY_F1),
        vk_special("F2", 1.0, GLFW_KEY_F2),
        vk_special("F3", 1.0, GLFW_KEY_F3),
        vk_special("F4", 1.0, GLFW_KEY_F4),
        vk_special("F5", 1.0, GLFW_KEY_F5),
        vk_special("F6", 1.0, GLFW_KEY_F6),
        vk_special("F7", 1.0, GLFW_KEY_F7),
        vk_special("F8", 1.0, GLFW_KEY_F8),
        vk_special("F9", 1.0, GLFW_KEY_F9),
        vk_special("F10", 1.0, GLFW_KEY_F10),
        vk_special("F11", 1.0, GLFW_KEY_F11),
        vk_special("F12", 1.0, GLFW_KEY_F12),
        VKeySpec {
            label: "✕",
            shifted_label: None,
            weight: 1.0,
            action: VKeyAction::CloseKeyboard,
        },
    ],
    &[
        vk_sym("~", GLFW_KEY_GRAVE_ACCENT, '~'),
        vk_sym("`", GLFW_KEY_GRAVE_ACCENT, '`'),
        vk_sym("!", GLFW_KEY_1, '!'),
        vk_sym("@", GLFW_KEY_2, '@'),
        vk_sym("#", GLFW_KEY_3, '#'),
        vk_sym("$", GLFW_KEY_4, '$'),
        vk_sym("%", GLFW_KEY_5, '%'),
        vk_sym("^", GLFW_KEY_6, '^'),
        vk_sym("&", GLFW_KEY_7, '&'),
        vk_sym("*", GLFW_KEY_8, '*'),
        vk_sym("(", GLFW_KEY_9, '('),
        vk_sym(")", GLFW_KEY_0, ')'),
        vk_special("⌫", 1.5, GLFW_KEY_BACKSPACE),
    ],
    &[
        vk_sym("[", GLFW_KEY_LEFT_BRACKET, '['),
        vk_sym("]", GLFW_KEY_RIGHT_BRACKET, ']'),
        vk_sym("{", GLFW_KEY_LEFT_BRACKET, '{'),
        vk_sym("}", GLFW_KEY_RIGHT_BRACKET, '}'),
        vk_sym("\\", GLFW_KEY_BACKSLASH, '\\'),
        vk_sym("|", GLFW_KEY_BACKSLASH, '|'),
        vk_sym(";", GLFW_KEY_SEMICOLON, ';'),
        vk_sym("'", GLFW_KEY_APOSTROPHE, '\''),
        vk_sym("\"", GLFW_KEY_APOSTROPHE, '"'),
        vk_sym("<", GLFW_KEY_COMMA, '<'),
        vk_sym(">", GLFW_KEY_PERIOD, '>'),
        vk_sym("?", GLFW_KEY_SLASH, '?'),
    ],
    &[
        vk_special("HOME", 1.2, GLFW_KEY_HOME),
        vk_special("END", 1.2, GLFW_KEY_END),
        vk_special("PGUP", 1.2, GLFW_KEY_PAGE_UP),
        vk_special("PGDN", 1.2, GLFW_KEY_PAGE_DOWN),
        vk_special("INS", 1.0, GLFW_KEY_INSERT),
        vk_combo("F3+G", 1.3, GLFW_KEY_F3, GLFW_KEY_G),
        vk_combo("F3+B", 1.3, GLFW_KEY_F3, GLFW_KEY_B),
        vk_combo("F3+H", 1.3, GLFW_KEY_F3, GLFW_KEY_H),
        vk_combo("F3+A", 1.3, GLFW_KEY_F3, GLFW_KEY_A),
        vk_special("↵", 1.4, GLFW_KEY_ENTER),
    ],
    &[
        VKeySpec {
            label: "CTRL",
            shifted_label: None,
            weight: 1.2,
            action: VKeyAction::StickyCtrl,
        },
        VKeySpec {
            label: "ALT",
            shifted_label: None,
            weight: 1.0,
            action: VKeyAction::StickyAlt,
        },
        VKeySpec {
            label: "ABC",
            shifted_label: None,
            weight: 1.3,
            action: VKeyAction::SwitchLayer(KbLayer::Abc),
        },
        vk_combo("Ctrl+A", 1.4, GLFW_KEY_LEFT_CONTROL, GLFW_KEY_A),
        vk_combo("Ctrl+C", 1.4, GLFW_KEY_LEFT_CONTROL, GLFW_KEY_C),
        vk_combo("Ctrl+V", 1.4, GLFW_KEY_LEFT_CONTROL, GLFW_KEY_V),
        VKeySpec {
            label: "SPACE",
            shifted_label: None,
            weight: 2.5,
            action: VKeyAction::Key {
                keycode: GLFW_KEY_SPACE,
                normal: Some(' '),
                shifted: Some(' '),
            },
        },
        VKeySpec {
            label: "IME",
            shifted_label: None,
            weight: 1.2,
            action: VKeyAction::OpenIme,
        },
    ],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MouseDockBtn {
    Left,
    Right,
    DragLock,
    ShiftToggle,
    ScrollUp,
    ScrollDown,
}

#[derive(Debug, Clone, Copy)]
enum PointerRole {
    Control {
        button_idx: usize,
        last_x: f32,
        last_y: f32,
        started_in_dpad_center: bool,
    },
    VirtualKey {
        row: usize,
        col: usize,
        held_keycode: i32,
    },
    MouseDock {
        btn: MouseDockBtn,
    },
    QuickOrb {
        start_x: f32,
        start_y: f32,
        orb_start_x: f32,
        orb_start_y: f32,
        dragged: bool,
    },
    GuiDirectTouch {
        start_x: f32,
        start_y: f32,
        last_x: f32,
        last_y: f32,
        started_ms: i64,
        dragging_left: bool,
        holding_right: bool,
    },
    Trackpad {
        start_x: f32,
        start_y: f32,
        last_x: f32,
        last_y: f32,
        started_ms: i64,
        hold_triggered: bool,
        holding_left_break: bool,
    },
}

#[derive(Debug, Clone, Copy)]
enum TimedReleaseTarget {
    Key(i32),
    Mouse(i32),
}

#[derive(Debug, Clone, Copy)]
struct TimedRelease {
    due_ms: i64,
    target: TimedReleaseTarget,
}

#[derive(Debug, Clone, Default)]
pub struct OverlayRenderBatch {
    pub ints: Vec<i32>,
    pub floats: Vec<f32>,
    pub strings: Vec<String>,
}

impl OverlayRenderBatch {
    fn push_round_rect(
        &mut self,
        rect: RectPx,
        radius: f32,
        fill_argb: i32,
        stroke_argb: i32,
        stroke_w: f32,
    ) {
        self.ints
            .extend_from_slice(&[DRAW_OP_ROUND_RECT, fill_argb, stroke_argb, -1]);
        self.floats
            .extend_from_slice(&[rect.l, rect.t, rect.r, rect.b, radius, stroke_w]);
    }

    fn push_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        fill_argb: i32,
        stroke_argb: i32,
        stroke_w: f32,
    ) {
        self.ints
            .extend_from_slice(&[DRAW_OP_CIRCLE, fill_argb, stroke_argb, -1]);
        self.floats
            .extend_from_slice(&[cx, cy, radius, 0.0, 0.0, stroke_w]);
    }

    fn push_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, stroke_argb: i32, stroke_w: f32) {
        self.ints
            .extend_from_slice(&[DRAW_OP_LINE, 0, stroke_argb, -1]);
        self.floats
            .extend_from_slice(&[x0, y0, x1, y1, 0.0, stroke_w]);
    }

    fn push_triangle(
        &mut self,
        p0: (f32, f32),
        p1: (f32, f32),
        p2: (f32, f32),
        fill_argb: i32,
        stroke_argb: i32,
    ) {
        self.ints
            .extend_from_slice(&[DRAW_OP_TRIANGLE, fill_argb, stroke_argb, -1]);
        self.floats
            .extend_from_slice(&[p0.0, p0.1, p1.0, p1.1, p2.0, p2.1]);
    }

    fn push_cursor_arrow(&mut self, x: f32, y: f32, scale: f32, fill_argb: i32, stroke_argb: i32) {
        self.ints
            .extend_from_slice(&[DRAW_OP_CURSOR_ARROW, fill_argb, stroke_argb, -1]);
        self.floats.extend_from_slice(&[x, y, scale, 0.0, 0.0, 0.0]);
    }

    fn push_text(&mut self, cx: f32, cy: f32, text_size: f32, color_argb: i32, text: &str) {
        let str_idx = self.strings.len() as i32;
        self.strings.push(text.to_string());
        self.ints
            .extend_from_slice(&[DRAW_OP_TEXT, color_argb, 0, str_idx]);
        self.floats
            .extend_from_slice(&[cx, cy, text_size, 0.0, 0.0, 0.0]);
    }
}

fn argb(a: u8, r: u8, g: u8, b: u8) -> i32 {
    (((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)) as i32
}

pub struct OverlayEngine {
    pub layout: OverlayLayout,
    controls_path: Option<PathBuf>,
    view_w: f32,
    view_h: f32,
    density: f32,
    safe_l: f32,
    safe_t: f32,
    safe_r: f32,
    safe_b: f32,
    fb_w: f32,
    fb_h: f32,
    grabbing: bool,
    controls_hidden: bool,
    virtual_mouse_forced: bool,
    keyboard_open: bool,
    ime_open: bool,
    kb_layer: KbLayer,
    sticky_shift: StickyModState,
    sticky_ctrl: StickyModState,
    sticky_alt: StickyModState,
    cursor_norm: (f32, f32),
    camera_accum: (f32, f32),
    mouse_drag_lock: bool,
    gui_shift_lock: bool,
    crouch_toggled: bool,
    toggled_button_ids: HashSet<String>,
    pointers: HashMap<i32, PointerRole>,
    prev_held_keys: HashSet<i32>,
    prev_held_mouse: HashSet<i32>,
    active_dpad_cells: HashSet<(usize, usize)>,
    joystick_knob_offset: (f32, f32),
    timed_releases: Vec<TimedRelease>,
    orb_pos_norm: (f32, f32),
    pending_wire: Vec<String>,
}

impl Default for OverlayEngine {
    fn default() -> Self {
        Self::new(OverlayLayout::bedrock_default())
    }
}

impl OverlayEngine {
    pub fn new(layout: OverlayLayout) -> Self {
        Self {
            layout,
            controls_path: None,
            view_w: 1920.0,
            view_h: 1080.0,
            density: 2.5,
            safe_l: 0.0,
            safe_t: 0.0,
            safe_r: 0.0,
            safe_b: 0.0,
            fb_w: 1280.0,
            fb_h: 720.0,
            grabbing: false,
            controls_hidden: false,
            virtual_mouse_forced: false,
            keyboard_open: false,
            ime_open: false,
            kb_layer: KbLayer::Abc,
            sticky_shift: StickyModState::Off,
            sticky_ctrl: StickyModState::Off,
            sticky_alt: StickyModState::Off,
            cursor_norm: (0.5, 0.5),
            camera_accum: (640.0, 360.0),
            mouse_drag_lock: false,
            gui_shift_lock: false,
            crouch_toggled: false,
            toggled_button_ids: HashSet::new(),
            pointers: HashMap::new(),
            prev_held_keys: HashSet::new(),
            prev_held_mouse: HashSet::new(),
            active_dpad_cells: HashSet::new(),
            joystick_knob_offset: (0.0, 0.0),
            timed_releases: Vec::new(),
            orb_pos_norm: (0.94, 0.08),
            pending_wire: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure_viewport(
        &mut self,
        view_w: f32,
        view_h: f32,
        density: f32,
        safe_l: f32,
        safe_t: f32,
        safe_r: f32,
        safe_b: f32,
    ) {
        if view_w > 1.0 && view_h > 1.0 {
            self.view_w = view_w;
            self.view_h = view_h;
        }
        if density > 0.5 && density.is_finite() {
            self.density = density;
        }
        self.safe_l = safe_l.max(0.0);
        self.safe_t = safe_t.max(0.0);
        self.safe_r = safe_r.max(0.0);
        self.safe_b = safe_b.max(0.0);
    }

    pub fn set_framebuffer_size(&mut self, fb_w: i32, fb_h: i32) {
        if fb_w >= 320 && fb_h >= 240 {
            self.fb_w = fb_w as f32;
            self.fb_h = fb_h as f32;
        }
    }

    pub fn set_controls_path_and_reload(&mut self, path: PathBuf) {
        self.layout = OverlayLayout::load_from_path(&path);
        self.controls_path = Some(path);
    }

    pub fn reload_controls_from_disk(&mut self) {
        if let Some(ref p) = self.controls_path {
            self.layout = OverlayLayout::load_from_path(p);
        }
    }

    pub fn set_ime_open(&mut self, open: bool) {
        self.ime_open = open;
    }

    pub fn is_keyboard_or_ime_open(&self) -> bool {
        self.keyboard_open || self.ime_open
    }

    pub fn is_grabbing(&self) -> bool {
        self.grabbing
    }

    pub fn take_wire_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_wire)
    }

    fn emit_wire(&mut self, line: String) {
        self.pending_wire.push(line);
    }

    fn emit_key(&mut self, keycode: i32, down: bool) {
        if keycode > 0 {
            self.emit_wire(format!("K {keycode} {}\n", if down { 1 } else { 0 }));
        }
    }

    fn emit_char(&mut self, ch: char, mods: i32) {
        self.emit_wire(format!("C {} {mods}\n", ch as u32));
    }

    fn emit_mouse_button(&mut self, button: i32, down: bool) {
        self.emit_wire(format!("M {button} {}\n", if down { 1 } else { 0 }));
    }

    fn emit_cursor_pos(&mut self, x: f32, y: f32) {
        self.emit_wire(format!("P {x:.2} {y:.2}\n"));
    }

    fn emit_scroll(&mut self, dx: f64, dy: f64) {
        self.emit_wire(format!("S {dx:.3} {dy:.3}\n"));
    }

    pub fn emit_window_focus(&mut self, focused: bool) {
        self.emit_wire(format!("F {}\n", if focused { 1 } else { 0 }));
    }

    pub fn emit_gamepad_button(&mut self, index: usize, pressed: bool) {
        if index < 15 {
            self.emit_wire(format!("GB {index} {}\n", if pressed { 1 } else { 0 }));
        }
    }

    pub fn emit_gamepad_axis(&mut self, index: usize, value: f32) {
        if index < 6 && value.is_finite() {
            let v = value.clamp(-1.0, 1.0);
            self.emit_wire(format!("GA {index} {v:.4}\n"));
        }
    }

    fn pulse_key(&mut self, keycode: i32, now_ms: i64) {
        if keycode <= 0 {
            return;
        }
        self.emit_key(keycode, true);
        self.timed_releases.push(TimedRelease {
            due_ms: now_ms + PULSE_HOLD_MS,
            target: TimedReleaseTarget::Key(keycode),
        });
    }

    fn pulse_mouse(&mut self, button: i32, now_ms: i64) {
        self.emit_mouse_button(button, true);
        self.timed_releases.push(TimedRelease {
            due_ms: now_ms + PULSE_HOLD_MS,
            target: TimedReleaseTarget::Mouse(button),
        });
    }

    fn release_all_held(&mut self) {
        let held_k: Vec<i32> = self.prev_held_keys.drain().collect();
        for k in held_k {
            self.emit_key(k, false);
        }
        let held_m: Vec<i32> = self.prev_held_mouse.drain().collect();
        for m in held_m {
            self.emit_mouse_button(m, false);
        }
        self.pointers.clear();
        self.active_dpad_cells.clear();
        self.joystick_knob_offset = (0.0, 0.0);
        self.crouch_toggled = false;
        self.toggled_button_ids.clear();
        self.mouse_drag_lock = false;
        self.gui_shift_lock = false;
    }

    pub fn set_grabbing(&mut self, new_grabbing: bool) -> i32 {
        if self.grabbing == new_grabbing {
            return 0;
        }
        self.grabbing = new_grabbing;
        let mut actions = OVERLAY_ACTION_REDRAW;
        if !new_grabbing {
            // World -> GUI: release combat/movement keys and sticky sprint/crouch
            self.release_all_held();
            self.cursor_norm = (0.5, 0.5);
            self.emit_cursor_pos(0.5 * self.fb_w, 0.5 * self.fb_h);
        } else {
            // GUI -> World: clear GUI drag lock & close keyboard/IME, sync camera_accum smoothly
            if self.mouse_drag_lock {
                self.mouse_drag_lock = false;
                self.emit_mouse_button(GLFW_MOUSE_LEFT, false);
            }
            if self.gui_shift_lock {
                self.gui_shift_lock = false;
                self.emit_key(GLFW_KEY_LEFT_SHIFT, false);
            }
            self.clear_sticky_modifiers();
            if self.keyboard_open {
                self.keyboard_open = false;
            }
            if self.ime_open {
                self.ime_open = false;
                actions |= OVERLAY_ACTION_CLOSE_IME;
            }
            self.camera_accum = (
                self.cursor_norm.0 * self.fb_w,
                self.cursor_norm.1 * self.fb_h,
            );
            self.pointers.clear();
        }
        actions
    }

    fn safe_rect(&self) -> RectPx {
        let l = self.safe_l.min(self.view_w * 0.25);
        let t = self.safe_t.min(self.view_h * 0.25);
        let r = (self.view_w - self.safe_r).max(l + 64.0);
        let b = (self.view_h - self.safe_b).max(t + 64.0);
        RectPx { l, t, r, b }
    }

    fn dpad_swaps_jump_and_sneak(&self) -> bool {
        self.layout.swap_jump_sneak && !self.layout.buttons.iter().any(|b| b.id == "sneak")
    }

    fn portrait_builtin_rect(&self, btn: &OverlayButton, safe: RectPx) -> Option<RectPx> {
        if safe.height() <= safe.width() * 1.05 {
            return None;
        }
        let dp = self.density;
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
            let start_x = safe.l + 60.0 * dp;
            let avail_w = (safe.r - 8.0 * dp - start_x).max(160.0 * dp);
            let gap = 5.0 * dp;
            let cell_w = ((avail_w - 3.0 * gap) / 4.0).clamp(38.0 * dp, 74.0 * dp);
            let w = (cell_w * scale.min(1.15)).min(cell_w);
            let h = (30.0 * dp * scale.min(1.2)).clamp(24.0 * dp, 36.0 * dp);
            let cx = start_x + (col as f32) * (cell_w + gap) + cell_w * 0.5;
            let cy = safe.t + 20.0 * dp + (row as f32) * 35.0 * dp;
            return Some(RectPx::from_center(cx, cy, w, h));
        }

        let hotbar_slot = btn
            .id
            .strip_prefix("hotbar_")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| (1..=9).contains(&n))
            .map(|n| n - 1)
            .or_else(|| (btn.id == "inventory").then_some(9));
        if let Some(slot) = hotbar_slot {
            let margin_x = 8.0 * dp;
            let avail_w = (safe.width() - margin_x * 2.0).max(200.0 * dp);
            let gap = 2.0 * dp;
            let slot_w = ((avail_w - 9.0 * gap) / 10.0).clamp(22.0 * dp, 38.0 * dp);
            let w = (slot_w * scale.min(1.05)).min(slot_w);
            let h = (32.0 * dp * scale.min(1.15)).clamp(24.0 * dp, 36.0 * dp);
            let cx = safe.l + margin_x + (slot as f32) * (slot_w + gap) + slot_w * 0.5;
            let cy = safe.b - h * 0.5 - 10.0 * dp;
            return Some(RectPx::from_center(cx, cy, w, h));
        }

        let hotbar_top = safe.b - 52.0 * dp;
        let dpad_sz = (134.0 * dp * scale).clamp(96.0 * dp, (safe.width() * 0.36).max(96.0 * dp));
        let has_sneak = self.layout.buttons.iter().any(|b| b.id == "sneak");
        let effective_id = if has_sneak && self.layout.swap_jump_sneak {
            match btn.id.as_str() {
                "jump" => "sneak",
                "sneak" => "jump",
                other => other,
            }
        } else {
            btn.id.as_str()
        };
        match effective_id {
            "bedrock_dpad" => Some(RectPx::from_center(
                safe.l + dpad_sz * 0.5 + 10.0 * dp,
                hotbar_top - dpad_sz * 0.5 - 14.0 * dp,
                dpad_sz,
                dpad_sz,
            )),
            "sprint" => {
                let sz = (44.0 * dp * scale).clamp(34.0 * dp, 56.0 * dp);
                Some(RectPx::from_center(
                    safe.l + 12.0 * dp + sz * 0.5,
                    hotbar_top - dpad_sz - sz * 0.5 - 24.0 * dp,
                    sz,
                    sz,
                ))
            }
            "drop" => {
                let sz = (42.0 * dp * scale).clamp(34.0 * dp, 54.0 * dp);
                Some(RectPx::from_center(
                    safe.l + 12.0 * dp + sz * 1.5 + 12.0 * dp,
                    hotbar_top - dpad_sz - sz * 0.5 - 24.0 * dp,
                    sz,
                    sz,
                ))
            }
            "jump" => {
                let sz = (58.0 * dp * scale).clamp(42.0 * dp, 72.0 * dp);
                Some(RectPx::from_center(
                    safe.r - sz * 0.5 - 12.0 * dp,
                    hotbar_top - sz * 0.5 - 14.0 * dp,
                    sz,
                    sz,
                ))
            }
            "sneak" => {
                let sz = (48.0 * dp * scale).clamp(38.0 * dp, 62.0 * dp);
                Some(RectPx::from_center(
                    safe.r - sz * 0.5 - 16.0 * dp,
                    hotbar_top - sz * 0.5 - 88.0 * dp,
                    sz,
                    sz,
                ))
            }
            "attack" => {
                let sz = (54.0 * dp * scale).clamp(40.0 * dp, 68.0 * dp);
                Some(RectPx::from_center(
                    safe.r - sz * 0.5 - 86.0 * dp,
                    hotbar_top - sz * 0.5 - 20.0 * dp,
                    sz,
                    sz,
                ))
            }
            "use_item" => {
                let sz = (54.0 * dp * scale).clamp(40.0 * dp, 68.0 * dp);
                Some(RectPx::from_center(
                    safe.r - sz * 0.5 - 86.0 * dp,
                    hotbar_top - sz * 0.5 - 90.0 * dp,
                    sz,
                    sz,
                ))
            }
            "offhand" => {
                let sz = (42.0 * dp * scale).clamp(34.0 * dp, 54.0 * dp);
                Some(RectPx::from_center(
                    safe.r - sz * 0.5 - 92.0 * dp,
                    hotbar_top - sz * 0.5 - 158.0 * dp,
                    sz,
                    sz,
                ))
            }
            _ => None,
        }
    }

    fn clamp_rect_inside_safe(&self, rect: RectPx, safe: RectPx) -> RectPx {
        let dp = self.density;
        let w = rect.width();
        let h = rect.height();
        let pad = 4.0 * dp;
        let min_cx = safe.l + w * 0.5 + pad;
        let max_cx = (safe.r - w * 0.5 - pad).max(min_cx);
        let min_cy = safe.t + h * 0.5 + pad;
        let max_cy = (safe.b - h * 0.5 - pad).max(min_cy);
        let (cx, cy) = rect.center();
        RectPx::from_center(cx.clamp(min_cx, max_cx), cy.clamp(min_cy, max_cy), w, h)
    }

    fn button_rect(&self, btn: &OverlayButton) -> RectPx {
        let safe = self.safe_rect();
        if let Some(rect) = self.portrait_builtin_rect(btn, safe) {
            return self.clamp_rect_inside_safe(rect, safe);
        }
        let dp = self.density;
        let safe_w_dp = safe.width() / dp.max(0.5);
        let narrow_scale = (safe_w_dp / 720.0).clamp(0.72, 1.0);
        let w =
            (btn.width_dp * btn.scale * narrow_scale * dp).clamp(24.0 * dp, safe.width() * 0.62);
        let h =
            (btn.height_dp * btn.scale * narrow_scale * dp).clamp(24.0 * dp, safe.height() * 0.62);
        let raw_cx = safe.l + btn.x_norm.clamp(0.0, 1.0) * safe.width();
        let raw_cy = safe.t + btn.y_norm.clamp(0.0, 1.0) * safe.height();
        self.clamp_rect_inside_safe(RectPx::from_center(raw_cx, raw_cy, w, h), safe)
    }

    fn orb_rect(&self) -> RectPx {
        let safe = self.safe_rect();
        let sz = 42.0 * self.density;
        let cx = (safe.l + self.orb_pos_norm.0.clamp(0.04, 0.96) * safe.width())
            .clamp(safe.l + sz * 0.55, safe.r - sz * 0.55);
        let cy = (safe.t + self.orb_pos_norm.1.clamp(0.04, 0.96) * safe.height())
            .clamp(safe.t + sz * 0.55, safe.b - sz * 0.55);
        RectPx::from_center(cx, cy, sz, sz)
    }

    fn in_gui_mode(&self) -> bool {
        !self.grabbing
    }

    fn virtual_mouse_cursor_visible(&self) -> bool {
        self.virtual_mouse_forced || (!self.grabbing && !self.layout.direct_touch_gui)
    }

    fn show_mouse_dock(&self) -> bool {
        !self.controls_hidden
            && !self.keyboard_open
            && (!self.grabbing || self.virtual_mouse_forced)
    }

    fn mouse_dock_items(&self) -> [(MouseDockBtn, &'static str, RectPx); 6] {
        let safe = self.safe_rect();
        let dp = self.density;
        let is_portrait = safe.height() > safe.width() * 1.05;
        let gap = 4.0 * dp;
        let btn_w = ((safe.width() - 16.0 * dp - 5.0 * gap) / 6.0).clamp(36.0 * dp, 52.0 * dp);
        let btn_h = 28.0 * dp;
        let total_w = 6.0 * btn_w + 5.0 * gap;
        let start_x = safe.center().0 - total_w * 0.5;
        let y = safe.t + if is_portrait { 78.0 } else { 42.0 } * dp;
        let specs = [
            (MouseDockBtn::Left, "Trái"),
            (MouseDockBtn::Right, "Phải"),
            (MouseDockBtn::DragLock, "Kéo"),
            (MouseDockBtn::ShiftToggle, "Shift"),
            (MouseDockBtn::ScrollUp, "Cuộn+"),
            (MouseDockBtn::ScrollDown, "Cuộn-"),
        ];
        let mut out = [(MouseDockBtn::Left, "", RectPx::default()); 6];
        for (i, (kind, label)) in specs.into_iter().enumerate() {
            let l = start_x + (i as f32) * (btn_w + gap);
            out[i] = (
                kind,
                label,
                RectPx {
                    l,
                    t: y,
                    r: l + btn_w,
                    b: y + btn_h,
                },
            );
        }
        out
    }

    fn keyboard_panel_rect(&self) -> RectPx {
        let safe = self.safe_rect();
        let dp = self.density;
        let h = (safe.height() * 0.44).clamp(168.0 * dp, 250.0 * dp);
        let pad_x = 6.0 * dp;
        RectPx {
            l: safe.l + pad_x,
            t: (safe.b - h - 4.0 * dp).max(safe.t + 38.0 * dp),
            r: safe.r - pad_x,
            b: safe.b - 4.0 * dp,
        }
    }

    fn active_kb_rows(&self) -> &'static [&'static [VKeySpec]] {
        match self.kb_layer {
            KbLayer::Abc => ABC_ROWS,
            KbLayer::FnSym => FN_SYM_ROWS,
        }
    }

    fn kb_key_rect(&self, row_idx: usize, col_idx: usize) -> Option<RectPx> {
        let rows = self.active_kb_rows();
        let row = rows.get(row_idx)?;
        if col_idx >= row.len() {
            return None;
        }
        let panel = self.keyboard_panel_rect();
        let dp = self.density;
        let pad = 4.0 * dp;
        let inner_w = (panel.width() - pad * 2.0).max(60.0);
        let inner_h = (panel.height() - pad * 2.0).max(60.0);
        let row_gap = 3.0 * dp;
        let col_gap = 3.0 * dp;
        let row_h =
            (inner_h - row_gap * ((rows.len().saturating_sub(1)) as f32)) / (rows.len() as f32);
        let total_weight: f32 = row.iter().map(|k| k.weight).sum();
        let avail_w = (inner_w - col_gap * ((row.len().saturating_sub(1)) as f32)).max(20.0);

        let mut x = panel.l + pad;
        for (i, k) in row.iter().enumerate() {
            let kw = avail_w * (k.weight / total_weight.max(1.0));
            if i == col_idx {
                let y = panel.t + pad + (row_idx as f32) * (row_h + row_gap);
                return Some(RectPx {
                    l: x,
                    t: y,
                    r: x + kw,
                    b: y + row_h,
                });
            }
            x += kw + col_gap;
        }
        None
    }

    fn hit_test_virtual_key(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if !self.keyboard_open || !self.keyboard_panel_rect().contains(x, y) {
            return None;
        }
        let rows = self.active_kb_rows();
        for (r_idx, row) in rows.iter().enumerate() {
            for c_idx in 0..row.len() {
                if let Some(rect) = self.kb_key_rect(r_idx, c_idx) {
                    if rect.contains(x, y) {
                        return Some((r_idx, c_idx));
                    }
                }
            }
        }
        None
    }

    fn hit_test_control(&self, x: f32, y: f32) -> Option<usize> {
        if self.controls_hidden {
            return None;
        }
        let in_gui = self.in_gui_mode();
        let dp = self.density;
        for (idx, btn) in self.layout.buttons.iter().enumerate().rev() {
            if !btn.is_visible_for_mode(in_gui) {
                continue;
            }
            if self.keyboard_open && self.keyboard_panel_rect().contains(x, y) {
                continue;
            }
            let rect = self.button_rect(btn);
            match btn.shape {
                OverlayShape::Round | OverlayShape::Joystick => {
                    let (cx, cy) = rect.center();
                    let radius = rect.width().min(rect.height()) * 0.54;
                    let dx = x - cx;
                    let dy = y - cy;
                    if dx * dx + dy * dy <= radius * radius {
                        return Some(idx);
                    }
                }
                OverlayShape::Rect | OverlayShape::Dpad => {
                    if rect.expand(3.0 * dp).contains(x, y) {
                        return Some(idx);
                    }
                }
            }
        }
        None
    }

    fn current_sticky_mods_mask(&self) -> i32 {
        let mut m = 0;
        if self.sticky_shift.is_active() {
            m |= GLFW_MOD_SHIFT;
        }
        if self.sticky_ctrl.is_active() {
            m |= GLFW_MOD_CONTROL;
        }
        if self.sticky_alt.is_active() {
            m |= GLFW_MOD_ALT;
        }
        m
    }

    fn clear_sticky_modifiers(&mut self) {
        if self.sticky_shift.is_active() {
            self.sticky_shift = StickyModState::Off;
            self.emit_key(GLFW_KEY_LEFT_SHIFT, false);
        }
        if self.sticky_ctrl.is_active() {
            self.sticky_ctrl = StickyModState::Off;
            self.emit_key(GLFW_KEY_LEFT_CONTROL, false);
        }
        if self.sticky_alt.is_active() {
            self.sticky_alt = StickyModState::Off;
            self.emit_key(GLFW_KEY_LEFT_ALT, false);
        }
    }

    fn consume_oneshot_modifiers(&mut self) {
        if self.sticky_shift == StickyModState::OneShot {
            self.sticky_shift = StickyModState::Off;
            self.emit_key(GLFW_KEY_LEFT_SHIFT, false);
        }
        if self.sticky_ctrl == StickyModState::OneShot {
            self.sticky_ctrl = StickyModState::Off;
            self.emit_key(GLFW_KEY_LEFT_CONTROL, false);
        }
        if self.sticky_alt == StickyModState::OneShot {
            self.sticky_alt = StickyModState::Off;
            self.emit_key(GLFW_KEY_LEFT_ALT, false);
        }
    }

    fn press_virtual_key(&mut self, row: usize, col: usize, now_ms: i64) -> (i32, i32) {
        let Some(spec) = self
            .active_kb_rows()
            .get(row)
            .and_then(|r| r.get(col))
            .copied()
        else {
            return (0, 0);
        };
        let mut actions = OVERLAY_ACTION_REDRAW;
        match spec.action {
            VKeyAction::StickyShift => {
                let prev = self.sticky_shift.is_active();
                self.sticky_shift = self.sticky_shift.cycle();
                let next = self.sticky_shift.is_active();
                if prev != next {
                    self.emit_key(GLFW_KEY_LEFT_SHIFT, next);
                }
                (actions, 0)
            }
            VKeyAction::StickyCtrl => {
                let prev = self.sticky_ctrl.is_active();
                self.sticky_ctrl = self.sticky_ctrl.cycle();
                let next = self.sticky_ctrl.is_active();
                if prev != next {
                    self.emit_key(GLFW_KEY_LEFT_CONTROL, next);
                }
                (actions, 0)
            }
            VKeyAction::StickyAlt => {
                let prev = self.sticky_alt.is_active();
                self.sticky_alt = self.sticky_alt.cycle();
                let next = self.sticky_alt.is_active();
                if prev != next {
                    self.emit_key(GLFW_KEY_LEFT_ALT, next);
                }
                (actions, 0)
            }
            VKeyAction::SwitchLayer(layer) => {
                self.kb_layer = layer;
                (actions, 0)
            }
            VKeyAction::OpenIme => {
                self.keyboard_open = false;
                self.ime_open = true;
                actions |= OVERLAY_ACTION_OPEN_IME;
                (actions, 0)
            }
            VKeyAction::CloseKeyboard => {
                self.keyboard_open = false;
                self.clear_sticky_modifiers();
                (actions, 0)
            }
            VKeyAction::Combo { mod_key, key } => {
                self.emit_key(mod_key, true);
                self.emit_key(key, true);
                self.timed_releases.push(TimedRelease {
                    due_ms: now_ms + PULSE_HOLD_MS,
                    target: TimedReleaseTarget::Key(key),
                });
                self.timed_releases.push(TimedRelease {
                    due_ms: now_ms + PULSE_HOLD_MS + 10,
                    target: TimedReleaseTarget::Key(mod_key),
                });
                actions |= OVERLAY_ACTION_SCHEDULE_TICK;
                (actions, 0)
            }
            VKeyAction::Key {
                keycode,
                normal,
                shifted,
            } => {
                let mods = self.current_sticky_mods_mask();
                self.emit_key(keycode, true);
                let suppress_char = (mods & (GLFW_MOD_CONTROL | GLFW_MOD_ALT)) != 0;
                if !suppress_char {
                    let chosen = if self.sticky_shift.is_active() {
                        shifted.or(normal)
                    } else {
                        normal
                    };
                    if let Some(ch) = chosen {
                        self.emit_char(ch, mods);
                    }
                }
                self.consume_oneshot_modifiers();
                (actions, keycode)
            }
        }
    }

    pub fn on_touch(
        &mut self,
        action_masked: i32,
        pointer_id: i32,
        x: f32,
        y: f32,
        now_ms: i64,
    ) -> i32 {
        let mut actions = 0;
        let dp = self.density;

        match action_masked {
            MOTION_ACTION_DOWN | MOTION_ACTION_POINTER_DOWN => {
                let orb = self.orb_rect();
                if orb.expand(4.0 * dp).contains(x, y) {
                    self.pointers.insert(
                        pointer_id,
                        PointerRole::QuickOrb {
                            start_x: x,
                            start_y: y,
                            orb_start_x: orb.center().0,
                            orb_start_y: orb.center().1,
                            dragged: false,
                        },
                    );
                    return OVERLAY_ACTION_REDRAW;
                }

                if let Some((r, c)) = self.hit_test_virtual_key(x, y) {
                    let (vk_act, held_keycode) = self.press_virtual_key(r, c, now_ms);
                    actions |= vk_act;
                    if held_keycode > 0 {
                        self.pointers.insert(
                            pointer_id,
                            PointerRole::VirtualKey {
                                row: r,
                                col: c,
                                held_keycode,
                            },
                        );
                    }
                    return actions | OVERLAY_ACTION_REDRAW;
                }

                if self.show_mouse_dock() {
                    for (dock_btn, _, rect) in self.mouse_dock_items() {
                        if rect.expand(2.0 * dp).contains(x, y) {
                            self.pointers
                                .insert(pointer_id, PointerRole::MouseDock { btn: dock_btn });
                            match dock_btn {
                                MouseDockBtn::Left => self.emit_mouse_button(GLFW_MOUSE_LEFT, true),
                                MouseDockBtn::Right => {
                                    self.emit_mouse_button(GLFW_MOUSE_RIGHT, true)
                                }
                                MouseDockBtn::DragLock => {
                                    self.mouse_drag_lock = !self.mouse_drag_lock;
                                    self.emit_mouse_button(GLFW_MOUSE_LEFT, self.mouse_drag_lock);
                                }
                                MouseDockBtn::ShiftToggle => {
                                    self.gui_shift_lock = !self.gui_shift_lock;
                                    self.emit_key(GLFW_KEY_LEFT_SHIFT, self.gui_shift_lock);
                                }
                                MouseDockBtn::ScrollUp => self.emit_scroll(0.0, 1.0),
                                MouseDockBtn::ScrollDown => self.emit_scroll(0.0, -1.0),
                            }
                            return OVERLAY_ACTION_REDRAW;
                        }
                    }
                }

                if let Some(hit_idx) = self.hit_test_control(x, y) {
                    let (btn_shape, btn_binding, btn_toggle, btn_id, rect) = {
                        let btn = &self.layout.buttons[hit_idx];
                        (
                            btn.shape,
                            btn.binding,
                            btn.toggle_mode,
                            btn.id.clone(),
                            self.button_rect(btn),
                        )
                    };
                    let started_in_dpad_center =
                        btn_shape == OverlayShape::Dpad && dpad_cell_clamped(x, y, rect) == (1, 1);

                    // Instant trigger actions (toggle_mode, Chat, KB, IME, VirtualMouse, Scroll)
                    match btn_binding {
                        OverlayBinding::ScrollUp => self.emit_scroll(0.0, 1.0),
                        OverlayBinding::ScrollDown => self.emit_scroll(0.0, -1.0),
                        OverlayBinding::OpenChat => {
                            if self.grabbing {
                                self.pulse_key(GLFW_KEY_T, now_ms);
                                actions |= OVERLAY_ACTION_SCHEDULE_TICK;
                            }
                            self.keyboard_open = false;
                            self.ime_open = true;
                            actions |= OVERLAY_ACTION_OPEN_IME;
                        }
                        OverlayBinding::ToggleKeyboard => {
                            self.keyboard_open = !self.keyboard_open;
                            if self.keyboard_open && self.ime_open {
                                self.ime_open = false;
                                actions |= OVERLAY_ACTION_CLOSE_IME;
                            } else if !self.keyboard_open {
                                self.clear_sticky_modifiers();
                            }
                        }
                        OverlayBinding::OpenIme => {
                            self.ime_open = !self.ime_open;
                            if self.ime_open {
                                self.keyboard_open = false;
                                actions |= OVERLAY_ACTION_OPEN_IME;
                            } else {
                                actions |= OVERLAY_ACTION_CLOSE_IME;
                            }
                        }
                        OverlayBinding::ToggleVirtualMouse => {
                            self.virtual_mouse_forced = !self.virtual_mouse_forced;
                        }
                        _ if btn_toggle && !self.toggled_button_ids.remove(&btn_id) => {
                            self.toggled_button_ids.insert(btn_id.clone());
                        }
                        _ => {}
                    }

                    if btn_shape == OverlayShape::Dpad && started_in_dpad_center {
                        if !self.dpad_swaps_jump_and_sneak() {
                            self.crouch_toggled = !self.crouch_toggled;
                        }
                    } else if btn_id == "jump" && self.dpad_swaps_jump_and_sneak() {
                        self.crouch_toggled = !self.crouch_toggled;
                    }

                    self.pointers.insert(
                        pointer_id,
                        PointerRole::Control {
                            button_idx: hit_idx,
                            last_x: x,
                            last_y: y,
                            started_in_dpad_center,
                        },
                    );
                    actions |= self.recompute_control_outputs();
                    return actions | OVERLAY_ACTION_REDRAW;
                }

                // Background touch: Direct GUI Touch vs Trackpad
                if !self.grabbing && self.layout.direct_touch_gui && !self.virtual_mouse_forced {
                    let nx = (x / self.view_w.max(1.0)).clamp(0.0, 1.0);
                    let ny = (y / self.view_h.max(1.0)).clamp(0.0, 1.0);
                    self.cursor_norm = (nx, ny);
                    self.emit_cursor_pos(nx * self.fb_w, ny * self.fb_h);
                    self.pointers.insert(
                        pointer_id,
                        PointerRole::GuiDirectTouch {
                            start_x: x,
                            start_y: y,
                            last_x: x,
                            last_y: y,
                            started_ms: now_ms,
                            dragging_left: false,
                            holding_right: false,
                        },
                    );
                    return OVERLAY_ACTION_REDRAW | OVERLAY_ACTION_SCHEDULE_TICK;
                }

                self.pointers.insert(
                    pointer_id,
                    PointerRole::Trackpad {
                        start_x: x,
                        start_y: y,
                        last_x: x,
                        last_y: y,
                        started_ms: now_ms,
                        hold_triggered: false,
                        holding_left_break: false,
                    },
                );
                OVERLAY_ACTION_SCHEDULE_TICK
            }
            MOTION_ACTION_MOVE => {
                let mut need_recompute = false;
                let mut emit_cursor: Option<(f32, f32)> = None;
                let mut emit_lmb: Option<bool> = None;
                let sensitivity = self.layout.mouse_sensitivity.clamp(0.25, 4.0);
                let safe = self.safe_rect();
                let view_w = self.view_w.max(1.0);
                let view_h = self.view_h.max(1.0);
                let fb_w = self.fb_w;
                let fb_h = self.fb_h;
                let grabbing = self.grabbing;

                if let Some(role) = self.pointers.get_mut(&pointer_id) {
                    match role {
                        PointerRole::QuickOrb {
                            start_x,
                            start_y,
                            orb_start_x,
                            orb_start_y,
                            dragged,
                        } => {
                            let dx = x - *start_x;
                            let dy = y - *start_y;
                            if (dx * dx + dy * dy).sqrt() > 6.0 * dp {
                                *dragged = true;
                            }
                            if *dragged {
                                let nx = ((*orb_start_x + dx - safe.l) / safe.width().max(1.0))
                                    .clamp(0.04, 0.96);
                                let ny = ((*orb_start_y + dy - safe.t) / safe.height().max(1.0))
                                    .clamp(0.04, 0.96);
                                self.orb_pos_norm = (nx, ny);
                                actions |= OVERLAY_ACTION_REDRAW;
                            }
                        }
                        PointerRole::Control { last_x, last_y, .. } => {
                            *last_x = x;
                            *last_y = y;
                            need_recompute = true;
                            actions |= OVERLAY_ACTION_REDRAW;
                        }
                        PointerRole::GuiDirectTouch {
                            start_x,
                            start_y,
                            last_x,
                            last_y,
                            dragging_left,
                            holding_right,
                            ..
                        } => {
                            *last_x = x;
                            *last_y = y;
                            let travel = ((x - *start_x).powi(2) + (y - *start_y).powi(2)).sqrt();
                            let nx = (x / view_w).clamp(0.0, 1.0);
                            let ny = (y / view_h).clamp(0.0, 1.0);
                            self.cursor_norm = (nx, ny);
                            if !*dragging_left && !*holding_right && travel > 10.0 * dp {
                                *dragging_left = true;
                                emit_lmb = Some(true);
                            }
                            emit_cursor = Some((nx * fb_w, ny * fb_h));
                            actions |= OVERLAY_ACTION_REDRAW;
                        }
                        PointerRole::Trackpad { last_x, last_y, .. } => {
                            let dx = x - *last_x;
                            let dy = y - *last_y;
                            *last_x = x;
                            *last_y = y;
                            if dx * dx + dy * dy > 0.01 {
                                if !grabbing {
                                    let nx = (self.cursor_norm.0 + (dx / view_w) * sensitivity)
                                        .clamp(0.0, 1.0);
                                    let ny = (self.cursor_norm.1 + (dy / view_h) * sensitivity)
                                        .clamp(0.0, 1.0);
                                    self.cursor_norm = (nx, ny);
                                    emit_cursor = Some((nx * fb_w, ny * fb_h));
                                    actions |= OVERLAY_ACTION_REDRAW;
                                } else {
                                    let sx = (fb_w / view_w) * sensitivity;
                                    let sy = (fb_h / view_h) * sensitivity;
                                    self.camera_accum.0 += dx * sx;
                                    self.camera_accum.1 += dy * sy;
                                    emit_cursor = Some(self.camera_accum);
                                }
                            }
                        }
                        PointerRole::VirtualKey { .. } | PointerRole::MouseDock { .. } => {}
                    }
                }
                if let Some(down) = emit_lmb {
                    self.emit_mouse_button(GLFW_MOUSE_LEFT, down);
                }
                if let Some((cx, cy)) = emit_cursor {
                    self.emit_cursor_pos(cx, cy);
                }
                if need_recompute {
                    actions |= self.recompute_control_outputs();
                }
                actions
            }
            MOTION_ACTION_UP | MOTION_ACTION_POINTER_UP | MOTION_ACTION_CANCEL => {
                let is_cancel = action_masked == MOTION_ACTION_CANCEL;
                let removed = self.pointers.remove(&pointer_id);
                if let Some(role) = removed {
                    match role {
                        PointerRole::QuickOrb { dragged, .. } => {
                            if !is_cancel && !dragged {
                                actions |= OVERLAY_ACTION_TOGGLE_HUB;
                            }
                        }
                        PointerRole::VirtualKey { held_keycode, .. } => {
                            if held_keycode > 0 {
                                self.emit_key(held_keycode, false);
                            }
                        }
                        PointerRole::MouseDock { btn } => match btn {
                            MouseDockBtn::Left => self.emit_mouse_button(GLFW_MOUSE_LEFT, false),
                            MouseDockBtn::Right => self.emit_mouse_button(GLFW_MOUSE_RIGHT, false),
                            _ => {}
                        },
                        PointerRole::Control { .. } => {
                            actions |= self.recompute_control_outputs();
                        }
                        PointerRole::GuiDirectTouch {
                            start_x,
                            start_y,
                            started_ms,
                            dragging_left,
                            holding_right,
                            ..
                        } => {
                            if dragging_left {
                                self.emit_mouse_button(GLFW_MOUSE_LEFT, false);
                            } else if holding_right {
                                self.emit_mouse_button(GLFW_MOUSE_RIGHT, false);
                            } else if !is_cancel {
                                let travel = ((x - start_x).powi(2) + (y - start_y).powi(2)).sqrt();
                                if travel <= 14.0 * dp && (now_ms - started_ms) <= SHORT_TAP_MAX_MS
                                {
                                    let nx = (x / self.view_w.max(1.0)).clamp(0.0, 1.0);
                                    let ny = (y / self.view_h.max(1.0)).clamp(0.0, 1.0);
                                    self.cursor_norm = (nx, ny);
                                    self.emit_cursor_pos(nx * self.fb_w, ny * self.fb_h);
                                    self.pulse_mouse(GLFW_MOUSE_LEFT, now_ms);
                                    actions |= OVERLAY_ACTION_SCHEDULE_TICK;
                                }
                            }
                        }
                        PointerRole::Trackpad {
                            start_x,
                            start_y,
                            started_ms,
                            hold_triggered,
                            holding_left_break,
                            ..
                        } => {
                            if holding_left_break {
                                actions |= self.recompute_control_outputs();
                            } else if !is_cancel && !hold_triggered {
                                let travel = ((x - start_x).powi(2) + (y - start_y).powi(2)).sqrt();
                                if travel <= 12.0 * dp && (now_ms - started_ms) <= SHORT_TAP_MAX_MS
                                {
                                    let btn = if !self.grabbing {
                                        GLFW_MOUSE_LEFT
                                    } else {
                                        GLFW_MOUSE_RIGHT
                                    };
                                    self.pulse_mouse(btn, now_ms);
                                    actions |= OVERLAY_ACTION_SCHEDULE_TICK;
                                }
                            }
                        }
                    }
                    actions |= OVERLAY_ACTION_REDRAW;
                }
                if is_cancel {
                    self.release_all_held();
                    actions |= OVERLAY_ACTION_REDRAW;
                }
                actions
            }
            _ => 0,
        }
    }

    pub fn on_tick(&mut self, now_ms: i64) -> i32 {
        let mut actions = 0;
        let dp = self.density;

        // 1. Flush timed pulse releases (>= 55 ms)
        let mut remaining = Vec::with_capacity(self.timed_releases.len());
        let pending = std::mem::take(&mut self.timed_releases);
        for item in pending {
            if now_ms >= item.due_ms {
                match item.target {
                    TimedReleaseTarget::Key(k) => {
                        if !self.prev_held_keys.contains(&k) {
                            self.emit_key(k, false);
                        }
                    }
                    TimedReleaseTarget::Mouse(b) => {
                        if !self.prev_held_mouse.contains(&b) {
                            self.emit_mouse_button(b, false);
                        }
                    }
                }
                actions |= OVERLAY_ACTION_REDRAW;
            } else {
                remaining.push(item);
            }
        }
        self.timed_releases = remaining;

        // 2. Promote long-press timers on stationary trackpad / direct GUI touches
        let mut trigger_right_hold = false;
        let mut trigger_right_pulse = false;
        let mut need_recompute = false;
        let grabbing = self.grabbing;
        for role in self.pointers.values_mut() {
            match role {
                PointerRole::GuiDirectTouch {
                    start_x,
                    start_y,
                    last_x,
                    last_y,
                    started_ms,
                    dragging_left,
                    holding_right,
                } => {
                    if !*dragging_left && !*holding_right && (now_ms - *started_ms) >= LONG_PRESS_MS
                    {
                        let travel =
                            ((*last_x - *start_x).powi(2) + (*last_y - *start_y).powi(2)).sqrt();
                        if travel <= 12.0 * dp {
                            *holding_right = true;
                            trigger_right_hold = true;
                            actions |= OVERLAY_ACTION_REDRAW;
                        }
                    }
                }
                PointerRole::Trackpad {
                    start_x,
                    start_y,
                    last_x,
                    last_y,
                    started_ms,
                    hold_triggered,
                    holding_left_break,
                } if !*hold_triggered && (now_ms - *started_ms) >= LONG_PRESS_MS => {
                    let travel =
                        ((*last_x - *start_x).powi(2) + (*last_y - *start_y).powi(2)).sqrt();
                    if travel <= 12.0 * dp {
                        *hold_triggered = true;
                        if grabbing {
                            *holding_left_break = true;
                            need_recompute = true;
                        } else {
                            trigger_right_pulse = true;
                        }
                        actions |= OVERLAY_ACTION_REDRAW;
                    }
                }
                _ => {}
            }
        }
        if trigger_right_hold {
            self.emit_mouse_button(GLFW_MOUSE_RIGHT, true);
        }
        if trigger_right_pulse {
            self.pulse_mouse(GLFW_MOUSE_RIGHT, now_ms);
        }
        if need_recompute {
            actions |= self.recompute_control_outputs();
        }
        if self.has_pending_timers() {
            actions |= OVERLAY_ACTION_SCHEDULE_TICK;
        }
        actions
    }

    pub fn has_pending_timers(&self) -> bool {
        if !self.timed_releases.is_empty() {
            return true;
        }
        self.pointers.values().any(|r| match r {
            PointerRole::GuiDirectTouch {
                dragging_left,
                holding_right,
                ..
            } => !*dragging_left && !*holding_right,
            PointerRole::Trackpad { hold_triggered, .. } => !*hold_triggered,
            _ => false,
        })
    }

    fn recompute_control_outputs(&mut self) -> i32 {
        let mut next_keys = HashSet::new();
        let mut next_mouse = HashSet::new();
        self.active_dpad_cells.clear();
        self.joystick_knob_offset = (0.0, 0.0);

        let mut touches_by_btn: HashMap<usize, Vec<(f32, f32, bool)>> = HashMap::new();
        let mut trackpad_holding_left = false;
        for role in self.pointers.values() {
            match *role {
                PointerRole::Control {
                    button_idx,
                    last_x,
                    last_y,
                    started_in_dpad_center,
                    ..
                } => {
                    touches_by_btn.entry(button_idx).or_default().push((
                        last_x,
                        last_y,
                        started_in_dpad_center,
                    ));
                }
                PointerRole::Trackpad {
                    holding_left_break: true,
                    ..
                } => {
                    trackpad_holding_left = true;
                }
                _ => {}
            }
        }

        let in_gui = self.in_gui_mode();
        let dpad_swaps = self.dpad_swaps_jump_and_sneak();
        if !self.controls_hidden {
            for (idx, btn) in self.layout.buttons.iter().enumerate() {
                if !btn.is_visible_for_mode(in_gui) {
                    continue;
                }
                let rect = self.button_rect(btn);
                let touches = touches_by_btn.get(&idx);
                let is_touched = touches.is_some_and(|v| !v.is_empty());

                match btn.shape {
                    OverlayShape::Dpad => {
                        if let Some(pts) = touches {
                            for &(px, py, started_center) in pts {
                                let (r, c) = dpad_cell_clamped(px, py, rect);
                                if (r, c) == (1, 1) && !started_center {
                                    continue;
                                }
                                self.active_dpad_cells.insert((r, c));
                                match (r, c) {
                                    (1, 1) if dpad_swaps => {
                                        next_keys.insert(GLFW_KEY_SPACE);
                                    }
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
                    OverlayShape::Joystick => {
                        if let Some(pts) = touches {
                            if let Some(&(px, py, _)) = pts.last() {
                                let (cx, cy) = rect.center();
                                let radius = (rect.width().min(rect.height()) * 0.45).max(1.0);
                                let mut nx = (px - cx) / radius;
                                let mut ny = (py - cy) / radius;
                                let len = (nx * nx + ny * ny).sqrt();
                                if len > 1.0 {
                                    nx /= len;
                                    ny /= len;
                                }
                                self.joystick_knob_offset = (nx, ny);
                                if len >= 0.18 {
                                    if ny <= -0.35 {
                                        next_keys.insert(GLFW_KEY_W);
                                    } else if ny >= 0.35 {
                                        next_keys.insert(GLFW_KEY_S);
                                    }
                                    if nx <= -0.35 {
                                        next_keys.insert(GLFW_KEY_A);
                                    } else if nx >= 0.35 {
                                        next_keys.insert(GLFW_KEY_D);
                                    }
                                    if ny <= -0.88 && nx.abs() <= 0.50 {
                                        next_keys.insert(GLFW_KEY_LEFT_CONTROL);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    OverlayShape::Round | OverlayShape::Rect => {}
                }

                if btn.id == "jump" && dpad_swaps {
                    continue;
                }

                let active = if btn.toggle_mode {
                    self.toggled_button_ids.contains(&btn.id)
                } else {
                    is_touched
                };

                if active {
                    match btn.binding {
                        OverlayBinding::Key { primary, secondary } => {
                            if primary > 0 {
                                next_keys.insert(primary);
                            }
                            if secondary > 0 {
                                next_keys.insert(secondary);
                            }
                        }
                        OverlayBinding::MouseButton { button } => {
                            next_mouse.insert(button);
                        }
                        _ => {}
                    }
                }
            }
        }

        if self.crouch_toggled || self.gui_shift_lock || self.sticky_shift.is_active() {
            next_keys.insert(GLFW_KEY_LEFT_SHIFT);
        }
        if self.sticky_ctrl.is_active() {
            next_keys.insert(GLFW_KEY_LEFT_CONTROL);
        }
        if self.sticky_alt.is_active() {
            next_keys.insert(GLFW_KEY_LEFT_ALT);
        }
        if trackpad_holding_left || self.mouse_drag_lock {
            next_mouse.insert(GLFW_MOUSE_LEFT);
        }

        let prev_k = std::mem::take(&mut self.prev_held_keys);
        for &old_k in &prev_k {
            if !next_keys.contains(&old_k) {
                self.emit_key(old_k, false);
            }
        }
        for &new_k in &next_keys {
            if !prev_k.contains(&new_k) {
                self.emit_key(new_k, true);
            }
        }
        self.prev_held_keys = next_keys;

        let prev_m = std::mem::take(&mut self.prev_held_mouse);
        for &old_m in &prev_m {
            if !next_mouse.contains(&old_m) {
                self.emit_mouse_button(old_m, false);
            }
        }
        for &new_m in &next_mouse {
            if !prev_m.contains(&new_m) {
                self.emit_mouse_button(new_m, true);
            }
        }
        self.prev_held_mouse = next_mouse;

        0
    }

    pub fn on_ime_commit(&mut self, text: &str, now_ms: i64) -> i32 {
        let mut actions = 0;
        for ch in text.chars() {
            match ch {
                '\n' | '\r' => {
                    self.pulse_key(GLFW_KEY_ENTER, now_ms);
                    actions |= OVERLAY_ACTION_SCHEDULE_TICK;
                }
                '\t' => {
                    self.pulse_key(GLFW_KEY_TAB, now_ms);
                    actions |= OVERLAY_ACTION_SCHEDULE_TICK;
                }
                c if !c.is_control() => {
                    self.emit_char(c, 0);
                }
                _ => {}
            }
        }
        actions
    }

    pub fn on_ime_backspace(&mut self, count: i32, now_ms: i64) -> i32 {
        let n = count.clamp(1, 32);
        for _ in 0..n {
            self.pulse_key(GLFW_KEY_BACKSPACE, now_ms);
        }
        OVERLAY_ACTION_SCHEDULE_TICK
    }

    pub fn on_android_key_event(
        &mut self,
        android_keycode: i32,
        down: bool,
        unicode_char: i32,
        meta_state: i32,
        is_gamepad: bool,
        now_ms: i64,
    ) -> i32 {
        // Android KEYCODE_BACK = 4
        if android_keycode == 4 {
            if down {
                if self.keyboard_open {
                    self.keyboard_open = false;
                    self.clear_sticky_modifiers();
                    return OVERLAY_ACTION_REDRAW;
                }
                if self.ime_open {
                    self.ime_open = false;
                    return OVERLAY_ACTION_CLOSE_IME | OVERLAY_ACTION_REDRAW;
                }
                self.pulse_key(GLFW_KEY_ESCAPE, now_ms);
                return OVERLAY_ACTION_SCHEDULE_TICK;
            }
            return 0;
        }

        if is_gamepad {
            if let Some(gp_idx) = android_keycode_to_glfw_gamepad_button(android_keycode) {
                self.emit_gamepad_button(gp_idx, down);
                return 0;
            }
        }

        let mods = android_meta_to_glfw_mods(meta_state);
        if let Some(glfw_key) = android_keycode_to_glfw_key(android_keycode) {
            self.emit_key(glfw_key, down);
        }
        if down && unicode_char > 0 && (mods & (GLFW_MOD_CONTROL | GLFW_MOD_ALT)) == 0 {
            if let Some(ch) = char::from_u32(unicode_char as u32) {
                if !ch.is_control() {
                    self.emit_char(ch, mods);
                }
            }
        }
        0
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_generic_motion(
        &mut self,
        action_masked: i32,
        is_mouse: bool,
        is_gamepad: bool,
        x: f32,
        y: f32,
        scroll_x: f32,
        scroll_y: f32,
        axes: [f32; 6],
    ) -> i32 {
        if is_gamepad {
            for (idx, val) in axes.into_iter().enumerate() {
                let clean = if val.abs() < 0.08 { 0.0 } else { val };
                self.emit_gamepad_axis(idx, clean);
            }
            return 0;
        }
        if is_mouse {
            match action_masked {
                MOTION_ACTION_HOVER_MOVE | MOTION_ACTION_MOVE => {
                    let nx = (x / self.view_w.max(1.0)).clamp(0.0, 1.0);
                    let ny = (y / self.view_h.max(1.0)).clamp(0.0, 1.0);
                    self.cursor_norm = (nx, ny);
                    self.emit_cursor_pos(nx * self.fb_w, ny * self.fb_h);
                    return if self.virtual_mouse_cursor_visible() {
                        OVERLAY_ACTION_REDRAW
                    } else {
                        0
                    };
                }
                MOTION_ACTION_SCROLL if scroll_x.abs() > 0.001 || scroll_y.abs() > 0.001 => {
                    self.emit_scroll(scroll_x as f64, scroll_y as f64);
                }
                _ => {}
            }
        }
        0
    }

    pub fn build_render_batch(&self) -> OverlayRenderBatch {
        let mut batch = OverlayRenderBatch::default();
        let dp = self.density;
        let in_gui = self.in_gui_mode();

        let dpad_swaps = self.dpad_swaps_jump_and_sneak();
        let use_icons = self.layout.bedrock_icon_style;

        // 1. Authentic Minecraft Bedrock Touch Controls
        if !self.controls_hidden {
            let active_btn_indices: HashSet<usize> = self
                .pointers
                .values()
                .filter_map(|r| match *r {
                    PointerRole::Control { button_idx, .. } => Some(button_idx),
                    _ => None,
                })
                .collect();

            for (idx, btn) in self.layout.buttons.iter().enumerate() {
                if !btn.is_visible_for_mode(in_gui) {
                    continue;
                }
                let rect = self.button_rect(btn);
                if self.keyboard_open && rect.b > self.keyboard_panel_rect().t {
                    continue;
                }
                let alpha = (btn.opacity.clamp(0.15, 1.0) * 255.0) as u8;
                let is_toggled = (btn.toggle_mode && self.toggled_button_ids.contains(&btn.id))
                    || (btn.id == "jump" && dpad_swaps && self.crouch_toggled)
                    || (matches!(btn.binding, OverlayBinding::ToggleKeyboard)
                        && self.keyboard_open)
                    || (matches!(btn.binding, OverlayBinding::OpenIme) && self.ime_open)
                    || (matches!(btn.binding, OverlayBinding::ToggleVirtualMouse)
                        && self.virtual_mouse_forced);
                let is_pressed = active_btn_indices.contains(&idx);
                let is_hotbar = btn.id.starts_with("hotbar_") || btn.id == "inventory";

                match btn.shape {
                    OverlayShape::Dpad => {
                        let cw = rect.width() / 3.0;
                        let ch = rect.height() / 3.0;
                        let pad = 1.6 * dp;
                        let moving_forward = self.active_dpad_cells.contains(&(0, 1))
                            || self.active_dpad_cells.contains(&(0, 0))
                            || self.active_dpad_cells.contains(&(0, 2));

                        for r in 0..3usize {
                            for c in 0..3usize {
                                let is_upper_diag = r == 0 && (c == 0 || c == 2);
                                let is_lower_diag = r == 2 && (c == 0 || c == 2);
                                if is_lower_diag {
                                    continue;
                                }
                                if is_upper_diag && !moving_forward {
                                    continue;
                                }
                                let cell = RectPx {
                                    l: rect.l + (c as f32) * cw + pad,
                                    t: rect.t + (r as f32) * ch + pad,
                                    r: rect.l + ((c + 1) as f32) * cw - pad,
                                    b: rect.t + ((r + 1) as f32) * ch - pad,
                                };
                                let is_center = (r, c) == (1, 1);
                                let pressed = self.active_dpad_cells.contains(&(r, c));
                                let toggled = is_center && !dpad_swaps && self.crouch_toggled;
                                let eff_alpha = if is_upper_diag && !pressed {
                                    (alpha as f32 * 0.65) as u8
                                } else {
                                    alpha
                                };
                                let (fill, stroke, bevel, glyph) =
                                    bedrock_surface_colors(eff_alpha, pressed, toggled);
                                let cr = 3.0 * dp;
                                batch.push_round_rect(cell, cr, fill, stroke, 1.3 * dp);
                                let inset = 1.6 * dp;
                                batch.push_round_rect(
                                    RectPx {
                                        l: cell.l + inset,
                                        t: cell.t + inset,
                                        r: cell.r - inset,
                                        b: cell.b - inset,
                                    },
                                    (cr - 1.0 * dp).max(1.0),
                                    0,
                                    bevel,
                                    0.85 * dp,
                                );
                                let (cx, cy) = cell.center();
                                let sz = cw.min(ch);
                                if is_center {
                                    let icon = if dpad_swaps {
                                        OverlayIcon::Jump
                                    } else {
                                        OverlayIcon::Sneak
                                    };
                                    push_bedrock_icon(
                                        &mut batch,
                                        icon,
                                        cx,
                                        cy,
                                        sz * 0.68,
                                        glyph,
                                        dp,
                                    );
                                } else {
                                    push_dpad_arrow_triangle(
                                        &mut batch,
                                        cx,
                                        cy,
                                        sz * 0.22,
                                        (c as f32) - 1.0,
                                        (r as f32) - 1.0,
                                        glyph,
                                    );
                                }
                            }
                        }
                    }
                    OverlayShape::Joystick => {
                        let (cx, cy) = rect.center();
                        let outer_r = rect.width().min(rect.height()) * 0.48;
                        let knob_r = outer_r * 0.34;
                        let sprint_zone = self.joystick_knob_offset.1 <= -0.88
                            && self.joystick_knob_offset.0.abs() <= 0.5;
                        let outer_fill = argb((alpha as f32 * 0.44) as u8, 36, 40, 46);
                        let outer_stroke = if sprint_zone {
                            argb(235, 253, 224, 71)
                        } else {
                            argb((alpha as f32 * 0.78) as u8, 226, 232, 240)
                        };
                        batch.push_circle(cx, cy, outer_r, outer_fill, outer_stroke, 1.5 * dp);
                        batch.push_circle(
                            cx,
                            cy,
                            outer_r - 2.4 * dp,
                            0,
                            argb((alpha as f32 * 0.22) as u8, 255, 255, 255),
                            0.9 * dp,
                        );
                        // Subtle Bedrock directional indicators at N/S/E/W
                        let tick_r = outer_r * 0.78;
                        let tick_col = argb((alpha as f32 * 0.65) as u8, 238, 242, 247);
                        for (dx, dy) in [(0.0_f32, -1.0_f32), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                            push_dpad_arrow_triangle(
                                &mut batch,
                                cx + dx * tick_r,
                                cy + dy * tick_r,
                                outer_r * 0.09,
                                dx,
                                dy,
                                if dy < -0.5 && sprint_zone {
                                    argb(245, 253, 224, 71)
                                } else {
                                    tick_col
                                },
                            );
                        }
                        // Top sprint lock chevron hint (Bedrock 1.20+ joystick)
                        if is_pressed {
                            let sy = cy - outer_r - 6.0 * dp;
                            let sc = if sprint_zone {
                                argb(248, 253, 224, 71)
                            } else {
                                argb((alpha as f32 * 0.72) as u8, 232, 238, 246)
                            };
                            let sw = 5.5 * dp;
                            batch.push_line(
                                cx - sw,
                                sy + 2.5 * dp,
                                cx,
                                sy - 2.5 * dp,
                                sc,
                                1.8 * dp,
                            );
                            batch.push_line(
                                cx,
                                sy - 2.5 * dp,
                                cx + sw,
                                sy + 2.5 * dp,
                                sc,
                                1.8 * dp,
                            );
                        }
                        let kx = cx + self.joystick_knob_offset.0 * (outer_r - knob_r * 0.65);
                        let ky = cy + self.joystick_knob_offset.1 * (outer_r - knob_r * 0.65);
                        let (k_fill, k_stroke, _, _) =
                            bedrock_surface_colors(alpha.max(210), is_pressed, sprint_zone);
                        batch.push_circle(kx, ky, knob_r, k_fill, k_stroke, 1.6 * dp);
                        batch.push_circle(
                            kx,
                            ky,
                            knob_r * 0.62,
                            0,
                            argb(90, 255, 255, 255),
                            0.9 * dp,
                        );
                    }
                    OverlayShape::Round => {
                        let (cx, cy) = rect.center();
                        let r = rect.width().min(rect.height()) * 0.5;
                        let (fill, stroke, bevel, glyph) =
                            bedrock_surface_colors(alpha, is_pressed, is_toggled);
                        batch.push_circle(cx, cy, r, fill, stroke, 1.45 * dp);
                        batch.push_circle(cx, cy, (r - 2.0 * dp).max(2.0), 0, bevel, 0.85 * dp);

                        let resolved_icon = if btn.id == "jump" && dpad_swaps {
                            OverlayIcon::Sneak
                        } else {
                            btn.icon.resolve(&btn.id, btn.binding)
                        };
                        if use_icons && resolved_icon != OverlayIcon::TextOnly {
                            push_bedrock_icon(
                                &mut batch,
                                resolved_icon,
                                cx,
                                cy,
                                r * 1.12,
                                glyph,
                                dp,
                            );
                        } else {
                            let chars = btn.label.chars().count().max(1) as f32;
                            let font_px = (r * 0.46)
                                .min((r * 1.55) / (chars * 0.55).max(1.0))
                                .clamp(9.0 * dp, 14.5 * dp);
                            batch.push_text(cx, cy, font_px, glyph, &btn.label);
                        }
                    }
                    OverlayShape::Rect => {
                        let (fill, stroke, bevel, glyph) =
                            bedrock_surface_colors(alpha, is_pressed, is_toggled);
                        let cr = if is_hotbar { 2.5 * dp } else { 4.0 * dp };
                        batch.push_round_rect(rect, cr, fill, stroke, 1.3 * dp);
                        let inset = 1.4 * dp;
                        batch.push_round_rect(
                            RectPx {
                                l: rect.l + inset,
                                t: rect.t + inset,
                                r: rect.r - inset,
                                b: rect.b - inset,
                            },
                            (cr - 1.0 * dp).max(1.0),
                            0,
                            bevel,
                            0.8 * dp,
                        );
                        let (cx, cy) = rect.center();
                        let resolved_icon = btn.icon.resolve(&btn.id, btn.binding);
                        if use_icons && resolved_icon != OverlayIcon::TextOnly {
                            push_bedrock_icon(
                                &mut batch,
                                resolved_icon,
                                cx,
                                cy,
                                rect.width().min(rect.height()) * 0.68,
                                glyph,
                                dp,
                            );
                        } else {
                            let chars = btn.label.chars().count().max(1) as f32;
                            let font_px = (rect.height() * 0.44)
                                .min((rect.width() * 0.82) / (chars * 0.56).max(1.0))
                                .clamp(8.5 * dp, 13.5 * dp);
                            batch.push_text(cx, cy, font_px, glyph, &btn.label);
                        }
                    }
                }
            }
        }

        // 2. Mouse Dock in GUI / Virtual Mouse mode
        if self.show_mouse_dock() {
            for (kind, label, rect) in self.mouse_dock_items() {
                let active = match kind {
                    MouseDockBtn::DragLock => self.mouse_drag_lock,
                    MouseDockBtn::ShiftToggle => self.gui_shift_lock,
                    _ => self
                        .pointers
                        .values()
                        .any(|r| matches!(r, PointerRole::MouseDock { btn } if *btn == kind)),
                };
                let fill = if active {
                    argb(225, 16, 185, 129)
                } else {
                    argb(196, 15, 23, 42)
                };
                let stroke = if active {
                    argb(245, 167, 243, 208)
                } else {
                    argb(190, 56, 189, 248)
                };
                batch.push_round_rect(rect, 6.0 * dp, fill, stroke, 1.2 * dp);
                let (cx, cy) = rect.center();
                batch.push_text(cx, cy, 10.5 * dp, argb(248, 248, 250, 252), label);
            }
        }

        // 3. Built-in Pure-Rust Virtual Keyboard
        if self.keyboard_open {
            let panel = self.keyboard_panel_rect();
            batch.push_round_rect(
                panel,
                10.0 * dp,
                argb(224, 12, 18, 30),
                argb(200, 56, 189, 248),
                1.4 * dp,
            );
            let pressed_vk: HashSet<(usize, usize)> = self
                .pointers
                .values()
                .filter_map(|r| match *r {
                    PointerRole::VirtualKey { row, col, .. } => Some((row, col)),
                    _ => None,
                })
                .collect();
            let rows = self.active_kb_rows();
            for (r_idx, row) in rows.iter().enumerate() {
                for (c_idx, spec) in row.iter().enumerate() {
                    let Some(rect) = self.kb_key_rect(r_idx, c_idx) else {
                        continue;
                    };
                    let sticky_active = match spec.action {
                        VKeyAction::StickyShift => self.sticky_shift.is_active(),
                        VKeyAction::StickyCtrl => self.sticky_ctrl.is_active(),
                        VKeyAction::StickyAlt => self.sticky_alt.is_active(),
                        _ => false,
                    };
                    let sticky_locked = match spec.action {
                        VKeyAction::StickyShift => self.sticky_shift == StickyModState::Locked,
                        VKeyAction::StickyCtrl => self.sticky_ctrl == StickyModState::Locked,
                        VKeyAction::StickyAlt => self.sticky_alt == StickyModState::Locked,
                        _ => false,
                    };
                    let is_pressed = pressed_vk.contains(&(r_idx, c_idx));
                    let fill = if is_pressed {
                        argb(240, 16, 185, 129)
                    } else if sticky_locked {
                        argb(235, 245, 158, 11)
                    } else if sticky_active {
                        argb(225, 14, 165, 233)
                    } else if matches!(spec.action, VKeyAction::CloseKeyboard) {
                        argb(215, 220, 38, 38)
                    } else if matches!(spec.action, VKeyAction::OpenIme) {
                        argb(215, 16, 185, 129)
                    } else {
                        argb(208, 30, 41, 59)
                    };
                    let stroke = if is_pressed || sticky_active {
                        argb(245, 224, 242, 254)
                    } else {
                        argb(150, 100, 116, 139)
                    };
                    batch.push_round_rect(rect, 5.0 * dp, fill, stroke, 1.0 * dp);
                    let display = if self.sticky_shift.is_active() {
                        spec.shifted_label.unwrap_or(spec.label)
                    } else {
                        spec.label
                    };
                    let (cx, cy) = rect.center();
                    let chars = display.chars().count().max(1) as f32;
                    let font_px = (rect.height() * 0.42)
                        .min((rect.width() * 0.84) / (chars * 0.58).max(1.0))
                        .clamp(8.0 * dp, 13.5 * dp);
                    batch.push_text(cx, cy, font_px, argb(248, 248, 250, 252), display);
                }
            }
        }

        // 4. Virtual Mouse Cursor Arrow (when virtual mouse mode is active)
        if self.virtual_mouse_cursor_visible() {
            let cx = self.cursor_norm.0.clamp(0.0, 1.0) * self.view_w;
            let cy = self.cursor_norm.1.clamp(0.0, 1.0) * self.view_h;
            batch.push_cursor_arrow(cx, cy, dp, argb(255, 255, 255, 255), argb(255, 15, 23, 42));
        }

        // 5. Clean draggable circular quick-switch orb (2x2 grid icon, no redundant text label)
        let orb = self.orb_rect();
        let (ox, oy) = orb.center();
        let or = orb.width() * 0.5;
        batch.push_circle(
            ox,
            oy,
            or,
            argb(206, 12, 20, 26),
            argb(235, 52, 211, 153),
            1.6 * dp,
        );
        let cell = 4.4 * dp;
        let gap = 1.6 * dp;
        for row in 0..2 {
            for col in 0..2 {
                let l = ox + if col == 0 { -(cell + gap) } else { gap };
                let t = oy + if row == 0 { -(cell + gap) } else { gap };
                batch.push_round_rect(
                    RectPx {
                        l,
                        t,
                        r: l + cell,
                        b: t + cell,
                    },
                    1.2 * dp,
                    argb(245, 226, 252, 240),
                    0,
                    0.0,
                );
            }
        }

        batch
    }
}

fn bedrock_surface_colors(alpha: u8, pressed: bool, toggled: bool) -> (i32, i32, i32, i32) {
    if pressed {
        (
            argb(alpha.max(215), 228, 234, 242),
            argb(248, 255, 255, 255),
            argb(120, 255, 255, 255),
            argb(248, 24, 28, 34),
        )
    } else if toggled {
        (
            argb(alpha.max(205), 236, 226, 194),
            argb(246, 253, 224, 71),
            argb(100, 255, 255, 255),
            argb(248, 28, 24, 16),
        )
    } else {
        (
            argb((alpha as f32 * 0.66) as u8, 40, 44, 52),
            argb((alpha as f32 * 0.84) as u8, 224, 230, 238),
            argb((alpha as f32 * 0.28) as u8, 255, 255, 255),
            argb(242, 244, 247, 250),
        )
    }
}

fn push_dpad_arrow_triangle(
    batch: &mut OverlayRenderBatch,
    cx: f32,
    cy: f32,
    rad: f32,
    dx: f32,
    dy: f32,
    color: i32,
) {
    let len = (dx * dx + dy * dy).sqrt().max(1e-4);
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;
    let tip = (cx + ux * rad, cy + uy * rad);
    let bl = (
        cx - ux * (rad * 0.65) + px * (rad * 0.82),
        cy - uy * (rad * 0.65) + py * (rad * 0.82),
    );
    let br = (
        cx - ux * (rad * 0.65) - px * (rad * 0.82),
        cy - uy * (rad * 0.65) - py * (rad * 0.82),
    );
    batch.push_triangle(tip, bl, br, color, 0);
}

fn push_bedrock_icon(
    batch: &mut OverlayRenderBatch,
    icon: OverlayIcon,
    cx: f32,
    cy: f32,
    size: f32,
    color: i32,
    dp: f32,
) {
    let r = size * 0.5;
    let sw = (size * 0.095).clamp(1.6 * dp, 3.2 * dp);
    match icon {
        OverlayIcon::Jump => {
            // Iconic Bedrock Jump: upward arrow + horizontal wing-step base bar
            batch.push_triangle(
                (cx, cy - r * 0.82),
                (cx - r * 0.66, cy - r * 0.04),
                (cx + r * 0.66, cy - r * 0.04),
                color,
                0,
            );
            batch.push_round_rect(
                RectPx::from_center(cx, cy + r * 0.24, r * 0.44, r * 0.56),
                1.0 * dp,
                color,
                0,
                0.0,
            );
            batch.push_round_rect(
                RectPx::from_center(cx, cy + r * 0.72, r * 1.24, sw * 1.15),
                1.0 * dp,
                color,
                0,
                0.0,
            );
        }
        OverlayIcon::Sneak => {
            // Iconic Bedrock Sneak / Crouch: outer diamond + downward chevron crouch glyph
            let d = r * 0.72;
            batch.push_line(cx, cy - d, cx + d, cy, color, sw);
            batch.push_line(cx + d, cy, cx, cy + d, color, sw);
            batch.push_line(cx, cy + d, cx - d, cy, color, sw);
            batch.push_line(cx - d, cy, cx, cy - d, color, sw);
            batch.push_triangle(
                (cx, cy + r * 0.42),
                (cx - r * 0.34, cy - r * 0.14),
                (cx + r * 0.34, cy - r * 0.14),
                color,
                0,
            );
        }
        OverlayIcon::Sprint => {
            // Double forward chevrons (»)
            for off in [-r * 0.28, r * 0.24] {
                let x0 = cx + off - r * 0.24;
                let x1 = cx + off + r * 0.26;
                batch.push_line(x0, cy - r * 0.52, x1, cy, color, sw * 1.1);
                batch.push_line(x1, cy, x0, cy + r * 0.52, color, sw * 1.1);
            }
        }
        OverlayIcon::Attack => {
            // Iconic Bedrock Minecraft Sword silhouette (bottom-left hilt -> top-right blade tip)
            batch.push_line(
                cx - r * 0.30,
                cy + r * 0.30,
                cx + r * 0.64,
                cy - r * 0.64,
                color,
                sw * 1.65,
            );
            // Sharp tip
            batch.push_triangle(
                (cx + r * 0.78, cy - r * 0.78),
                (cx + r * 0.34, cy - r * 0.68),
                (cx + r * 0.68, cy - r * 0.34),
                color,
                0,
            );
            // Crossguard
            batch.push_line(
                cx - r * 0.56,
                cy + r * 0.04,
                cx - r * 0.04,
                cy + r * 0.56,
                color,
                sw * 1.3,
            );
            // Hilt + pommel
            batch.push_line(
                cx - r * 0.32,
                cy + r * 0.32,
                cx - r * 0.68,
                cy + r * 0.68,
                color,
                sw * 1.25,
            );
            batch.push_circle(cx - r * 0.70, cy + r * 0.70, sw * 0.9, color, 0, 0.0);
        }
        OverlayIcon::UseItem => {
            // Iconic Bedrock Isometric 3D Minecraft Cube
            let top = (cx, cy - r * 0.76);
            let tr = (cx + r * 0.68, cy - r * 0.36);
            let br = (cx + r * 0.68, cy + r * 0.38);
            let bot = (cx, cy + r * 0.78);
            let bl = (cx - r * 0.68, cy + r * 0.38);
            let tl = (cx - r * 0.68, cy - r * 0.36);
            let mid = (cx, cy + r * 0.02);
            // Soft top face highlight
            let top_fill = argb(((color as u32 >> 24) as f32 * 0.28) as u8, 255, 255, 255);
            batch.push_triangle(top, tr, mid, top_fill, 0);
            batch.push_triangle(top, mid, tl, top_fill, 0);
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
                batch.push_line(a.0, a.1, b.0, b.1, color, sw);
            }
        }
        OverlayIcon::Drop => {
            // Downward drop arrow into open tray
            batch.push_line(cx, cy - r * 0.70, cx, cy + r * 0.22, color, sw * 1.1);
            batch.push_triangle(
                (cx, cy + r * 0.44),
                (cx - r * 0.42, cy - r * 0.04),
                (cx + r * 0.42, cy - r * 0.04),
                color,
                0,
            );
            batch.push_line(
                cx - r * 0.64,
                cy + r * 0.36,
                cx - r * 0.64,
                cy + r * 0.70,
                color,
                sw,
            );
            batch.push_line(
                cx - r * 0.64,
                cy + r * 0.70,
                cx + r * 0.64,
                cy + r * 0.70,
                color,
                sw,
            );
            batch.push_line(
                cx + r * 0.64,
                cy + r * 0.70,
                cx + r * 0.64,
                cy + r * 0.36,
                color,
                sw,
            );
        }
        OverlayIcon::Offhand => {
            // Dual swap arrows (⇄)
            batch.push_line(
                cx - r * 0.56,
                cy - r * 0.28,
                cx + r * 0.34,
                cy - r * 0.28,
                color,
                sw,
            );
            batch.push_triangle(
                (cx + r * 0.66, cy - r * 0.28),
                (cx + r * 0.20, cy - r * 0.60),
                (cx + r * 0.20, cy + r * 0.04),
                color,
                0,
            );
            batch.push_line(
                cx + r * 0.56,
                cy + r * 0.28,
                cx - r * 0.34,
                cy + r * 0.28,
                color,
                sw,
            );
            batch.push_triangle(
                (cx - r * 0.66, cy + r * 0.28),
                (cx - r * 0.20, cy - r * 0.04),
                (cx - r * 0.20, cy + r * 0.60),
                color,
                0,
            );
        }
        OverlayIcon::Pause => {
            // Iconic Bedrock Pause (||)
            let bar_w = (r * 0.38).max(2.6 * dp);
            let bar_h = r * 1.32;
            batch.push_round_rect(
                RectPx::from_center(cx - r * 0.34, cy, bar_w, bar_h),
                1.0 * dp,
                color,
                0,
                0.0,
            );
            batch.push_round_rect(
                RectPx::from_center(cx + r * 0.34, cy, bar_w, bar_h),
                1.0 * dp,
                color,
                0,
                0.0,
            );
        }
        OverlayIcon::Chat => {
            // Iconic Bedrock Chat speech bubble
            batch.push_round_rect(
                RectPx::from_center(cx, cy - r * 0.10, r * 1.44, r * 1.06),
                2.2 * dp,
                0,
                color,
                sw,
            );
            batch.push_triangle(
                (cx - r * 0.48, cy + r * 0.74),
                (cx - r * 0.44, cy + r * 0.36),
                (cx - r * 0.04, cy + r * 0.38),
                color,
                0,
            );
            batch.push_line(
                cx - r * 0.42,
                cy - r * 0.22,
                cx + r * 0.42,
                cy - r * 0.22,
                color,
                sw * 0.85,
            );
            batch.push_line(
                cx - r * 0.42,
                cy + r * 0.06,
                cx + r * 0.18,
                cy + r * 0.06,
                color,
                sw * 0.85,
            );
        }
        OverlayIcon::Perspective => {
            // Camera / Perspective (F5)
            batch.push_round_rect(
                RectPx::from_center(cx, cy + r * 0.08, r * 1.48, r * 0.98),
                2.0 * dp,
                0,
                color,
                sw,
            );
            batch.push_round_rect(
                RectPx::from_center(cx, cy - r * 0.52, r * 0.62, r * 0.26),
                1.0 * dp,
                color,
                0,
                0.0,
            );
            batch.push_circle(cx, cy + r * 0.08, r * 0.28, 0, color, sw * 0.95);
        }
        OverlayIcon::Inventory => {
            // Iconic Bedrock 3 horizontal dots (• • •)
            let dot_r = (r * 0.22).clamp(2.2 * dp, 4.4 * dp);
            let step = r * 0.56;
            for off in [-step, 0.0, step] {
                batch.push_circle(cx + off, cy, dot_r, color, 0, 0.0);
            }
        }
        OverlayIcon::Keyboard => {
            batch.push_round_rect(
                RectPx::from_center(cx, cy, r * 1.56, r * 1.04),
                2.0 * dp,
                0,
                color,
                sw * 0.9,
            );
            let dot = (r * 0.11).max(1.2 * dp);
            for ry in [-r * 0.20, r * 0.18] {
                for rx in [-r * 0.46, -r * 0.16, r * 0.16, r * 0.46] {
                    batch.push_circle(cx + rx, cy + ry, dot, color, 0, 0.0);
                }
            }
        }
        OverlayIcon::Ime => {
            batch.push_text(
                cx,
                cy,
                (size * 0.52).clamp(9.0 * dp, 13.0 * dp),
                color,
                "VN",
            );
        }
        OverlayIcon::Mouse => {
            batch.push_round_rect(
                RectPx::from_center(cx, cy, r * 0.96, r * 1.44),
                r * 0.46,
                0,
                color,
                sw,
            );
            batch.push_line(cx, cy - r * 0.46, cx, cy - r * 0.06, color, sw);
        }
        OverlayIcon::Auto | OverlayIcon::TextOnly => {}
    }
}

fn dpad_cell_clamped(x: f32, y: f32, rect: RectPx) -> (usize, usize) {
    let rel_x = ((x - rect.l) / rect.width().max(1.0)).clamp(0.0, 0.999);
    let rel_y = ((y - rect.t) / rect.height().max(1.0)).clamp(0.0, 0.999);
    let col = ((rel_x * 3.0) as usize).min(2);
    let row = ((rel_y * 3.0) as usize).min(2);
    (row, col)
}

pub fn android_meta_to_glfw_mods(meta_state: i32) -> i32 {
    let mut mods = 0;
    // KeyEvent.META_SHIFT_ON = 0x1, META_ALT_ON = 0x2, META_CTRL_ON = 0x1000
    if (meta_state & 0x1) != 0 {
        mods |= GLFW_MOD_SHIFT;
    }
    if (meta_state & 0x1000) != 0 {
        mods |= GLFW_MOD_CONTROL;
    }
    if (meta_state & 0x2) != 0 {
        mods |= GLFW_MOD_ALT;
    }
    mods
}

pub fn android_keycode_to_glfw_key(kc: i32) -> Option<i32> {
    // Verified android.view.KeyEvent keycode table -> GLFW_KEY_*.
    match kc {
        7..=16 => Some(GLFW_KEY_0 + (kc - 7)), // KEYCODE_0..KEYCODE_9
        19 => Some(GLFW_KEY_UP),               // KEYCODE_DPAD_UP
        20 => Some(GLFW_KEY_DOWN),             // KEYCODE_DPAD_DOWN
        21 => Some(GLFW_KEY_LEFT),             // KEYCODE_DPAD_LEFT
        22 => Some(GLFW_KEY_RIGHT),            // KEYCODE_DPAD_RIGHT
        29..=54 => Some(GLFW_KEY_A + (kc - 29)), // KEYCODE_A..KEYCODE_Z
        55 => Some(GLFW_KEY_COMMA),            // KEYCODE_COMMA
        56 => Some(GLFW_KEY_PERIOD),           // KEYCODE_PERIOD
        57 => Some(GLFW_KEY_LEFT_ALT),         // KEYCODE_ALT_LEFT
        58 => Some(GLFW_KEY_RIGHT_ALT),        // KEYCODE_ALT_RIGHT
        59 => Some(GLFW_KEY_LEFT_SHIFT),       // KEYCODE_SHIFT_LEFT
        60 => Some(GLFW_KEY_RIGHT_SHIFT),      // KEYCODE_SHIFT_RIGHT
        61 => Some(GLFW_KEY_TAB),              // KEYCODE_TAB
        62 => Some(GLFW_KEY_SPACE),            // KEYCODE_SPACE
        66 => Some(GLFW_KEY_ENTER),            // KEYCODE_ENTER
        67 => Some(GLFW_KEY_BACKSPACE),        // KEYCODE_DEL
        68 => Some(GLFW_KEY_GRAVE_ACCENT),     // KEYCODE_GRAVE
        69 => Some(GLFW_KEY_MINUS),            // KEYCODE_MINUS
        70 => Some(GLFW_KEY_EQUAL),            // KEYCODE_EQUALS
        71 => Some(GLFW_KEY_LEFT_BRACKET),     // KEYCODE_LEFT_BRACKET
        72 => Some(GLFW_KEY_RIGHT_BRACKET),    // KEYCODE_RIGHT_BRACKET
        73 => Some(GLFW_KEY_BACKSLASH),        // KEYCODE_BACKSLASH
        74 => Some(GLFW_KEY_SEMICOLON),        // KEYCODE_SEMICOLON
        75 => Some(GLFW_KEY_APOSTROPHE),       // KEYCODE_APOSTROPHE
        76 => Some(GLFW_KEY_SLASH),            // KEYCODE_SLASH
        92 => Some(GLFW_KEY_PAGE_UP),          // KEYCODE_PAGE_UP
        93 => Some(GLFW_KEY_PAGE_DOWN),        // KEYCODE_PAGE_DOWN
        111 => Some(GLFW_KEY_ESCAPE),          // KEYCODE_ESCAPE
        112 => Some(GLFW_KEY_DELETE),          // KEYCODE_FORWARD_DEL
        113 => Some(GLFW_KEY_LEFT_CONTROL),    // KEYCODE_CTRL_LEFT
        114 => Some(GLFW_KEY_RIGHT_CONTROL),   // KEYCODE_CTRL_RIGHT
        115 => Some(GLFW_KEY_CAPS_LOCK),       // KEYCODE_CAPS_LOCK
        122 => Some(GLFW_KEY_HOME),            // KEYCODE_MOVE_HOME
        123 => Some(GLFW_KEY_END),             // KEYCODE_MOVE_END
        124 => Some(GLFW_KEY_INSERT),          // KEYCODE_INSERT
        131..=142 => Some(GLFW_KEY_F1 + (kc - 131)), // KEYCODE_F1..KEYCODE_F12
        160 => Some(GLFW_KEY_ENTER),           // KEYCODE_NUMPAD_ENTER
        _ => None,
    }
}

pub fn android_keycode_to_glfw_gamepad_button(kc: i32) -> Option<usize> {
    // Standard GLFW_GAMEPAD_BUTTON_* indices 0..14.
    match kc {
        96 => Some(0),   // BUTTON_A
        97 => Some(1),   // BUTTON_B
        99 => Some(2),   // BUTTON_X
        100 => Some(3),  // BUTTON_Y
        102 => Some(4),  // BUTTON_L1 -> LEFT_BUMPER
        103 => Some(5),  // BUTTON_R1 -> RIGHT_BUMPER
        109 => Some(6),  // BUTTON_SELECT -> BACK
        108 => Some(7),  // BUTTON_START -> START
        110 => Some(8),  // BUTTON_MODE -> GUIDE
        106 => Some(9),  // BUTTON_THUMBL
        107 => Some(10), // BUTTON_THUMBR
        19 => Some(11),  // DPAD_UP
        22 => Some(12),  // DPAD_RIGHT
        20 => Some(13),  // DPAD_DOWN
        21 => Some(14),  // DPAD_LEFT
        _ => None,
    }
}

// =========================================================================
// Process-wide singleton + loopback session link used by Android JNI exports
// =========================================================================

struct OverlayRuntime {
    engine: Mutex<OverlayEngine>,
    cached_batch: Mutex<OverlayRenderBatch>,
    pending_async_actions: AtomicI32,
    wire_tx: Mutex<Option<mpsc::Sender<String>>>,
    link_stop: Mutex<Option<Arc<AtomicBool>>>,
    session_id: Mutex<String>,
}

static OVERLAY_RT: OnceLock<OverlayRuntime> = OnceLock::new();

fn overlay_rt() -> &'static OverlayRuntime {
    OVERLAY_RT.get_or_init(|| OverlayRuntime {
        engine: Mutex::new(OverlayEngine::default()),
        cached_batch: Mutex::new(OverlayRenderBatch::default()),
        pending_async_actions: AtomicI32::new(0),
        wire_tx: Mutex::new(None),
        link_stop: Mutex::new(None),
        session_id: Mutex::new(String::new()),
    })
}

pub fn overlay_take_pending_actions() -> i32 {
    overlay_rt().pending_async_actions.swap(0, Ordering::AcqRel)
}

fn flush_engine_wire(lines: Vec<String>) {
    if lines.is_empty() {
        return;
    }
    if let Ok(guard) = overlay_rt().wire_tx.lock() {
        if let Some(ref tx) = *guard {
            for line in lines {
                let _ = tx.send(line);
            }
        }
    }
}

pub fn overlay_disconnect_session() {
    if let Ok(mut stop_guard) = overlay_rt().link_stop.lock() {
        if let Some(flag) = stop_guard.take() {
            flag.store(true, Ordering::Release);
        }
    }
    if let Ok(mut tx_guard) = overlay_rt().wire_tx.lock() {
        *tx_guard = None;
    }
    if let Ok(mut sid) = overlay_rt().session_id.lock() {
        sid.clear();
    }
    if let Ok(mut eng) = overlay_rt().engine.lock() {
        eng.release_all_held();
        eng.keyboard_open = false;
        eng.ime_open = false;
        eng.virtual_mouse_forced = false;
        eng.grabbing = false;
        let _ = eng.take_wire_lines();
    }
}

pub fn overlay_connect_from_bridge_dir(files_dir: &Path) {
    let info_path = files_dir.join(".thk_bridge").join("overlay_session.json");
    let Ok(raw) = fs::read_to_string(&info_path) else {
        return;
    };
    let Ok(info) = serde_json::from_str::<OverlaySessionInfoJson>(&raw) else {
        return;
    };
    if info.overlay_port == 0 || info.overlay_token.trim().is_empty() {
        return;
    }

    {
        let sid = overlay_rt()
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let has_tx = overlay_rt()
            .wire_tx
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false);
        if *sid == info.session_id && has_tx {
            return;
        }
    }

    overlay_disconnect_session();

    {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !info.controls_path.trim().is_empty() {
            eng.set_controls_path_and_reload(PathBuf::from(info.controls_path.trim()));
        }
        eng.set_framebuffer_size(info.window_width, info.window_height);
        let _ = eng.set_grabbing(info.grabbing);
        let _ = eng.take_wire_lines();
    }

    let Ok(stream) = TcpStream::connect(("127.0.0.1", info.overlay_port)) else {
        return;
    };
    let _ = stream.set_nodelay(true);
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };

    let (tx, rx) = mpsc::channel::<String>();
    let _ = tx.send(format!("AUTH {}\n", info.overlay_token.trim()));

    let stop = Arc::new(AtomicBool::new(false));
    {
        *overlay_rt()
            .wire_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(tx);
        *overlay_rt()
            .link_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&stop));
        *overlay_rt()
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = info.session_id;
    }

    let stop_w = Arc::clone(&stop);
    let _ = thread::Builder::new()
        .name("thk-overlay-tx".to_string())
        .spawn(move || {
            let mut sock = stream;
            while !stop_w.load(Ordering::Acquire) {
                match rx.recv_timeout(Duration::from_millis(120)) {
                    Ok(line) => {
                        if sock.write_all(line.as_bytes()).is_err() {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

    let stop_r = Arc::clone(&stop);
    let _ = thread::Builder::new()
        .name("thk-overlay-rx".to_string())
        .spawn(move || {
            let _ = read_stream.set_read_timeout(Some(Duration::from_millis(250)));
            let mut reader = BufReader::new(read_stream);
            let mut line = String::new();
            while !stop_r.load(Ordering::Acquire) {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if let Some(grab) = trimmed.strip_prefix("GRAB ") {
                            let is_grab = grab.trim() == "1";
                            let (act, lines) = {
                                let mut eng = overlay_rt()
                                    .engine
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                let act = eng.set_grabbing(is_grab);
                                (act, eng.take_wire_lines())
                            };
                            flush_engine_wire(lines);
                            overlay_rt()
                                .pending_async_actions
                                .fetch_or(act | OVERLAY_ACTION_REDRAW, Ordering::AcqRel);
                        } else if let Some(fb) = trimmed.strip_prefix("FB ") {
                            let mut parts = fb.split_whitespace();
                            if let (Some(w), Some(h)) = (
                                parts.next().and_then(|s| s.parse::<i32>().ok()),
                                parts.next().and_then(|s| s.parse::<i32>().ok()),
                            ) {
                                let mut eng = overlay_rt()
                                    .engine
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                eng.set_framebuffer_size(w, h);
                                overlay_rt()
                                    .pending_async_actions
                                    .fetch_or(OVERLAY_ACTION_REDRAW, Ordering::AcqRel);
                            }
                        } else if trimmed == "RELOAD" {
                            let mut eng = overlay_rt()
                                .engine
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            eng.reload_controls_from_disk();
                            overlay_rt()
                                .pending_async_actions
                                .fetch_or(OVERLAY_ACTION_REDRAW, Ordering::AcqRel);
                        }
                    }
                    Err(err)
                        if err.kind() == std::io::ErrorKind::WouldBlock
                            || err.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        });
}

pub fn overlay_reload_controls(controls_path: Option<&Path>) {
    {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(p) = controls_path {
            eng.set_controls_path_and_reload(p.to_path_buf());
        } else {
            eng.reload_controls_from_disk();
        }
    }
    overlay_rt()
        .pending_async_actions
        .fetch_or(OVERLAY_ACTION_REDRAW, Ordering::AcqRel);
}

pub fn overlay_configure_viewport(
    view_w: f32,
    view_h: f32,
    density: f32,
    safe_l: f32,
    safe_t: f32,
    safe_r: f32,
    safe_b: f32,
) {
    let mut eng = overlay_rt()
        .engine
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    eng.configure_viewport(view_w, view_h, density, safe_l, safe_t, safe_r, safe_b);
}

pub fn overlay_on_touch(action_masked: i32, pointer_id: i32, x: f32, y: f32, now_ms: i64) -> i32 {
    let (actions, lines) = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let act = eng.on_touch(action_masked, pointer_id, x, y, now_ms);
        (act, eng.take_wire_lines())
    };
    flush_engine_wire(lines);
    actions
}

pub fn overlay_on_tick(now_ms: i64) -> i32 {
    let (actions, lines) = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let act = eng.on_tick(now_ms);
        (act, eng.take_wire_lines())
    };
    flush_engine_wire(lines);
    actions
}

pub fn overlay_on_ime_commit(text: &str, now_ms: i64) -> i32 {
    let (actions, lines) = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let act = eng.on_ime_commit(text, now_ms);
        (act, eng.take_wire_lines())
    };
    flush_engine_wire(lines);
    actions
}

pub fn overlay_on_ime_backspace(count: i32, now_ms: i64) -> i32 {
    let (actions, lines) = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let act = eng.on_ime_backspace(count, now_ms);
        (act, eng.take_wire_lines())
    };
    flush_engine_wire(lines);
    actions
}

pub fn overlay_on_key_event(
    android_keycode: i32,
    down: bool,
    unicode_char: i32,
    meta_state: i32,
    is_gamepad: bool,
    now_ms: i64,
) -> i32 {
    let (actions, lines) = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let act = eng.on_android_key_event(
            android_keycode,
            down,
            unicode_char,
            meta_state,
            is_gamepad,
            now_ms,
        );
        (act, eng.take_wire_lines())
    };
    flush_engine_wire(lines);
    actions
}

#[allow(clippy::too_many_arguments)]
pub fn overlay_on_generic_motion(
    action_masked: i32,
    is_mouse: bool,
    is_gamepad: bool,
    x: f32,
    y: f32,
    scroll_x: f32,
    scroll_y: f32,
    axes: [f32; 6],
) -> i32 {
    let (actions, lines) = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let act = eng.on_generic_motion(
            action_masked,
            is_mouse,
            is_gamepad,
            x,
            y,
            scroll_x,
            scroll_y,
            axes,
        );
        (act, eng.take_wire_lines())
    };
    flush_engine_wire(lines);
    actions
}

pub fn overlay_set_window_focus(focused: bool) {
    let lines = {
        let mut eng = overlay_rt()
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        eng.emit_window_focus(focused);
        if !focused {
            eng.release_all_held();
        }
        eng.take_wire_lines()
    };
    flush_engine_wire(lines);
}

pub fn overlay_set_ime_open(open: bool) {
    let mut eng = overlay_rt()
        .engine
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    eng.set_ime_open(open);
}

pub fn overlay_build_render_batch() -> OverlayRenderBatch {
    let eng = overlay_rt()
        .engine
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    eng.build_render_batch()
}

pub fn overlay_prepare_render_frame() -> i32 {
    let batch = overlay_build_render_batch();
    let op_count = (batch.ints.len() / 4) as i32;
    *overlay_rt()
        .cached_batch
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = batch;
    op_count
}

pub fn overlay_copy_render_ints() -> Vec<i32> {
    overlay_rt()
        .cached_batch
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ints
        .clone()
}

pub fn overlay_copy_render_floats() -> Vec<f32> {
    overlay_rt()
        .cached_batch
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .floats
        .clone()
}

pub fn overlay_copy_render_strings() -> Vec<String> {
    overlay_rt()
        .cached_batch
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .strings
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stationary_dpad_hold_does_not_snap_to_crouch_and_clamps_diagonals() {
        let mut eng = OverlayEngine::new(OverlayLayout::bedrock_dpad_default());
        eng.configure_viewport(2400.0, 1080.0, 2.5, 0.0, 0.0, 0.0, 0.0);
        let _ = eng.set_grabbing(true);
        let _ = eng.take_wire_lines();

        let dpad_rect = eng.button_rect(&eng.layout.buttons[0]);
        // Press top-center (W)
        let wx = dpad_rect.center().0;
        let wy = dpad_rect.t + dpad_rect.height() * 0.15;
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 1, wx, wy, 100);
        let lines = eng.take_wire_lines();
        assert!(lines.iter().any(|l| l == "K 87 1\n"));
        assert!(!lines.iter().any(|l| l.starts_with("K 340 ")));

        // Another finger touches Jump while left thumb stays stationary -> W MUST stay held, NO Crouch!
        let jump_btn = eng
            .layout
            .buttons
            .iter()
            .find(|b| b.id == "jump")
            .unwrap()
            .clone();
        let jump_rect = eng.button_rect(&jump_btn);
        let (jx, jy) = jump_rect.center();
        let _ = eng.on_touch(MOTION_ACTION_POINTER_DOWN, 2, jx, jy, 140);
        let lines2 = eng.take_wire_lines();
        assert!(lines2.iter().any(|l| l == "K 32 1\n"));
        assert!(!lines2.iter().any(|l| l == "K 87 0\n"));
        assert!(!lines2.iter().any(|l| l.starts_with("K 340 ")));

        // Slide left thumb outside top-left of D-pad -> clamped to W+A diagonal
        let _ = eng.on_touch(
            MOTION_ACTION_MOVE,
            1,
            dpad_rect.l - 40.0,
            dpad_rect.t - 40.0,
            180,
        );
        let lines3 = eng.take_wire_lines();
        assert!(lines3.iter().any(|l| l == "K 65 1\n"));
        assert!(!lines3.iter().any(|l| l == "K 87 0\n"));

        // Release both
        let _ = eng.on_touch(MOTION_ACTION_POINTER_UP, 2, jx, jy, 220);
        let _ = eng.on_touch(
            MOTION_ACTION_UP,
            1,
            dpad_rect.l - 40.0,
            dpad_rect.t - 40.0,
            240,
        );
        let lines4 = eng.take_wire_lines();
        assert!(lines4.iter().any(|l| l == "K 32 0\n"));
        assert!(lines4.iter().any(|l| l == "K 87 0\n"));
        assert!(lines4.iter().any(|l| l == "K 65 0\n"));
    }

    #[test]
    fn bedrock_swap_jump_sneak_and_vector_icon_batch_work() {
        let mut layout = OverlayLayout::bedrock_dpad_default();
        layout.swap_jump_sneak = true;
        let mut eng = OverlayEngine::new(layout);
        eng.configure_viewport(2400.0, 1080.0, 2.5, 0.0, 0.0, 0.0, 0.0);
        let _ = eng.set_grabbing(true);
        let _ = eng.take_wire_lines();

        // In swapped D-pad mode, holding D-pad center triggers Space (Jump), NOT Shift
        let dpad_rect = eng.button_rect(&eng.layout.buttons[0]);
        let (dcx, dcy) = dpad_rect.center();
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 1, dcx, dcy, 100);
        let center_lines = eng.take_wire_lines();
        assert!(center_lines.iter().any(|l| l == "K 32 1\n"));
        assert!(!center_lines.iter().any(|l| l.starts_with("K 340 ")));
        let _ = eng.on_touch(MOTION_ACTION_UP, 1, dcx, dcy, 150);
        let _ = eng.take_wire_lines();

        // Tapping right Jump button toggles Shift (Sneak)
        let jump_btn = eng
            .layout
            .buttons
            .iter()
            .find(|b| b.id == "jump")
            .unwrap()
            .clone();
        let (jx, jy) = eng.button_rect(&jump_btn).center();
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 2, jx, jy, 200);
        let _ = eng.on_touch(MOTION_ACTION_UP, 2, jx, jy, 240);
        assert!(eng.take_wire_lines().iter().any(|l| l == "K 340 1\n"));

        // Bedrock icon batch emits real vector LINE and TRIANGLE ops
        let batch = eng.build_render_batch();
        let ops: Vec<i32> = (0..batch.ints.len())
            .step_by(4)
            .map(|i| batch.ints[i])
            .collect();
        assert!(ops.contains(&DRAW_OP_LINE));
        assert!(ops.contains(&DRAW_OP_TRIANGLE));
    }

    #[test]
    fn grab_transition_clears_held_keys_and_enables_direct_gui_touch() {
        let mut eng = OverlayEngine::default();
        eng.configure_viewport(2000.0, 1000.0, 2.0, 0.0, 0.0, 0.0, 0.0);
        eng.set_framebuffer_size(1000, 500);
        let _ = eng.set_grabbing(true);
        let _ = eng.take_wire_lines();

        // Toggle Sprint on
        let sprint_rect = eng.button_rect(&eng.layout.buttons[1]);
        let (sx, sy) = sprint_rect.center();
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 1, sx, sy, 100);
        let _ = eng.on_touch(MOTION_ACTION_UP, 1, sx, sy, 130);
        assert!(eng.take_wire_lines().iter().any(|l| l == "K 341 1\n"));

        // Transition to GUI (isGrabbing = false) -> Sprint Ctrl MUST release!
        let _ = eng.set_grabbing(false);
        let release_lines = eng.take_wire_lines();
        assert!(release_lines.iter().any(|l| l == "K 341 0\n"));

        // Direct tap at screen (1000, 500) -> exact FB (500, 250) + timed 55ms LMB pulse!
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 5, 1000.0, 500.0, 200);
        let _ = eng.on_touch(MOTION_ACTION_UP, 5, 1000.0, 500.0, 260);
        let tap_lines = eng.take_wire_lines();
        assert!(tap_lines.iter().any(|l| l == "P 500.00 250.00\n"));
        assert!(tap_lines.iter().any(|l| l == "M 0 1\n"));
        assert!(!tap_lines.iter().any(|l| l == "M 0 0\n"));

        // After 60 ms tick, LMB releases cleanly
        let _ = eng.on_tick(320);
        let tick_lines = eng.take_wire_lines();
        assert!(tick_lines.iter().any(|l| l == "M 0 0\n"));
    }

    #[test]
    fn virtual_keyboard_sticky_shift_and_ime_commit_work_without_forced_enter() {
        let mut eng = OverlayEngine::default();
        eng.configure_viewport(2400.0, 1080.0, 2.5, 0.0, 0.0, 0.0, 0.0);
        let _ = eng.set_grabbing(false);
        let _ = eng.take_wire_lines();

        // Tap KB toggle button
        let kb_idx = eng
            .layout
            .buttons
            .iter()
            .position(|b| matches!(b.binding, OverlayBinding::ToggleKeyboard))
            .unwrap();
        let (kx, ky) = eng.button_rect(&eng.layout.buttons[kb_idx]).center();
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 1, kx, ky, 100);
        let _ = eng.on_touch(MOTION_ACTION_UP, 1, kx, ky, 120);
        assert!(eng.keyboard_open);

        // Tap Shift (row 3, col 0) -> OneShot Shift active
        let shift_r = eng.kb_key_rect(3, 0).unwrap();
        let (shx, shy) = shift_r.center();
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 2, shx, shy, 200);
        let _ = eng.on_touch(MOTION_ACTION_UP, 2, shx, shy, 220);
        assert!(eng.take_wire_lines().iter().any(|l| l == "K 340 1\n"));

        // Tap 'a' (row 3, col 1) -> emits Key A + Char 'A' (65) with Shift mod, then releases OneShot Shift
        let a_r = eng.kb_key_rect(3, 1).unwrap();
        let (ax, ay) = a_r.center();
        let _ = eng.on_touch(MOTION_ACTION_DOWN, 3, ax, ay, 240);
        let _ = eng.on_touch(MOTION_ACTION_UP, 3, ax, ay, 260);
        let k_lines = eng.take_wire_lines();
        assert!(k_lines.iter().any(|l| l == "K 65 1\n"));
        assert!(k_lines.iter().any(|l| l == "C 65 1\n"));
        assert!(k_lines.iter().any(|l| l == "K 340 0\n"));
        assert!(k_lines.iter().any(|l| l == "K 65 0\n"));

        // IME commit Vietnamese UTF-8 directly without forced Enter
        let _ = eng.on_ime_commit("Xin chào", 400);
        let ime_lines = eng.take_wire_lines();
        assert_eq!(ime_lines.len(), "Xin chào".chars().count());
        assert!(!ime_lines.iter().any(|l| l.starts_with("K 257 ")));

        // Android Back closes virtual keyboard before sending Escape
        let _ = eng.on_android_key_event(4, true, 0, 0, false, 500);
        assert!(!eng.keyboard_open);
        assert!(eng.take_wire_lines().is_empty());

        // Second Back sends Escape pulse
        let _ = eng.on_android_key_event(4, true, 0, 0, false, 520);
        assert!(eng.take_wire_lines().iter().any(|l| l == "K 256 1\n"));
    }

    #[test]
    fn android_keyboard_and_gamepad_translations_are_complete() {
        assert_eq!(android_keycode_to_glfw_key(29), Some(GLFW_KEY_A));
        assert_eq!(android_keycode_to_glfw_key(54), Some(GLFW_KEY_Z));
        assert_eq!(android_keycode_to_glfw_key(67), Some(GLFW_KEY_BACKSPACE));
        assert_eq!(android_keycode_to_glfw_key(131), Some(GLFW_KEY_F1));
        assert_eq!(android_keycode_to_glfw_key(142), Some(GLFW_KEY_F12));
        assert_eq!(android_keycode_to_glfw_gamepad_button(96), Some(0));
        assert_eq!(android_keycode_to_glfw_gamepad_button(108), Some(7));

        let batch = OverlayEngine::default().build_render_batch();
        assert!(!batch.ints.is_empty());
        assert_eq!(batch.ints.len() / 4, batch.floats.len() / 6);
    }

    #[test]
    fn overlay_default_controls_have_zero_overlap_in_portrait_and_landscape() {
        for preset in [
            OverlayPreset::JoystickAim,
            OverlayPreset::DpadAction,
            OverlayPreset::ClassicTouch,
        ] {
            for swap in [false, true] {
                for (name, vw, vh, dp) in [
                    ("portrait_1280x2772", 1280.0_f32, 2772.0_f32, 3.1_f32),
                    ("landscape_2772x1280", 2772.0_f32, 1280.0_f32, 3.1_f32),
                ] {
                    let mut layout = OverlayLayout::from_preset(preset);
                    layout.swap_jump_sneak = swap;
                    let mut eng = OverlayEngine::new(layout);
                    eng.configure_viewport(vw, vh, dp, 0.0, 40.0 * dp, 0.0, 24.0 * dp);
                    let rects: Vec<(&str, RectPx)> = eng
                        .layout
                        .buttons
                        .iter()
                        .map(|b| (b.id.as_str(), eng.button_rect(b)))
                        .collect();
                    for i in 0..rects.len() {
                        let (id_a, ra) = rects[i];
                        for &(id_b, rb) in &rects[(i + 1)..] {
                            let ov_w = ra.r.min(rb.r) - ra.l.max(rb.l);
                            let ov_h = ra.b.min(rb.b) - ra.t.max(rb.t);
                            assert!(
                                ov_w <= 1.0 || ov_h <= 1.0,
                                "{preset:?} swap={swap} {name}: overlay '{id_a}' ({ra:?}) overlaps '{id_b}' ({rb:?})"
                            );
                        }
                    }
                }
            }
        }
    }
}

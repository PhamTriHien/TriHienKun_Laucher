use crate::error::ThkResult;
use crate::paths::SafePath;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const MOBILE_CONTROLS_FILE: &str = "mobile_controls.json";

pub const GLFW_MOUSE_BUTTON_LEFT: i32 = 0;
pub const GLFW_MOUSE_BUTTON_RIGHT: i32 = 1;
pub const GLFW_MOUSE_BUTTON_MIDDLE: i32 = 2;

pub const GLFW_KEY_SPACE: i32 = 32;
pub const GLFW_KEY_APOSTROPHE: i32 = 39;
pub const GLFW_KEY_COMMA: i32 = 44;
pub const GLFW_KEY_MINUS: i32 = 45;
pub const GLFW_KEY_PERIOD: i32 = 46;
pub const GLFW_KEY_SLASH: i32 = 47;
pub const GLFW_KEY_0: i32 = 48;
pub const GLFW_KEY_1: i32 = 49;
pub const GLFW_KEY_2: i32 = 50;
pub const GLFW_KEY_3: i32 = 51;
pub const GLFW_KEY_4: i32 = 52;
pub const GLFW_KEY_5: i32 = 53;
pub const GLFW_KEY_6: i32 = 54;
pub const GLFW_KEY_7: i32 = 55;
pub const GLFW_KEY_8: i32 = 56;
pub const GLFW_KEY_9: i32 = 57;
pub const GLFW_KEY_SEMICOLON: i32 = 59;
pub const GLFW_KEY_EQUAL: i32 = 61;

pub const GLFW_KEY_A: i32 = 65;
pub const GLFW_KEY_B: i32 = 66;
pub const GLFW_KEY_C: i32 = 67;
pub const GLFW_KEY_D: i32 = 68;
pub const GLFW_KEY_E: i32 = 69;
pub const GLFW_KEY_F: i32 = 70;
pub const GLFW_KEY_G: i32 = 71;
pub const GLFW_KEY_H: i32 = 72;
pub const GLFW_KEY_I: i32 = 73;
pub const GLFW_KEY_J: i32 = 74;
pub const GLFW_KEY_K: i32 = 75;
pub const GLFW_KEY_L: i32 = 76;
pub const GLFW_KEY_M: i32 = 77;
pub const GLFW_KEY_N: i32 = 78;
pub const GLFW_KEY_O: i32 = 79;
pub const GLFW_KEY_P: i32 = 80;
pub const GLFW_KEY_Q: i32 = 81;
pub const GLFW_KEY_R: i32 = 82;
pub const GLFW_KEY_S: i32 = 83;
pub const GLFW_KEY_T: i32 = 84;
pub const GLFW_KEY_U: i32 = 85;
pub const GLFW_KEY_V: i32 = 86;
pub const GLFW_KEY_W: i32 = 87;
pub const GLFW_KEY_X: i32 = 88;
pub const GLFW_KEY_Y: i32 = 89;
pub const GLFW_KEY_Z: i32 = 90;
pub const GLFW_KEY_LEFT_BRACKET: i32 = 91;
pub const GLFW_KEY_BACKSLASH: i32 = 92;
pub const GLFW_KEY_RIGHT_BRACKET: i32 = 93;
pub const GLFW_KEY_GRAVE_ACCENT: i32 = 96;

pub const GLFW_KEY_ESCAPE: i32 = 256;
pub const GLFW_KEY_ENTER: i32 = 257;
pub const GLFW_KEY_TAB: i32 = 258;
pub const GLFW_KEY_BACKSPACE: i32 = 259;
pub const GLFW_KEY_INSERT: i32 = 260;
pub const GLFW_KEY_DELETE: i32 = 261;
pub const GLFW_KEY_RIGHT: i32 = 262;
pub const GLFW_KEY_LEFT: i32 = 263;
pub const GLFW_KEY_DOWN: i32 = 264;
pub const GLFW_KEY_UP: i32 = 265;
pub const GLFW_KEY_PAGE_UP: i32 = 266;
pub const GLFW_KEY_PAGE_DOWN: i32 = 267;
pub const GLFW_KEY_HOME: i32 = 268;
pub const GLFW_KEY_END: i32 = 269;
pub const GLFW_KEY_CAPS_LOCK: i32 = 280;

pub const GLFW_KEY_F1: i32 = 290;
pub const GLFW_KEY_F2: i32 = 291;
pub const GLFW_KEY_F3: i32 = 292;
pub const GLFW_KEY_F4: i32 = 293;
pub const GLFW_KEY_F5: i32 = 294;
pub const GLFW_KEY_F6: i32 = 295;
pub const GLFW_KEY_F7: i32 = 296;
pub const GLFW_KEY_F8: i32 = 297;
pub const GLFW_KEY_F9: i32 = 298;
pub const GLFW_KEY_F10: i32 = 299;
pub const GLFW_KEY_F11: i32 = 300;
pub const GLFW_KEY_F12: i32 = 301;

pub const GLFW_KEY_LEFT_SHIFT: i32 = 340;
pub const GLFW_KEY_LEFT_CONTROL: i32 = 341;
pub const GLFW_KEY_LEFT_ALT: i32 = 342;
pub const GLFW_KEY_RIGHT_SHIFT: i32 = 344;
pub const GLFW_KEY_RIGHT_CONTROL: i32 = 345;
pub const GLFW_KEY_RIGHT_ALT: i32 = 346;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BedrockControlPreset {
    #[default]
    JoystickAim,
    DpadAction,
    ClassicTouch,
}

impl BedrockControlPreset {
    pub const ALL: [Self; 3] = [Self::JoystickAim, Self::DpadAction, Self::ClassicTouch];

    pub fn label(self, is_vi: bool) -> &'static str {
        match (self, is_vi) {
            (Self::JoystickAim, true) => "Joystick 1.20+",
            (Self::JoystickAim, false) => "Joystick & Aim",
            (Self::DpadAction, true) => "D-Pad + Nút",
            (Self::DpadAction, false) => "D-Pad & Buttons",
            (Self::ClassicTouch, true) => "Classic Touch",
            (Self::ClassicTouch, false) => "Classic Touch",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlIcon {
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

impl ControlIcon {
    pub fn resolve(self, btn_id: &str, binding: ControlBinding) -> Self {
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
            ControlBinding::Key {
                primary: GLFW_KEY_SPACE,
                ..
            } => Self::Jump,
            ControlBinding::Key {
                primary: GLFW_KEY_LEFT_SHIFT | GLFW_KEY_RIGHT_SHIFT,
                ..
            } => Self::Sneak,
            ControlBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL | GLFW_KEY_RIGHT_CONTROL,
                ..
            } => Self::Sprint,
            ControlBinding::MouseButton {
                button: GLFW_MOUSE_BUTTON_LEFT,
            } => Self::Attack,
            ControlBinding::MouseButton {
                button: GLFW_MOUSE_BUTTON_RIGHT,
            } => Self::UseItem,
            ControlBinding::Key {
                primary: GLFW_KEY_Q,
                ..
            } => Self::Drop,
            ControlBinding::Key {
                primary: GLFW_KEY_F,
                ..
            } => Self::Offhand,
            ControlBinding::Key {
                primary: GLFW_KEY_ESCAPE,
                ..
            } => Self::Pause,
            ControlBinding::OpenChat => Self::Chat,
            ControlBinding::Key {
                primary: GLFW_KEY_F5,
                ..
            } => Self::Perspective,
            ControlBinding::Key {
                primary: GLFW_KEY_E,
                ..
            } => Self::Inventory,
            ControlBinding::ToggleKeyboard => Self::Keyboard,
            ControlBinding::OpenIme => Self::Ime,
            ControlBinding::ToggleVirtualMouse => Self::Mouse,
            _ => Self::TextOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlShape {
    Dpad,
    Joystick,
    Round,
    Rect,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlVisibility {
    #[default]
    Always,
    InGameOnly,
    GuiOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlBinding {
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

impl ControlBinding {
    pub fn display_label(&self) -> &'static str {
        for opt in bindable_catalog() {
            if opt.binding == *self {
                return opt.label;
            }
        }
        match self {
            Self::Key { .. } => "Phím tùy chọn",
            Self::MouseButton { button: 0 } => "Chuột Trái (Đánh)",
            Self::MouseButton { button: 1 } => "Chuột Phải (Đặt/Dùng)",
            Self::MouseButton { .. } => "Chuột Giữa (Chọn khối)",
            Self::ScrollUp => "Cuộn Lên",
            Self::ScrollDown => "Cuộn Xuống",
            Self::OpenChat => "Mở Chat / Lệnh",
            Self::ToggleVirtualMouse => "Bật / Tắt Chuột Ảo",
            Self::ToggleKeyboard => "Bật / Tắt Bàn phím ảo",
            Self::OpenIme => "Mở Bàn phím hệ thống (IME)",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BindableKeyOption {
    pub label: &'static str,
    pub short_name: &'static str,
    pub binding: ControlBinding,
}

const BINDABLE_CATALOG: &[BindableKeyOption] = &[
    BindableKeyOption {
        label: "Chuột Trái (Đánh / Phá)",
        short_name: "Đánh",
        binding: ControlBinding::MouseButton {
            button: GLFW_MOUSE_BUTTON_LEFT,
        },
    },
    BindableKeyOption {
        label: "Chuột Phải (Đặt / Dùng)",
        short_name: "Đặt",
        binding: ControlBinding::MouseButton {
            button: GLFW_MOUSE_BUTTON_RIGHT,
        },
    },
    BindableKeyOption {
        label: "Chuột Giữa (Chọn khối)",
        short_name: "Giữa",
        binding: ControlBinding::MouseButton {
            button: GLFW_MOUSE_BUTTON_MIDDLE,
        },
    },
    BindableKeyOption {
        label: "Cuộn Chuột Lên",
        short_name: "Cuộn+",
        binding: ControlBinding::ScrollUp,
    },
    BindableKeyOption {
        label: "Cuộn Chuột Xuống",
        short_name: "Cuộn-",
        binding: ControlBinding::ScrollDown,
    },
    BindableKeyOption {
        label: "Mở Khung Chat / Lệnh",
        short_name: "Chat",
        binding: ControlBinding::OpenChat,
    },
    BindableKeyOption {
        label: "Bật / Tắt Bàn phím ảo (QWERTY / Fn)",
        short_name: "KB",
        binding: ControlBinding::ToggleKeyboard,
    },
    BindableKeyOption {
        label: "Bàn phím hệ thống (Gõ dấu / Biển / Đe)",
        short_name: "IME",
        binding: ControlBinding::OpenIme,
    },
    BindableKeyOption {
        label: "Bật / Tắt Chuột Ảo",
        short_name: "Chuột",
        binding: ControlBinding::ToggleVirtualMouse,
    },
    BindableKeyOption {
        label: "Space (Nhảy / Bay)",
        short_name: "Nhảy",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_SPACE,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Left Shift (Ngồi / Lén)",
        short_name: "Ngồi",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_LEFT_SHIFT,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Left Ctrl (Chạy nhanh)",
        short_name: "Chạy",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_LEFT_CONTROL,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "E (Túi đồ)",
        short_name: "Túi E",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_E,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Q (Vứt vật phẩm)",
        short_name: "Vứt",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_Q,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F (Đổi tay phụ)",
        short_name: "Tay phụ",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "ESC (Tạm dừng / Đóng)",
        short_name: "ESC",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_ESCAPE,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Tab (Danh sách người chơi)",
        short_name: "Tab",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_TAB,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Enter (Xác nhận)",
        short_name: "Enter",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_ENTER,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F1 (Ẩn HUD trong game)",
        short_name: "F1",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F1,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F2 (Chụp ảnh trong game)",
        short_name: "F2",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F2,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F3 (Thông tin tọa độ)",
        short_name: "F3",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F3,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F3 + A (Tải lại Chunk)",
        short_name: "F3+A",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F3,
            secondary: GLFW_KEY_A,
        },
    },
    BindableKeyOption {
        label: "F3 + B (Hiện Hitbox)",
        short_name: "F3+B",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F3,
            secondary: GLFW_KEY_B,
        },
    },
    BindableKeyOption {
        label: "F3 + G (Ranh giới Chunk)",
        short_name: "F3+G",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F3,
            secondary: GLFW_KEY_G,
        },
    },
    BindableKeyOption {
        label: "F5 (Đổi góc nhìn)",
        short_name: "F5",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F5,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 1 (Ô nhanh 1)",
        short_name: "1",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_1,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 2 (Ô nhanh 2)",
        short_name: "2",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_2,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 3 (Ô nhanh 3)",
        short_name: "3",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_3,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 4 (Ô nhanh 4)",
        short_name: "4",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_4,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 5 (Ô nhanh 5)",
        short_name: "5",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_5,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 6 (Ô nhanh 6)",
        short_name: "6",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_6,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 7 (Ô nhanh 7)",
        short_name: "7",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_7,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 8 (Ô nhanh 8)",
        short_name: "8",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_8,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím 9 (Ô nhanh 9)",
        short_name: "9",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_9,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím C (Zoom / Mod)",
        short_name: "C",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_C,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím G (Mod / Kỹ năng)",
        short_name: "G",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_G,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím H (Mod)",
        short_name: "H",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_H,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím J (Bản đồ lớn)",
        short_name: "J",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_J,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím K (Shader / Mod)",
        short_name: "K",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_K,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím L (Thành tựu)",
        short_name: "L",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_L,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím M (Minimap)",
        short_name: "M",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_M,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím O (Ẩn giao diện Mod)",
        short_name: "O",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_O,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím R (Công thức / Nạp)",
        short_name: "R",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_R,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím U (Công dụng vật phẩm)",
        short_name: "U",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_U,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím V (Voice Chat / Mod)",
        short_name: "V",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_V,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím X (Mod)",
        short_name: "X",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_X,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Phím Z (Zoom / Nằm)",
        short_name: "Z",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_Z,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Left Alt (Xem tự do / Mod)",
        short_name: "Alt",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_LEFT_ALT,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Enter (Xác nhận)",
        short_name: "Enter",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_ENTER,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Backspace (Xóa lùi)",
        short_name: "⌫",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_BACKSPACE,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Delete (Xóa)",
        short_name: "Del",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_DELETE,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "/ (Lệnh nhanh)",
        short_name: "/",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_SLASH,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Mũi tên Lên (↑)",
        short_name: "↑",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_UP,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Mũi tên Xuống (↓)",
        short_name: "↓",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_DOWN,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Mũi tên Trái (←)",
        short_name: "←",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_LEFT,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "Mũi tên Phải (→)",
        short_name: "→",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_RIGHT,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F4 / F6 / F7 / F8 / F9 / F10 / F11 / F12 → F11 Toàn màn hình",
        short_name: "F11",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F11,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F6",
        short_name: "F6",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F6,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F7",
        short_name: "F7",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F7,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F8",
        short_name: "F8",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F8,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F9",
        short_name: "F9",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F9,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F10",
        short_name: "F10",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F10,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "F12",
        short_name: "F12",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_F12,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "W (Tiến)",
        short_name: "W",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_W,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "A (Trái)",
        short_name: "A",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_A,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "S (Lùi)",
        short_name: "S",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_S,
            secondary: 0,
        },
    },
    BindableKeyOption {
        label: "D (Phải)",
        short_name: "D",
        binding: ControlBinding::Key {
            primary: GLFW_KEY_D,
            secondary: 0,
        },
    },
];

pub fn bindable_catalog() -> &'static [BindableKeyOption] {
    BINDABLE_CATALOG
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileControlButton {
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
    pub visibility: ControlVisibility,
    pub shape: ControlShape,
    #[serde(default)]
    pub icon: ControlIcon,
    pub binding: ControlBinding,
}

impl MobileControlButton {
    pub fn sanitize(&mut self) {
        if !self.x_norm.is_finite() {
            self.x_norm = 0.5;
        }
        if !self.y_norm.is_finite() {
            self.y_norm = 0.5;
        }
        if !self.width_dp.is_finite() {
            self.width_dp = 48.0;
        }
        if !self.height_dp.is_finite() {
            self.height_dp = 48.0;
        }
        if !self.scale.is_finite() {
            self.scale = 1.0;
        }
        if !self.opacity.is_finite() {
            self.opacity = 0.78;
        }
        self.x_norm = self.x_norm.clamp(0.03, 0.97);
        self.y_norm = self.y_norm.clamp(0.04, 0.96);
        self.width_dp = self.width_dp.clamp(26.0, 240.0);
        self.height_dp = self.height_dp.clamp(26.0, 240.0);
        self.scale = self.scale.clamp(0.5, 2.2);
        self.opacity = self.opacity.clamp(0.15, 1.0);
        if self.label.trim().is_empty()
            && !matches!(self.shape, ControlShape::Dpad | ControlShape::Joystick)
        {
            self.label = "Phím".to_string();
        }
    }

    pub fn is_visible_for_mode(&self, in_gui: bool) -> bool {
        match self.visibility {
            ControlVisibility::Always => true,
            ControlVisibility::InGameOnly => !in_gui,
            ControlVisibility::GuiOnly => in_gui,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileControlLayout {
    pub version: u32,
    pub mouse_sensitivity: f32,
    #[serde(default = "default_true")]
    pub direct_touch_gui: bool,
    #[serde(default)]
    pub preset: BedrockControlPreset,
    #[serde(default = "default_true")]
    pub bedrock_icon_style: bool,
    #[serde(default)]
    pub swap_jump_sneak: bool,
    pub buttons: Vec<MobileControlButton>,
}

impl Default for MobileControlLayout {
    fn default() -> Self {
        Self::bedrock_default()
    }
}

impl MobileControlLayout {
    pub fn bedrock_default() -> Self {
        Self::from_preset(BedrockControlPreset::JoystickAim)
    }

    pub fn from_preset(preset: BedrockControlPreset) -> Self {
        match preset {
            BedrockControlPreset::JoystickAim => Self::bedrock_joystick_default(),
            BedrockControlPreset::DpadAction => Self::bedrock_dpad_default(),
            BedrockControlPreset::ClassicTouch => Self::bedrock_classic_touch_default(),
        }
    }

    pub fn toggle_swap_jump_sneak(&mut self) {
        self.swap_jump_sneak = !self.swap_jump_sneak;
        let jump_idx = self.buttons.iter().position(|b| b.id == "jump");
        let sneak_idx = self.buttons.iter().position(|b| b.id == "sneak");
        if let (Some(ji), Some(si)) = (jump_idx, sneak_idx) {
            let (jx, jy) = (self.buttons[ji].x_norm, self.buttons[ji].y_norm);
            let (sx, sy) = (self.buttons[si].x_norm, self.buttons[si].y_norm);
            self.buttons[ji].x_norm = sx;
            self.buttons[ji].y_norm = sy;
            self.buttons[si].x_norm = jx;
            self.buttons[si].y_norm = jy;
        }
    }

    fn push_bedrock_hotbar(buttons: &mut Vec<MobileControlButton>) {
        let hotbar_start_x = 0.25_f32;
        let hotbar_step_x = 0.052_f32;
        for idx in 0..9_i32 {
            let slot_num = idx + 1;
            buttons.push(MobileControlButton {
                id: format!("hotbar_{slot_num}"),
                label: slot_num.to_string(),
                x_norm: hotbar_start_x + (idx as f32) * hotbar_step_x,
                y_norm: 0.935,
                width_dp: 32.0,
                height_dp: 30.0,
                scale: 1.0,
                opacity: 0.78,
                toggle_mode: false,
                visibility: ControlVisibility::InGameOnly,
                shape: ControlShape::Rect,
                icon: ControlIcon::TextOnly,
                binding: ControlBinding::Key {
                    primary: GLFW_KEY_1 + idx,
                    secondary: 0,
                },
            });
        }
        buttons.push(MobileControlButton {
            id: "inventory".into(),
            label: "•••".into(),
            x_norm: hotbar_start_x + 9.0 * hotbar_step_x + 0.008,
            y_norm: 0.935,
            width_dp: 38.0,
            height_dp: 30.0,
            scale: 1.0,
            opacity: 0.84,
            toggle_mode: false,
            visibility: ControlVisibility::Always,
            shape: ControlShape::Rect,
            icon: ControlIcon::Inventory,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_E,
                secondary: 0,
            },
        });
    }

    fn push_bedrock_top_bar(buttons: &mut Vec<MobileControlButton>, minimal: bool) {
        let full_items: &[(&str, &str, f32, ControlIcon, ControlBinding)] = &[
            (
                "pause_esc",
                "ESC",
                0.22,
                ControlIcon::Pause,
                ControlBinding::Key {
                    primary: GLFW_KEY_ESCAPE,
                    secondary: 0,
                },
            ),
            (
                "open_chat",
                "Chat",
                0.30,
                ControlIcon::Chat,
                ControlBinding::OpenChat,
            ),
            (
                "camera_f5",
                "F5",
                0.38,
                ControlIcon::Perspective,
                ControlBinding::Key {
                    primary: GLFW_KEY_F5,
                    secondary: 0,
                },
            ),
            (
                "virtual_kb",
                "KB",
                0.46,
                ControlIcon::Keyboard,
                ControlBinding::ToggleKeyboard,
            ),
            (
                "system_ime",
                "IME",
                0.54,
                ControlIcon::Ime,
                ControlBinding::OpenIme,
            ),
            (
                "debug_f3",
                "F3",
                0.62,
                ControlIcon::TextOnly,
                ControlBinding::Key {
                    primary: GLFW_KEY_F3,
                    secondary: 0,
                },
            ),
            (
                "player_tab",
                "Tab",
                0.70,
                ControlIcon::TextOnly,
                ControlBinding::Key {
                    primary: GLFW_KEY_TAB,
                    secondary: 0,
                },
            ),
            (
                "virtual_mouse",
                "Chuột",
                0.78,
                ControlIcon::Mouse,
                ControlBinding::ToggleVirtualMouse,
            ),
        ];
        let minimal_items: &[(&str, &str, f32, ControlIcon, ControlBinding)] = &[
            (
                "pause_esc",
                "ESC",
                0.30,
                ControlIcon::Pause,
                ControlBinding::Key {
                    primary: GLFW_KEY_ESCAPE,
                    secondary: 0,
                },
            ),
            (
                "open_chat",
                "Chat",
                0.38,
                ControlIcon::Chat,
                ControlBinding::OpenChat,
            ),
            (
                "camera_f5",
                "F5",
                0.46,
                ControlIcon::Perspective,
                ControlBinding::Key {
                    primary: GLFW_KEY_F5,
                    secondary: 0,
                },
            ),
            (
                "virtual_kb",
                "KB",
                0.54,
                ControlIcon::Keyboard,
                ControlBinding::ToggleKeyboard,
            ),
            (
                "system_ime",
                "IME",
                0.62,
                ControlIcon::Ime,
                ControlBinding::OpenIme,
            ),
            (
                "virtual_mouse",
                "Chuột",
                0.70,
                ControlIcon::Mouse,
                ControlBinding::ToggleVirtualMouse,
            ),
        ];
        let items = if minimal { minimal_items } else { full_items };
        for (id, label, x_norm, icon, binding) in items {
            buttons.push(MobileControlButton {
                id: (*id).into(),
                label: (*label).into(),
                x_norm: *x_norm,
                y_norm: 0.065,
                width_dp: 38.0,
                height_dp: 30.0,
                scale: 1.0,
                opacity: 0.78,
                toggle_mode: false,
                visibility: ControlVisibility::Always,
                shape: ControlShape::Rect,
                icon: *icon,
                binding: *binding,
            });
        }
    }

    pub fn bedrock_joystick_default() -> Self {
        let mut buttons = Vec::with_capacity(28);
        buttons.push(MobileControlButton {
            id: "bedrock_dpad".into(),
            label: "Di chuyển".into(),
            x_norm: 0.125,
            y_norm: 0.65,
            width_dp: 134.0,
            height_dp: 134.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Joystick,
            icon: ControlIcon::Auto,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_W,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "sprint".into(),
            label: "Chạy".into(),
            x_norm: 0.24,
            y_norm: 0.44,
            width_dp: 44.0,
            height_dp: 44.0,
            scale: 1.0,
            opacity: 0.78,
            toggle_mode: true,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Sprint,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "drop".into(),
            label: "Vứt".into(),
            x_norm: 0.08,
            y_norm: 0.39,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Drop,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_Q,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "jump".into(),
            label: "Nhảy".into(),
            x_norm: 0.90,
            y_norm: 0.72,
            width_dp: 62.0,
            height_dp: 62.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Jump,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_SPACE,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "sneak".into(),
            label: "Ngồi".into(),
            x_norm: 0.90,
            y_norm: 0.50,
            width_dp: 50.0,
            height_dp: 50.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: true,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Sneak,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_LEFT_SHIFT,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "attack".into(),
            label: "Đánh".into(),
            x_norm: 0.785,
            y_norm: 0.74,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Attack,
            binding: ControlBinding::MouseButton {
                button: GLFW_MOUSE_BUTTON_LEFT,
            },
        });
        buttons.push(MobileControlButton {
            id: "use_item".into(),
            label: "Đặt".into(),
            x_norm: 0.795,
            y_norm: 0.53,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::UseItem,
            binding: ControlBinding::MouseButton {
                button: GLFW_MOUSE_BUTTON_RIGHT,
            },
        });
        buttons.push(MobileControlButton {
            id: "offhand".into(),
            label: "Tay phụ".into(),
            x_norm: 0.70,
            y_norm: 0.54,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Offhand,
            binding: ControlBinding::Key {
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
            preset: BedrockControlPreset::JoystickAim,
            bedrock_icon_style: true,
            swap_jump_sneak: false,
            buttons,
        }
    }

    pub fn bedrock_dpad_default() -> Self {
        let mut buttons = Vec::with_capacity(28);
        buttons.push(MobileControlButton {
            id: "bedrock_dpad".into(),
            label: "Di chuyển".into(),
            x_norm: 0.12,
            y_norm: 0.65,
            width_dp: 144.0,
            height_dp: 144.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Dpad,
            icon: ControlIcon::Auto,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_W,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "sprint".into(),
            label: "Chạy".into(),
            x_norm: 0.24,
            y_norm: 0.45,
            width_dp: 44.0,
            height_dp: 44.0,
            scale: 1.0,
            opacity: 0.78,
            toggle_mode: true,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Sprint,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "jump".into(),
            label: "Nhảy".into(),
            x_norm: 0.90,
            y_norm: 0.72,
            width_dp: 62.0,
            height_dp: 62.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Jump,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_SPACE,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "attack".into(),
            label: "Đánh".into(),
            x_norm: 0.785,
            y_norm: 0.75,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Attack,
            binding: ControlBinding::MouseButton {
                button: GLFW_MOUSE_BUTTON_LEFT,
            },
        });
        buttons.push(MobileControlButton {
            id: "use_item".into(),
            label: "Đặt".into(),
            x_norm: 0.84,
            y_norm: 0.53,
            width_dp: 56.0,
            height_dp: 56.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::UseItem,
            binding: ControlBinding::MouseButton {
                button: GLFW_MOUSE_BUTTON_RIGHT,
            },
        });
        buttons.push(MobileControlButton {
            id: "drop".into(),
            label: "Vứt".into(),
            x_norm: 0.73,
            y_norm: 0.55,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Drop,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_Q,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "offhand".into(),
            label: "Tay phụ".into(),
            x_norm: 0.92,
            y_norm: 0.45,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.76,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Offhand,
            binding: ControlBinding::Key {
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
            preset: BedrockControlPreset::DpadAction,
            bedrock_icon_style: true,
            swap_jump_sneak: false,
            buttons,
        }
    }

    pub fn bedrock_classic_touch_default() -> Self {
        let mut buttons = Vec::with_capacity(22);
        buttons.push(MobileControlButton {
            id: "bedrock_dpad".into(),
            label: "Di chuyển".into(),
            x_norm: 0.125,
            y_norm: 0.66,
            width_dp: 150.0,
            height_dp: 150.0,
            scale: 1.0,
            opacity: 0.80,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Dpad,
            icon: ControlIcon::Auto,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_W,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "jump".into(),
            label: "Nhảy".into(),
            x_norm: 0.89,
            y_norm: 0.70,
            width_dp: 66.0,
            height_dp: 66.0,
            scale: 1.0,
            opacity: 0.82,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Jump,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_SPACE,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "sprint".into(),
            label: "Chạy".into(),
            x_norm: 0.89,
            y_norm: 0.48,
            width_dp: 46.0,
            height_dp: 46.0,
            scale: 1.0,
            opacity: 0.78,
            toggle_mode: true,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Sprint,
            binding: ControlBinding::Key {
                primary: GLFW_KEY_LEFT_CONTROL,
                secondary: 0,
            },
        });
        buttons.push(MobileControlButton {
            id: "drop".into(),
            label: "Vứt".into(),
            x_norm: 0.77,
            y_norm: 0.73,
            width_dp: 42.0,
            height_dp: 42.0,
            scale: 1.0,
            opacity: 0.75,
            toggle_mode: false,
            visibility: ControlVisibility::InGameOnly,
            shape: ControlShape::Round,
            icon: ControlIcon::Drop,
            binding: ControlBinding::Key {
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
            preset: BedrockControlPreset::ClassicTouch,
            bedrock_icon_style: true,
            swap_jump_sneak: false,
            buttons,
        }
    }

    pub fn sanitize(&mut self) {
        if !self.mouse_sensitivity.is_finite() {
            self.mouse_sensitivity = 1.35;
        }
        self.mouse_sensitivity = self.mouse_sensitivity.clamp(0.25, 4.0);
        for btn in &mut self.buttons {
            btn.sanitize();
        }
        if self.buttons.is_empty() {
            *self = Self::bedrock_default();
        }
    }

    pub fn load_or_default(root: &Path) -> Self {
        let Ok(file_path) = SafePath::resolve_child(root, MOBILE_CONTROLS_FILE) else {
            return Self::bedrock_default();
        };
        let Ok(raw) = fs::read_to_string(&file_path) else {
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
                    btn.visibility = ControlVisibility::InGameOnly;
                }
            }
            if !parsed
                .buttons
                .iter()
                .any(|b| matches!(b.binding, ControlBinding::ToggleKeyboard))
            {
                parsed.buttons.push(MobileControlButton {
                    id: "virtual_kb".into(),
                    label: "KB".into(),
                    x_norm: 0.36,
                    y_norm: 0.065,
                    width_dp: 38.0,
                    height_dp: 30.0,
                    scale: 1.0,
                    opacity: 0.78,
                    toggle_mode: false,
                    visibility: ControlVisibility::Always,
                    shape: ControlShape::Rect,
                    icon: ControlIcon::Keyboard,
                    binding: ControlBinding::ToggleKeyboard,
                });
            }
            if !parsed
                .buttons
                .iter()
                .any(|b| matches!(b.binding, ControlBinding::OpenIme))
            {
                parsed.buttons.push(MobileControlButton {
                    id: "system_ime".into(),
                    label: "IME".into(),
                    x_norm: 0.44,
                    y_norm: 0.065,
                    width_dp: 38.0,
                    height_dp: 30.0,
                    scale: 1.0,
                    opacity: 0.78,
                    toggle_mode: false,
                    visibility: ControlVisibility::Always,
                    shape: ControlShape::Rect,
                    icon: ControlIcon::Ime,
                    binding: ControlBinding::OpenIme,
                });
            }
            parsed.version = 2;
        }
        if parsed.version < 3 {
            parsed.bedrock_icon_style = true;
            parsed.preset = if parsed
                .buttons
                .iter()
                .any(|b| b.id == "bedrock_dpad" && b.shape == ControlShape::Joystick)
            {
                BedrockControlPreset::JoystickAim
            } else if parsed.buttons.iter().any(|b| b.id == "attack") {
                BedrockControlPreset::DpadAction
            } else {
                BedrockControlPreset::ClassicTouch
            };
            parsed.version = 3;
        }
        parsed.sanitize();
        parsed
    }

    pub fn save(&self, root: &Path) -> ThkResult<()> {
        fs::create_dir_all(root)?;
        let mut clean = self.clone();
        clean.sanitize();
        let serialized = serde_json::to_string_pretty(&clean)?;
        let target = SafePath::resolve_child(root, MOBILE_CONTROLS_FILE)?;
        let tmp = SafePath::resolve_child(root, format!("{MOBILE_CONTROLS_FILE}.tmp"))?;
        fs::write(&tmp, serialized.as_bytes())?;
        fs::rename(&tmp, &target)?;
        Ok(())
    }
}

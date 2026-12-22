// kbdp-rs — 键盘按键检测工具
// 使用 Windows 全局键盘钩子实时检测按键。
#![windows_subsystem = "windows"]

mod hook;
mod keyboard_view;
mod layout;
mod theme;

use cpui::{Bitmap, Options};
use keyboard_view::KeyboardView;

fn main() {
    let (hook_rx, _hook_handle) = hook::start_hook();
    let icon = Bitmap::from_png(include_bytes!("../resources/app.png"))
        .expect("failed to decode application icon");

    let options = Options::new("kbdp-rs — 键盘按键检测")
        .size(1160, 420)
        .min_size(760, 300)
        .centered()
        .icon(icon);

    cpui::run(options, KeyboardView::new(hook_rx)).expect("failed to run keyboard probe window");
}

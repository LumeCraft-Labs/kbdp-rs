// 键盘可视化渲染模块

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread;

use cpui::{App, AppControl, Font, Painter, Rect, Sizing, Ui, Waker};

use crate::hook::HookKeyEvent;
use crate::layout::{self, KeyDef, KeyState};
use crate::theme;

/// 区域间距比例（占一个标准键宽的比例）
const SECTION_GAP_RATIO: f32 = 0.35;
/// 按键间距比例（每个按键四周各留 GAP_RATIO/2 的空白）
const GAP_RATIO: f32 = 0.08;
/// 按键圆角比例
const RADIUS_RATIO: f32 = 0.08;
/// 主标签字体比例
const FONT_RATIO: f32 = 0.23;
/// 副标签字体比例
const SUB_FONT_RATIO: f32 = 0.18;
const PADDING: f32 = 12.0;
const TOOLBAR_GAP: f32 = 8.0;

/// 键盘总宽度（单位 u）：主键区 15u + 导航区 3u + 小键盘 4u
const TOTAL_WIDTH_U: f32 = 15.0 + 3.0 + 4.0;
/// 键盘总高度（单位 u）：6 行
const TOTAL_HEIGHT_U: f32 = 6.0;

pub struct KeyboardView {
    /// 按键 ID → 当前状态
    key_states: HashMap<u32, KeyState>,
    /// 首次更新时移交给事件转发线程
    hook_rx: Option<Receiver<HookKeyEvent>>,
    /// 其他线程提交、UI 线程消费的事件
    pending_events: Arc<Mutex<Vec<HookKeyEvent>>>,
}

impl KeyboardView {
    pub fn new(hook_rx: Receiver<HookKeyEvent>) -> Self {
        Self {
            key_states: HashMap::new(),
            hook_rx: Some(hook_rx),
            pending_events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// 将钩子事件转发到 UI 事件队列，并唤醒 CPUI。
    fn start_event_forwarder(&mut self, waker: Waker) {
        let Some(hook_rx) = self.hook_rx.take() else {
            return;
        };
        let pending_events = Arc::clone(&self.pending_events);

        thread::spawn(move || {
            for event in hook_rx {
                pending_events
                    .lock()
                    .expect("keyboard event queue lock poisoned")
                    .push(event);
                waker.wake();
            }
        });
    }

    /// 从事件队列接收所有待处理的按键事件。
    fn poll_events(&mut self) {
        let events = {
            let mut pending_events = self
                .pending_events
                .lock()
                .expect("keyboard event queue lock poisoned");
            std::mem::take(&mut *pending_events)
        };

        for event in events {
            self.apply_event(event);
        }
    }

    fn apply_event(&mut self, event: HookKeyEvent) {
        let id = layout::make_key_id(event.scan_code, event.vk_code, event.is_extended);
        let state = if event.is_pressed {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        self.key_states.insert(id, state);
    }

    fn reset(&mut self) {
        self.pending_events
            .lock()
            .expect("keyboard event queue lock poisoned")
            .clear();
        self.key_states.clear();
    }

    /// 获取某个按键的当前状态
    fn state_of(&self, id: u32) -> KeyState {
        self.key_states.get(&id).copied().unwrap_or(KeyState::Idle)
    }

    fn paint_centered_text(
        painter: &mut Painter<'_>,
        text: &str,
        rect: Rect,
        font_size: f32,
        color: cpui::Color,
    ) {
        let font = Font::ui(font_size.max(1.0));
        let text_width = painter.measure(font, text);
        painter.text(
            font,
            (
                rect.x + (rect.w - text_width) / 2.0,
                rect.y + (rect.h - font_size) / 2.0,
            ),
            text,
            color,
        );
    }

    fn paint_key(&self, painter: &mut Painter<'_>, key: &KeyDef, x: f32, y: f32, u: f32) {
        let gap = u * GAP_RATIO;
        let cell_w = key.width * u;
        let cell_h = key.height * u;

        if key.id >= 0xFFFE {
            return;
        }

        let state = self.state_of(key.id);
        let (bg, fg) = match state {
            KeyState::Idle => (theme::key_bg_idle(), theme::key_fg_idle()),
            KeyState::Pressed => (theme::key_bg_pressed(), theme::key_fg_pressed()),
            KeyState::Released => (theme::key_bg_released(), theme::key_fg_released()),
        };

        let key_w = cell_w - gap;
        let key_h = cell_h - gap;
        let radius = u * RADIUS_RATIO;
        let font = u * FONT_RATIO;
        let sub_font = u * SUB_FONT_RATIO;
        let half_gap = gap / 2.0;
        let rect = Rect::new(x + half_gap, y + half_gap, key_w, key_h);

        painter.rounded(rect, radius, bg);

        if let Some(sub_label) = key.sub_label.filter(|label| !label.is_empty()) {
            let block_h = font + sub_font;
            let block_y = rect.y + (rect.h - block_h) / 2.0;
            Self::paint_centered_text(
                painter,
                key.label,
                Rect::new(rect.x, block_y, rect.w, font),
                font,
                fg,
            );
            Self::paint_centered_text(
                painter,
                sub_label,
                Rect::new(rect.x, block_y + font, rect.w, sub_font),
                sub_font,
                fg,
            );
        } else {
            Self::paint_centered_text(painter, key.label, rect, font, fg);
        }
    }

    fn paint_row(&self, painter: &mut Painter<'_>, keys: &[KeyDef], x: f32, y: f32, u: f32) {
        let mut key_x = x;
        for key in keys {
            self.paint_key(painter, key, key_x, y, u);
            key_x += key.width * u;
        }
    }

    fn paint_keyboard(&self, painter: &mut Painter<'_>) {
        let (width, height) = painter.size();
        if width <= 0.0 || height <= 0.0 {
            return;
        }

        painter.rect(Rect::new(0.0, 0.0, width, height), theme::window_bg());
        painter.opaque();

        let u_by_w = width / (TOTAL_WIDTH_U + 2.0 * SECTION_GAP_RATIO);
        let u_by_h = height / TOTAL_HEIGHT_U;
        let u = u_by_w.min(u_by_h);
        if !u.is_finite() || u <= 0.0 {
            return;
        }

        let section_gap = u * SECTION_GAP_RATIO;
        let keyboard_w = (TOTAL_WIDTH_U + 2.0 * SECTION_GAP_RATIO) * u;
        let keyboard_h = TOTAL_HEIGHT_U * u;
        let main_x = (width - keyboard_w) / 2.0;
        let keyboard_y = (height - keyboard_h) / 2.0;
        let nav_x = main_x + 15.0 * u + section_gap;
        let numpad_x = nav_x + 3.0 * u + section_gap;

        let main_rows: [&[KeyDef]; 6] = [
            layout::ROW_FUNC,
            layout::ROW_NUM,
            layout::ROW_TAB,
            layout::ROW_CAPS,
            layout::ROW_SHIFT,
            layout::ROW_CTRL,
        ];
        for (row, keys) in main_rows.into_iter().enumerate() {
            self.paint_row(painter, keys, main_x, keyboard_y + row as f32 * u, u);
        }

        self.paint_row(painter, layout::NAV_ROW0, nav_x, keyboard_y, u);
        self.paint_row(painter, layout::NAV_ROW1, nav_x, keyboard_y + u, u);
        self.paint_row(painter, layout::NAV_ROW2, nav_x, keyboard_y + 2.0 * u, u);
        self.paint_key(
            painter,
            &layout::NAV_ARROWS[0],
            nav_x + u,
            keyboard_y + 4.0 * u,
            u,
        );
        self.paint_row(
            painter,
            layout::NAV_ARROWS_BOTTOM,
            nav_x,
            keyboard_y + 5.0 * u,
            u,
        );

        self.paint_row(painter, layout::NUM_ROW0, numpad_x, keyboard_y + u, u);
        self.paint_row(
            painter,
            &layout::NUM_ROW1[..3],
            numpad_x,
            keyboard_y + 2.0 * u,
            u,
        );
        self.paint_row(painter, layout::NUM_ROW2, numpad_x, keyboard_y + 3.0 * u, u);
        self.paint_key(
            painter,
            &layout::NUM_ROW1[3],
            numpad_x + 3.0 * u,
            keyboard_y + 2.0 * u,
            u,
        );
        self.paint_row(
            painter,
            &layout::NUM_ROW3[..3],
            numpad_x,
            keyboard_y + 4.0 * u,
            u,
        );
        self.paint_row(painter, layout::NUM_ROW4, numpad_x, keyboard_y + 5.0 * u, u);
        self.paint_key(
            painter,
            &layout::NUM_ROW3[3],
            numpad_x + 3.0 * u,
            keyboard_y + 4.0 * u,
            u,
        );
    }
}

impl App for KeyboardView {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column()
            .fill()
            .p(PADDING)
            .gap(TOOLBAR_GAP)
            .bg(theme::window_bg())
            .children(|ui| {
                ui.row().w_fill().children(|ui| {
                    if ui.button("重置状态").outline().clicked() {
                        self.reset();
                    }
                });

                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .paint(|painter| self.paint_keyboard(painter));
            });
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        self.start_event_forwarder(app.waker());
        self.poll_events();

        if app.windows().is_empty() {
            app.quit();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn reset_clears_recorded_and_pending_key_states() {
        let (_sender, receiver) = mpsc::channel();
        let mut view = KeyboardView::new(receiver);
        let event = HookKeyEvent {
            scan_code: 0x1E,
            vk_code: 0x41,
            is_pressed: true,
            is_extended: false,
        };
        view.apply_event(event);
        view.pending_events
            .lock()
            .expect("keyboard event queue lock poisoned")
            .push(event);

        view.reset();

        assert_eq!(view.state_of(0x1E), KeyState::Idle);
        assert!(view.key_states.is_empty());
        assert!(
            view.pending_events
                .lock()
                .expect("keyboard event queue lock poisoned")
                .is_empty()
        );
    }
}

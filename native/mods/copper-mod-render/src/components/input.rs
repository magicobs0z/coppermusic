//! 文本输入：单行输入框 + 光标 + 选区 + 键盘编辑。
//!
//! 组件只消费本帧的按键事件（由平台输入层换算好字符），不做任何平台调用；
//! 剪贴板读写由调用方按 [`InputOutcome`] 的 `copy` / `paste` 落地。

use super::{UiCtx, WidgetId};
use crate::icons::Icon;
use crate::Rect;

/// 按键语义：字符由平台层用 `ToUnicodeEx` 换算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Delete,
    Enter,
    Escape,
    Left,
    Right,
    Home,
    End,
    /// 其余按键（Tab、功能键等）不参与编辑。
    Other,
}

/// 一帧内的一个按键（按下边沿）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
}

impl KeyEvent {
    pub const fn new(key: Key) -> Self {
        Self {
            key,
            ctrl: false,
            shift: false,
        }
    }

    pub const fn with_mods(key: Key, ctrl: bool, shift: bool) -> Self {
        Self { key, ctrl, shift }
    }
}

/// 单行输入框的跨帧状态。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextInput {
    pub text: String,
    /// 光标位置（按字符计）。
    pub caret: usize,
    /// 选区 `(起, 止)`（按字符计，含头不含尾）；`None` 表示无选区。
    pub selection: Option<(usize, usize)>,
    /// 是否持有键盘焦点。
    pub focused: bool,
}

impl TextInput {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let caret = text.chars().count();
        Self {
            text,
            caret,
            selection: None,
            focused: false,
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.selection = None;
    }

    /// 字符数。
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn byte_index(&self, char_index: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_index)
            .map(|(byte, _)| byte)
            .unwrap_or(self.text.len())
    }

    fn selected_range(&self) -> Option<(usize, usize)> {
        let (start, end) = self.selection?;
        (start < end).then_some((start, end))
    }

    fn clamp_caret(&mut self) {
        self.caret = self.caret.min(self.len());
    }

    /// 在光标处插入文本（有选区时替换选区）。
    pub fn insert(&mut self, text: &str) {
        let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        self.delete_selection();
        let byte = self.byte_index(self.caret);
        self.text.insert_str(byte, &clean);
        self.caret += clean.chars().count();
    }

    /// 删除选区内容；返回是否删了东西。
    pub fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selected_range() else {
            self.selection = None;
            return false;
        };
        let from = self.byte_index(start);
        let to = self.byte_index(end);
        self.text.replace_range(from..to, "");
        self.caret = start;
        self.selection = None;
        true
    }

    /// 选中的文本（无选区时为空）。
    pub fn selected_text(&self) -> String {
        let Some((start, end)) = self.selected_range() else {
            return String::new();
        };
        self.text
            .chars()
            .skip(start)
            .take(end - start)
            .collect()
    }

    fn select_all(&mut self) {
        let len = self.len();
        if len > 0 {
            self.selection = Some((0, len));
            self.caret = len;
        }
    }

    /// 处理一个按键；返回需要调用方落地的剪贴板动作。
    fn apply(&mut self, event: KeyEvent) -> InputOutcome {
        let mut outcome = InputOutcome::default();
        match event.key {
            Key::Char(ch) if event.ctrl => match ch.to_ascii_lowercase() {
                'a' => self.select_all(),
                'c' => outcome.copy = Some(self.selected_text()),
                'x' => {
                    outcome.copy = Some(self.selected_text());
                    self.delete_selection();
                }
                'v' => outcome.paste = true,
                _ => {}
            },
            Key::Char(ch) => self.insert(ch.encode_utf8(&mut [0u8; 4])),
            Key::Backspace => {
                if !self.delete_selection() && self.caret > 0 {
                    let from = self.byte_index(self.caret - 1);
                    let to = self.byte_index(self.caret);
                    self.text.replace_range(from..to, "");
                    self.caret -= 1;
                }
            }
            Key::Delete => {
                if !self.delete_selection() && self.caret < self.len() {
                    let from = self.byte_index(self.caret);
                    let to = self.byte_index(self.caret + 1);
                    self.text.replace_range(from..to, "");
                }
            }
            Key::Left => {
                if !event.shift {
                    if let Some((start, _)) = self.selected_range() {
                        self.caret = start;
                        self.selection = None;
                    } else {
                        self.caret = self.caret.saturating_sub(1);
                    }
                } else {
                    self.extend(self.caret.saturating_sub(1));
                }
            }
            Key::Right => {
                if !event.shift {
                    if let Some((_, end)) = self.selected_range() {
                        self.caret = end;
                        self.selection = None;
                    } else {
                        self.caret = (self.caret + 1).min(self.len());
                    }
                } else {
                    self.extend((self.caret + 1).min(self.len()));
                }
            }
            Key::Home => {
                if event.shift {
                    self.extend(0);
                } else {
                    self.caret = 0;
                    self.selection = None;
                }
            }
            Key::End => {
                let len = self.len();
                if event.shift {
                    self.extend(len);
                } else {
                    self.caret = len;
                    self.selection = None;
                }
            }
            Key::Enter => outcome.submitted = true,
            Key::Escape => {
                outcome.cancelled = true;
                self.focused = false;
            }
            Key::Other => {}
        }
        self.clamp_caret();
        outcome
    }

    /// 以 `anchor` 为起点把选区延伸到 `caret`。
    fn extend(&mut self, caret: usize) {
        let anchor = match self.selected_range() {
            Some((start, end)) => {
                if self.caret == end {
                    start
                } else {
                    end
                }
            }
            None => self.caret,
        };
        self.caret = caret.min(self.len());
        self.selection = (anchor != self.caret).then_some((anchor.min(self.caret), anchor.max(self.caret)));
    }
}

/// 一帧输入框需要调用方落地的动作。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputOutcome {
    /// 回车：提交当前文本。
    pub submitted: bool,
    /// Esc：取消并放弃焦点。
    pub cancelled: bool,
    /// 需要写入剪贴板的文本（Ctrl+C / Ctrl+X）。
    pub copy: Option<String>,
    /// 需要从剪贴板读文本（Ctrl+V）。
    pub paste: bool,
}

impl InputOutcome {
    fn merge(&mut self, other: InputOutcome) {
        self.submitted |= other.submitted;
        self.cancelled |= other.cancelled;
        self.paste |= other.paste;
        if other.copy.is_some() {
            self.copy = other.copy;
        }
    }

    pub fn is_idle(&self) -> bool {
        !self.submitted && !self.cancelled && self.copy.is_none() && !self.paste
    }
}

/// 文本输入框：胶囊底 + 图标 + 文本 / 占位符 + 光标 + 选区。
///
/// `keys` 是本帧的按键事件；只有持有焦点时才消费。
pub fn text_input(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    state: &mut TextInput,
    placeholder: &str,
    icon: Icon,
    keys: &[KeyEvent],
) -> InputOutcome {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(id, rect);
    if interaction.clicked {
        state.focused = true;
        ctx.input.set_focus(Some(id));
        state.selection = None;
        state.caret = state.len();
    }
    if state.focused && ctx.input.focus() != Some(id) {
        state.focused = false;
    }

    let mut outcome = InputOutcome::default();
    if state.focused {
        for event in keys {
            outcome.merge(state.apply(*event));
        }
        if outcome.cancelled {
            ctx.input.set_focus(None);
        }
    }

    ctx.fill(rect, tokens.radius.full, tokens.surface_2);
    if state.focused {
        ctx.stroke(rect, tokens.radius.full, 1.0, tokens.accent);
    } else if interaction.hovered {
        ctx.fill(rect, tokens.radius.full, tokens.hover);
    }

    let icon_size = tokens.font.lg;
    let icon_rect = Rect::new(
        rect.x + tokens.space.s3,
        rect.y + (rect.h - icon_size) * 0.5,
        icon_size,
        icon_size,
    );
    ctx.icon(icon, icon_rect, tokens.text_secondary);
    let text_rect = Rect::new(
        icon_rect.right() + tokens.space.s2,
        rect.y,
        (rect.right() - icon_rect.right() - tokens.space.s2 - tokens.space.s3).max(0.0),
        rect.h,
    );
    if text_rect.w <= 0.0 {
        return outcome;
    }

    let size = tokens.font.md;
    let line = ctx.text.measure(&state.text, size).height;
    let top = text_rect.y + (text_rect.h - line) * 0.5;
    ctx.clip_push(text_rect);
    if state.text.is_empty() {
        ctx.text_line(
            placeholder,
            text_rect.x,
            top,
            size,
            tokens.text_disabled,
            Some(text_rect.w),
        );
    } else {
        // 选区底色：画在文字下面。
        if let Some((start, end)) = state.selected_range() {
            let x0 = prefix_width(ctx, &state.text, start, size);
            let x1 = prefix_width(ctx, &state.text, end, size);
            ctx.fill(
                Rect::new(text_rect.x + x0, top, (x1 - x0).max(1.0), line),
                0.0,
                tokens.accent.with_alpha(0.35),
            );
        }
        ctx.text_line(&state.text, text_rect.x, top, size, tokens.text, None);
    }
    if state.focused && (ctx.time * 2.0).fract() < 0.6 {
        let caret_x = text_rect.x + prefix_width(ctx, &state.text, state.caret, size);
        ctx.fill(
            Rect::new(caret_x, top, 1.0f32.max(tokens.space.s1 * 0.25), line),
            0.0,
            tokens.text,
        );
    }
    ctx.clip_pop();
    outcome
}

/// 前 `count` 个字符的宽度。
fn prefix_width(ctx: &mut UiCtx, text: &str, count: usize, size: f32) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let end = text
        .char_indices()
        .nth(count)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len());
    ctx.text.measure(&text[..end], size).width
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::components::Pointer;

    fn click_inside(harness: &mut Harness, rect: Rect, state: &mut TextInput) {
        let inside = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        for pointer in [
            Pointer {
                x: inside.0,
                y: inside.1,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            },
            Pointer {
                x: inside.0,
                y: inside.1,
                down: false,
                pressed: false,
                released: true,
                wheel: 0.0,
            },
        ] {
            let mut ctx = harness.ctx(pointer);
            text_input(
                &mut ctx,
                WidgetId::new(1),
                rect,
                state,
                "搜索",
                Icon::Search,
                &[],
            );
            harness.finish(pointer);
        }
    }

    #[test]
    fn typing_inserts_at_caret() {
        let mut state = TextInput::default();
        state.focused = true;
        for ch in "abc".chars() {
            state.apply(KeyEvent::new(Key::Char(ch)));
        }
        assert_eq!(state.text, "abc");
        assert_eq!(state.caret, 3);
        state.apply(KeyEvent::new(Key::Left));
        state.apply(KeyEvent::new(Key::Char('x')));
        assert_eq!(state.text, "abxc");
        assert_eq!(state.caret, 3);
    }

    #[test]
    fn backspace_and_delete_respect_selection() {
        let mut state = TextInput::new("hello");
        state.apply(KeyEvent::new(Key::Backspace));
        assert_eq!(state.text, "hell");
        state.apply(KeyEvent::with_mods(Key::Char('a'), true, false));
        assert_eq!(state.selection, Some((0, 4)));
        state.apply(KeyEvent::new(Key::Backspace));
        assert_eq!(state.text, "");
        assert_eq!(state.caret, 0);

        let mut state = TextInput::new("abc");
        state.caret = 1;
        state.apply(KeyEvent::new(Key::Delete));
        assert_eq!(state.text, "ac");
    }

    #[test]
    fn shift_arrows_extend_selection_and_copy_reports_text() {
        let mut state = TextInput::new("abcd");
        state.caret = 1;
        state.apply(KeyEvent::with_mods(Key::Right, false, true));
        state.apply(KeyEvent::with_mods(Key::Right, false, true));
        assert_eq!(state.selection, Some((1, 3)));
        let outcome = state.apply(KeyEvent::with_mods(Key::Char('c'), true, false));
        assert_eq!(outcome.copy.as_deref(), Some("bc"));
        let outcome = state.apply(KeyEvent::with_mods(Key::Char('v'), true, false));
        assert!(outcome.paste);
    }

    #[test]
    fn cut_removes_selection_and_enter_submits() {
        let mut state = TextInput::new("abcd");
        state.apply(KeyEvent::with_mods(Key::Char('a'), true, false));
        let outcome = state.apply(KeyEvent::with_mods(Key::Char('x'), true, false));
        assert_eq!(outcome.copy.as_deref(), Some("abcd"));
        assert_eq!(state.text, "");
        assert!(state.apply(KeyEvent::new(Key::Enter)).submitted);
        assert!(state.apply(KeyEvent::new(Key::Escape)).cancelled);
        assert!(!state.focused);
    }

    #[test]
    fn paste_inserts_without_control_characters() {
        let mut state = TextInput::new("ab");
        state.caret = 1;
        state.insert("x\ny\tz");
        assert_eq!(state.text, "axyzb");
        assert_eq!(state.caret, 4);
    }

    #[test]
    fn clicking_takes_focus_and_keys_only_apply_when_focused() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 200.0, 32.0);
        let mut state = TextInput::default();
        click_inside(&mut harness, rect, &mut state);
        assert!(state.focused, "点击应取得焦点");
        let keys = [KeyEvent::new(Key::Char('q'))];
        {
            let mut ctx = harness.ctx(Pointer::idle());
            let outcome = text_input(
                &mut ctx,
                WidgetId::new(1),
                rect,
                &mut state,
                "搜索",
                Icon::Search,
                &keys,
            );
            assert!(outcome.is_idle());
        }
        assert_eq!(state.text, "q");
    }

    #[test]
    fn focus_is_released_when_another_widget_takes_it() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 200.0, 32.0);
        let mut state = TextInput::default();
        state.focused = true;
        harness.input.set_focus(Some(WidgetId::new(2)));
        {
            let mut ctx = harness.ctx(Pointer::idle());
            text_input(
                &mut ctx,
                WidgetId::new(1),
                rect,
                &mut state,
                "搜索",
                Icon::Search,
                &[KeyEvent::new(Key::Char('q'))],
            );
        }
        assert!(!state.focused, "焦点被别的控件拿走时应失焦");
        assert_eq!(state.text, "", "失焦后不应消费按键");
    }

    #[test]
    fn placeholder_shows_only_when_empty() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 200.0, 32.0);
        let mut state = TextInput::default();
        {
            let mut ctx = harness.ctx(Pointer::idle());
            text_input(
                &mut ctx,
                WidgetId::new(1),
                rect,
                &mut state,
                "搜索歌曲、艺人",
                Icon::Search,
                &[],
            );
        }
        let first = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Text(_)))
            .count();
        assert_eq!(first, 2, "图标 + 占位符");
    }
}

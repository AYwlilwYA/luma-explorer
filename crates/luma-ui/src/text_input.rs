//! Reusable native single-line text input & search field state for LumaShell apps.
//!
//! Supports caret blink, left/right/Home/End navigation, Shift+Arrow & mouse selection,
//! Backspace/Delete, Select All (`Ctrl+A`), Cut/Copy/Paste (`Ctrl+X/C/V`), and smooth
//! focus-ring spring animation.

use crate::motion::SpringValue;

#[derive(Debug, Clone)]
pub struct TextFieldState {
    pub text: String,
    /// Caret position in Unicode scalar (`char`) indices.
    pub caret: usize,
    /// Selection anchor in `char` indices (`anchor == caret` means no selection).
    pub anchor: usize,
    pub focused: bool,
    pub focus_spring: SpringValue,
    pub blink_phase: f32,
    pub max_chars: usize,
}

impl Default for TextFieldState {
    fn default() -> Self {
        Self::new(96)
    }
}

impl TextFieldState {
    pub const fn new(max_chars: usize) -> Self {
        Self {
            text: String::new(),
            caret: 0,
            anchor: 0,
            focused: false,
            focus_spring: SpringValue::snappy(0.0),
            blink_phase: 0.0,
            max_chars,
        }
    }

    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.text.len())
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        if self.anchor == self.caret {
            None
        } else {
            Some((self.anchor.min(self.caret), self.anchor.max(self.caret)))
        }
    }

    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.selection_range() else {
            return String::new();
        };
        let ba = self.byte_index(a);
        let bb = self.byte_index(b);
        self.text[ba..bb].to_string()
    }

    pub fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.focused = focused;
            self.focus_spring.set_target(if focused { 1.0 } else { 0.0 });
            if focused {
                self.blink_phase = 0.0;
            } else {
                self.anchor = self.caret;
            }
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.char_len();
        self.blink_phase = 0.0;
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection_range() else {
            return false;
        };
        let ba = self.byte_index(a);
        let bb = self.byte_index(b);
        self.text.replace_range(ba..bb, "");
        self.caret = a;
        self.anchor = a;
        self.blink_phase = 0.0;
        true
    }

    pub fn insert_str(&mut self, s: &str) {
        self.delete_selection();
        let avail = self.max_chars.saturating_sub(self.char_len());
        if avail == 0 {
            return;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).take(avail).collect();
        if clean.is_empty() {
            return;
        }
        let count = clean.chars().count();
        let bi = self.byte_index(self.caret);
        self.text.insert_str(bi, &clean);
        self.caret += count;
        self.anchor = self.caret;
        self.blink_phase = 0.0;
    }

    pub fn insert_char(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        let mut buf = [0u8; 4];
        self.insert_str(ch.encode_utf8(&mut buf));
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret > 0 {
            let b0 = self.byte_index(self.caret - 1);
            let b1 = self.byte_index(self.caret);
            self.text.replace_range(b0..b1, "");
            self.caret -= 1;
            self.anchor = self.caret;
            self.blink_phase = 0.0;
        }
    }

    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret < self.char_len() {
            let b0 = self.byte_index(self.caret);
            let b1 = self.byte_index(self.caret + 1);
            self.text.replace_range(b0..b1, "");
            self.blink_phase = 0.0;
        }
    }

    pub fn move_left(&mut self, extend_selection: bool) {
        if !extend_selection {
            if let Some((a, _)) = self.selection_range() {
                self.caret = a;
                self.anchor = a;
                self.blink_phase = 0.0;
                return;
            }
        }
        if self.caret > 0 {
            self.caret -= 1;
        }
        if !extend_selection {
            self.anchor = self.caret;
        }
        self.blink_phase = 0.0;
    }

    pub fn move_right(&mut self, extend_selection: bool) {
        if !extend_selection {
            if let Some((_, b)) = self.selection_range() {
                self.caret = b;
                self.anchor = b;
                self.blink_phase = 0.0;
                return;
            }
        }
        if self.caret < self.char_len() {
            self.caret += 1;
        }
        if !extend_selection {
            self.anchor = self.caret;
        }
        self.blink_phase = 0.0;
    }

    pub fn move_home(&mut self, extend_selection: bool) {
        self.caret = 0;
        if !extend_selection {
            self.anchor = 0;
        }
        self.blink_phase = 0.0;
    }

    pub fn move_end(&mut self, extend_selection: bool) {
        self.caret = self.char_len();
        if !extend_selection {
            self.anchor = self.caret;
        }
        self.blink_phase = 0.0;
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.anchor = 0;
        self.blink_phase = 0.0;
    }

    /// Smooth caret alpha (`0.0..=1.0`) when focused.
    pub fn caret_alpha(&self) -> f32 {
        if !self.focused {
            return 0.0;
        }
        let s = (self.blink_phase * core::f32::consts::PI * 1.9).cos();
        (s * 0.5 + 0.5).powf(0.55)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.focus_spring.step(dt);
        if self.focused {
            self.blink_phase = (self.blink_phase + dt) % 10.0;
            active = true;
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.focused || !self.focus_spring.is_settled()
    }

    /// Standard right-click context menu items for any `TextFieldState` using `LumaMenu`.
    pub fn context_menu_items(
        &self,
        id_prefix: &str,
        has_clipboard: bool,
    ) -> Vec<crate::menu::LumaMenuItem> {
        use crate::menu::LumaMenuItem;
        let has_sel = self.selection_range().is_some();
        let has_text = !self.text.is_empty();
        vec![
            LumaMenuItem::action_owned(format!("{id_prefix}:cut"), "剪切", "Ctrl+X")
                .with_disabled(!has_sel),
            LumaMenuItem::action_owned(format!("{id_prefix}:copy"), "复制", "Ctrl+C")
                .with_disabled(!has_sel),
            LumaMenuItem::action_owned(format!("{id_prefix}:paste"), "粘贴", "Ctrl+V")
                .with_disabled(!has_clipboard),
            LumaMenuItem::separator(),
            LumaMenuItem::action_owned(format!("{id_prefix}:select_all"), "全选", "Ctrl+A")
                .with_disabled(!has_text),
            LumaMenuItem::action_owned(format!("{id_prefix}:clear"), "清空", "")
                .with_disabled(!has_text),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_editing_selection_and_navigation() {
        let mut tf = TextFieldState::new(32);
        tf.set_focused(true);
        tf.insert_str("Hello Luma");
        assert_eq!(tf.text, "Hello Luma");
        assert_eq!(tf.caret, 10);
        let items = tf.context_menu_items("tf", true);
        assert_eq!(items.len(), 6);
        assert!(items[0].disabled); // cut disabled without selection
        assert!(!items[2].disabled); // paste enabled with clipboard
        assert!(!items[4].disabled); // select all enabled

        tf.move_left(true);
        tf.move_left(true);
        tf.move_left(true);
        tf.move_left(true);
        assert_eq!(tf.selected_text(), "Luma");
        tf.insert_str("UI");
        assert_eq!(tf.text, "Hello UI");

        tf.select_all();
        assert_eq!(tf.selected_text(), "Hello UI");
        tf.backspace();
        assert!(tf.text.is_empty());
    }
}

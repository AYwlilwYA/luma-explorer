//! Reusable native single-line text input & search field state for LumaShell apps.
//!
//! Supports caret blink, left/right/Home/End navigation, Shift+Arrow & mouse selection,
//! Backspace/Delete, Select All (`Ctrl+A`), Cut/Copy/Paste (`Ctrl+X/C/V`), and smooth
//! focus-ring spring animation.

use crate::motion::SpringValue;

#[derive(Debug, Clone)]
struct EditSnapshot {
    text: String,
    caret: usize,
    anchor: usize,
}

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
    undo_stack: Vec<EditSnapshot>,
    redo_stack: Vec<EditSnapshot>,
    last_insert: bool,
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
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_insert: false,
        }
    }

    fn begin_edit(&mut self, coalesce_insert: bool) {
        if !(coalesce_insert && self.last_insert) {
            self.undo_stack.push(EditSnapshot {
                text: self.text.clone(),
                caret: self.caret,
                anchor: self.anchor,
            });
            if self.undo_stack.len() > 200 {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
        }
        self.last_insert = coalesce_insert;
    }

    fn end_edit_group(&mut self) {
        self.last_insert = false;
    }

    fn restore_snapshot(&mut self, snap: EditSnapshot) {
        self.text = snap.text;
        self.caret = snap.caret.min(self.char_len());
        self.anchor = snap.anchor.min(self.char_len());
        self.blink_phase = 0.0;
        self.last_insert = false;
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo_stack.pop() else { return false };
        self.redo_stack.push(EditSnapshot {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        });
        self.restore_snapshot(snap);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo_stack.pop() else { return false };
        self.undo_stack.push(EditSnapshot {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        });
        self.restore_snapshot(snap);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn set_caret_from_click(&mut self, char_idx: usize, extend: bool) {
        let idx = char_idx.min(self.char_len());
        self.caret = idx;
        if !extend {
            self.anchor = idx;
        }
        self.blink_phase = 0.0;
        self.end_edit_group();
    }

    pub fn select_word_at(&mut self, char_idx: usize) {
        let chars: Vec<char> = self.text.chars().collect();
        if chars.is_empty() {
            self.caret = 0;
            self.anchor = 0;
            self.end_edit_group();
            return;
        }
        let mut i = char_idx.min(chars.len() - 1);
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '.';
        if word(chars[i]) {
            while i > 0 && word(chars[i - 1]) { i -= 1; }
            let mut j = char_idx.min(chars.len() - 1);
            while j + 1 < chars.len() && word(chars[j + 1]) { j += 1; }
            self.anchor = i;
            self.caret = j + 1;
        } else if chars[i].is_whitespace() {
            while i > 0 && chars[i - 1].is_whitespace() { i -= 1; }
            let mut j = char_idx.min(chars.len() - 1);
            while j + 1 < chars.len() && chars[j + 1].is_whitespace() { j += 1; }
            self.anchor = i;
            self.caret = j + 1;
        } else {
            self.anchor = i;
            self.caret = i + 1;
        }
        self.blink_phase = 0.0;
        self.end_edit_group();
    }

    pub fn scroll_for_caret_with(
        &self,
        view_width: f32,
        measure: impl Fn(&str, usize) -> f32,
    ) -> f32 {
        let view_width = view_width.max(16.0);
        let total = measure(&self.text, self.char_len());
        let max = (total - view_width + 16.0).max(0.0);
        let cx = measure(&self.text, self.caret);
        let raw = if cx > view_width - 12.0 { cx - view_width + 12.0 } else { 0.0 };
        raw.clamp(0.0, max)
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
        self.end_edit_group();
    }

    pub fn delete_selection(&mut self) -> bool {
        if self.selection_range().is_none() {
            return false;
        }
        self.begin_edit(false);
        self.delete_selection_raw()
    }

    fn delete_selection_raw(&mut self) -> bool {
        let Some((a, b)) = self.selection_range() else { return false };
        let ba = self.byte_index(a);
        let bb = self.byte_index(b);
        self.text.replace_range(ba..bb, "");
        self.caret = a;
        self.anchor = a;
        self.blink_phase = 0.0;
        true
    }

    fn insert_clean(&mut self, s: &str) -> bool {
        let avail = self.max_chars.saturating_sub(self.char_len());
        if avail == 0 {
            return false;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).take(avail).collect();
        if clean.is_empty() {
            return false;
        }
        let count = clean.chars().count();
        let bi = self.byte_index(self.caret);
        self.text.insert_str(bi, &clean);
        self.caret += count;
        self.anchor = self.caret;
        self.blink_phase = 0.0;
        true
    }

    pub fn insert_str(&mut self, s: &str) {
        let clean: String = s.chars().filter(|c| !c.is_control()).take(self.max_chars).collect();
        if clean.is_empty() {
            return;
        }
        if self.selection_range().is_none() && self.char_len() >= self.max_chars {
            return;
        }
        self.begin_edit(false);
        let _ = self.delete_selection_raw();
        if !self.insert_clean(&clean) {
            self.undo_stack.pop();
        }
        self.end_edit_group();
    }

    pub fn insert_char(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        let had_selection = self.selection_range().is_some();
        if !had_selection && self.char_len() >= self.max_chars {
            return;
        }
        self.begin_edit(!had_selection);
        let _ = self.delete_selection_raw();
        let mut buf = [0u8; 4];
        if !self.insert_clean(ch.encode_utf8(&mut buf)) {
            self.undo_stack.pop();
        }
    }

    pub fn backspace(&mut self) {
        if self.selection_range().is_none() && self.caret == 0 {
            return;
        }
        self.begin_edit(false);
        if self.delete_selection_raw() {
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
        if self.selection_range().is_none() && self.caret >= self.char_len() {
            return;
        }
        self.begin_edit(false);
        if self.delete_selection_raw() {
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
        self.end_edit_group();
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
        self.end_edit_group();
    }

    pub fn move_home(&mut self, extend_selection: bool) {
        self.caret = 0;
        if !extend_selection {
            self.anchor = 0;
        }
        self.blink_phase = 0.0;
        self.end_edit_group();
    }

    pub fn move_end(&mut self, extend_selection: bool) {
        self.caret = self.char_len();
        if !extend_selection {
            self.anchor = self.caret;
        }
        self.blink_phase = 0.0;
        self.end_edit_group();
    }

    pub fn clear(&mut self) {
        if self.text.is_empty() {
            return;
        }
        self.begin_edit(false);
        self.text.clear();
        self.caret = 0;
        self.anchor = 0;
        self.blink_phase = 0.0;
        self.end_edit_group();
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
    pub fn context_menu_items_with_undo(
        &self,
        id_prefix: &str,
        has_clipboard: bool,
    ) -> Vec<crate::menu::LumaMenuItem> {
        use crate::menu::LumaMenuItem;
        let mut items = vec![
            LumaMenuItem::action_owned(format!("{id_prefix}:undo"), "撤销", "Ctrl+Z")
                .with_disabled(!self.can_undo()),
            LumaMenuItem::action_owned(format!("{id_prefix}:redo"), "重做", "Ctrl+Y")
                .with_disabled(!self.can_redo()),
            LumaMenuItem::separator(),
        ];
        items.extend(self.context_menu_items(id_prefix, has_clipboard));
        items
    }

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

    #[test]
    fn undo_redo_word_selection_and_scroll_offsets() {
        let mut tf = TextFieldState::new(64);
        tf.insert_str("abc def");
        assert_eq!(tf.caret, 7);
        tf.insert_char('!');
        tf.insert_char('?');
        assert_eq!(tf.text, "abc def!?");
        tf.backspace();
        assert_eq!(tf.text, "abc def!");
        assert!(tf.undo());
        assert_eq!(tf.text, "abc def!?");
        assert!(tf.undo());
        assert_eq!(tf.text, "abc def");
        assert!(tf.undo());
        assert_eq!(tf.text, "");
        assert!(tf.redo());
        assert_eq!(tf.text, "abc def");

        tf.select_word_at(2);
        assert_eq!(tf.selected_text(), "abc");
        tf.select_word_at(4);
        assert_eq!(tf.selected_text(), "def");
        tf.select_word_at(3);
        assert_eq!(tf.selected_text(), " ");
        tf.set_caret_from_click(1, false);
        tf.set_caret_from_click(5, true);
        assert_eq!(tf.selected_text(), "bc d");

        let long = "0123456789".repeat(3);
        let mut tf2 = TextFieldState::new(64);
        tf2.insert_str(&long);
        assert_eq!(tf2.caret, 30);
        assert_eq!(tf2.scroll_for_caret_with(100., |_, i| i as f32 * 10.), 212.);
        tf2.move_home(false);
        assert_eq!(tf2.scroll_for_caret_with(100., |_, i| i as f32 * 10.), 0.);
        assert_eq!(tf.context_menu_items_with_undo("tf", true).len(), 9);
    }
}

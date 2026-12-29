//! Modal Confirmation & Input Dialog (`luma-ui::dialog`) —
//! Standard OS modal dialog for delete confirmations, rename/new-folder prompts,
//! and overwrite conflicts (distinct from Hero-Morph Sheets).

use crate::motion::{HoverDeck, SpringValue, effective_motion_level};
#[cfg(windows)]
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;
#[cfg(windows)]
use crate::widgets::{ButtonTone, TextStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogTone {
    Info,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogHit {
    Confirm,
    Skip,
    Replace,
    Cancel,
    Acknowledge,
    ReportFilter,
    ReportSelect,
    Input,
    Panel,
    Backdrop,
}

#[derive(Default)]
struct Interaction {
    held: Option<DialogHit>,
    focus: Option<DialogHit>,
    hot: HoverDeck<DialogHit>,
    pointer: Option<(RectF, f32, f32)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConflictAction { Replace, Merge, Cleanup, Retry }

#[derive(Clone, Copy)]
pub enum ReportTone { Success, Muted, Warning, Danger }

pub type ReportRow = (String, String, String, ReportTone);

struct ReportPage {
    rows: Vec<ReportRow>,
    filter: Option<(bool, usize)>,
    reveal: SpringValue,
    capacity: usize,
    previous: bool,
    next: bool,
}

impl ReportPage {
    fn filter_rect(&self, panel: RectF) -> Option<RectF> {
        self.filter.map(|(active, _)| {
            let width = if active && panel.w < 412. { 54. } else { 114. };
            RectF::new(panel.right() - 18. - width, panel.y + 17., width, 32.)
        })
    }
    fn select_rect(&self, panel: RectF) -> Option<RectF> {
        if !self.enabled(DialogHit::ReportSelect) { return None; }
        let filter = self.filter_rect(panel)?;
        let width = if panel.w < 412. { 52. } else { 106. };
        Some(RectF::new(filter.x - 8. - width, filter.y, width, filter.h))
    }
    fn enabled(&self, hit: DialogHit) -> bool {
        match hit {
            DialogHit::ReportFilter => self.filter.is_some(),
            DialogHit::ReportSelect => self.filter.is_some_and(|(active, _)| active),
            DialogHit::Skip => self.previous,
            DialogHit::Replace => self.next,
            _ => true,
        }
    }
}

pub struct LumaDialog {
    report: Option<ReportPage>,
    pub open: bool,
    pub title: String,
    pub message: String,
    pub tone: DialogTone,
    pub confirm_label: String,
    pub cancel_label: String,
    pub show_input: bool,
    pub input_placeholder: String,
    pub input_value: String,
    pub prompt_input: Option<crate::TextFieldState>,
    pub require_ack: bool,
    pub ack_label: String,
    pub acknowledged: bool,
    pub anim: SpringValue,
    interaction: Option<Interaction>,
    batch: bool,
    comparison: Option<[(String, String); 2]>,
    conflict: Option<bool>,
    conflict_action: ConflictAction,
}

impl Default for LumaDialog {
    fn default() -> Self {
        Self {
            open: false,
            title: String::new(),
            message: String::new(),
            tone: DialogTone::Info,
            confirm_label: "确认".to_string(),
            cancel_label: "取消".to_string(),
            show_input: false,
            input_placeholder: String::new(),
            input_value: String::new(),
            prompt_input: None,
            require_ack: false,
            ack_label: String::new(),
            acknowledged: false,
            anim: SpringValue::snappy(0.0),
            interaction: None,
            report: None,
            batch: false,
            comparison: None,
            conflict: None,
            conflict_action: ConflictAction::Replace,
        }
    }
}

impl LumaDialog {
    pub fn open_danger(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        confirm: impl Into<String>,
    ) {
        self.interaction = None;
        self.report = None;
        self.batch = false;
        self.comparison = None;
        self.conflict = None;
        self.open = true;
        self.title = title.into();
        self.message = message.into();
        self.tone = DialogTone::Danger;
        self.confirm_label = confirm.into();
        self.cancel_label = "取消".to_string();
        self.show_input = false;
        self.prompt_input = None;
        self.require_ack = false;
        self.ack_label.clear();
        self.acknowledged = false;
        self.animate_to(1.0);
    }

    pub fn open_guarded(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        confirm: impl Into<String>,
    ) {
        self.open_danger(title, message, confirm);
        self.interaction = Some(Interaction {
            focus: Some(DialogHit::Cancel),
            ..Default::default()
        });
    }

    // 风险确认框默认取消，必须显式勾选后才能执行确认动作。
    pub fn open_guarded_ack(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        ack_label: impl Into<String>,
        confirm: impl Into<String>,
    ) {
        self.open_guarded(title, message, confirm);
        self.require_ack = true;
        self.ack_label = ack_label.into();
        self.acknowledged = false;
    }

    pub fn requires_acknowledgement(&self) -> bool {
        self.require_ack
    }

    pub fn acknowledged(&self) -> bool {
        self.acknowledged
    }

    pub fn confirm_allowed(&self) -> bool {
        !self.require_ack || self.acknowledged
    }

    pub fn acknowledgement_rect(&self, panel: RectF) -> Option<RectF> {
        if self.batch {
            return Some(RectF::new(panel.x + 20., panel.bottom() - 128., panel.w - 40., 26.));
        }
        self.require_ack.then(|| {
            let by = panel.bottom() - 48.0;
            RectF::new(panel.x + 20.0, by - 34.0, panel.w - 40.0, 26.0)
        })
    }

    pub fn toggle_acknowledgement(&mut self) {
        if self.batch {
            self.acknowledged = !self.acknowledged;
            return;
        }
        if !self.require_ack {
            return;
        }
        self.acknowledged = !self.acknowledged;
        if !self.acknowledged
            && let Some(s) = &mut self.interaction
            && s.focus == Some(DialogHit::Confirm)
        {
            s.focus = Some(DialogHit::Cancel);
        }
    }

    pub fn open_prompt(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        placeholder: impl Into<String>,
        initial_value: impl Into<String>,
        confirm: impl Into<String>,
    ) {
        self.interaction = None;
        self.report = None;
        self.batch = false;
        self.comparison = None;
        self.conflict = None;
        self.open = true;
        self.title = title.into();
        self.message = message.into();
        self.tone = DialogTone::Info;
        self.confirm_label = confirm.into();
        self.cancel_label = "取消".to_string();
        self.show_input = true;
        self.prompt_input = None;
        self.require_ack = false;
        self.ack_label.clear();
        self.acknowledged = false;
        self.input_placeholder = placeholder.into();
        self.input_value = initial_value.into();
        self.animate_to(1.0);
    }

    pub fn enable_prompt_editing(&mut self) {
        self.enable_prompt_editing_limit(96);
    }

    /// 启用带最大字符数的输入框编辑（长路径/命令行需要更大的上限）。
    pub fn enable_prompt_editing_limit(&mut self, max_chars: usize) {
        if !self.open || !self.show_input { return; }
        let mut field = crate::TextFieldState::new(max_chars.max(1));
        field.text.clone_from(&self.input_value);
        field.set_focused(true);
        field.focus_spring.snap(1.);
        field.select_all();
        self.prompt_input = Some(field);
    }

    pub fn prompt_click(&mut self, vp: RectF, x: f32, y: f32, extend: bool, locate: impl FnOnce(&str, f32) -> usize) {
        if !self.open || self.hit_test(vp, x, y) != DialogHit::Input { return; }
        let start = self.input_rect(self.panel_rect(vp)).x + 12.;
        if let Some(field) = &mut self.prompt_input {
            field.caret = locate(&field.text, x - start).min(field.char_len());
            if !extend { field.anchor = field.caret; }
            field.blink_phase = 0.;
        }
    }

    /// 可横向滚动的输入框命中：返回点击位置最近的字符下标。
    pub fn prompt_index_at_x(
        &self,
        vp: RectF,
        x: f32,
        measure: impl Fn(&str, usize) -> f32,
    ) -> Option<usize> {
        if !self.open || !self.show_input {
            return None;
        }
        let field = self.prompt_input.as_ref()?;
        let rect = self.input_rect(self.panel_rect(vp));
        let view_w = (rect.w - 24.0).max(16.0);
        let scroll = field.scroll_for_caret_with(view_w, &measure);
        let local_x = (x - (rect.x + 12.0)).clamp(0.0, view_w) + scroll;
        let total = field.char_len();
        let mut best = 0usize;
        let mut best_dist = f32::MAX;
        for i in 0..=total {
            let cx = measure(&field.text, i);
            let dist = (cx - local_x).abs();
            if dist < best_dist {
                best_dist = dist;
                best = i;
            }
        }
        Some(best)
    }

    pub fn prompt_hit_index(
        &self,
        vp: RectF,
        x: f32,
        y: f32,
        measure: impl Fn(&str, usize) -> f32,
    ) -> Option<usize> {
        if self.hit_test(vp, x, y) != DialogHit::Input {
            return None;
        }
        self.prompt_index_at_x(vp, x, measure)
    }

    // 打开以取消为安全选项的警告框。
    pub fn open_warning(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        confirm: impl Into<String>,
    ) {
        self.report = None;
        self.batch = false;
        self.comparison = None;
        self.conflict = None;
        self.open = true;
        self.title = title.into();
        self.message = message.into();
        self.tone = DialogTone::Warning;
        self.confirm_label = confirm.into();
        self.cancel_label = "取消".into();
        self.show_input = false;
        self.prompt_input = None;
        self.require_ack = false;
        self.ack_label.clear();
        self.acknowledged = false;
        self.input_placeholder.clear();
        self.input_value.clear();
        self.interaction = Some(Interaction::default());
        self.animate_to(1.);
    }

    pub fn open_conflict(&mut self, title: &str, message: &str, can_replace: bool) {
        self.open_warning(title, message, "保留两者");
        self.cancel_label = "取消任务".into();
        self.conflict = Some(can_replace);
        self.conflict_action = ConflictAction::Replace;
        self.interaction = Some(Interaction {
            focus: Some(DialogHit::Confirm),
            ..Default::default()
        });
    }

    pub fn enable_batch_choice(&mut self, comparison: Option<[(String, String); 2]>) {
        if self.conflict != Some(true) || self.conflict_action == ConflictAction::Cleanup {
            return;
        }
        self.batch = true;
        self.comparison = comparison;
        self.ack_label = if self.conflict_action == ConflictAction::Merge {
            self.title = "目标位置已有同名文件夹".into();
            "对本次任务中的其余同名文件夹应用此选择"
        } else {
            "对本次任务中其余可替换的同名文件应用此选择"
        }.into();
    }

    /// 明细页沿用对话框键鼠、焦点与动画。Confirm 复制，Skip 和 Replace 分别翻到上、下一页。
    pub fn open_report(&mut self, title: &str, message: &str, rows: Vec<ReportRow>,
        capacity: usize, previous: bool, next: bool) {
        let updating = self.open && self.report.is_some();
        let interaction = if updating { self.interaction.take() } else { None };
        self.open_conflict(title, message, true);
        self.tone = DialogTone::Info;
        self.confirm_label = "复制明细".into();
        self.cancel_label = "关闭".into();
        let mut reveal = SpringValue::snappy(1.);
        if updating && effective_motion_level() != 0 {
            reveal.snap(0.45);
            reveal.set_target(1.);
        }
        self.report = Some(ReportPage { rows, capacity, previous, next, filter: None, reveal });
        if let Some(mut state) = interaction {
            state.held = None;
            state.hot.set_pressed(None);
            if matches!(state.focus, Some(DialogHit::Skip)) && !previous
                || matches!(state.focus, Some(DialogHit::Replace)) && !next
                || matches!(state.focus, Some(DialogHit::ReportFilter | DialogHit::ReportSelect)) {
                state.focus = Some(DialogHit::Cancel);
            }
            self.interaction = Some(state);
            return;
        }
        if let Some(state) = &mut self.interaction { state.focus = Some(DialogHit::Cancel); }
    }

    pub fn report_filter(&mut self, active: bool, count: usize) {
        if let Some(page) = &mut self.report {
            page.filter = Some((active, count));
            if active { self.confirm_label = "复制筛选项".into(); }
        }
    }

    pub fn report_filtered(&self) -> Option<bool> {
        self.report.as_ref()?.filter.map(|(active, _)| active)
    }

    pub fn open_retry(&mut self, title: &str, message: &str) {
        self.open_conflict(title, message, false);
        self.confirm_label = "重试此项".into();
        self.conflict_action = ConflictAction::Retry;
    }

    pub fn open_directory_conflict(&mut self, message: &str) {
        self.open_conflict("同名文件夹 · 合并时逐项询问", message, true);
        self.conflict_action = ConflictAction::Merge;
    }

    pub fn open_backup_review(&mut self, message: &str, can_clean: bool) {
        self.open_conflict("旧版备份 · 恢复时保留现有文件", message, can_clean);
        self.confirm_label = "恢复旧版".into();
        self.cancel_label = "结束查看".into();
        self.conflict_action = ConflictAction::Cleanup;
        if let Some(i) = &mut self.interaction { i.focus = Some(DialogHit::Skip); }
    }

    fn conflict_buttons(&self, panel: RectF) -> [(DialogHit, RectF); 4] {
        if self.report.is_some() {
            let w = (panel.w - 60.) / 4.;
            let rect = |i: f32| RectF::new(panel.x + 18. + i * (w + 8.), panel.bottom() - 50., w, 32.);
            return [
                (DialogHit::Skip, rect(0.)), (DialogHit::Replace, rect(1.)),
                (DialogHit::Confirm, rect(2.)), (DialogHit::Cancel, rect(3.)),
            ];
        }
        if self.conflict_action == ConflictAction::Retry {
            let w = (panel.w - 56.) / 3.;
            let rect = |i: f32| RectF::new(panel.x + 18. + i * (w + 10.), panel.bottom() - 50., w, 32.);
            return [
                (DialogHit::Confirm, rect(0.)), (DialogHit::Skip, rect(1.)),
                (DialogHit::Replace, RectF::default()), (DialogHit::Cancel, rect(2.)),
            ];
        }
        let w = (panel.w - 48.) * 0.5;
        let x = panel.x + 18.;
        let y = panel.bottom() - 92.;
        [
            (DialogHit::Confirm, RectF::new(x, y, w, 32.)),
            (DialogHit::Skip, RectF::new(x + w + 12., y, w, 32.)),
            (DialogHit::Replace, RectF::new(x, y + 42., w, 32.)),
            (DialogHit::Cancel, RectF::new(x + w + 12., y + 42., w, 32.)),
        ]
    }

    fn animate_to(&mut self, target: f32) {
        if effective_motion_level() == 0 {
            self.anim.snap(target)
        } else {
            self.anim.set_target(target)
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.interaction = None;
        self.animate_to(0.);
    }

    pub fn is_animating(&self) -> bool {
        !self.anim.is_settled()
            || self.report.as_ref().is_some_and(|p| !p.reveal.is_settled())
            || self
                .interaction
                .as_ref()
                .is_some_and(|s| s.hot.is_animating())
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let active = self.is_animating();
        if let Some(page) = &mut self.report {
            page.reveal.step_with_level(dt, effective_motion_level());
        }
        let moving = !self.anim.is_settled();
        let changed = self.anim.step_with_level(dt, effective_motion_level());
        if moving && let Some((vp, x, y)) = self.interaction.as_ref().and_then(|s| s.pointer) {
            self.pointer_move(vp, x, y);
        }
        let controls = self.interaction.as_mut().is_some_and(|s| s.hot.tick(dt));
        active || changed || controls
    }

    pub fn pointer_move(&mut self, vp: RectF, x: f32, y: f32) {
        if !self.open {
            return;
        }
        let hit = self.hit_test(vp, x, y);
        let s = self.interaction.get_or_insert_with(Interaction::default);
        s.pointer = Some((vp, x, y));
        let over = matches!(hit, DialogHit::Confirm | DialogHit::Skip | DialogHit::Replace | DialogHit::Cancel | DialogHit::ReportFilter | DialogHit::ReportSelect | DialogHit::Acknowledge).then_some(hit);
        s.hot.set_hovered(over);
        s.hot.set_pressed(over.filter(|h| Some(*h) == s.held));
    }

    pub fn press(&mut self, vp: RectF, x: f32, y: f32) -> bool {
        if !self.open {
            return false;
        }
        let hit = self.hit_test(vp, x, y);
        let held = matches!(
            hit,
            DialogHit::Confirm | DialogHit::Skip | DialogHit::Replace | DialogHit::Cancel | DialogHit::ReportFilter | DialogHit::ReportSelect | DialogHit::Acknowledge | DialogHit::Backdrop
        )
        .then_some(hit);
        self.interaction
            .get_or_insert_with(Interaction::default)
            .held = held;
        self.pointer_move(vp, x, y);
        held.is_some()
    }

    // 只有在同一按钮或遮罩内按下并松开时才提交动作。
    pub fn release(&mut self, vp: RectF, x: f32, y: f32) -> Option<DialogHit> {
        let held = self.interaction.as_mut()?.held.take();
        self.pointer_move(vp, x, y);
        let hit = self.hit_test(vp, x, y);
        if !self.open || held != Some(hit) {
            return None;
        }
        match hit {
            DialogHit::Confirm | DialogHit::Skip | DialogHit::Replace | DialogHit::ReportFilter | DialogHit::ReportSelect => Some(hit),
            DialogHit::Cancel | DialogHit::Backdrop => Some(DialogHit::Cancel),
            DialogHit::Acknowledge => {
                self.toggle_acknowledgement();
                None
            }
            _ => None,
        }
    }

    pub fn leave(&mut self) {
        if let Some(s) = &mut self.interaction {
            s.pointer = None;
            s.hot.set_hovered(None);
            s.hot.set_pressed(None);
        }
    }

    pub fn cancel_pointer(&mut self) {
        if let Some(s) = &mut self.interaction {
            s.held = None;
        }
        self.leave();
    }

    pub fn key(&mut self, vk: u32, repeated: bool) -> Option<DialogHit> {
        if !self.open || repeated {
            return None;
        }
        if vk == 27 {
            return Some(DialogHit::Cancel);
        }
        let conflict = self.conflict;
        let require_ack = self.require_ack;
        let confirm_ok = self.confirm_allowed();
        let mut toggle_ack = false;
        let mut immediate = None;
        let mut handled = false;
        if let Some(state) = &mut self.interaction
            && let Some(focus) = state.focus
        {
            handled = true;
            if state.held.is_some() {
                return None;
            }
            if let Some(page) = &self.report {
                use DialogHit::*;
                return match vk {
                    0x53 if page.enabled(ReportSelect) => Some(ReportSelect),
                    0x46 if page.filter.is_some() => Some(ReportFilter),
                    0x21 | 0x25 if page.previous => Some(Skip),
                    0x22 | 0x27 if page.next => Some(Replace),
                    13 | 32 if page.enabled(focus) => Some(focus),
                    9 => {
                        let order = [Skip, Replace, Confirm, Cancel, ReportFilter, ReportSelect];
                        let at = order.iter().position(|h| *h == focus).unwrap_or(3);
                        state.focus = order.iter().copied().cycle().skip(at + 1)
                            .take(order.len()).find(|h| page.enabled(*h));
                        None
                    }
                    _ => None,
                };
            }
            if let Some(replace) = conflict {
                if self.batch && focus == DialogHit::Acknowledge && matches!(vk, 13 | 32) {
                    self.acknowledged = !self.acknowledged;
                    return None;
                }
                let order: &[DialogHit] = if self.batch {
                    &[DialogHit::Confirm, DialogHit::Skip, DialogHit::Replace, DialogHit::Cancel, DialogHit::Acknowledge]
                } else if replace {
                    &[DialogHit::Confirm, DialogHit::Skip, DialogHit::Replace, DialogHit::Cancel]
                } else {
                    &[DialogHit::Confirm, DialogHit::Skip, DialogHit::Cancel]
                };
                let i = order.iter().position(|h| *h == focus).unwrap_or(0);
                state.focus = Some(match vk {
                    9 | 0x27 | 0x28 => order[(i + 1) % order.len()],
                    0x25 | 0x26 => order[(i + order.len() - 1) % order.len()],
                    13 | 32 => return Some(focus),
                    _ => return None,
                });
                return None;
            }
            let order: &[DialogHit] = if require_ack {
                if confirm_ok {
                    &[DialogHit::Acknowledge, DialogHit::Cancel, DialogHit::Confirm]
                } else {
                    &[DialogHit::Acknowledge, DialogHit::Cancel]
                }
            } else {
                &[DialogHit::Cancel, DialogHit::Confirm]
            };
            let i = order.iter().position(|h| *h == focus).unwrap_or(0);
            match vk {
                9 | 0x27 | 0x28 => {
                    state.focus = Some(order[(i + 1) % order.len()]);
                }
                0x25 | 0x26 => {
                    state.focus = Some(order[(i + order.len() - 1) % order.len()]);
                }
                13 | 32 => match focus {
                    DialogHit::Acknowledge => toggle_ack = true,
                    DialogHit::Cancel => immediate = Some(DialogHit::Cancel),
                    DialogHit::Confirm if confirm_ok => immediate = Some(DialogHit::Confirm),
                    _ => {}
                },
                _ => {}
            }
        }
        if toggle_ack {
            self.toggle_acknowledgement();
        }
        if handled {
            return immediate;
        }
        match vk {
            13 if !self.interaction.as_ref().is_some_and(|s| s.held.is_some()) && confirm_ok => {
                Some(DialogHit::Confirm)
            }
            _ => None,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.open || self.anim.value > 0.01
    }

    pub fn panel_rect(&self, viewport: RectF) -> RectF {
        let w = (if self.report.is_some() { 572. } else if self.batch { 460.0_f32 } else { 400. }).min((viewport.w - 32.0).max(260.0));
        // 普通提示超过两行时按行扩展面板，避免逐项失败清单被裁掉。
        let extra_lines = if self.conflict.is_some() || self.show_input {
            0
        } else {
            self.message.lines().count().saturating_sub(2).min(14)
        };
        let ack_extra = if self.require_ack { 46.0 } else { 0.0 };
        let h = if let Some(page) = &self.report { 196. + 48. * page.capacity as f32 } else if self.comparison.is_some() { 330. } else if self.batch { 248. } else if self.conflict.is_some() && self.conflict_action == ConflictAction::Retry { 172. } else if self.conflict.is_some() { 224. } else if self.show_input { 210.0 } else { 172.0 + ack_extra + extra_lines as f32 * 22.0 };
        let t = self.anim.value.clamp(0.0, 1.0);
        let scale = 0.92 + 0.08 * t;
        let sw = w * scale;
        let sh = h * scale;
        RectF::new(
            viewport.x + (viewport.w - sw) * 0.5,
            viewport.y + (viewport.h - sh) * 0.5 - (1.0 - t) * 10.0,
            sw,
            sh,
        )
    }

    pub fn button_rects(&self, panel: RectF) -> (RectF, RectF) {
        let btn_w = 88.0;
        let btn_h = 32.0;
        let by = panel.bottom() - btn_h - 16.0;
        let confirm = RectF::new(panel.right() - btn_w - 18.0, by, btn_w, btn_h);
        let cancel = RectF::new(confirm.x - btn_w - 10.0, by, btn_w, btn_h);
        (cancel, confirm)
    }

    pub fn input_rect(&self, panel: RectF) -> RectF {
        RectF::new(panel.x + 20.0, panel.y + 104.0, panel.w - 40.0, 34.0)
    }

    pub fn hit_test(&self, viewport: RectF, px: f32, py: f32) -> DialogHit {
        let panel = self.panel_rect(viewport);
        if !panel.contains(px, py) {
            return DialogHit::Backdrop;
        }
        if self.report.as_ref().and_then(|p| p.select_rect(panel)).is_some_and(|r| r.contains(px, py)) {
            return DialogHit::ReportSelect;
        }
        if self.report.as_ref().and_then(|p| p.filter_rect(panel)).is_some_and(|r| r.contains(px, py)) {
            return DialogHit::ReportFilter;
        }
        if let Some(ack) = self.acknowledgement_rect(panel)
            && ack.contains(px, py)
        {
            return DialogHit::Acknowledge;
        }
        if let Some(replace) = self.conflict {
            for (hit, rect) in self.conflict_buttons(panel) {
                if self.report.as_ref().is_none_or(|p| p.enabled(hit)) && (hit != DialogHit::Replace || replace) && rect.contains(px, py) {
                    return hit;
                }
            }
            return DialogHit::Panel;
        }
        let (cancel, confirm) = self.button_rects(panel);
        if confirm.contains(px, py) {
            return if self.confirm_allowed() {
                DialogHit::Confirm
            } else {
                DialogHit::Panel
            };
        }
        if cancel.contains(px, py) {
            return DialogHit::Cancel;
        }
        if self.show_input && self.input_rect(panel).contains(px, py) {
            return DialogHit::Input;
        }
        DialogHit::Panel
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    // 绘制只读属性摘要并返回面板、复制和关闭区域。
    pub fn draw_property_summary(
        &self, viewport: RectF, title: &str, detail: &str, rows: &[(&str, String)],
        progress: Option<f32>, copy_label: Option<&str>, pointer: (f32, f32), palette: &LumaPalette,
    ) -> (RectF, Option<RectF>, RectF) {
        let w = (viewport.w - 24.).clamp(260., 466.);
        let h = (viewport.h - 20.).clamp(244., 308.);
        let panel = RectF::new(viewport.x + (viewport.w - w) / 2., viewport.y + (viewport.h - h) / 2., w, h);
        self.fill_rect(viewport, Rgba::new(0., 0., 0., 0.46));
        self.fill_rounded(panel, 14., palette.card_bg);
        self.stroke_rounded(panel, 14., 1., palette.card_border);
        let x = panel.x + 20.;
        self.draw_text(title, RectF::new(x, panel.y + 12., w - 40., 28.), TextStyle::Heading, palette.text_primary);
        self.draw_text(detail, RectF::new(x, panel.y + 41., w - 40., 24.), TextStyle::Body, palette.text_secondary);
        if let Some(value) = progress {
            self.draw_progress(RectF::new(x, panel.y + 75., w - 40., 6.), value, palette, 1.);
        }
        let dy = (h - 148.) / 4.;
        for (i, (key, value)) in rows.iter().enumerate() {
            let y = panel.y + 90. + i as f32 * dy;
            self.draw_text(key, RectF::new(x, y, 84., dy), TextStyle::Caption, palette.text_secondary);
            let available = w - 130.;
            let mut display = std::borrow::Cow::Borrowed(value.as_str());
            if self.measure_text_width(value, TextStyle::BodyBold) > available {
                let chars: Vec<char> = value.chars().collect();
                let mut keep = chars.len().min(90);
                loop {
                    let left = keep / 3;
                    let short = chars[..left].iter().copied().chain(['…'])
                        .chain(chars[chars.len() - (keep - left)..].iter().copied()).collect::<String>();
                    if keep == 0 || self.measure_text_width(&short, TextStyle::BodyBold) <= available {
                        display = std::borrow::Cow::Owned(short);
                        break;
                    }
                    keep = keep * 4 / 5;
                }
            }
            self.draw_text(&display, RectF::new(x + 90., y, available, dy), TextStyle::BodyBold, palette.text_primary);
        }
        let button = |rect: RectF, label: &str, tone| {
            let hover = if rect.contains(pointer.0, pointer.1) { 1. } else { 0. };
            self.draw_button(rect, label, tone, palette, hover, 0., 1.);
            rect
        };
        let y = panel.bottom() - 46.;
        let copy = copy_label.map(|label| button(RectF::new(x, y, 124., 30.), label, ButtonTone::Secondary));
        let close = button(RectF::new(panel.right() - 100., y, 80., 30.), "关闭", ButtonTone::Primary);
        (panel, copy, close)
    }

    /// Draws a centered modal `LumaDialog` with dimmed backdrop scrim, tone accent badge,
    /// optional input field, and Cancel / Confirm buttons.
    pub fn draw_dialog(
        &self,
        viewport: RectF,
        dialog: &LumaDialog,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
    ) {
        if !dialog.is_visible() {
            return;
        }
        let t = dialog.anim.value.clamp(0.0, 1.0);
        // Dimmed scrim
        self.fill_rect(viewport, Rgba::new(0.0, 0.0, 0.0, 0.46 * t));

        let panel = dialog.panel_rect(viewport);
        // Soft drop shadow
        self.fill_rounded(
            RectF::new(panel.x + 4.0, panel.y + 10.0, panel.w, panel.h),
            14.0,
            Rgba::new(0.0, 0.0, 0.0, 0.34 * t),
        );
        self.fill_rounded(panel, 14.0, palette.card_bg.mul_alpha(0.98 * t));
        self.stroke_rounded(panel, 14.0, 1.0, palette.card_border.mul_alpha(0.95 * t));

        // Top specular rim
        self.draw_line(
            panel.x + 14.0,
            panel.y + 1.0,
            panel.right() - 14.0,
            panel.y + 1.0,
            1.0,
            Rgba::new(1.0, 1.0, 1.0, 0.14 * t),
        );

        let accent = match dialog.tone {
            DialogTone::Info => palette.accent,
            DialogTone::Warning => palette.warning,
            DialogTone::Danger => palette.danger,
        };
        // Icon badge
        let badge = RectF::new(panel.x + 20.0, panel.y + 20.0, 28.0, 28.0);
        self.fill_rounded(badge, 8.0, accent.mul_alpha(0.18 * t));
        self.stroke_rounded(badge, 8.0, 1.0, accent.mul_alpha(0.45 * t));
        let glyph = match dialog.tone {
            DialogTone::Info => "i",
            DialogTone::Warning | DialogTone::Danger => "!",
        };
        self.draw_text_centered(glyph, badge, TextStyle::BodyBold, accent.mul_alpha(t));

        // Title & body
        self.draw_text(
            &dialog.title,
            RectF::new(panel.x + 58.0, panel.y + 22.0, dialog.report.as_ref()
                .and_then(|p| p.select_rect(panel).or_else(|| p.filter_rect(panel)))
                .map_or(panel.w - 78., |r| r.x - panel.x - 66.), 24.0),
            TextStyle::Heading,
            palette.text_primary.mul_alpha(t),
        );
        let max_lines = if dialog.report.is_some() { 3 } else if dialog.conflict.is_some() || dialog.show_input { 2 } else { 16 };
        for (i, line) in dialog.message.lines().take(max_lines).enumerate() {
            self.draw_text(
                line,
                RectF::new(
                    panel.x + 20.,
                    panel.y + 56. + i as f32 * 22.,
                    panel.w - 40.,
                    22.,
                ),
                TextStyle::Body,
                palette.text_secondary.mul_alpha(t),
            );
        }

        if let Some(field) = dialog.prompt_input.as_ref() {
            self.draw_text_field_state(dialog.input_rect(panel), 8., field, &dialog.input_placeholder, false, palette, t);
        } else if dialog.show_input {
            let ir = dialog.input_rect(panel);
            self.fill_rounded(ir, 8.0, palette.sidebar_bg.mul_alpha(0.92 * t));
            self.stroke_rounded(ir, 8.0, 1.2, palette.accent.mul_alpha(0.75 * t));
            let display = if dialog.input_value.is_empty() {
                dialog.input_placeholder.as_str()
            } else {
                dialog.input_value.as_str()
            };
            let fg = if dialog.input_value.is_empty() {
                palette.text_muted.mul_alpha(t)
            } else {
                palette.text_primary.mul_alpha(t)
            };
            self.draw_text(
                display,
                RectF::new(ir.x + 10.0, ir.y + 7.0, ir.w - 20.0, ir.h - 14.0),
                TextStyle::Body,
                fg,
            );
        }

        if let Some(page) = &dialog.report {
            let t = t * page.reveal.value.clamp(0., 1.);
            let top = panel.y + 130. + (1. - page.reveal.value.clamp(0., 1.)) * 6.;
            let x = panel.x + 20.;
            for (i, (status, name, detail, tone)) in page.rows.iter().enumerate() {
                let y = top + i as f32 * 48.;
                let color = match tone {
                    ReportTone::Success => palette.success,
                    ReportTone::Muted => palette.text_secondary,
                    ReportTone::Warning => palette.warning,
                    ReportTone::Danger => palette.danger,
                };
                let tag = RectF::new(x, y + 9., 72., 25.);
                self.fill_rounded(tag, 7., color.mul_alpha(0.11 * t));
                self.draw_text_centered(status, tag, TextStyle::Caption, color.mul_alpha(t));
                let w = panel.w - 124.;
                self.draw_text(name, RectF::new(x + 84., y + 2., w, 21.),
                    TextStyle::BodyBold, palette.text_primary.mul_alpha(t));
                self.draw_text(detail, RectF::new(x + 84., y + 23., w, 19.),
                    TextStyle::Caption, palette.text_secondary.mul_alpha(t));
            }
        }

        if let Some(pair) = &dialog.comparison {
            let w = (panel.w - 50.) * 0.5;
            for (i, (size, modified)) in pair.iter().enumerate() {
                let x = panel.x + 20. + (w + 10.) * i as f32;
                let y = panel.y + 106.;
                let (label, tint) = if i == 0 { ("源文件", palette.accent) }
                    else { ("目标文件", palette.text_secondary) };
                self.fill_rounded(RectF::new(x, y, w, 78.), 9., tint.mul_alpha(0.09 * t));
                for (text, dy, style, color) in [
                    (label, 7., TextStyle::Caption, tint),
                    (size.as_str(), 27., TextStyle::BodyBold, palette.text_primary),
                    (modified.as_str(), 51., TextStyle::Caption, palette.text_secondary),
                ] {
                    self.draw_text(text, RectF::new(x + 12., y + dy, w - 24., 21.), style, color.mul_alpha(t));
                }
            }
        }

        if let Some(ack_r) = dialog.acknowledgement_rect(panel) {
            let hot = dialog
                .interaction
                .as_ref()
                .map_or(0., |s| s.hot.hover_amount(DialogHit::Acknowledge));
            let hover = if hot > 0. {
                hot
            } else if cursor.is_some_and(|(x, y)| ack_r.contains(x, y)) {
                1.
            } else {
                0.
            };
            self.draw_checkbox(
                ack_r,
                &dialog.ack_label,
                if dialog.acknowledged { 1.0 } else { 0.0 },
                false,
                palette,
                hover,
                t,
            );
            if dialog.interaction.as_ref().and_then(|s| s.focus) == Some(DialogHit::Acknowledge) {
                self.stroke_rounded(ack_r.inset(-3., -2.), 8., 1.5, palette.accent.with_alpha(t));
            }
        }

        // Action buttons
        let (cancel_r, confirm_r) = dialog.button_rects(panel);
        let feedback = |hit, rect: RectF| {
            if let Some(s) = &dialog.interaction {
                (s.hot.hover_amount(hit), s.hot.press_amount(hit))
            } else {
                (
                    if dialog.open && cursor.is_some_and(|(x, y)| rect.contains(x, y)) {
                        1.
                    } else {
                        0.
                    },
                    0.,
                )
            }
        };
        if let Some(replace) = dialog.conflict {
            if let Some(page) = &dialog.report
                && let Some((filtered, count)) = page.filter
                && let Some(rect) = page.filter_rect(panel) {
                if let Some(select) = page.select_rect(panel) {
                    let (hover, press) = feedback(DialogHit::ReportSelect, select);
                    self.draw_button_rounded(select, 8., if panel.w < 412. { "选中" } else { "选中源项 (S)" }, ButtonTone::Secondary, palette, hover, press, t);
                    if dialog.interaction.as_ref().and_then(|s| s.focus) == Some(DialogHit::ReportSelect) {
                        self.stroke_rounded(select.inset(-2., -2.), 10., 1.5, palette.accent.with_alpha(t));
                    }
                }
                let label = if filtered && panel.w < 412. { "全部".to_owned() } else if filtered { "查看全部".to_owned() } else { format!("未完成 {count}") };
                let (hover, press) = feedback(DialogHit::ReportFilter, rect);
                let tone = if filtered { ButtonTone::Tinted } else { ButtonTone::Secondary };
                self.draw_button_rounded(rect, 8., &label, tone, palette, hover, press, t);
                if dialog.interaction.as_ref().and_then(|s| s.focus) == Some(DialogHit::ReportFilter) {
                    self.stroke_rounded(rect.inset(-2., -2.), 10., 1.5, palette.accent.with_alpha(t));
                }
            }
            for (hit, rect) in dialog.conflict_buttons(panel) {
                if hit == DialogHit::Replace && dialog.conflict_action == ConflictAction::Retry {
                    continue;
                }
                let (label, tone) = match hit {
                    DialogHit::Skip if dialog.report.is_some() => ("上一页", ButtonTone::Secondary),
                    DialogHit::Replace if dialog.report.is_some() => ("下一页", ButtonTone::Secondary),
                    DialogHit::Confirm => (dialog.confirm_label.as_str(), ButtonTone::Primary),
                    DialogHit::Skip => ("跳过此项", ButtonTone::Secondary),
                    DialogHit::Replace if dialog.conflict_action == ConflictAction::Merge => ("合并文件夹", ButtonTone::Secondary),
                    DialogHit::Replace if replace && dialog.conflict_action == ConflictAction::Cleanup => ("清理备份…", ButtonTone::Danger),
                    DialogHit::Replace if replace => ("备份并替换", ButtonTone::Danger),
                    DialogHit::Replace if dialog.conflict_action == ConflictAction::Cleanup => ("不可清理", ButtonTone::Secondary),
                    DialogHit::Replace => ("不可替换", ButtonTone::Secondary),
                    _ => (dialog.cancel_label.as_str(), ButtonTone::Secondary),
                };
                let (hover, press) = feedback(hit, rect);
                let alpha = if (hit == DialogHit::Replace && !replace) || dialog.report.as_ref().is_some_and(|p| !p.enabled(hit)) { 0.42 * t } else { t };
                self.draw_button_rounded(rect, 8., label, tone, palette, hover, press, alpha);
                if dialog.interaction.as_ref().and_then(|s| s.focus) == Some(hit) {
                    self.stroke_rounded(rect.inset(-2., -2.), 10., 1.5, palette.accent.with_alpha(t));
                }
            }
            return;
        }
        let (cancel_hov, cancel_press) = feedback(DialogHit::Cancel, cancel_r);
        let (confirm_hov, confirm_press) = feedback(DialogHit::Confirm, confirm_r);
        let warning = dialog.tone == DialogTone::Warning;
        self.draw_button_rounded(
            cancel_r,
            8.0,
            &dialog.cancel_label,
            if warning {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            palette,
            cancel_hov,
            cancel_press,
            t,
        );
        let confirm_tone = match dialog.tone {
            DialogTone::Danger => ButtonTone::Danger,
            DialogTone::Warning => ButtonTone::Secondary,
            DialogTone::Info => ButtonTone::Primary,
        };
        self.draw_button_rounded(
            confirm_r,
            8.0,
            &dialog.confirm_label,
            if dialog.confirm_allowed() { confirm_tone } else { ButtonTone::Secondary },
            palette,
            if dialog.confirm_allowed() { confirm_hov } else { 0. },
            if dialog.confirm_allowed() { confirm_press } else { 0. },
            if dialog.confirm_allowed() { t } else { 0.42 * t },
        );
        if let Some(focus) = dialog.interaction.as_ref().and_then(|s| s.focus) {
            let r = if focus == DialogHit::Confirm {
                confirm_r
            } else {
                cancel_r
            };
            self.stroke_rounded(r.inset(-2., -2.), 10., 1.5, palette.accent.with_alpha(t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_filter_requires_paired_click_and_supports_keyboard() {
        let mut d = LumaDialog::default();
        d.open_report("记录", "", vec![], 2, false, false);
        assert_eq!(d.key(0x46, false), None);
        d.report_filter(false, 4);
        assert_eq!(d.key(0x46, false), Some(DialogHit::ReportFilter));
        assert_eq!(d.key(0x46, true), None);
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::ReportFilter));
        d.anim.snap(1.);
        let vp = RectF::new(0., 0., 820., 540.);
        let panel = d.panel_rect(vp);
        let filter = d.report.as_ref().unwrap().filter_rect(panel).unwrap();
        let (x, y) = (filter.x + 10., filter.y + 8.);
        assert!(d.press(vp, x, y));
        assert_eq!(d.release(vp, x, y + 50.), None);
        assert!(d.press(vp, x, y));
        assert_eq!(d.release(vp, x, y), Some(DialogHit::ReportFilter));
        d.open_report("记录", "", vec![], 2, false, false);
        d.report_filter(true, 4);
        assert_eq!(d.confirm_label, "复制筛选项");
        let select = d.report.as_ref().unwrap().select_rect(panel).unwrap();
        assert!(select.right() < filter.x);
        let narrow = d.panel_rect(RectF::new(0., 0., 292., 500.));
        let page = d.report.as_ref().unwrap();
        let compact = page.select_rect(narrow).unwrap();
        assert!(compact.x > narrow.x + 66. && compact.right() < page.filter_rect(narrow).unwrap().x);
        assert_eq!(d.key(0x53, true), None);
        assert_eq!(d.key(0x53, false), Some(DialogHit::ReportSelect));
        assert!(d.press(vp, select.x + 5., y));
        assert_eq!(d.release(vp, x, y), None);
        assert!(d.press(vp, select.x + 5., y));
        assert_eq!(d.release(vp, select.x + 5., y), Some(DialogHit::ReportSelect));
        assert_eq!(d.panel_rect(vp).h, panel.h);
        d.open_conflict("同名", "", true);
        assert_eq!(d.report_filtered(), None);
        assert_eq!(d.key(0x46, false), None);
    }

    #[test]
    fn report_skips_disabled_pages_and_resets_for_conflicts() {
        let mut dialog = LumaDialog::default();
        dialog.open_report("结果", "", vec![], 3, false, true);
        assert_eq!(dialog.key(0x25, false), None);
        assert_eq!(dialog.key(0x27, false), Some(DialogHit::Replace));
        dialog.key(9, false);
        assert_eq!(dialog.key(13, false), Some(DialogHit::Replace));
        let vp = RectF::new(0.,0.,800.,600.);
        let rect = dialog.conflict_buttons(dialog.panel_rect(vp))[0].1;
        assert_eq!(dialog.hit_test(vp, rect.x + 8., rect.y + 8.), DialogHit::Panel);
        dialog.open_retry("重试", "");
        assert!(dialog.report.is_none());
        assert_eq!(dialog.key(13, false), Some(DialogHit::Confirm));
    }

    #[test]
    fn batch_is_optional_and_resets_before_next_prompt() {
        let mut d = LumaDialog::default();
        d.open_conflict("文件", "a", true);
        d.enable_batch_choice(Some(Default::default()));
        assert!(d.confirm_allowed() && !d.acknowledged());
        d.key(0x25, false);
        assert_eq!(d.key(32, false), None);
        assert!(d.acknowledged());
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        d.open_directory_conflict("b");
        d.enable_batch_choice(None);
        assert!(!d.acknowledged() && d.comparison.is_none());
        d.open_backup_review("c", true);
        d.enable_batch_choice(None);
        assert!(!d.batch);
    }

    #[test]
    fn directory_and_recovery_default_to_non_destructive_choices() {
        let mut d = LumaDialog::default();
        d.open_directory_conflict("a");
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        d.key(9, false);
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::Replace));
        d.open_backup_review("b", false);
        assert_eq!(d.key(13, false), Some(DialogHit::Skip));
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
        d.open_guarded("清理", "c", "确认");
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
    }

    #[test]
    fn conflict_skips_unavailable_replace_and_needs_matching_release() {
        let mut d = LumaDialog::default();
        let vp = RectF::new(0., 0., 340., 260.);
        d.open_conflict("同名", "样本", false);
        d.anim.snap(1.);
        let rect = d.conflict_buttons(d.panel_rect(vp))[2].1;
        assert_eq!(d.hit_test(vp, rect.x + 8., rect.y + 8.), DialogHit::Panel);
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::Skip));
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
        d.open_conflict("同名", "样本", true);
        d.press(vp, rect.x + 8., rect.y + 8.);
        assert_eq!(d.release(vp, 0., 0.), None);
        d.press(vp, rect.x + 8., rect.y + 8.);
        assert_eq!(d.release(vp, rect.x + 8., rect.y + 8.), Some(DialogHit::Replace));
        assert_eq!(d.key(27, false), Some(DialogHit::Cancel));
    }

    #[test]
    fn tag_prompt_editing_is_isolated_from_guarded_dialogs() {
        let mut d = LumaDialog::default();
        d.open_prompt("编辑", "", "", "旧名称", "确定");
        d.enable_prompt_editing();
        let field = d.prompt_input.as_mut().unwrap();
        assert_eq!(field.selected_text(), "旧名称");
        field.insert_str("新名称");
        assert_eq!(field.text, "新名称");
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        d.open_guarded("删除", "", "确定");
        assert!(d.prompt_input.is_none());
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
    }

    #[test]
    fn prompt_hit_index_tracks_horizontal_scroll() {
        let mut d = LumaDialog::default();
        let vp = RectF::new(0., 0., 640., 480.);
        d.open_prompt("运行", "", "", "", "运行");
        d.enable_prompt_editing_limit(256);
        d.anim.snap(1.);
        let field = d.prompt_input.as_mut().unwrap();
        field.insert_str(&"a".repeat(80));
        let r = d.input_rect(d.panel_rect(vp));
        let measure = |_: &str, idx: usize| idx as f32 * 10.;
        let left = d.prompt_hit_index(vp, r.x + 12., r.y + 10., measure).unwrap();
        let right = d.prompt_hit_index(vp, r.x + 60., r.y + 10., measure).unwrap();
        assert_eq!(left, 48);
        assert_eq!(right, 52);
        assert!(d.prompt_hit_index(vp, r.x + 12., r.y - 20., measure).is_none());
    }

    #[test]
    fn warning_dialog_grows_for_multi_line_failure_lists() {
        let vp = RectF::new(0., 0., 900., 700.);
        let mut d = LumaDialog::default();
        d.open_warning("失败", "一\n二", "知道了");
        d.anim.snap(1.);
        let two = d.panel_rect(vp);
        assert_eq!(two.h, 172.);
        d.open_warning("失败", "一\n二\n三\n四", "知道了");
        d.anim.snap(1.);
        let four = d.panel_rect(vp);
        assert_eq!(four.h, 216.);
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        assert_eq!(d.key(27, false), Some(DialogHit::Cancel));
    }

    #[test]
    fn guarded_dialog_defaults_to_cancel() {
        let mut d = LumaDialog::default();
        d.open_guarded("关闭", "结束会话", "关闭");
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
        assert_eq!(d.key(9, false), None);
        assert_eq!(d.key(13, true), None);
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        assert_eq!(d.key(27, false), Some(DialogHit::Cancel));
        d.close();
        assert_eq!(d.key(13, false), None);
    }

    #[test]
    fn guarded_acknowledgement_blocks_confirm_until_explicit_toggle() {
        let mut d = LumaDialog::default();
        let vp = RectF::new(0., 0., 630., 320.);
        d.open_guarded_ack("结束关键进程？", "可能导致蓝屏、重启或数据丢失", "我已了解风险", "结束");
        d.anim.snap(1.);
        assert!(d.requires_acknowledgement());
        assert!(!d.acknowledged());
        assert!(!d.confirm_allowed());
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
        assert_eq!(d.key(13, true), None);
        let panel = d.panel_rect(vp);
        let (cancel, confirm) = d.button_rects(panel);
        let ack = d.acknowledgement_rect(panel).unwrap();
        assert_eq!(d.hit_test(vp, confirm.x + 4., confirm.y + 4.), DialogHit::Panel);
        assert_eq!(d.hit_test(vp, ack.x + 4., ack.y + 4.), DialogHit::Acknowledge);
        assert_eq!(d.hit_test(vp, cancel.x + 4., cancel.y + 4.), DialogHit::Cancel);
        assert!(d.press(vp, ack.x + 6., ack.y + 6.));
        assert_eq!(d.release(vp, ack.x + 6., ack.y + 6.), None);
        assert!(d.acknowledged() && d.confirm_allowed());
        assert_eq!(d.hit_test(vp, confirm.x + 4., confirm.y + 4.), DialogHit::Confirm);
        assert_eq!(d.key(13, false), Some(DialogHit::Cancel));
        d.key(9, false);
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        d.toggle_acknowledgement();
        assert!(!d.acknowledged());
        assert_eq!(d.hit_test(vp, confirm.x + 4., confirm.y + 4.), DialogHit::Panel);
        d.toggle_acknowledgement();
        assert!(d.press(vp, confirm.x + 4., confirm.y + 4.));
        assert_eq!(d.release(vp, confirm.x + 4., confirm.y + 4.), Some(DialogHit::Confirm));
    }

    #[test]
    fn dialog_hit_test_identifies_buttons_and_backdrop() {
        let mut dlg = LumaDialog::default();
        dlg.open_danger(
            "删除文件",
            "确定要将选中的 3 个项目移至回收站吗？",
            "移至回收站",
        );
        dlg.anim.snap(1.0);
        let vp = RectF::new(0.0, 0.0, 1280.0, 800.0);
        let panel = dlg.panel_rect(vp);
        let (cancel, confirm) = dlg.button_rects(panel);
        assert_eq!(
            dlg.hit_test(vp, confirm.x + 10.0, confirm.y + 10.0),
            DialogHit::Confirm
        );
        assert_eq!(
            dlg.hit_test(vp, cancel.x + 10.0, cancel.y + 10.0),
            DialogHit::Cancel
        );
        assert_eq!(dlg.hit_test(vp, 10.0, 10.0), DialogHit::Backdrop);
    }

    fn warning() -> LumaDialog {
        let mut d = LumaDialog::default();
        d.open_warning("确认操作", "先检查内容", "继续");
        d.anim.snap(1.);
        d
    }

    #[test]
    fn warning_requires_matching_press_and_release() {
        for vp in [
            RectF::new(23., 17., 280., 184.),
            RectF::new(0., 0., 630., 320.),
            RectF::new(0., 0., 1100., 700.),
        ] {
            let mut d = warning();
            let panel = d.panel_rect(vp);
            let (a, b) = d.button_rects(panel);
            assert!(a.x >= panel.x && a.right() < b.x && b.right() <= panel.right());
            for scale in [1.0f32, 1.25, 1.5, 2.] {
                let snap = |v: f32| (v * scale).round() / scale;
                let (x, y) = (snap(b.x + 44.), snap(b.y + 16.));
                let other = snap(a.x + 44.);
                assert_eq!(d.release(vp, x, y), None);
                assert!(d.press(vp, x, y));
                assert_eq!(d.key(13, false), None);
                assert_eq!(d.release(vp, other, y), None);
                assert!(d.press(vp, x, y));
                d.leave();
                assert_eq!(d.release(vp, -25., -30.), None);
                assert!(d.press(vp, x, y));
                d.cancel_pointer();
                assert_eq!(d.release(vp, x, y), None);
                assert!(d.press(vp, other, y));
                assert_eq!(d.release(vp, other, y), Some(DialogHit::Cancel));
                assert!(d.press(vp, x, y));
                assert_eq!(d.release(vp, x, y), Some(DialogHit::Confirm));
                assert_eq!(d.release(vp, x, y), None);
            }
        }
    }

    #[test]
    fn warning_backdrop_and_keyboard_cannot_repeat_submission() {
        let vp = RectF::new(0., 0., 630., 320.);
        let mut d = warning();
        assert!(d.press(vp, 10., 10.));
        assert_eq!(d.release(vp, 10., 10.), Some(DialogHit::Cancel));
        assert!(!d.press(vp, 315., 160.));
        assert_eq!(d.release(vp, 315., 160.), None);
        assert_eq!(d.key(32, false), None);
        assert_eq!(d.key(13, true), None);
        assert_eq!(d.key(27, false), Some(DialogHit::Cancel));
        assert_eq!(d.key(13, false), Some(DialogHit::Confirm));
        d.close();
        assert_eq!(d.key(13, false), None);
        assert!(!d.press(vp, 315., 160.));
    }

    #[test]
    fn warning_hover_press_and_exit_settle() {
        let vp = RectF::new(0., 0., 630., 320.);
        let mut d = warning();
        let (_, r) = d.button_rects(d.panel_rect(vp));
        d.pointer_move(vp, r.x + 20., r.y + 12.);
        d.step(0.016);
        let hot = |d: &LumaDialog| {
            d.interaction
                .as_ref()
                .unwrap()
                .hot
                .hover_amount(DialogHit::Confirm)
        };
        assert!(hot(&d) > 0.);
        if effective_motion_level() > 0 {
            assert!(hot(&d) < 1.);
        }
        assert!(d.press(vp, r.x + 20., r.y + 12.));
        d.step(0.016);
        assert!(
            d.interaction
                .as_ref()
                .unwrap()
                .hot
                .press_amount(DialogHit::Confirm)
                > 0.
        );
        d.pointer_move(vp, 5., 5.);
        for _ in 0..180 {
            d.step(0.016);
        }
        assert_eq!(hot(&d), 0.);
        assert!(!d.is_animating());
        d.close();
        for _ in 0..180 {
            d.step(0.016);
        }
        assert!(!d.is_visible() && !d.step(0.016));
    }
}

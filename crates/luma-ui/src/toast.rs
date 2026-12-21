//! Stacking Notification Toast Queue (`luma-ui::toast`) —
//! Shared ephemeral notification stack for `shell-host` system alerts,
//! `luma-files` copy/delete undo toasts, and `luma-ui-studio`.

use crate::motion::SpringValue;
#[cfg(windows)]
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;
#[cfg(windows)]
use crate::widgets::{ButtonTone, TextStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastHitKind {
    Body,
    Action,
    Close,
}

#[derive(Debug, Clone, Copy)]
pub struct ToastHit {
    pub id: u64,
    pub kind: ToastHitKind,
}

pub struct LumaToast {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub tone: ToastTone,
    pub action_label: Option<String>,
    pub duration_sec: f32,
    pub elapsed_sec: f32,
    pub dismissing: bool,
    pub anim: SpringValue,
    pub y_offset: SpringValue,
}

pub struct LumaToastStack {
    pub items: Vec<LumaToast>,
    next_id: u64,
    pub max_visible: usize,
}

impl Default for LumaToastStack {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
            max_visible: 4,
        }
    }
}

impl LumaToastStack {
    pub fn push(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        tone: ToastTone,
        action_label: Option<&str>,
        duration_sec: f32,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut anim = SpringValue::snappy(0.0);
        anim.set_target(1.0);
        let y_offset = SpringValue::snappy(0.0);
        self.items.push(LumaToast {
            id,
            title: title.into(),
            body: body.into(),
            tone,
            action_label: action_label.map(|s| s.to_string()),
            duration_sec: duration_sec.max(1.5),
            elapsed_sec: 0.0,
            dismissing: false,
            anim,
            y_offset,
        });
        while self.items.len() > self.max_visible {
            self.items.remove(0);
        }
        id
    }

    pub fn find(&self, id: u64) -> Option<&LumaToast> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn dismiss(&mut self, id: u64) {
        if let Some(t) = self.items.iter_mut().find(|i| i.id == id) {
            t.dismissing = true;
            t.anim.set_target(0.0);
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        let mut active = false;
        let count = self.items.len();
        for (idx, item) in self.items.iter_mut().enumerate() {
            // Newest toast sits at bottom (slot 0), older toasts stack upward
            let slot_from_bottom = (count - 1 - idx) as f32;
            item.y_offset.set_target(slot_from_bottom * 78.0);
            if item.y_offset.step(dt) {
                active = true;
            }
            if !item.dismissing {
                item.elapsed_sec += dt;
                if item.elapsed_sec >= item.duration_sec {
                    item.dismissing = true;
                    item.anim.set_target(0.0);
                }
                active = true;
            }
            if item.anim.step(dt) {
                active = true;
            }
        }
        self.items.retain(|i| !i.dismissing || i.anim.value > 0.02);
        active || !self.items.is_empty()
    }

    pub fn item_rect(&self, viewport: RectF, item: &LumaToast) -> RectF {
        let w = 324.0_f32.min((viewport.w - 32.0).max(220.0));
        let h = 68.0;
        let t = item.anim.value.clamp(0.0, 1.0);
        let slide_x = (1.0 - t) * 42.0;
        let x = viewport.right() - w - 18.0 + slide_x;
        let y = viewport.bottom() - h - 18.0 - item.y_offset.value;
        RectF::new(x, y, w, h)
    }

    pub fn close_rect(card: RectF) -> RectF {
        RectF::new(card.right() - 28.0, card.y + 8.0, 20.0, 20.0)
    }

    pub fn action_rect(card: RectF) -> RectF {
        RectF::new(card.right() - 86.0, card.y + 34.0, 56.0, 24.0)
    }

    pub fn hit_test(&self, viewport: RectF, px: f32, py: f32) -> Option<ToastHit> {
        for item in self.items.iter().rev() {
            let card = self.item_rect(viewport, item);
            if !card.contains(px, py) {
                continue;
            }
            if Self::close_rect(card).contains(px, py) {
                return Some(ToastHit {
                    id: item.id,
                    kind: ToastHitKind::Close,
                });
            }
            if item.action_label.is_some() && Self::action_rect(card).contains(px, py) {
                return Some(ToastHit {
                    id: item.id,
                    kind: ToastHitKind::Action,
                });
            }
            return Some(ToastHit {
                id: item.id,
                kind: ToastHitKind::Body,
            });
        }
        None
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    /// Renders all active `LumaToastStack` notifications in the bottom-right corner.
    pub fn draw_toast_stack(
        &self,
        viewport: RectF,
        stack: &LumaToastStack,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
    ) {
        for item in &stack.items {
            let t = item.anim.value.clamp(0.0, 1.0);
            if t <= 0.01 {
                continue;
            }
            let card = stack.item_rect(viewport, item);
            let accent = match item.tone {
                ToastTone::Info => palette.accent,
                ToastTone::Success => palette.success,
                ToastTone::Warning => palette.warning,
                ToastTone::Error => palette.danger,
            };

            // Shadow + surface
            self.fill_rounded(
                RectF::new(card.x + 2.0, card.y + 6.0, card.w, card.h),
                12.0,
                Rgba::new(0.0, 0.0, 0.0, 0.30 * t),
            );
            let card_hov = cursor.map(|(x, y)| card.contains(x, y)).unwrap_or(false);
            let bg = if card_hov { palette.card_hover } else { palette.card_bg };
            let bd = if card_hov { accent.with_alpha(0.65) } else { palette.card_border };
            self.fill_rounded(card, 12.0, bg.mul_alpha(0.96 * t));
            self.stroke_rounded(card, 12.0, 1.0, bd.mul_alpha(0.95 * t));
            self.draw_proximity_reveal(card, 12.0, palette, t, false);

            // Left tone indicator bar
            let bar = RectF::new(card.x + 6.0, card.y + 10.0, 3.5, card.h - 20.0);
            self.fill_rounded(bar, 2.0, accent.mul_alpha(t));

            // Title & body
            let right_reserve = if item.action_label.is_some() { 94.0 } else { 36.0 };
            self.draw_text(
                &item.title,
                RectF::new(card.x + 18.0, card.y + 10.0, card.w - 48.0, 20.0),
                TextStyle::BodyBold,
                palette.text_primary.mul_alpha(t),
            );
            self.draw_text(
                &item.body,
                RectF::new(card.x + 18.0, card.y + 32.0, card.w - right_reserve - 18.0, 20.0),
                TextStyle::Caption,
                palette.text_secondary.mul_alpha(t),
            );

            // Optional action button
            if let Some(lbl) = &item.action_label {
                let ar = LumaToastStack::action_rect(card);
                let hov = cursor.map(|(x, y)| ar.contains(x, y)).unwrap_or(false);
                self.draw_button_rounded(
                    ar,
                    6.0,
                    lbl,
                    ButtonTone::Tinted,
                    palette,
                    if hov { 1.0 } else { 0.0 },
                    0.0,
                    t,
                );
            }

            // Close button
            let cr = LumaToastStack::close_rect(card);
            let c_hov = cursor.map(|(x, y)| cr.contains(x, y)).unwrap_or(false);
            if c_hov {
                self.fill_rounded(cr, 5.0, palette.card_hover.mul_alpha(0.8 * t));
            }
            self.draw_close_icon(
                cr.x + cr.w * 0.5,
                cr.y + cr.h * 0.5,
                3.8,
                palette.text_secondary.mul_alpha(t),
            );

            // Countdown progress bar at bottom
            let remain = (1.0 - item.elapsed_sec / item.duration_sec).clamp(0.0, 1.0);
            let prog_w = (card.w - 20.0) * remain;
            if prog_w > 1.0 {
                self.fill_rounded(
                    RectF::new(card.x + 10.0, card.bottom() - 4.0, prog_w, 2.5),
                    1.2,
                    accent.mul_alpha(0.75 * t),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_stack_pushes_and_auto_dismisses() {
        let mut stack = LumaToastStack::default();
        let id = stack.push("已复制文件", "3 个项目已复制到剪贴板", ToastTone::Success, Some("撤销"), 2.0);
        assert_eq!(stack.items.len(), 1);
        for _ in 0..10 {
            stack.step(0.05);
        }
        assert_eq!(stack.items[0].id, id);
        for _ in 0..80 {
            stack.step(0.05);
        }
        assert!(stack.items.is_empty());
    }
}

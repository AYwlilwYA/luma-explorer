//! 开始菜单电源与会话操作。布局、动画和命中共用同一份几何。
use super::{RectF, StartMenu2Hit, StartMenuFrame};

/// Ordered power/session actions shown in the Start Menu Power flyout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Sleep,
    Hibernate,
    Lock,
    Restart,
    Shutdown,
    RestartExplorer,
    SafeExit,
}

/// Returns the Start Menu Power flyout action list based on live Windows hibernate capability.
pub fn actions(show_hibernate: bool) -> Vec<PowerAction> {
    if show_hibernate {
        vec![
            PowerAction::Sleep,
            PowerAction::Hibernate,
            PowerAction::Lock,
            PowerAction::Restart,
            PowerAction::Shutdown,
            PowerAction::RestartExplorer,
            PowerAction::SafeExit,
        ]
    } else {
        vec![
            PowerAction::Sleep,
            PowerAction::Lock,
            PowerAction::Restart,
            PowerAction::Shutdown,
            PowerAction::RestartExplorer,
            PowerAction::SafeExit,
        ]
    }
}

pub struct PowerLayout {
    pub panel: RectF,
    pub rows: Vec<(PowerAction, RectF)>,
    button: RectF,
}

impl PowerLayout {
    pub fn new(button: RectF, hibernate: bool, progress: f32) -> Self {
        let items = actions(hibernate);
        let t = progress.clamp(0., 1.);
        let pad = super::super::COMMAND_PAD;
        let step = super::super::COMMAND_HEIGHT + super::super::COMMAND_GAP;
        let h = 2. * pad + items.len() as f32 * step - super::super::COMMAND_GAP + 16.;
        let width = 208.;
        let sx = 0.84 + 0.16 * t;
        let sy = 0.74 + 0.26 * t;
        let panel = RectF::new(
            button.right() + 9. * t,
            button.bottom() - 10. - h * sy,
            width * sx,
            h * sy,
        );
        let mut y = pad;
        let rows = items
            .into_iter()
            .map(|item| {
                if item.separator() {
                    y += 8.;
                }
                let r = RectF::new(
                    panel.x + pad,
                    panel.y + y * sy,
                    panel.w - 2. * pad,
                    super::super::COMMAND_HEIGHT * sy,
                );
                y += step;
                (item, r)
            })
            .collect();
        Self {
            panel,
            rows,
            button,
        }
    }

    fn bind(&self, frame: &mut StartMenuFrame, active: bool) {
        frame.begin_power();
        frame.push(StartMenu2Hit::RailAction(4), self.button, 9.);
        if active {
            for (i, (_, rect)) in self.rows.iter().enumerate() {
                frame.push(StartMenu2Hit::PowerAction(i), *rect, 7.);
            }
        }
    }
}

impl PowerAction {
    fn separator(self) -> bool {
        matches!(self, Self::Restart | Self::RestartExplorer)
    }

    pub fn needs_confirm(self) -> bool {
        matches!(self, Self::Restart | Self::Shutdown | Self::SafeExit)
    }

    #[cfg(windows)]
    fn label(self, armed: bool) -> &'static str {
        match self {
            Self::Sleep => "睡眠",
            Self::Hibernate => "休眠",
            Self::Lock => "锁定",
            Self::Restart => {
                if armed {
                    "再次确认重启"
                } else {
                    "重启"
                }
            }
            Self::Shutdown => {
                if armed {
                    "再次确认关机"
                } else {
                    "关机"
                }
            }
            Self::RestartExplorer => "重启资源管理器",
            Self::SafeExit => {
                if armed {
                    "再次确认安全退出"
                } else {
                    "安全退出壳层"
                }
            }
        }
    }
}

#[cfg(windows)]
fn symbol(c: &crate::LumaCanvas, action: PowerAction, x: f32, y: f32, ink: crate::Rgba) {
    use crate::LumaIcon;
    use std::f32::consts::PI;
    let line = |a: f32, b: f32, z: f32, d: f32| c.draw_line(x + a, y + b, x + z, y + d, 1.4, ink);
    let icon = |i| c.draw_flat_symbol(RectF::new(x - 9., y - 9., 18., 18.), i, ink);
    match action {
        PowerAction::Sleep => icon(LumaIcon::FocusMoon),
        PowerAction::Hibernate => {
            for (a, b, r) in [(-6., -1., 6.), (1., -6., 5.)] {
                line(a, b, a + r, b);
                line(a + r, b, a, b + r);
                line(a, b + r, a + r, b + r);
            }
        }
        PowerAction::Lock => icon(LumaIcon::ScreenLock),
        PowerAction::Restart => icon(LumaIcon::Refresh),
        PowerAction::Shutdown => {
            crate::icons::d2d::draw_arc(c, x, y + 0.5, 6.4, -0.30 * PI, 1.30 * PI, 1.45, ink);
            line(0., -8., 0., 0.);
        }
        PowerAction::RestartExplorer => icon(LumaIcon::Folder),
        PowerAction::SafeExit => {
            line(-1., -6., -7., -6.);
            line(-7., -6., -7., 6.);
            line(-7., 6., -1., 6.);
            line(-3., 0., 7., 0.);
            line(3., -4., 7., 0.);
            line(3., 4., 7., 0.);
        }
    }
}

#[cfg(windows)]
impl super::StartPane {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_power(
        &self,
        c: &crate::LumaCanvas,
        p: &crate::LumaPalette,
        frame: &mut StartMenuFrame,
        button: RectF,
        hibernate: bool,
        progress: f32,
        parent_alpha: f32,
        armed: Option<usize>,
    ) {
        let t = progress.clamp(0., 1.);
        let a = parent_alpha * t;
        let layout = PowerLayout::new(button, hibernate, t);
        layout.bind(frame, t >= 0.92);
        let tokens = super::super::LumaMenuVisualTokens::from_palette(p);
        c.draw_command_shadow(layout.panel, tokens.corner_radius, p, a);
        c.draw_command_surface(layout.panel, &tokens, a);
        c.draw_row_reveal(layout.panel, tokens.corner_radius, p, a, false);
        for (i, &(action, r)) in layout.rows.iter().enumerate() {
            let hit = StartMenu2Hit::PowerAction(i);
            let hover = self.deck.hover_amount(hit);
            let press = self.deck.press_amount(hit);
            let confirm = armed == Some(i);
            if action.separator() {
                c.fill_rect(
                    RectF::new(r.x + 7., r.y - 6., r.w - 14., 1.),
                    tokens.text_primary.with_alpha(0.075 * a),
                );
            }
            c.draw_command_highlight(
                r,
                &tokens,
                a * if confirm { 1. } else { hover },
                press,
                confirm,
            );
            self.draw_ink(c, hit, r, p, a);
            let cy = r.y + 0.5 * r.h;
            let ink = if confirm {
                tokens.danger
            } else {
                tokens.text_primary
            };
            symbol(
                c,
                action,
                r.x + 21.,
                cy,
                if confirm { ink } else { tokens.text_secondary }.mul_alpha(a),
            );
            let label = RectF::new(r.x + 42., r.y, r.w - 50., r.h);
            c.draw_text_vcenter(
                action.label(confirm),
                label,
                crate::TextStyle::Body,
                ink.mul_alpha(a),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hibernation_does_not_shift_confirmation_to_another_action() {
        for enabled in [false, true] {
            let list = actions(enabled);
            let guarded: Vec<_> = list.into_iter().filter(|a| a.needs_confirm()).collect();
            assert_eq!(
                guarded,
                [
                    PowerAction::Restart,
                    PowerAction::Shutdown,
                    PowerAction::SafeExit
                ]
            );
        }
    }

    #[test]
    fn anchor_groups_and_modal_hit_areas_follow_power_motion() {
        let rail = RectF::new(6., 578., 40., 36.);
        for hibernate in [false, true] {
            let mut frame = StartMenuFrame::new(808., 624., 0.);
            let mid = PowerLayout::new(rail, hibernate, 0.5);
            mid.bind(&mut frame, false);
            assert_eq!(
                frame.hit(115., mid.rows[0].1.y + 12., true, false),
                StartMenu2Hit::None
            );
            let menu = PowerLayout::new(rail, hibernate, 1.);
            menu.bind(&mut frame, true);
            assert!(menu.panel.x > rail.right() && menu.panel.bottom() + 18. <= 624.);
            assert!((mid.panel.bottom() - menu.panel.bottom()).abs() < 0.001);
            assert!(mid.panel.y > menu.panel.y);
            assert_eq!(
                frame.hit(20., 590., true, false),
                StartMenu2Hit::RailAction(4)
            );
            for (i, (kind, r)) in menu.rows.iter().enumerate() {
                let middle = r.y + r.h * 0.5;
                assert_eq!(
                    frame.hit(r.x + 20., middle, true, false),
                    StartMenu2Hit::PowerAction(i)
                );
                assert_eq!(
                    frame.hit(r.x + 20., middle, false, false),
                    StartMenu2Hit::None
                );
                if kind.separator() {
                    assert_eq!(
                        frame.hit(r.x + 20., r.y - 6., true, false),
                        StartMenu2Hit::None
                    );
                }
            }
        }
    }
}

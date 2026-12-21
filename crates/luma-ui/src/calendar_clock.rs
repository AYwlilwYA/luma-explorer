//! Unified Date Picker / Calendar (`LumaCalendar`) & Live Clock (`LumaClock`) controls
//! (`luma-ui::calendar_clock`) — Single Source of Truth shared by `shell-host` (status bar
//! clock/calendar flyout), `luma-settings`, and `luma-ui-studio`.
//!
//! Features:
//! - Interactive month grid with accurate leap-year / weekday math (Monday-first)
//! - Prev/Next month buttons (`‹` / `›`), clickable day selection, and "今天" reset button
//! - Live Analog + Digital Clock face with crisp Direct2D1 hour/minute/second hands and tick marks

use crate::motion::SpringValue;
use crate::widgets::RectF;

/// Returns whether `year` is a Gregorian leap year.
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Returns the number of days in `(year, month)` (`month` in `1..=12`).
pub const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(year) { 29 } else { 28 },
        _ => 30,
    }
}

/// Returns weekday index (`0 = Monday .. 6 = Sunday`) for `(year, month, day)` via Sakamoto's algorithm.
pub const fn weekday_monday_zero(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(month.saturating_sub(1) as usize) % 12] + day as i32)
        .rem_euclid(7) as u32;
    (sun0 + 6) % 7
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarHitKind {
    PrevMonth,
    NextMonth,
    JumpToday,
    SelectDay(u32),
}

#[derive(Debug, Clone, Copy)]
pub struct CalendarHit {
    pub rect: RectF,
    pub kind: CalendarHitKind,
}

/// Stateful interactive Date Picker / Calendar control.
#[derive(Debug, Clone)]
pub struct LumaCalendar {
    pub view_year: i32,
    pub view_month: u32,
    pub selected_year: i32,
    pub selected_month: u32,
    pub selected_day: u32,
    pub today_year: i32,
    pub today_month: u32,
    pub today_day: u32,
    pub sel_col: SpringValue,
    pub sel_row: SpringValue,
    pub sel_alpha: SpringValue,
}

impl Default for LumaCalendar {
    fn default() -> Self {
        Self::new(2026, 12, 11)
    }
}

impl LumaCalendar {
    pub fn new(year: i32, month: u32, day: u32) -> Self {
        let first_wd = weekday_monday_zero(year, month, 1);
        let slot = first_wd + day.saturating_sub(1);
        let col = (slot % 7) as f32;
        let row = (slot / 7) as f32;
        Self {
            view_year: year,
            view_month: month,
            selected_year: year,
            selected_month: month,
            selected_day: day,
            today_year: year,
            today_month: month,
            today_day: day,
            sel_col: SpringValue::snappy(col),
            sel_row: SpringValue::snappy(row),
            sel_alpha: SpringValue::snappy(1.0),
        }
    }

    fn sync_selection_springs(&mut self) {
        if self.view_year == self.selected_year && self.view_month == self.selected_month {
            let first_wd = weekday_monday_zero(self.view_year, self.view_month, 1);
            let slot = first_wd + self.selected_day.saturating_sub(1);
            self.sel_col.set_target((slot % 7) as f32);
            self.sel_row.set_target((slot / 7) as f32);
            self.sel_alpha.set_target(1.0);
        } else {
            self.sel_alpha.set_target(0.0);
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let a = self.sel_col.step(dt);
        let b = self.sel_row.step(dt);
        let c = self.sel_alpha.step(dt);
        a || b || c
    }

    pub fn is_animating(&self) -> bool {
        !self.sel_col.is_settled() || !self.sel_row.is_settled() || !self.sel_alpha.is_settled()
    }

    pub fn prev_month(&mut self) {
        if self.view_month <= 1 {
            self.view_month = 12;
            self.view_year -= 1;
        } else {
            self.view_month -= 1;
        }
        self.sync_selection_springs();
    }

    pub fn next_month(&mut self) {
        if self.view_month >= 12 {
            self.view_month = 1;
            self.view_year += 1;
        } else {
            self.view_month += 1;
        }
        self.sync_selection_springs();
    }

    pub fn jump_today(&mut self) {
        self.view_year = self.today_year;
        self.view_month = self.today_month;
        self.selected_year = self.today_year;
        self.selected_month = self.today_month;
        self.selected_day = self.today_day;
        self.sync_selection_springs();
    }

    pub fn select_day(&mut self, day: u32) {
        let max_d = days_in_month(self.view_year, self.view_month);
        self.selected_year = self.view_year;
        self.selected_month = self.view_month;
        self.selected_day = day.clamp(1, max_d);
        self.sync_selection_springs();
    }

    pub fn formatted_selected(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.selected_year, self.selected_month, self.selected_day)
    }
}

/// Time snapshot for rendering `LumaClock`.
#[derive(Debug, Clone, Copy)]
pub struct LumaClockTime {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Default for LumaClockTime {
    fn default() -> Self {
        Self { hour: 0, minute: 53, second: 50 }
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{
        CalendarHit, CalendarHitKind, LumaCalendar, LumaClockTime, days_in_month,
        weekday_monday_zero,
    };
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::d2d::LumaCanvas;
    use crate::widgets::{RectF, TextStyle};

    impl LumaCanvas {
        /// Draws the interactive `LumaCalendar` date picker inside `rect` and returns clickable hits.
        pub fn draw_calendar(
            &self,
            cal: &LumaCalendar,
            rect: RectF,
            corner_radius: f32,
            palette: &LumaPalette,
            cursor: Option<(f32, f32)>,
            alpha: f32,
        ) -> Vec<CalendarHit> {
            let mut hits = Vec::new();
            self.fill_rounded(rect, corner_radius, palette.pill_bg.mul_alpha(0.65 * alpha));
            self.stroke_rounded(rect, corner_radius, 1.0, palette.card_border.mul_alpha(alpha));

            // Header: Month/Year + Today + Prev/Next arrows
            let title = format!("{}年 {:02}月", cal.view_year, cal.view_month);
            self.draw_text(
                &title,
                RectF::new(rect.x + 12.0, rect.y + 8.0, 120.0, 22.0),
                TextStyle::BodyBold,
                palette.text_primary.mul_alpha(alpha),
            );

            let today_r = RectF::new(rect.right() - 104.0, rect.y + 7.0, 42.0, 22.0);
            let prev_r = RectF::new(rect.right() - 56.0, rect.y + 7.0, 22.0, 22.0);
            let next_r = RectF::new(rect.right() - 30.0, rect.y + 7.0, 22.0, 22.0);
            for (r, lbl, kind) in [
                (today_r, "今天", CalendarHitKind::JumpToday),
                (prev_r, "‹", CalendarHitKind::PrevMonth),
                (next_r, "›", CalendarHitKind::NextMonth),
            ] {
                let hov = cursor.map(|(mx, my)| r.contains(mx, my)).unwrap_or(false);
                self.fill_rounded(r, 6.0, if hov { palette.card_hover } else { palette.card_bg }.mul_alpha(alpha));
                self.draw_proximity_reveal(r, 6.0, palette, alpha, false);
                self.draw_text_centered(lbl, r, TextStyle::Caption, palette.text_primary.mul_alpha(alpha));
                hits.push(CalendarHit { rect: r, kind });
            }

            // Weekday row
            let grid_x = rect.x + 10.0;
            let grid_w = (rect.w - 20.0).max(140.0);
            let cell_w = grid_w / 7.0;
            let wk_y = rect.y + 36.0;
            for (i, wk) in ["一", "二", "三", "四", "五", "六", "日"].into_iter().enumerate() {
                self.draw_text_centered(
                    wk,
                    RectF::new(grid_x + i as f32 * cell_w, wk_y, cell_w, 18.0),
                    TextStyle::Caption,
                    palette.text_muted.mul_alpha(alpha),
                );
            }

            // Day cells
            let first_wd = weekday_monday_zero(cal.view_year, cal.view_month, 1) as usize;
            let total_days = days_in_month(cal.view_year, cal.view_month);
            let cell_h = ((rect.h - 64.0) / 6.0).clamp(22.0, 28.0);
            let days_y = wk_y + 20.0;

            // Smooth spring-gliding blue selection pill with soft luminous glow
            let sa = cal.sel_alpha.value.clamp(0.0, 1.0);
            if sa > 0.02 {
                let gx = grid_x + cal.sel_col.value * cell_w + 2.0;
                let gy = days_y + cal.sel_row.value * cell_h + 1.0;
                let pr = RectF::new(gx, gy, (cell_w - 4.0).max(16.0), (cell_h - 2.0).max(18.0));
                self.fill_rounded(pr.inset(-2.0, -2.0), 8.0, palette.accent.mul_alpha(0.24 * sa * alpha));
                self.fill_rounded(pr, 6.0, palette.accent.mul_alpha(0.94 * sa * alpha));
                self.fill_rect(
                    RectF::new(pr.x + 5.0, pr.y + 0.8, (pr.w - 10.0).max(0.0), 1.0),
                    Rgba::new(1.0, 1.0, 1.0, 0.34 * sa * alpha),
                );
            }

            for d in 1..=total_days {
                let slot = first_wd + (d as usize - 1);
                let col = slot % 7;
                let row = slot / 7;
                let cr = RectF::new(
                    grid_x + col as f32 * cell_w + 2.0,
                    days_y + row as f32 * cell_h + 1.0,
                    (cell_w - 4.0).max(16.0),
                    (cell_h - 2.0).max(18.0),
                );
                let is_sel = cal.view_year == cal.selected_year
                    && cal.view_month == cal.selected_month
                    && d == cal.selected_day;
                let is_today = cal.view_year == cal.today_year
                    && cal.view_month == cal.today_month
                    && d == cal.today_day;
                let hov = cursor.map(|(mx, my)| cr.contains(mx, my)).unwrap_or(false);

                if !is_sel && hov {
                    self.fill_rounded(cr, 6.0, palette.card_hover.mul_alpha(alpha));
                } else if !is_sel && is_today {
                    self.stroke_rounded(cr, 6.0, 1.2, palette.accent.with_alpha(0.8 * alpha));
                }

                let fg = if is_sel {
                    palette.text_on_accent
                } else if is_today {
                    palette.accent
                } else {
                    palette.text_primary
                };
                self.draw_text_centered(&d.to_string(), cr, TextStyle::Caption, fg.mul_alpha(alpha));
                hits.push(CalendarHit { rect: cr, kind: CalendarHitKind::SelectDay(d) });
            }

            hits
        }

        /// Draws the live Analog + Digital `LumaClock` widget inside `rect`.
        pub fn draw_clock_widget(
            &self,
            time: LumaClockTime,
            date_label: &str,
            rect: RectF,
            corner_radius: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            self.fill_rounded(rect, corner_radius, palette.pill_bg.mul_alpha(0.65 * alpha));
            self.stroke_rounded(rect, corner_radius, 1.0, palette.card_border.mul_alpha(alpha));
            self.draw_proximity_reveal(rect, corner_radius, palette, alpha, false);

            // Analog dial on left
            let dial_r = ((rect.h * 0.38).min(rect.w * 0.22)).clamp(28.0, 52.0);
            let cx = rect.x + dial_r + 22.0;
            let cy = rect.y + rect.h * 0.5;
            let dial_rect = RectF::new(cx - dial_r, cy - dial_r, dial_r * 2.0, dial_r * 2.0);
            self.fill_rounded(dial_rect, dial_r, palette.card_bg.mul_alpha(alpha));
            self.stroke_rounded(dial_rect, dial_r, 1.4, palette.card_border_hover.mul_alpha(alpha));

            // 12 hour tick marks
            for i in 0..12 {
                let ang = (i as f32) * (std::f32::consts::TAU / 12.0) - std::f32::consts::FRAC_PI_2;
                let inner = dial_r - if i % 3 == 0 { 7.5 } else { 4.5 };
                let outer = dial_r - 2.0;
                self.draw_line(
                    cx + ang.cos() * inner,
                    cy + ang.sin() * inner,
                    cx + ang.cos() * outer,
                    cy + ang.sin() * outer,
                    if i % 3 == 0 { 1.6 } else { 1.0 },
                    palette.text_muted.mul_alpha(alpha * if i % 3 == 0 { 0.9 } else { 0.55 }),
                );
            }

            // Hour, Minute, Second hands
            let sec_f = time.second as f32;
            let min_f = time.minute as f32 + sec_f / 60.0;
            let hr_f = (time.hour % 12) as f32 + min_f / 60.0;
            let hr_ang = hr_f * (std::f32::consts::TAU / 12.0) - std::f32::consts::FRAC_PI_2;
            let min_ang = min_f * (std::f32::consts::TAU / 60.0) - std::f32::consts::FRAC_PI_2;
            let sec_ang = sec_f * (std::f32::consts::TAU / 60.0) - std::f32::consts::FRAC_PI_2;

            self.draw_line(cx, cy, cx + hr_ang.cos() * dial_r * 0.50, cy + hr_ang.sin() * dial_r * 0.50, 2.6, palette.text_primary.mul_alpha(alpha));
            self.draw_line(cx, cy, cx + min_ang.cos() * dial_r * 0.72, cy + min_ang.sin() * dial_r * 0.72, 1.9, palette.text_primary.mul_alpha(alpha * 0.92));
            self.draw_line(cx, cy, cx + sec_ang.cos() * dial_r * 0.80, cy + sec_ang.sin() * dial_r * 0.80, 1.2, palette.accent.mul_alpha(alpha));
            self.fill_rounded(RectF::new(cx - 3.0, cy - 3.0, 6.0, 6.0), 3.0, palette.accent.mul_alpha(alpha));

            // Digital readout on right
            let tx = cx + dial_r + 20.0;
            let tw = (rect.right() - tx - 12.0).max(80.0);
            let time_str = format!("{:02}:{:02}:{:02}", time.hour % 24, time.minute % 60, time.second % 60);
            self.draw_text(&time_str, RectF::new(tx, cy - 26.0, tw, 28.0), TextStyle::Title, palette.text_primary.mul_alpha(alpha));
            self.draw_text(date_label, RectF::new(tx, cy + 6.0, tw, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(alpha));
            self.draw_text("LumaClock · 实时本地时钟", RectF::new(tx, cy + 26.0, tw, 16.0), TextStyle::Badge, Rgba::new(palette.accent.r, palette.accent.g, palette.accent.b, 0.85 * alpha));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_month_navigation_and_leap_year_math() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        let mut cal = LumaCalendar::new(2026, 12, 11);
        cal.next_month();
        assert_eq!((cal.view_year, cal.view_month), (2027, 1));
        cal.prev_month();
        assert_eq!((cal.view_year, cal.view_month), (2026, 12));
        cal.select_day(25);
        assert_eq!(cal.formatted_selected(), "2026-12-25");
        cal.jump_today();
        assert_eq!(cal.formatted_selected(), "2026-12-11");
    }
}

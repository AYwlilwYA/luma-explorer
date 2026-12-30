//! Real-Time Telemetry Sparkline & Performance Charts (`luma-ui::chart`) —
//! Shared GPU-drawn real-time curve widget for `luma-taskmgr` (CPU/RAM/Disk/Network/GPU),
//! `luma-files` (transfer speed curve), and `luma-ui-studio`.

use crate::theme::Rgba;
#[cfg(windows)]
use crate::theme::LumaPalette;
#[cfg(windows)]
use crate::widgets::{RectF, TextStyle};

#[derive(Debug, Clone)]
pub struct LumaSparkline {
    pub title: String,
    pub subtitle: Option<String>,
    pub unit: String,
    pub samples: Vec<f32>,
    pub secondary_samples: Option<Vec<f32>>,
    pub max_samples: usize,
    pub min_val: f32,
    pub max_val: f32,
    pub accent_override: Option<Rgba>,
    pub secondary_accent: Option<Rgba>,
    pub title_dropdown: bool,
}

impl LumaSparkline {
    pub fn new(
        title: impl Into<String>,
        unit: impl Into<String>,
        max_samples: usize,
        min_val: f32,
        max_val: f32,
    ) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            unit: unit.into(),
            samples: Vec::with_capacity(max_samples),
            secondary_samples: None,
            max_samples: max_samples.max(8),
            min_val,
            max_val: max_val.max(min_val + 1.0),
            accent_override: None,
            secondary_accent: None,
            title_dropdown: false,
        }
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn with_accent(mut self, color: Rgba) -> Self {
        self.accent_override = Some(color);
        self
    }

    pub fn with_secondary_curve(mut self, color: Rgba) -> Self {
        self.secondary_samples = Some(Vec::with_capacity(self.max_samples));
        self.secondary_accent = Some(color);
        self
    }

    pub fn with_title_dropdown(mut self, enabled: bool) -> Self {
        self.title_dropdown = enabled;
        self
    }

    // 缺测时切断曲线，避免把缺口当作零值或连接到旧样本。
    pub fn push_optional(&mut self, value: Option<f32>) {
        if let Some(v) = value.filter(|v| v.is_finite()) {
            self.push_sample(v);
        } else {
            self.samples.clear();
            if let Some(other) = self.secondary_samples.as_mut() {
                other.clear();
            }
        }
    }

    pub fn format_reading(&self, value: f32) -> String {
        match self.unit.as_str() {
            "GB" if value > 0. && value < 1. / 1024. => "<1 MB".into(),
            "GB" if value < 1. => format!("{:.0} MB", value * 1024.),
            "GB" => format!("{value:.2} GB"),
            "%" if value > 0. && value < 0.1 => "<0.1 %".into(),
            "%" if value > 0. && value < 1. => format!("{value:.1} %"),
            _ => format!("{value:.0} {}", self.unit),
        }
    }

    pub fn push_sample(&mut self, value: f32) {
        self.samples.push(value.clamp(self.min_val, self.max_val));
        if self.samples.len() > self.max_samples {
            self.samples.remove(0);
        }
    }

    pub fn push_dual_sample(&mut self, primary: f32, secondary: f32) {
        self.push_sample(primary);
        let sec = self
            .secondary_samples
            .get_or_insert_with(|| Vec::with_capacity(self.max_samples));
        sec.push(secondary.clamp(self.min_val, self.max_val));
        if sec.len() > self.max_samples {
            sec.remove(0);
        }
    }

    pub fn latest(&self) -> f32 {
        self.samples.last().copied().unwrap_or(self.min_val)
    }

    pub fn latest_secondary(&self) -> Option<f32> {
        self.secondary_samples.as_ref().and_then(|v| v.last().copied())
    }

    pub fn peak(&self) -> f32 {
        self.samples
            .iter()
            .copied()
            .fold(self.min_val, f32::max)
    }

    pub fn sample_cpu_demo() -> Self {
        let mut s = Self::new("CPU 利用率", "%", 48, 0.0, 100.0);
        let seed = [
            22.0, 26.0, 24.0, 31.0, 38.0, 35.0, 42.0, 47.0, 41.0, 36.0, 29.0, 33.0,
            45.0, 52.0, 49.0, 44.0, 39.0, 37.0, 43.0, 56.0, 61.0, 54.0, 48.0, 41.0,
            35.0, 38.0, 44.0, 46.0, 40.0, 34.0, 32.0, 37.0, 42.0, 48.0, 45.0, 39.0,
        ];
        for v in seed {
            s.push_sample(v);
        }
        s
    }

    pub fn sample_transfer_demo() -> Self {
        let mut s = Self::new("文件传输速率", "MB/s", 48, 0.0, 1200.0)
            .with_accent(Rgba::new(0.32, 0.84, 0.58, 1.0));
        let seed = [
            420.0, 510.0, 680.0, 790.0, 840.0, 910.0, 880.0, 940.0, 960.0, 920.0,
            870.0, 895.0, 950.0, 1010.0, 980.0, 930.0, 910.0, 945.0, 990.0, 1020.0,
            970.0, 925.0, 890.0, 915.0, 960.0, 985.0, 940.0, 910.0, 930.0, 975.0,
        ];
        for v in seed {
            s.push_sample(v);
        }
        s
    }
}

#[derive(Debug, Clone)]
pub struct LumaPerfSidebarItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub sparkline: LumaSparkline,
}

impl LumaPerfSidebarItem {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        sparkline: LumaSparkline,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            sparkline,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LumaMemorySegment {
    pub label: String,
    pub size_label: String,
    pub bytes: u64,
    pub color: Rgba,
}

#[derive(Debug, Clone, Default)]
pub struct LumaMemoryCompositionBar {
    pub title: String,
    pub segments: Vec<LumaMemorySegment>,
}

impl LumaMemoryCompositionBar {
    pub fn new(title: impl Into<String>, segments: Vec<LumaMemorySegment>) -> Self {
        Self {
            title: title.into(),
            segments,
        }
    }

    pub fn total_bytes(&self) -> u64 {
        self.segments.iter().map(|s| s.bytes).sum()
    }

    pub fn preferred_height() -> f32 {
        84.0
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    /// Renders a real-time `LumaSparkline` with horizontal grid lines, shaded area fill,
    /// optional dual-curve overlay, current/peak readout, and interactive hover crosshair.
    pub fn draw_sparkline(
        &self,
        bounds: RectF,
        chart: &LumaSparkline,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
        alpha: f32,
    ) -> Option<RectF> {
        let accent = chart.accent_override.unwrap_or(palette.accent);
        self.fill_rounded(bounds, 10.0, palette.sidebar_bg.mul_alpha(0.86 * alpha));
        self.stroke_rounded(bounds, 10.0, 1.0, palette.card_border.mul_alpha(0.78 * alpha));
        self.draw_proximity_reveal(bounds, 10.0, palette, alpha, false);

        let show_peak = bounds.w >= 318.0;
        let latest_x = bounds.right() - if show_peak { 196.0 } else { 112.0 };
        let latest_str = if chart.samples.is_empty() {
            "暂无数据".to_string()
        } else if let Some(sec) = chart.latest_secondary() {
            format!("{:.0}/{:.0} {}", chart.latest(), sec, chart.unit)
        } else {
            chart.format_reading(chart.latest())
        };
        let peak_str = format!("峰值 {}", chart.format_reading(chart.peak()));
        let dropdown_rect = if chart.title_dropdown {
            let max_w = (latest_x - bounds.x - 16.0).max(56.0);
            let est_w = (chart.title.chars().count() as f32 * 8.4 + 34.0).clamp(56.0, max_w);
            let drop_r = RectF::new(bounds.x + 7.0, bounds.y + 5.0, est_w, 24.0);
            let drop_hov = cursor.is_some_and(|(mx, my)| drop_r.contains(mx, my));
            if drop_hov {
                self.fill_rounded(drop_r, 6.0, palette.card_hover.mul_alpha(0.95 * alpha));
                self.stroke_rounded(drop_r, 6.0, 1.0, palette.accent.mul_alpha(0.82 * alpha));
            } else {
                self.fill_rounded(drop_r, 6.0, palette.card_bg.mul_alpha(0.32 * alpha));
                self.stroke_rounded(drop_r, 6.0, 1.0, palette.card_border.mul_alpha(0.45 * alpha));
            }
            self.draw_text(
                &chart.title,
                RectF::new(drop_r.x + 8.0, drop_r.y + 3.0, (drop_r.w - 26.0).max(16.0), 18.0),
                TextStyle::BodyBold,
                palette.text_primary.mul_alpha(alpha),
            );
            self.draw_text(
                "⌄",
                RectF::new(drop_r.right() - 17.0, drop_r.y + 3.0, 14.0, 18.0),
                TextStyle::Caption,
                if drop_hov {
                    palette.accent.mul_alpha(alpha)
                } else {
                    palette.text_muted.mul_alpha(alpha)
                },
            );
            Some(drop_r)
        } else {
            self.draw_text(
                &chart.title,
                RectF::new(bounds.x + 12.0, bounds.y + 8.0, (latest_x - bounds.x - 20.0).max(0.0), 18.0),
                TextStyle::BodyBold,
                palette.text_primary.mul_alpha(alpha),
            );
            None
        };
        self.draw_text(
            &latest_str,
            RectF::new(latest_x, bounds.y + 8.0, 108.0, 18.0),
            TextStyle::BodyBold,
            accent.mul_alpha(alpha),
        );
        if show_peak && !chart.samples.is_empty() {
            self.draw_text(
                &peak_str,
                RectF::new(bounds.right() - 84.0, bounds.y + 9.0, 76.0, 16.0),
                TextStyle::Caption,
                palette.text_muted.mul_alpha(alpha),
            );
        }

        let top_off = if let Some(sub) = &chart.subtitle {
            self.draw_text(
                sub,
                RectF::new(bounds.x + 12.0, bounds.y + 26.0, (bounds.w - 24.0).max(20.0), 16.0),
                TextStyle::Caption,
                palette.text_muted.mul_alpha(alpha),
            );
            46.0
        } else {
            32.0
        };

        let plot = RectF::new(
            bounds.x + 12.0,
            bounds.y + top_off,
            (bounds.w - 24.0).max(20.0),
            (bounds.h - top_off - 10.0).max(20.0),
        );

        for i in 0..=3 {
            let gy = plot.y + plot.h * (i as f32 / 3.0);
            self.draw_line(
                plot.x,
                gy,
                plot.right(),
                gy,
                1.0,
                palette.card_border.mul_alpha(0.32 * alpha),
            );
        }

        let n = chart.samples.len();
        if n < 2 {
            return dropdown_rect;
        }
        let span = (chart.max_val - chart.min_val).max(1.0);
        let dx = plot.w / (n - 1) as f32;

        let columns = (plot.w / 3.0).ceil().clamp(1.0, 320.0) as usize;
        let width = plot.w / columns as f32;
        for i in 0..columns {
            let pos = (i as f32 + 0.5) * width / dx;
            let j = (pos as usize).min(n - 2);
            let v = chart.samples[j] + (chart.samples[j + 1] - chart.samples[j]) * (pos - j as f32);
            let h = ((v - chart.min_val) / span).clamp(0.0, 1.0) * plot.h;
            if h > 0.5 {
                self.fill_rect(
                    RectF::new(plot.x + i as f32 * width, plot.bottom() - h, width, h),
                    accent.mul_alpha(0.14 * alpha),
                );
            }
        }

        for i in 0..(n - 1) {
            let n0 = ((chart.samples[i] - chart.min_val) / span).clamp(0.0, 1.0);
            let n1 = ((chart.samples[i + 1] - chart.min_val) / span).clamp(0.0, 1.0);
            let x0 = plot.x + i as f32 * dx;
            let y0 = plot.bottom() - n0 * plot.h;
            let x1 = plot.x + (i + 1) as f32 * dx;
            let y1 = plot.bottom() - n1 * plot.h;
            self.draw_line(x0, y0, x1, y1, 2.0, accent.mul_alpha(0.95 * alpha));
        }

        if let Some(sec) = &chart.secondary_samples
            && sec.len() >= 2
        {
            let sec_col = chart
                .secondary_accent
                .unwrap_or_else(|| Rgba::from_u8(245, 158, 11, 255));
            let sn = sec.len();
            let sdx = plot.w / (sn - 1) as f32;
            for i in 0..(sn - 1) {
                let n0 = ((sec[i] - chart.min_val) / span).clamp(0.0, 1.0);
                let n1 = ((sec[i + 1] - chart.min_val) / span).clamp(0.0, 1.0);
                let x0 = plot.x + i as f32 * sdx;
                let y0 = plot.bottom() - n0 * plot.h;
                let x1 = plot.x + (i + 1) as f32 * sdx;
                let y1 = plot.bottom() - n1 * plot.h;
                self.draw_line(x0, y0, x1, y1, 1.6, sec_col.mul_alpha(0.9 * alpha));
            }
        }

        let last_norm = ((chart.samples[n - 1] - chart.min_val) / span).clamp(0.0, 1.0);
        let lx = plot.right();
        let ly = plot.bottom() - last_norm * plot.h;
        self.fill_rounded(RectF::new(lx - 3.5, ly - 3.5, 7.0, 7.0), 3.5, accent.mul_alpha(alpha));

        if let Some((mx, my)) = cursor
            && plot.contains(mx, my)
        {
            let idx = (((mx - plot.x) / dx).round() as usize).min(n - 1);
            let val = chart.samples[idx];
            let norm = ((val - chart.min_val) / span).clamp(0.0, 1.0);
            let hx = plot.x + idx as f32 * dx;
            let hy = plot.bottom() - norm * plot.h;

            self.draw_line(hx, plot.y, hx, plot.bottom(), 1.0, accent.mul_alpha(0.55 * alpha));
            self.fill_rounded(
                RectF::new(hx - 4.0, hy - 4.0, 8.0, 8.0),
                4.0,
                Rgba::new(1.0, 1.0, 1.0, alpha),
            );
            self.stroke_rounded(
                RectF::new(hx - 4.0, hy - 4.0, 8.0, 8.0),
                4.0,
                1.6,
                accent.mul_alpha(alpha),
            );

            let tip_txt = chart.format_reading(val);
            let pill_w = 112.0;
            let pill_x = (hx - pill_w * 0.5).clamp(plot.x, (plot.right() - pill_w).max(plot.x));
            let pill_y = (hy - 26.0).max(plot.y + 2.0);
            let pill = RectF::new(pill_x, pill_y, pill_w, 20.0);
            self.fill_rounded(pill, 6.0, palette.card_bg.mul_alpha(0.95 * alpha));
            self.stroke_rounded(pill, 6.0, 1.0, accent.mul_alpha(0.6 * alpha));
            self.draw_text_centered(&tip_txt, pill, TextStyle::Caption, palette.text_primary.mul_alpha(alpha));
        }
        dropdown_rect
    }

    /// Compact Performance-page sidebar device card with mini sparkline + title/subtitle.
    pub fn draw_perf_sidebar_card(
        &self,
        bounds: RectF,
        item: &LumaPerfSidebarItem,
        selected: bool,
        hovered: bool,
        palette: &LumaPalette,
        alpha: f32,
    ) {
        let accent = item.sparkline.accent_override.unwrap_or(palette.accent);
        let bg = if selected {
            accent.mul_alpha(0.14 * alpha)
        } else if hovered {
            palette.card_hover.mul_alpha(alpha)
        } else {
            palette.sidebar_bg.mul_alpha(0.62 * alpha)
        };
        let border = if selected {
            accent.mul_alpha(0.68 * alpha)
        } else {
            palette.card_border.mul_alpha(0.65 * alpha)
        };
        self.fill_rounded(bounds, 9.0, bg);
        self.stroke_rounded(bounds, 9.0, if selected { 1.4 } else { 1.0 }, border);
        self.draw_proximity_reveal(bounds, 9.0, palette, alpha, false);

        let mini = RectF::new(bounds.x + 8.0, bounds.y + 8.0, 56.0, (bounds.h - 16.0).max(24.0));
        self.fill_rounded(mini, 6.0, palette.card_bg.mul_alpha(0.75 * alpha));
        self.stroke_rounded(mini, 6.0, 1.0, accent.mul_alpha(0.35 * alpha));

        let n = item.sparkline.samples.len();
        if n >= 2 {
            let span = (item.sparkline.max_val - item.sparkline.min_val).max(1.0);
            let pad = 4.0;
            let pw = (mini.w - pad * 2.0).max(8.0);
            let ph = (mini.h - pad * 2.0).max(8.0);
            let dx = pw / (n - 1) as f32;
            for i in 0..(n - 1) {
                let n0 = ((item.sparkline.samples[i] - item.sparkline.min_val) / span).clamp(0.0, 1.0);
                let n1 = ((item.sparkline.samples[i + 1] - item.sparkline.min_val) / span).clamp(0.0, 1.0);
                let x0 = mini.x + pad + i as f32 * dx;
                let y0 = mini.bottom() - pad - n0 * ph;
                let x1 = mini.x + pad + (i + 1) as f32 * dx;
                let y1 = mini.bottom() - pad - n1 * ph;
                self.draw_line(x0, y0, x1, y1, 1.5, accent.mul_alpha(0.92 * alpha));
            }
        }

        let tx = mini.right() + 10.0;
        let tw = (bounds.right() - tx - 8.0).max(20.0);
        self.draw_text(
            &item.title,
            RectF::new(tx, bounds.y + 10.0, tw, 18.0),
            if selected { TextStyle::BodyBold } else { TextStyle::Body },
            palette.text_primary.mul_alpha(alpha),
        );
        self.draw_text(
            &item.subtitle,
            RectF::new(tx, bounds.y + 30.0, tw, 16.0),
            TextStyle::Caption,
            palette.text_muted.mul_alpha(alpha),
        );
    }

    /// Compact Process-Explorer-style mini real-time meter tile (clickable in toolbars/titlebars).
    pub fn draw_mini_meter_tile(
        &self,
        rect: RectF,
        label: &str,
        value_text: &str,
        chart: &LumaSparkline,
        hovered: bool,
        palette: &LumaPalette,
        alpha: f32,
    ) {
        let accent = chart.accent_override.unwrap_or(palette.accent);
        let bg = if hovered {
            palette.card_hover.mul_alpha(0.92 * alpha)
        } else {
            palette.window_bg.mul_alpha(0.62 * alpha)
        };
        let border = if hovered {
            accent.mul_alpha(0.75 * alpha)
        } else {
            palette.card_border.mul_alpha(0.75 * alpha)
        };
        self.fill_rounded(rect, 6.0, bg);
        self.stroke_rounded(rect, 6.0, 1.0, border);
        self.draw_proximity_reveal(rect, 6.0, palette, alpha, false);

        let reserve=if rect.h<32.{(rect.w*0.58).max(40.)}else{rect.w*0.44};
        let plot_r=RectF::new(rect.x+reserve,rect.y+3.,(rect.w-reserve-4.).max(1.),(rect.h-6.).max(1.));
        if chart.samples.len() >= 2 {
            let n = chart.samples.len();
            let cap = chart.max_samples.max(2);
            let dx = plot_r.w / (cap - 1) as f32;
            let x_off = plot_r.x + (cap.saturating_sub(n)) as f32 * dx;
            let span = (chart.max_val - chart.min_val).max(0.001);
            let mut prev: Option<(f32, f32)> = None;
            for (i, &val) in chart.samples.iter().enumerate() {
                let t = ((val - chart.min_val) / span).clamp(0.0, 1.0);
                let px = x_off + i as f32 * dx;
                let py = plot_r.bottom() - t * (plot_r.h - 2.0) - 1.0;
                if let Some((lx, ly)) = prev {
                    let col_h = (plot_r.bottom() - py).max(0.0);
                    if col_h > 0.5 {
                        self.fill_rect(
                            RectF::new(lx, py.min(ly), (px - lx).max(1.0), col_h),
                            accent.mul_alpha(0.18 * alpha),
                        );
                    }
                    self.draw_line(lx, ly, px, py, 1.35, accent.mul_alpha(0.95 * alpha));
                }
                prev = Some((px, py));
            }
        }

        self.fill_rounded(RectF::new(rect.x+2.,rect.y+2.,(rect.w-4.).max(1.),(rect.h-4.).max(1.)),4.,palette.window_bg.mul_alpha(0.28*alpha));
        self.draw_text(
            label,
            RectF::new(rect.x + 5.0, rect.y + 1.0, (rect.w * 0.55).max(20.0), 14.0),
            TextStyle::Caption,
            palette.text_secondary.mul_alpha(0.92 * alpha),
        );
        self.draw_text(
            value_text,
            RectF::new(rect.x + 5.0, rect.bottom() - 15.0, (rect.w - 10.0).max(20.0), 14.0),
            TextStyle::Caption,
            palette.text_primary.mul_alpha(alpha),
        );
    }

    /// Segmented Memory Composition Bar (In use / Modified / Standby / Free) with legend.
    pub fn draw_memory_composition_bar(
        &self,
        bounds: RectF,
        bar: &LumaMemoryCompositionBar,
        palette: &LumaPalette,
        alpha: f32,
    ) {
        self.fill_rounded(bounds, 10.0, palette.sidebar_bg.mul_alpha(0.84 * alpha));
        self.stroke_rounded(bounds, 10.0, 1.0, palette.card_border.mul_alpha(0.75 * alpha));
        self.push_clip(bounds);

        self.draw_text(
            &bar.title,
            RectF::new(bounds.x + 12.0, bounds.y + 8.0, (bounds.w - 24.0).max(40.0), 18.0),
            TextStyle::BodyBold,
            palette.text_primary.mul_alpha(alpha),
        );

        let track = RectF::new(bounds.x + 12.0, bounds.y + 32.0, (bounds.w - 24.0).max(40.0), 18.0);
        self.fill_rounded(track, 6.0, palette.card_bg.mul_alpha(0.9 * alpha));
        self.stroke_rounded(track, 6.0, 1.0, palette.card_border.mul_alpha(0.6 * alpha));

        let total = bar.total_bytes().max(1) as f32;
        self.push_clip(track);
        let mut sx = track.x;
        for seg in &bar.segments {
            if seg.bytes == 0 {
                continue;
            }
            let sw = ((seg.bytes as f32 / total) * track.w).max(2.0);
            self.fill_rect(
                RectF::new(sx, track.y, sw, track.h),
                seg.color.mul_alpha(0.88 * alpha),
            );
            sx += sw + 1.0;
        }
        self.pop_clip();

        // Legend row
        let cols = bar.segments.len().max(1);
        let item_w = ((bounds.w - 24.0) / cols as f32).max(60.0);
        let ly = track.bottom() + 10.0;
        for (i, seg) in bar.segments.iter().enumerate() {
            let lx = bounds.x + 12.0 + i as f32 * item_w;
            self.fill_rounded(
                RectF::new(lx, ly + 4.0, 8.0, 8.0),
                2.5,
                seg.color.mul_alpha(alpha),
            );
            let txt = format!("{} {}", seg.label, seg.size_label);
            self.draw_text(
                &txt,
                RectF::new(lx + 13.0, ly, (item_w - 16.0).max(20.0), 16.0),
                TextStyle::Caption,
                palette.text_secondary.mul_alpha(alpha),
            );
        }
        self.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_tracks_window_and_peak() {
        let mut s = LumaSparkline::new("CPU", "%", 8, 0.0, 100.0)
            .with_secondary_curve(Rgba::from_u8(245, 158, 11, 255));
        for v in [10.0, 20.0, 95.0, 30.0, 40.0, 50.0, 60.0, 70.0, 25.0] {
            s.push_dual_sample(v, v * 0.5);
        }
        assert_eq!(s.samples.len(), 8);
        assert_eq!(s.latest(), 25.0);
        assert_eq!(s.latest_secondary(), Some(12.5));
        assert_eq!(s.peak(), 95.0);

        let bar = LumaMemoryCompositionBar::new(
            "内存组成",
            vec![
                LumaMemorySegment { label: "使用中".into(), size_label: "12 GB".into(), bytes: 12, color: Rgba::from_u8(59, 130, 246, 255) },
                LumaMemorySegment { label: "可用".into(), size_label: "20 GB".into(), bytes: 20, color: Rgba::from_u8(71, 85, 105, 255) },
            ],
        );
        assert_eq!(bar.total_bytes(), 32);
        assert!(LumaMemoryCompositionBar::preferred_height() >= 80.0);
        let d = LumaSparkline::new("Video Decode", "%", 16, 0.0, 100.0).with_title_dropdown(true);
        assert!(d.title_dropdown);
    }
}

#[test]
fn chart_distinguishes_missing_zero_and_sub_gigabyte_values() {
    let mut chart = LumaSparkline::new("共享 GPU 内存", "GB", 60, 0., 4.);
    chart.push_optional(Some(0.));
    assert_eq!(chart.format_reading(chart.latest()), "0 MB");
    chart.push_optional(Some(0.015625));
    assert_eq!(chart.format_reading(chart.latest()), "16 MB");
    chart.push_optional(None);
    assert!(chart.samples.is_empty());
}

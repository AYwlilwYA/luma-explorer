use crate::{RectF, control_center::ControlCenterTelemetry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorPopupAction {
    None,
    ToggleBarMonitor,
    ToggleCpu,
    ToggleRam,
    ToggleNet,
    OpenTaskManager,
}

pub const MONITOR_POPUP_WIDTH_DIP: f32 = 318.0;
pub const MONITOR_POPUP_HEIGHT_DIP: f32 = 274.0;
pub const MONITOR_POPUP_PAD_DIP: f32 = 14.0;

pub fn buttons(w: f32, h: f32) -> [(MonitorPopupAction, RectF); 5] {
    use MonitorPopupAction::*;
    let pad = MONITOR_POPUP_PAD_DIP;
    let width = (w - 2. * pad).max(0.);
    let segment = ((width - 12.) / 3.).max(0.);
    let pill = |i: f32| RectF::new(pad + i * (segment + 6.), 186., segment, 28.);
    [
        (ToggleBarMonitor, RectF::new(w - pad - 108., 11., 108., 26.)),
        (ToggleCpu, pill(0.)), (ToggleRam, pill(1.)), (ToggleNet, pill(2.)),
        (OpenTaskManager, RectF::new(pad, h - pad - 32., width, 32.)),
    ]
}

pub fn hit_test_monitor_popup(x: f32, y: f32, w: f32, h: f32) -> MonitorPopupAction {
    buttons(w, h).into_iter().find(|(_, r)| r.contains(x, y))
        .map_or(MonitorPopupAction::None, |(action, _)| action)
}

pub fn toggle(t: &mut ControlCenterTelemetry, action: MonitorPopupAction) -> bool {
    use MonitorPopupAction::*;
    let enabled = match action {
        ToggleBarMonitor => {
            t.bar_visible = !t.bar_visible;
            if t.bar_visible && !t.show_cpu && !t.show_ram && !t.show_net { t.show_cpu = true; }
            return true;
        }
        ToggleCpu => &mut t.show_cpu,
        ToggleRam => &mut t.show_ram,
        ToggleNet => &mut t.show_net,
        _ => return false,
    };
    *enabled = !*enabled;
    if *enabled { t.bar_visible = true; }
    if !t.show_cpu && !t.show_ram && !t.show_net { t.bar_visible = false; }
    true
}

fn percent(value: u8, available: bool) -> String {
    if available { format!("{}%", value.min(100)) } else { "—".to_owned() }
}

// 按显示列数预留宽度，避免每次采样后相邻图标移动。
pub fn readout(t: &ControlCenterTelemetry) -> (String, f32) {
    let mut values = Vec::with_capacity(4);
    let mut width = 0.;
    if t.bar_visible {
        if t.show_cpu {
            values.push(format!("CPU {}", percent(t.cpu_pct, t.cpu_available)));
            width += 61.;
        }
        if t.show_ram {
            values.push(format!("内存 {}", percent(t.ram_pct, t.ram_total_gb > 0.)));
            width += 60.;
        }
        if t.show_net {
            values.push(format!("↓{}", t.net_down_label));
            values.push(format!("↑{}", t.net_up_label));
            width += 136.;
        }
    }
    if values.is_empty() { ("实时监控".to_owned(), 26.) } else { (values.join("  "), width) }
}

pub fn fit_readout(full: f32, room: f32) -> f32 {
    if full <= room { full } else if room >= 116. { 116. } else { 26. }
}

#[cfg(windows)]
pub use view::*;

#[cfg(windows)]
mod view {
    use super::*;
    use crate::{ButtonTone, LumaCanvas, LumaPalette, Rgba, TextStyle, control_center::view::smooth_hover,
        icons::{LumaIcon, d2d::draw_icon}};

    fn draw_luma_icon(c: &LumaCanvas, icon: LumaIcon, x: f32, y: f32, size: f32, color: Rgba) {
        draw_icon(&c.target, &c.brush, icon, x, y, size, color);
    }

    pub fn draw_readout(c: &LumaCanvas, label: &str, bounds: RectF, ink: Rgba) {
        if bounds.w < 18. { return; }
        if bounds.w <= 32. {
            draw_luma_icon(c, LumaIcon::Monitor, bounds.x + bounds.w / 2., bounds.y + bounds.h / 2., 15.5, ink);
            return;
        }
        if (bounds.w - 116.).abs() < 0.1 {
            let mut lines = [Vec::new(), Vec::new()];
            for text in label.split("  ") {
                let i = usize::from(text.starts_with('↓') || text.starts_with('↑'));
                lines[i].push(text.trim_end_matches("/s"));
            }
            if lines[0].is_empty() || lines[1].is_empty() {
                let line = lines.iter().find(|v| !v.is_empty()).unwrap();
                c.draw_text_centered(&line.join(" "), bounds, TextStyle::Badge, ink);
            } else {
                let h = bounds.h * 0.5;
                for (i, line) in lines.iter().enumerate() {
                    let row = RectF::new(bounds.x, bounds.y + h * i as f32, bounds.w, h);
                    c.draw_text_centered(&line.join(" "), row, TextStyle::Badge, ink);
                }
            }
            return;
        }
        let mut x = bounds.x;
        for text in label.split("  ") {
            let width = if text.starts_with("CPU") { 61. } else if text.starts_with("内存") { 60. } else { 68. };
            if x + width > bounds.right() + 0.1 { break; }
            c.draw_text_centered(text, RectF::new(x, bounds.y, width, bounds.h), TextStyle::Badge, ink);
            x += width;
        }
    }

    pub fn draw_monitor_demo(c: &LumaCanvas, palette: &LumaPalette, origin: (f32, f32),
        model: &ControlCenterTelemetry, cursor: Option<(f32, f32)>, pressed: bool) -> [(MonitorPopupAction, RectF); 5] {
        let (w, h) = (MONITOR_POPUP_WIDTH_DIP, MONITOR_POPUP_HEIGHT_DIP);
        let (x, y) = origin;
        let (label, width) = readout(model);
        draw_readout(c, &label, RectF::new(x, y, width, 24.), palette.text_primary);
        let py = y + 32.;
        let hover = cursor.map_or(MonitorPopupAction::None, |(cx, cy)| hit_test_monitor_popup(cx - x, cy - py, w, h));
        c.set_translation(x, py);
        render_luma_monitor_popup(c, palette, w, h, model, hover, pressed, 1., false, None);
        c.reset_transform();
        buttons(w, h).map(|(act, r)| (act, r.translate(x, py)))
    }

    pub fn render_luma_monitor_popup(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        full_h: f32,
        tele: &ControlCenterTelemetry,
        hovered_action: MonitorPopupAction,
        pressed: bool,
        open_progress: f32,
        open_from_bottom: bool,
        click_ripple: Option<((f32, f32), f32)>,
    ) {
        let p = open_progress.clamp(0.0, 1.0);
        let vis_h = (full_h * p).max(2.0);
        let y0 = if open_from_bottom { (full_h - vis_h).max(0.0) } else { 0.0 };
        let shell = RectF::new(1.0, y0 + 1.0, (w - 2.0).max(40.0), (vis_h - 2.0).max(4.0));
        canvas.draw_flyout_glass_shell(shell, 16.0, palette, p);
        canvas.draw_anchor_seam_glow(shell, open_from_bottom, palette, p);
        if p < 0.15 {
            return;
        }
        canvas.push_clip(shell);
        let pad = MONITOR_POPUP_PAD_DIP;
        let inner_w = (w - pad * 2.0).max(120.0);

        draw_luma_icon(canvas, LumaIcon::Monitor, pad + 10.0, y0 + 24.0, 16.0, palette.accent.with_alpha(p));
        canvas.draw_text(
            "系统性能监视",
            RectF::new(pad + 24.0, y0 + 12.0, inner_w - 132.0, 24.0),
            TextStyle::Heading,
            palette.text_primary.with_alpha(p),
        );
        let targets = buttons(w, full_h);
        let sw_rect = targets[0].1.translate(0., y0);
        let sw_hov = smooth_hover(0, 102u32, hovered_action == MonitorPopupAction::ToggleBarMonitor);
        let sw_pr = if pressed && sw_hov > 0.5 { 1.0 } else { 0.0 };
        canvas.draw_button_rounded(
            sw_rect,
            8.0,
            if tele.bar_visible { "显示数据" } else { "仅图标" },
            if tele.bar_visible { ButtonTone::Tinted } else { ButtonTone::Secondary },
            palette,
            sw_hov,
            sw_pr,
            p,
        );

        let card_gap = 8.0;
        let half_w = (inner_w - card_gap) * 0.5;
        let cpu_card = RectF::new(pad, y0 + 46.0, half_w, 84.0);
        let ram_card = RectF::new(pad + half_w + card_gap, y0 + 46.0, half_w, 84.0);
        canvas.draw_card_rounded(cpu_card, 12.0, palette, 0.0, 0.0, p);
        canvas.draw_card_rounded(ram_card, 12.0, palette, 0.0, 0.0, p);

        let cpu_pct = if tele.cpu_available { tele.cpu_pct as f32 / 100. } else { 0. };
        let ram_pct = if tele.ram_total_gb > 0. { tele.ram_pct as f32 / 100. } else { 0. };
        canvas.draw_gauge_ring(
            cpu_card.x + 32.0,
            cpu_card.y + 42.0,
            22.0,
            4.5,
            cpu_pct,
            &percent(tele.cpu_pct, tele.cpu_available),
            palette,
            p,
        );
        canvas.draw_text(
            "CPU",
            RectF::new(cpu_card.x + 62.0, cpu_card.y + 18.0, half_w - 70.0, 20.0),
            TextStyle::BodyBold,
            palette.text_primary.with_alpha(p),
        );
        canvas.draw_text(
            if tele.cpu_available { "实时占用" } else { "待采样" },
            RectF::new(cpu_card.x + 62.0, cpu_card.y + 40.0, half_w - 70.0, 18.0),
            TextStyle::Caption,
            palette.text_secondary.with_alpha(p),
        );

        canvas.draw_gauge_ring(
            ram_card.x + 32.0,
            ram_card.y + 42.0,
            22.0,
            4.5,
            ram_pct,
            &percent(tele.ram_pct, tele.ram_total_gb > 0.),
            palette,
            p,
        );
        canvas.draw_text(
            "内存",
            RectF::new(ram_card.x + 62.0, ram_card.y + 18.0, half_w - 70.0, 20.0),
            TextStyle::BodyBold,
            palette.text_primary.with_alpha(p),
        );
        canvas.draw_text(
            &if tele.ram_total_gb > 0. { format!("{:.1}/{:.0}G", tele.ram_used_gb, tele.ram_total_gb) } else { "待采样".to_owned() },
            RectF::new(ram_card.x + 62.0, ram_card.y + 40.0, half_w - 70.0, 18.0),
            TextStyle::Caption,
            palette.text_secondary.with_alpha(p),
        );

        let net_card = RectF::new(pad, y0 + 138.0, inner_w, 40.0);
        canvas.draw_card_rounded(net_card, 10.0, palette, 0.0, 0.0, p);
        draw_luma_icon(canvas, LumaIcon::Network, net_card.x + 18.0, net_card.y + 20.0, 15.0, palette.accent.with_alpha(p));
        canvas.draw_text(
            &format!("网络  ↓ {}   ↑ {}", tele.net_down_label, tele.net_up_label),
            RectF::new(net_card.x + 34.0, net_card.y + 10.0, net_card.w - 44.0, 20.0),
            TextStyle::Body,
            palette.text_primary.with_alpha(p),
        );

        let pills = [
            (MonitorPopupAction::ToggleCpu, "CPU", tele.show_cpu),
            (MonitorPopupAction::ToggleRam, "内存", tele.show_ram),
            (MonitorPopupAction::ToggleNet, "网速", tele.show_net),
        ];
        for (i, (act, lbl, on)) in pills.iter().enumerate() {
            let r = targets[i + 1].1.translate(0., y0);
            let h = smooth_hover(0, 106 + i as u32, hovered_action == *act);
            let pr = if pressed && h > 0.5 { 1.0 } else { 0.0 };
            canvas.draw_button_rounded(
                r,
                8.0,
                lbl,
                if *on { ButtonTone::Tinted } else { ButtonTone::Secondary },
                palette,
                h,
                pr,
                p,
            );
        }

        let foot = targets[4].1.translate(0., y0);
        let fh = smooth_hover(0, 104u32, hovered_action == MonitorPopupAction::OpenTaskManager);
        let fp = if pressed && fh > 0.5 { 1.0 } else { 0.0 };
        canvas.draw_glass_pill(foot, 10.0, "打开任务管理器", true, false, fh, fp, palette, p);
        canvas.draw_click_ripple_clipped(click_ripple, shell, palette, p);
        canvas.pop_clip();
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_buttons_and_live_numbers_share_their_layout() {
        let (w, h) = (MONITOR_POPUP_WIDTH_DIP, MONITOR_POPUP_HEIGHT_DIP);
        for (act, r) in buttons(w, h) {
            assert_eq!(hit_test_monitor_popup(r.x + 1., r.y + 1., w, h), act);
        }
        assert_eq!(hit_test_monitor_popup(buttons(w, h)[1].1.right() + 2., 200., w, h), MonitorPopupAction::None);
        let mut model = ControlCenterTelemetry::default();
        let (waiting, width) = readout(&model);
        assert!(waiting.contains("CPU —"));
        assert!(!waiting.contains("0%"));
        model.cpu_available = true;
        model.cpu_pct = 100;
        model.net_down_label = "2.3M/s".into();
        model.net_up_label = "89K/s".into();
        let (current, after) = readout(&model);
        assert_eq!(width, after);
        assert_eq!(fit_readout(width, 150.), 116.);
        assert_eq!(fit_readout(width, 90.), 26.);
        assert!(current.contains("CPU 100%") && current.contains("↓2.3M/s") && current.contains("↑89K/s"));
        for action in [MonitorPopupAction::ToggleCpu, MonitorPopupAction::ToggleNet, MonitorPopupAction::ToggleRam] {
            assert!(toggle(&mut model, action));
        }
        assert_eq!(readout(&model).1, 26.);
        assert!(toggle(&mut model, MonitorPopupAction::ToggleBarMonitor));
        assert!(readout(&model).0.contains("CPU 100%"));
    }
}

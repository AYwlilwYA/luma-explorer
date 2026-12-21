//! `luma-ui` unified widget renderers for Control Center and all status-bar expanded flyouts
//! (Wi-Fi / Bluetooth / IME / USB / Ethernet QuickList, Volume + Mixer, Monitor Telemetry,
//! Privacy / Live Activity, Clock / Calendar, Tray Overflow, and Control Center + Edit mode).
//!
//! Every control renders through `luma_ui::LumaCanvas`, `LumaPalette`, and `luma_ui::icons`
//! directly onto DirectComposition hardware surfaces with 1:1 hit-test coordinate parity.

#[cfg(windows)]
pub mod win_luma_popups {
    use crate::{
        PrivacyPopupAction, VolumeDeviceVisual, VolumePopupAction,
        VolumeSessionVisual, CLOCK_POPUP_PAD_DIP, CTX_MENU_PAD_DIP, CTX_MENU_ROW_GAP_DIP, CTX_MENU_ROW_H_DIP,
        PRIVACY_POPUP_PAD_DIP,
    };
    use luma_ui::icons::{LumaIcon, d2d::draw_icon};
    use luma_ui::{ButtonTone, LumaCanvas, LumaPalette, RectF, Rgba, TextStyle};

    #[inline]
    fn draw_luma_icon(canvas: &LumaCanvas, icon: LumaIcon, cx: f32, cy: f32, size: f32, color: Rgba) {
        draw_icon(&canvas.target, &canvas.brush, icon, cx, cy, size, color);
    }

    pub use luma_ui::control_center::view::{smooth_hover, step_popup_hover_springs, render_luma_quick_list_popup, render_luma_control_center_modular, render_luma_control_center_edit};

    pub use luma_ui::monitor::render_luma_monitor_popup;

    /// 3. Privacy / Live Activity Popup (luma-ui cards, status badges, action buttons)
    pub fn render_luma_privacy_popup(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        full_h: f32,
        mic_app: Option<&str>,
        loc_app: Option<&str>,
        cam_app: Option<&str>,
        mic_muted: bool,
        hovered_action: PrivacyPopupAction,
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
        let pad = PRIVACY_POPUP_PAD_DIP;
        let inner_w = (w - pad * 2.0).max(120.0);

        draw_luma_icon(canvas, LumaIcon::Mic, pad + 10.0, y0 + 24.0, 15.0, palette.accent.with_alpha(p));
        canvas.draw_text(
            "隐私与实时活动",
            RectF::new(pad + 24.0, y0 + 13.0, inner_w - 24.0, 22.0),
            TextStyle::Heading,
            palette.text_primary.with_alpha(p),
        );

        let rows: [(&str, Option<&str>, Rgba); 3] = [
            ("麦克风", mic_app, Rgba::new(0.96, 0.56, 0.18, 1.0)),
            ("定位服务", loc_app, Rgba::new(0.24, 0.62, 1.0, 1.0)),
            ("摄像头", cam_app, Rgba::new(0.22, 0.80, 0.45, 1.0)),
        ];
        for (i, (label, app_opt, dot_col)) in rows.iter().enumerate() {
            let ry = y0 + 44.0 + (i as f32) * 40.0;
            let card = RectF::new(pad, ry, inner_w, 34.0);
            canvas.draw_card_rounded(card, 9.0, palette, 0.0, 0.0, p);
            let active = app_opt.is_some();
            let status = app_opt.unwrap_or("当前无应用占用");
            let dot = RectF::new(card.x + 12.0, card.y + 13.0, 8.0, 8.0);
            canvas.fill_rounded(
                dot,
                4.0,
                if active { dot_col.with_alpha(p) } else { palette.text_secondary.with_alpha(0.35 * p) },
            );
            canvas.draw_text(
                label,
                RectF::new(card.x + 28.0, card.y + 7.0, 74.0, 20.0),
                TextStyle::BodyBold,
                palette.text_primary.with_alpha(p),
            );
            canvas.draw_text(
                status,
                RectF::new(card.x + 104.0, card.y + 7.0, (card.w - 114.0).max(40.0), 20.0),
                TextStyle::Caption,
                if active { palette.text_primary.with_alpha(p) } else { palette.text_secondary.with_alpha(p) },
            );
        }

        // Footer 3 buttons (y = full_h - pad - 32 .. full_h - pad) — 1:1 with hit_test_privacy_popup
        let foot_t = y0 + full_h - pad - 32.0;
        let seg = (inner_w - 12.0) / 3.0;
        let btns = [
            (
                PrivacyPopupAction::ToggleMicMute,
                if mic_muted { "已静音" } else { "静音麦" },
                if mic_muted { ButtonTone::Danger } else { ButtonTone::Secondary },
            ),
            (PrivacyPopupAction::OpenMicPrivacy, "麦克风设置", ButtonTone::Secondary),
            (PrivacyPopupAction::OpenLocPrivacy, "定位设置", ButtonTone::Secondary),
        ];
        for (i, (act, lbl, tone)) in btns.iter().enumerate() {
            let r = RectF::new(pad + (i as f32) * (seg + 6.0), foot_t, seg, 32.0);
            let h = smooth_hover(0, 105u32 + i as u32, hovered_action == *act);
            let pr = if pressed && h > 0.5 { 1.0 } else { 0.0 };
            canvas.draw_button_rounded(r, 8.0, lbl, *tone, palette, h, pr, p);
        }
        canvas.draw_click_ripple_clipped(click_ripple, shell, palette, p);
        canvas.pop_clip();
    }

    /// 4. Volume & Output Device + App Mixer Popup (luma-ui sliders, list rows, buttons)
    #[allow(clippy::too_many_arguments)]
    pub fn render_luma_volume_popup(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        full_h: f32,
        volume: f32,
        muted: bool,
        devices: &[VolumeDeviceVisual],
        mixer_expanded: bool,
        mixer_progress: f32,
        sessions: &[VolumeSessionVisual],
        mixer_scroll: usize,
        visible_mixer_rows: usize,
        hovered_action: VolumePopupAction,
        pressed: bool,
        open_progress: f32,
        open_from_bottom: bool,
        show_back_arrow: bool,
        ripples: &luma_ui::RipplePool,
    ) {
        use luma_ui::control_center::popup_ink::{VolumeLayout, VolumePart as Part};
        use VolumePopupAction as Act;
        let layout = VolumeLayout::popup(w, full_h, devices.len(), open_progress, mixer_progress, open_from_bottom, show_back_arrow);
        let hover = match hovered_action {
            Act::None => Part::None,
            Act::BackToControlCenter => Part::Back,
            Act::ToggleMute => Part::Mute,
            Act::VolumeSlider(ratio) => Part::Slider(ratio),
            Act::SelectDevice(i) => Part::Device(i),
            Act::ToggleMixerExpand => Part::Mixer,
            Act::ToggleSessionMute(i) => Part::SessionMute(i),
            Act::SessionVolumeSlider(i, ratio) => Part::SessionSlider(i, ratio),
            Act::OpenSoundSettings => Part::Settings,
        };
        luma_ui::control_center::volume::draw_volume_popup(
            canvas, palette, layout, volume, muted, devices.len(),
            |i| (&devices[i].name, devices[i].is_default, devices[i].hovered),
            mixer_expanded, mixer_progress, sessions.len(),
            |i| (&sessions[i].name, sessions[i].volume, sessions[i].muted),
            mixer_scroll, visible_mixer_rows, hover, pressed, open_progress,
            open_from_bottom, show_back_arrow, ripples,
        );
    }

    /// 8. Clock & Calendar Popup (unified `luma-ui` `LumaClock` + `LumaCalendar` widgets)
    #[allow(clippy::too_many_arguments)]
    pub fn render_luma_clock_popup(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        full_h: f32,
        clock_time: luma_ui::calendar_clock::LumaClockTime,
        date_label: &str,
        cal: &luma_ui::calendar_clock::LumaCalendar,
        cursor_dip: Option<(f32, f32)>,
        open_progress: f32,
        open_from_bottom: bool,
        ripples: &luma_ui::RipplePool,
    ) -> Vec<luma_ui::calendar_clock::CalendarHit> {
        let p = open_progress.clamp(0.0, 1.0);
        let vis_h = (full_h * p).max(2.0);
        let y0 = if open_from_bottom { (full_h - vis_h).max(0.0) } else { 0.0 };
        let shell = RectF::new(1.0, y0 + 1.0, (w - 2.0).max(80.0), (vis_h - 2.0).max(4.0));
        canvas.draw_flyout_glass_shell(shell, 16.0, palette, p);
        canvas.draw_anchor_seam_glow(shell, open_from_bottom, palette, p);
        if p < 0.15 {
            return Vec::new();
        }
        canvas.push_clip(shell);
        let pad = CLOCK_POPUP_PAD_DIP;
        let inner_w = (w - pad * 2.0).max(160.0);
        let gap = 10.0;
        let clock_h = 118.0;
        let clock_r = RectF::new(pad, y0 + pad, inner_w, clock_h);
        canvas.draw_clock_widget(clock_time, date_label, clock_r, 10.0, palette, p);

        let cal_y = clock_r.bottom() + gap;
        let cal_h = (y0 + full_h - pad - cal_y).max(180.0);
        let cal_r = RectF::new(pad, cal_y, inner_w, cal_h);
        let cal_hits = canvas.draw_calendar(cal, cal_r, 10.0, palette, cursor_dip, p);

        canvas.draw_ink(ripples, palette, p);
        canvas.pop_clip();
        cal_hits
    }

    /// 9. Dock Window Preview Flyout (unified luma-ui Frosted Obsidian Glass Shell + Split-Extrude Seam Glow)
    #[allow(clippy::too_many_arguments)]
    pub fn render_luma_dock_preview(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        full_h: f32,
        titles: &[String],
        hovered_idx: Option<usize>,
        highlight_x_dip: Option<f32>,
        highlight_alpha: f32,
        open_progress: f32,
    ) {
        let p = open_progress.clamp(0.0, 1.0);
        if p <= 0.05 || titles.is_empty() {
            return;
        }
        let vis_h = (full_h * p).max(4.0);
        let y0 = (full_h - vis_h).max(0.0);
        let shell = RectF::new(1.0, y0 + 1.0, (w - 2.0).max(40.0), (vis_h - 2.0).max(4.0));
        canvas.draw_flyout_glass_shell(shell, 14.0, palette, p);
        canvas.draw_anchor_seam_glow(shell, true, palette, p);
        canvas.push_clip(shell);

        let card_w = crate::dock_preview_card_w_dip(titles.len());
        if let Some(hx) = highlight_x_dip
            && highlight_alpha > 0.02
        {
            let hl = RectF::new(
                hx,
                crate::DOCK_PREVIEW_PAD_DIP,
                card_w,
                crate::DOCK_PREVIEW_CARD_H_DIP,
            );
            canvas.fill_rounded(
                hl,
                9.0,
                palette.accent.with_alpha(0.11 * highlight_alpha.clamp(0.0, 1.0) * p),
            );
        }

        for (idx, title) in titles.iter().take(crate::DOCK_PREVIEW_MAX_CARDS).enumerate() {
            let card_l = crate::DOCK_PREVIEW_PAD_DIP
                + (idx as f32) * (card_w + crate::DOCK_PREVIEW_GAP_DIP);
            let card_t = crate::DOCK_PREVIEW_PAD_DIP;
            let card_r = RectF::new(card_l, card_t, card_w, crate::DOCK_PREVIEW_CARD_H_DIP);
            let hov = smooth_hover(9, idx as u32, hovered_idx == Some(idx));
            canvas.draw_card_rounded(card_r, 9.0, palette, hov, 0.0, p);

            let close_r = RectF::new(card_l + card_w - 23.0, card_t + 4.0, 18.0, 18.0);
            if hov > 0.05 {
                canvas.fill_rounded(close_r, 5.0, palette.danger.with_alpha(0.24 * hov * p));
            }
            canvas.draw_text_centered(
                "×",
                close_r,
                TextStyle::Caption,
                if hov > 0.3 {
                    palette.text_primary.with_alpha(p)
                } else {
                    palette.text_secondary.with_alpha(p)
                },
            );

            let title_r = RectF::new(
                card_l + 8.0,
                card_t + 4.0,
                (card_w - 34.0).max(20.0),
                crate::DOCK_PREVIEW_TITLE_H_DIP - 4.0,
            );
            canvas.draw_text(title, title_r, TextStyle::Caption, palette.text_primary.with_alpha(p));
        }

        canvas.pop_clip();
    }

    pub use luma_ui::notification_center::banner::render_luma_toast_banner;

    /// 11. Unified `luma-ui` Glass Context Menu & Cascading Submenu (r230)
    /// Full 2D corner-origin bloom + smooth alpha/lift on both open and collapse,
    /// gliding frosted highlight pill, accent bar, vector chevrons, and smooth hover tints.
    #[allow(clippy::too_many_arguments)]
    pub fn render_luma_context_menu(
        canvas: &LumaCanvas,
        palette: &LumaPalette,
        w: f32,
        h: f32,
        labels: &[String],
        hovered_idx: Option<usize>,
        highlight_y_dip: Option<f32>,
        open_progress: f32,
        fold_from_top: bool,
        fold_from_left: bool,
    ) {
        let raw_t = open_progress.clamp(0.0, 1.08);
        let fold_t = raw_t.clamp(0.0, 1.0);
        if fold_t <= 0.03 {
            return;
        }
        // Smooth organic alpha curve (prevents harsh guillotine pop on collapse)
        let alpha = fold_t.powf(0.82).clamp(0.0, 1.0);
        // Gentle scale from cursor anchor corner (0.82 -> 1.0 + tiny spring overshoot)
        let scale_w = (0.82 + 0.18 * raw_t).clamp(0.70, 1.02);
        let scale_h = (0.68 + 0.32 * raw_t).clamp(0.45, 1.02);
        let vis_w = (w * scale_w).max(24.0).min(w);
        let vis_h = (h * scale_h).max(16.0).min(h);
        let x0 = if fold_from_left { 0.0 } else { (w - vis_w).max(0.0) };
        let y0 = if fold_from_top { 0.0 } else { (h - vis_h).max(0.0) };
        // Subtle 5 DIP directional glide toward/away from cursor origin
        let lift_y = (1.0 - fold_t) * if fold_from_top { -5.0 } else { 5.0 };

        let radius = luma_ui::menu::LumaMenuVisualTokens::dark_default().corner_radius;
        let shell = RectF::new(
            x0 + 1.0,
            y0 + 1.0,
            (vis_w - 2.0).max(20.0),
            (vis_h - 2.0).max(12.0),
        );
        canvas.draw_flyout_glass_shell(shell, radius, palette, alpha);
        // D9: Lower early-frame cutoff so opening/hovered context menus never flash empty.
        if fold_t < 0.05 {
            return;
        }

        canvas.push_clip(shell);
        let content_alpha = ((fold_t - 0.04) / 0.96).clamp(0.0, 1.0);
        let content_x = x0;
        let content_w = vis_w;

        // Smooth gliding hover highlight pill + glowing left accent bar
        if let Some(hy) = highlight_y_dip {
            let hl_y = y0 + hy + lift_y;
            let hl = RectF::new(
                content_x + CTX_MENU_PAD_DIP - 1.0,
                hl_y,
                (content_w - (CTX_MENU_PAD_DIP - 1.0) * 2.0).max(32.0),
                CTX_MENU_ROW_H_DIP,
            );
            // Unified luma-files ctx_menu hover surface & border
            canvas.fill_rounded(hl, 7.5, palette.card_hover.mul_alpha(content_alpha));
            canvas.stroke_rounded(
                hl,
                7.5,
                0.85,
                palette.card_border_hover.mul_alpha(0.65 * content_alpha),
            );
            // Slim glowing left accent pill
            let bar = RectF::new(
                hl.x + 3.0,
                hl.y + 8.0,
                3.0,
                (CTX_MENU_ROW_H_DIP - 16.0).max(8.0),
            );
            canvas.fill_rounded(bar, 1.5, palette.accent.mul_alpha(0.95 * content_alpha));
        }

        let stride = CTX_MENU_ROW_H_DIP + CTX_MENU_ROW_GAP_DIP;
        for (i, raw_label) in labels.iter().enumerate() {
            let top = y0 + CTX_MENU_PAD_DIP + (i as f32) * stride + lift_y;
            let (sep_before, label_full) = if let Some(rest) = raw_label.strip_prefix('\x1f') {
                (true, rest)
            } else {
                (false, raw_label.as_str())
            };
            if sep_before && i > 0 {
                canvas.fill_rect(
                    RectF::new(
                        content_x + CTX_MENU_PAD_DIP + 8.0,
                        top - 2.0,
                        (content_w - (CTX_MENU_PAD_DIP + 8.0) * 2.0).max(24.0),
                        1.0,
                    ),
                    palette.card_border.mul_alpha(0.55 * content_alpha),
                );
            }

            let is_hov = hovered_idx == Some(i);
            let hov_t = smooth_hover(12, i as u32, is_hov);
            let has_chevron = label_full.ends_with('▸') || label_full.ends_with('›');
            let display_label = if has_chevron {
                label_full
                    .trim_end_matches('▸')
                    .trim_end_matches('›')
                    .trim_end()
            } else {
                label_full
            };
            let is_checked = display_label.starts_with('✓');
            let text_col = if is_checked {
                palette
                    .accent
                    .lerp(palette.text_primary, 0.35 + 0.35 * hov_t)
                    .mul_alpha(content_alpha)
            } else {
                palette
                    .text_secondary
                    .lerp(palette.text_primary, 0.25 + 0.75 * hov_t)
                    .mul_alpha(content_alpha)
            };
            let right_reserve = if has_chevron { 26.0 } else { 10.0 };
            let text_rc = RectF::new(
                content_x + CTX_MENU_PAD_DIP + 13.0,
                top,
                (content_w - CTX_MENU_PAD_DIP * 2.0 - 13.0 - right_reserve).max(40.0),
                CTX_MENU_ROW_H_DIP,
            );
            canvas.draw_text_vcenter(
                display_label,
                text_rc,
                if is_hov { TextStyle::BodyBold } else { TextStyle::Body },
                text_col,
            );
            if has_chevron {
                let chev_rc = RectF::new(
                    content_x + content_w - CTX_MENU_PAD_DIP - 20.0,
                    top,
                    16.0,
                    CTX_MENU_ROW_H_DIP,
                );
                canvas.draw_text_centered(
                    "›",
                    chev_rc,
                    TextStyle::BodyBold,
                    palette
                        .text_muted
                        .lerp(palette.accent, hov_t)
                        .mul_alpha(content_alpha),
                );
            }
        }
        canvas.pop_clip();
    }

}

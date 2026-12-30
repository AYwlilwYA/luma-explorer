use super::*;
use crate::icons::{
    LumaIcon,
    d2d::{draw_icon, draw_shell_tile_icon},
};
use crate::{BannerTone, ButtonTone, LumaCanvas, LumaPalette, RectF, Rgba, TextStyle};
use std::collections::HashMap;

fn draw_luma_icon(canvas: &LumaCanvas, icon: LumaIcon, cx: f32, cy: f32, size: f32, color: Rgba) {
    draw_icon(&canvas.target, &canvas.brush, icon, cx, cy, size, color);
}

thread_local! {
    static POPUP_HOVER_SPRINGS: std::cell::RefCell<HashMap<(u8, u32), crate::SpringValue>> =
        std::cell::RefCell::new(HashMap::new());
}

#[inline]
pub fn smooth_hover(scope: u8, slot: u32, is_hovered: bool) -> f32 {
    let target = if is_hovered { 1.0 } else { 0.0 };
    if crate::motion::effective_motion_level() == 0 {
        return target;
    }
    POPUP_HOVER_SPRINGS.with(|cell| {
        let mut map = cell.borrow_mut();
        if map.len() > 256 {
            map.retain(|_, sp| !sp.is_settled() || sp.value > 0.01);
        }
        let sp = map.entry((scope, slot)).or_insert_with(|| {
            let mut s = crate::SpringValue::snappy(0.0);
            s.stiffness = 380.0;
            s.damping = 36.0;
            s
        });
        if (sp.target - target).abs() > 0.01 {
            sp.set_target(target);
        }
        sp.value.clamp(0.0, 1.0)
    })
}

// 压下和释放沿用同一弹簧，快速反向时保留当前速度。
pub(super) fn press_progress(slot:u32, down:bool)->f32 {
    if crate::motion::effective_motion_level()==0 {return 0.}
    POPUP_HOVER_SPRINGS.with(|cell|{
        let mut map=cell.borrow_mut();
        let sp=map.entry((21,slot)).or_insert_with(||crate::SpringValue::snappy(0.));
        sp.stiffness=if down {1050.}else{640.};
        sp.damping=if down {60.}else{46.};
        sp.set_target(if down{1.}else{0.});
        sp.value.clamp(0.,1.)
    })
}

#[test]
fn press_reverses_from_visible_frame(){
    if crate::motion::effective_motion_level()==0{return}
    assert_eq!(press_progress(999,true),0.);
    step_popup_hover_springs(0.016);
    let mid=press_progress(999,true);
    assert!(mid>0. && mid<1.);
    assert_eq!(press_progress(999,false),mid);
    for _ in 0..64{step_popup_hover_springs(0.016);}
    assert!(press_progress(999,false)<0.001);
}

pub fn step_popup_hover_springs(dt: f32) -> bool {
    POPUP_HOVER_SPRINGS.with(|cell| {
        let mut map = cell.borrow_mut();
        let mut any = false;
        for sp in map.values_mut() {
            if sp.step(dt) {
                any = true;
            }
        }
        if !any && map.len() > 128 {
            map.retain(|_, sp| sp.value > 0.01);
        }
        any
    })
}

fn draw_refresh_icon(canvas: &LumaCanvas, cx: f32, cy: f32, r: f32, angle: f32, color: Rgba) {
    let segs = 14usize;
    let span = core::f32::consts::TAU * 0.76;
    let a0 = angle - core::f32::consts::FRAC_PI_2;
    for i in 0..segs {
        let t0 = a0 + span * (i as f32 / segs as f32);
        let t1 = a0 + span * ((i + 1) as f32 / segs as f32);
        canvas.draw_line(
            cx + t0.cos() * r,
            cy + t0.sin() * r,
            cx + t1.cos() * r,
            cy + t1.sin() * r,
            1.55,
            color,
        );
    }
    let tip_a = a0 + span;
    let tx = cx + tip_a.cos() * r;
    let ty = cy + tip_a.sin() * r;
    let tang = tip_a + core::f32::consts::FRAC_PI_2;
    let wing = 3.6f32;
    let w1 = tang + 2.45;
    let w2 = tang - 2.35;
    canvas.draw_line(
        tx,
        ty,
        tx + w1.cos() * wing,
        ty + w1.sin() * wing,
        1.55,
        color,
    );
    canvas.draw_line(
        tx,
        ty,
        tx + w2.cos() * wing,
        ty + w2.sin() * wing,
        1.55,
        color,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_luma_quick_list_popup(
    canvas: &LumaCanvas,
    palette: &LumaPalette,
    w: f32,
    full_h: f32,
    header_title: &str,
    footer_label: &str,
    master_toggle: Option<bool>,
    loading: bool,
    empty_label: &str,
    items: &[QuickListItemVisual],
    hovered_action: QuickListAction,
    pressed: bool,
    open_progress: f32,
    open_from_bottom: bool,
    show_back_arrow: bool,
    scroll_y_dip: f32,
    status_banner: Option<(&str, bool)>,
    wifi_form: Option<&QuickListWifiFormVisual>,
    adapter_dd: Option<&QuickListAdapterDropdownVisual>,
    scan_phase: f32,
    toggle_anim_t: f32,
    ripples: &crate::RipplePool,
    scrollbar_alpha: f32,
    top_toast: Option<(&str, bool, f32)>,
) {
    let p = open_progress.clamp(0.0, 1.0);
    let shell = popup_ink::flyout_shell(w, full_h, p, open_from_bottom);
    let y0 = shell.y - 1.;
    canvas.draw_flyout_glass_shell(shell, 16.0, palette, p);
    canvas.draw_anchor_seam_glow(shell, open_from_bottom, palette, p);
    if p < 0.15 {
        return;
    }
    canvas.push_clip(shell);
    render_luma_quick_list_content(
        canvas,
        palette,
        w,
        full_h,
        y0,
        header_title,
        footer_label,
        master_toggle,
        loading,
        empty_label,
        items,
        hovered_action,
        pressed,
        p,
        p,
        show_back_arrow,
        scroll_y_dip,
        status_banner,
        wifi_form,
        adapter_dd,
        scan_phase,
        toggle_anim_t,
        ripples,
        scrollbar_alpha,
        top_toast,
        None,
    );
    canvas.pop_clip();
}

#[allow(clippy::too_many_arguments)]
fn render_luma_quick_list_content(
    canvas: &LumaCanvas,
    palette: &LumaPalette,
    w: f32,
    full_h: f32,
    y0: f32,
    header_title: &str,
    footer_label: &str,
    master_toggle: Option<bool>,
    loading: bool,
    empty_label: &str,
    items: &[QuickListItemVisual],
    hovered_action: QuickListAction,
    pressed: bool,
    title_alpha: f32,
    p: f32,
    show_back_arrow: bool,
    scroll_y_dip: f32,
    status_banner: Option<(&str, bool)>,
    wifi_form: Option<&QuickListWifiFormVisual>,
    adapter_dd: Option<&QuickListAdapterDropdownVisual>,
    scan_phase: f32,
    toggle_anim_t: f32,
    ripples: &crate::RipplePool,
    scrollbar_alpha: f32,
    top_toast: Option<(&str, bool, f32)>,
    shared_title_from: Option<(f32, f32, f32)>,
) {
    let pad = QUICK_LIST_PAD_DIP;
    let inner_w = (w - pad * 2.0).max(120.0);

    canvas.draw_ink_layer(ripples, palette, p, crate::RippleLayer::Base);
    let title_x = if show_back_arrow {
        let bk = RectF::new(pad, y0 + 10.0, 26.0, 26.0);
        let bh = smooth_hover(
            0,
            114u32,
            hovered_action == QuickListAction::BackToControlCenter,
        );
        if p > 0.02 {
            canvas.draw_button_rounded(bk, 7.0, "", ButtonTone::Ghost, palette, bh, 0.0, p);
            draw_luma_icon(
                canvas,
                LumaIcon::Back,
                bk.x + 13.0,
                bk.y + 13.0,
                13.0,
                palette.text_primary.with_alpha(p),
            );
        }
        pad + 32.0
    } else {
        pad
    };
    let (hdr_x, hdr_y, hdr_style) = if let Some((sx, sy, sub_t)) = shared_title_from {
        let t = sub_t.clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let gx = sx + (title_x - sx) * ease;
        let gy = sy + ((y0 + 12.0) - sy) * ease;
        (
            gx,
            gy,
            if ease > 0.45 {
                TextStyle::Heading
            } else {
                TextStyle::BodyBold
            },
        )
    } else {
        (title_x, y0 + 12.0, TextStyle::Heading)
    };
    canvas.draw_text(
        header_title,
        RectF::new(hdr_x, hdr_y, inner_w - 138.0, 22.0),
        hdr_style,
        palette.text_primary.with_alpha(title_alpha),
    );
    if p <= 0.02 {
        return;
    }
    if let Some(is_on) = master_toggle {
        let ref_r = RectF::new(w - pad - 80.0, y0 + 9.0, 28.0, 28.0);
        let is_ref_hov = hovered_action == QuickListAction::Refresh;
        let rh = smooth_hover(0, 115u32, is_ref_hov);
        canvas.draw_button_rounded(
            ref_r,
            8.0,
            "",
            ButtonTone::Ghost,
            palette,
            rh,
            press_progress(882,pressed && is_ref_hov),
            p,
        );
        let icon_c = if loading {
            palette.accent.with_alpha(p)
        } else {
            palette.text_primary.with_alpha((0.82 + 0.18 * rh) * p)
        };
        draw_refresh_icon(
            canvas,
            ref_r.x + 14.0,
            ref_r.y + 14.0,
            6.4,
            if loading { scan_phase } else { 0.0 },
            icon_c,
        );
        let tog_r = RectF::new(w - pad - 44.0, y0 + 12.0, 44.0, 22.0);
        let th = smooth_hover(0, 116u32, hovered_action == QuickListAction::ToggleMaster);
        let t_val = if toggle_anim_t >= 0.0 {
            toggle_anim_t.clamp(0.0, 1.0)
        } else if is_on {
            1.0
        } else {
            0.0
        };
        canvas.draw_toggle(tog_r, palette, t_val, 0.0, th, p);
    } else {
        let ref_r = RectF::new(w - pad - 28.0, y0 + 9.0, 28.0, 28.0);
        let is_ref_hov = hovered_action == QuickListAction::Refresh;
        let rh = smooth_hover(0, 117u32, is_ref_hov);
        canvas.draw_button_rounded(
            ref_r,
            8.0,
            "",
            ButtonTone::Ghost,
            palette,
            rh,
            press_progress(919,pressed && is_ref_hov),
            p,
        );
        let icon_c = if loading {
            palette.accent.with_alpha(p)
        } else {
            palette.text_primary.with_alpha((0.82 + 0.18 * rh) * p)
        };
        draw_refresh_icon(
            canvas,
            ref_r.x + 14.0,
            ref_r.y + 14.0,
            6.4,
            if loading { scan_phase } else { 0.0 },
            icon_c,
        );
    }

    if loading {
        let bar_y = y0 + 41.5;
        let track_r = RectF::new(pad, bar_y, inner_w, 2.0);
        let track_c = if palette.is_dark {
            Rgba::new(1.0, 1.0, 1.0, 0.07 * p)
        } else {
            Rgba::new(0.0, 0.0, 0.0, 0.06 * p)
        };
        canvas.fill_rounded(track_r, 1.0, track_c);
        let norm = (scan_phase / core::f32::consts::TAU).fract();
        let comet_w = (inner_w * 0.34).max(48.0);
        let travel = inner_w + comet_w;
        let cx_l = pad - comet_w + norm * travel;
        let vis_l = cx_l.max(pad);
        let vis_r = (cx_l + comet_w).min(pad + inner_w);
        if vis_r > vis_l + 1.0 {
            canvas.fill_rounded(
                RectF::new(vis_l, bar_y, vis_r - vis_l, 2.0),
                1.0,
                palette.accent.with_alpha(0.88 * p),
            );
        }
    }

    let mut cur_y = y0 + 46.0;
    let mut adapter_dd_btn_y = None;
    if let Some(dd) = adapter_dd
        && dd.adapters.len() >= 2
    {
        adapter_dd_btn_y = Some(cur_y);
        let dd_r = RectF::new(pad, cur_y, inner_w, 30.0);
        let dd_hov = smooth_hover(
            0,
            128u32,
            hovered_action == QuickListAction::ToggleAdapterDropdown,
        );
        let cur_lbl = dd
            .adapters
            .get(dd.selected_idx)
            .or_else(|| dd.adapters.first())
            .map(|s| s.as_str())
            .unwrap_or("WLAN 适配器");
        canvas.draw_popup_button(
            dd_r,
            9.0,
            cur_lbl,
            dd.open_progress > 0.15,
            palette,
            dd_hov,
            p,
        );
        cur_y += quick_list_adapter_bar_h_dip(Some(dd));
    }
    if let Some((msg, is_err)) = status_banner {
        let bh = quick_list_status_banner_h_dip(true);
        let br = RectF::new(pad, cur_y, inner_w, (bh - 6.0).max(24.0));
        canvas.draw_banner(
            br,
            9.0,
            if is_err {
                "状态提示"
            } else {
                "连接状态"
            },
            msg,
            if is_err {
                BannerTone::Warning
            } else {
                BannerTone::Info
            },
            palette,
            p,
        );
        cur_y += bh;
    }

    if let Some(form) = wifi_form
        && form.anchor_item_idx.is_none()
    {
        let fh = quick_list_wifi_form_h_dip(Some(form));
        let box_r = RectF::new(pad, cur_y, inner_w, (fh - 8.0).max(80.0));
        canvas.draw_card_rounded(box_r, 12.0, palette, 0.0, 0.0, p);
        canvas.draw_text(
            &form.header,
            RectF::new(pad + 10.0, cur_y + 6.0, inner_w - 20.0, 18.0),
            TextStyle::BodyBold,
            palette.text_primary.with_alpha(p),
        );
        let mut iy = popup_ink::form_start(box_r, false, form.expand_progress);
        if form.is_hidden {
            let ssid_r = RectF::new(pad + 10.0, iy, inner_w - 20.0, 28.0);
            canvas.draw_text_field(
                ssid_r,
                7.0,
                &form.ssid,
                "输入隐藏网络名称 (SSID)",
                form.focus_field == 0,
                palette,
                p,
            );
            iy += 34.0;
        }
        let pw_r = RectF::new(pad + 10.0, iy, inner_w - 64.0, 28.0);
        let masked: String = if form.show_password {
            form.password.clone()
        } else {
            "•".repeat(form.password.chars().count())
        };
        canvas.draw_text_field(
            pw_r,
            7.0,
            &masked,
            "输入网络安全密钥",
            form.focus_field == 1,
            palette,
            p,
        );
        let eye_r = RectF::new(w - pad - 50.0, iy, 40.0, 28.0);
        let eh = smooth_hover(
            0,
            118u32,
            hovered_action == QuickListAction::WifiToggleShowPassword,
        );
        canvas.draw_button_rounded(
            eye_r,
            7.0,
            if form.show_password { "隐" } else { "显" },
            ButtonTone::Secondary,
            palette,
            eh,
            0.0,
            p,
        );
        iy += 34.0;
        let cb_r = RectF::new(pad + 10.0, iy, inner_w - 20.0, 22.0);
        let ch = smooth_hover(
            0,
            119u32,
            hovered_action == QuickListAction::WifiToggleAutoConnect,
        );
        canvas.draw_checkbox(
            cb_r,
            "自动连接",
            if form.auto_connect { 1.0 } else { 0.0 },
            false,
            palette,
            ch,
            p,
        );
        iy += 28.0;
        let mid = (pad + 10.0 + w - pad - 10.0) * 0.5;
        let ok_r = RectF::new(pad + 10.0, iy, mid - 4.0 - (pad + 10.0), 28.0);
        let can_r = RectF::new(mid + 4.0, iy, (w - pad - 10.0) - (mid + 4.0), 28.0);
        let oh = smooth_hover(
            0,
            120u32,
            hovered_action == QuickListAction::WifiSubmitConnect,
        );
        let kh = smooth_hover(0, 121u32, hovered_action == QuickListAction::WifiCancelForm);
        canvas.draw_button_rounded(
            ok_r,
            8.0,
            if form.connecting {
                "连接中…"
            } else {
                "连接"
            },
            ButtonTone::Tinted,
            palette,
            oh,
            0.0,
            p,
        );
        canvas.draw_button_rounded(
            can_r,
            8.0,
            "取消",
            ButtonTone::Secondary,
            palette,
            kh,
            0.0,
            p,
        );
        cur_y += fh;
    }

    let foot_top = y0 + full_h - pad - 30.0;
    let list_top = cur_y;
    let list_bottom = (foot_top - 8.0).max(list_top);
    let list_clip = RectF::new(pad, list_top, inner_w, (list_bottom - list_top).max(1.0));
    canvas.push_clip(list_clip);
    if items.is_empty() {
        canvas.draw_text_centered(
            if loading {
                "正在扫描…"
            } else {
                empty_label
            },
            list_clip,
            TextStyle::Body,
            palette.text_secondary.with_alpha(p),
        );
    } else {
        let mut row_y = list_top - scroll_y_dip;
        for (i, item) in items.iter().enumerate() {
            let rh = quick_list_item_h_dip_ex(i, item, wifi_form);
            let rt = row_y;
            row_y += rh;
            if rt + rh < list_top || rt > list_bottom {
                continue;
            }
            if item.is_section_header {
                canvas.draw_text(
                    &item.title,
                    RectF::new(pad + 4.0, rt + 4.0, inner_w - 8.0, (rh - 6.0).max(14.0)),
                    TextStyle::Caption,
                    palette.text_secondary.with_alpha(p),
                );
                continue;
            }
            let r = RectF::new(pad, rt, inner_w, (rh - 6.0).max(28.0));

            if let Some(form) = wifi_form
                && form.anchor_item_idx == Some(i)
                && form.expand_progress > 0.01
            {
                let fep = form.expand_progress.clamp(0.0, 1.0);
                let card_bg = palette.card_bg.with_alpha((0.20 + 0.80 * fep) * p);
                canvas.fill_rounded(r, 12.0, card_bg);
                let border_c = palette.card_border_hover.mul_alpha(fep * p);
                canvas.stroke_rounded(r, 12.0, 1.0, border_c);
                canvas.push_clip(r);
                canvas.draw_text(
                    &form.header,
                    RectF::new(r.x + 12.0, r.y + 8.0, (r.w - 24.0).max(60.0), 19.0),
                    TextStyle::BodyBold,
                    palette.text_primary.with_alpha(p),
                );
                let fa = ((fep - 0.12) / 0.88).clamp(0.0, 1.0) * p;
                if fa > 0.01 {
                    let mut iy = popup_ink::form_start(r, true, fep);
                    if form.is_hidden {
                        let ssid_r = RectF::new(r.x + 10.0, iy, (r.w - 20.0).max(80.0), 28.0);
                        canvas.draw_text_field(
                            ssid_r,
                            7.0,
                            &form.ssid,
                            "输入隐藏网络名称 (SSID)",
                            form.focus_field == 0,
                            palette,
                            fa,
                        );
                        iy += 34.0;
                    }

                    let proto_r = RectF::new(r.x + 10.0, iy, (r.w - 20.0).max(80.0), 26.0);
                    let ph_proto = smooth_hover(
                        0,
                        126u32,
                        hovered_action == QuickListAction::WifiCycleProtocol,
                    );
                    let proto_lbl = format!("安全协议 · {}", form.protocol_label);
                    canvas
                        .draw_popup_button(proto_r, 7.0, &proto_lbl, false, palette, ph_proto, fa);
                    iy += 32.0;
                    if form.needs_password {
                        let pw_r = RectF::new(r.x + 10.0, iy, (r.w - 64.0).max(60.0), 28.0);
                        let masked: String = if form.show_password {
                            form.password.clone()
                        } else {
                            "•".repeat(form.password.chars().count())
                        };
                        canvas.draw_text_field(
                            pw_r,
                            7.0,
                            &masked,
                            "输入网络安全密钥",
                            form.focus_field == 1,
                            palette,
                            fa,
                        );
                        let eye_r = RectF::new(r.x + r.w - 50.0, iy, 40.0, 28.0);
                        let eh = smooth_hover(
                            0,
                            118u32,
                            hovered_action == QuickListAction::WifiToggleShowPassword,
                        );
                        canvas.draw_button_rounded(
                            eye_r,
                            7.0,
                            if form.show_password { "隐" } else { "显" },
                            ButtonTone::Secondary,
                            palette,
                            eh,
                            0.0,
                            fa,
                        );
                        iy += 34.0;
                    }
                    let cb_r = RectF::new(r.x + 10.0, iy, (r.w - 20.0).max(80.0), 22.0);
                    let ch = smooth_hover(
                        0,
                        119u32,
                        hovered_action == QuickListAction::WifiToggleAutoConnect,
                    );
                    canvas.draw_checkbox(
                        cb_r,
                        "自动连接",
                        if form.auto_connect { 1.0 } else { 0.0 },
                        false,
                        palette,
                        ch,
                        fa,
                    );
                    iy += 28.0;
                    let ok_r = RectF::new(r.x + 10.0, iy, (r.w - 20.0).max(80.0), 28.0);
                    let oh = smooth_hover(
                        0,
                        120u32,
                        hovered_action == QuickListAction::WifiSubmitConnect,
                    );
                    canvas.draw_button_rounded(
                        ok_r,
                        8.0,
                        if form.connecting {
                            "连接中…"
                        } else {
                            "连接"
                        },
                        ButtonTone::Primary,
                        palette,
                        oh,
                        0.0,
                        fa,
                    );
                }
                canvas.pop_clip();
                continue;
            }
            let ep = item.expand_progress.clamp(0.0, 1.0);
            let show_inline_sec = item.action_primary.is_none() && item.secondary_label.is_some();
            if item.action_primary.is_some() {
                let over = hovered_action == QuickListAction::SelectItem(i);
                let key = (127u32 << 10) | (i as u32 & 0x3ff);
                let hover = smooth_hover(1, key, over);
                let down = smooth_hover(1, key + 1024, over && pressed);
                let head = RectF::new(r.x, r.y, r.w, QUICK_LIST_ROW_H_DIP - 6.0);
                crate::control_panel::WirelessRow {
                    title: &item.title,
                    detail: &item.subtitle,
                    info: item.wifi.unwrap_or_default(),
                    connected: item.active,
                    selected: item.selected,
                }
                .draw(canvas, palette, head, (hover, down, p), false);
            } else {
                let over=hovered_action==QuickListAction::SelectItem(i);
                let hover=smooth_hover(1,(127u32 << 10) | (i as u32 & 0x3ff),over);
                let down=smooth_hover(1,(128u32 << 10) | (i as u32 & 0x3ff),over && pressed);
                if item.active {
                    canvas.fill_rounded(r,7.,crate::control_panel::connected_surface(palette,hover).mul_alpha(p));
                    canvas.draw_borderless_proximity_glow(r,7.,palette,hover,p);
                } else {
                    if ep > 0.02 {
                        let exp_bg = palette.accent_soft.mul_alpha(0.45 * ep * p);
                        canvas.fill_rounded(r, 10.0, exp_bg);
                    }
                    canvas.draw_borderless_proximity_glow(r, 10.0, palette, hover, p);
                }
                canvas.draw_flat_feedback(r,7.,palette,crate::flat_app::Feedback::new(hover,down),p);

                let text_w = if show_inline_sec {
                    (r.w - 86.0).max(60.0)
                } else {
                    (r.w - 24.0).max(60.0)
                };
                canvas.draw_text(
                    &canvas.fit_label(&item.title,text_w,if item.active{TextStyle::BodyBold}else{TextStyle::Body}),
                    RectF::new(r.x + 12.0, r.y + 5.0, text_w, 19.0),
                    if item.active {
                        TextStyle::BodyBold
                    } else {
                        TextStyle::Body
                    },
                    if item.active {
                        palette.success.lerp(palette.text_primary,if palette.is_dark {0.}else{0.34}).with_alpha(p)
                    } else {
                        palette.text_primary.with_alpha(p)
                    },
                );
                if !item.subtitle.is_empty() {
                    canvas.draw_text(
                        &item.subtitle,
                        RectF::new(r.x + 12.0, r.y + 24.0, text_w, 16.0),
                        TextStyle::Caption,
                        palette.text_secondary.with_alpha(p),
                    );
                }
            }

            if ep > 0.03
                && let Some(ref primary_lbl) = item.action_primary
            {
                let drawer_alpha = ((ep - 0.08) / 0.92).clamp(0.0, 1.0) * p;
                if drawer_alpha > 0.01 {
                    let div_y = r.y + QUICK_LIST_ROW_H_DIP - 4.0;
                    let div_c = if palette.is_dark {
                        Rgba::new(1.0, 1.0, 1.0, 0.06 * drawer_alpha)
                    } else {
                        Rgba::new(0.0, 0.0, 0.0, 0.06 * drawer_alpha)
                    };
                    canvas.fill_rect(
                        RectF::new(r.x + 12.0, div_y, (r.w - 24.0).max(20.0), 1.0),
                        div_c,
                    );

                    let (pri_r, secondary) =
                        popup_ink::drawer_buttons(r, ep, item.secondary_label.is_some());
                    let is_pri_hov = hovered_action == QuickListAction::PrimaryAction(i);
                    let ph = smooth_hover(1, (125u32 << 10) | (i as u32 & 0x3FF), is_pri_hov);
                    let pri_tone = if item.active {
                        ButtonTone::Secondary
                    } else {
                        ButtonTone::Primary
                    };
                    if let (Some(sec_lbl), Some(sec_r)) = (&item.secondary_label, secondary) {
                        let is_sec_hov = hovered_action == QuickListAction::SecondaryItem(i);
                        let sh = smooth_hover(1, (122u32 << 10) | (i as u32 & 0x3FF), is_sec_hov);
                        let sec_tone = if sec_lbl == "忘记" {
                            ButtonTone::Danger
                        } else {
                            ButtonTone::Secondary
                        };
                        canvas.draw_button_rounded(
                            pri_r,
                            8.0,
                            primary_lbl,
                            pri_tone,
                            palette,
                            ph,
                            press_progress(1373,pressed && is_pri_hov),
                            drawer_alpha,
                        );
                        canvas.draw_button_rounded(
                            sec_r,
                            7.0,
                            sec_lbl,
                            sec_tone,
                            palette,
                            sh,
                            press_progress(1383,pressed && is_sec_hov),
                            drawer_alpha,
                        );
                    } else {
                        canvas.draw_button_rounded(
                            pri_r,
                            8.0,
                            primary_lbl,
                            pri_tone,
                            palette,
                            ph,
                            press_progress(1394,pressed && is_pri_hov),
                            drawer_alpha,
                        );
                    }
                }
            } else if show_inline_sec && let Some(ref sec) = item.secondary_label {
                let sb = popup_ink::inline_button(r);
                let is_sec_hov = hovered_action == QuickListAction::SecondaryItem(i);
                let sh = smooth_hover(1, (122u32 << 10) | (i as u32 & 0x3FF), is_sec_hov);
                canvas.draw_button_rounded(
                    sb,
                    7.0,
                    sec,
                    ButtonTone::Ghost,
                    palette,
                    sh,
                    press_progress(1410,pressed && is_sec_hov),
                    p,
                );
            }
        }
    }

    canvas.draw_ink_layer(ripples, palette, p, crate::RippleLayer::Top);
    let total_content_h = quick_list_content_h_dip_ex(items, wifi_form);
    let view_h = (list_bottom - list_top).max(1.0);
    if total_content_h > view_h + 2.0 && scrollbar_alpha > 0.02 {
        let max_s = (total_content_h - view_h).max(1.0);
        let frac = (scroll_y_dip / max_s).clamp(0.0, 1.0);
        let thumb_h = ((view_h / total_content_h) * view_h).clamp(24.0, view_h * 0.75);
        let thumb_y = list_top + frac * (view_h - thumb_h);
        let sb_c = if palette.is_dark {
            Rgba::new(1.0, 1.0, 1.0, 0.28 * scrollbar_alpha * p)
        } else {
            Rgba::new(0.0, 0.0, 0.0, 0.24 * scrollbar_alpha * p)
        };
        canvas.fill_rounded(RectF::new(w - 6.0, thumb_y, 3.0, thumb_h), 1.5, sb_c);
    }
    canvas.pop_clip();

    if let Some((msg, is_err, ta)) = top_toast
        && ta > 0.02
    {
        let tr = RectF::new(pad + 16.0, y0 + 44.0, (inner_w - 32.0).max(80.0), 26.0);
        canvas.draw_badge(
            tr,
            msg,
            if is_err {
                Rgba::new(0.85, 0.22, 0.22, 0.92)
            } else {
                palette.accent.with_alpha(0.92)
            },
            if is_err {
                Rgba::new(1., 1., 1., 1.)
            } else {
                palette.text_on_accent
            },
            p * ta,
        );
    }

    let foot = RectF::new(pad, foot_top, inner_w, 30.0);
    let is_foot_hov = hovered_action == QuickListAction::OpenSettings;
    let fh = smooth_hover(0, 123u32, is_foot_hov);
    canvas.draw_button_rounded(
        foot,
        9.0,
        footer_label,
        ButtonTone::Secondary,
        palette,
        fh,
        press_progress(1465,pressed && is_foot_hov),
        p,
    );

    if let (Some(dd), Some(btn_y)) = (adapter_dd, adapter_dd_btn_y)
        && dd.adapters.len() >= 2
        && dd.open_progress > 0.02
    {
        let ep = dd.open_progress.clamp(0.0, 1.0);
        let menu_r = popup_ink::adapter_menu(pad, btn_y, inner_w, dd);
        let menu_bg = palette.sidebar_bg.with_alpha(0.97 * ep * p);
        canvas.fill_rounded(menu_r, 12.0, menu_bg);
        canvas.stroke_rounded(
            menu_r,
            12.0,
            1.0,
            palette.card_border.with_alpha(0.95 * ep * p),
        );
        canvas.push_clip(menu_r);
        for (idx, name) in dd.adapters.iter().enumerate() {
            let or = popup_ink::adapter_option(menu_r, idx);
            let is_sel = idx == dd.selected_idx;
            let is_hov = hovered_action == QuickListAction::SelectAdapter(idx);
            if is_sel {
                canvas.fill_rounded(or, 8.0, palette.accent_soft.mul_alpha(ep * p));
            } else if is_hov {
                let hc = palette.accent_soft.mul_alpha(0.50 * ep * p);
                canvas.fill_rounded(or, 8.0, hc);
            }
            let tc = if is_sel {
                palette.accent.with_alpha(ep * p)
            } else {
                palette.text_primary.with_alpha(ep * p)
            };
            canvas.draw_text(
                name,
                RectF::new(or.x + 10.0, or.y + 5.0, (or.w - 34.0).max(40.0), 19.0),
                if is_sel {
                    TextStyle::BodyBold
                } else {
                    TextStyle::Body
                },
                tc,
            );
            if is_sel {
                canvas.draw_text_centered(
                    "✓",
                    RectF::new(or.right() - 24.0, or.y + 4.0, 18.0, 20.0),
                    TextStyle::BodyBold,
                    palette.accent.with_alpha(ep * p),
                );
            }
        }
        canvas.pop_clip();
    }

    canvas.draw_ink_layer(ripples, palette, p, crate::RippleLayer::Overlay);
}

#[allow(clippy::too_many_arguments)]
fn detail_badge(canvas:&LumaCanvas,r:RectF,fg:Rgba,hover:f32){
    let target=detail_target(r);
    let cx=target.x+target.w*0.5;
    let cy=target.y+target.h*0.5;
    let badge=RectF::new(cx-10.,cy-10.,20.,20.);
    canvas.fill_rounded(badge,10.,fg.mul_alpha(0.11+0.11*hover));
    canvas.draw_chevron(cx+hover,cy,7.,0.,1.55,fg);
}

// 使用相同的字形格式测量和绘制，避免 Caption 按正文粗体输出。
fn centered_tile_text(canvas:&LumaCanvas, text:&str, r:RectF, style:TextStyle, fg:Rgba) {
    if text.is_empty() { return; }
    let text=canvas.fit_label(text,(r.w-2.).max(0.),style);
    let margin=((r.w-canvas.measure_text_width(&text,style))*0.5).max(0.);
    canvas.draw_text_vcenter(&text,RectF::new(r.x+margin,r.y,r.w-margin,r.h),style,fg);
}

fn draw_tile(
    canvas: &LumaCanvas,
    palette: &LumaPalette,
    tile: &CcTileVisual,
    tile_r: RectF,
    hov: f32,
    act_t: f32,
    pr: f32,
    a0: f32,
    hide_title: bool,
    arr_hov: f32,
    split: bool,
) {
    canvas.with_press(tile_r,pr,||{
    let drawn_r = tile_r;

    let tile_bg=palette.card_bg.lerp(palette.card_hover,hov).lerp(palette.accent,0.15*act_t).lerp(crate::Rgba::new(0.,0.,0.,1.),0.09*pr).mul_alpha(a0);
    let tile_border=palette.card_border.lerp(palette.card_border_hover,hov).mul_alpha(a0);
    let fg_main=palette.text_primary.mul_alpha(a0);
    let fg_sub=palette.text_secondary.lerp(palette.text_primary,0.38*act_t).mul_alpha(a0);
    let icon_fg=fg_main.lerp(palette.accent.mul_alpha(a0),act_t);
    canvas.fill_rounded(drawn_r, 12.0, tile_bg);
    canvas.stroke_rounded(drawn_r, 12.0, 1.0, tile_border);
    canvas.draw_proximity_reveal(drawn_r, 12.0, palette, a0, false);

    // 中等方卡保留图标与状态的纵向层次，宽大卡才使用横排大标题。
    if drawn_r.h > 88. && (drawn_r.w < 211. || drawn_r.h > drawn_r.w*0.8) {
        let sub = split && tile_has_subpage(&tile.id);
        let cx=drawn_r.x+drawn_r.w*0.5;
        let cy=drawn_r.y+drawn_r.h*0.5;
        let icon=(drawn_r.h*0.23).clamp(22.,34.);
        draw_shell_tile_icon(canvas,&tile.id,cx,cy-20.,icon,icon_fg);
        if !hide_title {
            centered_tile_text(canvas,&tile.label,RectF::new(drawn_r.x+8.,cy+2.,drawn_r.w-16.,20.),TextStyle::BodyBold,fg_main);
            centered_tile_text(canvas,&tile.subtitle,RectF::new(drawn_r.x+9.,cy+23.,drawn_r.w-18.,18.),TextStyle::Caption,fg_sub);
        }
        if sub { detail_badge(canvas,drawn_r,fg_main,arr_hov); }
        return;
    }
    if tile_r.h > 88.0 {
        let cy = drawn_r.y + drawn_r.h * 0.5;
        draw_shell_tile_icon(canvas, &tile.id, drawn_r.x + 34.0, cy, 31.0, icon_fg);
        if !hide_title {
            canvas.draw_text(
                &canvas.fit_label(&tile.label,drawn_r.w-104.,TextStyle::Heading),
                RectF::new(
                    drawn_r.x + 66.0,
                    cy - 22.0,
                    (drawn_r.w - 104.0).max(20.0),
                    23.0,
                ),
                TextStyle::Heading,
                fg_main,
            );
            canvas.draw_text(
                &canvas.fit_label(&tile.subtitle,drawn_r.w-104.,TextStyle::Body),
                RectF::new(
                    drawn_r.x + 66.0,
                    cy + 3.0,
                    (drawn_r.w - 104.0).max(20.0),
                    20.0,
                ),
                TextStyle::Body,
                fg_sub,
            );
        }
        if split && tile_has_subpage(&tile.id) {
            detail_badge(canvas,drawn_r,fg_main,arr_hov);
        }
        return;
    }
    let ix = drawn_r.x + 22.0;
    let iy = drawn_r.y + drawn_r.h * 0.5;
    let ic_on = palette.accent.mul_alpha(a0);
    let ic_off = palette.text_secondary.mul_alpha(a0);
    match tile.id.as_str() {
        "wifi" => crate::icons::d2d::draw_wifi_icon(canvas, ix, iy, 18.0, act_t, ic_on, ic_off),
        "bluetooth" => {
            crate::icons::d2d::draw_bluetooth_icon(canvas, ix, iy, 17.0, act_t, ic_on, ic_off)
        }
        "night_light" | "dnd" => crate::icons::d2d::draw_focus_moon_icon(
            canvas,
            ix,
            iy,
            18.0,
            act_t,
            ic_on,
            palette.text_primary.mul_alpha(a0),
        ),
        "theme" => crate::icons::d2d::draw_sun_icon(canvas, ix, iy, 17.0, act_t, ic_on, ic_off),
        _ => draw_shell_tile_icon(canvas, &tile.id, ix, iy, 16.5, icon_fg),
    }

    let has_sub = split && tile_has_subpage(&tile.id);
    let text_w = (drawn_r.w - 46.0 - if has_sub { 35.0 } else { 8.0 }).max(1.0);
    let label_style=if canvas.measure_text_width(&tile.label,TextStyle::BodyBold)>text_w {TextStyle::Caption}else{TextStyle::BodyBold};
    let label=canvas.fit_label(&tile.label,text_w,label_style);
    if tile.subtitle.is_empty() {
        if !hide_title {
            canvas.draw_text(
                &label,
                RectF::new(
                    drawn_r.x + 42.0,
                    drawn_r.y + (drawn_r.h - 18.0) * 0.5,
                    text_w,
                    18.0,
                ),
                label_style,
                fg_main,
            );
        }
    } else {
        if !hide_title {
            canvas.draw_text(
                &label,
                RectF::new(
                    drawn_r.x + 42.0,
                    drawn_r.y + (drawn_r.h - 36.0) * 0.5,
                    text_w,
                    18.0,
                ),
                label_style,
                fg_main,
            );
        }
        canvas.draw_text(
            &canvas.fit_label(&tile.subtitle,text_w,TextStyle::Caption),
            RectF::new(
                drawn_r.x + 42.0,
                drawn_r.y + (drawn_r.h + 2.0) * 0.5,
                text_w,
                15.0,
            ),
            TextStyle::Caption,
            fg_sub,
        );
    }
    if has_sub {
        detail_badge(canvas,drawn_r,fg_main,arr_hov);
    }
    });
}

#[allow(clippy::too_many_arguments)]
pub fn render_compact_control_center(
    canvas: &LumaCanvas,
    palette: &LumaPalette,
    bounds: RectF,
    tiles: &[CcTileVisual; 4],
    levels: [f32; 2],
    dragging: [bool; 2],
    deck: &mut crate::HoverDeck<u32>,
    base: u32,
    alpha: f32,
) -> [RectF; 6] {
    let mut regions = [RectF::default(); 6];
    let w = ((bounds.w - 36.0) * 0.5).max(1.0);
    for (i, tile) in tiles.iter().enumerate() {
        let id = base + i as u32;
        let r = RectF::new(
            bounds.x + 12.0 + (i % 2) as f32 * (w + 12.0),
            bounds.y + 12.0 + (i / 2) as f32 * 52.0,
            w,
            44.0,
        );
        let (t, _) = deck.toggle_state(id, tile.active);
        draw_tile(
            canvas,
            palette,
            tile,
            r,
            deck.hover_amount(id),
            t,
            deck.press_amount(id),
            alpha,
            false,
            0.0,
            false,
        );
        regions[i] = r;
    }
    for (i, level) in levels.into_iter().enumerate() {
        let r = RectF::new(
            bounds.x + 48.0,
            bounds.y + 120.0 + i as f32 * 30.0,
            (bounds.w - 64.0).max(1.0),
            20.0,
        );
        let icon = if i == 0 {
            crate::icons::d2d::draw_volume_icon
        } else {
            crate::icons::d2d::draw_sun_icon
        };
        icon(
            canvas,
            bounds.x + 24.0,
            r.y + 10.0,
            16.0,
            level,
            palette.accent.mul_alpha(alpha),
            palette.text_muted.mul_alpha(alpha),
        );
        canvas.draw_slider(
            r,
            level,
            palette,
            deck.hover_amount(base + 10 + i as u32),
            dragging[i],
            alpha,
        );
        regions[4 + i] = r;
    }
    regions
}

fn draw_transport(
    canvas: &LumaCanvas,
    r: RectF,
    act: ControlCenterAction,
    playing: bool,
    color: Rgba,
) {
    use windows::Win32::Graphics::Direct2D::{
        Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED},
        D2D1_ELLIPSE,
    };
    let x = r.x + r.w * 0.5;
    let y = r.y + r.h * 0.5;
    if act == ControlCenterAction::MediaPlayPause && playing {
        for left in [x - 4.5, x + 1.5] {
            canvas.fill_rounded(RectF::new(left, y - 5.5, 3.0, 11.0), 1.0, color);
        }
        return;
    }
    let dir = if act == ControlCenterAction::MediaPrev {
        -1.0
    } else {
        1.0
    };
    let edge = act != ControlCenterAction::MediaPlayPause;
    if edge {
        canvas.fill_rounded(
            RectF::new(x + dir * 5.0 - 1.0, y - 5.5, 2.0, 11.0),
            0.8,
            color,
        );
    }
    let point = |dx: f32, dy: f32| {
        let mut p = D2D1_ELLIPSE::default().point;
        p.X = x + dir * dx;
        p.Y = y + dy;
        p
    };
    let left = if edge { -5.5 } else { -3.7 };
    let right = if edge { 3.0 } else { 5.8 };
    unsafe {
        if let Ok(path) = canvas.factory.CreatePathGeometry()
            && let Ok(sink) = path.Open()
        {
            sink.BeginFigure(point(left, -5.5), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(point(right, 0.0));
            sink.AddLine(point(left, 5.5));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                canvas.brush.SetColor(&color.to_d2d());
                canvas.target.FillGeometry(&path, &canvas.brush, None);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_grid_tile(canvas:&LumaCanvas,palette:&LumaPalette,tile:&CcTileVisual,i:usize,tile_r:RectF,
    hovered_action:ControlCenterAction,pressed:bool,a0:f32,hide_src_title_idx:Option<usize>){
    let is_hov = hovered_action == ControlCenterAction::CcGridTile(i);
    let is_arr_hov = hovered_action == ControlCenterAction::CcTileArrow(i);
    let hov = smooth_hover(1, 200u32 + i as u32, is_hov || is_arr_hov);
    let act_t = smooth_hover(1, 240u32 + i as u32, tile.active);
    let pr = press_progress(100+i as u32,pressed && (is_hov || is_arr_hov));
    let sub=tile_has_subpage(&tile.id);
    if let Some(grid)=compact_tile(tile_r,sub) {
        canvas.with_press(tile_r,pr,||{
        let r=tile_r;
        let bg=palette.card_bg.lerp(palette.card_hover,hov).lerp(palette.accent,0.15*act_t).lerp(crate::Rgba::new(0.,0.,0.,1.),0.09*pr);
        let fg=palette.text_primary.mul_alpha(a0);
        canvas.fill_rounded(r,9.,bg.mul_alpha(a0));
        canvas.draw_proximity_reveal(r,9.,palette,a0,false);
        draw_shell_tile_icon(canvas,&tile.id,grid.icon.0,grid.icon.1,if grid.subtitle.is_some(){25.}else{19.},fg.lerp(palette.accent.mul_alpha(a0),act_t));
        if sub {detail_badge(canvas,r,fg,smooth_hover(1,280+i as u32,is_arr_hov));}
        if hide_src_title_idx!=Some(i){
            centered_tile_text(canvas,&tile.label,grid.title,TextStyle::Caption,fg);
            if let Some(subtitle)=grid.subtitle {
                centered_tile_text(canvas,&tile.subtitle,subtitle,TextStyle::Caption,fg.mul_alpha(0.78));
            }
        }
        });
        return;
    }
    draw_tile(
        canvas,
        palette,
        tile,
        tile_r,
        hov,
        act_t,
        pr,
        a0,
        hide_src_title_idx == Some(i),
        smooth_hover(1, 280u32 + i as u32, is_arr_hov),
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_level_card(canvas:&LumaCanvas,palette:&LumaPalette,layout:ControlLayout,
    brightness_sliders:&[(String,f32)],volume:f32,muted:bool,i:usize,r:RectF,track:RectF,
    hovered_action:ControlCenterAction,pressed:bool,a0:f32,editing:bool){
    let Some(board)=layout.board else{return};
    let c=board.presentation(BASE+i);
    if i>layout.monitors || i>brightness_sliders.len(){return}
    let audio=i==layout.monitors;
    let (name,value)=if audio{(if layout.audio_unavailable{"无音频输出"}else if muted{"已静音"}else{"声音"},volume)}
        else{(brightness_sliders[i].0.as_str(),brightness_sliders[i].1)};
    let value=value.clamp(0.,1.);
    let level=if audio && (muted||layout.audio_unavailable){0.}else{value};
    let hover=hovered_action==ControlCenterAction::LevelPage(Some(i))||matches!(hovered_action,ControlCenterAction::MonitorBrightnessSlider(j,_) if i==j)
        || audio && matches!(hovered_action,ControlCenterAction::VolumeSlider(_)|ControlCenterAction::OpenVolumeMixer|ControlCenterAction::ToggleVolumeMute);
    let t=smooth_hover(13,300+i as u32,hover);
    let a=a0*if audio&&layout.audio_unavailable{0.55}else{1.};
    canvas.fill_rounded(r,10.,palette.card_bg.lerp(palette.card_hover,t).mul_alpha(a));
    let center=r.x+r.w*0.5;
    if c.fill() && !c.small(){
        let fill=if c.vertical(){RectF::new(r.x,r.bottom()-r.h*level,r.w,r.h*level)}
            else{RectF::new(r.x,r.y,r.w*level,r.h)};
        canvas.push_clip(fill);
        canvas.fill_rounded(r,10.,palette.accent.mul_alpha(a*0.48));
        canvas.pop_clip();
    }
    canvas.draw_proximity_reveal(r,10.,palette,a,false);
    let compact=c.small()||c.vertical()||r.w<114.;
    let gap=if editing{10.}else{0.};
    let ix=if compact{center}else{r.x+21.+gap};
    let iy=if c.small(){r.y+r.h*0.5-9.}else if compact{r.y+17.}else{r.y+16.};
    if audio{
        draw_luma_icon(canvas,if muted{LumaIcon::VolumeMuted}else{LumaIcon::Volume},ix,iy,19.,palette.text_primary.mul_alpha(a));
    }else{
        crate::icons::d2d::draw_sun_icon(canvas,ix,iy,19.,value,palette.accent.mul_alpha(a),palette.text_primary.mul_alpha(a));
    }
    let pct=if layout.detail.is_some()&&r.h>=132.{if audio{"混音器 ›".to_owned()}else{String::new()}}else{format!("{}%{}",(level*100.).round() as u32,if audio&&!compact{" ›"}else{""})};
    if compact{
        let caption=if audio||layout.monitors==1{pct}else{format!("{} · {}",i+1,pct)};
        canvas.draw_text_centered(&caption,RectF::new(r.x,iy+10.,r.w,18.),TextStyle::Caption,palette.text_primary.mul_alpha(a));
    }else{
        let large=r.h>98. && layout.detail.is_none();
        let name=if !audio && r.w<240.{format!("亮度 {}",i+1)}else{name.to_owned()};
        canvas.draw_text(&canvas.fit_label(&name,(r.w-96.-gap).max(1.),TextStyle::Caption),RectF::new(r.x+38.+gap,iy-10.,(r.w-96.-gap).max(1.),21.),TextStyle::Caption,palette.text_primary.mul_alpha(a));
        if large {
            canvas.draw_text_centered(&pct,RectF::new(r.x+8.,r.y+r.h*0.46-14.,r.w-16.,28.),TextStyle::Heading,palette.text_primary.mul_alpha(a));
        } else {
            canvas.draw_text_centered(&pct,RectF::new(r.right()-58.,iy-10.,54.,21.),TextStyle::Caption,palette.text_primary.mul_alpha(a));
        }
    }
    if layout.detail==Some(i)&&r.h>=132.{
        let cy=r.y+r.h*0.43;
        let accent=palette.accent.mul_alpha(a);
        if audio{draw_luma_icon(canvas,if muted{LumaIcon::VolumeMuted}else{LumaIcon::Volume},center,cy-16.,36.,accent)}
        else{crate::icons::d2d::draw_sun_icon(canvas,center,cy-16.,38.,value,accent,palette.text_primary.mul_alpha(a));}
        canvas.draw_text_centered(&format!("{:.0}%",level*100.),RectF::new(r.x,cy+8.,r.w,28.),TextStyle::Heading,palette.text_primary.mul_alpha(a));
    }
    if !c.fill()&&!c.small(){
        if c.vertical(){
            let a=a*((track.h-15.)/30.).clamp(0.,1.);
            let y=track.bottom()-track.h*level;
            canvas.draw_line(center,track.y,center,track.bottom(),4.,palette.card_border_hover.mul_alpha(a));
            canvas.draw_line(center,y,center,track.bottom(),4.,palette.accent.mul_alpha(a));
            canvas.fill_rounded(RectF::new(center-6.,y-6.,12.,12.),6.,palette.text_primary.mul_alpha(a));
        }else{canvas.draw_slider(track,level,palette,t,pressed&&hover,a*((r.w-110.)/42.).clamp(0.,1.));}
    }
}

fn draw_level_footer(canvas:&LumaCanvas,palette:&LumaPalette,layout:ControlLayout,i:usize,hovered_action:ControlCenterAction,pressed:bool,p_cc:f32){
        let (pad,hdr_y,w)=(CONTROL_CENTER_PAD_DIP,layout.header(),layout.width);
        let back=RectF::new(pad,hdr_y,76.,30.);
        let hot=hovered_action==ControlCenterAction::LevelPage(None);
        canvas.draw_button_rounded(back,9.,"‹  返回",ButtonTone::Ghost,palette,smooth_hover(22,30,hot),press_progress(30,hot&&pressed),p_cc);
        canvas.draw_text(if i==layout.monitors{"调节音量"}else{"调节亮度"},RectF::new(pad+88.,hdr_y+3.,w-pad-100.,24.),TextStyle::Heading,palette.text_primary.mul_alpha(p_cc));
}
fn draw_pool_card(canvas:&LumaCanvas,palette:&LumaPalette,id:&str,label:&str,r:RectF,t:f32,alpha:f32){
    let bg=palette.card_bg.lerp(palette.card_hover,t);
    canvas.fill_rounded(r,9.,bg.mul_alpha(alpha));
    canvas.draw_proximity_reveal(r,9.,palette,alpha,false);
    let cx=r.x+r.w*0.5;
    if id=="volume"{draw_luma_icon(canvas,LumaIcon::Volume,cx,r.y+17.,19.,palette.accent.mul_alpha(alpha));}
    else if id.starts_with("brightness:"){crate::icons::d2d::draw_sun_icon(canvas,cx,r.y+17.,19.,0.7,palette.accent.mul_alpha(alpha),palette.text_secondary.mul_alpha(alpha));}
    else{draw_shell_tile_icon(canvas,id,cx,r.y+17.,19.,palette.accent.mul_alpha(alpha));}
    canvas.draw_text_centered(&canvas.fit_label(label,r.w-2.,TextStyle::Caption),RectF::new(r.x+1.,r.y+29.,r.w-2.,20.),TextStyle::Caption,palette.text_primary.mul_alpha(alpha));
}

#[allow(clippy::too_many_arguments)]
pub fn render_luma_control_center_modular(
    canvas: &LumaCanvas,
    palette: &LumaPalette,
    w: f32,
    h: f32,
    brightness_sliders: &[(String, f32)],
    volume: f32,
    muted: bool,
    media_playing: bool,
    tele: &ControlCenterTelemetry,
    extras: &ControlCenterExtras,
    tiles: &[CcTileVisual],
    lock_pending: bool,
    hovered_action: ControlCenterAction,
    pressed: bool,
    open_progress: f32,
    open_from_bottom: bool,
    active_tab: u8,
    tab_t: f32,
    ripples: &crate::RipplePool,
    subpage: Option<&ControlCenterSubpageVisual<'_>>,
) {
    let _ = (active_tab, tab_t, tele);
    let p = open_progress.clamp(0.0, 1.0);
    if p == 0.0 {
        return;
    }
    let sub_t = subpage.map(|s| s.progress.clamp(0.0, 1.0)).unwrap_or(0.0);
    let pad = CONTROL_CENTER_PAD_DIP;
    let inner_w = (w - pad * 2.0).max(1.0);
    let show_media = !extras.media_label.is_empty();
    let layout = ControlLayout::new(
        w,
        h,
        tiles.len(),
        brightness_sliders.len(),
        show_media,
        open_from_bottom,
    )
    .with_nav(&extras.nav);
    // 紧凑设备卡与网络页共用从原格覆盖主面的转场。
    if let Some(i)=layout.detail && extras.nav.detail_phase.value<0.999 {
        let t=extras.nav.detail_phase.value.clamp(0.,1.);
        let mut base=extras.clone();
        base.nav.detail=None;
        let normal=ControlLayout::new(w,h,tiles.len(),brightness_sliders.len(),show_media,open_from_bottom).with_nav(&base.nav);
        render_luma_control_center_modular(canvas,palette,w,h,brightness_sliders,volume,muted,media_playing,tele,&base,tiles,lock_pending,ControlCenterAction::None,false,p,open_from_bottom,active_tab,tab_t,ripples,None);
        let source=normal.tile(BASE+i);
        let cover=navigation::transition_rect(source,layout.panel_rect(p,1.),t);
        let card=navigation::transition_rect(source,layout.tile(BASE+i),t);
        let track=navigation::transition_rect(source,layout.slider(i),t);
        canvas.draw_flyout_glass_shell(cover,10.+6.*t,palette,p);
        let fade=((t-0.28)/0.72).clamp(0.,1.);
        // 中心图标只绘制一次，滑轨和次要操作随可用面积展开。
        let level=if i==layout.monitors{if muted{0.}else{volume}}else{brightness_sliders[i].1}.clamp(0.,1.);
        canvas.fill_rounded(card,10.,palette.card_bg.mul_alpha(p));
        let x=card.x+card.w*0.5;
        let y=card.y+card.h*(0.50-0.07*fade);
        let fg=palette.text_primary.lerp(palette.accent,fade).mul_alpha(p);
        let size=19.+17.*fade;
        if i==layout.monitors{
            draw_luma_icon(canvas,if muted{LumaIcon::VolumeMuted}else{LumaIcon::Volume},x,y-9.-7.*fade,size,fg);
        }else{
            crate::icons::d2d::draw_sun_icon(canvas,x,y-9.-7.*fade,size,level,fg,fg);
        }
        canvas.draw_text_centered(&format!("{:.0}%",level*100.),RectF::new(card.x,y+1.+7.*fade,card.w,18.+10.*fade),
            if fade>0.45{TextStyle::Heading}else{TextStyle::Caption},palette.text_primary.mul_alpha(p));
        if fade>0. && card.h>100.{
            canvas.draw_slider(track,level,palette,0.,false,p*fade);
        }
        if fade>0.65{
            let a=((fade-0.65)/0.35)*p;
            let label=if i==layout.monitors{"声音"}else{brightness_sliders[i].0.as_str()};
            canvas.draw_text(label,RectF::new(card.x+38.,card.y+6.,(card.w-96.).max(1.),21.),TextStyle::Caption,palette.text_primary.mul_alpha(a));
            if i==layout.monitors{canvas.draw_text_centered("混音器 ›",RectF::new(card.right()-58.,card.y+6.,54.,21.),TextStyle::Caption,palette.text_primary.mul_alpha(a));}
        }
        if t>0.75{
            draw_level_footer(canvas,palette,layout,i,ControlCenterAction::None,false,p*(t-0.75)*4.);
        }
        return;
    }
    let media_alpha = p * (1.0 - sub_t * 0.23);
    if show_media && media_alpha > 0.02 {
        if let Some(m_top) = layout.media_y {
            let m_card = RectF::new(1.0, m_top, (w - 2.0).max(80.0), 62.0);
            canvas.draw_flyout_glass_shell(m_card, 14.0, palette, media_alpha);
            canvas.push_clip(m_card);
            canvas.draw_ink_layer(ripples, palette, media_alpha, crate::RippleLayer::Base);
            canvas.pop_clip();
            canvas.draw_text(
                &extras.media_label,
                RectF::new(pad, m_top + 12.0, (w - pad * 2.0 - 102.0).max(60.0), 20.0),
                TextStyle::BodyBold,
                palette.text_primary.with_alpha(media_alpha),
            );
            canvas.draw_text(
                if media_playing {
                    "正在播放"
                } else {
                    "已暂停"
                },
                RectF::new(pad, m_top + 34.0, 100.0, 16.0),
                TextStyle::Caption,
                palette.text_secondary.with_alpha(media_alpha),
            );
            let m_btns = [
                ControlCenterAction::MediaPrev,
                ControlCenterAction::MediaPlayPause,
                ControlCenterAction::MediaNext,
            ];
            for (i, act) in m_btns.into_iter().enumerate() {
                let r = layout.media_button(i);
                let media_alpha = media_alpha * if layout.media_disabled[i] { 0.32 } else { 1.0 };
                let bh = smooth_hover(12, i as u32, hovered_action == act);
                let press=press_progress(40+i as u32,pressed && hovered_action==act);
                canvas.draw_glass_pill(r, 8.0, "", false, false, bh, press, palette, media_alpha);
                draw_transport(
                    canvas,
                    r.translate(0.0, press),
                    act,
                    media_playing,
                    palette.text_primary.mul_alpha(media_alpha),
                );
            }
        }
    }

    let shell = layout.panel_rect(p, 0.);
    if !(extras.nav.editing && extras.nav.gallery_visible()){
        canvas.draw_flyout_glass_shell(shell, 16.0, palette, p);
        canvas.draw_anchor_seam_glow(shell, open_from_bottom, palette, p);
    }
    if p < 0.12 {
        return;
    }
    canvas.push_clip(shell);
    let cc_vis = 1.0 - sub_t * 0.23;
    let p_cc = p * cc_vis;
    canvas.draw_ink_layer(ripples, palette, p_cc, crate::RippleLayer::Base);


    let hdr_y=layout.header();
    if let Some(i)=layout.detail{
        draw_level_footer(canvas,palette,layout,i,hovered_action,pressed,p_cc);
    }else if p_cc > 0.02 && !extras.nav.editing {
        let [set_r,lck_r]=layout.utility_buttons();
        let fw=set_r.w;
        let a0=p_cc;
            let s_hov = smooth_hover(
                0,
                131u32,
                hovered_action == ControlCenterAction::OpenSystemSettings,
            );
            let l_hov = smooth_hover(0, 132u32, hovered_action == ControlCenterAction::LockScreen);
            canvas.draw_button_rounded(
                set_r,
                10.0,
                "",
                ButtonTone::Ghost,
                palette,
                s_hov,
                press_progress(33,pressed && hovered_action==ControlCenterAction::OpenSystemSettings),
                a0,
            );
            draw_luma_icon(
                canvas,
                LumaIcon::Settings,
                set_r.x + 19.0,
                set_r.y + 16.0,
                13.5,
                palette.text_primary.with_alpha(0.88 * a0),
            );
            canvas.draw_text(
                if fw < 108.0 { "设置" } else { "Luma 设置" },
                RectF::new(set_r.x + 34.0, set_r.y + 7.0, (fw - 36.0).max(1.0), 18.0),
                TextStyle::Body,
                palette.text_primary.with_alpha(0.92 * a0),
            );

            canvas.draw_button_rounded(
                lck_r,
                10.0,
                "",
                if lock_pending {
                    ButtonTone::Danger
                } else {
                    ButtonTone::Ghost
                },
                palette,
                l_hov,
                press_progress(34,pressed && hovered_action==ControlCenterAction::LockScreen),
                a0,
            );
            let l_fg = if lock_pending {
                palette.danger.with_alpha(a0)
            } else {
                palette.text_primary.with_alpha(0.90 * a0)
            };
            draw_shell_tile_icon(canvas, "lock", lck_r.x + 19.0, lck_r.y + 16.0, 13.0, l_fg);
            canvas.draw_text(
                if fw < 104.0 {
                    if lock_pending { "确认" } else { "锁屏" }
                } else if lock_pending {
                    "再次锁屏"
                } else {
                    "锁定屏幕"
                },
                RectF::new(
                    lck_r.x + 33.0,
                    lck_r.y + 7.0,
                    (lck_r.w - 35.0).max(1.0),
                    18.0,
                ),
                TextStyle::Body,
                l_fg,
            );
        let srch = RectF::new(w - pad - 64.0, hdr_y, 30.0, 30.0);
        let edit = RectF::new(w - pad - 30.0, hdr_y, 30.0, 30.0);
        let sh = smooth_hover(0, 125u32, hovered_action == ControlCenterAction::OpenSearch);
        let eh = smooth_hover(
            0,
            126u32,
            hovered_action == ControlCenterAction::ToggleEditMode,
        );
        canvas.draw_button_rounded(
            srch,
            9.0,
            "",
            ButtonTone::Ghost,
            palette,
            sh,
            press_progress(31,pressed && hovered_action==ControlCenterAction::OpenSearch),
            p_cc,
        );
        draw_luma_icon(
            canvas,
            LumaIcon::Search,
            srch.x + 15.0,
            srch.y + 15.0,
            14.0,
            palette.text_primary.with_alpha((0.85 + sh * 0.15) * p_cc),
        );
        canvas.draw_button_rounded(
            edit,
            9.0,
            "✎",
            ButtonTone::Ghost,
            palette,
            eh,
            press_progress(32,pressed && hovered_action==ControlCenterAction::ToggleEditMode),
            p_cc,
        );
    }

    let body_clip=layout.viewport();
    canvas.push_clip(body_clip);
    let body_y_shift=layout.shift();
    let a0 = p_cc;
    let hide_src_title_idx = subpage.and_then(|sp| {
        if sp.progress > 0.02 {
            Some(sp.source_tile_idx)
        } else {
            None
        }
    });
    if a0 > 0.02 {


        let vis_tiles = tiles.len().min(layout.tiles);
        for (i, tile) in tiles.iter().take(vis_tiles).enumerate() {
            let mut tile_r = layout.tile(i).translate(0.0, body_y_shift - layout.shift());
            if let Some((_, x, y)) = extras.nav.positions.iter().find(|v| v.0 == tile.id) {
                tile_r.x = *x;
                tile_r.y = *y;
            }
            if extras.nav.floating(i){continue}
            draw_grid_tile(canvas,palette,tile,i,tile_r,hovered_action,pressed,a0,hide_src_title_idx);
        }

        if let Some(board)=layout.board{
            for i in 0..=layout.monitors {
                let c=board.presentation(BASE+i);
                if c.w==0{continue}
                let dy=body_y_shift-layout.shift();
                let r=layout.tile(BASE+i).translate(0.,dy);
                let track=layout.slider(i).translate(0.,dy);
                if extras.nav.floating(BASE+i){continue}
                draw_level_card(canvas,palette,layout,brightness_sliders,volume,muted,i,r,track,hovered_action,pressed,a0,extras.nav.editing);
            }
            canvas.draw_ink_layer(ripples,palette,a0,crate::RippleLayer::Mid);
        }else{
        let sliders_card_r = layout
            .slider_card()
            .translate(0., body_y_shift - layout.shift());
        canvas.draw_glass_group_card(sliders_card_r, 13.0, palette, a0);
        canvas.draw_ink_layer(ripples, palette, a0, crate::RippleLayer::Mid);
        canvas.draw_proximity_reveal(sliders_card_r, 13.0, palette, a0, false);

        for (mi, (name, ratio)) in brightness_sliders.iter().enumerate() {
            let sy = layout.slider(mi).y + body_y_shift - layout.shift() - 18.0;
            crate::icons::d2d::draw_sun_icon(
                canvas,
                pad + 13.0,
                sy + 8.0,
                14.0,
                *ratio,
                palette.accent.with_alpha(a0),
                palette.text_secondary.with_alpha(a0),
            );
            canvas.draw_text(
                name,
                RectF::new(pad + 26.0, sy, inner_w - 72.0, 16.0),
                TextStyle::Caption,
                palette.text_secondary.with_alpha(a0),
            );
            canvas.draw_text(
                &format!("{}%", (ratio * 100.0).round() as i32),
                RectF::new(w - pad - 44.0, sy, 38.0, 16.0),
                TextStyle::Caption,
                palette.text_primary.with_alpha(0.86 * a0),
            );
            let sr = layout
                .slider(mi)
                .translate(0.0, body_y_shift - layout.shift());
            let sh = smooth_hover(
                13,
                mi as u32,
                matches!(hovered_action, ControlCenterAction::MonitorBrightnessSlider(idx, _) if idx == mi),
            );
            canvas.draw_slider(sr, *ratio, palette, sh, pressed && sh > 0.5, a0);
        }

        let mh = smooth_hover(
            0,
            128u32,
            hovered_action == ControlCenterAction::ToggleVolumeMute,
        );
        let xh = smooth_hover(
            0,
            129u32,
            hovered_action == ControlCenterAction::OpenVolumeMixer,
        );
        let sy = layout.slider(layout.monitors).y + body_y_shift - layout.shift() - 18.0;
        let vol_icon = if muted {
            LumaIcon::VolumeMuted
        } else {
            LumaIcon::Volume
        };
        let vol_fg = if muted {
            palette.danger
        } else {
            palette.text_secondary.lerp(palette.text_primary, mh)
        };
        draw_luma_icon(
            canvas,
            vol_icon,
            pad + 13.0,
            sy + 8.0,
            13.5,
            vol_fg.with_alpha(a0),
        );
        canvas.draw_text(
            if layout.audio_unavailable {
                "无音频输出"
            } else if muted {
                "声音（已静音）"
            } else {
                "声音"
            },
            RectF::new(pad + 26.0, sy, (w - 114.0).max(1.0), 16.0),
            TextStyle::Caption,
            vol_fg.with_alpha(a0),
        );
        canvas.draw_text(
            &if layout.audio_unavailable {
                "设置 ›".to_string()
            } else {
                format!("{}% ›", (volume * 100.0).round() as i32)
            },
            RectF::new(w - pad - 50.0, sy, 44.0, 16.0),
            TextStyle::Caption,
            palette
                .text_secondary
                .lerp(palette.accent, xh)
                .with_alpha(a0),
        );
        let v_sr = layout
            .slider(brightness_sliders.len())
            .translate(0.0, body_y_shift - layout.shift());
        let vh = smooth_hover(
            0,
            130u32,
            matches!(hovered_action, ControlCenterAction::VolumeSlider(_)),
        );
        canvas.draw_slider(
            v_sr,
            if muted || layout.audio_unavailable {
                0.0
            } else {
                volume
            },
            palette,
            vh,
            pressed && vh > 0.5,
            if layout.audio_unavailable {
                a0 * 0.25
            } else {
                a0
            },
        );

        }
    }

    let split: Vec<_> = tiles
        .iter()
        .enumerate()
        .filter_map(|(i, t)| tile_has_subpage(&t.id).then_some(i))
        .collect();
    let page = layout.page(&split);
    extras.nav.bar.draw_styled(
        canvas,
        page.metrics(),
        palette.text_secondary,
        palette.accent,
        p_cc,
    );
    canvas.pop_clip();
    canvas.pop_clip();
    if p_cc > 0.02 {
        if let Some((r, b)) = page.focus_rect(extras.nav.focus)
            && p > 0.95
        {
            canvas.stroke_rounded(r.inset(1.0, 1.0), b, 2.0, palette.accent.with_alpha(p_cc));
        }
        canvas.draw_ink_layer(ripples, palette, p_cc, crate::RippleLayer::Top);
    }
    if let Some(sp) = subpage
        && sub_t > 0.01
    {
        let target=layout.panel_rect(p,1.);
        let source=if sp.source_tile_idx<layout.tiles {layout.tile(sp.source_tile_idx)}else{shell};
        let cover=navigation::transition_rect(source,target,sub_t);
        let reveal=((sub_t-0.22)/0.78).clamp(0.,1.);
        canvas.draw_flyout_glass_shell(cover,10.+6.*sub_t,palette,p);
        canvas.push_clip(cover.inset(5.*(1.-sub_t),5.*(1.-sub_t)));
        if sub_t<0.5 && let Some(tile)=tiles.get(sp.source_tile_idx){
            draw_grid_tile(canvas,palette,tile,sp.source_tile_idx,cover,ControlCenterAction::None,false,p*(1.-2.*sub_t),None);
        }
        let sub_content_a = p * reveal;
        render_luma_quick_list_content(
            canvas,
            palette,
            w,
            h,
            target.y-1.,
            sp.header_title,
            sp.footer_label,
            sp.master_toggle,
            sp.loading,
            sp.empty_label,
            sp.items,
            sp.hovered_action,
            sp.pressed,
            p,
            sub_content_a,
            true,
            sp.scroll_y_dip,
            sp.status_banner,
            sp.wifi_form,
            sp.adapter_dd,
            sp.scan_phase,
            sp.toggle_anim_t,
            sp.ripples,
            sp.scrollbar_alpha,
            sp.top_toast,
            Some((source.x+12.,source.y+source.h*0.5-10.,reveal)),
        );
        canvas.pop_clip();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_luma_control_center_edit(
    canvas: &LumaCanvas,
    palette: &LumaPalette,
    w: f32,
    h: f32,
    edit: &ControlCenterEditVisual,
    hovered_action: ControlCenterAction,
    pressed: bool,
    open_progress: f32,
    ripples: &crate::RipplePool,
) {
    let p = open_progress.clamp(0.0, 1.0);
    let et = edit.expand_t.clamp(0.0, 1.0);
    let ease_et = 1.0 - (1.0 - et).powi(3);
    if let Some(l) = edit.live {
        let mut nav = edit.nav.clone();
        nav.editing = true;
        let frame=nav.gallery_frame(h,l.bottom);
        if nav.gallery_visible(){
            if frame.origin>0. {canvas.set_translation(0.,frame.origin);}
            canvas.push_clip(RectF::new(0.,0.,w,frame.extent));
            canvas.draw_flyout_glass_shell(RectF::new(1.,1.,w-2.,frame.extent-2.),16.,palette,p);
        }
        nav.positions = edit.tile_positions.clone();
        let extras = ControlCenterExtras {
            nav,
            media_label: edit.media.0.clone(),
            ..Default::default()
        };
        render_luma_control_center_modular(
            canvas,
            palette,
            w,
            l.height,
            &edit.sliders,
            edit.sound.0,
            edit.sound.1,
            edit.media.1,
            &ControlCenterTelemetry::default(),
            &extras,
            &edit.live_tiles,
            false,
            ControlCenterAction::None,
            false,
            p,
            l.bottom,
            0,
            0.0,
            ripples,
            None,
        );
        let layout = edit.layout(w, h);
        let a = p * ease_et;
        let [add, done, cancel] = layout.buttons;
        let button = |r: RectF, act: ControlCenterAction, label: &str, on: bool| {
            let slot=match act{
                ControlCenterAction::EditGallery=>0,ControlCenterAction::EditApply=>1,
                ControlCenterAction::EditCancel=>2,ControlCenterAction::EditSwapSliders=>3,
                ControlCenterAction::EditMoveMedia=>4,ControlCenterAction::EditUnlock=>5,_=>6,
            };
            canvas.draw_glass_pill(
                r,
                12.0,
                label,
                on,
                false,
                smooth_hover(22,slot,act==hovered_action),
                press_progress(slot,act==hovered_action && pressed),
                palette,
                a,
            );
        };
        button(add, ControlCenterAction::EditGallery, if edit.nav.gallery{"−"}else{"＋"}, edit.nav.gallery);
        button(
            done,
            ControlCenterAction::EditApply,
            if edit.save_error { "重试" } else { "完成" },
            true,
        );
        button(cancel, ControlCenterAction::EditCancel, "取消", false);
        if edit.save_error && w >= 320.0 {
            canvas.draw_text_centered(
                "保存失败",
                RectF::new(w - 138.0, done.y, 68.0, done.h),
                TextStyle::Caption,
                palette.danger.mul_alpha(a),
            );
        }
        for (act, r, _) in layout.locks() {
            let label = match act {
                ControlCenterAction::EditUnlock => {
                    if edit.nav.unlocked {
                        "锁定"
                    } else {
                        "解锁"
                    }
                }
                ControlCenterAction::EditMoveMedia => "移至另一侧",
                ControlCenterAction::EditSwapSliders if l.board.is_some()=>if w<322.{"补位"}else if l.board.unwrap().auto{"自动补位 ✓"}else{"自动补位"},
                ControlCenterAction::EditSwapSliders => "交换顺序",
                _ => "移动滑块组",
            };
            if l.board.is_none() && act != ControlCenterAction::EditUnlock && act != ControlCenterAction::EditMoveMedia {
                canvas.push_clip(layout.view);
            }
            let pill = RectF::new(r.x + 2.0, r.y + r.h * 0.5 - 15.0, r.w - 4.0, 30.0);
            canvas.fill_rounded(pill, 12.0, palette.card_bg.with_alpha(a));
            button(
                pill,
                act,
                label,
                (act == ControlCenterAction::EditUnlock && edit.nav.unlocked)||(act==ControlCenterAction::EditSwapSliders && l.board.is_some_and(|b|b.auto)),
            );
            if l.board.is_none() && act != ControlCenterAction::EditUnlock && act != ControlCenterAction::EditMoveMedia {
                canvas.pop_clip();
            }
        }
        canvas.push_clip(layout.view);
        for (i, t) in edit.live_tiles.iter().enumerate() {
            if edit.nav.floating(i){continue}
            let mut r = l.tile(i);
            if let Some((_, x, y)) = edit.tile_positions.iter().find(|v| v.0 == t.id) {
                r.x = *x;
                r.y = *y;
            }
            if edit.dragging_id.as_ref() == Some(&t.id) {
                continue;
            }
            let bx=r.x+8.;
            let by = r.y + 8.0;
            canvas.fill_rounded(
                RectF::new(bx - 8.0, by - 8.0, 16.0, 16.0),
                8.0,
                palette.text_primary.with_alpha(a),
            );
            canvas.draw_line(
                bx - 4.0,
                by,
                bx + 4.0,
                by,
                1.6,
                palette.card_bg.with_alpha(a),
            );
        }
        if let Some(b)=l.board{
            for i in BASE..super::grid::MAX{
                if b.cells[i].w==0{continue}
                let r=l.tile(i);
                if !edit.nav.floating(i){
                    canvas.fill_rounded(RectF::new(r.x,r.y,16.,16.),8.,palette.text_primary.mul_alpha(a));
                    canvas.draw_line(r.x+4.,r.y+8.,r.x+12.,r.y+8.,1.6,palette.card_bg.mul_alpha(a));
                }
            }
            for i in 0..super::grid::MAX {
                if b.cells[i].w==0 || edit.nav.floating(i) {continue;}
                let Some(grip)=edit.nav.grip.paint(i) else{continue};
                let r=l.tile(i);
                let rad=if i<BASE&&b.cells[i].w>1{12.}else if i>=BASE{10.}else{9.};
                grip.draw_with_radius(canvas,r,palette,a,rad);
            }
            if let Some((i,_,_,true,_))=edit.nav.gesture{
                let r=l.tile(i);
                canvas.stroke_rounded(r.inset(1.,1.),9.,2.,palette.accent.mul_alpha(a));
            }
        }
        if let Some((r, b)) = layout.page().focus_rect(edit.nav.focus) {
            canvas.stroke_rounded(r.inset(1.0, 1.0), b, 2.0, palette.accent.mul_alpha(a));
        }
        canvas.pop_clip();
        if let Some(g)=layout.gallery{
            let reveal=edit.nav.gallery_reveal.value.clamp(0.,1.);
            let a=a*reveal;
            canvas.push_clip(RectF::new(0.,l.height,w,(frame.extent-l.height).max(0.)));
            let area=RectF::new(1.,l.height+4.,w-2.,(h-l.height-5.).max(0.));
            canvas.draw_line(14.,l.height,w-14.,l.height,1.,palette.card_border.mul_alpha(a));

            let title=if edit.nav.held_card().is_some(){"拖到这里移出布局"}else if edit.cc_pool_items.is_empty(){"已添加全部控件"}else{"添加控件"};
            canvas.draw_text(title,RectF::new(16.,area.y+6.,w-32.,22.),TextStyle::Body,palette.text_primary.mul_alpha(a));
            canvas.push_clip(g.view);
            for (i,(id,_,label)) in edit.cc_pool_items.iter().enumerate(){
                let r=g.cell(i);
                if r.bottom()<=g.view.y || r.y>=g.view.bottom(){continue}
                let hovered=hovered_action==ControlCenterAction::EditCcPoolItem(i);
                let t=smooth_hover(12,600+i as u32,hovered);
                let alpha=a;
                if edit.dragging_id.as_ref()!=Some(id) {draw_pool_card(canvas,palette,id,label,r,t,alpha);}
                if edit.nav.focus==Some(ControlCenterAction::EditCcPoolItem(i)){canvas.stroke_rounded(r,9.,1.5,palette.accent.mul_alpha(a));}
            }
            if g.max>0.{
                let thumb=(g.view.h*g.view.h/(g.max+g.view.h)).max(16.).min(g.view.h);
                canvas.fill_rounded(RectF::new(w-11.,g.view.y+(g.view.h-thumb)*g.offset/g.max,3.,thumb),1.5,palette.text_secondary.mul_alpha(a*0.65));
            }
            canvas.pop_clip();
            canvas.pop_clip();
            if let (Some(id),Some((x,y)),Some((sx,sy)))=(&edit.dragging_id,edit.drag_pos_dip,edit.nav.pool_start)
                && let Some((i,(_,_,label)))=edit.cc_pool_items.iter().enumerate().find(|(_,item)|&item.0==id){
                let r=g.cell(i).translate(x-sx,y-sy);
                draw_pool_card(canvas,palette,id,label,r,1.,a);
                canvas.stroke_rounded(r,9.,1.5,palette.accent.mul_alpha(a));
            }
        }
        for (i,r) in edit.nav.overlay_cards(l,h){
            if i<BASE {
                if let Some(tile)=edit.live_tiles.get(i){
                    draw_grid_tile(canvas,palette,tile,i,r,ControlCenterAction::None,false,p,None);
                }
            }else{
                let mut l=l;
                let local=r.translate(0.,-l.shift()-54.);
                if let Some(b)=&mut l.board{b.frames[i]=Some(local);}
                let track=l.slider(i-BASE);
                draw_level_card(canvas,palette,l,&edit.sliders,edit.sound.0,edit.sound.1,i-BASE,r,track,ControlCenterAction::None,false,p,true);
            }
            canvas.stroke_rounded(r,10.,1.5,palette.accent.mul_alpha(p));
        }
        if edit.nav.gallery_visible(){
            canvas.pop_clip();
            if frame.origin>0. {canvas.reset_transform();}
        }
        return;
    }
    let shell = popup_ink::edit_shell(w, h, p, et);
    canvas.draw_flyout_glass_shell(shell, 16.0, palette, p);
    if p < 0.15 {
        return;
    }
    canvas.push_clip(shell);
    let content_a = p * (0.25 + 0.75 * ease_et);
    canvas.draw_ink_layer(ripples, palette, content_a, crate::RippleLayer::Base);
    let pad = CONTROL_CENTER_PAD_DIP;
    let right_edge = w - pad;
    let content_w = (right_edge - pad).max(1.0);
    let layout = EditLayout::new(
        w,
        h,
        edit.cc_grid_items.len(),
        edit.cc_pool_items.len(),
        edit.preview_scroll_x,
    );

    canvas.draw_text(
        "添加控制项",
        RectF::new(pad, 15.0, content_w - 78.0, 24.0),
        TextStyle::Heading,
        palette.text_primary.with_alpha(content_a),
    );
    let heading = if w >= 380.0 {
        format!("已添加  {} 项      拖动排序或点击移除", layout.grid)
    } else {
        format!("已添加  {} 项    拖动排序", layout.grid)
    };
    canvas.draw_text(
        &heading,
        RectF::new(pad, 46.0, content_w, 18.0),
        TextStyle::Caption,
        palette.text_secondary.with_alpha(content_a),
    );
    canvas.push_clip(layout.view);
    if let Some(ins) = edit.cc_insert_slot.filter(|_| {
        layout.grid < BASE
            || edit
                .cc_grid_items
                .iter()
                .any(|it| Some(&it.0) == edit.dragging_id.as_ref())
    }) {
        let r = layout.cell(ins.min(BASE-1), false);
        canvas.draw_drop_placeholder_slot(r, 18.0, palette, content_a);
    }
    if layout.grid == 0 && edit.cc_insert_slot.is_none() {
        let r = layout.cell(0, false);
        canvas.draw_drop_placeholder_slot(r, 18.0, palette, content_a);
        canvas.draw_text_centered(
            "拖到这里",
            r,
            TextStyle::Caption,
            palette.text_secondary.mul_alpha(content_a),
        );
    }
    let top = layout.pool_top();
    canvas.fill_rounded(
        RectF::new(
            8.0,
            top - 36.0,
            w - 16.0,
            (layout.view.bottom() - top + 52.0).max(1.0),
        ),
        18.0,
        palette.card_bg.mul_alpha(0.65 * content_a),
    );
    canvas.draw_text(
        "可添加的控制项",
        RectF::new(pad + 6.0, top - 29.0, content_w - 12.0, 22.0),
        TextStyle::BodyBold,
        palette.text_primary.mul_alpha(content_a),
    );
    for dragging in [false, true] {
        for (pool, items) in [(false, &edit.cc_grid_items), (true, &edit.cc_pool_items)] {
            for (i, (id, _, label)) in items.iter().enumerate() {
                if (edit.dragging_id.as_ref() == Some(id)) != dragging {
                    continue;
                }
                let mut r = layout.cell(i, pool);
                if let Some((_, x, y)) = edit.tile_positions.iter().find(|v| &v.0 == id) {
                    r.x = *x;
                    r.y = *y;
                }
                let action = if pool {
                    ControlCenterAction::EditCcPoolItem(i)
                } else {
                    ControlCenterAction::EditCcGridItem(i)
                };
                let disabled = pool && layout.grid >= BASE;
                let a = content_a * if disabled { 0.42 } else { 1.0 };
                let hov = smooth_hover(
                    1,
                    ((137 + u32::from(pool)) << 10) | i as u32,
                    hovered_action == action,
                );
                let radius = if dragging {
                    26.0
                } else if pool {
                    20.0
                } else {
                    23.0
                } + hov * 1.5
                    - if pressed && hovered_action == action {
                        1.0
                    } else {
                        0.0
                    };
                let (cx, cy) = (r.x + r.w * 0.5, r.y + if pool { 25.0 } else { 29.0 });
                let disc = RectF::new(cx - radius, cy - radius, 2.0 * radius, 2.0 * radius);
                let base = if pool {
                    palette.card_hover
                } else {
                    palette.card_bg.lerp(palette.accent, 0.13)
                };
                canvas.fill_rounded(
                    disc,
                    radius,
                    base.lerp(palette.accent, hov * 0.22).mul_alpha(a),
                );
                if !disabled {
                    canvas.draw_proximity_reveal(disc, radius, palette, a, false);
                }
                draw_shell_tile_icon(
                    canvas,
                    id,
                    cx,
                    cy,
                    if pool { 19.0 } else { 22.0 },
                    if pool {
                        palette.text_primary.mul_alpha(a)
                    } else {
                        palette.accent.mul_alpha(a)
                    },
                );
                canvas.draw_text_centered(
                    label,
                    RectF::new(r.x, r.bottom() - 21.0, r.w, 18.0),
                    TextStyle::Caption,
                    palette.text_primary.mul_alpha(a),
                );
                if !dragging && !disabled {
                    let (bx, by) = (disc.x + 4.0, disc.y + 4.0);
                    canvas.fill_rounded(
                        RectF::new(bx - 8.0, by - 8.0, 16.0, 16.0),
                        8.0,
                        if pool {
                            palette.accent.mul_alpha(a)
                        } else {
                            palette.text_primary.mul_alpha(a)
                        },
                    );
                    let fg = if pool {
                        palette.text_on_accent
                    } else {
                        palette.card_bg
                    }
                    .with_alpha(a);
                    canvas.draw_line(bx - 4.0, by, bx + 4.0, by, 1.6, fg);
                    if pool {
                        canvas.draw_line(bx, by - 4.0, bx, by + 4.0, 1.6, fg);
                    }
                }
            }
        }
    }
    canvas.pop_clip();
    if w > 410.0 {
        canvas.draw_text_centered(
            "Ctrl + ← / → 调整顺序",
            RectF::new(138.0, h - 43.0, w - 230.0, 30.0),
            TextStyle::Caption,
            palette.text_secondary.mul_alpha(content_a),
        );
    }
    let [set_r, app_r, can_r] = layout.buttons;
    canvas.draw_glass_pill(
        set_r,
        10.0,
        "状态栏设置",
        false,
        false,
        smooth_hover(
            0,
            143u32,
            hovered_action == ControlCenterAction::EditOpenBarSettings,
        ),
        0.0,
        palette,
        content_a,
    );
    canvas.draw_glass_pill(
        app_r,
        10.0,
        "返回",
        true,
        false,
        smooth_hover(0, 141u32, hovered_action == ControlCenterAction::EditApply),
        if pressed && hovered_action == ControlCenterAction::EditApply {
            1.0
        } else {
            0.0
        },
        palette,
        content_a,
    );
    canvas.draw_glass_pill(
        can_r,
        10.0,
        "取消",
        false,
        false,
        smooth_hover(0, 142u32, hovered_action == ControlCenterAction::EditCancel),
        0.0,
        palette,
        content_a,
    );
    let page = layout.page();
    edit.nav.bar.draw_styled(
        canvas,
        page.metrics(),
        palette.text_secondary,
        palette.accent,
        content_a,
    );
    if let Some((r, b)) = page.focus_rect(edit.nav.focus) {
        canvas.stroke_rounded(
            r.inset(1.0, 1.0),
            b,
            2.0,
            palette.accent.with_alpha(content_a),
        );
    }
    canvas.draw_ink_layer(ripples, palette, content_a, crate::RippleLayer::Top);
    canvas.pop_clip();
}

#[cfg(test)]
mod offscreen {
    use super::*;
    use windows::Win32::{
        Graphics::{
            Direct2D::Common::*, Direct2D::*, DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*,
        },
        System::Com::*,
    };

    #[test]
    fn control_center_wic_frames() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let result = frames();
            CoUninitialize();
            result
        }
    }

    fn frames() -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let tiles: Vec<_> = [
                ("wifi", "📶", "WLAN", "Luma Studio 5G", true),
                ("bluetooth", "ᛒ", "蓝牙", "耳机 · 84%", true),
                ("night_light", "☾", "夜间模式", "已关闭", false),
                ("theme", "◐", "深浅主题", "跟随系统", false),
                ("airplane", "✈", "飞行模式", "已关闭", false),
                ("energy_saver", "🔋", "省电模式", "已关闭", false),
            ]
            .into_iter()
            .map(|(id, glyph, label, subtitle, active)| CcTileVisual {
                id: id.into(),
                glyph: glyph.into(),
                label: label.into(),
                subtitle: subtitle.into(),
                active,
            })
            .collect();
            for (dpi, bottom, palette) in [
                (96.0, false, LumaPalette::dark()),
                (144.0, true, LumaPalette::light()),
                (120.0, true, LumaPalette::dark()),
            ] {
                let compact = dpi == 120.0;
                let width = if compact {
                    240.0
                } else {
                    CONTROL_CENTER_WIDTH_DIP
                };
                let height = if compact {
                    276.0
                } else {
                    compute_cc_desktop_layout_dip(tiles.len(), 1, true).1
                };
                let mut nav = CenterNav::default();
                let layout = ControlLayout::new(width, height, tiles.len(), 1, true, bottom);
                if compact {
                    nav.media_disabled = [true, false, true];
                    nav.key(&layout.page(&[]), 0x23, false, false, false);
                    nav.focus = Some(ControlCenterAction::VolumeSlider(0.0));
                    nav.reveal(&layout.page(&[]));
                }
                let px = (width * dpi / 96.0).round() as u32;
                let py = (height * dpi / 96.0).round() as u32;
                let bitmap =
                    wic.CreateBitmap(px, py, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    ..Default::default()
                };
                let target = factory.CreateWicBitmapRenderTarget(&bitmap, &props)?;
                let canvas =
                    LumaCanvas::from_render_target(factory.clone(), write.clone(), target.clone())?;
                let frame = |p: f32, volume: f32| -> windows::core::Result<Vec<u8>> {
                    target.BeginDraw();
                    target.Clear(Some(&D2D1_COLOR_F::default()));
                    render_luma_control_center_modular(
                        &canvas,
                        &palette,
                        width,
                        height,
                        &[("亮度".into(), 0.6)],
                        volume,
                        false,
                        true,
                        &ControlCenterTelemetry::default(),
                        &ControlCenterExtras {
                            nav: nav.clone(),
                            media_label: "月光 · Claude Debussy".into(),
                            ..Default::default()
                        },
                        &tiles,
                        false,
                        ControlCenterAction::VolumeSlider(volume),
                        false,
                        p,
                        bottom,
                        0,
                        0.0,
                        &crate::RipplePool::default(),
                        None,
                    );
                    target.EndDraw(None, None)?;
                    let mut pixels = vec![0u8; (4 * px * py) as usize];
                    bitmap.CopyPixels(std::ptr::null(), 4 * px, &mut pixels)?;
                    Ok(pixels)
                };
                let visible = |v: &[u8]| v.chunks_exact(4).filter(|rgba| rgba[3] > 0).count();
                let middle = frame(0.5, 0.32)?;
                let half = visible(&middle);
                for _ in 0..40 {
                    step_popup_hover_springs(1.0 / 60.0);
                }
                let open = frame(1.0, 0.32)?;
                if let Some(dir) = std::env::var_os("LUMA_WIC_DIR").filter(|dir| !dir.is_empty()) {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    for (state, data) in [("half", &middle), ("open", &open)] {
                        std::fs::write(dir.join(format!("cc-{dpi}-{state}-{px}x{py}.bgra")), data)
                            .unwrap();
                    }
                }
                target.BeginDraw();
                target.Clear(Some(&D2D1_COLOR_F::default()));
                let mut edit = ControlCenterEditVisual {
                    active: true,
                    expand_t: 1.0,
                    cc_grid_items: tiles[..3]
                        .iter()
                        .map(|t| (t.id.clone(), t.glyph.clone(), t.label.clone()))
                        .collect(),
                    cc_pool_items: tiles[3..]
                        .iter()
                        .map(|t| (t.id.clone(), t.glyph.clone(), t.label.clone()))
                        .collect(),
                    ..Default::default()
                };
                edit.sync_board(&mut crate::LumaReorderBoard::default(), width, height);
                render_luma_control_center_edit(
                    &canvas,
                    &palette,
                    width,
                    height,
                    &edit,
                    ControlCenterAction::None,
                    false,
                    1.0,
                    &crate::RipplePool::default(),
                );
                target.EndDraw(None, None)?;
                let mut rendered = vec![0u8; open.len()];
                bitmap.CopyPixels(std::ptr::null(), 4 * px, &mut rendered)?;
                edit.live = Some(layout.with_nav(&nav));
                edit.live_tiles = tiles.clone();
                edit.cc_grid_items = tiles
                    .iter()
                    .map(|t| (t.id.clone(), t.glyph.clone(), t.label.clone()))
                    .collect();
                edit.nav = nav.clone();
                edit.media = ("月光 · Claude Debussy".into(), true);
                edit.sound = (0.32, false);
                edit.sliders = vec![("亮度".into(), 0.6)];
                edit.preview_scroll_x = nav.offset(layout.max_scroll);
                edit.sync_board(&mut crate::LumaReorderBoard::default(), width, height);
                for (i, t) in tiles.iter().enumerate() {
                    let r = layout.with_nav(&nav).tile(i);
                    let (_, x, y) = edit.tile_positions.iter().find(|v| v.0 == t.id).unwrap();
                    assert!((x - r.x).abs() < 0.1 && (y - r.y).abs() < 0.1);
                }
                target.BeginDraw();
                target.Clear(Some(&D2D1_COLOR_F::default()));
                render_luma_control_center_edit(
                    &canvas,
                    &palette,
                    width,
                    height,
                    &edit,
                    ControlCenterAction::None,
                    false,
                    1.0,
                    &crate::RipplePool::default(),
                );
                target.EndDraw(None, None)?;
                bitmap.CopyPixels(std::ptr::null(), 4 * px, &mut rendered)?;
                assert_ne!(open, rendered);
                if let Some(dir) = std::env::var_os("LUMA_WIC_DIR").filter(|d| !d.is_empty()) {
                    std::fs::write(
                        std::path::PathBuf::from(dir).join(format!("edit-{dpi}-{px}x{py}.bgra")),
                        rendered,
                    )
                    .unwrap();
                }
                // 使用与宿主相同的设备卡布局，覆盖独立控件库和竖向表面。
                for gallery in [false,true]{
                    let mut saved=super::super::grid::Saved::new();
                    if gallery{
                        saved.insert("brightness".into(),[0,1,1,2,1]);
                        saved.insert("volume".into(),[1,1,1,1,0]);
                    }
                    let ids=tiles.iter().map(|t|t.id.clone()).collect::<Vec<_>>();
                    let b=super::super::grid::Board::resolve(width,&ids,&["brightness".into(),"volume".into()],&saved,[0; BASE],0,false);
                    let mut draft=edit.clone();
                    draft.nav=CenterNav::default();
                    draft.nav.board=Some(b);
                    draft.nav.gallery=gallery;
                    draft.nav.gallery_reveal.snap(if gallery{1.}else{0.});
                    draft.nav.unlocked=true;
                    draft.nav.adjust=Some(BASE);
                    draft.media.0.clear();
                    draft.sliders=vec![("显示器 1".into(),0.55)];
                    draft.sound=(0.4,false);
                    draft.cc_pool_items=vec![("hotspot".into(),String::new(),"移动热点".into()),("snip".into(),String::new(),"截图".into()),("mic".into(),String::new(),"麦克风".into())];
                    draft.live=Some(ControlLayout::new(width,if gallery{Gallery::main_height(height)}else{height},ids.len(),1,false,bottom).with_nav(&draft.nav));
                    draft.tile_positions.clear();
                    target.BeginDraw();
                    target.Clear(Some(&D2D1_COLOR_F::default()));
                    render_luma_control_center_edit(&canvas,&palette,width,height,&draft,ControlCenterAction::None,false,1.,&Default::default());
                    target.EndDraw(None,None)?;
                    let mut grid_pixels=vec![0;open.len()];
                    bitmap.CopyPixels(std::ptr::null(),4*px,&mut grid_pixels)?;
                    assert!(visible(&grid_pixels)>px as usize*py as usize/2);
                    if let Some(dir)=std::env::var_os("LUMA_WIC_DIR").filter(|d|!d.is_empty()){
                        let dir=std::path::PathBuf::from(dir);
                        std::fs::write(dir.join(format!("grid-{dpi}-{gallery}-{px}x{py}.bgra")),&grid_pixels).unwrap();
                        if gallery {
                            for from_bottom in [true,false] {
                                for progress in [0.,0.25,0.5,0.75,1.] {
                                    let mut sample=draft.clone();
                                    sample.nav.gallery_reveal.snap(progress);
                                    let frame=sample.nav.gallery_frame(height,from_bottom);
                                    sample.live=Some(ControlLayout::new(width,frame.main,ids.len(),1,false,from_bottom).with_nav(&sample.nav));
                                    target.BeginDraw();
                                    target.Clear(Some(&D2D1_COLOR_F::default()));
                                    render_luma_control_center_edit(&canvas,&palette,width,height,&sample,ControlCenterAction::None,false,1.,&Default::default());
                                    target.EndDraw(None,None)?;
                                    let mut pixels=vec![0;open.len()];
                                    bitmap.CopyPixels(std::ptr::null(),4*px,&mut pixels)?;
                                    let rows:Vec<_>=pixels.chunks_exact(px as usize*4).enumerate()
                                        .filter(|(_,row)|row[px as usize/2*4+3]>128).map(|(y,_)|y as f32).collect();
                                    let start=frame.origin*dpi/96.;
                                    let end=(frame.origin+frame.extent)*dpi/96.;
                                    assert!((rows[0]-start).abs()<4. && (rows.last().unwrap()-end).abs()<4.,
                                        "edge {dpi} {from_bottom} {progress} {}..{} vs {start}..{end}",rows[0],rows.last().unwrap());
                                    if dpi==96. {
                                        std::fs::write(dir.join(format!("edge-{from_bottom}-{progress}-{px}x{py}.bgra")),pixels).unwrap();
                                    }
                                }
                            }
                        }
                        if dpi==96. && gallery {
                            let live=draft.live.unwrap();
                            let mut flight=draft.clone();
                            let start=flight.layout(width,height);
                            flight.nav.add_from_gallery(start,0,1,height,(0.,0.));
                            flight.nav.step(0.04);
                            let mut frames=Vec::new();
                            for (name,progress) in [("source",0.02),("half",0.5),("end",1.)]{
                                let mut nav=draft.nav.clone();
                                nav.editing=false;
                                nav.gallery=false;
                                nav.gallery_reveal.snap(0.);
                                nav.detail=Some(1);
                                nav.detail_phase.snap(progress);
                                target.BeginDraw();
                                target.Clear(Some(&D2D1_COLOR_F::default()));
                                render_luma_control_center_modular(&canvas,&palette,width,height,&draft.sliders,0.4,false,false,
                                    &ControlCenterTelemetry::default(),&ControlCenterExtras{nav,..Default::default()},
                                    &tiles,false,ControlCenterAction::None,false,1.,bottom,0,0.,&Default::default(),None);
                                target.EndDraw(None,None)?;
                                let mut pixels=vec![0;open.len()];
                                bitmap.CopyPixels(std::ptr::null(),4*px,&mut pixels)?;
                                std::fs::write(dir.join(format!("level-{name}-{px}x{py}.bgra")),&pixels).unwrap();
                                frames.push(pixels);
                            }
                            assert!(frames.windows(2).all(|pair|pair[0]!=pair[1]));
                            let source=live.tile(BASE);
                            let mut moving=draft.clone();
                            assert!(moving.nav.grid_down(live,source.x+30.,source.y+30.));
                            moving.nav.grid_move(118.,304.);
                            assert!(moving.nav.drop_to_pool(width,height,118.,304.));
                            let mut adding=draft.clone();
                            let pool=adding.layout(width,height).gallery.unwrap().cell(0);
                            adding.dragging_id=Some("hotspot".into());
                            adding.nav.pool_start=Some((pool.x+18.,pool.y+12.));
                            adding.drag_pos_dip=Some((135.,210.));
                            for (name,example) in [("down",moving),("up",adding),("flight",flight)] {
                                target.BeginDraw();
                                target.Clear(Some(&D2D1_COLOR_F::default()));
                                render_luma_control_center_edit(&canvas,&palette,width,height,&example,ControlCenterAction::None,false,1.,&Default::default());
                                target.EndDraw(None,None)?;
                                let mut pixels=vec![0;open.len()];
                                bitmap.CopyPixels(std::ptr::null(),4*px,&mut pixels)?;
                                assert_ne!(pixels,grid_pixels);
                                std::fs::write(dir.join(format!("drag-{name}-{px}x{py}.bgra")),pixels).unwrap();
                            }
                        }
                        if dpi==96. && !gallery && std::env::var_os("LUMA_GRID_FILM").is_some(){
                            let mut motion=crate::LumaReorderBoard::default();
                            let devices=["brightness".into(),"volume".into()];
                            let mut film=std::fs::File::create(dir.join("resize.bgra")).unwrap();
                            for frame in 0..144 {
                                let mut next=b;
                                let (cols,rows)=match frame {
                                    0..=14 | 110.. => (4,1),
                                    15..=45 => (2,1),
                                    46..=78 => (1,2),
                                    _ => (1,1),
                                };
                                next=next.place(BASE,super::super::grid::Cell{w:cols,h:rows,..b.cells[BASE]});
                                next.animate(&mut motion,&ids,&devices);
                                motion.tick(1./60.);
                                draft.nav.board=Some(next);
                                draft.live=Some(ControlLayout::new(width,height,ids.len(),1,false,bottom).with_nav(&draft.nav));
                                target.BeginDraw();
                                target.Clear(Some(&D2D1_COLOR_F::default()));
                                render_luma_control_center_edit(&canvas,&palette,width,height,&draft,ControlCenterAction::None,false,1.,&Default::default());
                                target.EndDraw(None,None)?;
                                bitmap.CopyPixels(std::ptr::null(),4*px,&mut grid_pixels)?;
                                std::io::Write::write_all(&mut film,&grid_pixels).unwrap();
                            }
                        }
                    }
                }
                let full = visible(&open);
                let changed = frame(1.0, 0.9)?;
                let slider = layout.with_nav(&nav).slider(1);
                let rows =
                    (slider.y * dpi / 96.0) as usize..(slider.bottom() * dpi / 96.0) as usize;
                let delta = rows
                    .map(|y| {
                        let r = y * px as usize * 4..(y + 1) * px as usize * 4;
                        open[r.clone()]
                            .iter()
                            .zip(&changed[r])
                            .filter(|(a, b)| a != b)
                            .count()
                    })
                    .sum::<usize>();
                let closed = visible(&frame(0.0, 0.9)?);
                println!(
                    "cc_wic dpi={dpi} half={half} full={full} slider_delta={delta} closed={closed}"
                );
                assert!(half > 0 && half < full && full > px as usize * py as usize / 2);
                assert!(delta > 50);
                assert_eq!(closed, 0);
            }
        }
        Ok(())
    }
}

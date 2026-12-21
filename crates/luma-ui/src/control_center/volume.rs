use super::{
    popup_ink::{VolumeLayout, VolumePart as Part},
    view::smooth_hover,
};
use crate::{ButtonTone, LumaCanvas, LumaPalette, RectF, RippleLayer, RipplePool, TextStyle};

fn speaker(
    c: &LumaCanvas,
    p: &LumaPalette,
    rect: RectF,
    size: f32,
    volume: f32,
    muted: bool,
    hover: f32,
    down: bool,
    alpha: f32,
) {
    let press = if down { 1. } else { 0. };
    let radius = if rect.w > 40. { 9. } else { 7. };
    if hover > 0.005 || down {
        c.fill_rounded(
            rect,
            radius,
            p.accent_soft.mul_alpha((0.7 * hover + 0.3 * press) * alpha),
        );
    }
    c.draw_borderless_proximity_glow(rect, radius, p, hover, alpha);
    crate::icons::d2d::draw_volume_icon(
        c,
        rect.x + rect.w * 0.5,
        rect.y + rect.h * 0.5 + press,
        size - press * 2.,
        if muted { 0. } else { volume },
        p.text_primary.lerp(p.accent, hover).mul_alpha(alpha),
        if muted { p.danger } else { p.text_secondary }.mul_alpha(alpha),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_volume_popup<'a>(
    c: &LumaCanvas,
    p: &LumaPalette,
    layout: VolumeLayout,
    volume: f32,
    muted: bool,
    devices: usize,
    device: impl Fn(usize) -> (&'a str, bool, bool),
    expanded: bool,
    mix: f32,
    sessions: usize,
    session: impl Fn(usize) -> (&'a str, f32, bool),
    offset: usize,
    visible: usize,
    hover: Part,
    pressed: bool,
    progress: f32,
    bottom: bool,
    back: bool,
    ink: &RipplePool,
) {
    let t = progress.clamp(0., 1.);
    let m = mix.clamp(0., 1.);
    let l = layout;
    let y = l.shell.y - 1.;
    c.draw_flyout_glass_shell(l.shell, 16., p, t);
    c.draw_anchor_seam_glow(l.shell, bottom, p, t);
    if t < 0.15 {
        return;
    }
    c.push_clip(l.shell);
    c.draw_ink_layer(ink, p, t, RippleLayer::Base);
    c.draw_card_rounded(l.master, 12., p, 0., 0., t);
    if back {
        let bh = smooth_hover(0, 106, hover == Part::Back);
        c.draw_button_rounded(
            l.back,
            7.,
            "",
            ButtonTone::Ghost,
            p,
            bh,
            (pressed && hover == Part::Back) as u8 as f32,
            t,
        );
        c.draw_luma_icon(
            crate::LumaIcon::Back,
            l.back.x + 13.,
            l.back.y + 13.,
            15.,
            p.text_primary.mul_alpha(t),
        );
    }
    let pct = if muted {
        "静音".to_string()
    } else {
        format!("{:.0}%", volume * 100.)
    };
    if !l.compact {
        let x = l.master.x + if back { 32. } else { 0. };
        c.draw_text_vcenter(
            "声音输出",
            RectF::new(x, y + 8., l.master.w - 86., 30.),
            TextStyle::Heading,
            p.text_primary.mul_alpha(t),
        );
        c.draw_text_vcenter(
            "输出设备",
            RectF::new(l.master.x + 2., y + 102., l.master.w, 20.),
            TextStyle::Caption,
            p.text_secondary.mul_alpha(t),
        );
    }
    c.draw_text_centered(
        &pct,
        RectF::new(
            l.master.right() - 46.,
            y + if l.compact { 17. } else { 11. },
            46.,
            24.,
        ),
        TextStyle::BodyBold,
        if muted { p.danger } else { p.text_primary }.mul_alpha(t),
    );
    let muted_hover = smooth_hover(0, 107, hover == Part::Mute);
    speaker(
        c,
        p,
        l.mute,
        VolumeLayout::SPEAKER_SIZE,
        volume,
        muted,
        muted_hover,
        pressed && hover == Part::Mute,
        t,
    );
    let slider = matches!(hover, Part::Slider(_));
    c.draw_slider(
        l.slider,
        if muted { 0. } else { volume },
        p,
        smooth_hover(0, 108, slider),
        pressed && slider,
        t,
    );
    if devices == 0 {
        c.draw_text_vcenter(
            "未检测到输出设备",
            l.device(0),
            TextStyle::Caption,
            p.text_muted.mul_alpha(t),
        );
    }
    for i in 0..devices.min(VolumeLayout::MAX_DEVICES) {
        let (name, default, hot) = device(i);
        let row = l.device(i);
        let dh = smooth_hover(1, (109 << 10) | i as u32, hot || hover == Part::Device(i));
        c.draw_list_row(
            row,
            9.,
            name,
            if default { Some("默认") } else { None },
            false,
            default,
            p,
            dh,
            t,
        );
    }
    let mh = smooth_hover(0, 110, hover == Part::Mixer);
    c.draw_list_row(
        l.mixer,
        9.,
        &format!("音量合成器 ({sessions})"),
        Some(if expanded { "收起" } else { "展开" }),
        true,
        false,
        p,
        mh,
        t,
    );

    if expanded && m > 0.08 && l.session_view.h > 1. {
        let alpha = t * m;
        c.push_clip(l.session_view);
        if sessions == 0 {
            c.draw_text_centered(
                "暂无播放音频的应用",
                l.session_view,
                TextStyle::Body,
                p.text_secondary.mul_alpha(alpha),
            );
        }
        for i in 0..visible.min(sessions.saturating_sub(offset)) {
            let index = offset + i;
            let (row, button, track) = l.session(i);
            if row.y >= l.session_view.bottom() {
                break;
            }
            let (name, value, off) = session(index);
            let mute_hover = hover == Part::SessionMute(index);
            let track_hover = matches!(hover,Part::SessionSlider(j,_) if j==index);
            let key = index as u32 & 0x3ff;
            let sh = smooth_hover(1, (111 << 10) | key, mute_hover);
            let vh = smooth_hover(1, (112 << 10) | key, track_hover);
            c.draw_borderless_proximity_glow(row, 9., p, sh.max(vh), alpha);
            speaker(
                c,
                p,
                button,
                23.,
                value,
                off,
                sh,
                pressed && mute_hover,
                alpha,
            );
            let badge = RectF::new(row.right() - 53., row.y, 46., 20.);
            let title = RectF::new(track.x, row.y, (badge.x - track.x - 4.).max(1.), 20.);
            c.draw_text_vcenter(
                if name.is_empty() { "应用" } else { name },
                title,
                TextStyle::Body,
                p.text_primary.mul_alpha(alpha),
            );
            let text = if off {
                "静音".to_string()
            } else {
                format!("{:.0}%", value * 100.)
            };
            c.draw_text_centered(
                &text,
                badge,
                TextStyle::Caption,
                if off {
                    p.danger
                } else {
                    p.text_secondary.lerp(p.accent, vh)
                }
                .mul_alpha(alpha),
            );
            c.draw_slider(
                track,
                if off { 0. } else { value },
                p,
                vh,
                pressed && track_hover,
                alpha,
            );
        }
        if let Some(r) = l.scroll_thumb(offset, visible, sessions) {
            c.fill_rounded(r, 1.5, p.text_secondary.with_alpha(0.56 * alpha));
        }
        c.pop_clip();
    }
    let fh = smooth_hover(0, 113, hover == Part::Settings);
    c.draw_glass_pill(
        l.foot,
        10.,
        "更多声音设置",
        false,
        false,
        fh,
        (pressed && hover == Part::Settings) as u8 as f32,
        p,
        t,
    );
    c.draw_ink_layer(ink, p, t, RippleLayer::Mid);
    c.draw_ink_layer(ink, p, t, RippleLayer::Top);
    c.pop_clip();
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
    fn volume_popup_wic_frames() -> windows::core::Result<()> {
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
            for (dpi, height, bottom, palette) in [
                (96.0f32, 458.0f32, false, LumaPalette::dark()),
                (144., 458., true, LumaPalette::light()),
                (120., 240., false, LumaPalette::dark()),
            ] {
                let width = 316.;
                let devices = if height < 300. { 6 } else { 1 };
                let (_, rows) = VolumeLayout::capacity(devices, 8, height);
                let layout = VolumeLayout::popup(width, height, devices, 1., 1., bottom, true);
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
                let frame = |mute: bool| -> windows::core::Result<Vec<u8>> {
                    target.BeginDraw();
                    target.Clear(Some(&D2D1_COLOR_F::default()));
                    draw_volume_popup(
                        &canvas,
                        &palette,
                        layout,
                        0.84,
                        mute,
                        devices,
                        |i| ("扬声器", i == 0, false),
                        true,
                        1.,
                        8,
                        |i| {
                            (
                                ["音乐播放器", "系统声音", "浏览器", "会议"][i % 4],
                                0.24 + 0.09 * i as f32,
                                i == 1,
                            )
                        },
                        0,
                        rows,
                        Part::None,
                        false,
                        1.,
                        bottom,
                        true,
                        &RipplePool::default(),
                    );
                    target.EndDraw(None, None)?;
                    let mut pixels = vec![0u8; (4 * px * py) as usize];
                    bitmap.CopyPixels(std::ptr::null(), 4 * px, &mut pixels)?;
                    Ok(pixels)
                };
                let live = frame(false)?;
                let muted = frame(true)?;
                let mut changed = 0;
                for (i, (a, b)) in live.chunks_exact(4).zip(muted.chunks_exact(4)).enumerate() {
                    if a != b
                        && layout.mute.contains(
                            (i % px as usize) as f32 * 96. / dpi,
                            (i / px as usize) as f32 * 96. / dpi,
                        )
                    {
                        changed += 1;
                    }
                }
                assert!(changed > 70);
                if let Some(dir) = std::env::var_os("LUMA_WIC_DIR").filter(|v| !v.is_empty()) {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(dir.join(format!("volume-{dpi}-{px}x{py}.bgra")), live).unwrap();
                }
            }
            Ok(())
        }
    }
}

use super::{
    popup_ink::{VolumeLayout, VolumePart as Part},
    view::smooth_hover,
};
use crate::{ButtonTone, LumaCanvas, LumaPalette, RectF, RippleLayer, RipplePool, TextStyle};

/// 与控制中心共用表面。面板尺寸保持稳定，合成器展开只改变列表。
#[derive(Clone, Copy)]
pub struct EmbeddedPage {
    pub source: RectF,
    pub width: f32,
    pub height: f32,
    pub dpi: f32,
}

impl EmbeddedPage {
    pub fn layout(self, devices: usize) -> VolumeLayout {
        VolumeLayout::popup(self.width,self.height,devices,1.,1.,false,true)
    }
    pub fn visible(self, devices: usize, sessions: usize) -> usize {
        VolumeLayout::capacity(devices,sessions,self.height).1
    }
    pub fn cover(self, t:f32)->RectF {
        super::navigation::transition_rect(self.source,self.layout(0).shell,t.clamp(0.,1.))
    }
    pub fn draw(self,c:&LumaCanvas,p:&LumaPalette,progress:f32,paint:impl FnOnce(f32)){
        let t=progress.clamp(0.,1.);
        if t<0.001{return;}
        let cover=self.cover(t);
        c.fill_rounded(cover,10.+6.*t,p.window_bg.with_alpha(1.));
        if t<0.995 {c.draw_flyout_glass_shell(cover,10.+6.*t,p,t);}
        if t>0.18 {
            c.push_clip(cover.inset(5.*(1.-t),5.*(1.-t)));
            paint(((t-0.18)/0.82).clamp(0.,1.));
            c.pop_clip();
        }
    }
}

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
    let press=super::view::press_progress(5001,down);
    let radius = if rect.w > 40. { 9. } else { 7. };
    if hover > 0.005 || press>0.001 {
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
        rect.y + rect.h * 0.5,
        size,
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
    scrollbar: &crate::scrollbar::ScrollBar,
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
        scrollbar.draw_styled(c,l.mixer_metrics(offset,visible,sessions),p.text_secondary,p.text_primary,alpha);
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
    fn embedded_volume_grows_from_tile_and_keeps_hits_on_the_same_surface(){
        let source=RectF::new(74.,118.,196.,52.);
        for (height,dpi) in [(248.,96.),(460.,144.),(620.,120.)] {
            let page=EmbeddedPage{source,width:368.,height,dpi};
            let layout=page.layout(6);
            let start=page.cover(0.);
            assert_eq!((start.x,start.y,start.w,start.h),(74.,118.,196.,52.));
            let mid=page.cover(0.5);
            let end=page.cover(1.);
            assert!(mid.w>source.w&&mid.w<end.w&&mid.h>source.h&&mid.h<end.h);
            assert_eq!((end.x,end.y,end.w,end.h),(1.,1.,366.,height-2.));
            let rows=page.visible(6,32);
            let hit=|r:RectF| layout.target(r.x+r.w*0.5,r.y+r.h*0.5,true,6,rows).0;
            assert_eq!(hit(layout.back),Part::Back);
            assert_eq!(hit(layout.mute),Part::Mute);
            assert_eq!(hit(layout.device(5)),Part::Device(5));
            assert_eq!(hit(layout.foot),Part::Settings);
            assert_eq!(hit(layout.mixer),Part::Mixer);
            assert!(matches!(hit(layout.slider), Part::Slider(_)));
            assert!(matches!(hit(layout.session(rows-1).2), Part::SessionSlider(i,_) if i==rows-1));
        }
    }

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
                        &Default::default(),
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

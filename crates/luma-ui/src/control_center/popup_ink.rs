use super::*;
use crate::{RippleLayer, RipplePool, click_feedback::ClickSurface};

#[derive(Clone, Copy)]
pub struct PopupInk(pub ClickSurface, pub RippleLayer);

impl PopupInk {
    pub fn press(self, pool: &mut RipplePool, x: f32, y: f32) {
        pool.press_ink_layer((x, y), self.0, self.1);
    }
    fn new(r: RectF, radius: f32, layer: RippleLayer) -> Self {
        Self(ClickSurface::new(r, radius), layer)
    }
    pub fn panel(r: RectF) -> Self {
        Self::new(r, 16., RippleLayer::Base)
    }
}

pub fn shift_list_ink(pool: &mut RipplePool, delta: f32) {
    if !delta.is_finite() {
        return;
    }
    for wave in &mut pool.ripples {
        if wave.layer == RippleLayer::Top {
            wave.origin_y += delta;
            wave.clip_y += delta;
        }
    }
}

pub fn flyout_shell(w: f32, h: f32, progress: f32, bottom: bool) -> RectF {
    let visible = (h * progress.clamp(0., 1.)).max(2.);
    RectF::new(
        1.,
        if bottom { h - visible + 1. } else { 1. },
        (w - 2.).max(40.),
        (visible - 2.).max(4.),
    )
}

pub fn edit_shell(w: f32, h: f32, p: f32, t: f32) -> RectF {
    let width = (376. + (w - 376.) * (1. - (1. - t.clamp(0., 1.)).powi(3)))
        .max(1.)
        .min(w);
    RectF::new(
        w - width + 1.,
        1.,
        (width - 2.).max(80.),
        (h * p.clamp(0., 1.) - 2.).max(4.),
    )
}

impl ControlLayout {
    pub fn panel_rect(self, p: f32, sub: f32) -> RectF {
        let h = self.main_h + (self.height - self.main_h) * sub.clamp(0., 1.);
        let mut r = flyout_shell(self.width, h, p, false);
        if self.bottom {
            r.y += h - (h * p.clamp(0., 1.)).max(2.);
        }
        r.y += self.main_y*(1.0-sub.clamp(0.,1.));
        r
    }
    pub fn slider_card(self) -> RectF {
        let pad = CONTROL_CENTER_PAD_DIP - 2.;
        RectF::new(
            pad,
            self.slider(0).y.min(self.slider(self.monitors).y) - 26.,
            self.width - 2. * pad,
            (self.monitors + 1) as f32 * 44. + 10.,
        )
    }
    pub fn popup_ink(self, x: f32, y: f32, p: f32, split: &[usize]) -> Option<PopupInk> {
        let panel = self.panel_rect(p, 0.);
        let media = self
            .media_y
            .map(|top| RectF::new(1., top, self.width - 2., 62.));
        if !panel.contains(x, y) && !media.is_some_and(|r| r.contains(x, y)) {
            return None;
        }
        if let Some((_, r, rad)) = self
            .page(split)
            .visible()
            .into_iter()
            .find(|v| v.1.contains(x, y))
        {
            return Some(PopupInk::new(r, rad, RippleLayer::Top));
        }
        if let Some(m) = media.filter(|r| r.contains(x, y)) {
            return Some(PopupInk::new(m, 14., RippleLayer::Base));
        }
        if self.board.is_some(){
            for i in 0..=self.monitors{let r=self.tile(BASE+i);if self.viewport().contains(x,y)&&r.contains(x,y){return Some(PopupInk::new(r,10.,RippleLayer::Mid))}}
            return Some(PopupInk::panel(panel))
        }
        let card = self.slider_card();
        if self.viewport().contains(x, y) && card.contains(x, y) {
            return Some(PopupInk::new(card, 13., RippleLayer::Mid));
        }
        Some(PopupInk::panel(panel))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum VolumePart {
    None,
    Back,
    Mute,
    Slider(f32),
    Device(usize),
    Mixer,
    SessionMute(usize),
    SessionSlider(usize, f32),
    Settings,
}

#[derive(Clone, Copy)]
pub struct VolumeLayout {
    pub shell: RectF,
    pub master: RectF,
    pub mute: RectF,
    pub slider: RectF,
    pub mixer: RectF,
    pub foot: RectF,
    pub back: RectF,
    pub compact: bool,
    pub session_view: RectF,
    device_pitch: f32,
    mixer_pitch: f32,
}

impl VolumeLayout {
    pub const MAX_DEVICES: usize = 6;
    pub const SPEAKER_SIZE: f32 = 34.;
    const ROW: f32 = 52.;

    // 给合成器至少保留一整行，过矮时双列显示设备。
    fn metrics(devices: usize, h: f32) -> (bool, f32, f32) {
        let n = devices.clamp(1, Self::MAX_DEVICES);
        let normal = 216. + n as f32 * 34.;
        if h + 0.75 >= normal + Self::ROW {
            return (false, normal, Self::ROW);
        }
        let compact = 124. + n.div_ceil(2) as f32 * 24.;
        (true, compact, (h - compact).clamp(44., Self::ROW))
    }

    pub fn capacity(devices: usize, sessions: usize, max_h: f32) -> (f32, usize) {
        let (_, base, pitch) = Self::metrics(devices, max_h);
        let rows = (((max_h - base + 0.5) / pitch).floor() as usize).clamp(1, sessions.max(1));
        let height = (base + rows as f32 * pitch).min(max_h);
        (height, rows)
    }

    pub fn popup(w: f32, h: f32, devices: usize, p: f32, mix: f32, bottom: bool, back: bool) -> Self {
        let (compact, base, mixer_pitch) = Self::metrics(devices,h);
        let collapsed = (base-4.).min(h);
        let height = collapsed + (h-collapsed)*mix.clamp(0.,1.);
        let mut shell = flyout_shell(w,height,p,bottom);
        if bottom { shell.y += h-height; }
        let y = shell.y-1.;
        let pad = 14.;
        let inner = (w-2.*pad).max(120.);
        let n = devices.clamp(1, Self::MAX_DEVICES);
        let device_pitch = if compact {24.} else {34.};
        let master = RectF::new(pad,y+if compact {3.} else {44.},inner,if compact {52.} else {56.});
        let mute = RectF::new(pad+if compact && back {32.} else {2.},master.y+(master.h-44.)*0.5,44.,44.);
        let sl = mute.right()+10.;
        let sr = master.right()-if compact {53.} else {14.};
        let mixer_y = if compact {y+58.+n.div_ceil(2) as f32*device_pitch} else {y+126.+n as f32*device_pitch};
        let mixer = RectF::new(pad,mixer_y,inner,if compact {24.} else {30.});
        let foot = RectF::new(pad,y+height-if compact {34.} else {44.},inner,30.);
        let top = mixer.bottom()+if compact {4.} else {6.};
        Self {
            shell, compact, master, mute,
            slider:RectF::new(sl,master.y+(master.h-28.)*0.5,(sr-sl).max(40.),28.),
            mixer, foot, device_pitch, mixer_pitch,
            back: RectF::new(pad,y+if compact {16.} else {9.},26.,26.),
            session_view:RectF::new(pad,top,inner,(foot.y-top-4.).max(0.)),
        }
    }

    pub fn device(self, i: usize) -> RectF {
        let (col,row,width,top) = if self.compact {
            (i%2,i/2,(self.master.w-6.)*0.5,58.)
        } else {
            (0,i,self.master.w,122.)
        };
        RectF::new(self.master.x+col as f32*(width+6.),self.shell.y-1.+top+row as f32*self.device_pitch,width,self.device_pitch-if self.compact {2.} else {4.})
    }

    pub fn session(self, i: usize) -> (RectF, RectF, RectF) {
        let y = self.session_view.y + i as f32*self.mixer_pitch;
        let row = RectF::new(self.master.x,y,self.master.w,self.mixer_pitch-4.);
        let mute = RectF::new(row.x+1.,row.y+(row.h-34.)*0.5,34.,34.);
        let slider = RectF::new(mute.right()+11.,row.y+20.,(row.w-68.).max(40.),(row.h-20.).min(22.));
        (row,mute,slider)
    }

    pub fn mixer_metrics(self,offset:usize,visible:usize,total:usize)->crate::scrollbar::ScrollMetrics {
        let pitch=self.session_view.h/visible.max(1) as f32;
        let max=if visible==0{0}else{total.saturating_sub(visible)};
        crate::scrollbar::ScrollMetrics::vertical(self.session_view,max as f32*pitch,offset.min(max) as f32*pitch).with_padding(0.)
    }

    pub fn slider_ratio(r: RectF, x: f32) -> f32 {
        ((x-r.x)/r.w.max(1.)).clamp(0.,1.)
    }

    pub fn target(
        self,
        x: f32,
        y: f32,
        back: bool,
        devices: usize,
        sessions: usize,
    ) -> (VolumePart, Option<PopupInk>) {
        use VolumePart as A;
        if !self.shell.contains(x, y) {
            return (A::None, None);
        }
        let top = |a, r, b| (a, Some(PopupInk::new(r, b, RippleLayer::Top)));
        let ratio = |r: RectF| Self::slider_ratio(r,x);
        if back && self.back.contains(x, y) {
            return top(A::Back, self.back, 7.);
        }
        for (a, r, b) in [
            (A::Settings, self.foot, 10.),
            (A::Mute, self.mute, 9.),
            (A::Slider(ratio(self.slider)), self.slider, 12.),
            (A::Mixer, self.mixer, 9.),
        ] {
            if r.contains(x, y) {
                return top(a, r, b);
            }
        }
        if self.master.contains(x, y) {
            return (
                A::None,
                Some(PopupInk::new(self.master, 12., RippleLayer::Mid)),
            );
        }
        for i in 0..devices {
            let r = self.device(i);
            if r.contains(x, y) {
                return top(A::Device(i), r, 9.);
            }
        }
        if self.session_view.h < 1. || !self.session_view.contains(x,y) {
            return (A::None, Some(PopupInk::panel(self.shell)));
        }
        for i in 0..sessions {
            let (mut row,mut mute,mut slider) = self.session(i);
            for r in [&mut row,&mut mute,&mut slider] {
                r.h = r.h.min(self.session_view.bottom()-r.y);
            }
            if mute.contains(x, y) {
                return top(A::SessionMute(i), mute, 7.);
            }
            if slider.contains(x, y) {
                return top(A::SessionSlider(i, ratio(slider)), slider, 9.);
            }
            if row.contains(x, y) {
                return (A::None, Some(PopupInk::new(row, 9., RippleLayer::Mid)));
            }
        }
        (A::None, Some(PopupInk::panel(self.shell)))
    }
}

// 同一命中结果用于鼠标动作和按下时的水墨。
#[allow(clippy::too_many_arguments)]
pub fn quick_target(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    items: &[QuickListItemVisual],
    master: bool,
    scroll: f32,
    status: bool,
    form: Option<&QuickListWifiFormVisual>,
    adapter: Option<&QuickListAdapterDropdownVisual>,
    back: bool,
) -> (QuickListAction, Option<PopupInk>) {
    use QuickListAction as A;
    use RippleLayer::{Overlay, Top};
    let pad = QUICK_LIST_PAD_DIP;
    let inner = (w - 2. * pad).max(120.);
    let hit = |a, r, b, l| (a, Some(PopupInk::new(r, b, l)));
    let blank = (A::None, None);
    if let Some(dd) = adapter.filter(|d| d.adapters.len() >= 2 && d.open_progress > 0.02) {
        let menu = adapter_menu(pad, 46., inner, dd);
        if menu.contains(x, y) {
            for i in 0..dd.adapters.len() {
                let mut row = adapter_option(menu, i);
                row.h = row.h.min(menu.bottom() - row.y);
                if dd.open_progress > 0.35 && row.contains(x, y) {
                    return hit(A::SelectAdapter(i), row, 8., Overlay);
                }
            }
            return hit(A::None, menu, 12., Overlay);
        }
    }
    let bk = RectF::new(pad, 10., 26., 26.);
    if back && bk.contains(x, y) {
        return hit(A::BackToControlCenter, bk, 7., Overlay);
    }
    let toggle = RectF::new(w - pad - 44., 12., 44., 22.);
    if master && toggle.contains(x, y) {
        return hit(A::ToggleMaster, toggle, 11., Overlay);
    }
    let refresh = RectF::new(w - pad - if master { 80. } else { 28. }, 9., 28., 28.);
    if refresh.contains(x, y) {
        return hit(A::Refresh, refresh, 8., Overlay);
    }
    let mut top = 46.;
    let dd_h = quick_list_adapter_bar_h_dip(adapter);
    let dd = RectF::new(pad, top, inner, 30.);
    if dd_h > 0. && dd.contains(x, y) {
        return hit(A::ToggleAdapterDropdown, dd, 9., Overlay);
    }
    top += dd_h + quick_list_status_banner_h_dip(status);
    let fh = quick_list_wifi_form_h_dip(form);
    if let Some(f) = form.filter(|f| f.anchor_item_idx.is_none()) {
        let card = RectF::new(pad, top, inner, (fh - 8.).max(80.));
        if card.contains(x, y) {
            return form_target(x, y, card, f, false);
        }
        top += fh;
    }
    let foot = RectF::new(pad, h - pad - 30., inner, 30.);
    if foot.contains(x, y) {
        return hit(A::OpenSettings, foot, 9., Overlay);
    }
    if x < pad || x > w - pad || y < top || y > foot.y - 8. {
        return blank;
    }
    let mut row_y = top - scroll;
    for (i, item) in items.iter().enumerate() {
        let height = quick_list_item_h_dip_ex(i, item, form);
        let r = RectF::new(pad, row_y, inner, (height - 6.).max(28.));
        row_y += height;
        if item.is_section_header || !r.contains(x, y) {
            continue;
        }
        if let Some(f) = form.filter(|f| f.anchor_item_idx == Some(i) && f.expand_progress > 0.005)
        {
            return form_target(x, y, r, f, true);
        }
        if item.action_primary.is_some() {
            let head = RectF::new(pad, r.y, inner, QUICK_LIST_ROW_H_DIP - 6.);
            if head.contains(x, y) {
                return hit(A::SelectItem(i), head, 10., Top);
            }
            if item.expand_progress > 0.35 {
                let (mut a, b) =
                    drawer_buttons(r, item.expand_progress, item.secondary_label.is_some());
                a.h = a.h.min(r.bottom() - a.y);
                if a.contains(x, y) {
                    return hit(A::PrimaryAction(i), a, 8., Top);
                }
                if let Some(mut b) = b {
                    b.h = b.h.min(r.bottom() - b.y);
                    if b.contains(x, y) {
                        return hit(A::SecondaryItem(i), b, 7., Top);
                    }
                }
            }
            return blank;
        }
        if item.secondary_label.is_some() {
            let sb = inline_button(r);
            if sb.contains(x, y) {
                return hit(A::SecondaryItem(i), sb, 7., Top);
            }
        }
        return hit(A::SelectItem(i), r, 10., Top);
    }
    blank
}

pub(super) fn adapter_menu(
    pad: f32,
    y: f32,
    width: f32,
    dd: &QuickListAdapterDropdownVisual,
) -> RectF {
    let h = ((dd.adapters.len() as f32 * 30. + 10.) * dd.open_progress.clamp(0., 1.)).max(8.);
    RectF::new(pad, y + 34., width, h)
}

pub(super) fn adapter_option(r: RectF, i: usize) -> RectF {
    RectF::new(
        r.x + 5.,
        r.y + 5. + i as f32 * 30.,
        (r.w - 10.).max(40.),
        28.,
    )
}

pub(super) fn inline_button(r: RectF) -> RectF {
    RectF::new(r.right() - 68., r.y + (r.h - 26.) * 0.5, 60., 26.)
}

pub(super) fn drawer_buttons(r: RectF, ep: f32, secondary: bool) -> (RectF, Option<RectF>) {
    let y = r.y + QUICK_LIST_ROW_H_DIP + 2. + (1. - ep.clamp(0., 1.)) * 6.;
    let width = (r.w - 20. - if secondary { 72. } else { 0. }).max(60.);
    (
        RectF::new(r.x + 10., y, width, 28.),
        secondary.then_some(RectF::new(r.right() - 74., y, 64., 28.)),
    )
}

pub(super) fn form_start(r: RectF, inline: bool, progress: f32) -> f32 {
    r.y + if inline {
        32. + (1. - progress.clamp(0., 1.)) * 10.
    } else {
        28.
    }
}

fn form_target(
    x: f32,
    y: f32,
    r: RectF,
    f: &QuickListWifiFormVisual,
    inline: bool,
) -> (QuickListAction, Option<PopupInk>) {
    use QuickListAction as A;
    let layer = if inline {
        RippleLayer::Top
    } else {
        RippleLayer::Overlay
    };
    let card = (A::None, Some(PopupInk::new(r, 12., layer)));
    if inline && f.expand_progress <= 0.35 {
        return card;
    }
    let mut iy = form_start(r, inline, f.expand_progress);
    let l = r.x + 10.;
    let w = r.w - 20.;
    let field = |a, left, top, width, height, rad| {
        let rect = RectF::new(left, top, width, f32::min(height, r.bottom() - top));
        rect.contains(x, y)
            .then_some((a, Some(PopupInk::new(rect, rad, layer))))
    };
    if f.is_hidden {
        if let Some(t) = field(A::WifiFocusSsid, l, iy, w, 28., 7.) {
            return t;
        }
        iy += 34.;
    }
    if inline {
        if let Some(t) = field(A::WifiCycleProtocol, l, iy, w, 26., 7.) {
            return t;
        }
        iy += 32.;
    }
    if !inline || f.needs_password {
        if let Some(t) = field(A::WifiFocusPassword, l, iy, w - 44., 28., 7.) {
            return t;
        }
        if let Some(t) = field(A::WifiToggleShowPassword, r.right() - 50., iy, 40., 28., 7.) {
            return t;
        }
        iy += 34.;
    }
    if let Some(t) = field(A::WifiToggleAutoConnect, l, iy, w, 22., 6.) {
        return t;
    }
    iy += 28.;
    let bw = if inline { w } else { w * 0.5 - 4. };
    if let Some(t) = field(A::WifiSubmitConnect, l, iy, bw, 28., 8.) {
        return t;
    }
    if !inline && let Some(t) = field(A::WifiCancelForm, l + bw + 8., iy, bw, 28., 8.) {
        return t;
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_and_split_arrow_stay_inside_their_own_surface() {
        let l = ControlLayout::new(376., 430., 4, 1, false, false);
        let t = l.tile(0);
        let arrow = l.popup_ink(t.right() - 8., t.y + 20., 1., &[0]).unwrap();
        assert_eq!(arrow.0.rect.w, 29.);
        assert_eq!(arrow.1, RippleLayer::Top);
        let slider = l.slider(0);
        let s = l.popup_ink(50., slider.y + 5., 1., &[]).unwrap();
        assert_eq!(s.0.rect.h, slider.h);
        assert_eq!(
            l.popup_ink(50., slider.y - 6., 1., &[]).unwrap().1,
            RippleLayer::Mid
        );
        assert_eq!(l.popup_ink(10., 20., 1., &[]).unwrap().1, RippleLayer::Base);
        assert!(l.popup_ink(10., 425., 1., &[]).is_none());
    }

    #[test]
    fn mixer_uses_visible_row_and_bottom_anchor() {
        let l = VolumeLayout::popup(316.,400.,1,1.,0.5,true,false);
        let (_,mute,slider)=l.session(0);
        let (a,ink)=l.target(slider.x+slider.w*0.5,slider.y+8.,false,1,1);
        assert_eq!(a, VolumePart::SessionSlider(0, 0.5));
        assert_eq!(ink.unwrap().0.rect.h, slider.h);
        assert_eq!(
            l.target(22., mute.y + 6., false, 1, 1).0,
            VolumePart::SessionMute(0)
        );
        assert_eq!(
            l.target(80., l.master.y + 2., false, 1, 1).1.unwrap().1,
            RippleLayer::Mid
        );
        assert!(l.target(100., 6., false, 1, 1).1.is_none());
    }

    #[test]
    fn volume_large_speaker_and_slider_keep_separate_targets() {
        for bottom in [false,true] {
            for h in [240.,300.,500.] {
                let l=VolumeLayout::popup(316.,h,6,1.,1.,bottom,true);
                assert_eq!(l.mute.w,44.);
                assert!(VolumeLayout::SPEAKER_SIZE >= 32.);
                assert!(l.mute.right()+8. <= l.slider.x);
                assert!(l.back.right() < l.mute.x || l.back.bottom() < l.mute.y);
                let (part,ink)=l.target(l.mute.right()-2.,l.mute.y+20.,true,6,1);
                assert_eq!(part,VolumePart::Mute);
                assert_eq!(ink.unwrap().0.rect.w,l.mute.w);
                for f in [0.,0.5,1.] {
                    assert_eq!(l.target(l.slider.x+l.slider.w*f,l.slider.y+10.,true,6,1).0,VolumePart::Slider(f));
                }
            }
        }
    }

    #[test]
    fn volume_small_screen_keeps_devices_mixer_and_footer_separate() {
        for limit in [240.,260.,328.,375.,460.,700.] {
            for devices in 1..=6 {
                let (h,visible)=VolumeLayout::capacity(devices,24,limit);
                assert!(h<=limit && visible>=1);
                let l=VolumeLayout::popup(316.,h,devices,1.,1.,false,false);
                let last=l.device(devices-1);
                assert!(last.bottom()<=l.mixer.y);
                assert_eq!(l.target(last.x+5.,last.y+5.,false,devices,visible).0,VolumePart::Device(devices-1));
                let (_,_,slider)=l.session(visible-1);
                assert!(slider.bottom() <= l.session_view.bottom());
                assert!(l.session_view.bottom()<l.foot.y);
                assert_eq!(l.target(slider.right(),slider.y+8.,false,devices,visible).0,VolumePart::SessionSlider(visible-1,1.));
                assert_eq!(l.target(l.foot.x+10.,l.foot.y+3.,false,devices,visible).0,VolumePart::Settings);
                let bottom=l.mixer_metrics(24-visible,visible,24);
                let top=l.mixer_metrics(0,visible,24);
                assert!(top.is_scrollable() && bottom.is_scrollable());
                assert!(!l.mixer_metrics(0,visible,visible).is_scrollable());
                assert!(!l.mixer_metrics(0,0,24).is_scrollable());
                assert!(slider.right()<bottom.hit_rect().x);
                let thumb=bottom.bounds(10.);
                let mut bar=crate::scrollbar::ScrollBar::default();
                let x=thumb.x+5.;
                let y=thumb.y+thumb.h*0.5;
                bar.move_to(bottom,x,y);
                bar.tick(0.15);
                assert!(bar.is_hovered());
                assert!(bar.press(bottom,x,y).is_some());
                assert_eq!(bar.move_to(bottom,x,l.session_view.y),Some(0.));
                bar.release();
                assert!(!bar.dragging());
                assert!((thumb.bottom()-l.session_view.bottom()).abs()<0.01);
            }
        }
    }

    #[test]
    fn wifi_row_drawer_and_password_eye_do_not_share_bounds() {
        use QuickListAction as A;
        let items = [QuickListItemVisual {
            wifi: None,
            title: String::new(),
            subtitle: String::new(),
            active: false,
            selected: true,
            secondary_label: Some(String::new()),
            is_section_header: false,
            expand_progress: 1.,
            action_primary: Some(String::new()),
        }];
        let hit = |x, y| quick_target(x, y, 332., 390., &items, true, 8., false, None, None, false);
        assert_eq!(hit(70., 60.).1.unwrap().0.rect.h, 44.);
        assert_eq!(hit(70., 95.).0, A::PrimaryAction(0));
        assert_eq!(hit(265., 95.).0, A::SecondaryItem(0));
        assert_eq!(hit(240., 95.).0, A::None);
        assert_eq!(hit(285., 23.).1.unwrap().1, RippleLayer::Overlay);
        assert_eq!(hit(20., 23.).0, A::None);
        let f = QuickListWifiFormVisual {
            header: String::new(),
            is_hidden: false,
            ssid: String::new(),
            password: String::new(),
            focus_field: 0,
            show_password: false,
            auto_connect: false,
            connecting: false,
            anchor_item_idx: None,
            expand_progress: 1.,
            protocol_label: String::new(),
            needs_password: true,
        };
        let input = |x| {
            quick_target(
                x,
                80.,
                332.,
                390.,
                &items,
                true,
                0.,
                false,
                Some(&f),
                None,
                false,
            )
        };
        assert_eq!(input(94.).0, A::WifiFocusPassword);
        assert_eq!(input(266.).0, A::None);
        assert_eq!(input(292.).0, A::WifiToggleShowPassword);
        assert_eq!(input(292.).1.unwrap().0.rect.w, 40.);
    }
}

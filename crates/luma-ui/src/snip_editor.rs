//! 截图标注窗口，预览适配窗口，导出使用原图坐标。
use crate::click_feedback::ClickSurface;
use crate::{LumaIcon, LumaTitleBar, TitleBarButton};
use crate::{ButtonTone, HoverDeck, LumaCanvas, LumaPalette, RectF, Rgba, RipplePool, TextStyle};
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct2D::ID2D1Bitmap,
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

type Pt = (f32, f32);
type Output = fn(i32, i32, &[u8]) -> bool;
fn trace(stage: &str) {
    if std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1") {
        eprintln!("snip editor {stage}");
    }
}
const COLORS: [[u8; 3]; 6] = [
    [244, 68, 67],
    [255, 190, 37],
    [25, 188, 119],
    [48, 135, 255],
    [255; 3],
    [22, 25, 32],
];
const SIZES: [f32; 3] = [2., 5., 10.];
const TITLE_HEIGHT: f32 = 38.;
const RESIZE_BORDER: f32 = 6.;

fn title_rect(width: f32) -> RectF {
    RectF::new(0., 0., width, TITLE_HEIGHT)
}

// 先给系统留出八向缩放边缘，再区分标题按钮与拖动区域。
fn frame_hit(title: &LumaTitleBar, (w, h): Pt, (x, y): Pt, maximized: bool) -> u32 {
    if !maximized {
        let left = x < RESIZE_BORDER;
        let right = x >= w - RESIZE_BORDER;
        let top = y < RESIZE_BORDER;
        let bottom = y >= h - RESIZE_BORDER;
        if top && left { return HTTOPLEFT; }
        if top && right { return HTTOPRIGHT; }
        if bottom && left { return HTBOTTOMLEFT; }
        if bottom && right { return HTBOTTOMRIGHT; }
        if top { return HTTOP; }
        if bottom { return HTBOTTOM; }
        if left { return HTLEFT; }
        if right { return HTRIGHT; }
    }
    if (0.0..TITLE_HEIGHT).contains(&y) && title.hit_test(title_rect(w), x, y).is_none() {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

fn title_command(button: TitleBarButton, maximized: bool) -> u32 {
    match button {
        TitleBarButton::Minimize => SC_MINIMIZE,
        TitleBarButton::MaximizeRestore if maximized => SC_RESTORE,
        TitleBarButton::MaximizeRestore => SC_MAXIMIZE,
        TitleBarButton::Close => SC_CLOSE,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Cmd {
    Pen,
    Rect,
    Size(usize),
    Color(usize),
    Undo,
    Redo,
    Theme,
    Copy,
    Save,
    Keep,
    Discard,
}

struct Mark {
    id: usize,
    rect: bool,
    width: f32,
    color: [u8; 3],
    path: Vec<Pt>,
}

impl Mark {
    fn extend(&mut self, point: Pt) {
        if self.rect {
            self.path.truncate(1);
        }
        if self.path.last() != Some(&point) {
            self.path.push(point);
        }
    }

    fn segments(&self, mut draw: impl FnMut(Pt, Pt)) {
        let a = self.path[0];
        if self.path.len() == 1 {
            draw(a, a);
        } else if self.rect {
            let b = self.path[1];
            draw(a, (b.0, a.1));
            draw((b.0, a.1), b);
            draw(b, (a.0, b.1));
            draw((a.0, b.1), a);
        } else {
            for pair in self.path.windows(2) {
                draw(pair[0], pair[1]);
            }
        }
    }

    // 限定每行的扫描区间，按像素中心到线段的距离计算覆盖率。
    fn paint(&self, w: i32, h: i32, pixels: &mut [u8]) {
        let r = self.width * 0.5 + 0.5;
        let [red, green, blue] = self.color;
        self.segments(|a, b| {
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            let len2 = (dx * dx + dy * dy).max(1e-6);
            let top = ((a.1.min(b.1) - r).floor() as i32).max(0);
            let bottom = ((a.1.max(b.1) + r).ceil() as i32).min(h - 1);
            for y in top..=bottom {
                let py = y as f32 + 0.5 - a.1;
                let at = |v: f32| a.0 + (v / dy).clamp(0., 1.) * dx;
                let (x0, x1) = if dy.abs() < 1e-5 {
                    (a.0, b.0)
                } else {
                    (at(py - r), at(py + r))
                };
                let left = ((x0.min(x1) - r).floor() as i32).max(0);
                let right = ((x0.max(x1) + r).ceil() as i32).min(w - 1);
                for x in left..=right {
                    let px = x as f32 + 0.5 - a.0;
                    let t = ((px * dx + py * dy) / len2).clamp(0., 1.);
                    let alpha = (r - (px - t * dx).hypot(py - t * dy)).clamp(0., 1.);
                    if alpha <= 0. {
                        continue;
                    }
                    let i = (y as usize * w as usize + x as usize) * 4;
                    for (p, c) in pixels[i..i + 3].iter_mut().zip([blue, green, red]) {
                        *p = (*p as f32 + (c as f32 - *p as f32) * alpha).round() as u8;
                    }
                    pixels[i + 3] = 255;
                }
            }
        });
    }
}

#[derive(Default)]
struct History {
    marks: Vec<Mark>,
    count: usize,
    next: usize,
    saved: usize,
}

impl History {
    fn commit(&mut self, mut mark: Mark) {
        if mark.rect && mark.path.len() < 2 {
            return;
        }
        self.marks.truncate(self.count);
        self.next += 1;
        mark.id = self.next;
        self.marks.push(mark);
        self.count += 1;
    }
    fn revision(&self) -> usize {
        self.marks[..self.count].last().map_or(0, |m| m.id)
    }
    fn move_cursor(&mut self, redo: bool) {
        self.count = if redo {
            (self.count + 1).min(self.marks.len())
        } else {
            self.count.saturating_sub(1)
        };
    }
}

struct Layout {
    tools: Vec<(Cmd, RectF)>,
    image: RectF,
    top: f32,
    size: Pt,
    zoom: f32,
}

impl Layout {
    fn new(size: Pt, width: i32, height: i32, confirm: bool) -> Self {
        let (w, h) = size;
        let narrow = w < 824.;
        let top = TITLE_HEIGHT + if narrow && !confirm { 100. } else { 58. };
        let mut tools = Vec::new();
        if confirm {
            tools.push((Cmd::Keep, RectF::new(w - 202., 12., 90., 34.)));
            tools.push((Cmd::Discard, RectF::new(w - 104., 12., 90., 34.)));
        } else {
            let mut x = 14.;
            for tool in [Cmd::Pen, Cmd::Rect] {
                tools.push((tool, RectF::new(x, 12., 56., 34.)));
                x += 60.;
            }
            x += 10.;
            let cell = ((w - x - 24.) / 9.).clamp(22., 32.);
            for i in 0..9 {
                if i == 3 {
                    x += 10.;
                }
                let cmd = if i < 3 {
                    Cmd::Size(i)
                } else {
                    Cmd::Color(i - 3)
                };
                tools.push((cmd, RectF::new(x, 13., cell - 2., 32.)));
                x += cell;
            }
            let y = if narrow { 54. } else { 12. };
            let mut right = w - 14.;
            for (cmd, width) in [
                (Cmd::Save, 86.),
                (Cmd::Copy, 66.),
                (Cmd::Theme, 62.),
                (Cmd::Redo, 56.),
                (Cmd::Undo, 56.),
            ] {
                right -= width;
                tools.push((cmd, RectF::new(right, y, width, 34.)));
                right -= if cmd == Cmd::Theme { 12. } else { 6. };
            }
        }
        for (_, r) in &mut tools {
            r.y += TITLE_HEIGHT;
        }
        let area = RectF::new(18., top + 16., (w - 36.).max(1.), (h - top - 66.).max(1.));
        let zoom = (area.w / width as f32).min(area.h / height as f32).min(4.);
        let iw = width as f32 * zoom;
        let ih = height as f32 * zoom;
        let image = RectF::new(
            area.x + (area.w - iw) / 2.,
            area.y + (area.h - ih) / 2.,
            iw,
            ih,
        );
        Self {
            tools,
            image,
            size,
            top,
            zoom,
        }
    }

    fn point(&self, p: Pt) -> Pt {
        let r = self.image;
        (
            ((p.0 - r.x) / self.zoom).clamp(0., r.w / self.zoom),
            ((p.1 - r.y) / self.zoom).clamp(0., r.h / self.zoom),
        )
    }

    fn hit(&self, p: Pt) -> Option<(Cmd, RectF)> {
        self.tools
            .iter()
            .copied()
            .find(|(_, r)| r.contains(p.0, p.1))
    }
}

struct Editor {
    w: i32,
    h: i32,
    pixels: Vec<u8>,
    bitmap: Option<ID2D1Bitmap>,
    canvas: Option<LumaCanvas>,
    dpi: f32,
    title: LumaTitleBar,
    caption_down: Option<TitleBarButton>,
    layout: Layout,
    light: bool,
    confirm: bool,
    history: History,
    draft: Option<Mark>,
    rect: bool,
    color: usize,
    size: usize,
    pressed: Option<Cmd>,
    hover: HoverDeck<Cmd>,
    ink: RipplePool,
    cursor: Option<Pt>,
    status: &'static str,
    pending: Option<Cmd>,
    busy: bool,
    ticking: bool,
}

impl Editor {
    fn new(w: i32, h: i32, pixels: Vec<u8>) -> Self {
        Self {
            w,
            h,
            pixels,
            bitmap: None,
            canvas: None,
            dpi: 96.,
            title: LumaTitleBar::new("截图编辑器 · Luma", ""),
            caption_down: None,
            layout: Layout::new((900., 600.), w, h, false),
            light: false,
            confirm: false,
            history: History::default(),
            draft: None,
            rect: false,
            color: 0,
            size: 1,
            pressed: None,
            hover: HoverDeck::new(),
            ink: RipplePool::default(),
            cursor: None,
            status: "",
            pending: None,
            busy: false,
            ticking: false,
        }
    }

    fn enabled(&self, cmd: Cmd) -> bool {
        if self.busy || self.pending.is_some() {
            return false;
        }
        match cmd {
            Cmd::Undo => self.history.count > 0,
            Cmd::Redo => self.history.count < self.history.marks.len(),
            _ => true,
        }
    }

    fn set_confirm(&mut self, show: bool) {
        self.confirm = show;
        self.hover.set_hovered(None);
        self.layout = Layout::new(self.layout.size, self.w, self.h, show);
    }

    fn invoke(&mut self, cmd: Cmd) {
        if !self.enabled(cmd) || self.draft.is_some() {
            return;
        }
        self.status = "";
        match cmd {
            Cmd::Pen => self.rect = false,
            Cmd::Rect => self.rect = true,
            Cmd::Color(i) => self.color = i,
            Cmd::Size(i) => self.size = i,
            Cmd::Undo | Cmd::Redo => self.history.move_cursor(cmd == Cmd::Redo),
            Cmd::Keep => self.set_confirm(false),
            Cmd::Theme => self.light = !self.light,
            Cmd::Copy | Cmd::Save | Cmd::Discard => self.pending = Some(cmd),
        }
    }

    fn close(&mut self) {
        if self.busy || self.pending.is_some() {
            return;
        }
        self.cancel();
        if self.history.saved != self.history.revision() {
            self.set_confirm(true);
        } else {
            self.pending = Some(Cmd::Discard);
        }
    }

    fn cancel(&mut self) {
        self.draft = None;
        self.caption_down = None;
        self.pressed = None;
        self.hover.set_pressed(None);
        self.ink.release_all();
    }

    fn press(&mut self, p: Pt) {
        if self.busy || self.pending.is_some() {
            return;
        }
        self.cancel();
        self.cursor = Some(p);
        if p.1 < TITLE_HEIGHT {
            let rect = title_rect(self.layout.size.0);
            if let Some(button) = self.title.hit_test(rect, p.0, p.1) {
                let layout = self.title.layout(rect);
                let hit = match button {
                    TitleBarButton::Minimize => layout.minimize_rect,
                    TitleBarButton::MaximizeRestore => layout.maximize_rect,
                    TitleBarButton::Close => layout.close_rect,
                };
                self.caption_down = Some(button);
                self.ink.press_ink(p, Some(ClickSurface::new(hit, 6.)));
            }
            return;
        }
        if let Some((cmd, r)) = self.layout.hit(p) {
            if self.enabled(cmd) {
                self.pressed = Some(cmd);
                self.hover.set_pressed(Some(cmd));
                self.ink.press_ink(p, Some(ClickSurface::new(r, 7.)));
            }
        } else if !self.confirm && self.layout.image.contains(p.0, p.1) && self.bitmap.is_some() {
            self.status = "";
            self.draft = Some(Mark {
                id: 0,
                rect: self.rect,
                width: SIZES[self.size],
                color: COLORS[self.color],
                path: vec![self.layout.point(p)],
            });
        } else {
            self.ink.press_ink(p, None);
        }
    }

    fn motion(&mut self, p: Pt) {
        self.cursor = Some(p);
        let hover = self
            .layout
            .hit(p)
            .map(|(cmd, _)| cmd)
            .filter(|cmd| self.enabled(*cmd));
        self.hover.set_hovered(hover);
        if let Some(mark) = &mut self.draft {
            mark.extend(self.layout.point(p));
        }
    }

    fn release(&mut self, p: Pt) -> Option<TitleBarButton> {
        self.motion(p);
        let caption = self.caption_down.take().filter(|button| {
            !self.busy && self.pending.is_none()
                && self.title.hit_test(title_rect(self.layout.size.0), p.0, p.1) == Some(*button)
        });
        if let Some(mark) = self.draft.take() {
            self.history.commit(mark);
        } else if let Some(cmd) = self.pressed
            && self.layout.hit(p).is_some_and(|(hit, _)| hit == cmd)
        {
            self.invoke(cmd);
        }
        self.cancel();
        caption
    }

    fn output(&self) -> Option<Vec<u8>> {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(self.pixels.len()).ok()?;
        pixels.extend_from_slice(&self.pixels);
        for mark in &self.history.marks[..self.history.count] {
            mark.paint(self.w, self.h, &mut pixels);
        }
        Some(pixels)
    }

    fn preview(&self, c: &LumaCanvas) -> Option<ID2D1Bitmap> {
        let mut w = self.w as usize;
        let mut h = self.h as usize;
        if let Some(b) = c.create_bitmap_from_bgra(w as u32, h as u32, &self.pixels) {
            return Some(b);
        }
        while w.max(h) > 1024 {
            w = (w / 2).max(1);
            h = (h / 2).max(1);
            let mut preview = Vec::new();
            preview.try_reserve_exact(w * h * 4).ok()?;
            for y in 0..h {
                for x in 0..w {
                    let i =
                        ((y * self.h as usize / h) * self.w as usize + x * self.w as usize / w) * 4;
                    preview.extend_from_slice(&self.pixels[i..i + 4]);
                }
            }
            if let Some(b) = c.create_bitmap_from_bgra(w as u32, h as u32, &preview) {
                return Some(b);
            }
        }
        None
    }

    fn sync_layout(&mut self, w: u32, h: u32, dpi: f32) {
        let size = (w as f32 * 96. / dpi, h as f32 * 96. / dpi);
        if self.layout.size != size || self.dpi != dpi {
            if let Some(c) = self.canvas.as_mut() {
                c.resize(w, h, dpi);
            }
            self.layout = Layout::new(size, self.w, self.h, self.confirm);
            self.dpi = dpi;
            self.cursor = None;
            self.cancel();
            self.hover.set_hovered(None);
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        let mut r = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut r) }.is_err() || r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let (w, h) = (r.right as u32, r.bottom as u32);
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
        self.sync_layout(w, h, dpi);
        let size = self.layout.size;
        if self.canvas.is_none() {
            self.canvas = LumaCanvas::new(hwnd, w, h, dpi).ok();
            if let Some(c) = self.canvas.as_ref() {
                self.bitmap = self.preview(c);
            }
        }
        let Some(c) = self.canvas.as_mut() else {
            return;
        };
        c.set_reveal(self.cursor, 72., 0.55);
        let palette = if self.light {
            LumaPalette::light()
        } else {
            LumaPalette::dark()
        };
        c.begin_draw(palette.window_bg);
        let (w, h) = size;
        let l = &self.layout;
        let img = l.image;
        c.fill_rect(RectF::new(0., 0., w, l.top), palette.sidebar_bg);
        c.fill_rect(RectF::new(0., l.top - 1., w, 1.), palette.divider);
        c.fill_rect(RectF::new(0., h - 34., w, 34.), palette.sidebar_bg);
        c.draw_ink_layer(&self.ink, &palette, 1., crate::RippleLayer::Base);
        self.title.maximized = unsafe { IsZoomed(hwnd).as_bool() };
        let cursor = if self.busy || self.draft.is_some() { None } else { self.cursor };
        c.draw_title_bar(title_rect(w), &self.title, cursor, &palette, if self.busy { 0.6 } else { 1. });
        c.draw_luma_icon(LumaIcon::Cut, 21., TITLE_HEIGHT * 0.5, 15., palette.accent);
        if self.confirm {
            c.draw_text_vcenter(
                "放弃未保存的标注？",
                RectF::new(16., TITLE_HEIGHT + 12., w - 228., 34.),
                TextStyle::BodyBold,
                palette.text_primary,
            );
        }
        for &(cmd, rect) in &l.tools {
            let hover = self.hover.hover_amount(cmd);
            let pressed = self.hover.press_amount(cmd);
            let selected = match cmd {
                Cmd::Pen => !self.rect,
                Cmd::Rect => self.rect,
                Cmd::Color(i) => i == self.color,
                Cmd::Size(i) => i == self.size,
                _ => false,
            };
            let label = match cmd {
                Cmd::Pen => "画笔",
                Cmd::Rect => "矩形",
                Cmd::Undo => "撤销",
                Cmd::Redo => "重做",
                Cmd::Theme if self.light => "深色",
                Cmd::Theme => "浅色",
                Cmd::Copy => "复制",
                Cmd::Save => "另存为",
                Cmd::Keep => "继续编辑",
                Cmd::Discard => "放弃标注",
                _ => "",
            };
            let tone = match cmd {
                Cmd::Save => ButtonTone::Primary,
                Cmd::Discard => ButtonTone::Danger,
                _ if selected => ButtonTone::Tinted,
                Cmd::Copy | Cmd::Keep => ButtonTone::Secondary,
                _ => ButtonTone::Ghost,
            };
            let enabled = !self.busy
                && self.pending.is_none()
                && match cmd {
                    Cmd::Undo => self.history.count != 0,
                    Cmd::Redo => self.history.count < self.history.marks.len(),
                    _ => true,
                };
            c.draw_button_rounded(
                rect,
                7.,
                label,
                tone,
                &palette,
                hover,
                pressed,
                if enabled { 1. } else { 0.35 },
            );
            if selected {
                c.stroke_rounded(rect.inset(0.5, 0.5), 7., 1., palette.accent);
            }
            let dot = match cmd {
                Cmd::Size(i) => Some((SIZES[i] + 2., palette.text_primary)),
                Cmd::Color(i) => {
                    let [red, green, blue] = COLORS[i];
                    Some((17., Rgba::from_u8(red, green, blue, 255)))
                }
                _ => None,
            };
            if let Some((diam, color)) = dot {
                let d = diam + hover * 1.4 - pressed;
                let circle = rect.inset((rect.w - d) * 0.5, (rect.h - d) * 0.5);
                c.fill_rounded(circle, d * 0.5, color);
                c.stroke_rounded(circle, d * 0.5, 0.8, palette.text_primary.mul_alpha(0.25));
            }
        }
        c.draw_ink_layer(&self.ink, &palette, 1., crate::RippleLayer::Top);
        if let Some(bitmap) = &self.bitmap {
            c.stroke_rounded(img.inset(-1., -1.), 1., 1., palette.card_border);
            c.draw_bitmap(bitmap, img, 1.);
            c.push_clip(img);
            let point = |v: Pt| (img.x + v.0 * l.zoom, img.y + v.1 * l.zoom);
            for mark in self.history.marks[..self.history.count]
                .iter()
                .chain(self.draft.iter())
            {
                let [r, g, b] = mark.color;
                let color = Rgba::from_u8(r, g, b, 255);
                let d = mark.width * l.zoom;
                let cap = |(x, y): Pt| {
                    c.fill_rounded(RectF::new(x - d / 2., y - d / 2., d, d), d / 2., color)
                };
                cap(point(mark.path[0]));
                mark.segments(|a, b| {
                    let (a, b) = (point(a), point(b));
                    c.draw_line(a.0, a.1, b.0, b.1, d, color);
                    cap(b);
                });
            }
            if let Some((x, y)) = self.cursor
                && !self.confirm
                && !self.busy
                && img.contains(x, y)
            {
                let radius = (SIZES[self.size] * l.zoom / 2.).max(3.);
                let rr = RectF::new(x - radius, y - radius, 2. * radius, 2. * radius);
                c.stroke_rounded(
                    rr.inset(-1., -1.),
                    radius + 1.,
                    1.,
                    Rgba::from_u8(0, 0, 0, 180),
                );
                c.stroke_rounded(rr, radius, 1., Rgba::from_u8(255, 255, 255, 240));
            }
            c.pop_clip();
        } else {
            c.draw_text_centered(
                "无法显示预览，仍可复制或另存原图",
                img,
                TextStyle::Body,
                palette.text_primary,
            );
        }
        let size = format!(
            "{} × {} px    {:.0}%",
            self.w,
            self.h,
            l.zoom * self.dpi / 96. * 100.
        );
        let tool_hint = self
            .cursor
            .and_then(|p| l.hit(p))
            .map(|(cmd, _)| match cmd {
                Cmd::Size(0) => "细线 · 2 像素",
                Cmd::Size(1) => "中线 · 5 像素",
                Cmd::Size(_) => "粗线 · 10 像素",
                Cmd::Color(i) => ["红色", "金色", "绿色", "蓝色", "白色", "黑色"][i],
                Cmd::Undo => "撤销上一步    Ctrl+Z",
                Cmd::Redo => "恢复上一步    Ctrl+Y",
                Cmd::Save => "另存为    Ctrl+S",
                Cmd::Copy => "复制图片    Ctrl+C",
                Cmd::Pen => "拖动画笔自由标注",
                Cmd::Rect => "拖动绘制矩形",
                Cmd::Theme => "切换编辑器明暗外观",
                Cmd::Keep => "保留标注，返回编辑",
                Cmd::Discard => "关闭并放弃未保存的标注",
            });
        let hint = if self.busy {
            "正在处理…"
        } else if !self.status.is_empty() {
            self.status
        } else if let Some(label) = tool_hint {
            label
        } else if w > 690. {
            "Ctrl+Z 撤销    Ctrl+Y 重做    Ctrl+C 复制    Ctrl+S 另存为"
        } else {
            "拖动标注    Esc 取消"
        };
        c.draw_text_vcenter(
            &size,
            RectF::new(16., h - 34., 192., 34.),
            TextStyle::Caption,
            palette.text_secondary,
        );
        c.draw_text_vcenter(
            hint,
            RectF::new(218., h - 34., w - 224., 34.),
            TextStyle::Caption,
            palette.text_secondary,
        );
        if c.end_draw().is_err() {
            self.bitmap = None;
            self.canvas = None;
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

thread_local! {
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

fn update(f: impl FnOnce(&mut Editor)) {
    EDITOR.with(|slot| {
        if let Ok(mut state) = slot.try_borrow_mut()
            && let Some(e) = state.as_mut()
        {
            f(e);
        }
    });
}

fn title_theme(hwnd: HWND, light: bool) {
    let dark = i32::from(!light);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            size_of::<i32>() as u32,
        );
    }
}

fn redraw(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn control_key(key: usize) -> Option<Cmd> {
    match key {
        0x5A => Some(Cmd::Undo),
        0x59 => Some(Cmd::Redo),
        0x43 => Some(Cmd::Copy),
        0x53 => Some(Cmd::Save),
        _ => None,
    }
}

fn sync_client(hwnd: HWND) {
    let mut r = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut r).is_ok() && r.right > 0 && r.bottom > 0 {
            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            update(|e| e.sync_layout(r.right as u32, r.bottom as u32, dpi));
        }
    }
}

// 在结束鼠标捕获后交给系统处理窗口命令。
fn dispatch_title(hwnd: HWND, button: TitleBarButton) {
    unsafe {
        let command = title_command(button, IsZoomed(hwnd).as_bool());
        trace(match command {
            SC_MINIMIZE => "title_minimize",
            SC_MAXIMIZE => "title_maximize",
            SC_RESTORE => "title_restore",
            _ => "title_close",
        });
        let _ = SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(command as usize)), Some(LPARAM(0)));
    }
}

unsafe extern "system" fn editor_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let point = || {
            let scale = 96. / GetDpiForWindow(hwnd).max(96) as f32;
            (
                lp.0 as i16 as f32 * scale,
                (lp.0 >> 16) as i16 as f32 * scale,
            )
        };
        if crate::theme::colors_changed(msg) {
            redraw(hwnd);
            return LRESULT(0);
        }
        match msg {
            WM_NCCALCSIZE => {
                if wp.0 != 0 && IsZoomed(hwnd).as_bool()
                    && let Some(params) = (lp.0 as *mut NCCALCSIZE_PARAMS).as_mut()
                {
                    let frame = &mut params.rgrc[0];
                    let monitor = MonitorFromRect(frame, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut info).as_bool() {
                        let work = info.rcWork;
                        frame.left = frame.left.max(work.left);
                        frame.top = frame.top.max(work.top);
                        frame.right = frame.right.min(work.right);
                        frame.bottom = frame.bottom.min(work.bottom);
                    }
                }
                return LRESULT(0);
            }
            WM_NCACTIVATE => return DefWindowProcW(hwnd, msg, wp, LPARAM(-1)),
            WM_NCHITTEST => {
                let mut pt = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                let mut r = RECT::default();
                if !ScreenToClient(hwnd, &mut pt).as_bool() || GetClientRect(hwnd, &mut r).is_err() {
                    return LRESULT(HTCLIENT as isize);
                }
                let scale = 96. / GetDpiForWindow(hwnd).max(96) as f32;
                let size = (r.right as f32 * scale, r.bottom as f32 * scale);
                let cursor = (pt.x as f32 * scale, pt.y as f32 * scale);
                let maximized = IsZoomed(hwnd).as_bool();
                let mut hit = HTCLIENT;
                update(|e| {
                    if !e.busy && e.pending.is_none() {
                        hit = frame_hit(&e.title, size, cursor, maximized);
                    }
                });
                return LRESULT(hit as isize);
            }
            WM_NCLBUTTONDBLCLK if wp.0 == HTCAPTION as usize => {
                dispatch_title(hwnd, TitleBarButton::MaximizeRestore);
            }
            WM_GETMINMAXINFO => {
                if let Some(info) = (lp.0 as *mut MINMAXINFO).as_mut() {
                    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                    info.ptMinTrackSize = POINT {
                        x: 448 * dpi / 96,
                        y: (326 + TITLE_HEIGHT as i32) * dpi / 96,
                    };
                }
            }
            WM_DPICHANGED => {
                if let Some(r) = (lp.0 as *const RECT).as_ref() {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                crate::set_window_icons(hwnd);
                sync_client(hwnd);
                trace("title_dpi");
                redraw(hwnd);
            }
            WM_SIZE => {
                if wp.0 != SIZE_MINIMIZED as usize { sync_client(hwnd); }
                redraw(hwnd);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                update(|e| e.paint(hwnd));
                let _ = EndPaint(hwnd, &ps);
            }
            WM_MOUSEMOVE => {
                let p = point();
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                };
                let _ = TrackMouseEvent(&mut track);
                let mut shape = IDC_ARROW;
                update(|e| {
                    e.motion(p);
                    if e.layout.hit(p).is_some_and(|(action, _)| e.enabled(action)) {
                        shape = IDC_HAND;
                    } else if !e.confirm && e.layout.image.contains(p.0, p.1) {
                        shape = IDC_CROSS;
                    }
                });
                if let Ok(cursor) = LoadCursorW(None, shape) {
                    SetCursor(Some(cursor));
                }
                arm(hwnd);
            }
            0x02A3 => {
                update(|e| {
                    e.cursor = None;
                    e.hover.set_hovered(None);
                });
                arm(hwnd);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let p = point();
                SetCapture(hwnd);
                if GetCapture() == hwnd {
                    update(|e| e.press(p));
                }
                arm(hwnd);
            }
            WM_LBUTTONUP => {
                if GetCapture() == hwnd {
                    let mut theme = None;
                    let mut caption = None;
                    let p = point();
                    update(|e| {
                        let old = e.light;
                        caption = e.release(p);
                        if old != e.light {
                            theme = Some(e.light);
                        }
                    });
                    let _ = ReleaseCapture();
                    if let Some(light) = theme {
                        title_theme(hwnd, light);
                    }
                    if let Some(button) = caption {
                        dispatch_title(hwnd, button);
                    }
                    arm(hwnd);
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
                update(|e| e.cancel());
                if msg != WM_CAPTURECHANGED && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                arm(hwnd);
            }
            WM_TIMER if wp.0 == 1 => {
                let mut active = false;
                update(|e| {
                    e.hover.tick(0.016);
                    e.ink.tick_ink(0.016);
                    active = e.hover.is_animating() || e.ink.is_animating();
                    e.ticking = active;
                });
                if !active {
                    let _ = KillTimer(Some(hwnd), 1);
                }
                redraw(hwnd);
            }
            WM_KEYDOWN => {
                if wp.0 == VK_ESCAPE.0 as usize {
                    update(|e| {
                        if e.draft.is_some() || e.pressed.is_some() || e.caption_down.is_some() {
                            e.cancel();
                        } else if e.confirm {
                            e.set_confirm(false);
                        } else {
                            e.close();
                        }
                    });
                    if GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                } else if GetKeyState(VK_CONTROL.0 as i32) < 0
                    && let Some(cmd) = control_key(wp.0)
                    && (lp.0 & (1 << 30) == 0 || matches!(cmd, Cmd::Undo | Cmd::Redo))
                {
                    update(|e| {
                        if !e.confirm && e.pressed.is_none() && e.caption_down.is_none() {
                            e.invoke(cmd);
                        }
                    });
                }
                redraw(hwnd);
            }
            WM_CLOSE => {
                update(|e| {
                    e.close();
                    if e.confirm { trace("confirm_unsaved"); }
                });
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                redraw(hwnd);
            }
            WM_DESTROY => { let _ = KillTimer(Some(hwnd), 1); }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

fn arm(hwnd: HWND) {
    update(|e| {
        if !e.ticking {
            e.ticking = unsafe { SetTimer(Some(hwnd), 1, 16, None) } != 0;
        }
    });
    redraw(hwnd);
}

fn complete(e: &mut Editor, action: Cmd, ok: bool) {
    e.busy = false;
    e.status = match (action, ok) {
        (Cmd::Save, true) => {
            e.history.saved = e.history.revision();
            "已另存图片"
        }
        (Cmd::Save, false) => "未另存，标注已保留",
        (_, true) => "已复制到剪贴板",
        (_, false) => "未能复制，标注已保留",
    };
}

// 调用另存为对话框前释放编辑器借用，允许系统嵌套消息循环重绘。
fn process(hwnd: HWND, copy: Output, save: Output) {
    let mut pending = None;
    update(|e| {
        if let Some(cmd) = e.pending.take() {
            e.busy = true;
            pending = Some((cmd, e.w, e.h));
        }
    });
    let Some((cmd, w, h)) = pending else { return };
    if cmd == Cmd::Discard {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    redraw(hwnd);
    let mut data = None;
    update(|e| data = e.output());
    let output = if cmd == Cmd::Save { save } else { copy };
    let ok = data.is_some_and(|img| output(w, h, &img));
    trace(match (cmd, ok) {
        (Cmd::Save, true) => "saved",
        (Cmd::Save, false) => "save_not_completed",
        (_, true) => "copied",
        (_, false) => "copy_failed",
    });
    update(|e| complete(e, cmd, ok));
    redraw(hwnd);
}

fn run(w: i32, h: i32, pixels: Vec<u8>, copy: Output, save: Output) {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let instance = HINSTANCE(module.0);
        let name = w!("LumaSnipEditor");
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(editor_proc),
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::application_icon().unwrap_or_default(),
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let mon = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut info).as_bool() {
            return;
        }
        let mut dx = 96;
        let mut dy = 96;
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let work = info.rcWork;
        let (mw, mh) = (work.right - work.left, work.bottom - work.top);
        let ww = (mw * 92 / 100).min(1180 * dx as i32 / 96);
        let wh = (mh * 91 / 100).min(850 * dy as i32 / 96);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW,
            name,
            w!("截图编辑器 · Luma"),
            WS_OVERLAPPEDWINDOW,
            work.left + (mw - ww) / 2,
            work.top + (mh - wh) / 2,
            ww,
            wh,
            None,
            None,
            Some(instance),
            None,
        ) else {
            return;
        };
        EDITOR.with(|s| *s.borrow_mut() = Some(Editor::new(w, h, pixels)));
        trace("opened");
        crate::set_window_icons(hwnd);
        title_theme(hwnd, false);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        sync_client(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        redraw(hwnd);
        let mut msg = MSG::default();
        while IsWindow(Some(hwnd)).as_bool() {
            let received = GetMessageW(&mut msg, None, 0, 0).0;
            if received <= 0 {
                if received == 0 { PostQuitMessage(msg.wParam.0 as i32); }
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if IsWindow(Some(hwnd)).as_bool() { process(hwnd, copy, save); }
        }
        EDITOR.with(|s| *s.borrow_mut() = None);
        trace("closed");
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        let _ = UnregisterClassW(name, Some(instance));
    }
}

/// 在调用线程打开编辑器，直到窗口关闭。
pub fn edit(w: i32, h: i32, mut pixels: Vec<u8>, copy: Output, save: Output) {
    if w <= 0
        || h <= 0
        || w > i32::MAX / 4
        || (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(pixels.len())
        || EDITOR.with(|s| s.borrow().is_some())
    {
        return;
    }
    for pixel in pixels.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    let previous =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    run(w, h, pixels, copy, save);
    if !previous.0.is_null() {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(rect: bool, points: &[Pt]) -> Mark {
        Mark {
            id: 0,
            rect,
            path: points.to_vec(),
            color: [227, 85, 36],
            width: 2.,
        }
    }

    #[test]
    fn editor_title_resizes_drags_and_routes_only_matching_button_releases() {
        let mut e = Editor::new(8, 8, vec![255; 256]);
        let size = (900., 600.);
        for (point, edge) in [
            ((1., 1.), HTTOPLEFT), ((450., 1.), HTTOP), ((899., 1.), HTTOPRIGHT),
            ((1., 100.), HTLEFT), ((899., 100.), HTRIGHT),
            ((1., 599.), HTBOTTOMLEFT), ((450., 599.), HTBOTTOM), ((899., 599.), HTBOTTOMRIGHT),
        ] {
            assert_eq!(frame_hit(&e.title, size, point, false), edge);
        }
        assert_eq!(frame_hit(&e.title, size, (899., 1.), true), HTCLIENT);
        assert_eq!(frame_hit(&e.title, size, (200., 19.), false), HTCAPTION);
        assert_eq!(frame_hit(&e.title, size, (200., 39.), false), HTCLIENT);
        for (x, button, command) in [
            (800., TitleBarButton::Minimize, SC_MINIMIZE),
            (840., TitleBarButton::MaximizeRestore, SC_MAXIMIZE),
            (880., TitleBarButton::Close, SC_CLOSE),
        ] {
            let p = (x, 19.);
            assert_eq!(frame_hit(&e.title, size, p, false), HTCLIENT);
            e.press(p);
            assert_eq!(e.release((200., 19.)), None);
            e.press(p);
            assert_eq!(e.release(p), Some(button));
            assert_eq!(title_command(button, false), command);
        }
        assert_eq!(title_command(TitleBarButton::MaximizeRestore, true), SC_RESTORE);
        e.press((880., 19.));
        e.cancel();
        assert_eq!(e.release((880., 19.)), None);
        assert!(e.pending.is_none() && e.history.marks.is_empty());
    }

    #[test]
    fn editor_title_dpi_layout_preserves_tools_and_unsaved_confirmation() {
        let mut e = Editor::new(8, 8, vec![255; 256]);
        e.history.commit(mark(false, &[(4., 4.)]));
        let before = e.output().unwrap();
        for dpi in [96u32, 144, 192] {
            for w in [448u32, 824, 996] {
                e.sync_layout(w * dpi / 96, 480 * dpi / 96, dpi as f32);
                assert!(e.layout.tools.iter().all(|(_, r)| r.y >= TITLE_HEIGHT));
                assert!(e.layout.hit((42., 29.)).is_none());
                assert_eq!(e.layout.hit((42., 67.)).unwrap().0, Cmd::Pen);
                let y = if w < 824 { 109. } else { 67. };
                assert_eq!(e.layout.hit((w as f32 - 57., y)).unwrap().0, Cmd::Save);
                let r = e.layout.image;
                assert_eq!(e.layout.point((r.x + r.w / 2., r.y + r.h / 2.)), (4., 4.));
                let close = (w as f32 - 20., 19.);
                e.press(close);
                assert_eq!(e.release(close), Some(TitleBarButton::Close));
                e.close();
                assert!(e.confirm && e.pending.is_none());
                let keep = (w as f32 - 157., 67.);
                e.press(keep);
                assert_eq!(e.release(keep), None);
                assert!(!e.confirm);
                assert_eq!(e.output().unwrap(), before);
            }
        }
        e.busy = true;
        e.press((976., 19.));
        assert_eq!(e.release((976., 19.)), None);
        e.close();
        assert!(!e.confirm && e.pending.is_none());
        complete(&mut e, Cmd::Save, false);
        e.close();
        assert!(e.confirm);
        e.invoke(Cmd::Discard);
        assert_eq!(e.pending, Some(Cmd::Discard));
    }

    #[test]
    fn aspect_fit_and_pointer_map_back_to_source_pixels() {
        for (w, h) in [(3840, 2160), (700, 2300), (30, 24)] {
            let l = Layout::new((956., 620.), w, h, false);
            let r = l.image;
            assert!((r.w / r.h - w as f32 / h as f32).abs() < 0.001);
            let (x, y) = l.point((r.x + r.w * 0.25, r.y + r.h * 0.75));
            assert!((x - w as f32 * 0.25).abs() < 0.001);
            assert!((y - h as f32 * 0.75).abs() < 0.001);
            assert_eq!(l.point((-10., -10.)), (0., 0.));
            assert!(r.y > l.top && r.bottom() < l.size.1 - 34.);
        }
    }

    #[test]
    fn tools_wrap_without_overlap_and_use_same_hit_rects() {
        for width in [410., 640., 823., 824., 996., 1180.] {
            for confirm in [false, true] {
                let l = Layout::new((width, 480.), 120, 100, confirm);
                for (i, (cmd, r)) in l.tools.iter().enumerate() {
                    assert!(r.x >= 0. && r.right() <= width && r.bottom() < l.top);
                    assert_eq!(l.hit((r.x + r.w / 2., r.y + r.h / 2.)).unwrap().0, *cmd);
                    for (_, other) in &l.tools[..i] {
                        assert!(
                            r.x >= other.right()
                                || other.x >= r.right()
                                || r.y >= other.bottom()
                                || other.y >= r.bottom()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reversed_rectangle_preserves_interior_and_bgra_order() {
        let mut e = Editor::new(16, 16, vec![255; 16 * 16 * 4]);
        e.history.commit(mark(true, &[(13.5, 12.5), (2.5, 1.5)]));
        let result = e.output().unwrap();
        let color = |x: usize, y: usize| result[(x + y * 16) * 4..(x + y * 16) * 4 + 4].to_vec();
        for (x, y) in [(2, 1), (13, 12), (7, 1), (7, 12), (2, 6), (13, 6)] {
            assert_eq!(color(x, y), [36, 85, 227, 255]);
        }
        assert_eq!(color(7, 6), [255; 4]);
        assert!(e.pixels.iter().all(|b| *b == 255));
    }

    #[test]
    fn pen_dot_and_diagonal_stay_clipped_to_short_top_down_image() {
        let mut data = vec![255; 19 * 7 * 4];
        mark(false, &[(18.5, 0.5)]).paint(19, 7, &mut data);
        assert_eq!(&data[18 * 4..19 * 4], &[36, 85, 227, 255]);
        assert_eq!(&data[132 * 4..], &[255; 4]);
        mark(false, &[(0., 0.), (19., 7.)]).paint(19, 7, &mut data);
        assert_eq!(&data[66 * 4..67 * 4], &[36, 85, 227, 255]);
    }

    #[test]
    fn undo_redo_save_cancellation_and_branching_keep_original() {
        let mut e = Editor::new(8, 8, vec![255; 256]);
        e.history.commit(mark(false, &[(2., 2.)]));
        let first = e.output().unwrap();
        complete(&mut e, Cmd::Save, true);
        e.invoke(control_key(0x5A).unwrap());
        assert_eq!(e.output().unwrap(), e.pixels);
        e.invoke(control_key(0x59).unwrap());
        assert_eq!(e.output().unwrap(), first);
        e.invoke(Cmd::Undo);
        e.history.commit(mark(false, &[(4., 4.)]));
        assert!(!e.enabled(Cmd::Redo));
        let branch = e.output().unwrap();
        assert_ne!(branch, first);
        complete(&mut e, Cmd::Save, false);
        assert_eq!(e.output().unwrap(), branch);
        assert_ne!(e.history.revision(), e.history.saved);
        e.close();
        assert!(e.confirm);
        e.invoke(Cmd::Keep);
        assert_eq!(e.output().unwrap(), branch);
        assert_eq!(control_key(0x43), Some(Cmd::Copy));
        assert_eq!(control_key(0x53), Some(Cmd::Save));
    }
}

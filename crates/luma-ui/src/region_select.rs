//! 跨屏框选，预览和裁剪共用同一张冻结画面。
use crate::{LumaPalette, Rgba};
use std::{cell::Cell, sync::Mutex};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CANCEL: u32 = WM_APP + 7;
const MAX_OUTPUT_PIXELS: usize = 7680 * 4320;
const MAX_DESKTOP_PIXELS: usize = 2 * MAX_OUTPUT_PIXELS;

fn trace(stage: &str, ok: bool) {
    if std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1") {
        eprintln!("snip {stage}={ok}");
    }
}

fn byte_size(width: i32, height: i32, limit: usize) -> Option<usize> {
    if width < 2 || height < 2 { return None; }
    let pixels = (width as usize).checked_mul(height as usize)?;
    if pixels > limit { return None; }
    pixels.checked_mul(4)
}

fn crop(desktop: RECT, [l, t, r, b]: [i32; 4], src: &[u8]) -> Option<(i32, i32, Vec<u8>)> {
    let width = desktop.right.checked_sub(desktop.left)?;
    let height = desktop.bottom.checked_sub(desktop.top)?;
    if l < desktop.left || t < desktop.top || r > desktop.right || b > desktop.bottom
        || src.len() != byte_size(width, height, MAX_DESKTOP_PIXELS)?
    {
        return None;
    }
    let w = r.checked_sub(l)?;
    let h = b.checked_sub(t)?;
    let mut bgra = Vec::new();
    bgra.try_reserve_exact(byte_size(w, h, MAX_OUTPUT_PIXELS)?).ok()?;
    let stride = width as usize * 4;
    let x = (l - desktop.left) as usize * 4;
    let y = (t - desktop.top) as usize;
    for row in y..y + h as usize {
        let start = row * stride + x;
        bgra.extend_from_slice(&src[start..start + w as usize * 4]);
    }
    for alpha in bgra[3..].iter_mut().step_by(4) { *alpha = 255; }
    Some((w, h, bgra))
}

struct ScreenDc(HDC);

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(None, self.0); }
    }
}

struct Frozen {
    desktop: RECT,
    memory: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut std::ffi::c_void,
    len: usize,
}

impl Drop for Frozen {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() { SelectObject(self.memory, self.old); }
            let _ = DeleteDC(self.memory);
            if !self.bitmap.is_invalid() { let _ = DeleteObject(self.bitmap.into()); }
        }
    }
}

impl Frozen {
    // 只在创建选区窗口前抓取一次，随即释放桌面设备上下文。
    fn capture(desktop: RECT) -> Option<Self> {
        let width = desktop.right.checked_sub(desktop.left)?;
        let height = desktop.bottom.checked_sub(desktop.top)?;
        let len = byte_size(width, height, MAX_DESKTOP_PIXELS)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: len as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = GetDC(None);
            if dc.is_invalid() { return None; }
            let screen = ScreenDc(dc);
            let memory = CreateCompatibleDC(Some(screen.0));
            if memory.is_invalid() { return None; }
            let mut frozen = Self {
                desktop, memory, len, bitmap: HBITMAP::default(),
                old: HGDIOBJ::default(), bits: std::ptr::null_mut(),
            };
            frozen.bitmap = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS,
                &mut frozen.bits, None, 0).ok()?;
            if frozen.bits.is_null() { return None; }
            // 将异形屏幕布局之间的空洞初始化为黑色。
            frozen.bits.cast::<u8>().write_bytes(0, len);
            frozen.old = SelectObject(memory, frozen.bitmap.into());
            if frozen.old.is_invalid() { return None; }
            BitBlt(memory, 0, 0, width, height, Some(screen.0), desktop.left, desktop.top,
                SRCCOPY | CAPTUREBLT).ok()?;
            if !GdiFlush().as_bool() { return None; }
            Some(frozen)
        }
    }

    fn selected(&self, rect: [i32; 4]) -> Option<(i32, i32, Vec<u8>)> {
        let [left, top, right, bottom] = rect;
        let area = RECT { left, top, right, bottom };
        unsafe {
            if MonitorFromRect(&area, MONITOR_DEFAULTTONULL).0.is_null() || !GdiFlush().as_bool() {
                return None;
            }
            // 选区窗口已销毁，所有绘制命令已完成，位图仍由本帧持有。
            crop(self.desktop, rect, std::slice::from_raw_parts(self.bits.cast::<u8>(), self.len))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Region,
    Window,
    Screen,
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    id: HWND,
    bounds: [i32; 4],
}

fn contains(r: RECT, p: POINT) -> bool {
    (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
}

fn clipped(r: RECT, d: RECT) -> Option<[i32; 4]> {
    let (l, t) = (r.left.max(d.left), r.top.max(d.top));
    let (r, b) = (r.right.min(d.right), r.bottom.min(d.bottom));
    (r > l && b > t).then_some([l, t, r, b])
}

// 按顶层窗口实际顺序筛选，遮罩、系统桌面和隐藏窗口不参与。
fn snapshot_windows(desktop: RECT) -> Vec<Target> {
    let mut targets = Vec::new();
    unsafe {
        let mut next = GetTopWindow(None).ok();
        let mut seen = std::collections::HashSet::new();
        while let Some(hwnd) = next {
            if !seen.insert(hwnd.0 as isize) { break; }
            next = GetWindow(hwnd, GW_HWNDNEXT).ok().filter(|h| *h != hwnd);
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                continue;
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() || clipped(r, desktop).is_none() {
                continue;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 != 0
                || GetAncestor(hwnd, GA_ROOT) != hwnd
                || hwnd == GetShellWindow()
            {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == std::process::id() {
                continue;
            }
            let mut name = [0; 96];
            let n = GetClassNameW(hwnd, &mut name).max(0) as usize;
            if matches!(
                String::from_utf16_lossy(&name[..n]).as_str(),
                "" | "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "#32768"
            ) {
                continue;
            }
            let mut hidden = 0u32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut hidden as *mut u32).cast(), 4)
                .is_ok()
                && hidden != 0
            {
                continue;
            }
            let mut frame = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut frame as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            )
            .is_ok()
                && frame.right > frame.left
                && frame.bottom > frame.top
            {
                r = frame;
            }
            if let Some(bounds) = clipped(r, desktop) {
                targets.push(Target { id: hwnd, bounds });
            }
        }
    }
    targets
}

fn window_at(p: POINT, targets: &[Target]) -> Option<Target> {
    targets.iter().copied().find(|t| {
        let [left, top, right, bottom] = t.bounds;
        contains(RECT { left, top, right, bottom }, p)
    })
}

#[derive(Clone, Copy)]
struct Screen {
    rect: RECT,
    dpi: i32,
}

impl Screen {
    fn at(p: POINT, desktop: RECT) -> Self {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut dpi = 96;
        unsafe {
            let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcMonitor = desktop;
            }
            let mut other = 96;
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
        }
        Self {
            rect: info.rcMonitor,
            dpi: dpi.clamp(96, 768) as i32,
        }
    }

    fn px(self, dip: i32) -> i32 {
        (dip * self.dpi + 48) / 96
    }

    fn buttons(self) -> [(Mode, &'static str, RECT); 3] {
        let r = self.rect;
        let width = self.px(94).min((r.right - r.left) / 3);
        let x = r.left + (r.right - r.left - width * 3) / 2;
        let top = r.top + self.px(22);
        let button = |i: i32| RECT {
            left: x + width * i,
            right: x + width * (i + 1),
            top,
            bottom: top + self.px(38),
        };
        [
            (Mode::Region, "区域  R", button(0)),
            (Mode::Window, "窗口  W", button(1)),
            (Mode::Screen, "全屏  F", button(2)),
        ]
    }

    fn button_at(self, p: POINT) -> Option<Mode> {
        self.buttons()
            .into_iter()
            .find(|(_, _, r)| contains(*r, p))
            .map(|b| b.0)
    }
}

#[derive(Clone, Copy)]
struct Selection {
    desktop: RECT,
    screen: Screen,
    mode: Mode,
    target: Option<Target>,
    start: Option<POINT>,
    end: POINT,
    dragging: bool,
}

impl Selection {
    fn update(&mut self, targets: &[Target]) {
        if !contains(self.screen.rect,self.end) {
            self.screen = Screen::at(self.end, self.desktop);
        }
        self.target = match self.mode {
            Mode::Region => None,
            Mode::Screen => clipped(self.screen.rect, self.desktop).map(|bounds| Target {
                id: HWND::default(),
                bounds,
            }),
            Mode::Window => window_at(self.end, targets),
        };
    }

    fn switch(&mut self, mode: Mode) {
        self.mode = mode;
        self.start = None;
        self.target = None;
        self.dragging = false;
    }

    fn move_to(&mut self, p: POINT) {
        let r = self.desktop;
        self.end = POINT {
            x: p.x.clamp(r.left, r.right - 1),
            y: p.y.clamp(r.top, r.bottom - 1),
        };
    }

    // 坐标按左闭右开计算，拖到虚拟屏最外沿时包含最后一个像素。
    fn bounds(self) -> Option<[i32; 4]> {
        if self.mode != Mode::Region {
            return self.target.map(|t| t.bounds);
        }
        let a = self.start?;
        let b = self.end;
        if a.x == b.x || a.y == b.y {
            return None;
        }
        let right = a.x.max(b.x);
        let bottom = a.y.max(b.y);
        Some([
            a.x.min(b.x),
            a.y.min(b.y),
            right + i32::from(right == self.desktop.right - 1),
            bottom + i32::from(bottom == self.desktop.bottom - 1),
        ])
    }
}

thread_local! {
    static FRAME: Cell<Option<Selection>> = const { Cell::new(None) };
    static BACKGROUND: Cell<Option<HDC>> = const { Cell::new(None) };
    static PRESENTED: Cell<bool> = const { Cell::new(false) };
}

fn color(c: Rgba) -> COLORREF {
    let byte = |v: f32| (v * 255.0).round() as u32;
    COLORREF(byte(c.r) | byte(c.g) << 8 | byte(c.b) << 16)
}

fn fill(dc: HDC, rect: RECT, ink: COLORREF) {
    unsafe {
        SetDCBrushColor(dc, ink);
        FillRect(dc, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

fn label_origin(p: i32, start: i32, end: i32, size: i32, gap: i32) -> i32 {
    let pos = if p + gap + size <= end {
        p + gap
    } else {
        p - gap - size
    };
    pos.clamp(start, start.max(end - size))
}

fn caption(dc: HDC, text: &str, mut label: RECT, ink: COLORREF) {
    unsafe {
        SetTextColor(dc, ink);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut wide,
            &mut label,
            DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
        );
    }
}

fn rounded(dc: HDC, r: RECT, d: i32, ink: COLORREF) {
    unsafe {
        let old_brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        SetDCBrushColor(dc, ink);
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, d, d);
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
    }
}

// 取两个半开矩形相交的部分。
fn intersect(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

// 按上下左右四条带返回未被覆盖的区域。
fn outside(r: RECT, cut: Option<RECT>, mut push: impl FnMut(RECT)) {
    let Some(c) = cut.and_then(|c| intersect(r, c)) else {
        push(r);
        return;
    };
    if r.top < c.top {
        push(RECT { bottom: c.top, ..r })
    }
    if c.bottom < r.bottom {
        push(RECT { top: c.bottom, ..r })
    }
    if r.left < c.left {
        push(RECT {
            top: c.top,
            bottom: c.bottom,
            right: c.left,
            ..r
        })
    }
    if c.right < r.right {
        push(RECT {
            top: c.top,
            bottom: c.bottom,
            left: c.right,
            ..r
        })
    }
}

impl Selection {
    fn local(self, r: RECT) -> RECT {
        RECT {
            left: r.left - self.desktop.left,
            top: r.top - self.desktop.top,
            right: r.right - self.desktop.left,
            bottom: r.bottom - self.desktop.top,
        }
    }
    fn outline(self) -> Option<(RECT, Option<RECT>)> {
        let [l, t, r, b] = self.bounds()?;
        let edge = self.screen.px(2);
        let outer = self.local(RECT {
            left: l - edge,
            top: t - edge,
            right: r + edge,
            bottom: b + edge,
        });
        let pad = if self.mode == Mode::Region { 0 } else { edge };
        let inner = self.local(RECT {
            left: l + pad,
            top: t + pad,
            right: r - pad,
            bottom: b - pad,
        });
        Some((outer, intersect(outer, inner)))
    }
    fn toolbar(self) -> Option<RECT> {
        if self.dragging || self.start.is_some() {
            return None;
        }
        let b = self.screen.buttons();
        let pad = self.screen.px(5);
        Some(self.local(RECT {
            left: b[0].2.left - pad,
            top: b[0].2.top - pad,
            right: b[2].2.right + pad,
            bottom: b[2].2.bottom + pad,
        }))
    }
    fn hint(self) -> RECT {
        let p = self.end;
        let s = self.screen;
        let w = s.px(if self.bounds().is_some() {
            278
        } else if self.mode == Mode::Window || self.start.is_some() {
            222
        } else {
            252
        });
        let h = s.px(34);
        let left = label_origin(p.x, s.rect.left, s.rect.right, w, s.px(20));
        let top = label_origin(p.y, s.rect.top, s.rect.bottom, h, s.px(20));
        self.local(RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        })
    }
    fn cursor(self) -> RECT {
        let p = self.end;
        let arm = self.screen.px(9);
        self.local(RECT {
            left: p.x - arm,
            top: p.y - arm,
            right: p.x + arm + 1,
            bottom: p.y + arm + 1,
        })
    }
}

// 仅更新内外边界差集和前后两帧的提示控件。
fn changes(prev: Option<Selection>, next: Selection, mut push: impl FnMut(RECT)) {
    let all = next.local(next.desktop);
    let Some(prev) = prev else {
        push(all);
        return;
    };
    let mut add = |r| {
        if let Some(r) = intersect(r, all) {
            push(r)
        }
    };
    let old = prev.outline();
    let new = next.outline();
    for (a, b) in [
        (old.map(|v| v.0), new.map(|v| v.0)),
        (old.and_then(|v| v.1), new.and_then(|v| v.1)),
    ] {
        if a == b {
            continue;
        }
        if let Some(r) = a {
            outside(r, b, &mut add)
        }
        if let Some(r) = b {
            outside(r, a, &mut add)
        }
    }
    let toolbar_changed = prev.toolbar() != next.toolbar()
        || prev.mode != next.mode
        || prev.screen.button_at(prev.end) != next.screen.button_at(next.end);
    for s in [prev, next] {
        add(s.cursor());
        add(s.hint());
        if toolbar_changed && let Some(r) = s.toolbar() {
            add(r)
        }
    }
}

// 在离屏位图上为选区外合成暗幕，内部始终从冻结原图恢复。
fn restore(dc: HDC, source: HDC, r: RECT, inside: Option<RECT>, ink: COLORREF) -> bool {
    unsafe {
        let mut ok = true;
        outside(r, inside, |strip| {
            fill(dc, strip, ink);
            let (x, y, w, h) = (
                strip.left,
                strip.top,
                strip.right - strip.left,
                strip.bottom - strip.top,
            );
            ok &= GdiAlphaBlend(
                dc,
                x,
                y,
                w,
                h,
                source,
                x,
                y,
                w,
                h,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 93,
                    AlphaFormat: 0,
                },
            )
            .as_bool();
        });
        if let Some(c) = inside.and_then(|i| intersect(r, i)) {
            ok &= BitBlt(
                dc,
                c.left,
                c.top,
                c.right - c.left,
                c.bottom - c.top,
                Some(source),
                c.left,
                c.top,
                SRCCOPY,
            )
            .is_ok();
        }
        ok
    }
}

struct Preview {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    source: HDC,
    font: HFONT,
    last: Option<Selection>,
    tracing: bool,
    frames: u64,
    pixels: u64,
    compose_us: u128,
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.dc, self.old);
            }
            let _ = DeleteDC(self.dc);
            if !self.font.is_invalid() { let _ = DeleteObject(self.font.into()); }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
        }
        if self.tracing {
            eprintln!(
                "snip preview frames={} restored_px={} compose_us={}",
                self.frames, self.pixels, self.compose_us
            );
        }
    }
}

impl Preview {
    fn new(frozen: &Frozen) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(Some(frozen.memory));
            if dc.is_invalid() {
                return None;
            }
            let mut out = Self {
                dc,
                bitmap: HBITMAP::default(),
                old: HGDIOBJ::default(),
                source: frozen.memory,
                font: HFONT::default(),
                last: None,
                tracing: std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1"),
                frames: 0,
                pixels: 0,
                compose_us: 0,
            };
            let d = frozen.desktop;
            out.bitmap = CreateCompatibleBitmap(frozen.memory, d.right - d.left, d.bottom - d.top);
            if out.bitmap.is_invalid() {
                return None;
            }
            out.old = SelectObject(dc, out.bitmap.into());
            if out.old.is_invalid() {
                return None;
            }
            Some(out)
        }
    }

    fn compose(&mut self, hwnd: HWND, next: Selection) -> Option<()> {
        let start = self.tracing.then(std::time::Instant::now);
        let outline = next.outline();
        let inside = outline.and_then(|o| o.1);
        let palette = LumaPalette::dark();
        let mut ok = true;
        changes(self.last, next, |r| {
            ok &= restore(self.dc, self.source, r, inside, color(palette.window_bg));
            self.pixels += (r.right - r.left) as u64 * (r.bottom - r.top) as u64;
            unsafe {
                ok &= InvalidateRect(Some(hwnd), Some(&r), false).as_bool();
            }
        });
        if !ok {
            return None;
        }
        if let Some((outer, inner)) = outline {
            outside(outer, inner, |r| fill(self.dc, r, color(palette.accent)));
        }
        if self.font.is_invalid() || self.last.is_none_or(|last| last.screen.dpi != next.screen.dpi) {
            unsafe {
                let font = CreateFontW(
                    -next.screen.px(14),
                    0,
                    0,
                    0,
                    FW_SEMIBOLD.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    0,
                    w!("Microsoft YaHei UI"),
                );
                if !self.font.is_invalid() { let _ = DeleteObject(self.font.into()); }
                self.font = font;
            }
        }
        draw(self.dc, next, self.font);
        self.last = Some(next);
        self.frames += 1;
        if let Some(t) = start {
            self.compose_us += t.elapsed().as_micros()
        }
        Some(())
    }
}

fn draw(dc: HDC, frame: Selection, font: HFONT) {
    let palette = LumaPalette::dark();
    let desktop = frame.desktop;
    let p = frame.end;
    let px = |v| frame.screen.px(v);
    let accent = color(palette.accent);
    let x = p.x - desktop.left;
    let y = p.y - desktop.top;
    let text = if let Some([l, t, r, b]) = frame.bounds() {
        let action = if frame.mode == Mode::Region {
            ""
        } else {
            "  点击确认"
        };
        format!("{} × {} px{action}    Esc 取消", r - l, b - t)
    } else if frame.mode == Mode::Window {
        "移至应用窗口    Esc 取消".to_owned()
    } else if frame.start.is_some() {
        "移动至另一角    Esc 取消".to_owned()
    } else {
        "拖动框选    Enter 定点    Esc 取消".to_owned()
    };
    let arm = px(9);
    fill(
        dc,
        RECT {
            left: x - arm,
            top: y,
            right: x + arm + 1,
            bottom: y + px(1),
        },
        color(palette.text_primary),
    );
    fill(
        dc,
        RECT {
            left: x,
            top: y - arm,
            right: x + px(1),
            bottom: y + arm + 1,
        },
        color(palette.text_primary),
    );
    let label = frame.hint();
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        let buttons = frame.screen.buttons();
        let offset = |r: RECT| RECT {
            left: r.left - desktop.left,
            top: r.top - desktop.top,
            right: r.right - desktop.left,
            bottom: r.bottom - desktop.top,
        };
        let first = offset(buttons[0].2);
        let last = offset(buttons[2].2);
        if frame.dragging
            || frame.start.is_some()
            || label.top > first.bottom + px(6)
            || label.left > last.right
            || label.right < first.left
        {
            rounded(dc, label, px(18), color(palette.window_bg));
            caption(dc, &text, label, color(palette.text_primary));
        }
        if !frame.dragging && frame.start.is_none() {
            let pad = px(5);
            rounded(
                dc,
                RECT {
                    left: first.left - pad,
                    top: first.top - pad,
                    right: last.right + pad,
                    bottom: first.bottom + pad,
                },
                px(26),
                color(palette.window_bg),
            );
            for (mode, text, r) in buttons {
                let b = offset(r);
                let active = frame.mode == mode;
                if active || contains(r, p) {
                    rounded(
                        dc,
                        b,
                        px(18),
                        if active {
                            accent
                        } else {
                            color(palette.card_hover)
                        },
                    );
                }
                caption(
                    dc,
                    text,
                    b,
                    color(if active {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    }),
                );
            }
        }
        if !old.0.is_null() {
            SelectObject(dc, old);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(source) = BACKGROUND.get() {
                    let r = ps.rcPaint;
                    if r.right > r.left && r.bottom > r.top {
                        if BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top,
                            Some(source), r.left, r.top, SRCCOPY).is_ok()
                        {
                            PRESENTED.set(true);
                        } else {
                            BACKGROUND.set(None);
                            let _ = PostMessageW(Some(hwnd), CANCEL, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                let _ = EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_CLOSE | WM_CANCELMODE | WM_KILLFOCUS | WM_CAPTURECHANGED | WM_DISPLAYCHANGE => {
                if FRAME.get().is_some() {
                    let _ = PostMessageW(Some(hwnd), CANCEL, WPARAM(0), LPARAM(0));
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

fn interact(hwnd: HWND, preview: &mut Preview, mut frame: Selection, targets: &[Target]) -> Option<[i32; 4]> {
    unsafe {
        frame.update(targets);
        FRAME.set(Some(frame));
        PRESENTED.set(false);
        preview.compose(hwnd,frame)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !PRESENTED.get() {
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = UpdateWindow(hwnd);
        }
        let visible = PRESENTED.get() && BACKGROUND.get().is_some();
        trace("presented", visible);
        if !visible { return None; }
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let mut msg = MSG::default();
        let mut pressed = None;
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == CANCEL && msg.hwnd == hwnd {
                return None;
            }
            if msg.hwnd != hwnd {
                DispatchMessageW(&msg);
                continue;
            }
            // 使用消息自带的屏幕点，避免截断负坐标和快速拖动时的起点。
            match msg.message {
                CANCEL | WM_RBUTTONDOWN => return None,
                WM_LBUTTONDOWN => {
                    frame.move_to(msg.pt);
                    frame.update(targets);
                    pressed = None;
                    if let Some(mode) = frame
                        .screen
                        .button_at(frame.end)
                        .filter(|_| frame.start.is_none())
                    {
                        frame.switch(mode);
                    } else if frame.mode != Mode::Region {
                        pressed = frame.target;
                    } else {
                        frame.start = Some(frame.end);
                        frame.dragging = true;
                        SetCapture(hwnd);
                        if GetCapture() != hwnd {
                            return None;
                        }
                    }
                }
                WM_MOUSEMOVE => {
                    if frame.end == msg.pt {continue;}
                    frame.move_to(msg.pt);
                }
                WM_LBUTTONUP if frame.dragging => {
                    if GetCapture() != hwnd {
                        return None;
                    }
                    frame.move_to(msg.pt);
                    return frame.bounds();
                }
                WM_LBUTTONUP => {
                    frame.move_to(msg.pt);
                    frame.update(targets);
                    if pressed.take().is_some_and(|t| Some(t) == frame.target)
                        && frame.screen.button_at(frame.end).is_none()
                    {
                        return frame.bounds();
                    }
                }
                WM_KEYDOWN => {
                    let key = VIRTUAL_KEY(msg.wParam.0 as u16);
                    let mut next = frame.end;
                    let step = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                        10
                    } else {
                        1
                    };
                    match key {
                        VK_ESCAPE => return None,
                        VK_R | VK_W | VK_F if !frame.dragging => {
                            pressed = None;
                            frame.switch(match key {
                                VK_W => Mode::Window,
                                VK_F => Mode::Screen,
                                _ => Mode::Region,
                            });
                        }
                        VK_LEFT => next.x -= step,
                        VK_RIGHT => next.x += step,
                        VK_UP => next.y -= step,
                        VK_DOWN => next.y += step,
                        VK_RETURN | VK_SPACE
                            if frame.mode == Mode::Region && msg.lParam.0 & (1 << 30) == 0 =>
                        {
                            if frame.start.is_none() {
                                frame.start = Some(next);
                            } else if frame.bounds().is_some() {
                                return frame.bounds();
                            }
                        }
                        _ => continue,
                    }
                    frame.move_to(next);
                }
                _ => {
                    DispatchMessageW(&msg);
                    continue;
                }
            }
            frame.update(targets);
            FRAME.set(Some(frame));
            preview.compose(hwnd, frame)?;
            let _ = UpdateWindow(hwnd);
            if BACKGROUND.get().is_none() {return None;}
        }
    }
    None
}

fn run() -> Option<(Frozen, [i32; 4])> {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 0 || height <= 0 {
            return None;
        }
        let desktop = RECT {
            left,
            top,
            right: left.checked_add(width)?,
            bottom: top.checked_add(height)?,
        };
        let frozen = Frozen::capture(desktop);
        trace("frozen", frozen.is_some());
        let frozen = frozen?;
        let targets = snapshot_windows(desktop);
        let mut end = POINT::default();
        GetCursorPos(&mut end).ok()?;
        let frame = Selection {
            desktop,
            screen: Screen::at(end, desktop),
            mode: Mode::Region,
            target: None,
            start: None,
            end,
            dragging: false,
        };
        let instance = HINSTANCE(GetModuleHandleW(None).ok()?.0);
        let name = w!("LumaScreenshotOverlay");
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_CROSS).ok()?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return None;
        }
        let result = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            name,
            w!("框选截图"),
            WS_POPUP,
            left,
            top,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()
        .and_then(|hwnd| {
            let selected = Preview::new(&frozen).and_then(|mut preview| {
                BACKGROUND.set(Some(preview.dc));
                let answer = interact(hwnd, &mut preview, frame, &targets);
                let painted = BACKGROUND.take().is_some();
                FRAME.set(None);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                answer.filter(|_| painted)
            });
            let _ = ShowWindow(hwnd, SW_HIDE);
            DestroyWindow(hwnd).ok()?;
            selected
        });
        let _ = UnregisterClassW(name, Some(instance));
        trace("selected", result.is_some());
        result.map(|rect| (frozen, rect))
    }
}

fn select<T>(finish: impl FnOnce(&Frozen, [i32; 4]) -> Option<T>) -> Option<T> {
    static ACTIVE: Mutex<()> = Mutex::new(());
    let _guard = ACTIVE.try_lock().ok()?;
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if previous.0.is_null() {
            return None;
        }
        let selected = run().and_then(|(frozen, rect)| finish(&frozen, rect));
        let _ = SetThreadDpiAwarenessContext(previous);
        selected
    }
}

/// 在独立线程阻塞框选，关闭遮罩后仅返回物理像素边界。
pub fn select_region() -> Option<[i32; 4]> {
    select(|_, rect| Some(rect))
}

/// 从启动时的冻结帧返回选中区域的宽、高和自上向下排列的 BGRA。
pub fn select_frozen() -> Option<(i32, i32, Vec<u8>)> {
    select(|frozen, rect| {
        let selected = frozen.selected(rect);
        trace("cropped", selected.is_some());
        selected
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_crop_preserves_row_order_stride_and_original_channels() {
        let desktop = RECT { left: -2, top: -2, right: 2, bottom: 1 };
        let pixels: Vec<u8> = (0u8..12).flat_map(|v| [v, v + 20, v + 40, 0]).collect();
        let (w, h, bytes) = crop(desktop, [-1, -1, 1, 1], &pixels).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(bytes, [5, 25, 45, 255, 6, 26, 46, 255, 9, 29, 49, 255, 10, 30, 50, 255]);
        assert_eq!(pixels[23], 0);
        let (_, _, whole) = crop(desktop, [-2, -2, 2, 1], &pixels).unwrap();
        assert_eq!(whole.len(), pixels.len());
        assert_eq!(&whole[44..], &[11, 31, 51, 255]);
    }

    #[test]
    fn frozen_crop_rejects_partial_frames_and_out_of_bounds_requests() {
        let desktop = RECT { left: 0, top: 0, right: 4, bottom: 3 };
        let pixels = [0; 48];
        for rect in [[-1, 0, 2, 2], [2, 1, 5, 3], [0, 0, 1, 3], [3, 1, 2, 3], [0, 0, 2, 4]] {
            assert!(crop(desktop, rect, &pixels).is_none());
        }
        assert!(crop(desktop, [0, 0, 2, 2], &pixels[..47]).is_none());
        assert_eq!(byte_size(7680, 4320, MAX_OUTPUT_PIXELS), Some(7680 * 4320 * 4));
        assert!(byte_size(7681, 4320, MAX_OUTPUT_PIXELS).is_none());
        assert!(byte_size(i32::MAX, i32::MAX, MAX_DESKTOP_PIXELS).is_none());
    }

    #[test]
    fn frozen_window_hits_use_captured_z_order_and_exclusive_edges() {
        let target = |bounds| Target { id: HWND::default(), bounds };
        let list = [target([-20, -10, 30, 20]), target([-40, -50, 60, 70])];
        assert_eq!(window_at(POINT { x: 0, y: 0 }, &list).unwrap().bounds, list[0].bounds);
        assert_eq!(window_at(POINT { x: 30, y: 0 }, &list).unwrap().bounds, list[1].bounds);
        assert!(window_at(POINT { x: 60, y: 0 }, &list).is_none());
    }

    fn selection() -> Selection {
        let desktop = RECT {
            left: -1920,
            top: -720,
            right: 2560,
            bottom: 1440,
        };
        Selection {
            desktop,
            screen: Screen {
                rect: desktop,
                dpi: 96,
            },
            mode: Mode::Region,
            target: None,
            start: Some(POINT { x: 1080, y: 720 }),
            end: POINT { x: -600, y: -320 },
            dragging: true,
        }
    }

    #[test]
    fn steady_drag_skips_unchanged_interior_and_top_strip() {
        let mut a = selection();
        a.start = Some(POINT {x: 50, y: 100});
        a.end = POINT {x: 1300, y: 700};
        let mut b = a;
        b.move_to(POINT {x: 1308, y: 703});
        let mut pixels = 0;
        changes(Some(a), b, |r| {
            assert!(r.top >= 720 + 90);
            assert!(!contains(r, POINT {x: 1920 + 600, y: 720 + 500}));
            pixels += (r.right-r.left)*(r.bottom-r.top);
        });
        assert!(pixels > 0 && pixels < 100000);
    }

    #[test]
    fn outline_delta_covers_changes_through_reversals_and_mode_switches() {
        let area = RECT {left:-80,top:-80,right:80,bottom:80};
        let mut old = selection();
        old.desktop = area;
        old.screen.rect = area;
        old.start = Some(POINT {x:-8,y:9});
        for (x,y) in [(17,60),(77,50),(-76,-60),(-8,-49),(79,79),(-80,-80)] {
            let mut new=old;
            new.move_to(POINT {x,y});
            let mut dirty=Vec::new();
            changes(Some(old),new,|r|dirty.push(r));
            for y in 0..160 {
                for x in 0..160 {
                    let p=POINT{x,y};
                    let layer=|s:Selection| match s.outline() {
                        Some((_,Some(r))) if contains(r,p)=>2,
                        Some((r,_)) if contains(r,p)=>1,
                        _=>0,
                    };
                    if layer(old)!=layer(new){assert!(dirty.iter().any(|r|contains(*r,p)));}
                }
            }
            old=new;
        }
        old.switch(Mode::Screen);
        old.target=Some(Target{id:HWND::default(),bounds:[-80,-80,80,80]});
        let (_,inner)=old.outline().unwrap();
        assert_eq!(inner.unwrap(),RECT{left:2,top:2,right:158,bottom:158});
    }

    #[test]
    fn reversed_drag_crosses_negative_screen_without_rescaling() {
        assert_eq!(selection().bounds(), Some([-600, -320, 1080, 720]));
    }

    #[test]
    fn clips_edges_and_rejects_zero_area() {
        let mut s = selection();
        s.move_to(POINT { x: 1080, y: 10 });
        assert_eq!(s.bounds(), None);
        s.move_to(POINT { x: -5000, y: -5000 });
        s.start = Some(s.end);
        s.move_to(POINT { x: 5000, y: 5000 });
        assert_eq!(s.bounds(), Some([-1920, -720, 2560, 1440]));
    }

    #[test]
    fn dimensions_stay_inside_pointer_monitor() {
        assert_eq!(label_origin(-5, -1920, 0, 300, 30), -335);
        assert_eq!(label_origin(-1920, -1920, 0, 300, 30), -1890);
    }

    #[test]
    fn mode_change_discards_previous_geometry_and_never_confirms() {
        let mut s = selection();
        s.switch(Mode::Window);
        assert_eq!(s.bounds(), None);
        assert!(!s.dragging);
        let r = RECT {
            left: -2100,
            top: -800,
            right: 20,
            bottom: 10,
        };
        s.target = Some(Target {
            id: HWND::default(),
            bounds: clipped(r, s.desktop).unwrap(),
        });
        assert_eq!(s.bounds(), Some([-1920, -720, 20, 10]));
        s.switch(Mode::Screen);
        assert_eq!(s.bounds(), None);
        s.switch(Mode::Region);
        assert_eq!(s.bounds(), None);
    }

    #[test]
    fn toolbar_hit_uses_same_scaled_monitor_rects() {
        let s = Screen {
            rect: RECT {
                left: -1920,
                top: -720,
                right: 0,
                bottom: 360,
            },
            dpi: 144,
        };
        for (mode, _, r) in s.buttons() {
            assert_eq!(
                s.button_at(POINT {
                    x: r.left,
                    y: r.top
                }),
                Some(mode)
            );
            assert_eq!(
                s.button_at(POINT {
                    x: r.left,
                    y: r.bottom
                }),
                None
            );
        }
        assert_eq!(s.button_at(POINT { x: 0, y: 0 }), None);
    }
}

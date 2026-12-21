use std::cell::RefCell;
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, KillTimer, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SetTimer, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, w};

const TIMER_PENDULUM: usize = 0x51A7;

#[derive(Default)]
struct Pendulum {
    angle: f32,
    vel: f32,
}

impl Pendulum {
    fn impulse(&mut self, vx_px_per_sec: f32) {
        let target = (vx_px_per_sec * 0.00028).clamp(-0.244, 0.244);
        self.vel += (target - self.angle) * 14.0;
        self.vel = self.vel.clamp(-4.8, 4.8);
    }

    fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.004, 0.05);
        let acc = -190.0 * self.angle - 18.0 * self.vel;
        self.vel += acc * dt;
        self.angle = (self.angle + self.vel * dt).clamp(-0.244, 0.244);
        self.angle.abs() > 0.002 || self.vel.abs() > 0.008
    }
}

struct CapsuleState {
    hwnd: HWND,
    d2d: ID2D1Factory,
    font: IDWriteTextFormat,
    label: String,
    visible: bool,
    pendulum: Pendulum,
    last_x: Option<i32>,
    last_tick: Instant,
}

thread_local! {
    static CAPSULE: RefCell<Option<CapsuleState>> = const { RefCell::new(None) };
}

unsafe extern "system" fn capsule_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_TIMER && wparam.0 == TIMER_PENDULUM {
        let mut kill = false;
        CAPSULE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                if !st.visible {
                    kill = true;
                    return;
                }
                let now = Instant::now();
                let dt = now.duration_since(st.last_tick).as_secs_f32();
                st.last_tick = now;
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    if let Some(prev_x) = st.last_x.replace(pt.x)
                        && pt.x != prev_x
                    {
                        let vx = (pt.x - prev_x) as f32 / dt.max(0.004);
                        st.pendulum.impulse(vx);
                    }
                    let moving = st.pendulum.step(dt);
                    render_capsule(st, pt);
                    if !moving {
                        kill = true;
                    }
                }
            } else {
                kill = true;
            }
        });
        if kill {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_PENDULUM);
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn ensure_capsule() -> bool {
    CAPSULE.with(|cell| {
        if cell.borrow().is_some() {
            return true;
        }
        let Ok(d2d) = (unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }) else {
            return false;
        };
        let Ok(dw) = (unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }) else {
            return false;
        };
        let Ok(font) = (unsafe {
            dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.5,
                w!("zh-CN"),
            )
        }) else {
            return false;
        };
        unsafe {
            let _ = font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        let class = w!("LumaTerminalDragCapsule");
        let hinst = unsafe { HINSTANCE(GetModuleHandleW(None).map(|m| m.0).unwrap_or_default()) };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(capsule_wnd_proc),
            hInstance: hinst,
            lpszClassName: class,
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }
        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinst),
                None,
            )
        }) else {
            return false;
        };
        *cell.borrow_mut() = Some(CapsuleState {
            hwnd,
            d2d,
            font,
            label: String::new(),
            visible: false,
            pendulum: Pendulum::default(),
            last_x: None,
            last_tick: Instant::now(),
        });
        true
    })
}

fn render_capsule(st: &CapsuleState, pt: POINT) {
    let dpi = unsafe { GetDpiForSystem().max(96) };
    let scale = dpi as f32 / 96.0;
    let w_dip = ((st.label.chars().count() as f32) * 10.2 + 34.0).clamp(132.0, 300.0);
    let h_dip = 32.0f32;
    let pad_x = 18.0f32;
    let pad_top = 8.0f32;
    let pad_bot = 36.0f32;
    let total_w_dip = w_dip + pad_x * 2.0;
    let total_h_dip = h_dip + pad_top + pad_bot;
    let w_px = (total_w_dip * scale).ceil().max(1.0) as i32;
    let h_px = (total_h_dip * scale).ceil().max(1.0) as i32;

    let screen_x = pt.x - ((w_dip * 0.5 + pad_x) * scale).round() as i32;
    let screen_y = pt.y + (18.0 * scale).round() as i32 - (pad_top * scale).round() as i32;

    unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w_px,
                biHeight: -h_px,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return;
        };
        let old = SelectObject(mem_dc, dib.into());
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi as f32,
            dpiY: dpi as f32,
            ..Default::default()
        };
        if let Ok(rt) = st.d2d.CreateDCRenderTarget(&props) {
            let bind_rc = windows::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: w_px,
                bottom: h_px,
            };
            if rt.BindDC(mem_dc, &bind_rc).is_ok() {
                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                draw_capsule_body(&rt, &st.font, w_dip, h_dip, pad_x, pad_top, st.pendulum.angle, &st.label);
                let _ = rt.EndDraw(None, None);
            }
        }
        let dst_pt = POINT { x: screen_x, y: screen_y };
        let dst_sz = SIZE { cx: w_px, cy: h_px };
        let src_pt = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            st.hwnd,
            Some(screen_dc),
            Some(&dst_pt),
            Some(&dst_sz),
            Some(mem_dc),
            Some(&src_pt),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        let _ = ShowWindow(st.hwnd, SW_SHOWNOACTIVATE);
        SelectObject(mem_dc, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }
}

fn draw_capsule_body(
    rt: &ID2D1DCRenderTarget,
    font: &IDWriteTextFormat,
    w: f32,
    h: f32,
    pad_x: f32,
    pad_top: f32,
    angle_rad: f32,
    label: &str,
) {
    unsafe {
        let mut saved = Default::default();
        rt.GetTransform(&mut saved);
        let px = pad_x + w * 0.5;
        let py = pad_top;
        let a = if luma_ui::motion::effective_motion_level() == 0 {
            0.0
        } else {
            angle_rad.clamp(-0.244, 0.244)
        };
        if a.abs() > 0.001 {
            let (s, c) = a.sin_cos();
            let mut rot = saved;
            rot.M11 = c;
            rot.M12 = s;
            rot.M21 = -s;
            rot.M22 = c;
            rot.M31 = px - c * px + s * py;
            rot.M32 = py - s * px - c * py;
            rt.SetTransform(&rot);
        }
        let shadow_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pad_x + 2.0,
                top: pad_top + 4.0,
                right: pad_x + w + 1.0,
                bottom: pad_top + h + 3.0,
            },
            radiusX: 9.0,
            radiusY: 9.0,
        };
        if let Ok(br) = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.34 }, None) {
            rt.FillRoundedRectangle(&shadow_rr, &br);
        }
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pad_x + 1.0,
                top: pad_top + 1.0,
                right: pad_x + w - 1.0,
                bottom: pad_top + h - 1.0,
            },
            radiusX: 9.0,
            radiusY: 9.0,
        };
        if let Ok(br) = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.11, g: 0.17, b: 0.24, a: 0.95 }, None) {
            rt.FillRoundedRectangle(&rr, &br);
        }
        let border_col = D2D1_COLOR_F { r: 0.35, g: 0.84, b: 0.72, a: 0.96 };
        if let Ok(br) = rt.CreateSolidColorBrush(&border_col, None) {
            rt.DrawRoundedRectangle(&rr, &br, 1.25, None);
            let pin = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: px - 2.0,
                    top: pad_top - 1.5,
                    right: px + 2.0,
                    bottom: pad_top + 2.5,
                },
                radiusX: 2.0,
                radiusY: 2.0,
            };
            rt.FillRoundedRectangle(&pin, &br);
        }
        if let Ok(br) = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.96, g: 0.97, b: 0.99, a: 1.0 }, None) {
            let text_w = HSTRING::from(label);
            let txt_rc = D2D_RECT_F {
                left: pad_x + 10.0,
                top: pad_top + 1.0,
                right: pad_x + w - 10.0,
                bottom: pad_top + h - 1.0,
            };
            rt.DrawText(
                &*text_w,
                font,
                &txt_rc,
                &br,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        rt.SetTransform(&saved);
    }
}

pub fn update(label: &str) {
    if !ensure_capsule() {
        return;
    }
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    CAPSULE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut() {
            let now = Instant::now();
            let dt = now.duration_since(st.last_tick).as_secs_f32();
            st.last_tick = now;
            if !st.visible {
                st.pendulum = Pendulum::default();
                st.last_x = Some(pt.x);
            } else if let Some(prev_x) = st.last_x.replace(pt.x)
                && pt.x != prev_x
            {
                let vx = (pt.x - prev_x) as f32 / dt.max(0.004);
                st.pendulum.impulse(vx);
            }
            st.label.clear();
            st.label.push_str(label);
            st.visible = true;
            st.pendulum.step(dt);
            render_capsule(st, pt);
            unsafe {
                let _ = SetTimer(Some(st.hwnd), TIMER_PENDULUM, 16, None);
            }
        }
    });
}

pub fn hide() {
    CAPSULE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut()
            && st.visible
        {
            st.visible = false;
            st.last_x = None;
            st.pendulum = Pendulum::default();
            unsafe {
                let _ = KillTimer(Some(st.hwnd), TIMER_PENDULUM);
                let _ = ShowWindow(st.hwnd, SW_HIDE);
            }
        }
    });
}

//! Parametric Direct2D1 animated vector icon system for LumaShell (`luma-ui::icons`).
//!
//! Instead of static bitmaps or blurry emoji, high-frequency Shell & UI icons are drawn
//! as crisp DPI-independent Direct2D1 vector paths driven by spring progress `t ∈ [0.0, 1.0]`.

/// Unified DPI-independent Fluent vector icon set shared by `luma-files`, `luma-settings`,
/// `luma-ui-studio`, and `gpu-raw` (Topbar / Status Bar / Dock).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LumaIcon {
    // Navigation
    Back,
    Forward,
    Up,
    Refresh,
    // File & Command Bar Actions
    Plus,
    Cut,
    Copy,
    Paste,
    Rename,
    Zip,
    Delete,
    SelectAll,
    InvertSel,
    ClearSel,
    Search,
    Sort,
    ViewGrid,
    DualPane,
    PreviewPane,
    MoreDots,
    // Filesystem
    Cloud,
    CloudKeep,
    CloudDownload,
    ThisPc,
    Folder,
    Drive,
    Printer,
    Network,
    RecycleBin,
    File,
    // Status Bar / Shell
    Bell,
    Wifi,
    Ethernet,
    Bluetooth,
    Volume,
    VolumeMuted,
    FocusMoon,
    Wallpaper, ColorWheel, SparkleLight, MouseArrow, ScreenLock,
    ControlCenter,
    Monitor,
    ShowDesktop,
    Mic,
    Usb,
    Battery,
    Settings,
}

#[cfg(windows)]
pub mod d2d {
    use crate::widgets::RectF;
    use crate::theme::Rgba;
    use crate::widgets::d2d::LumaCanvas;
    use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;

    /// Helper: draws a smooth circular arc using anti-aliased D2D1 line segments.
    /// Angles are in radians (`-PI/2` is straight up).
    pub fn draw_arc(
        canvas: &LumaCanvas,
        cx: f32,
        cy: f32,
        radius: f32,
        start_rad: f32,
        end_rad: f32,
        stroke_width: f32,
        color: Rgba,
    ) {
        if color.a <= 0.003 || radius <= 0.2 {
            return;
        }
        let span = (end_rad - start_rad).abs();
        let segs = ((span * radius * 0.6).ceil() as usize).clamp(8, 28);
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let a0 = start_rad + (end_rad - start_rad) * t0;
            let a1 = start_rad + (end_rad - start_rad) * t1;
            canvas.draw_line(
                cx + a0.cos() * radius,
                cy + a0.sin() * radius,
                cx + a1.cos() * radius,
                cy + a1.sin() * radius,
                stroke_width,
                color,
            );
        }
    }

    fn fill_circle(canvas: &LumaCanvas, cx: f32, cy: f32, radius: f32, color: Rgba) {
        if color.a <= 0.003 || radius <= 0.1 {
            return;
        }
        unsafe {
            canvas.brush.SetColor(&color.to_d2d());
            let mut pt = D2D1_ELLIPSE::default().point;
            pt.X = cx;
            pt.Y = cy;
            let ell = D2D1_ELLIPSE {
                point: pt,
                radiusX: radius,
                radiusY: radius,
            };
            canvas.target.FillEllipse(&ell, &canvas.brush);
        }
    }

    // 按设置分类绘制独立配色的矢量图标。
    pub(crate) fn draw_category_icon(
        canvas: &LumaCanvas,
        label: &str,
        cx: f32,
        cy: f32,
        size: f32,
        dark: bool,
        alpha: f32,
    ) -> bool {
        let k = size / 20.;
        let color = |r, g, b| Rgba::from_u8(r, g, b, 255).mul_alpha(alpha);
        let sky = color(65, 199, 255);
        let blue = color(0, 126, 229);
        let emerald = color(0, 167, 150);
        let ink = color(34, 67, 97);
        let ice = color(241, 248, 255);
        let silver = if dark {
            color(207, 217, 228)
        } else {
            color(121, 142, 164)
        };
        let gray = if dark {
            color(139, 157, 178)
        } else {
            color(65, 81, 102)
        };
        let block = |x: f32, y: f32, w: f32, h: f32, r: f32, t| {
            canvas.fill_rounded(RectF::new(cx + k * x, cy + k * y, k * w, k * h), k * r, t);
        };
        let dot = |x: f32, y: f32, r: f32, t| fill_circle(canvas, cx + k * x, cy + k * y, r * k, t);
        let line = |x: f32, y: f32, u: f32, v: f32, w: f32, t| {
            canvas.draw_line(cx + k * x, cy + k * y, cx + k * u, cy + k * v, w * k, t)
        };
        match label {
            "主页" => {
                block(-7., -1., 14., 10., 1.8, silver);
                block(-4., -4., 8., 5., 1., silver);
                line(-9., 0., 0.8, -8., 3., color(255, 147, 34));
                line(-0.8, -8., 9., 0., 3., color(255, 175, 32));
                block(-2., 3., 4., 6., 0.6, ink);
            }
            "系统" => {
                block(-2., 4., 4., 3., 0.4, gray);
                block(-6., 7., 12., 1.6, 0.8, silver);
                block(-9., -7., 18., 12., 1.7, blue);
                block(-9., -7., 18., 9.5, 1.7, sky);
                block(-9., -7., 18., 4.5, 1.7, color(71, 224, 232));
            }
            "蓝牙和其他设备" | "蓝牙和其它设备" | "蓝牙和设备" => {
                block(-7.5, -10., 15., 20., 7.5, blue);
                draw_bluetooth_icon(canvas, cx, cy, 16. * k, 1., ice, ice);
            }
            "网络和 Internet" | "网络和Internet" => {
                draw_wifi_icon(
                    canvas,
                    cx,
                    cy + 0.5 * k,
                    size,
                    1.,
                    if dark { sky } else { blue },
                    ink,
                );
                dot(0., 6.9, 2.1, blue);
            }
            "个性化" => {
                dot(-6.4, 6.4, 2.9, color(243, 111, 37));
                line(-8., 8., -3., 4., 3.5, color(255, 167, 48));
                line(-3.7, 3.7, 1., -1., 5.7, silver);
                line(0., 0., 7.7, -7.7, 4.2, gray);
                dot(7.7, -7.7, 2.1, gray);
                line(0., -1., 7., -8., 1., silver);
            }
            "应用" => {
                for (x, y, t) in [
                    (-8., -8., sky),
                    (1., -8., color(163, 120, 239)),
                    (-8., 1., blue),
                    (1., 1., emerald),
                ] {
                    block(x, y, 7., 7., 1.7, t);
                }
            }
            "帐户" | "账户" => {
                dot(
                    0.,
                    -5.,
                    4.4,
                    if dark { color(53, 216, 185) } else { emerald },
                );
                block(-8., 0.8, 16., 8., 4., emerald);
                block(-5.6, 6.1, 11.2, 3., 1.5, color(0, 139, 134));
            }
            "时间和语言" => {
                dot(2., -2., 7.7, blue);
                block(-4.4, -3., 13., 1.5, 0.5, sky);
                block(1.5, -8.7, 1.5, 13., 0.6, sky);
                dot(-3.3, 3.3, 6.6, silver);
                dot(-3.3, 3.3, 5.3, ice);
                line(-3.3, 3.8, -3.3, -0.7, 1.3, ink);
                line(-3.9, 3.3, 0.5, 3.3, 1.3, ink);
            }
            "游戏" => {
                block(-8., -5.8, 16., 9., 4., silver);
                for sign in [-1., 1.] {
                    line(5. * sign, -1., 7. * sign, 4., 6., silver);
                    dot(7. * sign, 4., 3., silver);
                }
                line(-7., -1., -2., -1., 1.7, ink);
                line(-4.5, -3.5, -4.5, 1.5, 1.7, ink);
                dot(3., 0.5, 1.25, blue);
                dot(6., -2., 1.25, color(185, 58, 65));
            }
            "辅助功能" => {
                let tint = if dark { sky } else { blue };
                dot(0., -7.1, 2.6, tint);
                for sign in [-1., 1.] {
                    line(0., -1.4, sign * 8.4, -3.7, 2.4, tint);
                    line(0., 1., sign * 5.3, 9., 2.6, tint);
                }
                block(-1.8, -2.2, 3.6, 6., 1.3, tint);
            }
            "隐私和安全性" | "隐私和安全" => {
                block(-8., -7., 16., 10., 2.6, silver);
                dot(0., -2., 8., silver);
                line(-6.4, 2., 0.8, 8., 3.5, silver);
                line(6.4, 2., -0.8, 8., 3.5, silver);
                block(0., -7., 7.6, 9., 1.4, gray);
                line(5.7, 1., 0.8, 6.6, 3., gray);
                line(-4., -1., -1., 2., 1.7, ink);
                line(-2., 2., 4., -4., 1.7, ink);
            }
            "Windows 更新" | "Windows更新" => {
                dot(0., 0., 9.6, blue);
                for sign in [-1., 1.] {
                    let start = if sign > 0. {
                        0.15
                    } else {
                        std::f32::consts::PI + 0.15
                    };
                    draw_arc(canvas, cx, cy, 5.6 * k, start, start + 2.6, 1.6 * k, ice);
                    line(-5.6 * sign, 1.5 * sign, -5.6 * sign, 6. * sign, 1.6, ice);
                    line(-6. * sign, 2.3 * sign, -1.6 * sign, 2.3 * sign, 1.6, ice);
                }
            }
            _ => return false,
        }
        true
    }

    #[inline]
    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0).max(0.0001)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Animated vector **Wi-Fi** icon (`state_t`: `0.0 = Off`, `1.0 = On`).
    ///
    /// As `state_t` transitions `0 → 1`, the origin dot lights up first, followed sequentially
    /// by the inner, middle, and outer signal arcs rising outward. When turning off (`1 → 0`),
    /// the arcs retract/fade sequentially from outer to inner while a crisp diagonal slash draws in.
    pub fn draw_wifi_icon(
        canvas: &LumaCanvas,
        cx: f32,
        cy: f32,
        size: f32,
        state_t: f32,
        color: Rgba,
        muted_color: Rgba,
    ) {
        let t = state_t.clamp(0.0, 1.0);
        let origin_y = cy + size * 0.32;
        let sw = (size * 0.11).clamp(1.4, 2.4);

        // Staggered wave phases radiating from origin dot upward
        let p_dot = smoothstep(0.0, 0.28, t);
        let p_arc1 = smoothstep(0.16, 0.52, t);
        let p_arc2 = smoothstep(0.36, 0.76, t);
        let p_arc3 = smoothstep(0.56, 0.98, t);

        // Base dim silhouette when off so icon shape stays legible
        let ghost = muted_color.mul_alpha(0.32 * (1.0 - t));
        let start_a = -core::f32::consts::FRAC_PI_2 - 0.72;
        let end_a = -core::f32::consts::FRAC_PI_2 + 0.72;

        // Center origin dot
        let dot_r = (size * 0.095) * (0.65 + 0.35 * p_dot);
        fill_circle(canvas, cx, origin_y, dot_r, muted_color.lerp(color, p_dot));

        // 3 concentric signal arcs with sequential scale + opacity wave
        let radii = [size * 0.26, size * 0.45, size * 0.64];
        let phases = [p_arc1, p_arc2, p_arc3];
        for (&r_base, &p) in radii.iter().zip(phases.iter()) {
            if ghost.a > 0.01 {
                draw_arc(canvas, cx, origin_y, r_base, start_a, end_a, sw * 0.85, ghost);
            }
            if p > 0.01 {
                // Subtle outward rise as each wave materializes
                let r_anim = r_base * (0.82 + 0.18 * p);
                let half_span = 0.72 * (0.45 + 0.55 * p);
                let a0 = -core::f32::consts::FRAC_PI_2 - half_span;
                let a1 = -core::f32::consts::FRAC_PI_2 + half_span;
                draw_arc(canvas, cx, origin_y, r_anim, a0, a1, sw, color.mul_alpha(p));
            }
        }

        // Crisp diagonal slash animating in when disconnected
        let slash_p = smoothstep(0.45, 0.98, 1.0 - t);
        if slash_p > 0.01 {
            let x0 = cx - size * 0.38;
            let y0 = cy - size * 0.36;
            let x1 = x0 + size * 0.76 * slash_p;
            let y1 = y0 + size * 0.76 * slash_p;
            canvas.draw_line(x0, y0, x1, y1, sw, muted_color.mul_alpha(0.9 * slash_p));
        }
    }

    /// Animated vector **Bluetooth** rune with smooth active glow & scale pulse.
    pub fn draw_bluetooth_icon(
        canvas: &LumaCanvas,
        cx: f32,
        cy: f32,
        size: f32,
        state_t: f32,
        color: Rgba,
        muted_color: Rgba,
    ) {
        let t = state_t.clamp(0.0, 1.0);
        let col = muted_color.lerp(color, t);
        let pulse = 1.0 + (t * core::f32::consts::PI).sin() * 0.10;
        let h = size * 0.42 * pulse;
        let w = size * 0.25 * pulse;
        let sw = (size * 0.095).clamp(1.3, 2.0);

        // Spine
        canvas.draw_line(cx, cy - h, cx, cy + h, sw, col);
        // Upper loop
        canvas.draw_line(cx, cy - h, cx + w, cy - h * 0.45, sw, col);
        canvas.draw_line(cx + w, cy - h * 0.45, cx - w * 0.85, cy + h * 0.45, sw, col);
        // Lower loop
        canvas.draw_line(cx, cy + h, cx + w, cy + h * 0.45, sw, col);
        canvas.draw_line(cx + w, cy + h * 0.45, cx - w * 0.85, cy - h * 0.45, sw, col);
    }

    /// Animated vector **Focus / Do Not Disturb** crescent moon that smoothly tilts on toggle.
    pub fn draw_focus_moon_icon(
        canvas: &LumaCanvas,
        cx: f32,
        cy: f32,
        size: f32,
        state_t: f32,
        color: Rgba,
        muted_color: Rgba,
    ) {
        let t = state_t.clamp(0.0, 1.0);
        let col = muted_color.lerp(color, t);
        let rot = -0.35 + t * 0.35;
        let r = size * 0.38;
        let sw = (size * 0.11).clamp(1.5, 2.2);
        // Outer crescent arc
        draw_arc(canvas, cx, cy, r, 0.55 + rot, 4.55 + rot, sw, col);
        // Inner cutout arc connecting tips
        let (s0, c0) = (0.55 + rot).sin_cos();
        let (s1, c1) = (4.55 + rot).sin_cos();
        let mx = cx + (c0 + c1) * r * 0.35;
        let my = cy + (s0 + s1) * r * 0.35;
        canvas.draw_line(cx + c0 * r, cy + s0 * r, mx, my, sw * 0.9, col);
        canvas.draw_line(mx, my, cx + c1 * r, cy + s1 * r, sw * 0.9, col);
        // Subtle star dot that pops in when Focus is ON
        if t > 0.2 {
            let sp = smoothstep(0.2, 0.9, t);
            fill_circle(canvas, cx + r * 0.65, cy - r * 0.55, 1.8 * sp, col.mul_alpha(sp));
        }
    }

    /// Animated vector **Night Light / Brightness Sun** with rotating rays that extend with `level`.
    pub fn draw_sun_icon(
        canvas: &LumaCanvas,
        cx: f32,
        cy: f32,
        size: f32,
        level: f32,
        color: Rgba,
        muted_color: Rgba,
    ) {
        let t = level.clamp(0.0, 1.0);
        let col = muted_color.lerp(color, 0.35 + 0.65 * t);
        let sw = (size * 0.095).clamp(1.3, 2.0);
        let core_r = size * (0.17 + 0.04 * t);
        fill_circle(canvas, cx, cy, core_r, col);

        let ray_in = core_r + size * 0.09;
        let ray_len = size * (0.07 + 0.14 * t);
        let spin = t * 0.78; // smooth 45-degree rotation
        for i in 0..8 {
            let a = spin + (i as f32) * core::f32::consts::FRAC_PI_4;
            let (s, c) = a.sin_cos();
            canvas.draw_line(
                cx + c * ray_in,
                cy + s * ray_in,
                cx + c * (ray_in + ray_len),
                cy + s * (ray_in + ray_len),
                sw,
                col,
            );
        }
    }

    /// Animated vector **Volume / Speaker** icon whose 3 sound waves appear sequentially with `level`.
    pub fn draw_volume_icon(
        canvas: &LumaCanvas,
        cx: f32,
        cy: f32,
        size: f32,
        level: f32,
        color: Rgba,
        muted_color: Rgba,
    ) {
        let v = level.clamp(0.0, 1.0);
        let col = if v <= 0.01 { muted_color } else { color };
        let sw = (size * 0.10).clamp(1.3, 2.0);
        let sx = cx - size * 0.18;

        // Speaker box + cone
        canvas.draw_line(sx - size * 0.22, cy - size * 0.14, sx - size * 0.06, cy - size * 0.14, sw, col);
        canvas.draw_line(sx - size * 0.22, cy - size * 0.14, sx - size * 0.22, cy + size * 0.14, sw, col);
        canvas.draw_line(sx - size * 0.22, cy + size * 0.14, sx - size * 0.06, cy + size * 0.14, sw, col);
        canvas.draw_line(sx - size * 0.06, cy - size * 0.14, sx + size * 0.14, cy - size * 0.32, sw, col);
        canvas.draw_line(sx + size * 0.14, cy - size * 0.32, sx + size * 0.14, cy + size * 0.32, sw, col);
        canvas.draw_line(sx + size * 0.14, cy + size * 0.32, sx - size * 0.06, cy + size * 0.14, sw, col);

        if v <= 0.01 {
            // Mute cross
            let mx = sx + size * 0.36;
            let r = size * 0.16;
            canvas.draw_line(mx - r, cy - r, mx + r, cy + r, sw, muted_color);
            canvas.draw_line(mx + r, cy - r, mx - r, cy + r, sw, muted_color);
        } else {
            let p1 = smoothstep(0.01, 0.25, v);
            let p2 = smoothstep(0.30, 0.62, v);
            let p3 = smoothstep(0.65, 0.95, v);
            let wx = sx + size * 0.16;
            for (r, p) in [(size * 0.16, p1), (size * 0.28, p2), (size * 0.40, p3)] {
                if p > 0.01 {
                    draw_arc(canvas, wx, cy, r, -0.72, 0.72, sw * 0.9, col.mul_alpha(p));
                }
            }
        }
    }

    use crate::icons::LumaIcon;
    use windows::Win32::Graphics::Direct2D::{
        ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ROUNDED_RECT,
    };
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

    macro_rules! d2d_pt {
        ($x:expr, $y:expr) => {{
            let mut p = D2D1_ELLIPSE::default().point;
            p.X = $x;
            p.Y = $y;
            p
        }};
    }

    #[inline]
    unsafe fn line(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        sw: f32,
    ) {
        unsafe {
            target.DrawLine(d2d_pt!(x0, y0), d2d_pt!(x1, y1), brush, sw, None);
        }
    }

    #[inline]
    unsafe fn stroke_rr(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        l: f32,
        t: f32,
        r: f32,
        b: f32,
        rad: f32,
        sw: f32,
    ) {
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                radiusX: rad,
                radiusY: rad,
            };
            target.DrawRoundedRectangle(&rr, brush, sw, None);
        }
    }

    #[inline]
    unsafe fn fill_rr(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        l: f32,
        t: f32,
        r: f32,
        b: f32,
        rad: f32,
    ) {
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                radiusX: rad,
                radiusY: rad,
            };
            target.FillRoundedRectangle(&rr, brush);
        }
    }

    #[inline]
    unsafe fn arc_rt(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        radius: f32,
        start_rad: f32,
        end_rad: f32,
        sw: f32,
    ) {
        let span = (end_rad - start_rad).abs();
        let segs = ((span * radius * 0.7).ceil() as usize).clamp(8, 24);
        for i in 0..segs {
            let a0 = start_rad + (end_rad - start_rad) * (i as f32 / segs as f32);
            let a1 = start_rad + (end_rad - start_rad) * ((i + 1) as f32 / segs as f32);
            unsafe {
                line(
                    target,
                    brush,
                    cx + a0.cos() * radius,
                    cy + a0.sin() * radius,
                    cx + a1.cos() * radius,
                    cy + a1.sin() * radius,
                    sw,
                );
            }
        }
    }

    #[inline]
    unsafe fn dot_rt(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        r: f32,
    ) {
        unsafe {
            let mut pt = D2D1_ELLIPSE::default().point;
            pt.X = cx;
            pt.Y = cy;
            target.FillEllipse(&D2D1_ELLIPSE { point: pt, radiusX: r, radiusY: r }, brush);
        }
    }

    #[inline]
    unsafe fn ring_rt(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        r: f32,
        sw: f32,
    ) {
        unsafe {
            let mut pt = D2D1_ELLIPSE::default().point;
            pt.X = cx;
            pt.Y = cy;
            target.DrawEllipse(&D2D1_ELLIPSE { point: pt, radiusX: r, radiusY: r }, brush, sw, None);
        }
    }

    /// Draws any `LumaIcon` centered at `(cx, cy)` onto any Direct2D1 render target
    /// (`ID2D1HwndRenderTarget`, `ID2D1DeviceContext`, or `LumaCanvas`).
    pub fn draw_icon(
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        icon: LumaIcon,
        cx: f32,
        cy: f32,
        size: f32,
        color: Rgba,
    ) {
        if color.a <= 0.003 || size <= 1.0 {
            return;
        }
        let s = size;
        let h = s * 0.5;
        let sw = (s * 0.095).clamp(1.2, 2.0);
        unsafe {
            brush.SetColor(&color.to_d2d());
            match icon {
                LumaIcon::Back => {
                    line(target, brush, cx + h * 0.58, cy, cx - h * 0.56, cy, sw);
                    line(target, brush, cx - h * 0.56, cy, cx - h * 0.06, cy - h * 0.52, sw);
                    line(target, brush, cx - h * 0.56, cy, cx - h * 0.06, cy + h * 0.52, sw);
                }
                LumaIcon::Forward => {
                    line(target, brush, cx - h * 0.58, cy, cx + h * 0.56, cy, sw);
                    line(target, brush, cx + h * 0.56, cy, cx + h * 0.06, cy - h * 0.52, sw);
                    line(target, brush, cx + h * 0.56, cy, cx + h * 0.06, cy + h * 0.52, sw);
                }
                LumaIcon::Up => {
                    line(target, brush, cx, cy + h * 0.58, cx, cy - h * 0.56, sw);
                    line(target, brush, cx, cy - h * 0.56, cx - h * 0.50, cy - h * 0.06, sw);
                    line(target, brush, cx, cy - h * 0.56, cx + h * 0.50, cy - h * 0.06, sw);
                }
                LumaIcon::Refresh => {
                    let r = h * 0.62;
                    arc_rt(target, brush, cx, cy, r, -0.55, 4.35, sw);
                    let ax = cx + (-0.55f32).cos() * r;
                    let ay = cy + (-0.55f32).sin() * r;
                    line(target, brush, ax, ay, ax - h * 0.36, ay - h * 0.04, sw);
                    line(target, brush, ax, ay, ax + h * 0.04, ay - h * 0.38, sw);
                }
                LumaIcon::Plus => {
                    line(target, brush, cx - h * 0.58, cy, cx + h * 0.58, cy, sw * 1.05);
                    line(target, brush, cx, cy - h * 0.58, cx, cy + h * 0.58, sw * 1.05);
                }
                LumaIcon::Cut => {
                    ring_rt(target, brush, cx - h * 0.42, cy + h * 0.42, h * 0.24, sw);
                    ring_rt(target, brush, cx + h * 0.42, cy + h * 0.42, h * 0.24, sw);
                    line(target, brush, cx - h * 0.24, cy + h * 0.24, cx + h * 0.46, cy - h * 0.60, sw);
                    line(target, brush, cx + h * 0.24, cy + h * 0.24, cx - h * 0.46, cy - h * 0.60, sw);
                }
                LumaIcon::Copy => {
                    stroke_rr(target, brush, cx - h * 0.22, cy - h * 0.22, cx + h * 0.62, cy + h * 0.66, 2.0, sw);
                    line(target, brush, cx - h * 0.58, cy + h * 0.30, cx - h * 0.58, cy - h * 0.58, sw);
                    line(target, brush, cx - h * 0.58, cy - h * 0.58, cx + h * 0.24, cy - h * 0.58, sw);
                }
                LumaIcon::Paste => {
                    stroke_rr(target, brush, cx - h * 0.54, cy - h * 0.44, cx + h * 0.54, cy + h * 0.70, 2.2, sw);
                    fill_rr(target, brush, cx - h * 0.28, cy - h * 0.64, cx + h * 0.28, cy - h * 0.34, 1.4);
                    line(target, brush, cx - h * 0.26, cy + h * 0.02, cx + h * 0.26, cy + h * 0.02, sw * 0.85);
                    line(target, brush, cx - h * 0.26, cy + h * 0.30, cx + h * 0.14, cy + h * 0.30, sw * 0.85);
                }
                LumaIcon::Rename => {
                    line(target, brush, cx - h * 0.56, cy + h * 0.58, cx + h * 0.28, cy - h * 0.26, sw);
                    line(target, brush, cx + h * 0.28, cy - h * 0.26, cx + h * 0.56, cy - h * 0.54, sw * 1.15);
                    line(target, brush, cx - h * 0.56, cy + h * 0.58, cx - h * 0.20, cy + h * 0.50, sw);
                    line(target, brush, cx - h * 0.56, cy + h * 0.66, cx + h * 0.58, cy + h * 0.66, sw * 0.85);
                }
                LumaIcon::Zip => {
                    stroke_rr(target, brush, cx - h * 0.58, cy - h * 0.62, cx + h * 0.58, cy + h * 0.64, 2.2, sw);
                    for i in 0..3 {
                        let yy = cy - h * 0.36 + i as f32 * (h * 0.32);
                        let dx = if i % 2 == 0 { -h * 0.10 } else { h * 0.10 };
                        fill_rr(target, brush, cx + dx - 1.2, yy - 1.0, cx + dx + 1.2, yy + 1.2, 0.8);
                    }
                    stroke_rr(target, brush, cx - h * 0.18, cy + h * 0.20, cx + h * 0.18, cy + h * 0.48, 1.0, sw * 0.85);
                }
                LumaIcon::Delete => {
                    line(target, brush, cx - h * 0.62, cy - h * 0.42, cx + h * 0.62, cy - h * 0.42, sw);
                    line(target, brush, cx - h * 0.24, cy - h * 0.64, cx + h * 0.24, cy - h * 0.64, sw);
                    stroke_rr(target, brush, cx - h * 0.44, cy - h * 0.42, cx + h * 0.44, cy + h * 0.66, 2.0, sw);
                    line(target, brush, cx - h * 0.14, cy - h * 0.14, cx - h * 0.14, cy + h * 0.38, sw * 0.85);
                    line(target, brush, cx + h * 0.14, cy - h * 0.14, cx + h * 0.14, cy + h * 0.38, sw * 0.85);
                }
                LumaIcon::SelectAll => {
                    stroke_rr(target, brush, cx - h * 0.58, cy - h * 0.58, cx + h * 0.58, cy + h * 0.58, 2.4, sw);
                    line(target, brush, cx - h * 0.30, cy + h * 0.02, cx - h * 0.06, cy + h * 0.28, sw);
                    line(target, brush, cx - h * 0.06, cy + h * 0.28, cx + h * 0.34, cy - h * 0.22, sw);
                }
                LumaIcon::InvertSel => {
                    line(target, brush, cx - h * 0.56, cy - h * 0.24, cx + h * 0.54, cy - h * 0.24, sw);
                    line(target, brush, cx + h * 0.54, cy - h * 0.24, cx + h * 0.22, cy - h * 0.54, sw);
                    line(target, brush, cx + h * 0.56, cy + h * 0.26, cx - h * 0.54, cy + h * 0.26, sw);
                    line(target, brush, cx - h * 0.54, cy + h * 0.26, cx - h * 0.22, cy + h * 0.56, sw);
                }
                LumaIcon::ClearSel => {
                    stroke_rr(target, brush, cx - h * 0.58, cy - h * 0.58, cx + h * 0.58, cy + h * 0.58, 2.4, sw);
                    line(target, brush, cx - h * 0.26, cy, cx + h * 0.26, cy, sw);
                }
                LumaIcon::Search => {
                    let r = h * 0.46;
                    let gx = cx - h * 0.14;
                    let gy = cy - h * 0.14;
                    ring_rt(target, brush, gx, gy, r, sw);
                    line(target, brush, gx + r * 0.72, gy + r * 0.72, cx + h * 0.64, cy + h * 0.64, sw * 1.1);
                }
                LumaIcon::Sort => {
                    line(target, brush, cx - h * 0.30, cy + h * 0.52, cx - h * 0.30, cy - h * 0.52, sw);
                    line(target, brush, cx - h * 0.30, cy - h * 0.52, cx - h * 0.56, cy - h * 0.20, sw);
                    line(target, brush, cx + h * 0.30, cy - h * 0.52, cx + h * 0.30, cy + h * 0.52, sw);
                    line(target, brush, cx + h * 0.30, cy + h * 0.52, cx + h * 0.56, cy + h * 0.20, sw);
                }
                LumaIcon::ViewGrid => {
                    let g = h * 0.12;
                    let b = h * 0.56;
                    stroke_rr(target, brush, cx - b, cy - b, cx - g, cy - g, 1.4, sw);
                    stroke_rr(target, brush, cx + g, cy - b, cx + b, cy - g, 1.4, sw);
                    stroke_rr(target, brush, cx - b, cy + g, cx - g, cy + b, 1.4, sw);
                    stroke_rr(target, brush, cx + g, cy + g, cx + b, cy + b, 1.4, sw);
                }
                LumaIcon::DualPane => {
                    stroke_rr(target, brush, cx - h * 0.66, cy - h * 0.54, cx + h * 0.66, cy + h * 0.54, 2.2, sw);
                    line(target, brush, cx, cy - h * 0.54, cx, cy + h * 0.54, sw);
                }
                LumaIcon::PreviewPane => {
                    stroke_rr(target, brush, cx - h * 0.66, cy - h * 0.54, cx + h * 0.66, cy + h * 0.54, 2.2, sw);
                    line(target, brush, cx + h * 0.16, cy - h * 0.54, cx + h * 0.16, cy + h * 0.54, sw);
                    fill_rr(target, brush, cx + h * 0.24, cy - h * 0.38, cx + h * 0.52, cy + h * 0.38, 1.0);
                }
                LumaIcon::MoreDots => {
                    let r = (s * 0.085).clamp(1.1, 1.8);
                    dot_rt(target, brush, cx - h * 0.48, cy, r);
                    dot_rt(target, brush, cx, cy, r);
                    dot_rt(target, brush, cx + h * 0.48, cy, r);
                }
                LumaIcon::ThisPc => {
                    stroke_rr(target, brush, cx - h * 0.68, cy - h * 0.58, cx + h * 0.68, cy + h * 0.28, 2.2, sw);
                    line(target, brush, cx, cy + h * 0.28, cx, cy + h * 0.60, sw);
                    line(target, brush, cx - h * 0.38, cy + h * 0.60, cx + h * 0.38, cy + h * 0.60, sw);
                }
                LumaIcon::Cloud | LumaIcon::CloudKeep | LumaIcon::CloudDownload => {
                    let u = s / 20.;
                    let pen = (s * 0.08).clamp(1.0, 1.8);
                    arc_rt(target, brush, cx - 5.*u, cy + u, 3.5*u, 1.57, 4.71, pen);
                    arc_rt(target, brush, cx, cy - 1.5*u, 5.*u, 3.33, 6.18, pen);
                    arc_rt(target, brush, cx + 5.*u, cy + 1.25*u, 3.25*u, -1.57, 1.57, pen);
                    if icon == LumaIcon::Cloud {
                        line(target, brush, cx - 5.*u, cy + 4.5*u, cx + 5.*u, cy + 4.5*u, pen);
                    } else {
                        line(target, brush, cx - 5.*u, cy + 4.5*u, cx - 4.*u, cy + 4.5*u, pen);
                        line(target, brush, cx + 4.*u, cy + 4.5*u, cx + 5.*u, cy + 4.5*u, pen);
                        if icon == LumaIcon::CloudKeep {
                            line(target, brush, cx - 3.*u, cy + 1.5*u, cx - u, cy + 4.*u, pen);
                            line(target, brush, cx - u, cy + 4.*u, cx + 3.5*u, cy - 1.5*u, pen);
                        } else {
                            line(target, brush, cx, cy - 1.5*u, cx, cy + 7.*u, pen);
                            for side in [-1., 1.] {
                                line(target, brush, cx, cy + 7.*u, cx + side * 3.*u, cy + 4.*u, pen);
                            }
                        }
                    }
                }
                LumaIcon::Folder => {
                    let back = Rgba::new(color.r * 0.78, color.g * 0.82, color.b * 0.92, color.a);
                    brush.SetColor(&back.to_d2d());
                    fill_rr(target, brush, cx - h * 0.70, cy - h * 0.62, cx - h * 0.04, cy - h * 0.24, 2.0);
                    brush.SetColor(&color.to_d2d());
                    fill_rr(target, brush, cx - h * 0.70, cy - h * 0.36, cx + h * 0.70, cy + h * 0.62, 2.6);
                    let rim = Rgba::new(1.0, 1.0, 1.0, 0.26 * color.a);
                    brush.SetColor(&rim.to_d2d());
                    line(target, brush, cx - h * 0.56, cy - h * 0.24, cx + h * 0.56, cy - h * 0.24, 1.0);
                }
                LumaIcon::Printer => {
                    let unit = s / 16.;
                    let pen = (1.25 * unit).clamp(1.1, 2.3);
                    let paper = 4. * unit;
                    let edge = 6.75 * unit;
                    let top = cy - 3. * unit;
                    let feed = cy + unit;
                    stroke_rr(target, brush, cx - paper, cy - edge, cx + paper, top, unit, pen);
                    line(target, brush, cx - edge, top, cx + edge, top, pen);
                    for dir in [-1., 1.] {
                        let end = cx + dir * edge;
                        line(target, brush, end, top - pen * 0.5, end, cy + 4. * unit, pen);
                        line(target, brush, end + dir * pen * 0.5, cy + 3.5 * unit,
                            cx + dir * paper, cy + 3.5 * unit, pen);
                    }
                    stroke_rr(target, brush, cx - paper, feed, cx + paper, cy + edge, unit, pen);
                    dot_rt(target, brush, cx + 4.5 * unit, cy - unit, 0.85 * unit);
                    line(target, brush, cx - 2. * unit, cy + 3.75 * unit,
                        cx + 2. * unit, cy + 3.75 * unit, pen * 0.85);
                }
                LumaIcon::Drive => {
                    stroke_rr(target, brush, cx - h * 0.68, cy - h * 0.42, cx + h * 0.68, cy + h * 0.46, 2.6, sw);
                    line(target, brush, cx - h * 0.46, cy + h * 0.14, cx + h * 0.18, cy + h * 0.14, sw);
                    dot_rt(target, brush, cx + h * 0.42, cy + h * 0.14, (s * 0.08).clamp(1.1, 1.8));
                }
                LumaIcon::Network => {
                    let r = h * 0.64;
                    ring_rt(target, brush, cx, cy, r, sw);
                    line(target, brush, cx - r, cy, cx + r, cy, sw * 0.85);
                    line(target, brush, cx, cy - r, cx, cy + r, sw * 0.85);
                    arc_rt(target, brush, cx - r * 0.55, cy, r * 0.95, -0.78, 0.78, sw * 0.8);
                    arc_rt(target, brush, cx + r * 0.55, cy, r * 0.95, core::f32::consts::PI - 0.78, core::f32::consts::PI + 0.78, sw * 0.8);
                }
                LumaIcon::RecycleBin => {
                    line(target, brush, cx - h * 0.62, cy - h * 0.44, cx + h * 0.62, cy - h * 0.44, sw);
                    line(target, brush, cx - h * 0.24, cy - h * 0.66, cx + h * 0.24, cy - h * 0.66, sw);
                    stroke_rr(target, brush, cx - h * 0.46, cy - h * 0.44, cx + h * 0.46, cy + h * 0.66, 2.2, sw);
                    line(target, brush, cx - h * 0.16, cy - h * 0.12, cx - h * 0.16, cy + h * 0.40, sw * 0.85);
                    line(target, brush, cx + h * 0.16, cy - h * 0.12, cx + h * 0.16, cy + h * 0.40, sw * 0.85);
                }
                LumaIcon::File => {
                    stroke_rr(target, brush, cx - h * 0.52, cy - h * 0.66, cx + h * 0.52, cy + h * 0.66, 2.0, sw);
                    line(target, brush, cx - h * 0.26, cy - h * 0.16, cx + h * 0.26, cy - h * 0.16, sw * 0.85);
                    line(target, brush, cx - h * 0.26, cy + h * 0.14, cx + h * 0.26, cy + h * 0.14, sw * 0.85);
                    line(target, brush, cx - h * 0.26, cy + h * 0.42, cx + h * 0.08, cy + h * 0.42, sw * 0.85);
                }
                LumaIcon::Bell => {
                    let r = h * 0.48;
                    arc_rt(target, brush, cx, cy - h * 0.12, r, core::f32::consts::PI, core::f32::consts::TAU, sw);
                    line(target, brush, cx - r, cy - h * 0.12, cx - h * 0.60, cy + h * 0.36, sw);
                    line(target, brush, cx + r, cy - h * 0.12, cx + h * 0.60, cy + h * 0.36, sw);
                    line(target, brush, cx - h * 0.64, cy + h * 0.36, cx + h * 0.64, cy + h * 0.36, sw);
                    dot_rt(target, brush, cx, cy + h * 0.58, (s * 0.09).clamp(1.2, 1.9));
                }
                LumaIcon::Wifi => {
                    let oy = cy + h * 0.48;
                    dot_rt(target, brush, cx, oy, (s * 0.085).clamp(1.1, 1.8));
                    let a0 = -core::f32::consts::FRAC_PI_2 - 0.72;
                    let a1 = -core::f32::consts::FRAC_PI_2 + 0.72;
                    arc_rt(target, brush, cx, oy, s * 0.26, a0, a1, sw);
                    arc_rt(target, brush, cx, oy, s * 0.44, a0, a1, sw);
                    arc_rt(target, brush, cx, oy, s * 0.62, a0, a1, sw);
                }
                LumaIcon::Ethernet => {
                    stroke_rr(target, brush, cx - h * 0.62, cy - h * 0.52, cx + h * 0.62, cy + h * 0.36, 2.0, sw);
                    line(target, brush, cx - h * 0.28, cy + h * 0.36, cx - h * 0.28, cy + h * 0.64, sw);
                    line(target, brush, cx + h * 0.28, cy + h * 0.36, cx + h * 0.28, cy + h * 0.64, sw);
                    line(target, brush, cx - h * 0.42, cy + h * 0.64, cx + h * 0.42, cy + h * 0.64, sw);
                }
                LumaIcon::Bluetooth => {
                    let bh = h * 0.76;
                    let bw = h * 0.44;
                    line(target, brush, cx, cy - bh, cx, cy + bh, sw);
                    line(target, brush, cx, cy - bh, cx + bw, cy - bh * 0.42, sw);
                    line(target, brush, cx + bw, cy - bh * 0.42, cx - bw * 0.85, cy + bh * 0.42, sw);
                    line(target, brush, cx, cy + bh, cx + bw, cy + bh * 0.42, sw);
                    line(target, brush, cx + bw, cy + bh * 0.42, cx - bw * 0.85, cy - bh * 0.42, sw);
                }
                LumaIcon::Volume | LumaIcon::VolumeMuted => {
                    let sx = cx - h * 0.24;
                    line(target, brush, sx - h * 0.36, cy - h * 0.24, sx - h * 0.12, cy - h * 0.24, sw);
                    line(target, brush, sx - h * 0.36, cy - h * 0.24, sx - h * 0.36, cy + h * 0.24, sw);
                    line(target, brush, sx - h * 0.36, cy + h * 0.24, sx - h * 0.12, cy + h * 0.24, sw);
                    line(target, brush, sx - h * 0.12, cy - h * 0.24, sx + h * 0.22, cy - h * 0.54, sw);
                    line(target, brush, sx + h * 0.22, cy - h * 0.54, sx + h * 0.22, cy + h * 0.54, sw);
                    line(target, brush, sx + h * 0.22, cy + h * 0.54, sx - h * 0.12, cy + h * 0.24, sw);
                    if matches!(icon, LumaIcon::VolumeMuted) {
                        let mx = sx + h * 0.60;
                        let r = h * 0.24;
                        line(target, brush, mx - r, cy - r, mx + r, cy + r, sw);
                        line(target, brush, mx + r, cy - r, mx - r, cy + r, sw);
                    } else {
                        let wx = sx + h * 0.26;
                        arc_rt(target, brush, wx, cy, h * 0.34, -0.70, 0.70, sw * 0.9);
                        arc_rt(target, brush, wx, cy, h * 0.62, -0.70, 0.70, sw * 0.9);
                    }
                }
                LumaIcon::FocusMoon => {
                    let r = h * 0.60;
                    arc_rt(target, brush, cx, cy, r, 0.55, 4.55, sw);
                    let (s0, c0) = 0.55f32.sin_cos();
                    let (s1, c1) = 4.55f32.sin_cos();
                    let mx = cx + (c0 + c1) * r * 0.35;
                    let my = cy + (s0 + s1) * r * 0.35;
                    line(target, brush, cx + c0 * r, cy + s0 * r, mx, my, sw * 0.9);
                    line(target, brush, mx, my, cx + c1 * r, cy + s1 * r, sw * 0.9);
                }
                LumaIcon::Wallpaper | LumaIcon::ColorWheel | LumaIcon::SparkleLight | LumaIcon::MouseArrow | LumaIcon::ScreenLock => {
                    let stroke=|x:f32,y:f32,u:f32,v:f32|line(target,brush,cx+x*h,cy+y*h,cx+u*h,cy+v*h,sw);
                    let frame=|x:f32,y:f32,w:f32,z:f32,r:f32|stroke_rr(target,brush,cx+x*h,cy+y*h,cx+w*h,cy+z*h,r*h,sw);
                    match icon {
                        LumaIcon::Wallpaper=>{frame(-0.83,-0.64,0.83,0.64,0.15);stroke(-0.8,0.38,-0.22,-0.16);stroke(-0.22,-0.16,0.48,0.61);dot_rt(target,brush,cx+h*0.4,cy-h*0.25,h*0.14);}
                        LumaIcon::ScreenLock=>{frame(-0.66,-0.12,0.66,0.76,0.14);frame(-0.4,-0.78,0.4,-0.12,0.29);stroke(0.,0.22,0.,0.42);}
                        LumaIcon::MouseArrow=>{let pts=[(-0.62,-0.78),(0.72,0.12),(0.15,0.16),(0.49,0.72),(0.19,0.84),(-0.15,0.29),(-0.5,0.66),(-0.62,-0.78)];for w in pts.windows(2){stroke(w[0].0,w[0].1,w[1].0,w[1].1);}}
                        LumaIcon::ColorWheel=>{frame(-0.8,-0.8,0.8,0.8,0.8);for (dx,dy) in [(-0.38,-0.1),(0.,-0.43),(0.38,-0.1),(0.,0.36)]{dot_rt(target,brush,cx+h*dx,cy+h*dy,h*0.12);}}
                        _=>{for d in [-1.,1.]{for e in [-1.,1.]{stroke(0.,d*0.85,e*0.26,d*0.26);stroke(e*0.26,d*0.26,e*0.85,0.);}}}
                    }
                }
                LumaIcon::ControlCenter => {
                    let pen=(h*0.17).clamp(1.1,2.2);
                    for d in [-1.,1.] {
                        let y=cy+d*h*0.39;
                        let x=cx-d*h*0.30;
                        line(target,brush,cx-h*0.82,y,x-h*0.24,y,pen);
                        line(target,brush,x+h*0.24,y,cx+h*0.82,y,pen);
                        dot_rt(target,brush,x,y,h*0.255);
                    }
                }
                LumaIcon::Monitor => {
                    fill_rr(target, brush, cx - h * 0.60, cy - h * 0.10, cx - h * 0.30, cy + h * 0.56, 1.0);
                    fill_rr(target, brush, cx - h * 0.15, cy - h * 0.58, cx + h * 0.15, cy + h * 0.56, 1.0);
                    fill_rr(target, brush, cx + h * 0.30, cy - h * 0.32, cx + h * 0.60, cy + h * 0.56, 1.0);
                }
                LumaIcon::ShowDesktop => {
                    stroke_rr(target, brush, cx - h * 0.68, cy - h * 0.52, cx + h * 0.68, cy + h * 0.52, 2.0, sw);
                    fill_rr(target, brush, cx + h * 0.28, cy - h * 0.44, cx + h * 0.60, cy + h * 0.44, 1.0);
                }
                LumaIcon::Mic => {
                    stroke_rr(target, brush, cx - h * 0.26, cy - h * 0.64, cx + h * 0.26, cy + h * 0.14, h * 0.26, sw);
                    arc_rt(target, brush, cx, cy + h * 0.06, h * 0.46, 0.15, core::f32::consts::PI - 0.15, sw);
                    line(target, brush, cx, cy + h * 0.52, cx, cy + h * 0.72, sw);
                    line(target, brush, cx - h * 0.26, cy + h * 0.72, cx + h * 0.26, cy + h * 0.72, sw);
                }
                LumaIcon::Usb => {
                    line(target, brush, cx, cy + h * 0.64, cx, cy - h * 0.58, sw);
                    line(target, brush, cx, cy - h * 0.58, cx - h * 0.22, cy - h * 0.32, sw);
                    line(target, brush, cx, cy - h * 0.58, cx + h * 0.22, cy - h * 0.32, sw);
                    line(target, brush, cx, cy + h * 0.20, cx - h * 0.40, cy - h * 0.12, sw);
                    dot_rt(target, brush, cx - h * 0.42, cy - h * 0.14, (s * 0.08).clamp(1.1, 1.7));
                    line(target, brush, cx, cy + h * 0.02, cx + h * 0.40, cy - h * 0.22, sw);
                    fill_rr(target, brush, cx + h * 0.28, cy - h * 0.34, cx + h * 0.52, cy - h * 0.10, 0.8);
                    dot_rt(target, brush, cx, cy + h * 0.62, (s * 0.10).clamp(1.3, 2.0));
                }
                LumaIcon::Battery => {
                    stroke_rr(target, brush, cx - h * 0.72, cy - h * 0.40, cx + h * 0.54, cy + h * 0.40, 2.0, sw);
                    fill_rr(target, brush, cx + h * 0.56, cy - h * 0.18, cx + h * 0.74, cy + h * 0.18, 0.8);
                    fill_rr(target, brush, cx - h * 0.54, cy - h * 0.22, cx + h * 0.24, cy + h * 0.22, 1.0);
                }
                LumaIcon::Settings => {
                    ring_rt(target, brush, cx, cy, h * 0.30, sw);
                    for i in 0..8 {
                        let a = i as f32 * core::f32::consts::FRAC_PI_4;
                        let (sn, cs) = a.sin_cos();
                        line(target, brush, cx + cs * h * 0.44, cy + sn * h * 0.44, cx + cs * h * 0.66, cy + sn * h * 0.66, sw);
                    }
                }
            }
        }
    }

    /// Draws a refined Wi-Fi signal icon showing 0..=3 active arcs
        /// (weak = dot + 1 arc, medium = dot + 2 arcs, strong = dot + 3 arcs).
        pub fn draw_wifi_signal(
            target: &ID2D1RenderTarget,
            brush: &ID2D1SolidColorBrush,
            cx: f32,
            cy: f32,
            s: f32,
            color: Rgba,
            bars: u8,
        ) {
            let h = s * 0.5;
            let sw = (s * 0.088).clamp(1.2, 1.9);
            let oy = cy + h * 0.48;
            let a0 = -core::f32::consts::FRAC_PI_2 - 0.72;
            let a1 = -core::f32::consts::FRAC_PI_2 + 0.72;
            let faint = color.mul_alpha(0.22);
            unsafe {
                brush.SetColor(&color.to_d2d());
                dot_rt(target, brush, cx, oy, (s * 0.088).clamp(1.15, 1.85));
                let radii = [s * 0.26, s * 0.44, s * 0.62];
                for (idx, &rad) in radii.iter().enumerate() {
                    let active = (idx as u8) < bars;
                    brush.SetColor(&(if active { color } else { faint }).to_d2d());
                    arc_rt(target, brush, cx, oy, rad, a0, a1, sw);
                }
            }
        }

        /// Draws a refined speaker volume icon with 0 (muted cross), 1 (low), 2 (mid), or 3 (high) wave arcs.
        pub fn draw_volume_level(
            target: &ID2D1RenderTarget,
            brush: &ID2D1SolidColorBrush,
            cx: f32,
            cy: f32,
            s: f32,
            color: Rgba,
            muted: bool,
            bars: u8,
        ) {
            let h = s * 0.5;
            let sw = (s * 0.088).clamp(1.2, 1.85);
            let sx = cx - h * 0.30;
            unsafe {
                brush.SetColor(&color.to_d2d());
                line(target, brush, sx - h * 0.36, cy - h * 0.24, sx - h * 0.12, cy - h * 0.24, sw);
                line(target, brush, sx - h * 0.36, cy - h * 0.24, sx - h * 0.36, cy + h * 0.24, sw);
                line(target, brush, sx - h * 0.36, cy + h * 0.24, sx - h * 0.12, cy + h * 0.24, sw);
                line(target, brush, sx - h * 0.12, cy - h * 0.24, sx + h * 0.20, cy - h * 0.52, sw);
                line(target, brush, sx + h * 0.20, cy - h * 0.52, sx + h * 0.20, cy + h * 0.52, sw);
                line(target, brush, sx + h * 0.20, cy + h * 0.52, sx - h * 0.12, cy + h * 0.24, sw);
                if muted || bars == 0 {
                    let mx = sx + h * 0.58;
                    let r = h * 0.24;
                    line(target, brush, mx - r, cy - r, mx + r, cy + r, sw);
                    line(target, brush, mx + r, cy - r, mx - r, cy + r, sw);
                } else {
                    let wx = sx + h * 0.26;
                    let radii = [h * 0.30, h * 0.54, h * 0.78];
                    for (idx, &rad) in radii.iter().enumerate() {
                        if (idx as u8) < bars {
                            arc_rt(target, brush, wx, cy, rad, -0.70, 0.70, sw * 0.88);
                        }
                    }
                }
            }
        }

    /// Maps a 0..=100 percentage (volume or Wi-Fi signal) to 0..=3 discrete icon bars.
    pub fn bars_from_percent(percent: u8) -> u8 {
        match percent {
            0 => 0,
            1..=33 => 1,
            34..=66 => 2,
            _ => 3,
        }
    }

    /// Unified crisp vector icon renderer for all LumaShell Control Center & Status Bar tile IDs
    /// (`wifi`, `bluetooth`, `airplane`, `night_light`, `energy_saver`, `hotspot`, `nearby_share`,
    /// `mic`, `snip`, `theme`, `project`, `cast`, `taskmgr`, `live_captions`, `accessibility`,
    /// `show_desktop`, `lock`, `settings`, `monitor`, `usb`, `volume`, `ethernet`, `notif`).
    pub fn draw_shell_tile_icon(
        canvas: &LumaCanvas,
        id: &str,
        cx: f32,
        cy: f32,
        sz: f32,
        color: Rgba,
    ) {
        let h = sz * 0.5;
        let sw = (sz * 0.09).clamp(1.3, 1.8);
        match id {
            "wifi" | "network" | "network_dual" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Wifi, cx, cy, sz, color),
            "ethernet" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Ethernet, cx, cy, sz, color),
            "bluetooth" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Bluetooth, cx, cy, sz, color),
            "night_light" | "focus" | "dnd" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::FocusMoon, cx, cy, sz, color),
            "energy_saver" | "battery" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Battery, cx, cy, sz, color),
            "mic" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Mic, cx, cy, sz, color),
            "volume" | "audio" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Volume, cx, cy, sz, color),
            "usb" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Usb, cx, cy, sz, color),
            "settings" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Settings, cx, cy, sz, color),
            "notif" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Bell, cx, cy, sz, color),
            "monitor" => draw_icon(&canvas.target, &canvas.brush, LumaIcon::Monitor, cx, cy, sz, color),
            "airplane" | "flight" => {
                canvas.draw_line(cx, cy - h * 0.85, cx, cy + h * 0.82, sw * 1.1, color);
                canvas.draw_line(cx - h * 0.88, cy + h * 0.08, cx, cy - h * 0.28, sw, color);
                canvas.draw_line(cx + h * 0.88, cy + h * 0.08, cx, cy - h * 0.28, sw, color);
                canvas.draw_line(cx - h * 0.88, cy + h * 0.08, cx + h * 0.88, cy + h * 0.08, sw * 0.85, color);
                canvas.draw_line(cx - h * 0.36, cy + h * 0.68, cx + h * 0.36, cy + h * 0.68, sw, color);
            }
            "hotspot" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.85, cy - h * 0.85, sz * 0.85, sz * 0.85), h * 0.85, sw * 0.85, color.mul_alpha(0.55));
                canvas.stroke_rounded(RectF::new(cx - h * 0.50, cy - h * 0.50, sz * 0.50, sz * 0.50), h * 0.50, sw * 0.95, color.mul_alpha(0.85));
                canvas.fill_rounded(RectF::new(cx - 2.2, cy - 2.2, 4.4, 4.4), 2.2, color);
            }
            "snip" | "screenshot" => {
                let k = h * 0.78;
                let a = h * 0.36;
                canvas.draw_line(cx - k, cy - k, cx - k + a, cy - k, sw, color);
                canvas.draw_line(cx - k, cy - k, cx - k, cy - k + a, sw, color);
                canvas.draw_line(cx + k, cy - k, cx + k - a, cy - k, sw, color);
                canvas.draw_line(cx + k, cy - k, cx + k, cy - k + a, sw, color);
                canvas.draw_line(cx - k, cy + k, cx - k + a, cy + k, sw, color);
                canvas.draw_line(cx - k, cy + k, cx - k, cy + k - a, sw, color);
                canvas.draw_line(cx + k, cy + k, cx + k - a, cy + k, sw, color);
                canvas.draw_line(cx + k, cy + k, cx + k, cy + k - a, sw, color);
                canvas.draw_line(cx - 2.8, cy, cx + 2.8, cy, sw * 0.9, color);
                canvas.draw_line(cx, cy - 2.8, cx, cy + 2.8, sw * 0.9, color);
            }
            "nearby_share" => {
                canvas.draw_line(cx - h * 0.72, cy - h * 0.28, cx + h * 0.72, cy - h * 0.28, sw, color);
                canvas.draw_line(cx + h * 0.38, cy - h * 0.62, cx + h * 0.72, cy - h * 0.28, sw, color);
                canvas.draw_line(cx + h * 0.38, cy + h * 0.06, cx + h * 0.72, cy - h * 0.28, sw, color);
                canvas.draw_line(cx + h * 0.72, cy + h * 0.32, cx - h * 0.72, cy + h * 0.32, sw, color);
                canvas.draw_line(cx - h * 0.38, cy - h * 0.02, cx - h * 0.72, cy + h * 0.32, sw, color);
                canvas.draw_line(cx - h * 0.38, cy + h * 0.66, cx - h * 0.72, cy + h * 0.32, sw, color);
            }
            "theme" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.75, cy - h * 0.75, sz * 0.75, sz * 0.75), h * 0.75, sw, color);
                canvas.fill_rounded(RectF::new(cx, cy - h * 0.68, h * 0.68, sz * 0.68), h * 0.34, color);
            }
            "project" | "cast" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.82, cy - h * 0.62, sz * 0.62, sz * 0.50), 2.5, sw, color);
                canvas.stroke_rounded(RectF::new(cx - h * 0.22, cy - h * 0.14, sz * 0.52, sz * 0.44), 2.5, sw, color.mul_alpha(0.85));
            }
            "taskmgr" => {
                canvas.draw_line(cx - h * 0.82, cy + h * 0.08, cx - h * 0.38, cy + h * 0.08, sw, color);
                canvas.draw_line(cx - h * 0.38, cy + h * 0.08, cx - h * 0.12, cy - h * 0.62, sw, color);
                canvas.draw_line(cx - h * 0.12, cy - h * 0.62, cx + h * 0.18, cy + h * 0.56, sw, color);
                canvas.draw_line(cx + h * 0.18, cy + h * 0.56, cx + h * 0.44, cy + h * 0.08, sw, color);
                canvas.draw_line(cx + h * 0.44, cy + h * 0.08, cx + h * 0.82, cy + h * 0.08, sw, color);
            }
            "live_captions" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.84, cy - h * 0.60, sz * 0.84, sz * 0.60), 3.0, sw, color);
                canvas.draw_text_centered("CC", RectF::new(cx - h, cy - h * 0.6, sz, sz * 0.6), crate::widgets::TextStyle::Badge, color);
            }
            "accessibility" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.78, cy - h * 0.78, sz * 0.78, sz * 0.78), h * 0.78, sw, color);
                canvas.fill_rounded(RectF::new(cx - 1.8, cy - h * 0.46, 3.6, 3.6), 1.8, color);
                canvas.draw_line(cx - h * 0.44, cy - h * 0.06, cx + h * 0.44, cy - h * 0.06, sw, color);
                canvas.draw_line(cx, cy - h * 0.06, cx - h * 0.26, cy + h * 0.48, sw, color);
                canvas.draw_line(cx, cy - h * 0.06, cx + h * 0.26, cy + h * 0.48, sw, color);
            }
            "show_desktop" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.84, cy - h * 0.62, sz * 0.84, sz * 0.62), 2.5, sw, color);
                canvas.fill_rounded(RectF::new(cx + h * 0.48, cy - h * 0.54, 2.5, sz * 0.54), 1.0, color);
            }
            "lock" => {
                canvas.stroke_rounded(RectF::new(cx - h * 0.36, cy - h * 0.78, sz * 0.36, sz * 0.42), h * 0.18, sw, color);
                canvas.stroke_rounded(RectF::new(cx - h * 0.58, cy - h * 0.12, sz * 0.58, sz * 0.48), 2.5, sw, color);
            }
            _ => draw_icon(&canvas.target, &canvas.brush, LumaIcon::ControlCenter, cx, cy, sz, color),
        }
    }
}

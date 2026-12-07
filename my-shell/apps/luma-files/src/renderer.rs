//! Direct2D + DirectWrite renderer for Luma Files (Windows 11 Dark Mica + Borderless Custom Chrome).

#[cfg(windows)]
pub mod win {
    use crate::state::{
        format_bytes_adaptive, normalize_path_key, path_breadcrumbs, ActivePopup, BlankSubmenu, CtxScopeTab, FileCtxSubmenu, FileTag, InputFocus, SettingsTab, LumaFilesState, PaneId, PaneState, PropsTab, TextInputState,
        DetailsColKind, GroupByField, MotionLevel, PreviewContentUi, SidebarGroup, SortField, ViewStyle,
    };
    use std::collections::HashMap;
    use windows::core::{w, HSTRING};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
        SHGFI_USEFILEATTRIBUTES,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
        D2D_SIZE_U,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_METRICS,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
        DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
        DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};

    #[allow(dead_code)]
    #[derive(Debug, Clone, PartialEq)]
    pub enum HitTarget {
        WinMinimize,
        WinMaximize,
        WinClose,
        Tab(usize),
        CloseTab(usize),
        AddTab,
        NavBack,
        NavForward,
        NavUp,
        NavRefresh,
        AddressBar,
        Breadcrumb(String),
        CopyAddressPath,
        SearchBox,
        ClearSearch,
        CmdNewFolder,
        CmdCut,
        CmdCopy,
        CmdPaste,
        CmdRename,
        CmdZip,
        CmdDelete,
        CmdSelectAll,
        CmdInvertSel,
        CmdClearSel,
        BtnSortMenu,
        BtnViewMenu,
        BtnToggleDual,
        BtnTogglePreview,
        BtnMoreMenu,
        ToggleSidebarGroup(SidebarGroup),
        ToggleSidebarDir(String),
        SidebarPlace(String),
        SidebarTag(FileTag),
        ClearTagFilter,
        PaneBar(PaneId),
        PaneSwap,
        PaneSync,
        PaneCopyToOther(PaneId),
        PaneMoveToOther(PaneId),
        PaneSelectDiff(PaneId),
        ColHeader(SortField),
        ColDivider { col: DetailsColKind, start_w: f32 },
        GroupHeaderToggle(String),
        FileRow { pane: PaneId, idx: usize },
        FileNameZone { pane: PaneId, idx: usize },
        PaneBlank(PaneId),
        CopyStatusPath,
        PreviewOpenWith,
        PreviewQuickLook,
        PreviewCopyText,
        PreviewSetTag(Option<FileTag>),
        ScrollbarTrack { pane: PaneId, top: f32, bottom: f32 },
        ViewPick(ViewStyle),
        ToggleNavPane,
        ToggleCompact,
        ToggleCheckboxes,
        ToggleExtensions,
        ToggleHidden,
        ToggleSystem,
        SettingsClose,
        SettingsDefaultView(ViewStyle),
        SettingsMotionLevel(MotionLevel),
        PropertiesClose,
        PropertiesCopyPath,
        PropertiesTab(PropsTab),
        PropertiesToggleReadonly,
        PropertiesToggleHidden,
        SortPick(SortField),
        SortDir(bool),
        GroupByPick(GroupByField),
        ColToggle(&'static str),
        ResetColWidths,
        MoreAction(&'static str),
        BlankAction(&'static str),
        CtxAction(&'static str),
        CtxSetTag(Option<FileTag>),
        OpenWithChoice(u64),
        OpenWithDefaultSettings,
        CrossVolUndo(i64),
        CrossVolDiscardArm(i64),
        CrossVolDiscardConfirm(i64, crate::state::CrossVolumeBackupStateUi),
        CrossVolRefresh,
        OpenWithRefresh,
        OpenWithClose,
        QuickLookClose,
        PdfStep(i32),
        RenameInput,
        PreviewTextArea,
        SidebarCtxAction(&'static str),
        NewItem(&'static str),
        EditCtxAction(&'static str),
        PropertiesAdvancedSec,
        PropertiesChangeOpenWith,
        PropertiesSecUser(usize),
        PropertiesNativeTab(&'static str),
        SettingsPickTab(SettingsTab),
        SettingsPickCtxScope(CtxScopeTab),
        ModalBackdrop,
        ModalBody,
        CtxCfgToggle(&'static str),
        CtxCfgMove(&'static str, isize),
        CtxCfgToggleExt(String),
        CtxCfgRescanExt,
        CtxRunShellExt(String),
        CtxRunSendTo(usize),
    }

    pub struct HitRegion {
        pub rect: D2D_RECT_F,
        pub target: HitTarget,
    }

    pub struct FilesRenderer {
        hwnd: HWND,
        // r146: Rust drops struct fields in declaration order. Keep child bitmaps & text formats
        // BEFORE target and factories so every D2D/DWrite child COM object releases before its parent.
        cached_preview_bmp: Option<ID2D1Bitmap>,
        icon_cache: HashMap<String, Option<ID2D1Bitmap>>,
        font_ui: IDWriteTextFormat,
        font_ui_bold: IDWriteTextFormat,
        font_ui_italic: IDWriteTextFormat,
        font_small: IDWriteTextFormat,
        font_small_wrap: IDWriteTextFormat,
        font_center: IDWriteTextFormat,
        font_right: IDWriteTextFormat,
        target: ID2D1HwndRenderTarget,
        _dw_factory: IDWriteFactory,
        _d2d_factory: ID2D1Factory,
        pub hits: Vec<HitRegion>,
        /// Ordered list of currently enabled focusable toolbar/nav/command targets (zero black-hole Tab slots).
        pub focusable_hits: Vec<HitTarget>,
        pub max_scroll_left: f32,
        pub max_scroll_right: f32,
        pub breadcrumb_max_scroll: f32,
        pub addr_text_left: f32,
        pub search_text_left: f32,
        pub rename_text_left: f32,
        pub active_caret_pos: (f32, f32),
        pub sidebar_rect: (f32, f32, f32, f32),
        pub sidebar_max_scroll: f32,
        pub tab_strip_rect: (f32, f32, f32, f32),
        pub tab_max_scroll_x: f32,
        pub tab_rects: Vec<(f32, f32)>,
        pub left_pane_rect: (f32, f32, f32, f32),
        pub right_pane_rect: (f32, f32, f32, f32),
        pub preview_pane_rect: (f32, f32, f32, f32),
        pub preview_box_rect: (f32, f32, f32, f32),
        pub preview_max_scroll: f32,
        pub quick_look_max_scroll: f32,
        pub settings_max_scroll: f32,
        pub cached_preview_body: String,
        cached_preview_sig: (usize, usize, u32, u32),
        icon_fade_started: HashMap<String, std::time::Instant>,
        pub has_active_thumb_fade: bool,
        /// r142: Client-space DIP center of the active pane's primary-selected file/drive icon (QuickLook zoom origin).
        pub primary_icon_center: Option<(f32, f32)>,
    }

    impl Drop for FilesRenderer {
        fn drop(&mut self) {
            self.icon_cache.clear();
            self.cached_preview_bmp = None;
        }
    }

    fn middle_ellipsis_path(path: &str, max_chars: usize) -> String {
        let chars: Vec<char> = path.chars().collect();
        if chars.len() <= max_chars || max_chars < 16 {
            return path.to_string();
        }
        let head = (max_chars / 3).max(8);
        let tail = max_chars.saturating_sub(head + 3);
        let h_str: String = chars[..head].iter().collect();
        let t_str: String = chars[chars.len() - tail..].iter().collect();
        format!("{h_str}...{t_str}")
    }

    fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r, g, b, a }
    }

    fn rect_f(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
        D2D_RECT_F {
            left: l,
            top: t,
            right: r.max(l),
            bottom: b.max(t),
        }
    }

    fn rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: rect_f(l, t, r, b),
            radiusX: rad,
            radiusY: rad,
        }
    }

    fn make_font(
        dw: &IDWriteFactory,
        size: f32,
        bold: bool,
        align_center: bool,
        align_right: bool,
        wrap: bool,
    ) -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            let fmt = dw.CreateTextFormat(
                w!("Segoe UI Variable"),
                None,
                if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            let _ = fmt.SetParagraphAlignment(if wrap {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            });
            let _ = fmt.SetTextAlignment(if align_center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else if align_right {
                DWRITE_TEXT_ALIGNMENT_TRAILING
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            if !wrap {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&trim, Some(&sign));
                }
            }
            Ok(fmt)
        }
    }

    impl FilesRenderer {
        pub fn new(hwnd: HWND, width: u32, height: u32) -> windows::core::Result<Self> {
            unsafe {
                let d2d_factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dw_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: width.max(1),
                        height: height.max(1),
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                let target = d2d_factory.CreateHwndRenderTarget(&rt_props, &hwnd_props)?;
                target.SetDpi(96.0, 96.0);
                let font_ui = make_font(&dw_factory, 12.5, false, false, false, false)?;
                let font_ui_bold = make_font(&dw_factory, 12.5, true, false, false, false)?;
                let font_ui_italic = {
                    let fmt = dw_factory.CreateTextFormat(
                        w!("Segoe UI Variable"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_ITALIC,
                        DWRITE_FONT_STRETCH_NORMAL,
                        12.0,
                        w!("zh-CN"),
                    )?;
                    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    let trim = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    if let Ok(sign) = dw_factory.CreateEllipsisTrimmingSign(&fmt) {
                        let _ = fmt.SetTrimming(&trim, Some(&sign));
                    }
                    fmt
                };
                let font_small = make_font(&dw_factory, 11.0, false, false, false, false)?;
                let font_small_wrap = make_font(&dw_factory, 11.5, false, false, false, true)?;
                let font_center = make_font(&dw_factory, 12.0, false, true, false, false)?;
                let font_right = make_font(&dw_factory, 11.5, false, false, true, false)?;

                Ok(Self {
                    hwnd,
                    _d2d_factory: d2d_factory,
                    _dw_factory: dw_factory,
                    target,
                    font_ui,
                    font_ui_bold,
                    font_ui_italic,
                    font_small,
                    font_small_wrap,
                    font_center,
                    font_right,
                    hits: Vec::with_capacity(256),
                    focusable_hits: Vec::with_capacity(32),
                    max_scroll_left: 0.0,
                    max_scroll_right: 0.0,
                    breadcrumb_max_scroll: 0.0,
                    addr_text_left: 150.0,
                    search_text_left: 900.0,
                    rename_text_left: 0.0,
                    active_caret_pos: (200.0, 68.0),
                    sidebar_rect: (0.0, 0.0, 0.0, 0.0),
                    sidebar_max_scroll: 0.0,
                    tab_strip_rect: (10.0, 0.0, 600.0, 38.0),
                    tab_max_scroll_x: 0.0,
                    tab_rects: Vec::new(),
                    left_pane_rect: (0.0, 0.0, 0.0, 0.0),
                    right_pane_rect: (0.0, 0.0, 0.0, 0.0),
                    preview_pane_rect: (0.0, 0.0, 0.0, 0.0),
                    preview_box_rect: (0.0, 0.0, 0.0, 0.0),
                    preview_max_scroll: 0.0,
                    quick_look_max_scroll: 0.0,
                settings_max_scroll: 0.0,
                    cached_preview_body: String::new(),
                    cached_preview_sig: (0, 0, 0, 0),
                    cached_preview_bmp: None,
                    icon_cache: HashMap::with_capacity(64),
                    icon_fade_started: HashMap::with_capacity(64),
                    has_active_thumb_fade: false,
                    primary_icon_center: None,
                })
            }
        }

        pub fn resize(&self, width: u32, height: u32) {
            unsafe {
                let _ = self.target.Resize(&D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                });
            }
        }

        pub fn max_scroll_for(&self, pane: PaneId) -> f32 {
            match pane {
                PaneId::Left => self.max_scroll_left,
                PaneId::Right => self.max_scroll_right,
            }
        }

        pub fn rows_in_rect(&self, pane: PaneId, x1: f32, y1: f32, x2: f32, y2: f32) -> Vec<usize> {
            let l = x1.min(x2);
            let r = x1.max(x2);
            let t = y1.min(y2);
            let b = y1.max(y2);
            let mut out = Vec::new();
            for h in &self.hits {
                if let HitTarget::FileRow { pane: hp, idx } = h.target
                    && hp == pane
                    && h.rect.right >= l
                    && h.rect.left <= r
                    && h.rect.bottom >= t
                    && h.rect.top <= b
                {
                    out.push(idx);
                }
            }
            out
        }

        pub fn hit_test(&self, x: f32, y: f32) -> Option<HitTarget> {
            for h in self.hits.iter().rev() {
                if x >= h.rect.left && x <= h.rect.right && y >= h.rect.top && y <= h.rect.bottom {
                    return Some(h.target.clone());
                }
            }
            None
        }

        fn push_hit(&mut self, l: f32, t: f32, r: f32, b: f32, target: HitTarget) {
            self.hits.push(HitRegion {
                rect: rect_f(l, t, r, b),
                target,
            });
        }

        fn brush(&self, color: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
            unsafe { self.target.CreateSolidColorBrush(&color, None).ok() }
        }

        /// Returns `(hovered, pressed)` for a control rect in DIPs (masked when any modal/popup is active).
        #[inline]
        pub fn rect_hover_key(l: f32, t: f32, r: f32, b: f32) -> u64 {
            let a = (l.round() as i32 as u64) & 0xFFFF;
            let b_k = (t.round() as i32 as u64) & 0xFFFF;
            let c = (r.round() as i32 as u64) & 0xFFFF;
            let d = (b.round() as i32 as u64) & 0xFFFF;
            (a << 48) | (b_k << 32) | (c << 16) | d
        }

        pub fn hover_key_at(&self, x: f32, y: f32) -> Option<u64> {
            for h in self.hits.iter().rev() {
                if x >= h.rect.left && x <= h.rect.right && y >= h.rect.top && y <= h.rect.bottom {
                    return Some(Self::rect_hover_key(h.rect.left, h.rect.top, h.rect.right, h.rect.bottom));
                }
            }
            None
        }

        /// Returns `(smooth_hover_t in 0..=1, pressed)` using 140ms micro-interaction interpolation.
        fn btn_hover_t(&self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32) -> (f32, bool) {
            let (hov, prs) = self.btn_state(state, l, t, r, b);
            let ht = state.hover_t(Self::rect_hover_key(l, t, r, b), hov);
            (ht, prs)
        }

        fn btn_state(&self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32) -> (bool, bool) {
            if !matches!(state.active_popup, ActivePopup::None) {
                return (false, false);
            }
            let (hx, hy) = state.hover_pos;
            let hov = hx >= l && hx <= r && hy >= t && hy <= b;
            let prs = hov
                && state
                    .pressed_pos
                    .is_some_and(|(px, py)| px >= l && px <= r && py >= t && py <= b);
            (hov, prs)
        }

        /// Modal-safe button hover/press state (does not bail out while a modal popup is active).
        fn modal_btn_state(&self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32) -> (bool, bool) {
            let (hx, hy) = state.hover_pos;
            let hov = hx >= l && hx <= r && hy >= t && hy <= b;
            let prs = hov
                && state
                    .pressed_pos
                    .is_some_and(|(px, py)| px >= l && px <= r && py >= t && py <= b);
            (hov, prs)
        }

        /// r140: 140ms smooth hover/press background for in-window popup menu rows (exact-keyed to push_hit rect).
        fn draw_popup_row_bg(&self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32, enabled: bool) -> f32 {
            if !enabled {
                return 0.0;
            }
            let (raw_hov, prs) = self.modal_btn_state(state, l, t, r, b);
            let ht = state.hover_t(Self::rect_hover_key(l, t, r, b), raw_hov);
            let dy = if prs { 1.0 } else { 0.0 };
            if prs {
                self.fill_rr(l + 5.0, t + dy, r - 5.0, b + dy, 6.0, rgba(1.0, 1.0, 1.0, 0.04));
                self.stroke_rr(l + 5.0, t + dy, r - 5.0, b + dy, 6.0, rgba(1.0, 1.0, 1.0, 0.16));
            } else if ht > 0.01 {
                self.fill_rr(l + 5.0, t, r - 5.0, b, 6.0, rgba(1.0, 1.0, 1.0, 0.10 * ht));
                self.stroke_rr(l + 5.0, t, r - 5.0, b, 6.0, rgba(1.0, 1.0, 1.0, 0.18 * ht));
            }
            dy
        }

        /// Draws a distinct 1.5 DIP keyboard focus ring (#60A5FA), visually separate from hover state.
        fn draw_focus_ring(&self, l: f32, t: f32, r: f32, b: f32, rad: f32) {
            let col = rgba(0.376, 0.647, 0.980, 0.95);
            unsafe {
                if let Ok(br) = self.target.CreateSolidColorBrush(&col, None) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: l - 1.0,
                            top: t - 1.0,
                            right: r + 1.0,
                            bottom: b + 1.0,
                        },
                        radiusX: rad + 1.0,
                        radiusY: rad + 1.0,
                    };
                    self.target.DrawRoundedRectangle(&rr, &br, 1.5, None);
                }
            }
        }

        fn draw_line_w(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, col: D2D1_COLOR_F) {
            unsafe {
                if let Ok(br) = self.target.CreateSolidColorBrush(&col, None) {
                    let mut p1 = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default().point;
                    let mut p2 = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default().point;
                    p1.X = x1; p1.Y = y1;
                    p2.X = x2; p2.Y = y2;
                    self.target.DrawLine(p1, p2, &br, width, None);
                }
            }
        }

        fn fill_rr(&self, l: f32, t: f32, r: f32, b: f32, rad: f32, col: D2D1_COLOR_F) {
            if let Some(br) = self.brush(col) {
                unsafe {
                    self.target.FillRoundedRectangle(&rrect(l, t, r, b, rad), &br);
                }
            }
        }

        fn stroke_rr(&self, l: f32, t: f32, r: f32, b: f32, rad: f32, col: D2D1_COLOR_F) {
            if let Some(br) = self.brush(col) {
                unsafe {
                    self.target
                        .DrawRoundedRectangle(&rrect(l, t, r, b, rad), &br, 1.0, None);
                }
            }
        }

        fn measure_text_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                if let Ok(layout) = self._dw_factory.CreateTextLayout(&wide, fmt, 2000.0, 40.0) {
                    let mut m = Default::default();
                    if layout.GetMetrics(&mut m).is_ok() {
                        return m.widthIncludingTrailingWhitespace;
                    }
                }
            }
            (text.chars().count() as f32) * 8.0
        }

        fn draw_text(
            &self,
            text: &str,
            fmt: &IDWriteTextFormat,
            l: f32,
            t: f32,
            r: f32,
            b: f32,
            col: D2D1_COLOR_F,
        ) {
            if r <= l || b <= t {
                return;
            }
            if let Some(br) = self.brush(col) {
                let wide: Vec<u16> = text.encode_utf16().collect();
                unsafe {
                    self.target.DrawText(
                        &wide,
                        fmt,
                        &rect_f(l, t, r, b),
                        &br,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }

        fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, col: D2D1_COLOR_F) {
            if let Some(br) = self.brush(col) {
                let (l, t, rr, b) = if (x2 - x1).abs() >= (y2 - y1).abs() {
                    (x1.min(x2), y1, x1.max(x2), y1 + 1.0)
                } else {
                    (x1, y1.min(y2), x1 + 1.0, y1.max(y2))
                };
                unsafe {
                    self.target.FillRectangle(&rect_f(l, t, rr, b), &br);
                }
            }
        }

        fn utf16_offset_for_char(s: &str, char_idx: usize) -> u32 {
            s.chars().take(char_idx).map(|c| c.len_utf16() as u32).sum()
        }

        fn char_index_for_utf16(s: &str, u16_pos: u32) -> usize {
            let mut acc = 0u32;
            for (ci, ch) in s.chars().enumerate() {
                if acc >= u16_pos {
                    return ci;
                }
                acc += ch.len_utf16() as u32;
            }
            s.chars().count()
        }

        pub fn measure_text_x(&self, text: &str, char_idx: usize) -> f32 {
            if text.is_empty() || char_idx == 0 {
                return 0.0;
            }
            let u16_buf: Vec<u16> = text.encode_utf16().collect();
            let u16_pos = Self::utf16_offset_for_char(text, char_idx);
            unsafe {
                if let Ok(layout) = self._dw_factory.CreateTextLayout(&u16_buf, &self.font_ui, 16000.0, 28.0) {
                    let mut px = 0.0f32;
                    let mut py = 0.0f32;
                    let mut htm = DWRITE_HIT_TEST_METRICS::default();
                    if layout.HitTestTextPosition(u16_pos, false, &mut px, &mut py, &mut htm).is_ok() {
                        return px.max(0.0);
                    }
                }
            }
            0.0
        }

        pub fn hit_test_text_char(&self, text: &str, rel_x: f32) -> usize {
            if text.is_empty() || rel_x <= 0.0 {
                return 0;
            }
            let u16_buf: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                if let Ok(layout) = self._dw_factory.CreateTextLayout(&u16_buf, &self.font_ui, 16000.0, 28.0) {
                    let mut trailing = windows::core::BOOL(0);
                    let mut inside = windows::core::BOOL(0);
                    let mut htm = DWRITE_HIT_TEST_METRICS::default();
                    if layout.HitTestPoint(rel_x, 12.0, &mut trailing, &mut inside, &mut htm).is_ok() {
                        let u16_idx = if trailing.as_bool() {
                            htm.textPosition.saturating_add(htm.length)
                        } else {
                            htm.textPosition
                        };
                        return Self::char_index_for_utf16(text, u16_idx);
                    }
                }
            }
            text.chars().count()
        }

        pub fn hit_test_preview_char(&self, x: f32, y: f32, scroll_y: f32) -> Option<usize> {
            let (l, t, r, b) = self.preview_box_rect;
            if x < l || x > r || y < t || y > b || self.cached_preview_body.is_empty() {
                return None;
            }
            let max_w = (r - l).max(20.0);
            let u16_buf: Vec<u16> = self.cached_preview_body.encode_utf16().collect();
            unsafe {
                let layout = self._dw_factory.CreateTextLayout(&u16_buf, &self.font_small_wrap, max_w, 100000.0).ok()?;
                let mut trailing = windows::core::BOOL(0);
                let mut inside = windows::core::BOOL(0);
                let mut htm = DWRITE_HIT_TEST_METRICS::default();
                layout
                    .HitTestPoint(x - l, (y - t) + scroll_y, &mut trailing, &mut inside, &mut htm)
                    .ok()?;
                let u16_idx = if trailing.as_bool() {
                    htm.textPosition.saturating_add(htm.length)
                } else {
                    htm.textPosition
                };
                Some(Self::char_index_for_utf16(&self.cached_preview_body, u16_idx))
            }
        }

        fn draw_text_input(
            &mut self,
            input: &TextInputState,
            l: f32,
            t: f32,
            r: f32,
            b: f32,
            text_col: D2D1_COLOR_F,
            accent: D2D1_COLOR_F,
        ) {
            let (lo, hi) = input.selection_range().unwrap_or((input.caret, input.caret));
            let lo_x = self.measure_text_x(&input.text, lo);
            let hi_x = self.measure_text_x(&input.text, hi);
            let caret_rel = self.measure_text_x(&input.text, input.caret);
            let avail_w = (r - l).max(24.0);
            let scroll_x = if caret_rel > avail_w - 8.0 {
                caret_rel - (avail_w - 8.0)
            } else {
                0.0
            };

            self.push_clip(l - 2.0, t, r + 2.0, b);
            if lo < hi {
                let sl = (l + lo_x - scroll_x).clamp(l, r);
                let sr = (l + hi_x - scroll_x).clamp(l, r);
                if sr > sl {
                    self.fill_rr(sl, t + 4.0, sr, b - 4.0, 3.0, rgba(0.36, 0.71, 0.99, 0.36));
                }
            }
            self.draw_text(&input.text, &self.font_ui, l - scroll_x, t, (r - scroll_x).max(l + 16000.0), b, text_col);
            let caret_x = (l + caret_rel - scroll_x).clamp(l, r - 2.0);
            self.fill_rr(caret_x, t + 5.0, caret_x + 1.5, b - 5.0, 0.5, accent);
            self.active_caret_pos = (caret_x, b + 2.0);
            self.pop_clip();
        }

        fn draw_luma_pc_icon(&self, x: f32, y: f32, sz: f32) {
            self.fill_rr(x + 1.0, y + 1.5, x + sz - 1.0, y + sz * 0.72, 2.5, rgba(0.28, 0.64, 0.96, 0.95));
            self.fill_rr(x + 2.5, y + 3.0, x + sz - 2.5, y + sz * 0.60, 1.5, rgba(0.08, 0.14, 0.24, 0.95));
            self.fill_rr(x + sz * 0.38, y + sz * 0.74, x + sz * 0.62, y + sz * 0.88, 1.0, rgba(0.58, 0.72, 0.88, 0.9));
            self.fill_rr(x + sz * 0.22, y + sz * 0.86, x + sz * 0.78, y + sz * 0.96, 1.0, rgba(0.58, 0.72, 0.88, 0.9));
        }

        fn get_drive_native_icon_bitmap(&mut self, drive_root: &str, large: bool) -> Option<ID2D1Bitmap> {
            let key = format!("drive_icon:{}:{}", if large { "L" } else { "S" }, drive_root);
            if let Some(cached) = self.icon_cache.get(&key) {
                return cached.clone();
            }
            let w_path = HSTRING::from(drive_root);
            let mut sfi = SHFILEINFOW::default();
            let size_flag = if large { SHGFI_LARGEICON } else { SHGFI_SMALLICON };
            let bmp = unsafe {
                let res = SHGetFileInfoW(
                    &w_path,
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                    Some(&mut sfi),
                    std::mem::size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | size_flag,
                );
                if res != 0 && !sfi.hIcon.is_invalid() {
                    let b = self.hicon_to_d2d_bitmap(sfi.hIcon);
                    let _ = DestroyIcon(sfi.hIcon);
                    b
                } else {
                    None
                }
            };
            self.icon_cache.insert(key, bmp.clone());
            bmp
        }

        fn draw_luma_drive_icon(&self, x: f32, y: f32, sz: f32) {
            self.fill_rr(x + 1.0, y + sz * 0.22, x + sz - 1.0, y + sz * 0.82, 3.0, rgba(0.46, 0.56, 0.68, 0.92));
            self.fill_rr(x + 3.0, y + sz * 0.56, x + sz - 3.0, y + sz * 0.72, 1.5, rgba(0.12, 0.16, 0.22, 0.9));
            self.fill_rr(x + 3.5, y + sz * 0.58, x + sz * 0.62, y + sz * 0.70, 1.0, rgba(0.32, 0.72, 0.98, 0.95));
            self.fill_rr(x + sz - 5.0, y + sz * 0.34, x + sz - 2.5, y + sz * 0.44, 1.0, rgba(0.24, 0.86, 0.58, 0.95));
        }

        fn draw_luma_recycle_icon(&self, x: f32, y: f32, sz: f32) {
            self.fill_rr(x + sz * 0.22, y + sz * 0.14, x + sz * 0.78, y + sz * 0.24, 1.5, rgba(0.62, 0.72, 0.84, 0.92));
            self.fill_rr(x + sz * 0.24, y + sz * 0.28, x + sz * 0.76, y + sz * 0.90, 2.5, rgba(0.42, 0.54, 0.68, 0.9));
            self.fill_rr(x + sz * 0.38, y + sz * 0.38, x + sz * 0.46, y + sz * 0.80, 1.0, rgba(0.10, 0.14, 0.20, 0.8));
            self.fill_rr(x + sz * 0.54, y + sz * 0.38, x + sz * 0.62, y + sz * 0.80, 1.0, rgba(0.10, 0.14, 0.20, 0.8));
        }

        fn draw_luma_network_icon(&self, x: f32, y: f32, sz: f32) {
            self.stroke_rr(x + 2.0, y + 2.0, x + sz - 2.0, y + sz - 2.0, sz * 0.45, rgba(0.36, 0.74, 0.98, 0.95));
            self.draw_line(x + 2.5, y + sz * 0.5, x + sz - 2.5, y + sz * 0.5, rgba(0.36, 0.74, 0.98, 0.8));
            self.draw_line(x + sz * 0.5, y + 2.5, x + sz * 0.5, y + sz - 2.5, rgba(0.36, 0.74, 0.98, 0.8));
        }

        /// Custom Luma Fluent Folder Vector Icon (replaces Explorer's legacy yellow folder icon!)
        fn draw_luma_folder_icon(&self, x: f32, y: f32, sz: f32) {
            let tab_w = sz * 0.44;
            let tab_h = sz * 0.22;
            let r = (sz * 0.14).max(2.0);
            // Back tab
            self.fill_rr(x + 1.0, y + sz * 0.10, x + 1.0 + tab_w, y + sz * 0.10 + tab_h + 2.0, r * 0.8, rgba(0.24, 0.56, 0.88, 1.0));
            // Main body
            self.fill_rr(x + 1.0, y + sz * 0.24, x + sz - 1.0, y + sz - 1.0, r, rgba(0.32, 0.69, 0.98, 1.0));
            // Subtle top highlight rim
            self.fill_rr(x + 2.0, y + sz * 0.27, x + sz - 2.0, y + sz * 0.35, r * 0.5, rgba(0.62, 0.86, 1.0, 0.65));
        }

        /// Custom Luma fallback vector file icon (used only when Windows returns no associated app icon)
        fn draw_luma_file_icon(&self, x: f32, y: f32, sz: f32) {
            let r = (sz * 0.12).max(1.5);
            self.fill_rr(x + sz * 0.16, y + 1.0, x + sz * 0.84, y + sz - 1.0, r, rgba(0.70, 0.76, 0.86, 0.92));
            self.fill_rr(x + sz * 0.26, y + sz * 0.36, x + sz * 0.74, y + sz * 0.44, 1.0, rgba(0.14, 0.18, 0.24, 0.65));
            self.fill_rr(x + sz * 0.26, y + sz * 0.56, x + sz * 0.66, y + sz * 0.64, 1.0, rgba(0.14, 0.18, 0.24, 0.65));
        }

        fn hicon_to_d2d_bitmap(&self, hicon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<ID2D1Bitmap> {
            unsafe {
                let mut info = ICONINFO::default();
                if GetIconInfo(hicon, &mut info).is_err() {
                    return None;
                }
                let hbm = info.hbmColor;
                let hmask = info.hbmMask;
                let mut bmp_obj = BITMAP::default();
                let res = if !hbm.is_invalid()
                    && GetObjectW(
                        hbm.into(),
                        std::mem::size_of::<BITMAP>() as i32,
                        Some(&mut bmp_obj as *mut _ as *mut _),
                    ) > 0
                {
                    let w = bmp_obj.bmWidth.max(1) as u32;
                    let h = bmp_obj.bmHeight.unsigned_abs().max(1);
                    let hdc = CreateCompatibleDC(None);
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w as i32,
                            biHeight: -(h as i32),
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut pixels = vec![0u8; (w * h * 4) as usize];
                    let got = GetDIBits(
                        hdc,
                        hbm,
                        0,
                        h,
                        Some(pixels.as_mut_ptr() as *mut _),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    let _ = DeleteDC(hdc);
                    if got > 0 {
                        // Premultiply alpha for D2D1_ALPHA_MODE_PREMULTIPLIED
                        let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
                        for px in pixels.chunks_exact_mut(4) {
                            if !any_alpha {
                                px[3] = 255;
                            } else {
                                let a = px[3] as u16;
                                px[0] = ((px[0] as u16 * a) / 255) as u8;
                                px[1] = ((px[1] as u16 * a) / 255) as u8;
                                px[2] = ((px[2] as u16 * a) / 255) as u8;
                            }
                        }
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        self.target
                            .CreateBitmap(
                                D2D_SIZE_U { width: w, height: h },
                                Some(pixels.as_ptr() as *const _),
                                w * 4,
                                &props,
                            )
                            .ok()
                    } else {
                        None
                    }
                } else {
                    None
                };
                if !hbm.is_invalid() {
                    let _ = DeleteObject(hbm.into());
                }
                if !hmask.is_invalid() {
                    let _ = DeleteObject(hmask.into());
                }
                res
            }
        }

        fn get_shell_icon_bitmap(&mut self, full_path: &std::path::Path, name: &str, is_dir: bool, large: bool) -> Option<ID2D1Bitmap> {
            let ext = if is_dir {
                String::new()
            } else {
                full_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default()
            };
            let per_file = !is_dir && matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "msi");
            let custom_dir = is_dir && full_path.join("desktop.ini").exists();
            let size_tag = if large { "L:" } else { "S:" };
            let cache_key = if custom_dir {
                format!("{size_tag}d:{}", normalize_path_key(&full_path.to_string_lossy()))
            } else if is_dir {
                format!("{size_tag}__dir__")
            } else if per_file {
                format!("{size_tag}p:{}", normalize_path_key(&full_path.to_string_lossy()))
            } else if !ext.is_empty() {
                format!("{size_tag}e:.{ext}")
            } else {
                format!("{size_tag}e:__noext__")
            };

            if let Some(cached) = self.icon_cache.get(&cache_key) {
                return cached.clone();
            }
            if self.icon_cache.len() > 256 {
                self.icon_cache.clear();
            }

            let bmp = unsafe {
                let mut sfi = SHFILEINFOW::default();
                let size_flag = if large { SHGFI_LARGEICON } else { SHGFI_SMALLICON };
                let (query_str, attrs, flags) = if custom_dir {
                    (
                        HSTRING::from(full_path.to_string_lossy().as_ref()),
                        FILE_ATTRIBUTE_DIRECTORY,
                        SHGFI_ICON | size_flag,
                    )
                } else if is_dir {
                    (
                        HSTRING::from("folder"),
                        FILE_ATTRIBUTE_DIRECTORY,
                        SHGFI_ICON | size_flag | SHGFI_USEFILEATTRIBUTES,
                    )
                } else if per_file {
                    (
                        HSTRING::from(full_path.to_string_lossy().as_ref()),
                        FILE_ATTRIBUTE_NORMAL,
                        SHGFI_ICON | size_flag,
                    )
                } else {
                    let dummy = if ext.is_empty() {
                        format!("file_{name}")
                    } else {
                        format!("dummy.{ext}")
                    };
                    (
                        HSTRING::from(dummy),
                        FILE_ATTRIBUTE_NORMAL,
                        SHGFI_ICON | size_flag | SHGFI_USEFILEATTRIBUTES,
                    )
                };
                let ok = SHGetFileInfoW(
                    &query_str,
                    attrs,
                    Some(&mut sfi),
                    std::mem::size_of::<SHFILEINFOW>() as u32,
                    flags,
                );
                if ok != 0 && !sfi.hIcon.is_invalid() {
                    let out = self.hicon_to_d2d_bitmap(sfi.hIcon);
                    let _ = DestroyIcon(sfi.hIcon);
                    out
                } else {
                    None
                }
            };
            if bmp.is_some() && shell_core::anim::effective_motion_level() > 0 {
                self.icon_fade_started.insert(cache_key.clone(), std::time::Instant::now());
            }
            self.icon_cache.insert(cache_key, bmp.clone());
            bmp
        }

        /// Returns `(bitmap, alpha)` where newly decoded thumbnails/icons smoothly fade in `0.0 -> 1.0`
        /// over 160ms ease-out, already-cached items return `1.0`, and `level == 0` snaps to `1.0`.
        fn get_shell_icon_bitmap_with_alpha(
            &mut self,
            full_path: &std::path::Path,
            name: &str,
            is_dir: bool,
            large: bool,
        ) -> Option<(ID2D1Bitmap, f32)> {
            let ext = if is_dir {
                String::new()
            } else {
                full_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default()
            };
            let per_file = !is_dir && matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "msi");
            let custom_dir = is_dir && full_path.join("desktop.ini").exists();
            let size_tag = if large { "L:" } else { "S:" };
            let cache_key = if custom_dir {
                format!("{size_tag}d:{}", normalize_path_key(&full_path.to_string_lossy()))
            } else if is_dir {
                format!("{size_tag}__dir__")
            } else if per_file {
                format!("{size_tag}p:{}", normalize_path_key(&full_path.to_string_lossy()))
            } else if !ext.is_empty() {
                format!("{size_tag}e:.{ext}")
            } else {
                format!("{size_tag}e:__noext__")
            };
            let bmp = self.get_shell_icon_bitmap(full_path, name, is_dir, large)?;
            if shell_core::anim::effective_motion_level() == 0 {
                self.icon_fade_started.clear();
                return Some((bmp, 1.0));
            }
            let alpha = if let Some(&t0) = self.icon_fade_started.get(&cache_key) {
                let p = (t0.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
                if p >= 1.0 {
                    self.icon_fade_started.remove(&cache_key);
                    1.0
                } else {
                    self.has_active_thumb_fade = true;
                    shell_core::anim::ease_out_cubic(p)
                }
            } else {
                1.0
            };
            Some((bmp, alpha))
        }

        fn ensure_preview_bitmap(&mut self, png_bytes: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap> {
            if png_bytes.is_empty() || w == 0 || h == 0 {
                return None;
            }
            let sig = (png_bytes.as_ptr() as usize, png_bytes.len(), w, h);
            if self.cached_preview_sig == sig
                && let Some(bmp) = &self.cached_preview_bmp
            {
                return Some(bmp.clone());
            }
            let decoded = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let factory: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
                let stream = factory.CreateStream().ok()?;
                stream.InitializeFromMemory(png_bytes).ok()?;
                let decoder = factory
                    .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                    .ok()?;
                let frame = decoder.GetFrame(0).ok()?;
                let mut bw = 0u32;
                let mut bh = 0u32;
                frame.GetSize(&mut bw, &mut bh).ok()?;
                if bw == 0 || bh == 0 {
                    return None;
                }
                let conv = factory.CreateFormatConverter().ok()?;
                conv.Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
                let stride = bw.saturating_mul(4);
                let mut pixels = vec![0u8; (stride as usize).saturating_mul(bh as usize)];
                conv.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                self.target
                    .CreateBitmap(
                        D2D_SIZE_U { width: bw, height: bh },
                        Some(pixels.as_ptr() as *const _),
                        stride,
                        &props,
                    )
                    .ok()
            };
            self.cached_preview_sig = sig;
            self.cached_preview_bmp = decoded.clone();
            decoded
        }

        fn draw_bitmap_fitted(&self, bmp: &ID2D1Bitmap, l: f32, t: f32, r: f32, b: f32) {
            let bw = (r - l).max(1.0);
            let bh = (b - t).max(1.0);
            let sz = unsafe { bmp.GetSize() };
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return;
            }
            let scale = (bw / sz.width).min(bh / sz.height).min(1.0);
            let dw = sz.width * scale;
            let dh = sz.height * scale;
            let dl = l + (bw - dw) * 0.5;
            let dt = t + (bh - dh) * 0.5;
            let dst = rect_f(dl, dt, dl + dw, dt + dh);
            unsafe {
                self.target.DrawBitmap(
                    bmp,
                    Some(&dst),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }

        fn push_clip(&self, l: f32, t: f32, r: f32, b: f32) {
            unsafe {
                self.target
                    .PushAxisAlignedClip(&rect_f(l, t, r, b), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
        }

        fn pop_clip(&self) {
            unsafe {
                self.target.PopAxisAlignedClip();
            }
        }

        pub fn render(&mut self, state: &LumaFilesState, width: f32, height: f32) {
            self.hits.clear();
            self.focusable_hits.clear();
            self.has_active_thumb_fade = false;
            self.primary_icon_center = None;
            let bg = rgba(0.082, 0.094, 0.118, 1.0);
            let surface = rgba(0.110, 0.125, 0.157, 1.0);
            let surface2 = rgba(0.145, 0.165, 0.205, 1.0);
            let border = rgba(1.0, 1.0, 1.0, 0.09);
            let text_main = rgba(0.94, 0.96, 0.99, 1.0);
            let text_dim = rgba(0.62, 0.67, 0.76, 1.0);
            let accent = rgba(0.36, 0.71, 0.99, 1.0);
            let accent_bg = rgba(0.36, 0.71, 0.99, 0.18);

            unsafe {
                self.target.BeginDraw();
                self.target.Clear(Some(&bg));
            }

            // 1. Custom Borderless Titlebar + Scrollable / Reorderable Tabs (0..38)
            self.fill_rr(0.0, 0.0, width, 38.0, 0.0, rgba(0.068, 0.078, 0.100, 1.0));
            let win_ctrl_w = 138.0;
            let add_btn_w = 28.0;
            let add_gap = 6.0;
            let strip_left = 10.0f32;
            let strip_right = (width - win_ctrl_w - add_btn_w - add_gap - 12.0).max(strip_left + 120.0);
            let strip_w = (strip_right - strip_left).max(1.0);
            let n_tabs = state.tabs.len().max(1);
            let tab_gap = 6.0f32;
            // Responsive tab width between 118 and 168 DIP; overflows cleanly with horizontal wheel scroll!
            let tw = ((strip_w - tab_gap * (n_tabs.saturating_sub(1) as f32)) / n_tabs as f32)
                .clamp(118.0, 168.0);
            let total_tabs_w = n_tabs as f32 * tw + (n_tabs.saturating_sub(1) as f32) * tab_gap;
            self.tab_strip_rect = (strip_left, 0.0, strip_right, 38.0);
            self.tab_max_scroll_x = (total_tabs_w - strip_w).max(0.0);
            let scroll_x = state.tab_scroll_x.clamp(0.0, self.tab_max_scroll_x);
            self.tab_rects.clear();

            unsafe {
                self.target.PushAxisAlignedClip(
                    &D2D_RECT_F { left: strip_left, top: 0.0, right: strip_right, bottom: 38.0 },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            for (i, tab) in state.tabs.iter().enumerate() {
                let base_tx = strip_left + (i as f32) * (tw + tab_gap) - scroll_x;
                let drag_dx = if state.drag_tab_idx == Some(i) {
                    state.drag_tab_offset_x.clamp(-tw * 0.8, tw * 0.8)
                } else {
                    0.0
                };
                let tx = base_tx + drag_dx;
                self.tab_rects.push((base_tx, tw));
                if tx + tw < strip_left || tx > strip_right {
                    continue;
                }
                let active = i == state.active_tab_idx;
                let dragging_this = state.drag_tab_idx == Some(i);
                let close_w = if state.tabs.len() > 1 { 32.0 } else { 0.0 };
                let hit_l = tx.max(strip_left);
                let hit_r = (tx + tw - close_w).min(strip_right);
                let (tab_ht, tab_prs) = self.btn_hover_t(state, hit_l, 6.0, hit_r.max(hit_l), 38.0);
                let fill = if dragging_this {
                    rgba(0.16, 0.21, 0.29, 0.98)
                } else if active {
                    if tab_prs {
                        rgba(0.088, 0.100, 0.128, 1.0)
                    } else {
                        rgba(
                            surface.r + 0.032 * tab_ht,
                            surface.g + 0.036 * tab_ht,
                            surface.b + 0.044 * tab_ht,
                            1.0,
                        )
                    }
                } else if tab_prs {
                    rgba(0.082, 0.095, 0.124, 0.96)
                } else {
                    rgba(
                        0.09 + 0.045 * tab_ht,
                        0.10 + 0.055 * tab_ht,
                        0.13 + 0.075 * tab_ht,
                        0.90 + 0.06 * tab_ht,
                    )
                };
                let ty_off = if tab_prs && !dragging_this { 1.0 } else { 0.0 };
                self.fill_rr(tx, 6.0 + ty_off, tx + tw, 38.0, 8.0, fill);
                if active || dragging_this || tab_ht > 0.01 || tab_prs {
                    self.stroke_rr(
                        tx,
                        6.0 + ty_off,
                        tx + tw,
                        38.0,
                        8.0,
                        if dragging_this {
                            accent
                        } else if active && (tab_ht > 0.01 || tab_prs) {
                            rgba(1.0, 1.0, 1.0, 0.09 + 0.11 * tab_ht.max(if tab_prs { 1.0 } else { 0.0 }))
                        } else if !active {
                            rgba(1.0, 1.0, 1.0, 0.16 * tab_ht.max(if tab_prs { 1.0 } else { 0.0 }))
                        } else {
                            border
                        },
                    );
                }
                let cur_p = &tab.active().current_path;
                if cur_p == "shell:ThisPc" {
                    self.draw_luma_pc_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else if cur_p.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
                    self.draw_luma_network_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else if cur_p.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                    self.draw_luma_recycle_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else {
                    self.draw_luma_folder_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                }
                let title_r = tx + tw - if state.tabs.len() > 1 { 32.0 } else { 10.0 };
                let title = tab.active().display_title();
                self.draw_text(
                    &title,
                    if active { &self.font_ui_bold } else { &self.font_ui },
                    tx + 28.0,
                    6.0 + ty_off,
                    title_r,
                    38.0 + ty_off,
                    if active { text_main } else { text_dim },
                );
                if hit_r > hit_l {
                    self.push_hit(hit_l, 6.0, hit_r, 38.0, HitTarget::Tab(i));
                }
                if state.tabs.len() > 1 {
                    let ch_l = (tx + tw - close_w).max(strip_left);
                    let ch_r = (tx + tw).min(strip_right);
                    let (cht, cprs) = self.btn_hover_t(state, ch_l, 4.0, ch_r.max(ch_l), 38.0);
                    let c_bg = if cprs {
                        rgba(0.77, 0.17, 0.11, 0.85)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.06 + 0.12 * cht)
                    };
                    let cy_off = if cprs { 1.0 } else { 0.0 };
                    self.fill_rr(tx + tw - 28.0, 11.0 + cy_off, tx + tw - 6.0, 33.0 + cy_off, 5.0, c_bg);
                    self.draw_text("×", &self.font_center, tx + tw - 28.0, 10.0 + cy_off, tx + tw - 6.0, 33.0 + cy_off, text_main);
                    if ch_r > ch_l {
                        self.push_hit(ch_l, 4.0, ch_r, 38.0, HitTarget::CloseTab(i));
                    }
                }
            }
            unsafe {
                self.target.PopAxisAlignedClip();
            }
            // Pinned `+` button right after last tab (or pinned at strip_right + 6 when overflowing)
            let add_x = (strip_left + total_tabs_w - scroll_x + add_gap).min(strip_right + add_gap);
            let (aht, aprs) = self.btn_hover_t(state, add_x, 9.0, add_x + add_btn_w, 34.0);
            let ay_off = if aprs { 1.0 } else { 0.0 };
            let add_bg = if aprs {
                rgba(1.0, 1.0, 1.0, 0.06)
            } else {
                rgba(
                    surface2.r + (0.24 - surface2.r) * aht,
                    surface2.g + (0.26 - surface2.g) * aht,
                    surface2.b + (0.31 - surface2.b) * aht,
                    1.0,
                )
            };
            self.fill_rr(add_x, 9.0 + ay_off, add_x + add_btn_w, 34.0 + ay_off, 6.0, add_bg);
            if aht > 0.01 || aprs {
                self.stroke_rr(add_x, 9.0 + ay_off, add_x + add_btn_w, 34.0 + ay_off, 6.0, rgba(1.0, 1.0, 1.0, 0.18 * if aprs { 1.0 } else { aht }));
            }
            self.draw_text("+", &self.font_center, add_x, 8.0 + ay_off, add_x + add_btn_w, 34.0 + ay_off, text_main);
            self.push_hit(add_x, 9.0, add_x + add_btn_w, 34.0, HitTarget::AddTab);

            // r129: Native Windows 11 Caption Buttons (exact 46x32 DIP, 0px gap, flush top-right,
            // 10x10 DIP crisp vector icons, #C42B1C close hover / #B0261A close pressed)
            let bx = width - 138.0;
            let cap_h = 32.0f32;
            // 1) Minimize (46x32)
            let (min_h, min_p) = self.btn_state(state, bx, 0.0, bx + 46.0, cap_h);
            if min_p {
                self.fill_rr(bx, 0.0, bx + 46.0, cap_h, 0.0, rgba(1.0, 1.0, 1.0, 0.050));
            } else if min_h {
                self.fill_rr(bx, 0.0, bx + 46.0, cap_h, 0.0, rgba(1.0, 1.0, 1.0, 0.085));
            }
            let min_ic = if min_h || min_p { text_main } else { text_dim };
            let min_cx = bx + 23.0;
            let min_cy = cap_h * 0.5;
            self.draw_line_w(min_cx - 5.0, min_cy, min_cx + 5.0, min_cy, 1.0, min_ic);
            self.push_hit(bx, 0.0, bx + 46.0, cap_h, HitTarget::WinMinimize);

            // 2) Maximize / Restore (46x32)
            let max_l = bx + 46.0;
            let (max_h, max_p) = self.btn_state(state, max_l, 0.0, max_l + 46.0, cap_h);
            if max_p {
                self.fill_rr(max_l, 0.0, max_l + 46.0, cap_h, 0.0, rgba(1.0, 1.0, 1.0, 0.050));
            } else if max_h {
                self.fill_rr(max_l, 0.0, max_l + 46.0, cap_h, 0.0, rgba(1.0, 1.0, 1.0, 0.085));
            }
            let max_ic = if max_h || max_p { text_main } else { text_dim };
            let max_cx = max_l + 23.0;
            let max_cy = cap_h * 0.5;
            if state.is_maximized {
                // Overlapping 8x8 restore icon inside 10x10 footprint
                self.stroke_rr(max_cx - 5.0, max_cy - 3.0, max_cx + 3.0, max_cy + 5.0, 0.5, max_ic);
                self.draw_line_w(max_cx - 3.0, max_cy - 5.0, max_cx + 5.0, max_cy - 5.0, 1.0, max_ic);
                self.draw_line_w(max_cx + 5.0, max_cy - 5.0, max_cx + 5.0, max_cy + 3.0, 1.0, max_ic);
            } else {
                self.stroke_rr(max_cx - 5.0, max_cy - 5.0, max_cx + 5.0, max_cy + 5.0, 0.5, max_ic);
            }
            self.push_hit(max_l, 0.0, max_l + 46.0, cap_h, HitTarget::WinMaximize);

            // 3) Close (46x32, #C42B1C hover, #B0261A pressed, white 10x10 X)
            let cls_l = bx + 92.0;
            let (cls_h, cls_p) = self.btn_state(state, cls_l, 0.0, width, cap_h);
            if cls_p {
                self.fill_rr(cls_l, 0.0, width, cap_h, 0.0, rgba(0.690, 0.149, 0.102, 1.0)); // #B0261A
            } else if cls_h {
                self.fill_rr(cls_l, 0.0, width, cap_h, 0.0, rgba(0.769, 0.169, 0.110, 1.0)); // #C42B1C
            }
            let cls_ic = if cls_h || cls_p { rgba(1.0, 1.0, 1.0, 1.0) } else { text_main };
            let cls_cx = cls_l + 23.0;
            let cls_cy = cap_h * 0.5;
            self.draw_line_w(cls_cx - 5.0, cls_cy - 5.0, cls_cx + 5.0, cls_cy + 5.0, 1.1, cls_ic);
            self.draw_line_w(cls_cx + 5.0, cls_cy - 5.0, cls_cx - 5.0, cls_cy + 5.0, 1.1, cls_ic);
            self.push_hit(cls_l, 0.0, width, cap_h, HitTarget::WinClose);

            // 2. Navigation + Address Bar + Copy Path + Search Bar (38..80)
            self.fill_rr(0.0, 38.0, width, 80.0, 0.0, surface);
            let nav_pane = state.current_tab().active();
            let can_back = !nav_pane.history_back.is_empty();
            let can_fwd = !nav_pane.history_forward.is_empty();
            let can_up = !nav_pane.current_path.eq_ignore_ascii_case("shell:ThisPc");
            let nav_btns = [
                ("←", HitTarget::NavBack, can_back),
                ("→", HitTarget::NavForward, can_fwd),
                ("↑", HitTarget::NavUp, can_up),
                ("↻", HitTarget::NavRefresh, true),
            ];
            let mut nx = 10.0;
            for (lbl, tgt, enabled) in nav_btns {
                let (ht, prs) = if enabled {
                    self.btn_hover_t(state, nx, 45.0, nx + 28.0, 73.0)
                } else {
                    (0.0, false)
                };
                let dy = if prs { 1.0 } else { 0.0 };
                let bg_c = if !enabled {
                    rgba(1.0, 1.0, 1.0, 0.015)
                } else if prs {
                    rgba(1.0, 1.0, 1.0, 0.03)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * ht)
                };
                self.fill_rr(nx, 45.0 + dy, nx + 28.0, 73.0 + dy, 6.0, bg_c);
                if enabled && (ht > 0.02 || prs) {
                    self.stroke_rr(nx, 45.0 + dy, nx + 28.0, 73.0 + dy, 6.0, rgba(1.0, 1.0, 1.0, 0.18 * ht.max(if prs { 1.0 } else { 0.0 })));
                }
                if enabled {
                    let slot = self.focusable_hits.len();
                    if state.kb_focus_idx == Some(slot) {
                        self.draw_focus_ring(nx, 45.0, nx + 28.0, 73.0, 6.0);
                    }
                    self.focusable_hits.push(tgt.clone());
                    self.push_hit(nx, 45.0, nx + 28.0, 73.0, tgt);
                }
                let txt_c = if enabled { text_main } else { rgba(0.45, 0.50, 0.58, 0.42) };
                self.draw_text(lbl, &self.font_center, nx, 45.0 + dy, nx + 28.0, 73.0 + dy, txt_c);
                nx += 32.0;
            }

            let search_w = 240.0f32.min((width * 0.24).max(160.0));
            let addr_dx = state.addr_shake_offset_x();
            let addr_l = nx + 6.0 + addr_dx;
            let addr_r = (width - search_w - 22.0).max(addr_l + 140.0) + addr_dx;
            let copy_btn_w = 30.0;
            let addr_focused = state.editing_address();
            let addr_shaking = state.addr_shake_anim.active && shell_core::anim::effective_motion_level() > 0;
            let active_pane = state.current_tab().active();
            let addr_inner_r = addr_r - copy_btn_w - 6.0;
            let (addr_ht, _) = self.btn_hover_t(state, addr_l, 45.0, addr_inner_r, 73.0);
            let addr_bg = if !addr_focused && addr_ht > 0.01 {
                rgba(surface2.r + 0.025 * addr_ht, surface2.g + 0.028 * addr_ht, surface2.b + 0.036 * addr_ht, 1.0)
            } else {
                surface2
            };
            self.fill_rr(addr_l, 45.0, addr_r, 73.0, 6.0, addr_bg);
            self.stroke_rr(
                addr_l,
                45.0,
                addr_r,
                73.0,
                6.0,
                if addr_shaking { rgba(0.95, 0.35, 0.40, 0.92) } else if addr_focused { accent } else { rgba(1.0, 1.0, 1.0, border.a + (0.22 - border.a) * addr_ht) },
            );
            if addr_focused {
                self.draw_focus_ring(addr_l, 45.0, addr_r, 73.0, 6.0);
            }
            self.addr_text_left = addr_l + 10.0;
            // Register blank AddressBar click underneath breadcrumbs so clicking empty right space enters edit mode!
            self.push_hit(addr_l, 45.0, addr_inner_r, 73.0, HitTarget::AddressBar);
            if addr_focused {
                self.push_clip(addr_l + 6.0, 45.0, addr_inner_r, 73.0);
                self.draw_text_input(&state.address_input, addr_l + 10.0, 45.0, addr_inner_r, 73.0, text_main, accent);
                self.pop_clip();
            } else {
                // Tail-priority scrollable breadcrumbs: ALWAYS shows current folder, wheel scrolls ancestors!
                self.push_clip(addr_l + 4.0, 45.0, addr_inner_r, 73.0);
                let crumbs = path_breadcrumbs(&active_pane.current_path);
                let seg_widths: Vec<f32> = crumbs
                    .iter()
                    .map(|(lbl, _)| {
                        lbl.chars()
                            .map(|c| if c.is_ascii() { 7.6 } else { 13.0 })
                            .sum::<f32>()
                            .clamp(24.0, 168.0)
                            + 12.0
                    })
                    .collect();
                let total_bc_w: f32 = seg_widths.iter().sum::<f32>()
                    + (crumbs.len().saturating_sub(1) as f32) * 14.0
                    + 16.0;
                let avail_w = (addr_inner_r - (addr_l + 8.0)).max(60.0);
                let max_bc_scroll = (total_bc_w - avail_w).max(0.0);
                self.breadcrumb_max_scroll = max_bc_scroll;
                let scroll_x = state.breadcrumb_scroll_x.clamp(0.0, max_bc_scroll);

                let has_left_overflow = scroll_x > 2.0;
                let has_right_overflow = scroll_x + 2.0 < max_bc_scroll;
                let bc_clip_l = if has_left_overflow { addr_l + 26.0 } else { addr_l + 4.0 };
                let bc_clip_r = if has_right_overflow { (addr_inner_r - 22.0).max(bc_clip_l + 24.0) } else { addr_inner_r };
                self.push_clip(bc_clip_l, 45.0, bc_clip_r, 73.0);
                let mut bx = addr_l + 8.0 - scroll_x;
                for (ci, ((seg_lbl, seg_path), &est_w)) in crumbs.iter().zip(seg_widths.iter()).enumerate() {
                    if ci > 0 {
                        if bx + 12.0 >= bc_clip_l && bx <= bc_clip_r {
                            self.draw_text("/", &self.font_center, bx, 45.0, bx + 12.0, 73.0, text_dim);
                        }
                        bx += 12.0;
                    }
                    let is_last = ci + 1 == crumbs.len();
                    if bx + est_w >= bc_clip_l && bx <= bc_clip_r {
                        let vis_l = bx.max(bc_clip_l);
                        let vis_r = (bx + est_w).min(bc_clip_r);
                        let (bht, bp) = self.btn_hover_t(state, vis_l, 47.0, vis_r, 71.0);
                        let bdy = if bp { 1.0 } else { 0.0 };
                        let bbg = if bp {
                            rgba(0.24, 0.52, 0.80, 0.32)
                        } else if is_last {
                            rgba(0.36 + 0.64 * bht * 0.25, 0.71 + 0.29 * bht * 0.25, 0.99, 0.18 + 0.08 * bht)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.05 + 0.08 * bht)
                        };
                        self.fill_rr(bx, 48.0 + bdy, bx + est_w, 70.0 + bdy, 5.0, bbg);
                        if bht > 0.01 || bp {
                            self.stroke_rr(bx, 48.0 + bdy, bx + est_w, 70.0 + bdy, 5.0, rgba(1.0, 1.0, 1.0, 0.22 * if bp { 1.0 } else { bht }));
                        }
                        self.draw_text(
                            seg_lbl,
                            if is_last { &self.font_ui_bold } else { &self.font_ui },
                            bx + 6.0,
                            45.0 + bdy,
                            bx + est_w - 6.0,
                            73.0 + bdy,
                            if is_last { text_main } else { rgba(0.84, 0.88, 0.95, 1.0) },
                        );
                        if vis_r > vis_l + 4.0 {
                            self.push_hit(vis_l, 47.0, vis_r, 71.0, HitTarget::Breadcrumb(seg_path.clone()));
                        }
                    }
                    bx += est_w + 2.0;
                }
                self.pop_clip();
                if has_left_overflow {
                    self.fill_rr(addr_l + 4.0, 47.0, addr_l + 24.0, 71.0, 4.0, surface2);
                    self.draw_text("…", &self.font_center, addr_l + 4.0, 46.0, addr_l + 24.0, 71.0, text_dim);
                    if let Some((_, root_path)) = crumbs.first() {
                        self.push_hit(addr_l + 4.0, 47.0, addr_l + 24.0, 71.0, HitTarget::Breadcrumb(root_path.clone()));
                    }
                }
                if has_right_overflow {
                    self.fill_rr(addr_inner_r - 20.0, 47.0, addr_inner_r, 71.0, 4.0, surface2);
                    self.draw_text("…", &self.font_center, addr_inner_r - 20.0, 46.0, addr_inner_r, 71.0, text_dim);
                }
                self.pop_clip();
            }

            // Address Bar Copy Path icon button (4-state feedback)
            let (cht, cp) = self.btn_hover_t(state, addr_r - copy_btn_w, 46.0, addr_r - 2.0, 72.0);
            let cdy = if cp { 1.0 } else { 0.0 };
            let cbg = if cp { rgba(1.0, 1.0, 1.0, 0.03) } else { rgba(1.0, 1.0, 1.0, 0.06 + 0.08 * cht) };
            self.fill_rr(addr_r - copy_btn_w, 48.0 + cdy, addr_r - 3.0, 70.0 + cdy, 5.0, cbg);
            if cht > 0.01 || cp {
                self.stroke_rr(addr_r - copy_btn_w, 48.0 + cdy, addr_r - 3.0, 70.0 + cdy, 5.0, rgba(1.0, 1.0, 1.0, 0.22 * if cp { 1.0 } else { cht }));
            }
            self.draw_text("⧉", &self.font_center, addr_r - copy_btn_w, 47.0 + cdy, addr_r - 3.0, 70.0 + cdy, accent);
            self.push_hit(addr_r - copy_btn_w, 46.0, addr_r - 2.0, 72.0, HitTarget::CopyAddressPath);

            // Search box with real TextInputState selection, caret & 4-state ClearSearch button
            let sb_l = addr_r + 10.0;
            let sb_r = width - 12.0;
            let search_focused = state.search_focused();
            let has_search_text = !active_pane.search_query.is_empty() || !state.search_input.text.is_empty();
            let (sbht, _) = self.btn_hover_t(state, sb_l, 45.0, sb_r, 73.0);
            self.search_text_left = sb_l + 26.0;
            let sb_bg = if !search_focused && sbht > 0.01 {
                rgba(surface2.r + 0.025 * sbht, surface2.g + 0.028 * sbht, surface2.b + 0.036 * sbht, 1.0)
            } else {
                surface2
            };
            self.fill_rr(sb_l, 45.0, sb_r, 73.0, 6.0, sb_bg);
            self.stroke_rr(
                sb_l,
                45.0,
                sb_r,
                73.0,
                6.0,
                if search_focused { accent } else { rgba(1.0, 1.0, 1.0, border.a + (0.22 - border.a) * sbht) },
            );
            if search_focused {
                self.draw_focus_ring(sb_l, 45.0, sb_r, 73.0, 6.0);
            }
            self.draw_text("🔍", &self.font_center, sb_l + 4.0, 45.0, sb_l + 24.0, 73.0, text_dim);
            let sb_text_r = if has_search_text { sb_r - 28.0 } else { sb_r - 8.0 };
            self.push_clip(sb_l + 24.0, 45.0, sb_text_r + 2.0, 73.0);
            if search_focused {
                self.draw_text_input(&state.search_input, sb_l + 26.0, 45.0, sb_text_r, 73.0, text_main, accent);
            } else if !active_pane.search_query.is_empty() {
                self.draw_text(&active_pane.search_query, &self.font_ui, sb_l + 26.0, 45.0, sb_text_r, 73.0, text_main);
            } else {
                self.draw_text(
                    &format!("搜索 {}", active_pane.display_title()),
                    &self.font_ui,
                    sb_l + 26.0,
                    45.0,
                    sb_text_r,
                    73.0,
                    text_dim,
                );
            }
            self.pop_clip();
            self.push_hit(sb_l, 45.0, sb_r, 73.0, HitTarget::SearchBox);
            if has_search_text {
                let clr_l = sb_r - 24.0;
                let clr_r = sb_r - 3.0;
                let (xht, xp) = self.btn_hover_t(state, clr_l, 48.0, clr_r, 70.0);
                let xdy = if xp { 1.0 } else { 0.0 };
                let xbg = if xp { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.05 + 0.11 * xht) };
                self.fill_rr(clr_l, 49.0 + xdy, clr_r, 69.0 + xdy, 5.0, xbg);
                if xht > 0.01 || xp {
                    self.stroke_rr(clr_l, 49.0 + xdy, clr_r, 69.0 + xdy, 5.0, rgba(1.0, 1.0, 1.0, 0.24 * if xp { 1.0 } else { xht }));
                }
                let xcol = rgba(
                    text_dim.r + (text_main.r - text_dim.r) * xht,
                    text_dim.g + (text_main.g - text_dim.g) * xht,
                    text_dim.b + (text_main.b - text_dim.b) * xht,
                    1.0,
                );
                self.draw_text("×", &self.font_center, clr_l, 48.0 + xdy, clr_r, 70.0 + xdy, xcol);
                self.push_hit(clr_l, 48.0, clr_r, 70.0, HitTarget::ClearSearch);
            }

            // 3. Iconized Command Bar (80..118)
            self.fill_rr(0.0, 80.0, width, 118.0, 0.0, rgba(0.096, 0.110, 0.140, 1.0));
            self.draw_line(0.0, 117.5, width, 117.5, border);
            let has_sel = !active_pane.selected_paths.is_empty();
            let has_clip = !state.clipboard_paths.is_empty();
            let mut cx = 10.0;
            let left_cmds: [(&str, f32, HitTarget, bool, bool); 10] = [
                ("＋ 新建", 68.0, HitTarget::CmdNewFolder, true, true),
                ("✂", 30.0, HitTarget::CmdCut, false, has_sel),
                ("⧉", 30.0, HitTarget::CmdCopy, false, has_sel),
                ("📋", 30.0, HitTarget::CmdPaste, false, has_clip),
                ("✎", 30.0, HitTarget::CmdRename, false, has_sel),
                ("🗜", 30.0, HitTarget::CmdZip, false, has_sel),
                ("🗑", 30.0, HitTarget::CmdDelete, false, has_sel),
                ("☑ 全选", 56.0, HitTarget::CmdSelectAll, false, true),
                ("⇄ 反选", 56.0, HitTarget::CmdInvertSel, false, true),
                ("☐ 取消", 56.0, HitTarget::CmdClearSel, false, has_sel),
            ];
            for (lbl, bw, tgt, primary, enabled) in left_cmds {
                if cx + bw > width - 350.0 {
                    break;
                }
                let (ht, prs) = if enabled {
                    self.btn_hover_t(state, cx, 86.0, cx + bw, 111.0)
                } else {
                    (0.0, false)
                };
                let dy = if prs { 1.0 } else { 0.0 };
                let bg_c = if !enabled {
                    rgba(1.0, 1.0, 1.0, 0.015)
                } else if primary {
                    if prs {
                        rgba(0.24, 0.52, 0.80, 0.42)
                    } else {
                        rgba(0.36, 0.71, 0.99, accent_bg.a + (0.30 - accent_bg.a) * ht)
                    }
                } else if prs {
                    rgba(1.0, 1.0, 1.0, 0.03)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * ht)
                };
                self.fill_rr(cx, 86.0 + dy, cx + bw, 111.0 + dy, 6.0, bg_c);
                if enabled && (ht > 0.02 || prs) {
                    let sa = ht.max(if prs { 1.0 } else { 0.0 });
                    self.stroke_rr(
                        cx,
                        86.0 + dy,
                        cx + bw,
                        111.0 + dy,
                        6.0,
                        if primary { rgba(0.36, 0.71, 0.99, sa) } else { rgba(1.0, 1.0, 1.0, 0.20 * sa) },
                    );
                }
                if enabled {
                    let slot = self.focusable_hits.len();
                    if state.kb_focus_idx == Some(slot) {
                        self.draw_focus_ring(cx, 86.0, cx + bw, 111.0, 6.0);
                    }
                    self.focusable_hits.push(tgt.clone());
                    self.push_hit(cx, 86.0, cx + bw, 111.0, tgt);
                }
                let txt_c = if !enabled {
                    rgba(0.45, 0.50, 0.58, 0.42)
                } else if primary {
                    accent
                } else {
                    text_main
                };
                self.draw_text(lbl, &self.font_center, cx, 86.0 + dy, cx + bw, 111.0 + dy, txt_c);
                cx += bw + 5.0;
            }

            // Sort dropdown button
            let sort_lbl = format!(
                "⇅ {}{}",
                state.sort_field.label(),
                if state.sort_asc { "↑" } else { "↓" }
            );
            if cx + 78.0 < width - 260.0 {
                let (sht, sp) = self.btn_hover_t(state, cx, 86.0, cx + 78.0, 111.0);
                let dy = if sp { 1.0 } else { 0.0 };
                let sbg = if sp { rgba(1.0, 1.0, 1.0, 0.03) } else { rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * sht) };
                self.fill_rr(cx, 86.0 + dy, cx + 78.0, 111.0 + dy, 6.0, sbg);
                if sht > 0.01 || sp {
                    self.stroke_rr(cx, 86.0 + dy, cx + 78.0, 111.0 + dy, 6.0, rgba(1.0, 1.0, 1.0, if sp { 0.20 } else { 0.20 * sht }));
                }
                self.draw_text(&sort_lbl, &self.font_center, cx, 86.0 + dy, cx + 78.0, 111.0 + dy, text_main);
                let s_slot = self.focusable_hits.len();
                if state.kb_focus_idx == Some(s_slot) {
                    self.draw_focus_ring(cx, 86.0, cx + 78.0, 111.0, 6.0);
                }
                self.focusable_hits.push(HitTarget::BtnSortMenu);
                self.push_hit(cx, 86.0, cx + 78.0, 111.0, HitTarget::BtnSortMenu);
            }

            // Right command bar controls: View, Dual, Preview, More (...)
            let mut rx = width - 10.0;
            let more_w = 34.0;
            let (mht, mp) = self.btn_hover_t(state, rx - more_w, 86.0, rx, 111.0);
            let mdy = if mp { 1.0 } else { 0.0 };
            let mbg = if matches!(state.active_popup, ActivePopup::MoreMenu) {
                accent_bg
            } else if mp {
                rgba(1.0, 1.0, 1.0, 0.03)
            } else {
                rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * mht)
            };
            self.fill_rr(rx - more_w, 86.0 + mdy, rx, 111.0 + mdy, 6.0, mbg);
            if mht > 0.01 || mp {
                self.stroke_rr(rx - more_w, 86.0 + mdy, rx, 111.0 + mdy, 6.0, rgba(1.0, 1.0, 1.0, if mp { 0.20 } else { 0.20 * mht }));
            }
            self.draw_text("⋯", &self.font_center, rx - more_w, 85.0 + mdy, rx, 111.0 + mdy, text_main);
            let m_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(m_slot) {
                self.draw_focus_ring(rx - more_w, 86.0, rx, 111.0, 6.0);
            }
            self.focusable_hits.push(HitTarget::BtnMoreMenu);
            self.push_hit(rx - more_w, 86.0, rx, 111.0, HitTarget::BtnMoreMenu);
            rx -= more_w + 6.0;

            let prev_w = 62.0;
            let (pht, pp) = self.btn_hover_t(state, rx - prev_w, 86.0, rx, 111.0);
            let pdy = if pp { 1.0 } else { 0.0 };
            let pbg = if state.preview_open {
                if pp { rgba(0.24, 0.52, 0.80, 0.40) } else { rgba(0.36, 0.71, 0.99, 0.18 + 0.12 * pht) }
            } else if pp {
                rgba(1.0, 1.0, 1.0, 0.03)
            } else {
                rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * pht)
            };
            self.fill_rr(rx - prev_w, 86.0 + pdy, rx, 111.0 + pdy, 6.0, pbg);
            if pht > 0.01 || pp {
                let pa = if pp { 1.0 } else { pht };
                self.stroke_rr(rx - prev_w, 86.0 + pdy, rx, 111.0 + pdy, 6.0, if state.preview_open { rgba(accent.r, accent.g, accent.b, pa) } else { rgba(1.0, 1.0, 1.0, 0.20 * pa) });
            }
            self.draw_text(
                "◨ 预览",
                &self.font_center,
                rx - prev_w,
                86.0 + pdy,
                rx,
                111.0 + pdy,
                if state.preview_open { accent } else { text_main },
            );
            let p_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(p_slot) {
                self.draw_focus_ring(rx - prev_w, 86.0, rx, 111.0, 6.0);
            }
            self.focusable_hits.push(HitTarget::BtnTogglePreview);
            self.push_hit(rx - prev_w, 86.0, rx, 111.0, HitTarget::BtnTogglePreview);
            rx -= prev_w + 6.0;

            let dual_w = 62.0;
            let dual_on = state.current_tab().dual_pane;
            let (dht, dp) = self.btn_hover_t(state, rx - dual_w, 86.0, rx, 111.0);
            let ddy = if dp { 1.0 } else { 0.0 };
            let dbg = if dual_on {
                if dp { rgba(0.24, 0.52, 0.80, 0.40) } else { rgba(0.36, 0.71, 0.99, 0.18 + 0.12 * dht) }
            } else if dp {
                rgba(1.0, 1.0, 1.0, 0.03)
            } else {
                rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * dht)
            };
            self.fill_rr(rx - dual_w, 86.0 + ddy, rx, 111.0 + ddy, 6.0, dbg);
            if dht > 0.01 || dp {
                let da = if dp { 1.0 } else { dht };
                self.stroke_rr(rx - dual_w, 86.0 + ddy, rx, 111.0 + ddy, 6.0, if dual_on { rgba(accent.r, accent.g, accent.b, da) } else { rgba(1.0, 1.0, 1.0, 0.20 * da) });
            }
            self.draw_text(
                "◫ 双栏",
                &self.font_center,
                rx - dual_w,
                86.0 + ddy,
                rx,
                111.0 + ddy,
                if dual_on { accent } else { text_main },
            );
            let d_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(d_slot) {
                self.draw_focus_ring(rx - dual_w, 86.0, rx, 111.0, 6.0);
            }
            self.focusable_hits.push(HitTarget::BtnToggleDual);
            self.push_hit(rx - dual_w, 86.0, rx, 111.0, HitTarget::BtnToggleDual);
            rx -= dual_w + 6.0;

            let view_w = 96.0;
            let view_lbl = format!("⊞ {}▾", state.view_style.label());
            let (vht, vp) = self.btn_hover_t(state, rx - view_w, 86.0, rx, 111.0);
            let vdy = if vp { 1.0 } else { 0.0 };
            let vbg = if matches!(state.active_popup, ActivePopup::ViewMenu) {
                accent_bg
            } else if vp {
                rgba(1.0, 1.0, 1.0, 0.03)
            } else {
                rgba(1.0, 1.0, 1.0, 0.045 + 0.085 * vht)
            };
            self.fill_rr(rx - view_w, 86.0 + vdy, rx, 111.0 + vdy, 6.0, vbg);
            if vht > 0.01 || vp {
                self.stroke_rr(rx - view_w, 86.0 + vdy, rx, 111.0 + vdy, 6.0, rgba(1.0, 1.0, 1.0, if vp { 0.20 } else { 0.20 * vht }));
            }
            let v_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(v_slot) {
                self.draw_focus_ring(rx - view_w, 86.0, rx, 111.0, 6.0);
            }
            self.focusable_hits.push(HitTarget::BtnViewMenu);
            self.draw_text(&view_lbl, &self.font_center, rx - view_w, 86.0 + vdy, rx, 111.0 + vdy, text_main);
            self.push_hit(rx - view_w, 86.0, rx, 111.0, HitTarget::BtnViewMenu);

            // 4. Main Workspace Body (118 .. height - 46) — Q16-P2 smooth animated sidebar & preview widths
            let body_top = 118.0;
            let body_bottom = (height - 46.0).max(body_top + 80.0);
            let sidebar_w = state.sidebar_width_anim.value.clamp(0.0, 196.0);
            let preview_w = if width > 820.0 {
                state.preview_width_anim.value.clamp(0.0, 268.0)
            } else {
                0.0
            };

            // 4a. Sidebar with strict clipping, independent vertical scroll & Windows-style collapsible groups
            self.sidebar_rect = if sidebar_w > 1.0 {
                (0.0, body_top, sidebar_w, body_bottom)
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };
            self.sidebar_max_scroll = 0.0;
            if sidebar_w > 1.0 {
            self.push_clip(0.0, body_top, sidebar_w, body_bottom);
            self.fill_rr(0.0, body_top, sidebar_w, body_bottom, 0.0, rgba(0.075, 0.086, 0.110, 1.0));
            self.draw_line(sidebar_w - 0.5, body_top, sidebar_w - 0.5, body_bottom, border);

            let active_norm = normalize_path_key(&active_pane.current_path);
            let sb_vis_h = (body_bottom - body_top).max(40.0);
            let mut est_h = 8.0 + 22.0;
            if !state.quick_access_collapsed {
                est_h += (state.sidebar_places.len() as f32) * 27.0;
            }
            est_h += 6.0 + 24.0;
            if !state.this_pc_collapsed {
                let expanded_kids: usize = state
                    .sidebar_expanded_dirs
                    .iter()
                    .filter_map(|k| state.sidebar_dir_children.get(k))
                    .map(|v| v.len())
                    .sum();
                est_h += ((state.sidebar_drives.len() + expanded_kids) as f32) * 25.0;
            }
            est_h += 6.0 + 52.0 + 6.0 + 22.0;
            if !state.tags_collapsed {
                est_h += (FileTag::ALL.len() as f32) * 25.0;
            }
            self.sidebar_max_scroll = (est_h - sb_vis_h + 12.0).max(0.0);
            let sb_scroll = state.sidebar_scroll_y.clamp(0.0, self.sidebar_max_scroll);
            let mut sy = body_top + 8.0 - sb_scroll;

            // Group 1: 快速访问
            let qa_arrow = if state.quick_access_collapsed { "▸" } else { "▾" };
            self.draw_text(
                &format!("{qa_arrow} 快速访问"),
                &self.font_small,
                10.0,
                sy,
                sidebar_w - 10.0,
                sy + 20.0,
                text_dim,
            );
            self.push_hit(6.0, sy, sidebar_w - 6.0, sy + 20.0, HitTarget::ToggleSidebarGroup(SidebarGroup::QuickAccess));
            sy += 22.0;
            if !state.quick_access_collapsed {
                for place in state.sidebar_places.iter() {
                    let selected = active_norm == normalize_path_key(&place.path);
                    let (sht, sp) = self.btn_hover_t(state, 8.0, sy, sidebar_w - 8.0, sy + 26.0);
                    let sdy = if sp { 1.0 } else { 0.0 };
                    if selected {
                        self.fill_rr(8.0, sy + sdy, sidebar_w - 8.0, sy + 26.0 + sdy, 6.0, if sp { rgba(0.24, 0.52, 0.80, 0.34) } else { rgba(accent_bg.r, accent_bg.g, accent_bg.b, accent_bg.a + 0.08 * sht) });
                        if sht > 0.01 || sp {
                            self.stroke_rr(8.0, sy + sdy, sidebar_w - 8.0, sy + 26.0 + sdy, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if sp { 1.0 } else { sht }));
                        }
                    } else if sht > 0.01 || sp {
                        self.fill_rr(8.0, sy + sdy, sidebar_w - 8.0, sy + 26.0 + sdy, 6.0, if sp { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.095 * sht) });
                        self.stroke_rr(8.0, sy + sdy, sidebar_w - 8.0, sy + 26.0 + sdy, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if sp { 1.0 } else { sht }));
                    }
                    self.draw_text(
                        &place.label,
                        &self.font_ui,
                        20.0,
                        sy,
                        sidebar_w - 12.0,
                        sy + 26.0,
                        if selected { accent } else { text_main },
                    );
                    self.push_hit(8.0, sy, sidebar_w - 8.0, sy + 26.0, HitTarget::SidebarPlace(place.path.clone()));
                    sy += 27.0;
                }
            }

            // Group 2: 此电脑
            sy += 6.0;
            let pc_arrow = if state.this_pc_collapsed { "▸" } else { "▾" };
            let pc_sel = active_norm == normalize_path_key("shell:ThisPc");
            let (pcht_lbl, pcp_lbl) = self.btn_hover_t(state, 26.0, sy, sidebar_w - 8.0, sy + 22.0);
            let (pcht_chv, pcp_chv) = self.btn_hover_t(state, 6.0, sy, 26.0, sy + 22.0);
            let pcht = pcht_lbl.max(pcht_chv);
            let pcp = pcp_lbl || pcp_chv;
            if pc_sel {
                self.fill_rr(8.0, sy + if pcp { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 22.0 + if pcp { 1.0 } else { 0.0 }, 6.0, rgba(accent_bg.r, accent_bg.g, accent_bg.b, accent_bg.a + 0.08 * pcht));
                if pcht > 0.01 || pcp { self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 22.0, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if pcp { 1.0 } else { pcht })); }
            } else if pcht > 0.01 || pcp {
                self.fill_rr(8.0, sy + if pcp { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 22.0 + if pcp { 1.0 } else { 0.0 }, 6.0, if pcp { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.095 * pcht) });
                self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 22.0, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if pcp { 1.0 } else { pcht }));
            }
            self.draw_text(
                pc_arrow,
                &self.font_center,
                8.0,
                sy,
                24.0,
                sy + 22.0,
                text_dim,
            );
            self.push_hit(6.0, sy, 26.0, sy + 22.0, HitTarget::ToggleSidebarGroup(SidebarGroup::ThisPc));
            self.draw_luma_pc_icon(26.0, sy + 3.0, 16.0);
            self.draw_text(
                "此电脑",
                &self.font_ui,
                46.0,
                sy,
                sidebar_w - 10.0,
                sy + 22.0,
                if pc_sel { accent } else { text_main },
            );
            self.push_hit(26.0, sy, sidebar_w - 8.0, sy + 22.0, HitTarget::SidebarPlace("shell:ThisPc".to_string()));
            sy += 24.0;
            if !state.this_pc_collapsed {
                // r135: True 200ms cubic-bezier(0.2,0,0,1) expand & 160ms ease-in collapse height-clip + slide + fade!
                // Even when a drive has 48 subdirs (> viewport height), animating the visible clip height
                // `full_h.min(sb_vis_h) * anim_t` guarantees smooth frame-by-frame motion across the full 200ms/160ms.
                enum TreeOp {
                    Node { label: String, path: String, depth: usize, is_drive: bool, alpha: f32, slide_y: f32 },
                    EndClip { target_sy: f32 },
                }
                let mut ops: Vec<TreeOp> = Vec::new();
                for drv in state.sidebar_drives.iter().rev() {
                    ops.push(TreeOp::Node {
                        label: drv.label.clone(),
                        path: drv.path.clone(),
                        depth: 0,
                        is_drive: true,
                        alpha: 1.0,
                        slide_y: 0.0,
                    });
                }
                while let Some(op) = ops.pop() {
                    match op {
                        TreeOp::EndClip { target_sy } => {
                            self.pop_clip();
                            sy = target_sy;
                        }
                        TreeOp::Node { label: node_label, path: node_path, depth, is_drive, alpha, slide_y } => {
                            let indent = (depth as f32) * 14.0;
                            let row_l = 8.0 + indent;
                            let chev_r = (row_l + 16.0).min(sidebar_w - 16.0);
                            let node_key = normalize_path_key(&node_path);
                            let node_sel = active_norm == node_key;
                            let is_expanded = state.sidebar_expanded_dirs.contains(&node_key);
                            let draw_y = sy + slide_y;
                            let (sht_lbl, sp_lbl) = self.btn_hover_t(state, chev_r, draw_y, sidebar_w - 8.0, draw_y + 24.0);
                            let (sht_chv, sp_chv) = if depth < 3 {
                                self.btn_hover_t(state, row_l, draw_y, chev_r, draw_y + 24.0)
                            } else {
                                (0.0, false)
                            };
                            let sht = sht_lbl.max(sht_chv);
                            let sp = sp_lbl || sp_chv;
                            let sdy = if sp { 1.0 } else { 0.0 };
                            if node_sel {
                                self.fill_rr(row_l, draw_y + sdy, sidebar_w - 8.0, draw_y + 24.0 + sdy, 6.0, rgba(accent_bg.r, accent_bg.g, accent_bg.b, (if sp { 0.34 } else { accent_bg.a + 0.08 * sht }) * alpha));
                                if sht > 0.01 || sp {
                                    self.stroke_rr(row_l, draw_y + sdy, sidebar_w - 8.0, draw_y + 24.0 + sdy, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if sp { 1.0 } else { sht } * alpha));
                                }
                            } else if sht > 0.01 || sp {
                                self.fill_rr(row_l, draw_y + sdy, sidebar_w - 8.0, draw_y + 24.0 + sdy, 6.0, rgba(1.0, 1.0, 1.0, (if sp { 0.04 } else { 0.095 * sht }) * alpha));
                                self.stroke_rr(row_l, draw_y + sdy, sidebar_w - 8.0, draw_y + 24.0 + sdy, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if sp { 1.0 } else { sht } * alpha));
                            }
                            if depth < 3 {
                                let ch_c = rgba(
                                    text_dim.r + (text_main.r - text_dim.r) * sht_chv,
                                    text_dim.g + (text_main.g - text_dim.g) * sht_chv,
                                    text_dim.b + (text_main.b - text_dim.b) * sht_chv,
                                    1.0,
                                );
                                self.draw_text(
                                    if is_expanded { "▾" } else { "▸" },
                                    &self.font_center,
                                    row_l,
                                    draw_y + sdy,
                                    chev_r,
                                    draw_y + 24.0 + sdy,
                                    rgba(ch_c.r, ch_c.g, ch_c.b, ch_c.a * alpha),
                                );
                                self.push_hit(row_l, draw_y, chev_r, draw_y + 24.0, HitTarget::ToggleSidebarDir(node_path.clone()));
                            }
                            let icon_x = chev_r + 2.0;
                            if is_drive {
                                if let Some(dbmp) = self.get_drive_native_icon_bitmap(&node_path, false) {
                                    let dst = rect_f(icon_x, draw_y + 4.0 + sdy, icon_x + 15.0, draw_y + 19.0 + sdy);
                                    unsafe {
                                        self.target.DrawBitmap(&dbmp, Some(&dst), alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                                    }
                                } else {
                                    self.draw_luma_drive_icon(icon_x, draw_y + 4.0 + sdy, 15.0);
                                }
                            } else {
                                self.draw_luma_folder_icon(icon_x, draw_y + 4.0 + sdy, 15.0);
                            }
                            let lbl_c = if node_sel { accent } else { text_main };
                            self.draw_text(
                                &node_label,
                                &self.font_small,
                                icon_x + 19.0,
                                draw_y + sdy,
                                sidebar_w - 10.0,
                                draw_y + 24.0 + sdy,
                                rgba(lbl_c.r, lbl_c.g, lbl_c.b, lbl_c.a * alpha),
                            );
                            self.push_hit(chev_r, draw_y, sidebar_w - 8.0, draw_y + 24.0, HitTarget::SidebarPlace(node_path.clone()));
                            sy += 25.0;

                            // Render children while expanded OR while collapsing smoothly (`anim_t > 0.005`)!
                            let anim_t = state
                                .sidebar_tree_anim
                                .get(&node_key)
                                .map(|a| a.value.clamp(0.0, 1.0))
                                .unwrap_or(if is_expanded { 1.0 } else { 0.0 });
                            if depth < 3
                                && (is_expanded || anim_t > 0.005)
                                && let Some(kids) = state.sidebar_dir_children.get(&node_key)
                                && !kids.is_empty()
                            {
                                let full_h = (kids.len() as f32) * 25.0;
                                let is_animating = anim_t < 0.999 && shell_core::anim::effective_motion_level() > 0;
                                if is_animating {
                                    let vis_cap = full_h.min((body_bottom - sy).max(160.0));
                                    let clip_h = (vis_cap * anim_t).max(1.0);
                                    let sub_top = sy;
                                    self.push_clip(0.0, sub_top, sidebar_w, (sub_top + clip_h).min(body_bottom));
                                    ops.push(TreeOp::EndClip { target_sy: sub_top + clip_h });
                                    let c_slide = -10.0 * (1.0 - anim_t);
                                    let c_alpha = (alpha * anim_t).clamp(0.05, 1.0);
                                    for (cname, cpath) in kids.iter().rev() {
                                        ops.push(TreeOp::Node {
                                            label: cname.clone(),
                                            path: cpath.clone(),
                                            depth: depth + 1,
                                            is_drive: false,
                                            alpha: c_alpha,
                                            slide_y: c_slide,
                                        });
                                    }
                                } else {
                                    for (cname, cpath) in kids.iter().rev() {
                                        ops.push(TreeOp::Node {
                                            label: cname.clone(),
                                            path: cpath.clone(),
                                            depth: depth + 1,
                                            is_drive: false,
                                            alpha,
                                            slide_y: 0.0,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Group 3: 网络 (Windows native top-level)
            sy += 6.0;
            let net_sel = active_norm == normalize_path_key("shell:NetworkPlacesFolder");
            let (sh_net_sel, sp_net_sel) = self.btn_hover_t(state, 8.0, sy, sidebar_w - 8.0, sy + 24.0);
            if net_sel {
                self.fill_rr(8.0, sy + if sp_net_sel { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 24.0 + if sp_net_sel { 1.0 } else { 0.0 }, 6.0, rgba(accent_bg.r, accent_bg.g, accent_bg.b, accent_bg.a + 0.08 * sh_net_sel));
                if sh_net_sel > 0.01 || sp_net_sel { self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 24.0, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if sp_net_sel { 1.0 } else { sh_net_sel })); }
            } else if sh_net_sel > 0.01 || sp_net_sel {
                self.fill_rr(8.0, sy + if sp_net_sel { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 24.0 + if sp_net_sel { 1.0 } else { 0.0 }, 6.0, if sp_net_sel { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.095 * sh_net_sel) });
                self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 24.0, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if sp_net_sel { 1.0 } else { sh_net_sel }));
            }
            self.draw_luma_network_icon(14.0, sy + 4.0, 16.0);
            self.draw_text("网络", &self.font_ui, 36.0, sy, sidebar_w - 10.0, sy + 24.0, if net_sel { accent } else { text_main });
            self.push_hit(8.0, sy, sidebar_w - 8.0, sy + 24.0, HitTarget::SidebarPlace("shell:NetworkPlacesFolder".to_string()));
            sy += 26.0;

            // Group 3b: Linux (WSL)
            let wsl_sel = active_norm == normalize_path_key("shell:Wsl");
            let (sh_wsl_sel, sp_wsl_sel) = self.btn_hover_t(state, 8.0, sy, sidebar_w - 8.0, sy + 24.0);
            if wsl_sel {
                self.fill_rr(8.0, sy + if sp_wsl_sel { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 24.0 + if sp_wsl_sel { 1.0 } else { 0.0 }, 6.0, rgba(accent_bg.r, accent_bg.g, accent_bg.b, accent_bg.a + 0.08 * sh_wsl_sel));
                if sh_wsl_sel > 0.01 || sp_wsl_sel { self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 24.0, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if sp_wsl_sel { 1.0 } else { sh_wsl_sel })); }
            } else if sh_wsl_sel > 0.01 || sp_wsl_sel {
                self.fill_rr(8.0, sy + if sp_wsl_sel { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 24.0 + if sp_wsl_sel { 1.0 } else { 0.0 }, 6.0, if sp_wsl_sel { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.095 * sh_wsl_sel) });
                self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 24.0, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if sp_wsl_sel { 1.0 } else { sh_wsl_sel }));
            }
            self.draw_luma_pc_icon(14.0, sy + 4.0, 16.0);
            self.draw_text("Linux (WSL)", &self.font_ui, 36.0, sy, sidebar_w - 10.0, sy + 24.0, if wsl_sel { accent } else { text_main });
            self.push_hit(8.0, sy, sidebar_w - 8.0, sy + 24.0, HitTarget::SidebarPlace("shell:Wsl".to_string()));
            sy += 26.0;

            // Group 4: 回收站 (Windows native standalone top-level)
            let rb_sel = active_norm == normalize_path_key("shell:RecycleBinFolder");
            let (sh_rb_sel, sp_rb_sel) = self.btn_hover_t(state, 8.0, sy, sidebar_w - 8.0, sy + 24.0);
            if rb_sel {
                self.fill_rr(8.0, sy + if sp_rb_sel { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 24.0 + if sp_rb_sel { 1.0 } else { 0.0 }, 6.0, rgba(accent_bg.r, accent_bg.g, accent_bg.b, accent_bg.a + 0.08 * sh_rb_sel));
                if sh_rb_sel > 0.01 || sp_rb_sel { self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 24.0, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if sp_rb_sel { 1.0 } else { sh_rb_sel })); }
            } else if sh_rb_sel > 0.01 || sp_rb_sel {
                self.fill_rr(8.0, sy + if sp_rb_sel { 1.0 } else { 0.0 }, sidebar_w - 8.0, sy + 24.0 + if sp_rb_sel { 1.0 } else { 0.0 }, 6.0, if sp_rb_sel { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.095 * sh_rb_sel) });
                self.stroke_rr(8.0, sy, sidebar_w - 8.0, sy + 24.0, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if sp_rb_sel { 1.0 } else { sh_rb_sel }));
            }
            self.draw_luma_recycle_icon(14.0, sy + 4.0, 16.0);
            self.draw_text("回收站", &self.font_ui, 36.0, sy, sidebar_w - 10.0, sy + 24.0, if rb_sel { accent } else { text_main });
            self.push_hit(8.0, sy, sidebar_w - 8.0, sy + 24.0, HitTarget::SidebarPlace("shell:RecycleBinFolder".to_string()));
            sy += 26.0;

            // Group 3: 标记
            sy += 6.0;
            let tag_arrow = if state.tags_collapsed { "▸" } else { "▾" };
            self.draw_text(
                &format!("{tag_arrow} 标记"),
                &self.font_small,
                10.0,
                sy,
                sidebar_w - 50.0,
                sy + 20.0,
                text_dim,
            );
            self.push_hit(6.0, sy, sidebar_w - 50.0, sy + 20.0, HitTarget::ToggleSidebarGroup(SidebarGroup::Tags));
            if state.tag_filter.is_some() {
                self.draw_text("清除", &self.font_small, sidebar_w - 46.0, sy, sidebar_w - 10.0, sy + 20.0, accent);
                self.push_hit(sidebar_w - 46.0, sy, sidebar_w - 8.0, sy + 20.0, HitTarget::ClearTagFilter);
            }
            sy += 22.0;
            if !state.tags_collapsed {
                for tag in FileTag::ALL {
                    let active = state.tag_filter == Some(tag);
                    let (tht, tp) = self.btn_hover_t(state, 8.0, sy, sidebar_w - 8.0, sy + 24.0);
                    let tdy = if tp { 1.0 } else { 0.0 };
                    if active {
                        self.fill_rr(8.0, sy + tdy, sidebar_w - 8.0, sy + 24.0 + tdy, 6.0, rgba(accent_bg.r, accent_bg.g, accent_bg.b, accent_bg.a + 0.08 * tht));
                        if tht > 0.01 || tp { self.stroke_rr(8.0, sy + tdy, sidebar_w - 8.0, sy + 24.0 + tdy, 6.0, rgba(0.55, 0.82, 1.0, 0.38 * if tp { 1.0 } else { tht })); }
                    } else if tht > 0.01 || tp {
                        self.fill_rr(8.0, sy + tdy, sidebar_w - 8.0, sy + 24.0 + tdy, 6.0, if tp { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.095 * tht) });
                        self.stroke_rr(8.0, sy + tdy, sidebar_w - 8.0, sy + 24.0 + tdy, 6.0, rgba(1.0, 1.0, 1.0, 0.16 * if tp { 1.0 } else { tht }));
                    }
                    let (r, g, b) = tag.color_rgb();
                    self.fill_rr(18.0, sy + 8.0, 26.0, sy + 16.0, 4.0, rgba(r, g, b, 1.0));
                    self.draw_text(
                        tag.label(),
                        &self.font_small,
                        32.0,
                        sy,
                        sidebar_w - 10.0,
                        sy + 24.0,
                        if active { accent } else { text_main },
                    );
                    self.push_hit(8.0, sy, sidebar_w - 8.0, sy + 24.0, HitTarget::SidebarTag(tag));
                    sy += 25.0;
                }
            }
            if self.sidebar_max_scroll > 0.5 {
                let thumb_h = ((sb_vis_h / (sb_vis_h + self.sidebar_max_scroll)) * sb_vis_h).clamp(24.0, sb_vis_h);
                let frac = sb_scroll / self.sidebar_max_scroll;
                let ty = body_top + frac * (sb_vis_h - thumb_h);
                self.fill_rr(sidebar_w - 6.0, ty, sidebar_w - 2.0, ty + thumb_h, 2.0, rgba(0.75, 0.82, 0.94, 0.42));
            }
            self.pop_clip();
            }

            // 4b. Center File Panes (Single or Q16-P2 Smooth Animated MT Dual Pane)
            let center_l = sidebar_w;
            let center_r = (width - preview_w).max(center_l + 220.0);
            let tab = state.current_tab();
            let dual_t = state.dual_split_anim.value.clamp(0.0, 1.0);
            if tab.dual_pane || dual_t > 0.01 {
                let left_w = ((center_r - center_l) * (1.0 - 0.5 * dual_t)).max(120.0);
                let mid = (center_l + left_w).min(center_r - 2.0);
                self.left_pane_rect = (center_l, body_top, mid - 1.0, body_bottom);
                self.right_pane_rect = (mid + 1.0, body_top, center_r, body_bottom);
                self.max_scroll_left = self.render_pane(
                    state,
                    &tab.left,
                    PaneId::Left,
                    tab.active_pane == PaneId::Left,
                    tab.dual_pane || dual_t > 0.15,
                    center_l,
                    body_top,
                    mid - 1.0,
                    body_bottom,
                );
                self.draw_line(mid, body_top, mid, body_bottom, rgba(1.0, 1.0, 1.0, 0.14 * dual_t.max(0.2)));
                if center_r - (mid + 1.0) > 8.0 {
                    self.max_scroll_right = self.render_pane(
                        state,
                        &tab.right,
                        PaneId::Right,
                        tab.active_pane == PaneId::Right,
                        true,
                        mid + 1.0,
                        body_top,
                        center_r,
                        body_bottom,
                    );
                } else {
                    self.max_scroll_right = 0.0;
                }
            } else {
                self.left_pane_rect = (center_l, body_top, center_r, body_bottom);
                self.right_pane_rect = (0.0, 0.0, 0.0, 0.0);
                self.max_scroll_left = self.render_pane(
                    state,
                    &tab.left,
                    PaneId::Left,
                    true,
                    false,
                    center_l,
                    body_top,
                    center_r,
                    body_bottom,
                );
                self.max_scroll_right = 0.0;
            }

            // 4c. Right Preview Pane (Q16-P2 Smooth Animated Width, strictly clipped)
            if preview_w > 1.0 {
                self.push_clip(center_r, body_top, width, body_bottom);
                self.render_preview_pane(state, center_r, body_top, center_r + 268.0, body_bottom);
                self.pop_clip();
            }

            // 5. Bottom Path Bar + Copy Path Button + Status Bar (height - 46 .. height)
            let foot_t = body_bottom;
            self.fill_rr(0.0, foot_t, width, height, 0.0, rgba(0.072, 0.082, 0.105, 1.0));
            self.draw_line(0.0, foot_t, width, foot_t, border);

            let raw_path_display = active_pane
                .primary_selected
                .as_deref()
                .unwrap_or(&active_pane.current_path);
            let status_copy_w = 84.0;
            let path_avail_w = (width - status_copy_w - 32.0).max(80.0);
            let max_chars = ((path_avail_w / 6.6) as usize).max(20);
            let path_display = middle_ellipsis_path(raw_path_display, max_chars);
            self.draw_text(
                &path_display,
                &self.font_small,
                12.0,
                foot_t + 3.0,
                (width - status_copy_w - 20.0).max(80.0),
                foot_t + 22.0,
                text_dim,
            );
            self.fill_rr(
                width - status_copy_w - 10.0,
                foot_t + 3.0,
                width - 10.0,
                foot_t + 22.0,
                4.0,
                rgba(1.0, 1.0, 1.0, 0.06),
            );
            self.draw_text(
                "⧉ 复制路径",
                &self.font_center,
                width - status_copy_w - 10.0,
                foot_t + 2.0,
                width - 10.0,
                foot_t + 22.0,
                accent,
            );
            self.push_hit(
                width - status_copy_w - 10.0,
                foot_t + 2.0,
                width - 10.0,
                foot_t + 23.0,
                HitTarget::CopyStatusPath,
            );

            let visible_cnt = state.visible_entries(active_pane).len();
            let sel_cnt = active_pane.selected_paths.len();
            let mut status_left = format!("{visible_cnt} 个项目");
            if let Some(tf) = state.tag_filter {
                status_left.push_str(&format!(" · 筛选: {}", tf.label()));
            }
            if sel_cnt > 0 {
                status_left.push_str(&format!(" · 已选择 {sel_cnt} 个项目"));
            }
            if state.indexing_warming_hint {
                status_left.push_str(" · 正在准备快速搜索…");
            }
            // Q16-P1 FL-Studio-style Hint Bar: when hovering interactive controls, float hint text in diagonally
            if !state.hint_text.is_empty() {
                let ml = state.motion_level as u8;
                let rev = shell_core::anim::DiagonalReveal::evaluate(state.hint_anim.value, 0, 1, ml);
                let hint_col = rgba(0.76, 0.87, 0.98, 0.92 * rev.opacity);
                self.draw_text(
                    &state.hint_text,
                    &self.font_small,
                    12.0 + rev.dx,
                    foot_t + 23.0 + rev.dy,
                    width * 0.65,
                    height - 3.0 + rev.dy,
                    hint_col,
                );
            } else {
                self.draw_text(
                    &status_left,
                    &self.font_small,
                    12.0,
                    foot_t + 23.0,
                    width * 0.65,
                    height - 3.0,
                    text_dim,
                );
            }

            if let Some(toast) = &state.toast_message {
                let tp = if shell_core::anim::effective_motion_level() == 0 {
                    1.0
                } else {
                    state.toast_anim.value.clamp(0.0, 1.0)
                };
                let tdy = 10.0 * (1.0 - tp);
                self.draw_text(
                    toast,
                    &self.font_right,
                    width * 0.45,
                    foot_t + 23.0 + tdy,
                    width - 12.0,
                    height - 3.0 + tdy,
                    rgba(accent.r, accent.g, accent.b, accent.a * tp),
                );
            }

            // 5b. Compact in-window Progress Card (only when standalone Transfer Progress Window is not shown)
            if let Some(bp) = &state.batch_progress
                && !bp.show_window
            {
                let cw = 320.0;
                let ch = 68.0;
                let cl = (width - cw - 14.0).max(12.0);
                let ct = (body_bottom - ch - 10.0).max(body_top + 8.0);
                self.fill_rr(cl, ct, cl + cw, ct + ch, 10.0, rgba(0.11, 0.13, 0.17, 0.96));
                self.stroke_rr(cl, ct, cl + cw, ct + ch, 10.0, rgba(0.36, 0.71, 0.99, 0.45));
                let size_txt = if bp.total_bytes > 0 {
                    format!("{} / {}", format_bytes_adaptive(bp.bytes), format_bytes_adaptive(bp.total_bytes))
                } else {
                    format_bytes_adaptive(bp.bytes)
                };
                let speed_txt = if bp.speed_bps > 0 && !bp.finished {
                    format!(" · {}/s", format_bytes_adaptive(bp.speed_bps))
                } else {
                    String::new()
                };
                let sub = if bp.finished {
                    format!("已完成 · {}/{} 项 ({size_txt})", bp.done, bp.total.max(1))
                } else {
                    format!("{}/{} 项 · {size_txt}{speed_txt}", bp.done, bp.total.max(1))
                };
                self.draw_text(&bp.title, &self.font_ui_bold, cl + 12.0, ct + 6.0, cl + cw - 12.0, ct + 26.0, text_main);
                self.draw_text(&sub, &self.font_small, cl + 12.0, ct + 25.0, cl + cw - 12.0, ct + 43.0, text_dim);
                let ratio = if bp.finished {
                    1.0
                } else if bp.total_bytes > 0 {
                    (bp.bytes as f64 / bp.total_bytes as f64).clamp(0.02, 1.0) as f32
                } else if bp.total > 0 {
                    (bp.done as f32 / bp.total as f32).clamp(0.04, 1.0)
                } else {
                    0.05
                };
                let bar_l = cl + 12.0;
                let bar_r = cl + cw - 12.0;
                self.fill_rr(bar_l, ct + 50.0, bar_r, ct + 56.0, 3.0, rgba(1.0, 1.0, 1.0, 0.10));
                self.fill_rr(bar_l, ct + 50.0, bar_l + (bar_r - bar_l) * ratio, ct + 56.0, 3.0, accent);
            }

            // 6. Active Popups / Modals (drawn last, top z-order)
            self.render_popups(state, width, height);

            // 7. Drag & Drop Floating Badge is now rendered on the global topmost click-through overlay window
            if false && state.drag_visual.is_some() && let Some(drag) = &state.drag_visual {
                let verb = if drag.is_copy { "复制" } else { "移动" };
                let lbl = match &drag.target_label {
                    Some(t) => format!("{verb} {} 项 → {t}", drag.sources.len()),
                    None => format!("{verb} {} 项", drag.sources.len()),
                };
                let bw = 186.0;
                let bh = 28.0;
                let bx = (drag.cur_x + 14.0).min(width - bw - 8.0).max(8.0);
                let by = (drag.cur_y + 14.0).min(height - bh - 8.0).max(8.0);
                self.fill_rr(bx, by, bx + bw, by + bh, 7.0, rgba(0.11, 0.14, 0.20, 0.95));
                self.stroke_rr(bx, by, bx + bw, by + bh, 7.0, accent);
                self.draw_text(&lbl, &self.font_center, bx + 6.0, by, bx + bw - 6.0, by + bh, text_main);
            }

            unsafe {
                if let Err(e) = self.target.EndDraw(None, None) {
                    if super::is_d2d_target_lost_hr(e.code().0 as u32) {
                        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            ..Default::default()
                        };
                        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                            hwnd: self.hwnd,
                            pixelSize: D2D_SIZE_U {
                                width: (width.round() as u32).max(1),
                                height: (height.round() as u32).max(1),
                            },
                            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                        };
                        if let Ok(new_rt) = self._d2d_factory.CreateHwndRenderTarget(&rt_props, &hwnd_props) {
                            new_rt.SetDpi(96.0, 96.0);
                            self.target = new_rt;
                            self.cached_preview_bmp = None;
                            self.cached_preview_sig = (0, 0, 0, 0);
                            self.icon_cache.clear();
                        }
                    }
                }
            }
        }

        #[allow(clippy::too_many_arguments)]
        fn render_pane(
            &mut self,
            state: &LumaFilesState,
            pane: &PaneState,
            pane_id: PaneId,
            is_active: bool,
            dual: bool,
            l: f32,
            t: f32,
            r: f32,
            b: f32,
        ) -> f32 {
            let text_main = rgba(0.93, 0.95, 0.99, 1.0);
            let text_dim = rgba(0.60, 0.65, 0.74, 1.0);
            let accent = rgba(0.36, 0.71, 0.99, 1.0);
            let border = rgba(1.0, 1.0, 1.0, 0.08);
            let pane_w = (r - l).max(120.0);

            // Strict pane viewport clip so nothing EVER overflows into command bar, other pane, or preview!
            self.push_clip(l, t, r, b);

            let mut cur_y = t;
            if dual {
                let bar_bg = if is_active {
                    rgba(0.36, 0.71, 0.99, 0.14)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.03)
                };
                self.fill_rr(l, cur_y, r, cur_y + 30.0, 0.0, bar_bg);
                let label = format!(
                    "{} · {}",
                    if pane_id == PaneId::Left { "左栏" } else { "右栏" },
                    pane.display_title()
                );
                self.draw_text(
                    &label,
                    &self.font_ui_bold,
                    l + 10.0,
                    cur_y,
                    r - 110.0,
                    cur_y + 30.0,
                    if is_active { accent } else { text_dim },
                );
                self.push_hit(l, cur_y, r - 110.0, cur_y + 30.0, HitTarget::PaneBar(pane_id));
                let mut drx = r - 6.0;
                let mv_lbl = if pane_id == PaneId::Left { "移动→" } else { "←移动" };
                self.fill_rr(drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.07));
                self.draw_text(mv_lbl, &self.font_center, drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, text_main);
                self.push_hit(drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, HitTarget::PaneMoveToOther(pane_id));
                drx -= 54.0;

                let cp_lbl = if pane_id == PaneId::Left { "复制→" } else { "←复制" };
                self.fill_rr(drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.07));
                self.draw_text(cp_lbl, &self.font_center, drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, text_main);
                self.push_hit(drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, HitTarget::PaneCopyToOther(pane_id));
                drx -= 54.0;

                if pane_id == PaneId::Left {
                    self.fill_rr(drx - 46.0, cur_y + 4.0, drx, cur_y + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.06));
                    self.draw_text("⇄ 交换", &self.font_center, drx - 46.0, cur_y + 4.0, drx, cur_y + 26.0, accent);
                    self.push_hit(drx - 46.0, cur_y + 4.0, drx, cur_y + 26.0, HitTarget::PaneSwap);
                } else {
                    self.fill_rr(drx - 46.0, cur_y + 4.0, drx, cur_y + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.06));
                    self.draw_text("≡ 同步", &self.font_center, drx - 46.0, cur_y + 4.0, drx, cur_y + 26.0, accent);
                    self.push_hit(drx - 46.0, cur_y + 4.0, drx, cur_y + 26.0, HitTarget::PaneSync);
                    drx -= 50.0;
                    self.fill_rr(drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.06));
                    self.draw_text("≠ 差异", &self.font_center, drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, text_main);
                    self.push_hit(drx - 50.0, cur_y + 4.0, drx, cur_y + 26.0, HitTarget::PaneSelectDiff(pane_id));
                }
                cur_y += 30.0;
            }

            if pane.loading {
                self.fill_rr(r - 134.0, cur_y + 4.0, r - 12.0, cur_y + 24.0, 10.0, rgba(0.36, 0.71, 0.99, 0.22));
                self.draw_text("正在加载目录…", &self.font_center, r - 134.0, cur_y + 4.0, r - 12.0, cur_y + 24.0, accent);
            }
            // Error state (wrapped cleanly so nothing clips horizontally!)
            if let Some(err) = &pane.error_message {
                self.fill_rr(l + 16.0, cur_y + 18.0, r - 16.0, cur_y + 88.0, 8.0, rgba(0.95, 0.35, 0.40, 0.14));
                self.stroke_rr(l + 16.0, cur_y + 18.0, r - 16.0, cur_y + 88.0, 8.0, rgba(0.95, 0.35, 0.40, 0.35));
                self.draw_text(
                    err,
                    &self.font_small_wrap,
                    l + 28.0,
                    cur_y + 28.0,
                    r - 28.0,
                    cur_y + 80.0,
                    rgba(0.99, 0.70, 0.72, 1.0),
                );
                self.pop_clip();
                return 0.0;
            }

            // Compute responsive Details column widths (NO gear button — pure right-click!)
            let sb_gutter = 16.0;
            let (
                show_mod,
                show_created,
                show_type,
                show_ext,
                show_size,
                show_tag,
                name_w,
                col_mod_w,
                col_created_w,
                col_type_w,
                col_ext_w,
                col_size_w,
                col_tag_w,
            ) = super::compute_details_column_widths_with_prefs(
                pane_w,
                sb_gutter,
                state.visible_cols.modified,
                state.visible_cols.created,
                state.visible_cols.file_type,
                state.visible_cols.extension,
                state.visible_cols.size,
                state.visible_cols.tag,
                &state.col_widths,
            );

            if state.view_style == ViewStyle::Details {
                let hdr_h = 28.0;
                self.fill_rr(l, cur_y, r, cur_y + hdr_h, 0.0, rgba(1.0, 1.0, 1.0, 0.03));
                self.draw_line(l, cur_y + hdr_h - 0.5, r, cur_y + hdr_h - 0.5, border);
                let arrow = |f: SortField| -> &'static str {
                    if state.sort_field == f {
                        if state.sort_asc { " ▴" } else { " ▾" }
                    } else {
                        ""
                    }
                };
                let (hx, hy) = if matches!(state.active_popup, ActivePopup::None) { state.hover_pos } else { (-9999.0, -9999.0) };
                let mut dividers: Vec<(f32, DetailsColKind, f32)> = Vec::new();
                let draw_col_bg = |this: &Self, cl: f32, cr: f32| -> f32 {
                    let (cht, cp) = this.btn_hover_t(state, cl, cur_y, cr, cur_y + hdr_h);
                    if cht > 0.01 || cp {
                        this.fill_rr(cl + 1.0, cur_y + 1.0, cr - 1.0, cur_y + hdr_h - 1.0, 4.0, if cp { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(1.0, 1.0, 1.0, 0.10 * cht) });
                        this.stroke_rr(cl + 1.0, cur_y + 1.0, cr - 1.0, cur_y + hdr_h - 1.0, 4.0, rgba(1.0, 1.0, 1.0, 0.16 * if cp { 1.0 } else { cht }));
                    }
                    if cp { 1.0 } else { 0.0 }
                };
                let mut col_x = l;
                let name_r = (col_x + name_w).min(r - sb_gutter);
                let ndy = draw_col_bg(self, col_x, name_r);
                self.draw_text(
                    &format!("名称{}", arrow(SortField::Name)),
                    &self.font_small,
                    col_x + 12.0,
                    cur_y + ndy,
                    name_r - 4.0,
                    cur_y + hdr_h + ndy,
                    text_dim,
                );
                self.push_hit(col_x, cur_y, name_r, cur_y + hdr_h, HitTarget::ColHeader(SortField::Name));
                dividers.push((name_r, DetailsColKind::Name, name_w));
                col_x = name_r;

                if show_mod {
                    let _ = draw_col_bg(self, col_x, col_x + col_mod_w);
                    self.draw_text(
                        &format!("修改日期{}", arrow(SortField::Modified)),
                        &self.font_small,
                        col_x + 8.0,
                        cur_y,
                        col_x + col_mod_w - 4.0,
                        cur_y + hdr_h,
                        text_dim,
                    );
                    self.push_hit(col_x, cur_y, col_x + col_mod_w, cur_y + hdr_h, HitTarget::ColHeader(SortField::Modified));
                    col_x += col_mod_w;
                    dividers.push((col_x, DetailsColKind::Modified, col_mod_w));
                }
                if show_created {
                    let _ = draw_col_bg(self, col_x, col_x + col_created_w);
                    self.draw_text("创建时间", &self.font_small, col_x + 8.0, cur_y, col_x + col_created_w - 4.0, cur_y + hdr_h, text_dim);
                    self.push_hit(col_x, cur_y, col_x + col_created_w, cur_y + hdr_h, HitTarget::ColHeader(SortField::Modified));
                    col_x += col_created_w;
                    dividers.push((col_x, DetailsColKind::Created, col_created_w));
                }
                if show_type {
                    let _ = draw_col_bg(self, col_x, col_x + col_type_w);
                    self.draw_text(
                        &format!("类型{}", arrow(SortField::FileType)),
                        &self.font_small,
                        col_x + 8.0,
                        cur_y,
                        col_x + col_type_w - 4.0,
                        cur_y + hdr_h,
                        text_dim,
                    );
                    self.push_hit(col_x, cur_y, col_x + col_type_w, cur_y + hdr_h, HitTarget::ColHeader(SortField::FileType));
                    col_x += col_type_w;
                    dividers.push((col_x, DetailsColKind::FileType, col_type_w));
                }
                if show_ext {
                    let _ = draw_col_bg(self, col_x, col_x + col_ext_w);
                    self.draw_text("扩展名", &self.font_small, col_x + 8.0, cur_y, col_x + col_ext_w - 4.0, cur_y + hdr_h, text_dim);
                    self.push_hit(col_x, cur_y, col_x + col_ext_w, cur_y + hdr_h, HitTarget::ColHeader(SortField::FileType));
                    col_x += col_ext_w;
                    dividers.push((col_x, DetailsColKind::Extension, col_ext_w));
                }
                if show_size {
                    let _ = draw_col_bg(self, col_x, col_x + col_size_w);
                    self.draw_text(
                        &format!("大小{}", arrow(SortField::Size)),
                        &self.font_right,
                        col_x + 4.0,
                        cur_y,
                        col_x + col_size_w - 8.0,
                        cur_y + hdr_h,
                        text_dim,
                    );
                    self.push_hit(col_x, cur_y, col_x + col_size_w, cur_y + hdr_h, HitTarget::ColHeader(SortField::Size));
                    col_x += col_size_w;
                    dividers.push((col_x, DetailsColKind::Size, col_size_w));
                }
                if show_tag {
                    let tag_r = (col_x + col_tag_w).min(r - sb_gutter);
                    let _ = draw_col_bg(self, col_x, tag_r);
                    self.draw_text(
                        &format!("标记{}", arrow(SortField::Tag)),
                        &self.font_small,
                        col_x + 8.0,
                        cur_y,
                        tag_r,
                        cur_y + hdr_h,
                        text_dim,
                    );
                    self.push_hit(col_x, cur_y, tag_r, cur_y + hdr_h, HitTarget::ColHeader(SortField::Tag));
                    dividers.push((tag_r, DetailsColKind::Tag, col_tag_w));
                }
                // Draw column dividers & push 9px resize hit zones AFTER ColHeader so divider wins hit-test
                for (edge_x, col_kind, start_w) in dividers {
                    let hovered_div = hy >= cur_y && hy <= cur_y + hdr_h && (hx - edge_x).abs() <= 4.5;
                    let div_col = if hovered_div { accent } else { border };
                    self.draw_line(edge_x, cur_y + 4.0, edge_x, cur_y + hdr_h - 4.0, div_col);
                    self.push_hit(
                        edge_x - 4.5,
                        cur_y,
                        edge_x + 4.5,
                        cur_y + hdr_h,
                        HitTarget::ColDivider { col: col_kind, start_w },
                    );
                }
                cur_y += hdr_h;
            }

            // Register PaneBlank hit region underneath rows so right-clicking empty space works!
            let list_top = cur_y;
            let list_h = (b - list_top).max(40.0);
            self.push_hit(l, list_top, r, b, HitTarget::PaneBlank(pane_id));

            // Clip file items strictly inside (l, list_top, r, b) so scrolling NEVER bleeds into header/command bar!
            self.push_clip(l, list_top, r, b);
            // Q16-P2/r137 P0 #3: True two-layout View Cross-Fade (old prev_view_style 1.0->0.0 + new view_style 0.15->1.0)
            let eff_ml_pane = shell_core::anim::effective_motion_level().min(state.motion_level as u8);
            let old_vs_opt = if state.view_switch_anim.active && eff_ml_pane > 0 && pane.current_path != "shell:ThisPc" {
                state.prev_view_style.filter(|&ov| ov != state.view_style)
            } else {
                None
            };
            let (nav_tx, nav_sc, nav_a) = if is_active { state.nav_axis_anim.eval() } else { (0.0, 1.0, 1.0) };
            let (view_tx, view_sc, view_a) = state.view_switch_anim.eval();
            let mut final_max_scroll = 0.0f32;
            let pass_styles: [Option<(ViewStyle, bool)>; 2] = [
                old_vs_opt.map(|ov| (ov, true)),
                Some((state.view_style, false)),
            ];
            for pass in pass_styles.into_iter().flatten() {
                let (render_vs, is_ghost_pass) = pass;
                let hits_len_before_ghost = if is_ghost_pass { self.hits.len() } else { 0 };
                let (pane_tx, pane_sc, pane_alpha) = if is_ghost_pass {
                    let ghost_a = (1.0 - state.view_switch_anim.progress).clamp(0.0, 1.0);
                    let ghost_sc = 1.0 - 0.02 * state.view_switch_anim.progress.clamp(0.0, 1.0);
                    (0.0, ghost_sc, ghost_a)
                } else {
                    (nav_tx + view_tx, nav_sc * view_sc, (nav_a * view_a).clamp(0.0, 1.0))
                };
                if is_ghost_pass && pane_alpha <= 0.01 {
                    continue;
                }
                let pane_anim_xform = pane_tx.abs() > 0.05 || (pane_sc - 1.0).abs() > 0.001;
                let pane_anim_layer = pane_alpha < 0.995;
                let mut saved_pane_mat = Default::default();
                if pane_anim_xform || pane_anim_layer {
                    unsafe { self.target.GetTransform(&mut saved_pane_mat); }
                }
                if pane_anim_xform {
                    let pcx = (l + r) * 0.5;
                    let pcy = (list_top + b) * 0.5;
                    let mut mat = saved_pane_mat;
                    mat.M11 = pane_sc;
                    mat.M12 = 0.0;
                    mat.M21 = 0.0;
                    mat.M22 = pane_sc;
                    mat.M31 = pcx * (1.0 - pane_sc) + pane_tx;
                    mat.M32 = pcy * (1.0 - pane_sc);
                    unsafe { self.target.SetTransform(&mat); }
                }
                let _pane_layer_guard = if pane_anim_layer {
                    unsafe {
                        if let Ok(layer) = self.target.CreateLayer(None) {
                            let params = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                                contentBounds: D2D_RECT_F { left: l, top: list_top, right: r, bottom: b },
                                geometricMask: std::mem::ManuallyDrop::new(None),
                                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                maskTransform: saved_pane_mat,
                                opacity: pane_alpha,
                                opacityBrush: std::mem::ManuallyDrop::new(None),
                                layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                            };
                            self.target.PushLayer(&params, &layer);
                            Some(layer)
                        } else {
                            None
                        }
                    }
                } else {
                    None
                };

            let visible = state.visible_entries(pane);
            let total_items = visible.len();
            let now_epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            enum DetailsDisplayItem<'a> {
                GroupHeader { label: String, count: usize, collapsed: bool },
                Row(usize, &'a crate::state::FileRow),
            }
            let effective_gb = if render_vs == ViewStyle::Details && pane.current_path != "shell:ThisPc" {
                state.effective_group_by(pane)
            } else {
                GroupByField::None
            };
            let details_items: Vec<DetailsDisplayItem<'_>> =
                if matches!(render_vs, ViewStyle::Details | ViewStyle::List | ViewStyle::Content)
                    && pane.current_path != "shell:ThisPc"
                {
                    if effective_gb != GroupByField::None {
                        let mut out = Vec::new();
                        for (lbl, rows_in_grp) in state.grouped_visible_entries(pane, now_epoch) {
                            let collapsed = state.collapsed_groups.contains(&lbl);
                            let count = rows_in_grp.len();
                            out.push(DetailsDisplayItem::GroupHeader { label: lbl, count, collapsed });
                            if !collapsed {
                                for (oi, r) in rows_in_grp {
                                    out.push(DetailsDisplayItem::Row(oi, r));
                                }
                            }
                        }
                        out
                    } else {
                        visible.iter().map(|&(oi, r)| DetailsDisplayItem::Row(oi, r)).collect()
                    }
                } else {
                    Vec::new()
                };

            // Compute exact content_h & max_scroll for the active ViewStyle
            let content_h = match render_vs {
                ViewStyle::Details | ViewStyle::List | ViewStyle::Content => {
                    let row_h = if render_vs == ViewStyle::Content {
                        44.0
                    } else if state.compact_rows {
                        28.0
                    } else {
                        34.0
                    };
                    if details_items.is_empty() {
                        (total_items as f32) * row_h + 10.0
                    } else {
                        details_items
                            .iter()
                            .map(|it| match it {
                                DetailsDisplayItem::GroupHeader { .. } => 28.0,
                                DetailsDisplayItem::Row(_, _) => row_h,
                            })
                            .sum::<f32>()
                            + 12.0
                    }
                }
                _ => {
                    let (cell_w, cell_h) = match render_vs {
                        ViewStyle::ExtraLargeIcons => (136.0, 124.0),
                        ViewStyle::LargeIcons => (108.0, 98.0),
                        ViewStyle::MediumIcons => (92.0, 82.0),
                        ViewStyle::SmallIcons => (150.0, 30.0),
                        ViewStyle::Tiles => (196.0, 56.0),
                        ViewStyle::Columns => (206.0, 28.0),
                        _ => (108.0, 96.0),
                    };
                    let cols = ((pane_w - 20.0) / cell_w).floor().max(1.0) as usize;
                    let rows_cnt = (total_items + cols - 1) / cols;
                    (rows_cnt as f32) * cell_h + 16.0
                }
            };
            let max_scroll = (content_h - list_h).max(0.0);
            let scroll = pane.scroll_y.clamp(0.0, max_scroll);

            let overscroll_y = if pane_id == PaneId::Left {
                state.overscroll_left.offset_dip
            } else {
                state.overscroll_right.offset_dip
            };
            if total_items == 0 && pane.loading {
                // Q16-P3: Soft loading skeleton rows (static when OS animations off, subtle pulse when Full)
                let sk_base = list_top + 10.0;
                for si in 0..6usize {
                    let sy = sk_base + (si as f32) * 32.0;
                    if sy + 24.0 > b {
                        break;
                    }
                    let pulse = if shell_core::anim::effective_motion_level() == 0 {
                        0.06
                    } else {
                        0.045 + 0.040 * (0.5 + 0.5 * (state.skeleton_phase + (si as f32) * 0.5).sin())
                    };
                    let sk_c = rgba(0.75, 0.82, 0.94, pulse);
                    self.fill_rr(l + 12.0, sy + 4.0, l + 28.0, sy + 20.0, 4.0, sk_c);
                    let w_name = (160.0 + ((si * 47) % 110) as f32).min((r - l - 120.0).max(60.0));
                    self.fill_rr(l + 36.0, sy + 6.0, l + 36.0 + w_name, sy + 18.0, 4.0, sk_c);
                    if r - l > 340.0 {
                        self.fill_rr(r - 92.0, sy + 6.0, r - 24.0, sy + 18.0, 4.0, sk_c);
                    }
                }
            } else if total_items == 0 {
                let empty_msg = if state.indexing_warming_hint && !state.search_input.text.trim().is_empty() {
                    "正在建立索引，请稍候…"
                } else if pane.loading {
                    "正在加载…"
                } else if !state.search_input.text.trim().is_empty() {
                    "没有找到匹配的项目"
                } else if state.tag_filter.is_some() {
                    "当前目录下没有匹配该标记的项目"
                } else if pane.current_path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                    "回收站为空"
                } else if pane.current_path.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
                    "网络发现和文件共享已关闭，或当前局域网内未发现其他计算机"
                } else if pane.current_path.eq_ignore_ascii_case("shell:Wsl") {
                    "未检测到已安装的 WSL Linux 发行版"
                } else {
                    "此文件夹为空"
                };
                self.draw_text(empty_msg, &self.font_center, l, list_top + 32.0, r, list_top + 64.0, text_dim);
            } else if pane.current_path == "shell:ThisPc" {
                // Native Windows 11 "设备和驱动器" horizontal drive cards with real drive icons + capacity bars!
                let hdr_y = list_top + 8.0 - scroll;
                self.draw_text(
                    &format!("▾ 设备和驱动器 ({})", visible.len()),
                    &self.font_ui_bold,
                    l + 14.0,
                    hdr_y,
                    r - 16.0,
                    hdr_y + 24.0,
                    text_main,
                );
                let card_w = 256.0f32;
                let card_h = 74.0f32;
                let gap = 12.0f32;
                let avail_w = (r - l - 28.0 - sb_gutter).max(card_w);
                let cols = ((avail_w + gap) / (card_w + gap)).floor().max(1.0) as usize;
                for (vis_idx, (orig_idx, row)) in visible.iter().enumerate() {
                    let col = vis_idx % cols;
                    let r_i = vis_idx / cols;
                    let card_p = state.this_pc_cards_anim.value.clamp(0.0, 1.0);
                    let stagger = ((vis_idx.min(8) as f32) * 0.06).min(0.36);
                    let local_e = if shell_core::anim::effective_motion_level() == 0 || !state.this_pc_cards_anim.active {
                        1.0
                    } else {
                        shell_core::anim::ease_out_cubic(((card_p - stagger) / (1.0 - stagger).max(0.1)).clamp(0.0, 1.0))
                    };
                    let cx = l + 14.0 + (col as f32) * (card_w + gap);
                    let base_cy = hdr_y + 32.0 + (r_i as f32) * (card_h + gap) + 12.0 * (1.0 - local_e);
                    if base_cy + card_h < list_top || base_cy > b {
                        continue;
                    }
                    let path_str = row.full_path.to_string_lossy();
                    let sel = pane.selected_paths.contains(path_str.as_ref());
                    if is_active && !is_ghost_pass && pane.primary_selected.as_deref() == Some(path_str.as_ref()) {
                        self.primary_icon_center = Some((cx + 32.0, base_cy + 37.0));
                    }
                    let (cht, cp) = self.btn_hover_t(state, cx, base_cy, cx + card_w, base_cy + card_h);
                    let cy = base_cy + if cp { 1.0 } else { 0.0 };
                    let card_bg = if sel {
                        rgba(0.36, 0.71, 0.99, (if cp { 0.30 } else { 0.22 + 0.06 * cht }) * local_e)
                    } else if cp {
                        rgba(1.0, 1.0, 1.0, 0.025 * local_e)
                    } else {
                        rgba(1.0, 1.0, 1.0, (0.04 + 0.06 * cht) * local_e)
                    };
                    self.fill_rr(cx, cy, cx + card_w, cy + card_h, 8.0, card_bg);
                    if sel {
                        self.stroke_rr(cx, cy, cx + card_w, cy + card_h, 8.0, rgba(0.36, 0.71, 0.99, local_e));
                    } else if cht > 0.01 || cp {
                        self.stroke_rr(cx, cy, cx + card_w, cy + card_h, 8.0, rgba(1.0, 1.0, 1.0, 0.20 * if cp { 1.0 } else { cht } * local_e));
                    }
                    // Left: real system drive icon (Google Drive / C: Windows badge / local disk)
                    if let Some(dbmp) = self.get_drive_native_icon_bitmap(&row.id, true) {
                        let dst = rect_f(cx + 12.0, cy + 17.0, cx + 52.0, cy + 57.0);
                        unsafe {
                            self.target.DrawBitmap(&dbmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                        }
                    } else {
                        self.draw_luma_drive_icon(cx + 12.0, cy + 17.0, 40.0);
                    }
                    // Right top: Volume label + drive letter
                    self.draw_text(&row.name, &self.font_ui, cx + 62.0, cy + 8.0, cx + card_w - 10.0, cy + 28.0, text_main);
                    // Right middle: Real capacity bar (turns red >= 90%)
                    let bar_l = cx + 62.0;
                    let bar_r = cx + card_w - 14.0;
                    let bar_t = cy + 32.0;
                    let bar_b = cy + 44.0;
                    self.fill_rr(bar_l, bar_t, bar_r, bar_b, 3.0, rgba(1.0, 1.0, 1.0, 0.14));
                    let ratio = row.drive_used_ratio.unwrap_or(0.0).clamp(0.0, 1.0);
                    if ratio > 0.005 {
                        let fill_r = bar_l + (bar_r - bar_l) * ratio;
                        let bar_col = if ratio >= 0.90 {
                            rgba(0.92, 0.28, 0.28, 0.95)
                        } else {
                            rgba(0.18, 0.56, 0.92, 0.95)
                        };
                        self.fill_rr(bar_l, bar_t, fill_r.max(bar_l + 4.0), bar_b, 3.0, bar_col);
                    }
                    // Right bottom: "74.0 GB 可用，共 399 GB"
                    self.draw_text(&row.size_display, &self.font_small, cx + 62.0, cy + 48.0, cx + card_w - 10.0, cy + 68.0, text_dim);
                    self.push_hit(cx, base_cy, cx + card_w, base_cy + card_h, HitTarget::FileRow { pane: pane_id, idx: *orig_idx });
                }
            } else {
                match render_vs {
                    ViewStyle::Details | ViewStyle::List | ViewStyle::Content => {
                        let row_h = if render_vs == ViewStyle::Content {
                            44.0
                        } else if state.compact_rows {
                            28.0
                        } else {
                            34.0
                        };
                        let (hx, hy) = if matches!(state.active_popup, ActivePopup::None) { state.hover_pos } else { (-9999.0, -9999.0) };
                        let mut cur_y = list_top + 2.0 - scroll + overscroll_y;
                        for item in &details_items {
                            let (orig_idx, row) = match item {
                                DetailsDisplayItem::GroupHeader { label, count, collapsed } => {
                                    let gh = 28.0f32;
                                    if cur_y + gh >= list_top && cur_y <= b {
                                        let hovered_grp = hx >= l + 4.0
                                            && hx <= r - sb_gutter
                                            && hy >= cur_y
                                            && hy <= cur_y + gh;
                                        if hovered_grp {
                                            self.fill_rr(
                                                l + 4.0,
                                                cur_y + 1.0,
                                                r - sb_gutter,
                                                cur_y + gh - 2.0,
                                                5.0,
                                                rgba(1.0, 1.0, 1.0, 0.05),
                                            );
                                        }
                                        let chevron = if *collapsed { "▸" } else { "▾" };
                                        self.draw_text(
                                            &format!("{chevron} {label} ({count})"),
                                            &self.font_ui_bold,
                                            l + 10.0,
                                            cur_y + 2.0,
                                            r - sb_gutter - 10.0,
                                            cur_y + gh - 2.0,
                                            accent,
                                        );
                                        self.draw_line(
                                            l + 10.0,
                                            cur_y + gh - 1.0,
                                            r - sb_gutter - 10.0,
                                            cur_y + gh - 1.0,
                                            border,
                                        );
                                        self.push_hit(
                                            l + 4.0,
                                            cur_y,
                                            r - sb_gutter,
                                            cur_y + gh,
                                            HitTarget::GroupHeaderToggle(label.clone()),
                                        );
                                    }
                                    cur_y += gh;
                                    continue;
                                }
                                DetailsDisplayItem::Row(oi, r) => (oi, r),
                            };
                            let target_y = cur_y;
                            cur_y += row_h;
                            let path_str = row.full_path.to_string_lossy();
                            let y = if state.reorder_anim.active && shell_core::anim::effective_motion_level() > 0 {
                                let p_re = state.reorder_anim.value.clamp(0.0, 1.0);
                                let prev_rel = state
                                    .row_prev_y
                                    .get(path_str.as_ref())
                                    .map(|&py| list_top + 2.0 - scroll + py)
                                    .unwrap_or(target_y + 14.0);
                                prev_rel + (target_y - prev_rel) * p_re
                            } else {
                                target_y
                            };
                            if y + row_h < list_top || y > b {
                                continue;
                            }
                            let sel = pane.selected_paths.contains(path_str.as_ref());
                            let row_hovered = hx >= l + 4.0
                                && hx <= r - sb_gutter
                                && hy >= y
                                && hy <= y + row_h;
                            let row_pressed = row_hovered && state.pressed_pos.is_some();
                            let row_dy = if row_pressed { 1.0 } else { 0.0 };
                            let is_primary = pane.primary_selected.as_deref() == Some(path_str.as_ref());
                            if sel {
                                self.fill_rr(l + 4.0, y + 1.0 + row_dy, r - sb_gutter, y + row_h - 1.0 + row_dy, 5.0, rgba(0.36, 0.71, 0.99, if row_pressed { 0.30 } else { 0.22 }));
                                self.stroke_rr(l + 4.0, y + 1.0 + row_dy, r - sb_gutter, y + row_h - 1.0 + row_dy, 5.0, rgba(0.55, 0.82, 1.0, 0.36));
                            } else if row_hovered {
                                self.fill_rr(l + 4.0, y + 1.0 + row_dy, r - sb_gutter, y + row_h - 1.0 + row_dy, 5.0, if row_pressed { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(0.36, 0.71, 0.99, 0.10) });
                                self.stroke_rr(l + 4.0, y + 1.0 + row_dy, r - sb_gutter, y + row_h - 1.0 + row_dy, 5.0, rgba(1.0, 1.0, 1.0, 0.16));
                            }
                            if is_primary && is_active {
                                self.draw_focus_ring(l + 4.0, y + 1.0, r - sb_gutter, y + row_h - 1.0, 5.0);
                            }
                            let is_renaming = state.input_focus == InputFocus::InlineRename
                                && state.rename_target_path.as_ref() == Some(&row.full_path);
                            let name_r = if render_vs == ViewStyle::Details {
                                (l + name_w).min(r - sb_gutter)
                            } else {
                                r - sb_gutter - 8.0
                            };
                            let mut text_x = l + 10.0;
                            if state.show_checkboxes {
                                let chk = if sel { "☑" } else { "☐" };
                                self.draw_text(chk, &self.font_center, text_x, y, text_x + 16.0, y + row_h, if sel { accent } else { text_dim });
                                text_x += 20.0;
                            }
                            if is_active && !is_ghost_pass && is_primary {
                                self.primary_icon_center = Some((text_x + 8.0, y + row_h * 0.5));
                            }
                            let fp_str = row.full_path.to_string_lossy();
                            let is_drive_row = fp_str.len() == 3 && fp_str.ends_with(":\\");
                            if is_drive_row {
                                let iy = y + (row_h - 16.0) * 0.5;
                                if let Some(dbmp) = self.get_drive_native_icon_bitmap(&fp_str, false) {
                                    let dst = rect_f(text_x, iy, text_x + 16.0, iy + 16.0);
                                    unsafe {
                                        self.target.DrawBitmap(&dbmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                                    }
                                } else {
                                    self.draw_luma_drive_icon(text_x, iy, 16.0);
                                }
                                text_x += 22.0;
                            } else if let Some((icon_bmp, icon_a)) = self.get_shell_icon_bitmap_with_alpha(&row.full_path, &row.name, row.is_dir, false) {
                                let iy = y + (row_h - 16.0) * 0.5;
                                let dst = rect_f(text_x, iy, text_x + 16.0, iy + 16.0);
                                unsafe {
                                    self.target.DrawBitmap(&icon_bmp, Some(&dst), icon_a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                                }
                                text_x += 22.0;
                            } else {
                                let iy = y + (row_h - 16.0) * 0.5;
                                if row.is_dir {
                                    self.draw_luma_folder_icon(text_x, iy, 16.0);
                                } else {
                                    self.draw_luma_file_icon(text_x, iy, 16.0);
                                }
                                text_x += 22.0;
                            }
                            let mut rename_rect: Option<(f32, f32)> = None;
                            if is_renaming {
                                let rx1 = (text_x - 3.0).max(l + 2.0);
                                let rx2 = (name_r - 4.0).max(rx1 + 80.0);
                                self.fill_rr(rx1, y + 2.0, rx2, y + row_h - 2.0, 5.0, rgba(0.08, 0.10, 0.14, 0.98));
                                self.stroke_rr(rx1, y + 2.0, rx2, y + row_h - 2.0, 5.0, accent);
                                self.rename_text_left = rx1 + 5.0;
                                self.draw_text_input(&state.rename_input, rx1 + 5.0, y, rx2 - 5.0, y + row_h, text_main, accent);
                                rename_rect = Some((rx1, rx2));
                            } else {
                                let real_disp = state.format_display_name(row);
                                if let Some(alias) = state.effective_alias(&row.full_path)
                                    && alias != real_disp
                                {
                                    self.draw_text(&alias, &self.font_ui, text_x, y, name_r - 4.0, y + row_h, text_main);
                                    let aw = self.measure_text_width(&alias, &self.font_ui);
                                    let real_x = text_x + aw + 6.0;
                                    if real_x + 12.0 < name_r - 4.0 {
                                        self.draw_text(
                                            real_disp,
                                            &self.font_ui_italic,
                                            real_x,
                                            y,
                                            name_r - 4.0,
                                            y + row_h,
                                            rgba(0.52, 0.56, 0.64, 0.85),
                                        );
                                    }
                                } else {
                                    self.draw_text(real_disp, &self.font_ui, text_x, y, name_r - 4.0, y + row_h, text_main);
                                }
                            }

                            if render_vs == ViewStyle::Details {
                                let mut col_x = name_r;
                                if show_mod {
                                    self.draw_text(&row.modified_display, &self.font_small, col_x + 8.0, y, col_x + col_mod_w - 4.0, y + row_h, text_dim);
                                    col_x += col_mod_w;
                                }
                                if show_created {
                                    let cd = if row.created_display.is_empty() { "—" } else { &row.created_display };
                                    self.draw_text(cd, &self.font_small, col_x + 8.0, y, col_x + col_created_w - 4.0, y + row_h, text_dim);
                                    col_x += col_created_w;
                                }
                                if show_type {
                                    self.draw_text(&row.file_type, &self.font_small, col_x + 8.0, y, col_x + col_type_w - 4.0, y + row_h, text_dim);
                                    col_x += col_type_w;
                                }
                                if show_ext {
                                    let ext_s = if row.is_dir {
                                        "—".to_string()
                                    } else {
                                        row.full_path.extension().and_then(|e| e.to_str()).map(|e| format!(".{e}")).unwrap_or_else(|| "—".to_string())
                                    };
                                    self.draw_text(&ext_s, &self.font_small, col_x + 8.0, y, col_x + col_ext_w - 4.0, y + row_h, text_dim);
                                    col_x += col_ext_w;
                                }
                                if show_size {
                                    self.draw_text(&row.size_display, &self.font_right, col_x + 4.0, y, col_x + col_size_w - 8.0, y + row_h, text_dim);
                                    col_x += col_size_w;
                                }
                                if show_tag {
                                    if let Some(tg) = state.tag_for_row(row) {
                                        let (tr, tg_c, tb) = tg.color_rgb();
                                        self.fill_rr(col_x + 12.0, y + row_h * 0.5 - 4.0, col_x + 20.0, y + row_h * 0.5 + 4.0, 4.0, rgba(tr, tg_c, tb, 1.0));
                                    }
                                }
                            }
                            if let Some((rx1, rx2)) = rename_rect {
                                self.push_hit(rx1, y.max(list_top), rx2, (y + row_h).min(b), HitTarget::RenameInput);
                            } else {
                                self.push_hit(
                                    l + 4.0,
                                    y.max(list_top),
                                    r - sb_gutter,
                                    (y + row_h).min(b),
                                    HitTarget::FileRow { pane: pane_id, idx: *orig_idx },
                                );
                                let name_est_w = state
                                    .format_display_name(row)
                                    .chars()
                                    .map(|c| if c.is_ascii() { 7.5 } else { 13.0 })
                                    .sum::<f32>()
                                    .clamp(42.0, (name_r - l - 16.0).max(42.0))
                                    + 34.0;
                                self.push_hit(
                                    l + 6.0,
                                    y.max(list_top),
                                    (l + 6.0 + name_est_w).min(name_r),
                                    (y + row_h).min(b),
                                    HitTarget::FileNameZone { pane: pane_id, idx: *orig_idx },
                                );
                            }
                        }
                    }
                    _ => {
                        let (cell_w, cell_h) = match render_vs {
                            ViewStyle::ExtraLargeIcons => (136.0, 124.0),
                            ViewStyle::LargeIcons => (108.0, 98.0),
                            ViewStyle::MediumIcons => (92.0, 82.0),
                            ViewStyle::SmallIcons => (150.0, 30.0),
                            ViewStyle::Tiles => (196.0, 56.0),
                            ViewStyle::Columns => (206.0, 28.0),
                            _ => (108.0, 96.0),
                        };
                        let cols = ((pane_w - 20.0) / cell_w).floor().max(1.0) as usize;
                        for (vis_idx, (orig_idx, row)) in visible.iter().enumerate() {
                            let c = vis_idx % cols;
                            let r_idx = vis_idx / cols;
                            let x = l + 8.0 + (c as f32) * cell_w;
                            let y = list_top + 6.0 + (r_idx as f32) * cell_h - scroll;
                            if y + cell_h < list_top || y > b {
                                continue;
                            }
                            let path_str = row.full_path.to_string_lossy();
                            let sel = pane.selected_paths.contains(path_str.as_ref());
                            if is_active && !is_ghost_pass && pane.primary_selected.as_deref() == Some(path_str.as_ref()) {
                                if matches!(render_vs, ViewStyle::ExtraLargeIcons | ViewStyle::LargeIcons | ViewStyle::MediumIcons) {
                                    let isz = if render_vs == ViewStyle::ExtraLargeIcons { 48.0 } else { 32.0 };
                                    self.primary_icon_center = Some((x + (cell_w - 6.0) * 0.5, y + 10.0 + isz * 0.5));
                                } else {
                                    let isz = if render_vs == ViewStyle::Tiles { 24.0 } else { 16.0 };
                                    self.primary_icon_center = Some((x + 8.0 + isz * 0.5, y + (cell_h - 4.0) * 0.5));
                                }
                            }
                            self.fill_rr(
                                x,
                                y,
                                x + cell_w - 6.0,
                                y + cell_h - 4.0,
                                6.0,
                                if sel { rgba(0.36, 0.71, 0.99, 0.24) } else { rgba(1.0, 1.0, 1.0, 0.028) },
                            );
                            let is_large = matches!(
                                render_vs,
                                ViewStyle::ExtraLargeIcons | ViewStyle::LargeIcons | ViewStyle::MediumIcons | ViewStyle::Tiles
                            );
                            if let Some((icon_bmp, icon_a)) = self.get_shell_icon_bitmap_with_alpha(&row.full_path, &row.name, row.is_dir, is_large) {
                                if matches!(render_vs, ViewStyle::ExtraLargeIcons | ViewStyle::LargeIcons | ViewStyle::MediumIcons) {
                                    let isz = if render_vs == ViewStyle::ExtraLargeIcons { 48.0 } else { 32.0 };
                                    let ix = x + (cell_w - 6.0 - isz) * 0.5;
                                    let iy = y + 10.0;
                                    let dst = rect_f(ix, iy, ix + isz, iy + isz);
                                    unsafe {
                                        self.target.DrawBitmap(&icon_bmp, Some(&dst), icon_a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                                    }
                                    self.draw_text(
                                        state.format_display_name(row),
                                        &self.font_center,
                                        x + 4.0,
                                        iy + isz + 4.0,
                                        x + cell_w - 10.0,
                                        y + cell_h - 4.0,
                                        text_main,
                                    );
                                } else {
                                    let isz = if render_vs == ViewStyle::Tiles { 24.0 } else { 16.0 };
                                    let iy = y + (cell_h - 4.0 - isz) * 0.5;
                                    let dst = rect_f(x + 8.0, iy, x + 8.0 + isz, iy + isz);
                                    unsafe {
                                        self.target.DrawBitmap(&icon_bmp, Some(&dst), icon_a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                                    }
                                    self.draw_text(
                                        state.format_display_name(row),
                                        &self.font_small,
                                        x + 14.0 + isz,
                                        y + 2.0,
                                        x + cell_w - 18.0,
                                        y + cell_h - 4.0,
                                        text_main,
                                    );
                                }
                            } else if matches!(render_vs, ViewStyle::ExtraLargeIcons | ViewStyle::LargeIcons | ViewStyle::MediumIcons) {
                                let isz = if render_vs == ViewStyle::ExtraLargeIcons { 48.0 } else { 32.0 };
                                let ix = x + (cell_w - 6.0 - isz) * 0.5;
                                let iy = y + 10.0;
                                if row.is_dir {
                                    self.draw_luma_folder_icon(ix, iy, isz);
                                } else {
                                    self.draw_luma_file_icon(ix, iy, isz);
                                }
                                self.draw_text(state.format_display_name(row), &self.font_center, x + 4.0, iy + isz + 4.0, x + cell_w - 10.0, y + cell_h - 4.0, text_main);
                            } else {
                                let isz = if render_vs == ViewStyle::Tiles { 24.0 } else { 16.0 };
                                let iy = y + (cell_h - 4.0 - isz) * 0.5;
                                if row.is_dir {
                                    self.draw_luma_folder_icon(x + 8.0, iy, isz);
                                } else {
                                    self.draw_luma_file_icon(x + 8.0, iy, isz);
                                }
                                self.draw_text(state.format_display_name(row), &self.font_small, x + 14.0 + isz, y + 2.0, x + cell_w - 18.0, y + cell_h - 4.0, text_main);
                            }
                            if let Some(tg) = state.tag_for_row(row) {
                                let (tr, tg_c, tb) = tg.color_rgb();
                                self.fill_rr(x + cell_w - 16.0, y + 6.0, x + cell_w - 10.0, y + 12.0, 3.0, rgba(tr, tg_c, tb, 1.0));
                            }
                            self.push_hit(
                                x,
                                y.max(list_top),
                                (x + cell_w - 6.0).min(r - sb_gutter),
                                (y + cell_h - 4.0).min(b),
                                HitTarget::FileRow { pane: pane_id, idx: *orig_idx },
                            );
                        }
                    }
                }
            }

            // Draw marquee rubber-band selection box if active on this pane
            if let Some((mp, x1, y1, x2, y2)) = state.marquee_box
                && mp == pane_id
            {
                let ml = x1.min(x2);
                let mr = x1.max(x2);
                let mt = y1.min(y2);
                let mb = y1.max(y2);
                self.fill_rr(ml, mt, mr, mb, 3.0, rgba(0.36, 0.71, 0.99, 0.18));
                self.stroke_rr(ml, mt, mr, mb, 3.0, rgba(0.36, 0.71, 0.99, 0.85));
            }

            // Draw Windows 11 Fluent draggable vertical scrollbar (14px grab zone, crisp rounded pill, smooth proportion)
            if max_scroll > 0.5 {
                let track_t = list_top + 6.0;
                let track_b = (b - 6.0).max(track_t + 28.0);
                let track_h = track_b - track_t;
                let thumb_h = ((list_h / content_h) * track_h).clamp(32.0, track_h);
                let thumb_y = track_t + (scroll / max_scroll) * (track_h - thumb_h);
                // Q16-P3: Dynamic auto-expand Fluent scrollbar (5.0 DIP resting -> 8.5 DIP hovered/active)
                let (sb_hov, sb_prs) = self.btn_state(state, r - 16.0, track_t, r, track_b);
                let sb_t = if sb_hov || sb_prs {
                    1.0f32
                } else if pane_id == PaneId::Left {
                    state.scrollbar_expand_left.value.clamp(0.0, 1.0)
                } else {
                    state.scrollbar_expand_right.value.clamp(0.0, 1.0)
                };
                let thumb_w = 5.0 + 3.5 * sb_t;
                let thumb_r = r - 3.0;
                let thumb_l = thumb_r - thumb_w;
                let thumb_a = 0.34 + 0.30 * sb_t;
                if sb_t > 0.05 {
                    self.fill_rr(r - 12.0, track_t, r - 2.0, track_b, 5.0, rgba(1.0, 1.0, 1.0, 0.055 * sb_t));
                }
                self.fill_rr(thumb_l, thumb_y, thumb_r, thumb_y + thumb_h, thumb_w * 0.5, rgba(0.72, 0.80, 0.92, thumb_a));
                self.stroke_rr(thumb_l, thumb_y, thumb_r, thumb_y + thumb_h, thumb_w * 0.5, rgba(1.0, 1.0, 1.0, 0.12 + 0.14 * sb_t));
                self.push_hit(
                    r - 16.0,
                    track_t,
                    r,
                    track_b,
                    HitTarget::ScrollbarTrack {
                        pane: pane_id,
                        top: track_t,
                        bottom: track_b,
                    },
                );
            }

                if is_ghost_pass {
                    self.hits.truncate(hits_len_before_ghost);
                } else {
                    final_max_scroll = max_scroll;
                }
                if _pane_layer_guard.is_some() {
                    unsafe { self.target.PopLayer(); }
                }
                if pane_anim_xform {
                    unsafe { self.target.SetTransform(&saved_pane_mat); }
                }
            }
            self.pop_clip(); // list clip
            self.pop_clip(); // pane clip
            final_max_scroll
        }

        fn render_preview_pane(&mut self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32) {
            let border = rgba(1.0, 1.0, 1.0, 0.08);
            let text_main = rgba(0.94, 0.96, 0.99, 1.0);
            let text_dim = rgba(0.62, 0.67, 0.76, 1.0);
            let accent = rgba(0.36, 0.71, 0.99, 1.0);

            self.push_clip(l, t, r, b);
            self.fill_rr(l, t, r, b, 0.0, rgba(0.088, 0.100, 0.128, 1.0));
            self.draw_line(l, t, l, b, border);

            // Header
            let has_copyable = state.copyable_preview_text().is_some();
            self.draw_text(
                "预览与详细信息",
                &self.font_ui_bold,
                l + 12.0,
                t + 10.0,
                if has_copyable { r - 126.0 } else { r - 70.0 },
                t + 32.0,
                text_main,
            );
            if has_copyable {
                self.fill_rr(r - 124.0, t + 10.0, r - 68.0, t + 31.0, 5.0, rgba(1.0, 1.0, 1.0, 0.07));
                self.draw_text("⧉ 复制", &self.font_center, r - 124.0, t + 9.0, r - 68.0, t + 31.0, accent);
                self.push_hit(r - 124.0, t + 8.0, r - 68.0, t + 33.0, HitTarget::PreviewCopyText);
            }
            self.draw_text("放大 ↗", &self.font_small, r - 60.0, t + 10.0, r - 10.0, t + 32.0, accent);
            self.push_hit(r - 64.0, t + 8.0, r - 8.0, t + 34.0, HitTarget::PreviewQuickLook);

            let active = state.current_tab().active();
            let selected_row = active
                .primary_selected
                .as_ref()
                .and_then(|sel| active.entries.iter().find(|e| e.full_path.to_string_lossy() == sel.as_str()));

            // Flex layout: bottom metadata block anchors flush to the bottom of the preview pane!
            let meta_h = if selected_row.is_some() { 154.0 } else { 44.0 };
            let meta_top = (b - meta_h).max(t + 160.0);
            let box_t = t + 40.0;
            let box_b = (meta_top - 12.0).max(box_t + 80.0);

            // Stretched Preview Canvas
            self.fill_rr(l + 12.0, box_t, r - 12.0, box_b, 10.0, rgba(0.055, 0.064, 0.082, 1.0));
            self.stroke_rr(l + 12.0, box_t, r - 12.0, box_b, 10.0, border);
            let body = match &state.preview {
                PreviewContentUi::Empty => "选择一个文件即可预览\n（短按空格切换预览，长按空格即时窥视）".to_string(),
                PreviewContentUi::Loading => "正在加载预览…".to_string(),
                PreviewContentUi::Folder { folder_count, file_count, preview_entries } => {
                    if *folder_count == 0 && *file_count == 0 {
                        "📁 空文件夹（0 项）".to_string()
                    } else {
                        let mut lines = vec![format!(
                            "📁 文件夹 · 共 {} 项（{} 文件夹 / {} 文件）",
                            folder_count + file_count,
                            folder_count,
                            file_count
                        )];
                        for (ename, is_d) in preview_entries.iter().take(18) {
                            let icon = if *is_d { "📁" } else { "📄" };
                            lines.push(format!("{icon} {ename}"));
                        }
                        if folder_count + file_count > preview_entries.len() {
                            lines.push(format!("… 还有 {} 项", (folder_count + file_count) - preview_entries.len()));
                        }
                        lines.join("\n")
                    }
                }
                PreviewContentUi::Text { text, .. } => text.chars().take(12000).collect(),
                PreviewContentUi::Table { sheet, rows, .. } => {
                    format!("工作表: {sheet}\n行数: {}", rows.len())
                }
                PreviewContentUi::Archive { entries, total_entries } => {
                    format!("压缩包 ({total_entries} 项)\n{}", entries.iter().take(10).cloned().collect::<Vec<_>>().join("\n"))
                }
                PreviewContentUi::Media { mime_type, size_bytes } => {
                    format!("媒体文件: {mime_type}\n{} KB", size_bytes / 1024)
                }
                PreviewContentUi::Image { width, height, pdf_page, pdf_page_count, .. } => {
                    if let Some(total) = pdf_page_count {
                        format!("PDF 第 {}/{} 页 ({width}×{height})", pdf_page + 1, total)
                    } else {
                        format!("图像预览 ({width}×{height})")
                    }
                }
                PreviewContentUi::Unavailable(msg) => msg.clone(),
            };
            self.preview_pane_rect = (l, t, r, b);
            let txt_l = l + 20.0;
            let txt_t = box_t + 12.0;
            let txt_r = r - 24.0;
            let txt_b = box_b - 12.0;
            self.preview_box_rect = (txt_l, txt_t, txt_r, txt_b);
            self.cached_preview_body = body.clone();
            self.preview_max_scroll = 0.0;

            if let PreviewContentUi::Image { width: iw, height: ih, png_bytes, .. } = &state.preview {
                if let Some(bmp) = self.ensure_preview_bitmap(png_bytes, *iw, *ih) {
                    self.draw_bitmap_fitted(&bmp, l + 18.0, box_t + 10.0, r - 18.0, box_b - 28.0);
                    self.draw_text(&body, &self.font_center, l + 16.0, box_b - 24.0, r - 16.0, box_b - 4.0, text_dim);
                } else {
                    self.draw_text(&body, &self.font_small_wrap, txt_l, txt_t, txt_r, txt_b, text_main);
                }
            } else {
                let max_w = (txt_r - txt_l).max(20.0);
                let vis_h = (txt_b - txt_t).max(20.0);
                let u16_buf: Vec<u16> = body.encode_utf16().collect();
                self.push_clip(txt_l - 2.0, txt_t, r - 14.0, txt_b);
                unsafe {
                    if let Ok(layout) = self._dw_factory.CreateTextLayout(&u16_buf, &self.font_small_wrap, max_w, 100000.0) {
                        let mut metrics = DWRITE_TEXT_METRICS::default();
                        if layout.GetMetrics(&mut metrics).is_ok() {
                            self.preview_max_scroll = (metrics.height - vis_h + 12.0).max(0.0);
                        }
                        let sy = state.preview_scroll_y.clamp(0.0, self.preview_max_scroll);
                        if let (Some(a), Some(c)) = (state.preview_sel_anchor, state.preview_sel_caret)
                            && a != c
                        {
                            let (lo, hi) = if a < c { (a, c) } else { (c, a) };
                            let u16_lo = Self::utf16_offset_for_char(&body, lo);
                            let u16_hi = Self::utf16_offset_for_char(&body, hi);
                            let u16_len = u16_hi.saturating_sub(u16_lo);
                            if u16_len > 0 {
                                let mut needed = 0u32;
                                let _ = layout.HitTestTextRange(u16_lo, u16_len, txt_l, txt_t - sy, None, &mut needed);
                                if needed > 0 {
                                    let mut rects = vec![DWRITE_HIT_TEST_METRICS::default(); needed as usize];
                                    if layout.HitTestTextRange(u16_lo, u16_len, txt_l, txt_t - sy, Some(&mut rects), &mut needed).is_ok() {
                                        for hr in rects.iter().take(needed as usize) {
                                            if hr.width > 0.0 && hr.height > 0.0 {
                                                self.fill_rr(hr.left, hr.top, hr.left + hr.width, hr.top + hr.height, 2.0, rgba(0.36, 0.71, 0.99, 0.38));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.draw_text(&body, &self.font_small_wrap, txt_l, txt_t - sy, txt_r, txt_t - sy + 100000.0, text_main);
                        if self.preview_max_scroll > 0.5 {
                            let track_h = vis_h;
                            let thumb_h = ((vis_h / (vis_h + self.preview_max_scroll)) * track_h).clamp(24.0, track_h);
                            let frac = sy / self.preview_max_scroll;
                            let ty = txt_t + frac * (track_h - thumb_h);
                            self.fill_rr(r - 19.0, ty, r - 15.0, ty + thumb_h, 2.0, rgba(0.75, 0.82, 0.94, 0.45));
                        }
                    } else {
                        self.draw_text(&body, &self.font_small_wrap, txt_l, txt_t, txt_r, txt_b, text_main);
                    }
                }
                self.pop_clip();
                self.push_hit(l + 12.0, box_t, r - 12.0, box_b, HitTarget::PreviewTextArea);
            }

            // Bottom-Anchored Metadata & Tag Card
            self.draw_line(l + 12.0, meta_top - 4.0, r - 12.0, meta_top - 4.0, border);
            if let Some(row) = selected_row {
                let mut my = meta_top + 4.0;
                self.draw_text(&row.name, &self.font_ui_bold, l + 12.0, my, r - 12.0, my + 22.0, text_main);
                my += 22.0;
                self.draw_text(&format!("类型：{}", row.file_type), &self.font_small, l + 12.0, my, r - 12.0, my + 18.0, text_dim);
                my += 18.0;
                self.draw_text(&format!("大小：{}", row.size_display), &self.font_small, l + 12.0, my, r - 12.0, my + 18.0, text_dim);
                my += 18.0;
                self.draw_text(&format!("修改：{}", row.modified_display), &self.font_small, l + 12.0, my, r - 12.0, my + 18.0, text_dim);
                my += 22.0;

                // Quick Tag Strip inside Preview Pane
                self.draw_text("标记：", &self.font_small, l + 12.0, my, l + 50.0, my + 20.0, text_dim);
                let cur_tag = state.tag_for_row(row);
                let mut tx = l + 52.0;
                for tag in FileTag::ALL {
                    let (tr, tg_c, tb) = tag.color_rgb();
                    let active = cur_tag == Some(tag);
                    if active {
                        self.stroke_rr(tx - 2.0, my + 1.0, tx + 16.0, my + 19.0, 9.0, rgba(1.0, 1.0, 1.0, 0.85));
                    }
                    self.fill_rr(tx + 1.0, my + 4.0, tx + 13.0, my + 16.0, 6.0, rgba(tr, tg_c, tb, 1.0));
                    self.push_hit(tx - 2.0, my, tx + 16.0, my + 20.0, HitTarget::PreviewSetTag(Some(tag)));
                    tx += 22.0;
                }
                if cur_tag.is_some() {
                    self.draw_text("清除", &self.font_small, tx + 4.0, my, r - 12.0, my + 20.0, accent);
                    self.push_hit(tx + 2.0, my, r - 12.0, my + 20.0, HitTarget::PreviewSetTag(None));
                }
                my += 26.0;

                if !row.is_dir {
                    self.fill_rr(l + 12.0, my, r - 12.0, my + 28.0, 6.0, rgba(0.36, 0.71, 0.99, 0.18));
                    self.draw_text("打开方式…", &self.font_center, l + 12.0, my, r - 12.0, my + 28.0, accent);
                    self.push_hit(l + 12.0, my, r - 12.0, my + 28.0, HitTarget::PreviewOpenWith);
                }
            } else {
                self.draw_text("未选中项目", &self.font_small, l + 12.0, meta_top + 10.0, r - 12.0, meta_top + 30.0, text_dim);
            }
            self.pop_clip();
        }

        pub fn d2d_factory(&self) -> &ID2D1Factory {
            &self._d2d_factory
        }

        pub fn font_center(&self) -> &IDWriteTextFormat {
            &self.font_center
        }

        /// Renders the global click-through drag capsule onto a premultiplied-alpha ID2D1DCRenderTarget.
        pub fn render_drag_capsule_on_dc(
            dc_rt: &ID2D1DCRenderTarget,
            font_center: &IDWriteTextFormat,
            w: f32,
            h: f32,
            pad_x: f32,
            pad_top: f32,
            angle_rad: f32,
            label: &str,
            is_copy: bool,
        ) {
            unsafe {
                let mut saved_mat = Default::default();
                dc_rt.GetTransform(&mut saved_mat);
                let px = pad_x + w * 0.5;
                let py = pad_top;
                let clamped_a = if shell_core::anim::effective_motion_level() == 0 {
                    0.0
                } else {
                    angle_rad.clamp(-0.2443461, 0.2443461)
                };
                if clamped_a.abs() > 0.001 {
                    let c = clamped_a.cos();
                    let s = clamped_a.sin();
                    let mut rot = saved_mat;
                    rot.M11 = c;
                    rot.M12 = s;
                    rot.M21 = -s;
                    rot.M22 = c;
                    rot.M31 = px - c * px + s * py;
                    rot.M32 = py - s * px - c * py;
                    dc_rt.SetTransform(&rot);
                }
                let bg_col = if is_copy {
                    D2D1_COLOR_F { r: 0.11, g: 0.24, b: 0.19, a: 0.94 }
                } else {
                    D2D1_COLOR_F { r: 0.13, g: 0.18, b: 0.26, a: 0.94 }
                };
                let border_col = if is_copy {
                    D2D1_COLOR_F { r: 0.30, g: 0.82, b: 0.54, a: 0.96 }
                } else {
                    D2D1_COLOR_F { r: 0.38, g: 0.72, b: 0.99, a: 0.96 }
                };
                let txt_col = D2D1_COLOR_F { r: 0.96, g: 0.97, b: 0.99, a: 1.0 };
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
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&bg_col, None) {
                    dc_rt.FillRoundedRectangle(&rr, &br);
                }
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&border_col, None) {
                    dc_rt.DrawRoundedRectangle(&rr, &br, 1.25, None);
                    let pin = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: px - 2.0, top: pad_top - 1.5, right: px + 2.0, bottom: pad_top + 2.5 },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    };
                    dc_rt.FillRoundedRectangle(&pin, &br);
                }
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&txt_col, None) {
                    let wide: Vec<u16> = label.encode_utf16().collect();
                    dc_rt.DrawText(
                        &wide,
                        font_center,
                        &D2D_RECT_F { left: pad_x + 10.0, top: pad_top, right: pad_x + w - 10.0, bottom: pad_top + h },
                        &br,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if clamped_a.abs() > 0.001 {
                    dc_rt.SetTransform(&saved_mat);
                }
            }
        }

        /// Computes full independent floating context-menu dimensions (unbounded by main window,
        /// bounded only by current monitor work area; NEVER hides extensions into "更多扩展选项").
        pub fn compute_floating_ctx_canvas_dip(
            &self,
            state: &LumaFilesState,
            pane: PaneId,
            submenu: Option<FileCtxSubmenu>,
            work_h_dip: f32,
        ) -> (f32, f32, f32, f32) {
            let (unified_items, quick_bar_h, tag_h) = self.collect_file_ctx_items(state, pane, submenu);
            let seps = unified_items.iter().filter(|(_, _, s, _, _, _)| *s).count() as f32;
            let content_h = 16.0 + quick_bar_h + tag_h + (unified_items.len() as f32) * 27.0 + seps * 7.0;
            let mw = 282.0f32;
            let max_mh = (work_h_dip - 16.0).max(240.0);
            let mh = content_h.min(max_mh);
            let sub_w = match submenu {
                Some(FileCtxSubmenu::SendTo) => 220.0f32,
                Some(FileCtxSubmenu::ExtSub(_)) => 248.0f32,
                _ => 0.0f32,
            };
            let total_w = if sub_w > 0.0 { mw + 6.0 + sub_w } else { mw };
            (mw, mh, total_w, content_h)
        }

        fn collect_file_ctx_items(
            &self,
            state: &LumaFilesState,
            pane: PaneId,
            submenu: Option<FileCtxSubmenu>,
        ) -> (Vec<(String, &'static str, bool, bool, bool, HitTarget)>, f32, f32) {
            let p = state.current_tab().pane(pane);
            let sel_cnt = p.selected_paths.len();
            let primary_is_dir = p
                .primary_selected
                .as_deref()
                .map(|sp| std::path::Path::new(sp).is_dir())
                .unwrap_or(false);
            let primary_ext = p
                .primary_selected
                .as_deref()
                .and_then(|sp| std::path::Path::new(sp).extension())
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let cfg = &state.ctx_menu_cfg;
            let enabled_exts: Vec<(usize, &crate::shell_ext::ShellExtEntry)> = state
                .active_ext_verbs
                .iter()
                .enumerate()
                .filter(|(_, e)| !cfg.disabled_shell_ext_ids.contains(&e.id))
                .collect();
            let has_sendto = cfg.show_sendto && !state.shell_ext_catalog.send_to.is_empty();
            let mut items: Vec<(String, &'static str, Option<FileCtxSubmenu>)> = Vec::new();
            for key in &cfg.item_order {
                match key.as_str() {
                    "open" if sel_cnt <= 1 => items.push(("打开".into(), "open", None)),
                    "open_with" if sel_cnt <= 1 && !primary_is_dir && cfg.show_open_with => {
                        items.push(("打开方式…".into(), "open_with", None));
                    }
                    "open_new_tab" if sel_cnt <= 1 && primary_is_dir && cfg.show_new_tab => {
                        items.push(("在新标签页中打开".into(), "open_new_tab", None));
                    }
                    "cut" => items.push((if sel_cnt > 1 { format!("剪切 ({sel_cnt} 项)") } else { "剪切".into() }, "cut", None)),
                    "copy" => items.push((if sel_cnt > 1 { format!("复制 ({sel_cnt} 项)") } else { "复制".into() }, "copy", None)),
                    "copy_path" if cfg.show_copy_path => {
                        items.push((if sel_cnt > 1 { "复制所有路径".into() } else { "复制路径".into() }, "copy_path", None));
                    }
                    "rename" if sel_cnt <= 1 => {
                        items.push(("重命名 (F2)".into(), "rename", None));
                        items.push(("设置别名 / 注释…".into(), "set_alias", None));
                    }
                    "zip" if cfg.show_zip => items.push(("压缩为 ZIP".into(), "zip", None)),
                    "sendto" if has_sendto => items.push(("发送到 ▸".into(), "sendto", Some(FileCtxSubmenu::SendTo))),
                    "delete" => items.push((if sel_cnt > 1 { format!("删除 ({sel_cnt} 项)") } else { "删除".into() }, "delete", None)),
                    "properties" => items.push(("属性".into(), "properties", None)),
                    _ => {}
                }
            }
            if sel_cnt == 1 {
                if primary_is_dir {
                    items.insert(1.min(items.len()), ("在终端中打开".into(), "open_in_terminal", None));
                } else if matches!(primary_ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
                    items.insert(1.min(items.len()), ("设置为桌面背景".into(), "set_wallpaper", None));
                } else if primary_ext == "zip" {
                    items.insert(1.min(items.len()), ("全部提取到当前目录".into(), "unzip_here", None));
                } else if matches!(primary_ext.as_str(), "exe" | "msi" | "bat" | "cmd" | "ps1") {
                    items.insert(1.min(items.len()), ("以管理员身份运行".into(), "run_as_admin", None));
                }
            }
            let mut unified_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = Vec::new();
            let mut exts_inserted = false;
            let push_all_exts = |out: &mut Vec<(String, &'static str, bool, bool, bool, HitTarget)>| {
                if state.ctx_menu_loading_exts && enabled_exts.is_empty() {
                    out.push((
                        "正在加载系统扩展…".to_string(),
                        "",
                        !out.is_empty(),
                        false,
                        false,
                        HitTarget::CtxAction("noop"),
                    ));
                    return;
                }
                for (ei, (orig_idx, ext)) in enabled_exts.iter().enumerate() {
                    let has_sub = !ext.sub_items.is_empty() || ext.label.ends_with(" ▸");
                    let lbl = ext.label.trim_end_matches(" ▸").to_string();
                    let active_sub = submenu == Some(FileCtxSubmenu::ExtSub(*orig_idx));
                    out.push((
                        lbl,
                        if has_sub { "▸" } else { "" },
                        ei == 0 && !out.is_empty(),
                        true,
                        active_sub,
                        HitTarget::CtxRunShellExt(ext.command.clone()),
                    ));
                }
            };
            for (idx, (lbl, act, sub_tag)) in items.iter().enumerate() {
                if !exts_inserted && (!enabled_exts.is_empty() || state.ctx_menu_loading_exts) && matches!(*act, "delete" | "properties") {
                    push_all_exts(&mut unified_items);
                    exts_inserted = true;
                }
                let sep = idx > 0 && matches!(*act, "cut" | "rename" | "sendto" | "delete" | "properties");
                let hint = match *act {
                    "cut" => "Ctrl+X",
                    "copy" => "Ctrl+C",
                    "rename" => "F2",
                    "delete" => "Del",
                    "properties" => "Alt+Enter",
                    "sendto" => "▸",
                    _ => "",
                };
                let clean_lbl = lbl.trim_end_matches(" ▸").to_string();
                unified_items.push((
                    clean_lbl,
                    hint,
                    sep,
                    true,
                    sub_tag.is_some() && *sub_tag == submenu,
                    HitTarget::CtxAction(act),
                ));
            }
            if !exts_inserted && (!enabled_exts.is_empty() || state.ctx_menu_loading_exts) {
                push_all_exts(&mut unified_items);
            }
            let quick_bar_h = 38.0f32;
            let tag_h = if cfg.show_tags_row { 36.0f32 } else { 0.0f32 };
            (unified_items, quick_bar_h, tag_h)
        }

        /// Renders the complete independent floating context menu (and optional Level-2 submenu)
        /// onto an ID2D1DCRenderTarget, returning `(hits, max_scroll_y)`.
        pub fn render_floating_ctx_on_dc(
            &self,
            dc_rt: &ID2D1DCRenderTarget,
            state: &LumaFilesState,
            pane: PaneId,
            submenu: Option<FileCtxSubmenu>,
            hover_dip: (f32, f32),
            pressed_dip: Option<(f32, f32)>,
            mw: f32,
            mh: f32,
            submenu_on_left: bool,
            sub_w: f32,
        ) -> (Vec<HitRegion>, f32) {
            let (unified_items, quick_bar_h, tag_h) = self.collect_file_ctx_items(state, pane, submenu);
            let sel_cnt = state.current_tab().pane(pane).selected_paths.len();
            let panel = D2D1_COLOR_F { r: 0.115, g: 0.132, b: 0.165, a: 0.996 };
            let border = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 };
            let text_main = D2D1_COLOR_F { r: 0.94, g: 0.96, b: 0.99, a: 1.0 };
            let text_dim = D2D1_COLOR_F { r: 0.62, g: 0.67, b: 0.74, a: 1.0 };
            let accent = D2D1_COLOR_F { r: 0.36, g: 0.71, b: 0.99, a: 1.0 };
            let hov_bg = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.10 };
            let prs_bg = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.035 };
            let q_bg = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.05 };
            let mut hits = Vec::new();

            let mx = if submenu_on_left && sub_w > 0.0 { sub_w + 6.0 } else { 0.0 };
            let my = 0.0f32;
            let (hx, hy) = hover_dip;

            let fill_rr_dc = |l: f32, t: f32, r: f32, b: f32, rad: f32, col: D2D1_COLOR_F| unsafe {
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&col, None) {
                    dc_rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b }, radiusX: rad, radiusY: rad },
                        &br,
                    );
                }
            };
            let stroke_rr_dc = |l: f32, t: f32, r: f32, b: f32, rad: f32, col: D2D1_COLOR_F| unsafe {
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&col, None) {
                    dc_rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b }, radiusX: rad, radiusY: rad },
                        &br,
                        1.0,
                        None,
                    );
                }
            };
            let draw_line_dc = |x1: f32, y1: f32, x2: f32, _y2: f32, col: D2D1_COLOR_F| unsafe {
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&col, None) {
                    dc_rt.FillRectangle(
                        &D2D_RECT_F { left: x1.min(x2), top: y1, right: x1.max(x2), bottom: y1 + 1.0 },
                        &br,
                    );
                }
            };
            let draw_text_dc = |txt: &str, fmt: &IDWriteTextFormat, l: f32, t: f32, r: f32, b: f32, col: D2D1_COLOR_F| unsafe {
                if let Ok(br) = dc_rt.CreateSolidColorBrush(&col, None) {
                    let wide: Vec<u16> = txt.encode_utf16().collect();
                    dc_rt.DrawText(
                        &wide,
                        fmt,
                        &D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                        &br,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            };

            // Q16-P1/r131: Honor effective_motion_level (SPI_GETCLIENTAREAANIMATION / High Contrast)
            let ml = shell_core::anim::effective_motion_level().min(state.motion_level as u8);
            let (ax, ay, aw, ah, a_alpha) = state.ctx_menu_anim.animated_rect(mx, my, mw, mh, ml);
            let panel_a = D2D1_COLOR_F { a: panel.a * a_alpha, ..panel };
            let border_a = D2D1_COLOR_F { a: border.a * a_alpha, ..border };
            unsafe {
                dc_rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: ax,
                        top: ay,
                        right: (ax + aw).max(ax + 1.0),
                        bottom: (ay + ah).max(ay + 1.0),
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            fill_rr_dc(ax + 0.5, ay + 0.5, ax + aw - 0.5, ay + ah - 0.5, 10.0, panel_a);
            stroke_rr_dc(ax + 0.5, ay + 0.5, ax + aw - 0.5, ay + ah - 0.5, 10.0, border_a);

            // Top Quick-Action 4-button bar
            let qy = my + 8.0;
            let qbtns: [(&str, &'static str, bool); 4] = [
                ("✂ 剪切", "cut", true),
                ("⧉ 复制", "copy", true),
                ("✎ 重命名", "rename", sel_cnt <= 1),
                ("🗑 删除", "delete", true),
            ];
            let bw = (mw - 20.0 - 12.0) / 4.0;
            let mut bx = mx + 10.0;
            for (qlbl, qact, qen) in qbtns {
                let qhov = qen && hx >= bx && hx <= bx + bw && hy >= qy && hy <= qy + 28.0;
                let qht = if qen { state.hover_t(Self::rect_hover_key(bx, qy, bx + bw, qy + 28.0), qhov) } else { 0.0 };
                let qprs = qhov && pressed_dip.is_some_and(|(px, py)| px >= bx && px <= bx + bw && py >= qy && py <= qy + 28.0);
                let qdy = if qprs { 1.0 } else { 0.0 };
                let q_col = if qprs {
                    prs_bg
                } else {
                    D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: q_bg.a + (hov_bg.a - q_bg.a) * qht }
                };
                fill_rr_dc(bx, qy + qdy, bx + bw, qy + 28.0 + qdy, 6.0, q_col);
                draw_text_dc(qlbl, &self.font_center, bx, qy + qdy, bx + bw, qy + 28.0 + qdy, if qen { text_main } else { text_dim });
                if qen {
                    hits.push(HitRegion { rect: D2D_RECT_F { left: bx, top: qy, right: bx + bw, bottom: qy + 28.0 }, target: HitTarget::CtxAction(qact) });
                }
                bx += bw + 4.0;
            }
            draw_line_dc(mx + 10.0, qy + 33.0, mx + mw - 10.0, qy + 33.0, border);

            // Scrollable menu list viewport
            let list_top = my + 8.0 + quick_bar_h;
            let list_bot = (my + mh - 8.0 - tag_h).max(list_top + 40.0);
            let list_view_h = list_bot - list_top;
            let seps = unified_items.iter().filter(|(_, _, s, _, _, _)| *s).count() as f32;
            let list_content_h = (unified_items.len() as f32) * 27.0 + seps * 7.0;
            let max_scroll = (list_content_h - list_view_h).max(0.0);
            let scroll = state.ctx_menu_scroll_y.clamp(0.0, max_scroll);

            unsafe {
                dc_rt.PushAxisAlignedClip(
                    &D2D_RECT_F { left: mx + 2.0, top: list_top, right: mx + mw - 2.0, bottom: list_bot },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            let mut cy = list_top - scroll;
            let mut sub_anchor_y = list_top;
            for (lbl, hint, sep, enabled, active_sub, target) in &unified_items {
                if *sep {
                    draw_line_dc(mx + 10.0, cy + 3.0, mx + mw - 10.0, cy + 3.0, border);
                    cy += 7.0;
                }
                let row_t = cy;
                let row_b = cy + 25.0;
                if row_b >= list_top && row_t <= list_bot {
                    let hit_t = row_t.max(list_top);
                    let hit_b = row_b.min(list_bot);
                    let hovered = *enabled && hx >= mx + 6.0 && hx <= mx + mw - 6.0 && hy >= hit_t && hy <= hit_b;
                    let rht = if *enabled {
                        state.hover_t(Self::rect_hover_key(mx + 6.0, hit_t, mx + mw - 6.0, hit_b), hovered)
                    } else {
                        0.0
                    };
                    let pressed = hovered && pressed_dip.is_some_and(|(px, py)| px >= mx + 6.0 && px <= mx + mw - 6.0 && py >= hit_t && py <= hit_b);
                    let rdy = if pressed { 1.0 } else { 0.0 };
                    if pressed {
                        fill_rr_dc(mx + 6.0, row_t + rdy, mx + mw - 6.0, row_b + rdy, 6.0, prs_bg);
                        stroke_rr_dc(mx + 6.0, row_t + rdy, mx + mw - 6.0, row_b + rdy, 6.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 });
                    } else if *active_sub {
                        fill_rr_dc(mx + 6.0, row_t, mx + mw - 6.0, row_b, 6.0, hov_bg);
                    } else if rht > 0.01 {
                        fill_rr_dc(mx + 6.0, row_t, mx + mw - 6.0, row_b, 6.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: hov_bg.a * rht });
                    }
                    if *active_sub {
                        sub_anchor_y = row_t.clamp(list_top, (list_bot - 27.0).max(list_top));
                    }
                    // Optional real extension icon from ShellExtEntry.icon_bgra
                    let mut drew_ico = false;
                    if let HitTarget::CtxRunShellExt(cmd) = target
                        && let Some(ext) = state.active_ext_verbs.iter().find(|e| &e.command == cmd)
                        && let Some((iw, ih, ref bgra)) = ext.icon_bgra
                        && iw > 0
                        && ih > 0
                    {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        if let Ok(bmp) = unsafe {
                            dc_rt.CreateBitmap(
                                D2D_SIZE_U { width: iw, height: ih },
                                Some(bgra.as_ptr() as *const _),
                                iw * 4,
                                &props,
                            )
                        } {
                            let dst = D2D_RECT_F { left: mx + 12.0, top: row_t + 4.5, right: mx + 28.0, bottom: row_t + 20.5 };
                            unsafe {
                                dc_rt.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                            }
                            drew_ico = true;
                        }
                    }
                    if !drew_ico {
                        let glyph = match target {
                            HitTarget::CtxAction("open") => "↗",
                            HitTarget::CtxAction("open_with") => "⌘",
                            HitTarget::CtxAction("open_in_terminal") => ">_",
                            HitTarget::CtxAction("unzip_here") | HitTarget::CtxAction("zip") => "🗜",
                            HitTarget::CtxAction("cut") => "✂",
                            HitTarget::CtxAction("copy") => "⧉",
                            HitTarget::CtxAction("copy_path") => "📋",
                            HitTarget::CtxAction("rename") => "✎",
                            HitTarget::CtxAction("set_alias") => "★",
                            HitTarget::CtxAction("sendto") => "➤",
                            HitTarget::CtxAction("delete") => "🗑",
                            HitTarget::CtxAction("properties") => "ⓘ",
                            _ => "•",
                        };
                        draw_text_dc(glyph, &self.font_small, mx + 12.0, row_t, mx + 30.0, row_b, text_dim);
                    }
                    let txt_r = if hint.is_empty() { mx + mw - 12.0 } else { mx + mw - 56.0 };
                    draw_text_dc(lbl, &self.font_ui, mx + 34.0, row_t + rdy, txt_r, row_b + rdy, if *enabled { text_main } else { text_dim });
                    if !hint.is_empty() {
                        draw_text_dc(hint, &self.font_right, mx + mw - 56.0, row_t + rdy, mx + mw - 12.0, row_b + rdy, text_dim);
                    }
                    if *enabled {
                        hits.push(HitRegion {
                            rect: D2D_RECT_F {
                                left: mx + 6.0,
                                top: row_t.max(list_top),
                                right: mx + mw - 6.0,
                                bottom: row_b.min(list_bot),
                            },
                            target: target.clone(),
                        });
                    }
                }
                cy += 27.0;
            }
            unsafe {
                dc_rt.PopAxisAlignedClip();
            }

            // Subtle scroll indicators when menu exceeds monitor work area
            if scroll > 1.0 {
                draw_text_dc("▲", &self.font_center, mx, list_top - 2.0, mx + mw, list_top + 12.0, accent);
            }
            if scroll + 1.0 < max_scroll {
                draw_text_dc("▼", &self.font_center, mx, list_bot - 12.0, mx + mw, list_bot + 2.0, accent);
            }

            // Bottom Tag strip
            if tag_h > 0.0 {
                let ty_line = list_bot + 2.0;
                draw_line_dc(mx + 10.0, ty_line, mx + mw - 10.0, ty_line, border);
                let ty = ty_line + 6.0;
                draw_text_dc("标记：", &self.font_small, mx + 12.0, ty, mx + 52.0, ty + 24.0, text_dim);
                let mut tx = mx + 54.0;
                for tag in FileTag::ALL {
                    let (tr, tg_c, tb) = tag.color_rgb();
                    fill_rr_dc(tx, ty + 5.0, tx + 14.0, ty + 19.0, 7.0, D2D1_COLOR_F { r: tr, g: tg_c, b: tb, a: 1.0 });
                    hits.push(HitRegion { rect: D2D_RECT_F { left: tx - 2.0, top: ty + 2.0, right: tx + 16.0, bottom: ty + 22.0 }, target: HitTarget::CtxSetTag(Some(tag)) });
                    tx += 22.0;
                }
                draw_text_dc("清除", &self.font_small, tx + 4.0, ty, mx + mw - 10.0, ty + 24.0, accent);
                hits.push(HitRegion { rect: D2D_RECT_F { left: tx + 2.0, top: ty, right: mx + mw - 8.0, bottom: ty + 24.0 }, target: HitTarget::CtxSetTag(None) });
            }

            unsafe { dc_rt.PopAxisAlignedClip(); }

            // Level-2 Submenu flyout (SendTo OR real Shell Extension submenu) with Q16-P1 circular expand from arrow!
            if let Some(sub) = submenu && sub_w > 0.0 {
                let sx = if submenu_on_left { 0.0 } else { mx + mw + 6.0 };
                match sub {
                    FileCtxSubmenu::SendTo => {
                        let st_list = &state.shell_ext_catalog.send_to;
                        let sh = ((st_list.len().max(1) as f32) * 26.0 + 16.0).min(mh);
                        let sy2 = sub_anchor_y.min((mh - sh).max(0.0));
                        let sub_ox = if submenu_on_left { sx + sub_w } else { sx };
                        let sub_oy = sub_anchor_y.clamp(sy2, sy2 + sh);
                        let (sl, st_top, sw_a, sh_a, s_alpha) =
                            state.submenu_anim.animated_rect_from(sx, sy2, sub_w, sh, sub_ox, sub_oy, ml);
                        if s_alpha > 0.02 {
                            let sr_r = (sl + sw_a).max(sl + 1.0);
                            let sb = (st_top + sh_a).max(st_top + 1.0);
                            unsafe {
                                dc_rt.PushAxisAlignedClip(
                                    &D2D_RECT_F { left: sl, top: st_top, right: sr_r, bottom: sb },
                                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                );
                            }
                            let sub_panel = D2D1_COLOR_F { r: 0.115, g: 0.130, b: 0.165, a: (0.996 * s_alpha).clamp(0.0, 0.996) };
                            fill_rr_dc(sl + 0.5, st_top + 0.5, sr_r - 0.5, sb - 0.5, 10.0, sub_panel);
                            stroke_rr_dc(sl + 0.5, st_top + 0.5, sr_r - 0.5, sb - 0.5, 10.0, D2D1_COLOR_F { a: border.a * s_alpha, ..border });
                            let sub_txt_c = D2D1_COLOR_F { a: text_main.a * s_alpha, ..text_main };
                            let mut iy = sy2 + 8.0;
                            for (idx, item) in st_list.iter().enumerate() {
                                if iy + 24.0 > sy2 + sh - 4.0 {
                                    break;
                                }
                                let sh_hov = hx >= sx + 6.0 && hx <= sx + sub_w - 6.0 && hy >= iy && hy <= iy + 24.0;
                                let sh_ht = state.hover_t(Self::rect_hover_key(sx + 6.0, iy, sx + sub_w - 6.0, iy + 24.0), sh_hov);
                                let sh_prs = sh_hov && pressed_dip.is_some_and(|(px, py)| px >= sx + 6.0 && px <= sx + sub_w - 6.0 && py >= iy && py <= iy + 24.0);
                                let sdy = if sh_prs { 1.0 } else { 0.0 };
                                if sh_prs {
                                    fill_rr_dc(sx + 6.0, iy + sdy, sx + sub_w - 6.0, iy + 24.0 + sdy, 6.0, D2D1_COLOR_F { a: prs_bg.a * s_alpha, ..prs_bg });
                                    stroke_rr_dc(sx + 6.0, iy + sdy, sx + sub_w - 6.0, iy + 24.0 + sdy, 6.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 * s_alpha });
                                } else if sh_ht > 0.01 {
                                    fill_rr_dc(sx + 6.0, iy, sx + sub_w - 6.0, iy + 24.0, 6.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: hov_bg.a * sh_ht * s_alpha });
                                    stroke_rr_dc(sx + 6.0, iy, sx + sub_w - 6.0, iy + 24.0, 6.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.18 * s_alpha * sh_ht });
                                }
                                draw_text_dc(&item.label, &self.font_ui, sx + 12.0, iy + sdy, sx + sub_w - 12.0, iy + 24.0 + sdy, sub_txt_c);
                                hits.push(HitRegion { rect: D2D_RECT_F { left: sx + 6.0, top: iy, right: sx + sub_w - 6.0, bottom: iy + 24.0 }, target: HitTarget::CtxRunSendTo(idx) });
                                iy += 26.0;
                            }
                            unsafe { dc_rt.PopAxisAlignedClip(); }
                        }
                    }
                    FileCtxSubmenu::ExtSub(ext_idx) => {
                        if let Some(ext) = state.active_ext_verbs.get(ext_idx) && !ext.sub_items.is_empty() {
                            let sh = ((ext.sub_items.len() as f32) * 27.0 + 16.0).min(mh);
                            let sy2 = sub_anchor_y.min((mh - sh).max(0.0));
                            let sub_ox = if submenu_on_left { sx + sub_w } else { sx };
                            let sub_oy = sub_anchor_y.clamp(sy2, sy2 + sh);
                            let (sl, st_top, sw_a, sh_a, s_alpha) =
                                state.submenu_anim.animated_rect_from(sx, sy2, sub_w, sh, sub_ox, sub_oy, ml);
                            if s_alpha > 0.02 {
                                let sr_r = (sl + sw_a).max(sl + 1.0);
                                let sb = (st_top + sh_a).max(st_top + 1.0);
                                // r149: Strict D2D clip + s_alpha sync so submenu text NEVER appears before the submenu panel!
                                unsafe {
                                    dc_rt.PushAxisAlignedClip(
                                        &D2D_RECT_F { left: sl, top: st_top, right: sr_r, bottom: sb },
                                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                    );
                                }
                                let sub_panel = D2D1_COLOR_F { r: 0.115, g: 0.130, b: 0.165, a: (0.996 * s_alpha).clamp(0.0, 0.996) };
                                fill_rr_dc(sl + 0.5, st_top + 0.5, sr_r - 0.5, sb - 0.5, 10.0, sub_panel);
                                stroke_rr_dc(sl + 0.5, st_top + 0.5, sr_r - 0.5, sb - 0.5, 10.0, D2D1_COLOR_F { a: border.a * s_alpha, ..border });
                                let sub_txt_c = D2D1_COLOR_F { a: text_main.a * s_alpha, ..text_main };
                                let mut iy = sy2 + 8.0;
                                for sub_item in &ext.sub_items {
                                    if iy + 25.0 > sy2 + sh - 4.0 {
                                        break;
                                    }
                                    let sh_hov = hx >= sx + 6.0 && hx <= sx + sub_w - 6.0 && hy >= iy && hy <= iy + 25.0;
                                    let sh_ht = state.hover_t(Self::rect_hover_key(sx + 6.0, iy, sx + sub_w - 6.0, iy + 25.0), sh_hov);
                                    let sh_prs = sh_hov && pressed_dip.is_some_and(|(px, py)| px >= sx + 6.0 && px <= sx + sub_w - 6.0 && py >= iy && py <= iy + 25.0);
                                    let sdy = if sh_prs { 1.0 } else { 0.0 };
                                    if sh_prs {
                                        fill_rr_dc(sx + 6.0, iy + sdy, sx + sub_w - 6.0, iy + 25.0 + sdy, 6.0, D2D1_COLOR_F { a: prs_bg.a * s_alpha, ..prs_bg });
                                    } else if sh_ht > 0.01 {
                                        fill_rr_dc(sx + 6.0, iy, sx + sub_w - 6.0, iy + 25.0, 6.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: hov_bg.a * sh_ht * s_alpha });
                                    }
                                    draw_text_dc(&sub_item.label, &self.font_ui, sx + 12.0, iy + sdy, sx + sub_w - 12.0, iy + 25.0 + sdy, sub_txt_c);
                                    hits.push(HitRegion {
                                        rect: D2D_RECT_F {
                                            left: sx + 6.0,
                                            top: iy,
                                            right: sx + sub_w - 6.0,
                                            bottom: iy + 25.0,
                                        },
                                        target: HitTarget::CtxRunShellExt(sub_item.command.clone()),
                                    });
                                    iy += 27.0;
                                }
                                unsafe { dc_rt.PopAxisAlignedClip(); }
                            }
                        }
                    }
                    FileCtxSubmenu::MoreExt => {}
                }
            }

            (hits, max_scroll)
        }

        fn draw_unified_menu(
            &mut self,
            state: &LumaFilesState,
            mx: f32,
            my: f32,
            mw: f32,
            items: &[(String, &'static str, bool, bool, bool, HitTarget)],
            top_extra_h: f32,
            bottom_extra_h: f32,
        ) -> (f32, f32) {
            let panel = rgba(0.115, 0.130, 0.165, 0.985);
            let border = rgba(1.0, 1.0, 1.0, 0.14);
            let hover_bg = rgba(1.0, 1.0, 1.0, 0.085);
            let active_bg = rgba(0.36, 0.71, 0.99, 0.22);
            let text_main = rgba(0.95, 0.97, 1.0, 1.0);
            let text_dim = rgba(0.60, 0.66, 0.76, 1.0);
            let accent = rgba(0.36, 0.71, 0.99, 1.0);

            let mut total_h = 16.0 + top_extra_h + bottom_extra_h;
            for (_, _, sep, _, _, _) in items {
                if *sep {
                    total_h += 7.0;
                }
                total_h += 27.0;
            }
            let ml = shell_core::anim::effective_motion_level().min(state.motion_level as u8);
            let (ax, ay, aw, ah, a_alpha) = state.ctx_menu_anim.animated_rect(mx, my, mw, total_h, ml);
            unsafe {
                self.target.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: ax,
                        top: ay,
                        right: (ax + aw).max(ax + 1.0),
                        bottom: (ay + ah).max(ay + 1.0),
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            self.fill_rr(ax, ay, ax + aw, ay + ah, 10.0, D2D1_COLOR_F { a: panel.a * a_alpha, ..panel });
            self.stroke_rr(ax, ay, ax + aw, ay + ah, 10.0, D2D1_COLOR_F { a: border.a * a_alpha, ..border });

            let (hx, hy) = state.hover_pos;
            let mut cy = my + 8.0 + top_extra_h;
            let mut active_row_y = my;
            let has_ctx_icons = items.iter().any(|(_, _, _, _, _, t)| matches!(t, HitTarget::CtxRunShellExt(_)));
            for (lbl, hint, sep, enabled, active, target) in items {
                if *sep {
                    self.draw_line(mx + 10.0, cy + 2.5, mx + mw - 10.0, cy + 2.5, border);
                    cy += 7.0;
                }
                let is_hov = *enabled && hx >= mx + 4.0 && hx <= mx + mw - 4.0 && hy >= cy && hy < cy + 26.0;
                let mht = if *enabled {
                    state.hover_t(Self::rect_hover_key(mx + 4.0, cy, mx + mw - 4.0, cy + 26.0), is_hov)
                } else {
                    0.0
                };
                let is_prs = is_hov && state.pressed_pos.is_some();
                let mdy = if is_prs { 1.0 } else { 0.0 };
                if *active {
                    self.fill_rr(mx + 5.0, cy + mdy, mx + mw - 5.0, cy + 25.0 + mdy, 6.0, if is_prs { rgba(0.24, 0.52, 0.80, 0.34) } else { rgba(active_bg.r, active_bg.g, active_bg.b, active_bg.a + 0.08 * mht) });
                    self.stroke_rr(mx + 5.0, cy + mdy, mx + mw - 5.0, cy + 25.0 + mdy, 6.0, rgba(0.55, 0.82, 1.0, 0.34 + 0.16 * mht));
                    active_row_y = cy;
                } else if mht > 0.01 || is_prs {
                    self.fill_rr(mx + 5.0, cy + mdy, mx + mw - 5.0, cy + 25.0 + mdy, 6.0, if is_prs { rgba(1.0, 1.0, 1.0, 0.04) } else { rgba(hover_bg.r, hover_bg.g, hover_bg.b, hover_bg.a * mht) });
                    self.stroke_rr(mx + 5.0, cy + mdy, mx + mw - 5.0, cy + 25.0 + mdy, 6.0, rgba(1.0, 1.0, 1.0, 0.18 * if is_prs { 1.0 } else { mht }));
                }
                let hint_w = if hint.is_empty() { 0.0 } else { 54.0 };
                let col = if !*enabled { rgba(0.45, 0.50, 0.58, 0.42) } else if *active { accent } else { text_main };
                let text_left = if has_ctx_icons { mx + 34.0 } else { mx + 14.0 };
                if has_ctx_icons {
                    match target {
                        HitTarget::CtxRunShellExt(cmd) => {
                            if let Some(ext) = state.active_ext_verbs.iter().find(|e| e.command == *cmd)
                                && let Some((iw, ih, ref px)) = ext.icon_bgra
                            {
                                let cache_k = format!("__ctxext__{}", ext.id);
                                if !self.icon_cache.contains_key(&cache_k) {
                                    let bmp = unsafe {
                                        let props = D2D1_BITMAP_PROPERTIES {
                                            pixelFormat: D2D1_PIXEL_FORMAT {
                                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                                            },
                                            dpiX: 96.0,
                                            dpiY: 96.0,
                                        };
                                        self.target
                                            .CreateBitmap(
                                                D2D_SIZE_U { width: iw, height: ih },
                                                Some(px.as_ptr() as *const _),
                                                iw * 4,
                                                &props,
                                            )
                                            .ok()
                                    };
                                    self.icon_cache.insert(cache_k.clone(), bmp);
                                }
                                if let Some(Some(bmp)) = self.icon_cache.get(&cache_k) {
                                    let dst = D2D_RECT_F {
                                        left: mx + 11.0,
                                        top: cy + 4.5,
                                        right: mx + 27.0,
                                        bottom: cy + 20.5,
                                    };
                                    unsafe {
                                        self.target.DrawBitmap(
                                            bmp,
                                            Some(&dst),
                                            1.0,
                                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                            None,
                                        );
                                    }
                                }
                            }
                        }
                        HitTarget::CtxAction(act) => {
                            let glyph = match *act {
                                "open" => "↗",
                                "open_in_terminal" => ">_",
                                "open_new_tab" => "+",
                                "cut" => "✂",
                                "copy" => "⧉",
                                "copy_path" => "⎘",
                                "rename" => "✎",
                                "set_alias" => "★",
                                "zip" | "unzip_here" => "🗜",
                                "sendto" => "➤",
                                "delete" => "🗑",
                                "properties" => "ⓘ",
                                "run_as_admin" => "🛡",
                                _ => "",
                            };
                            if !glyph.is_empty() {
                                self.draw_text(glyph, &self.font_center, mx + 9.0, cy, mx + 29.0, cy + 25.0, text_dim);
                            }
                        }
                        _ => {}
                    }
                }
                self.draw_text(lbl, &self.font_ui, text_left, cy, mx + mw - 12.0 - hint_w, cy + 25.0, col);
                if !hint.is_empty() {
                    self.draw_text(hint, &self.font_right, mx + mw - 12.0 - hint_w, cy, mx + mw - 12.0, cy + 25.0, if *active { accent } else { text_dim });
                }
                if *enabled {
                    self.push_hit(mx + 4.0, cy, mx + mw - 4.0, cy + 26.0, target.clone());
                }
                cy += 27.0;
            }
            unsafe { self.target.PopAxisAlignedClip(); }
            (cy, active_row_y)
        }

        fn render_popups(&mut self, state: &LumaFilesState, width: f32, height: f32) {
            let panel = rgba(0.115, 0.130, 0.165, 0.98);
            let border = rgba(1.0, 1.0, 1.0, 0.15);
            let text_main = rgba(0.95, 0.97, 1.0, 1.0);
            let text_dim = rgba(0.65, 0.70, 0.79, 1.0);
            let accent = rgba(0.36, 0.71, 0.99, 1.0);

            match &state.active_popup {
                ActivePopup::None => {}
                ActivePopup::ViewMenu => {
                    let mw = 204.0;
                    let mh = 376.0;
                    let mx = (width - mw - 140.0).max(12.0);
                    let my = 114.0;
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let mut y = my + 8.0;
                    for v in ViewStyle::ALL {
                        let dy = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true);
                        let mark = if state.view_style == v { "● " } else { "   " };
                        self.draw_text(&format!("{mark}{}", v.label()), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_main);
                        self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::ViewPick(v));
                        y += 24.0;
                    }
                    self.draw_line(mx + 10.0, y + 4.0, mx + mw - 10.0, y + 4.0, border);
                    y += 10.0;
                    for (checked, lbl, tgt) in [
                        (state.show_nav_pane, "导航窗格", HitTarget::ToggleNavPane),
                        (state.compact_rows, "紧凑视图", HitTarget::ToggleCompact),
                        (state.show_checkboxes, "项目复选框", HitTarget::ToggleCheckboxes),
                        (state.show_extensions, "文件扩展名", HitTarget::ToggleExtensions),
                        (state.show_hidden, "隐藏的项目", HitTarget::ToggleHidden),
                    ] {
                        let dy = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true);
                        let mark = if checked { "✓ " } else { "   " };
                        self.draw_text(&format!("{mark}{lbl}"), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_main);
                        self.push_hit(mx, y, mx + mw, y + 24.0, tgt);
                        y += 26.0;
                    }
                }
                ActivePopup::SortMenu => {
                    let mw = 188.0;
                    let mh = 374.0;
                    let mx = 420.0f32.min(width - mw - 12.0).max(12.0);
                    let my = 114.0;
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let mut y = my + 8.0;
                    for f in [SortField::Name, SortField::Modified, SortField::FileType, SortField::Size, SortField::Tag] {
                        let dy = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true);
                        let mark = if state.sort_field == f { "● " } else { "   " };
                        self.draw_text(&format!("{mark}{}", f.label()), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_main);
                        self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::SortPick(f));
                        y += 24.0;
                    }
                    self.draw_line(mx + 10.0, y + 4.0, mx + mw - 10.0, y + 4.0, border);
                    y += 10.0;
                    let dy_asc = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true);
                    self.draw_text(if state.sort_asc { "● 递增" } else { "   递增" }, &self.font_ui, mx + 12.0, y + dy_asc, mx + mw - 12.0, y + 24.0 + dy_asc, text_main);
                    self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::SortDir(true));
                    y += 24.0;
                    let dy_desc = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true);
                    self.draw_text(if !state.sort_asc { "● 递减" } else { "   递减" }, &self.font_ui, mx + 12.0, y + dy_desc, mx + mw - 12.0, y + 24.0 + dy_desc, text_main);
                    self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::SortDir(false));
                    y += 26.0;
                    self.draw_line(mx + 10.0, y + 2.0, mx + mw - 10.0, y + 2.0, border);
                    y += 8.0;
                    self.draw_text("分组依据", &self.font_small, mx + 12.0, y, mx + mw - 12.0, y + 20.0, text_dim);
                    y += 20.0;
                    for g in GroupByField::ALL {
                        let dy = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true);
                        let mark = if state.group_by == g { "● " } else { "   " };
                        self.draw_text(&format!("{mark}{}", g.label()), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_main);
                        self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::GroupByPick(g));
                        y += 24.0;
                    }
                }
                ActivePopup::MoreMenu => {
                    let mw = 264.0;
                    let mh = 240.0;
                    let mx = (width - mw - 10.0).max(12.0);
                    let my = 114.0;
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let undo_lbl = match &state.last_undo_label {
                        Some(lbl) => format!("↶ 撤销：{lbl}"),
                        None => "↶ 撤销（暂无可撤销操作）".to_string(),
                    };
                    let items: [(String, &'static str, bool); 8] = [
                        (undo_lbl, "undo", state.last_undo_label.is_some()),
                        ("🗂 跨卷移动备份管理…".to_string(), "cross_vol_backups", true),
                        ("🖥 连接到媒体服务器".to_string(), "media_server", true),
                        ("🌐 添加一个网络位置".to_string(), "add_network", true),
                        ("🖧 映射网络驱动器".to_string(), "map_drive", true),
                        ("⛓ 断开网络驱动器的连接".to_string(), "disconnect_drive", true),
                        ("ℹ 属性".to_string(), "properties", true),
                        ("⚙ 选项（Luma Files 设置）".to_string(), "luma_settings", true),
                    ];
                    let mut y = my + 8.0;
                    for (i, (lbl, act, enabled)) in items.iter().enumerate() {
                        if i == 2 || i == 6 {
                            self.draw_line(mx + 10.0, y, mx + mw - 10.0, y, border);
                            y += 4.0;
                        }
                        let dy = self.draw_popup_row_bg(state, mx, y, mx + mw, y + 26.0, *enabled);
                        self.draw_text(
                            lbl,
                            &self.font_ui,
                            mx + 12.0,
                            y + dy,
                            mx + mw - 10.0,
                            y + 26.0 + dy,
                            if *enabled { text_main } else { text_dim },
                        );
                        if *enabled {
                            self.push_hit(mx, y, mx + mw, y + 26.0, HitTarget::MoreAction(act));
                        }
                        y += 26.0;
                    }
                }
                ActivePopup::TabContextMenu { x, y, tab_idx } => {
                    let (x, y, _ti) = (*x, *y, *tab_idx);
                    let tab_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = vec![
                        ("复制标签页".into(), "", false, true, false, HitTarget::CtxAction("tab_dup")),
                        ("在新窗口中打开".into(), "", false, true, false, HitTarget::CtxAction("tab_new_win")),
                        ("关闭标签页".into(), "Ctrl+W", true, state.tabs.len() > 1, false, HitTarget::CtxAction("tab_close")),
                        ("关闭其他标签页".into(), "", false, state.tabs.len() > 1, false, HitTarget::CtxAction("tab_close_others")),
                        ("关闭右侧标签页".into(), "", false, *tab_idx + 1 < state.tabs.len(), false, HitTarget::CtxAction("tab_close_right")),
                    ];
                    let mw = 196.0;
                    let mx = (x as f32).min(width - mw - 10.0).max(10.0);
                    let my = (y as f32).max(38.0).min(height - 180.0);
                    let _ = self.draw_unified_menu(state, mx, my, mw, &tab_items, 0.0, 0.0);
                }
                ActivePopup::ColumnMenu { x, y } => { let (x, y) = (*x, *y);
                    let mw = 188.0;
                    let mh = 220.0;
                    let mut mx = x as f32;
                    if mx + mw > width - 10.0 {
                        mx = (x as f32 - mw).max(10.0);
                    }
                    let mut my = (y as f32).max(44.0);
                    if my + mh > height - 10.0 {
                        my = (y as f32 - mh).max(44.0);
                    }
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let mut cy = my + 8.0;
                    for (checked, lbl, key) in [
                        (state.visible_cols.modified, "修改日期", "modified"),
                        (state.visible_cols.created, "创建时间", "created"),
                        (state.visible_cols.file_type, "类型", "file_type"),
                        (state.visible_cols.extension, "扩展名", "extension"),
                        (state.visible_cols.size, "大小", "size"),
                        (state.visible_cols.tag, "标记", "tag"),
                    ] {
                        let dy = self.draw_popup_row_bg(state, mx, cy, mx + mw, cy + 26.0, true);
                        let mark = if checked { "✓ " } else { "   " };
                        self.draw_text(&format!("{mark}{lbl}"), &self.font_ui, mx + 12.0, cy + dy, mx + mw - 12.0, cy + 26.0 + dy, text_main);
                        self.push_hit(mx, cy, mx + mw, cy + 26.0, HitTarget::ColToggle(key));
                        cy += 28.0;
                    }
                    self.draw_line(mx + 10.0, cy + 2.0, mx + mw - 10.0, cy + 2.0, border);
                    cy += 8.0;
                    let dy_rst = self.draw_popup_row_bg(state, mx, cy, mx + mw, cy + 26.0, true);
                    self.draw_text("↺ 重置默认列宽", &self.font_ui, mx + 12.0, cy + dy_rst, mx + mw - 12.0, cy + 26.0 + dy_rst, accent);
                    self.push_hit(mx, cy, mx + mw, cy + 26.0, HitTarget::ResetColWidths);
                }
                ActivePopup::EditContextMenu { x, y } => {
                    let (x, y) = (*x, *y);
                    let items = [
                        ("剪切 (Ctrl+X)", "cut"),
                        ("复制 (Ctrl+C)", "copy"),
                        ("粘贴 (Ctrl+V)", "paste"),
                        ("删除", "delete"),
                        ("全选 (Ctrl+A)", "select_all"),
                    ];
                    let mw = 164.0;
                    let mh = (items.len() as f32) * 27.0 + 16.0;
                    let mx = if (x as f32) + mw > width - 10.0 { ((x as f32) - mw).max(10.0) } else { (x as f32).max(10.0) };
                    let my = if (y as f32) + mh > height - 10.0 { ((y as f32) - mh).max(44.0) } else { (y as f32).max(44.0) };
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let mut cy = my + 8.0;
                    for (lbl, act) in items {
                        let dy = self.draw_popup_row_bg(state, mx, cy, mx + mw, cy + 25.0, true);
                        self.draw_text(lbl, &self.font_ui, mx + 12.0, cy + dy, mx + mw - 12.0, cy + 25.0 + dy, text_main);
                        self.push_hit(mx, cy, mx + mw, cy + 25.0, HitTarget::EditCtxAction(act));
                        cy += 27.0;
                    }
                }
                ActivePopup::BlankContextMenu { x, y, submenu, .. } => {
                    let (x, y, submenu) = (*x, *y, *submenu);
                    let has_clip = !state.clipboard_paths.is_empty();
                    let bg_exts: Vec<_> = state
                        .shell_ext_catalog
                        .background
                        .iter()
                        .filter(|e| state.ctx_menu_cfg.is_ext_enabled(&e.id))
                        .take(4)
                        .collect();
                    let mut menu_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = vec![
                        ("查看".into(), "▸", false, true, submenu == Some(BlankSubmenu::View), HitTarget::BlankAction("view")),
                        ("排序方式".into(), "▸", false, true, submenu == Some(BlankSubmenu::Sort), HitTarget::BlankAction("sort")),
                        ("分组依据".into(), "▸", false, true, submenu == Some(BlankSubmenu::GroupBy), HitTarget::BlankAction("group_by")),
                        ("刷新".into(), "F5", false, true, false, HitTarget::BlankAction("refresh")),
                        ("新建".into(), "▸", true, true, submenu == Some(BlankSubmenu::New), HitTarget::BlankAction("new_menu")),
                        ("粘贴".into(), "Ctrl+V", false, has_clip, false, HitTarget::BlankAction("paste")),
                        ("在终端中打开".into(), "", false, true, false, HitTarget::BlankAction("open_terminal")),
                    ];
                    for (ei, ext) in bg_exts.iter().enumerate() {
                        menu_items.push((ext.label.clone(), "", ei == 0, true, false, HitTarget::CtxRunShellExt(ext.command.clone())));
                    }
                    menu_items.push(("全选".into(), "Ctrl+A", true, true, false, HitTarget::BlankAction("select_all")));
                    menu_items.push(("反选".into(), "", false, true, false, HitTarget::BlankAction("invert_sel")));
                    menu_items.push(("属性".into(), "Alt+Enter", true, true, false, HitTarget::BlankAction("properties")));

                    let mw = 216.0;
                    let est_mh = (menu_items.len() as f32) * 27.0 + 44.0;
                    let mx = if (x as f32) + mw > width - 10.0 { ((x as f32) - mw).max(10.0) } else { (x as f32).max(10.0) };
                    let my = if (y as f32) + est_mh > height - 10.0 { ((y as f32) - est_mh).max(44.0) } else { (y as f32).max(44.0) };
                    let (_, sub_anchor_y) = self.draw_unified_menu(state, mx, my, mw, &menu_items, 0.0, 0.0);
                    if let Some(sub) = submenu {
                        match sub {
                            BlankSubmenu::View => {
                                let sw = 188.0;
                                let sh = (ViewStyle::ALL.len() as f32) * 25.0 + 16.0;
                                let sx = if mx + mw + 4.0 + sw <= width - 8.0 { mx + mw + 4.0 } else { (mx - sw - 4.0).max(8.0) };
                                let sy2 = sub_anchor_y.min((height - sh - 10.0).max(44.0));
                                self.fill_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, panel);
                                self.stroke_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, border);
                                let mut iy = sy2 + 8.0;
                                for v in ViewStyle::ALL {
                                    let dy = self.draw_popup_row_bg(state, sx, iy, sx + sw, iy + 24.0, true);
                                    let mark = if state.view_style == v { "● " } else { "   " };
                                    self.draw_text(&format!("{mark}{}", v.label()), &self.font_ui, sx + 12.0, iy + dy, sx + sw - 12.0, iy + 24.0 + dy, text_main);
                                    self.push_hit(sx, iy, sx + sw, iy + 24.0, HitTarget::ViewPick(v));
                                    iy += 25.0;
                                }
                            }
                            BlankSubmenu::Sort => {
                                let sw = 176.0;
                                let fields = [
                                    (SortField::Name, "名称"),
                                    (SortField::Modified, "修改日期"),
                                    (SortField::FileType, "类型"),
                                    (SortField::Size, "大小"),
                                    (SortField::Tag, "标记"),
                                ];
                                let sh = (fields.len() as f32) * 26.0 + 16.0;
                                let sx = if mx + mw + 4.0 + sw <= width - 8.0 { mx + mw + 4.0 } else { (mx - sw - 4.0).max(8.0) };
                                let sy2 = sub_anchor_y.min((height - sh - 10.0).max(44.0));
                                self.fill_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, panel);
                                self.stroke_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, border);
                                let mut iy = sy2 + 8.0;
                                for (sf, lbl) in fields {
                                    let dy = self.draw_popup_row_bg(state, sx, iy, sx + sw, iy + 24.0, true);
                                    let mark = if state.sort_field == sf { if state.sort_asc { "↑ " } else { "↓ " } } else { "   " };
                                    self.draw_text(&format!("{mark}{lbl}"), &self.font_ui, sx + 12.0, iy + dy, sx + sw - 12.0, iy + 24.0 + dy, text_main);
                                    self.push_hit(sx, iy, sx + sw, iy + 24.0, HitTarget::SortPick(sf));
                                    iy += 26.0;
                                }
                            }
                            BlankSubmenu::GroupBy => {
                                let sw = 176.0;
                                let sh = (GroupByField::ALL.len() as f32) * 26.0 + 16.0;
                                let sx = if mx + mw + 4.0 + sw <= width - 8.0 { mx + mw + 4.0 } else { (mx - sw - 4.0).max(8.0) };
                                let sy2 = sub_anchor_y.min((height - sh - 10.0).max(44.0));
                                self.fill_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, panel);
                                self.stroke_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, border);
                                let mut iy = sy2 + 8.0;
                                for gf in GroupByField::ALL {
                                    let dy = self.draw_popup_row_bg(state, sx, iy, sx + sw, iy + 24.0, true);
                                    let mark = if state.group_by == gf { "● " } else { "   " };
                                    self.draw_text(&format!("{mark}{}", gf.label()), &self.font_ui, sx + 12.0, iy + dy, sx + sw - 12.0, iy + 24.0 + dy, text_main);
                                    self.push_hit(sx, iy, sx + sw, iy + 24.0, HitTarget::GroupByPick(gf));
                                    iy += 26.0;
                                }
                            }
                            BlankSubmenu::New => {
                                let items = [
                                    ("📁 文件夹", "folder"),
                                    ("📄 文本文档 (.txt)", "txt"),
                                    ("📝 Markdown 文档 (.md)", "md"),
                                    ("📋 JSON 文件 (.json)", "json"),
                                    ("🔗 快捷方式 (.url)", "url"),
                                    ("🗜 ZIP 压缩包 (.zip)", "zip"),
                                ];
                                let sw = 212.0;
                                let sh = (items.len() as f32) * 27.0 + 16.0;
                                let sx = if mx + mw + 4.0 + sw <= width - 8.0 { mx + mw + 4.0 } else { (mx - sw - 4.0).max(8.0) };
                                let sy2 = sub_anchor_y.min((height - sh - 10.0).max(44.0));
                                self.fill_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, panel);
                                self.stroke_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, border);
                                let mut iy = sy2 + 8.0;
                                for (lbl, kind) in items {
                                    let dy = self.draw_popup_row_bg(state, sx, iy, sx + sw, iy + 25.0, true);
                                    self.draw_text(lbl, &self.font_ui, sx + 12.0, iy + dy, sx + sw - 12.0, iy + 25.0 + dy, text_main);
                                    self.push_hit(sx, iy, sx + sw, iy + 25.0, HitTarget::NewItem(kind));
                                    iy += 27.0;
                                }
                            }
                        }
                    }
                }
                ActivePopup::NewMenu { x, y } => {
                    let (x, y) = (*x, *y);
                    let items = [
                        ("📁 文件夹", "folder"),
                        ("📄 文本文档 (.txt)", "txt"),
                        ("📝 Markdown 文档 (.md)", "md"),
                        ("📋 JSON 文件 (.json)", "json"),
                        ("🔗 快捷方式 (.url)", "url"),
                        ("🗜 ZIP 压缩包 (.zip)", "zip"),
                    ];
                    let mw = 212.0;
                    let mh = (items.len() as f32) * 27.0 + 16.0;
                    let mx = if (x as f32) + mw > width - 10.0 { ((x as f32) - mw).max(10.0) } else { (x as f32).max(10.0) };
                    let my = if (y as f32) + mh > height - 10.0 { ((y as f32) - mh).max(44.0) } else { (y as f32).max(44.0) };
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let mut cy = my + 8.0;
                    for (lbl, kind) in items {
                        let dy = self.draw_popup_row_bg(state, mx, cy, mx + mw, cy + 25.0, true);
                        self.draw_text(lbl, &self.font_ui, mx + 12.0, cy + dy, mx + mw - 12.0, cy + 25.0 + dy, text_main);
                        self.push_hit(mx, cy, mx + mw, cy + 25.0, HitTarget::NewItem(kind));
                        cy += 27.0;
                    }
                }
                ActivePopup::SidebarContextMenu { x, y, path, label } => { let (x, y) = (*x, *y);
                    let is_this_pc = path.eq_ignore_ascii_case("shell:ThisPc");
                    let is_recycle = path.eq_ignore_ascii_case("shell:RecycleBinFolder");
                    let is_network = path.eq_ignore_ascii_case("shell:NetworkPlacesFolder");
                    let mut items: Vec<(String, &'static str)> = vec![
                        (format!("打开 {label}"), "open"),
                    ];
                    if !is_recycle && !is_network {
                        items.push(("在新标签页中打开".to_string(), "open_new_tab"));
                    }
                    if !is_this_pc && !is_recycle && !is_network {
                        items.push(("复制路径".to_string(), "copy_path"));
                    }
                    let is_drive_root = path.len() >= 2 && path.as_bytes()[1] == b':' && path.len() <= 3;
                    if is_recycle {
                        items.push(("清空回收站…".to_string(), "empty_recycle"));
                    } else if is_drive_root {
                        items.push(("清空此驱动器回收站…".to_string(), "empty_recycle"));
                    }
                    items.push(("属性".to_string(), "properties"));

                    let mw = 196.0;
                    let mh = (items.len() as f32) * 27.0 + 16.0;
                    let mx = if (x as f32) + mw > width - 10.0 { ((x as f32) - mw).max(10.0) } else { (x as f32).max(10.0) };
                    let my = if (y as f32) + mh > height - 10.0 { ((y as f32) - mh).max(44.0) } else { (y as f32).max(44.0) };
                    self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border);
                    let mut cy = my + 8.0;
                    for (lbl, act) in items {
                        self.draw_text(&lbl, &self.font_ui, mx + 12.0, cy, mx + mw - 12.0, cy + 25.0, text_main);
                        self.push_hit(mx, cy, mx + mw, cy + 25.0, HitTarget::SidebarCtxAction(act));
                        cy += 27.0;
                    }
                }
                ActivePopup::ContextMenu { .. } => {
                    // Rendered on the independent topmost floating layered overlay window (unbounded by main window).
                }
                #[allow(unreachable_patterns)]
                ActivePopup::ContextMenu { x, y, pane, submenu } => {
                    let (x, y, pane, submenu) = (*x, *y, *pane, *submenu);
                    let p = state.current_tab().pane(pane);
                    let sel_cnt = p.selected_paths.len();
                    let primary_is_dir = p
                        .primary_selected
                        .as_ref()
                        .and_then(|sp| p.entries.iter().find(|e| e.full_path.to_string_lossy() == sp.as_str()))
                        .map(|r| r.is_dir)
                        .unwrap_or(false);
                    let cfg = &state.ctx_menu_cfg;
                    let primary_ext = p
                        .primary_selected
                        .as_ref()
                        .and_then(|sp| std::path::Path::new(sp).extension())
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let ext_pool = if primary_is_dir {
                        &state.shell_ext_catalog.directory
                    } else {
                        &state.shell_ext_catalog.file
                    };
                    let has_live_icom = state
                        .active_ext_verbs
                        .iter()
                        .any(|e| e.command.starts_with("icom:") || e.command.starts_with("ecmd:"));
                    let mut enabled_exts: Vec<_> = if !cfg.load_shell_extensions || state.ctx_menu_loading_exts {
                        Vec::new()
                    } else if has_live_icom {
                        // Live IContextMenu + Packaged IExplorerCommand already contain every registered Shell
                        // extension with its true localized Windows title — no raw registry key clutter!
                        state
                            .active_ext_verbs
                            .iter()
                            .filter(|e| cfg.is_ext_enabled(&e.id))
                            .collect()
                    } else {
                        state
                            .active_ext_verbs
                            .iter()
                            .chain(ext_pool.iter())
                            .filter(|e| cfg.is_ext_enabled(&e.id))
                            .collect()
                    };
                    enabled_exts.dedup_by(|a, b| a.command.eq_ignore_ascii_case(&b.command));
                    let has_sendto = cfg.show_sendto && !state.shell_ext_catalog.send_to.is_empty();

                    let mut items: Vec<(String, &'static str, Option<FileCtxSubmenu>)> = Vec::new();
                    for key in &cfg.item_order {
                        match key.as_str() {
                            "open" if sel_cnt <= 1 => items.push(("打开".into(), "open", None)),
                            "open_with" if sel_cnt <= 1 && !primary_is_dir && cfg.show_open_with => {
                                items.push(("打开方式…".into(), "open_with", None));
                            }
                            "open_new_tab" if sel_cnt <= 1 && primary_is_dir && cfg.show_new_tab => {
                                items.push(("在新标签页中打开".into(), "open_new_tab", None));
                            }
                            "cut" => items.push((if sel_cnt > 1 { format!("剪切 ({sel_cnt} 项)") } else { "剪切".into() }, "cut", None)),
                            "copy" => items.push((if sel_cnt > 1 { format!("复制 ({sel_cnt} 项)") } else { "复制".into() }, "copy", None)),
                            "copy_path" if cfg.show_copy_path => {
                                items.push((if sel_cnt > 1 { "复制所有路径".into() } else { "复制路径".into() }, "copy_path", None));
                            }
                            "rename" if sel_cnt <= 1 => {
                                items.push(("重命名 (F2)".into(), "rename", None));
                                items.push(("设置别名 / 注释…".into(), "set_alias", None));
                            }
                            "zip" if cfg.show_zip => items.push(("压缩为 ZIP".into(), "zip", None)),
                            "sendto" if has_sendto => items.push(("发送到 ▸".into(), "sendto", Some(FileCtxSubmenu::SendTo))),
                            "delete" => items.push((if sel_cnt > 1 { format!("删除 ({sel_cnt} 项)") } else { "删除".into() }, "delete", None)),
                            "properties" => items.push(("属性".into(), "properties", None)),
                            _ => {}
                        }
                    }
                    // Enabled third-party Shell extensions are inlined directly into the main menu below.

                    // File-type-specific native actions (Windows Shell scenario differentiation!)
                    if sel_cnt == 1 {
                        if primary_is_dir {
                            items.insert(1.min(items.len()), ("在终端中打开".into(), "open_in_terminal", None));
                        } else if matches!(primary_ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
                            items.insert(1.min(items.len()), ("设置为桌面背景".into(), "set_wallpaper", None));
                        } else if primary_ext == "zip" {
                            items.insert(1.min(items.len()), ("全部提取到当前目录".into(), "unzip_here", None));
                        } else if matches!(primary_ext.as_str(), "exe" | "msi" | "bat" | "cmd" | "ps1") {
                            items.insert(1.min(items.len()), ("以管理员身份运行".into(), "run_as_admin", None));
                        }
                    }

                    let quick_bar_h = 38.0;
                    let tag_h = if cfg.show_tags_row { 36.0 } else { 0.0 };
                    let fixed_builtin_h = 20.0 + quick_bar_h + tag_h + (items.len() as f32) * 27.0 + 42.0;
                    let avail_ext_h = (height - 56.0 - fixed_builtin_h).max(0.0);
                    let max_inline_exts = if (enabled_exts.len() as f32) * 27.0 <= avail_ext_h {
                        enabled_exts.len()
                    } else {
                        (((avail_ext_h - 27.0).max(0.0)) / 27.0).floor() as usize
                    };
                    let mut unified_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = Vec::new();
                    let mut exts_inserted = false;
                    let push_inline_exts = |out: &mut Vec<(String, &'static str, bool, bool, bool, HitTarget)>| {
                        if state.ctx_menu_loading_exts && enabled_exts.is_empty() {
                            out.push((
                                "正在加载系统扩展…".to_string(),
                                "",
                                !out.is_empty(),
                                false,
                                false,
                                HitTarget::CtxAction("noop"),
                            ));
                            return;
                        }
                        for (ei, ext) in enabled_exts.iter().take(max_inline_exts).enumerate() {
                            let has_sub = ext.label.ends_with(" ▸");
                            let lbl = ext.label.trim_end_matches(" ▸").to_string();
                            out.push((
                                lbl,
                                if has_sub { "▸" } else { "" },
                                ei == 0 && !out.is_empty(),
                                true,
                                false,
                                HitTarget::CtxRunShellExt(ext.command.clone()),
                            ));
                        }
                        if enabled_exts.len() > max_inline_exts {
                            let rem = enabled_exts.len() - max_inline_exts;
                            out.push((
                                format!("更多扩展选项 ({rem})"),
                                "▸",
                                max_inline_exts == 0 && !out.is_empty(),
                                true,
                                submenu == Some(FileCtxSubmenu::MoreExt),
                                HitTarget::CtxAction("more_ext"),
                            ));
                        }
                    };
                    for (idx, (lbl, act, sub_tag)) in items.iter().enumerate() {
                        if !exts_inserted && !enabled_exts.is_empty() && matches!(*act, "delete" | "properties") {
                            push_inline_exts(&mut unified_items);
                            exts_inserted = true;
                        }
                        let sep = idx > 0 && matches!(*act, "cut" | "rename" | "sendto" | "delete" | "properties");
                        let hint = match *act {
                            "cut" => "Ctrl+X",
                            "copy" => "Ctrl+C",
                            "rename" => "F2",
                            "delete" => "Del",
                            "properties" => "Alt+Enter",
                            "sendto" => "▸",
                            _ => "",
                        };
                        let clean_lbl = lbl.trim_end_matches(" ▸").to_string();
                        unified_items.push((
                            clean_lbl,
                            hint,
                            sep,
                            true,
                            sub_tag.is_some() && *sub_tag == submenu,
                            HitTarget::CtxAction(act),
                        ));
                    }
                    if !exts_inserted && (!enabled_exts.is_empty() || state.ctx_menu_loading_exts) {
                        push_inline_exts(&mut unified_items);
                    }
                    let mw = 276.0;
                    let mut eff_tag_h = tag_h;
                    let compute_menu_h = |list: &[(String, &'static str, bool, bool, bool, HitTarget)], th: f32| -> f32 {
                        let seps = list.iter().filter(|(_, _, s, _, _, _)| *s).count() as f32;
                        16.0 + quick_bar_h + th + (list.len() as f32) * 27.0 + seps * 7.0
                    };
                    let max_menu_h = (height - 16.0).max(200.0);
                    // Adaptive compact mode for 400–500px windows:
                    // Step 1: drop redundant text rows already present in the 4-button top Quick Bar (cut/copy/rename/delete).
                    if compute_menu_h(&unified_items, eff_tag_h) > max_menu_h {
                        unified_items.retain(|(_, _, _, _, _, t)| {
                            !matches!(t, HitTarget::CtxAction("cut" | "copy" | "rename" | "delete"))
                        });
                    }
                    // Step 2: if still taller than window (e.g. 400px), hide optional tag bar and secondary items
                    // while ALWAYS preserving open, sendto, more_ext, and properties!
                    if compute_menu_h(&unified_items, eff_tag_h) > max_menu_h {
                        eff_tag_h = 0.0;
                    }
                    if compute_menu_h(&unified_items, eff_tag_h) > max_menu_h {
                        unified_items.retain(|(_, _, _, _, _, t)| {
                            !matches!(t, HitTarget::CtxAction("set_alias" | "zip" | "copy_path" | "open_new_tab"))
                        });
                    }
                    let est_mh = compute_menu_h(&unified_items, eff_tag_h);
                    let min_top = if est_mh > height - 54.0 { 8.0 } else { 44.0 };
                    let mx = if (x as f32) + mw > width - 10.0 { ((x as f32) - mw).max(10.0) } else { (x as f32).max(10.0) };
                    let my = if (y as f32) + est_mh > height - 8.0 {
                        (height - est_mh - 8.0).max(min_top)
                    } else {
                        (y as f32).max(min_top)
                    };
                    let (mut cy, sub_anchor_y) = self.draw_unified_menu(state, mx, my, mw, &unified_items, quick_bar_h, eff_tag_h);

                    // Windows 11 Quick-Action top icon bar
                    let qy = my + 8.0;
                    let qbtns: [(&str, &'static str, bool); 4] = [
                        ("✂ 剪切", "cut", true),
                        ("⧉ 复制", "copy", true),
                        ("✎ 重命名", "rename", sel_cnt <= 1),
                        ("🗑 删除", "delete", true),
                    ];
                    let bw = (mw - 20.0 - 12.0) / 4.0;
                    let mut bx = mx + 10.0;
                    let (hx, hy) = state.hover_pos;
                    for (qlbl, qact, qen) in qbtns {
                        let qhov = qen && hx >= bx && hx <= bx + bw && hy >= qy && hy <= qy + 28.0;
                        self.fill_rr(bx, qy, bx + bw, qy + 28.0, 6.0, if qhov { rgba(1.0, 1.0, 1.0, 0.12) } else { rgba(1.0, 1.0, 1.0, 0.045) });
                        self.draw_text(qlbl, &self.font_center, bx, qy, bx + bw, qy + 28.0, if qen { text_main } else { text_dim });
                        if qen {
                            self.push_hit(bx, qy, bx + bw, qy + 28.0, HitTarget::CtxAction(qact));
                        }
                        bx += bw + 4.0;
                    }
                    self.draw_line(mx + 10.0, qy + 33.0, mx + mw - 10.0, qy + 33.0, border);

                    if eff_tag_h > 0.0 {
                        self.draw_line(mx + 10.0, cy + 2.0, mx + mw - 10.0, cy + 2.0, border);
                        cy += 8.0;
                        self.draw_text("标记：", &self.font_small, mx + 12.0, cy, mx + 52.0, cy + 24.0, text_dim);
                        let mut tx = mx + 54.0;
                        for tag in FileTag::ALL {
                            let (tr, tg_c, tb) = tag.color_rgb();
                            self.fill_rr(tx, cy + 5.0, tx + 14.0, cy + 19.0, 7.0, rgba(tr, tg_c, tb, 1.0));
                            self.push_hit(tx - 2.0, cy + 2.0, tx + 16.0, cy + 22.0, HitTarget::CtxSetTag(Some(tag)));
                            tx += 22.0;
                        }
                        self.draw_text("清除", &self.font_small, tx + 4.0, cy, mx + mw - 10.0, cy + 24.0, accent);
                        self.push_hit(tx + 2.0, cy, mx + mw - 8.0, cy + 24.0, HitTarget::CtxSetTag(None));
                    }
                    // Cascade Level-2 Submenu for SendTo / Shell Extensions!
                    if let Some(sub) = submenu {
                        match sub {
                            FileCtxSubmenu::SendTo => {
                                let st_list = &state.shell_ext_catalog.send_to;
                                let sw = 210.0;
                                let sh = (st_list.len().max(1) as f32) * 26.0 + 16.0;
                                let sx = if mx + mw + 4.0 + sw <= width - 8.0 { mx + mw + 4.0 } else { (mx - sw - 4.0).max(8.0) };
                                let sy2 = sub_anchor_y.min((height - sh - 10.0).max(44.0));
                                self.fill_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, panel);
                                self.stroke_rr(sx, sy2, sx + sw, sy2 + sh, 10.0, border);
                                let mut iy = sy2 + 8.0;
                                for (idx, item) in st_list.iter().enumerate() {
                                    self.draw_text(&item.label, &self.font_ui, sx + 12.0, iy, sx + sw - 12.0, iy + 24.0, text_main);
                                    self.push_hit(sx, iy, sx + sw, iy + 24.0, HitTarget::CtxRunSendTo(idx));
                                    iy += 26.0;
                                }
                            }
                            FileCtxSubmenu::MoreExt => {
                                let overflow_slice = if max_inline_exts < enabled_exts.len() {
                                    &enabled_exts[max_inline_exts..]
                                } else {
                                    &enabled_exts[..]
                                };
                                // Reserve space for top/bottom padding (16px) + separator (7px) + "显示更多原生选项…" (27px)
                                // and, when paginated, 1 extra row (27px) for the pager button so ZERO items are omitted.
                                let avail_sub_h = (height - 54.0).max(54.0);
                                let raw_cap = (((avail_sub_h - 50.0).max(0.0)) / 27.0).floor() as usize;
                                let needs_paging = overflow_slice.len() > raw_cap && raw_cap >= 2;
                                let page_size = if needs_paging { (raw_cap - 1).max(1) } else { raw_cap.max(1) };
                                let total_pages = overflow_slice.len().div_ceil(page_size).max(1);
                                let cur_page = if needs_paging { state.ctx_more_ext_page % total_pages } else { 0 };
                                let start_i = cur_page * page_size;
                                let page_slice = if start_i < overflow_slice.len() {
                                    &overflow_slice[start_i..(start_i + page_size).min(overflow_slice.len())]
                                } else {
                                    &overflow_slice[..0]
                                };
                                let mut sub_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = page_slice
                                    .iter()
                                    .map(|ext| {
                                        let has_sub = ext.label.ends_with(" ▸");
                                        let lbl = ext.label.trim_end_matches(" ▸").to_string();
                                        (
                                            lbl,
                                            if has_sub { "▸" } else { "" },
                                            false,
                                            true,
                                            false,
                                            HitTarget::CtxRunShellExt(ext.command.clone()),
                                        )
                                    })
                                    .collect();
                                if needs_paging {
                                    sub_items.push((
                                        format!("下一页 ({}/{})", cur_page + 1, total_pages),
                                        "↻",
                                        true,
                                        true,
                                        false,
                                        HitTarget::CtxAction("more_ext_next_page"),
                                    ));
                                }
                                sub_items.push((
                                    "显示更多原生选项…".to_string(),
                                    "▸",
                                    !sub_items.is_empty() && !needs_paging,
                                    true,
                                    false,
                                    HitTarget::CtxRunShellExt("shellex:native".to_string()),
                                ));
                                let sw = 264.0;
                                let sep_cnt = sub_items.iter().filter(|(_, _, s, _, _, _)| *s).count() as f32;
                                let sh = 16.0 + (sub_items.len() as f32) * 27.0 + sep_cnt * 7.0;
                                let sx = if mx + mw + 4.0 + sw <= width - 8.0 { mx + mw + 4.0 } else { (mx - sw - 4.0).max(8.0) };
                                let sy2 = sub_anchor_y.min((height - sh - 10.0).max(44.0));
                                let _ = self.draw_unified_menu(state, sx, sy2, sw, &sub_items, 0.0, 0.0);
                            }
                            FileCtxSubmenu::ExtSub(_) => {}
                        }
                    }
                }
                ActivePopup::OpenWithModal => {
                    if let Some(m) = &state.open_with {
                        let mw = 420.0;
                        let mh = 360.0;
                        let mx = (width - mw) * 0.5;
                        let my = (height - mh) * 0.5;
                        self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                        self.fill_rr(0.0, 0.0, width, height, 0.0, rgba(0.0, 0.0, 0.0, 0.45));
                        let (_amx, _amy, amw, amh, _ma) = state.modal_anim.animated_rect(
                        mx, my, mw, mh, shell_core::anim::effective_motion_level().min(state.motion_level as u8),
                    );
                    let msc = if state.modal_anim.active { (amw / mw.max(1.0)).clamp(0.86, 1.0) } else { 1.0 };
                    let (dmx, dmy, dmw, dmh) = if (msc - 1.0).abs() > 0.002 {
                        let cxm = mx + mw * 0.5;
                        let cym = my + mh * 0.5;
                        let w2 = mw * msc;
                        let h2 = mh * msc;
                        (cxm - w2 * 0.5, cym - h2 * 0.5, w2, h2)
                    } else {
                        (mx, my, mw, mh)
                    };
                    let _ = amh;
                    self.fill_rr(dmx, dmy, dmx + dmw, dmy + dmh, 14.0, panel);
                        self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                        self.stroke_rr(mx, my, mx + mw, my + mh, 14.0, border);
                        self.draw_text(&format!("打开方式 — {}", m.file_name), &self.font_ui_bold, mx + 16.0, my + 12.0, mx + mw - 40.0, my + 36.0, text_main);
                        let (ow_ch, ow_cp) = self.modal_btn_state(state, mx + mw - 46.0, my, mx + mw, my + 32.0);
                        if ow_ch || ow_cp {
                            self.fill_rr(mx + mw - 46.0, my, mx + mw, my + 32.0, 0.0, if ow_cp { rgba(0.690, 0.149, 0.102, 1.0) } else { rgba(0.769, 0.169, 0.110, 1.0) });
                        }
                        let ocx = mx + mw - 23.0;
                        let ocy = my + 16.0;
                        let ocol = if ow_ch || ow_cp { rgba(1.0, 1.0, 1.0, 1.0) } else { text_dim };
                        self.draw_line_w(ocx - 5.0, ocy - 5.0, ocx + 5.0, ocy + 5.0, 1.1, ocol);
                        self.draw_line_w(ocx + 5.0, ocy - 5.0, ocx - 5.0, ocy + 5.0, 1.1, ocol);
                        self.push_hit(mx + mw - 46.0, my, mx + mw, my + 32.0, HitTarget::OpenWithClose);
                        let mut cy = my + 44.0;
                        if m.stale_token {
                            self.fill_rr(mx + 16.0, cy, mx + mw - 16.0, cy + 30.0, 6.0, rgba(0.98, 0.75, 0.14, 0.18));
                            self.draw_text("候选令牌已过期，点此刷新", &self.font_center, mx + 16.0, cy, mx + mw - 16.0, cy + 30.0, rgba(0.98, 0.85, 0.4, 1.0));
                            self.push_hit(mx + 16.0, cy, mx + mw - 16.0, cy + 30.0, HitTarget::OpenWithRefresh);
                            cy += 38.0;
                        }
                        for ch in m.candidates.iter().take(6) {
                            self.fill_rr(mx + 16.0, cy, mx + mw - 16.0, cy + 34.0, 7.0, rgba(1.0, 1.0, 1.0, 0.05));
                            let tag = if ch.is_default { " [默认]" } else if ch.recommended { " [推荐]" } else { "" };
                            self.draw_text(&format!("{}{tag}", ch.display_name), &self.font_ui, mx + 26.0, cy, mx + mw - 26.0, cy + 34.0, text_main);
                            self.push_hit(mx + 16.0, cy, mx + mw - 16.0, cy + 34.0, HitTarget::OpenWithChoice(ch.row_id));
                            cy += 40.0;
                        }
                        let btn_y = my + mh - 42.0;
                        self.fill_rr(mx + mw - 168.0, btn_y, mx + mw - 16.0, btn_y + 30.0, 7.0, rgba(0.36, 0.71, 0.99, 0.18));
                        self.draw_text("在系统设置中更改默认…", &self.font_center, mx + mw - 168.0, btn_y, mx + mw - 16.0, btn_y + 30.0, accent);
                        self.push_hit(mx + mw - 168.0, btn_y, mx + mw - 16.0, btn_y + 30.0, HitTarget::OpenWithDefaultSettings);
                    }
                }
                ActivePopup::QuickLookModal => {
                    let mw = (width * 0.72).min(780.0);
                    let mh = (height * 0.76).min(540.0);
                    let mx = (width - mw) * 0.5;
                    let my = (height - mh) * 0.5;
                    let ql_ml = shell_core::anim::effective_motion_level().min(state.motion_level as u8);
                    let (_amx, _amy, _amw, _amh, ma) = state.modal_anim.animated_rect(mx, my, mw, mh, ql_ml);
                    let t_ql = state.modal_anim.progress.value.clamp(0.0, 1.0);
                    let msc = if state.modal_anim.active && ql_ml > 0 {
                        (0.60 + 0.40 * t_ql).clamp(0.60, 1.0)
                    } else {
                        1.0
                    };
                    let ql_alpha = if state.modal_anim.active && ql_ml > 0 {
                        ma.clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                    self.fill_rr(0.0, 0.0, width, height, 0.0, rgba(0.0, 0.0, 0.0, 0.52 * ql_alpha));
                    let ql_xform = (msc - 1.0).abs() > 0.002;
                    let ql_layer_on = ql_alpha < 0.995;
                    let mut saved_ql_mat = Default::default();
                    if ql_xform || ql_layer_on {
                        unsafe { self.target.GetTransform(&mut saved_ql_mat); }
                    }
                    if ql_xform {
                        // r142: Zoom directly out of the selected file icon's client-space position (ox, oy)
                        let ox = if state.modal_anim.origin_x > 1.0 {
                            state.modal_anim.origin_x.clamp(0.0, width)
                        } else {
                            mx + mw * 0.5
                        };
                        let oy = if state.modal_anim.origin_y > 1.0 {
                            state.modal_anim.origin_y.clamp(0.0, height)
                        } else {
                            my + mh * 0.5
                        };
                        let mut mat = saved_ql_mat;
                        mat.M11 = msc;
                        mat.M12 = 0.0;
                        mat.M21 = 0.0;
                        mat.M22 = msc;
                        mat.M31 = ox * (1.0 - msc);
                        mat.M32 = oy * (1.0 - msc);
                        unsafe { self.target.SetTransform(&mat); }
                    }
                    let _ql_layer_guard = if ql_layer_on {
                        unsafe {
                            if let Ok(layer) = self.target.CreateLayer(None) {
                                let params = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                                    contentBounds: D2D_RECT_F { left: mx - 4.0, top: my - 4.0, right: mx + mw + 4.0, bottom: my + mh + 4.0 },
                                    geometricMask: std::mem::ManuallyDrop::new(None),
                                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                    maskTransform: saved_ql_mat,
                                    opacity: ql_alpha,
                                    opacityBrush: std::mem::ManuallyDrop::new(None),
                                    layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                                };
                                self.target.PushLayer(&params, &layer);
                                Some(layer)
                            } else {
                                None
                            }
                        }
                    } else {
                        None
                    };
                    self.fill_rr(mx, my, mx + mw, my + mh, 14.0, panel);
                    self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 14.0, border);
                    let title = if state.quick_look_hold_mode {
                        "快速预览（松开空格键自动关闭）"
                    } else {
                        "快速预览（按空格或 Esc 关闭）"
                    };
                    self.draw_text(title, &self.font_ui_bold, mx + 16.0, my + 12.0, mx + mw - 40.0, my + 36.0, text_main);
                    let (ql_ch, ql_cp) = self.modal_btn_state(state, mx + mw - 46.0, my, mx + mw, my + 32.0);
                    if ql_ch || ql_cp {
                        self.fill_rr(mx + mw - 46.0, my, mx + mw, my + 32.0, 0.0, if ql_cp { rgba(0.690, 0.149, 0.102, 1.0) } else { rgba(0.769, 0.169, 0.110, 1.0) });
                    }
                    let qcx = mx + mw - 23.0;
                    let qcy = my + 16.0;
                    let qcol = if ql_ch || ql_cp { rgba(1.0, 1.0, 1.0, 1.0) } else { text_dim };
                    self.draw_line_w(qcx - 5.0, qcy - 5.0, qcx + 5.0, qcy + 5.0, 1.1, qcol);
                    self.draw_line_w(qcx + 5.0, qcy - 5.0, qcx - 5.0, qcy + 5.0, 1.1, qcol);
                    self.push_hit(mx + mw - 46.0, my, mx + mw, my + 32.0, HitTarget::QuickLookClose);

                    let ql_body = match &state.preview {
                        PreviewContentUi::Folder { folder_count, file_count, preview_entries } => {
                            let mut lines = vec![format!(
                                "📁 文件夹 · 共 {} 项（{} 个文件夹，{} 个文件）",
                                folder_count + file_count,
                                folder_count,
                                file_count
                            )];
                            for (ename, is_d) in preview_entries.iter().take(22) {
                                lines.push(format!("{} {ename}", if *is_d { "📁" } else { "📄" }));
                            }
                            lines.join("\n")
                        }
                        PreviewContentUi::Text { text, .. } => text.chars().take(2400).collect(),
                        PreviewContentUi::Archive { entries, total_entries } => {
                            format!("压缩包 ({total_entries} 项)\n{}", entries.iter().take(24).cloned().collect::<Vec<_>>().join("\n"))
                        }
                        PreviewContentUi::Image { width, height, pdf_page, pdf_page_count, .. } => {
                            if let Some(total) = pdf_page_count {
                                format!("PDF 第 {}/{} 页 ({width}×{height})", pdf_page + 1, total)
                            } else {
                                format!("图像 ({width}×{height})")
                            }
                        }
                        PreviewContentUi::Unavailable(msg) => msg.clone(),
                        _ => "当前项目暂无扩展预览。".to_string(),
                    };
                    if let PreviewContentUi::Image { width: iw, height: ih, png_bytes, .. } = &state.preview {
                        if let Some(bmp) = self.ensure_preview_bitmap(png_bytes, *iw, *ih) {
                            self.draw_bitmap_fitted(&bmp, mx + 20.0, my + 48.0, mx + mw - 20.0, my + mh - 48.0);
                            self.draw_text(&ql_body, &self.font_center, mx + 100.0, my + mh - 36.0, mx + mw - 100.0, my + mh - 10.0, text_dim);
                        } else {
                            self.draw_text(&ql_body, &self.font_small_wrap, mx + 20.0, my + 48.0, mx + mw - 20.0, my + mh - 48.0, text_main);
                        }
                    } else {
                        let ql_l = mx + 20.0;
                        let ql_t = my + 48.0;
                        let ql_r = mx + mw - 24.0;
                        let ql_b = my + mh - 48.0;
                        let ql_w = (ql_r - ql_l).max(40.0);
                        let ql_h = (ql_b - ql_t).max(40.0);
                        let u16_buf: Vec<u16> = ql_body.encode_utf16().collect();
                        self.quick_look_max_scroll = 0.0;
                        self.push_clip(ql_l - 2.0, ql_t, mx + mw - 14.0, ql_b);
                        unsafe {
                            if let Ok(layout) = self._dw_factory.CreateTextLayout(&u16_buf, &self.font_small_wrap, ql_w, 100000.0) {
                                let mut metrics = DWRITE_TEXT_METRICS::default();
                                if layout.GetMetrics(&mut metrics).is_ok() {
                                    self.quick_look_max_scroll = (metrics.height - ql_h + 12.0).max(0.0);
                                }
                                let sy = state.quick_look_scroll_y.clamp(0.0, self.quick_look_max_scroll);
                                self.draw_text(&ql_body, &self.font_small_wrap, ql_l, ql_t - sy, ql_r, ql_t - sy + 100000.0, text_main);
                                if self.quick_look_max_scroll > 0.5 {
                                    let thumb_h = ((ql_h / (ql_h + self.quick_look_max_scroll)) * ql_h).clamp(28.0, ql_h);
                                    let frac = sy / self.quick_look_max_scroll;
                                    let ty = ql_t + frac * (ql_h - thumb_h);
                                    self.fill_rr(mx + mw - 18.0, ty, mx + mw - 14.0, ty + thumb_h, 2.0, rgba(0.75, 0.82, 0.94, 0.45));
                                }
                            } else {
                                self.draw_text(&ql_body, &self.font_small_wrap, ql_l, ql_t, ql_r, ql_b, text_main);
                            }
                        }
                        self.pop_clip();
                    }

                    if matches!(state.preview, PreviewContentUi::Image { pdf_page_count: Some(_), .. }) {
                        self.draw_text("← 上一页", &self.font_center, mx + 16.0, my + mh - 36.0, mx + 96.0, my + mh - 10.0, accent);
                        self.push_hit(mx + 16.0, my + mh - 36.0, mx + 96.0, my + mh - 10.0, HitTarget::PdfStep(-1));
                        self.draw_text("下一页 →", &self.font_center, mx + mw - 96.0, my + mh - 36.0, mx + mw - 16.0, my + mh - 10.0, accent);
                        self.push_hit(mx + mw - 96.0, my + mh - 36.0, mx + mw - 16.0, my + mh - 10.0, HitTarget::PdfStep(1));
                    }
                    if _ql_layer_guard.is_some() {
                        unsafe { self.target.PopLayer(); }
                    }
                    if ql_xform {
                        unsafe { self.target.SetTransform(&saved_ql_mat); }
                    }
                }
                ActivePopup::SettingsModal => {
                    let mw = 540.0f32.min((width - 36.0).max(360.0));
                    let mh = 520.0f32.min((height - 36.0).max(320.0));
                    let mx = (width - mw) * 0.5;
                    let my = (height - mh) * 0.5;
                    self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                    self.fill_rr(0.0, 0.0, width, height, 0.0, rgba(0.0, 0.0, 0.0, 0.54));
                    self.fill_rr(mx, my, mx + mw, my + mh, 14.0, panel);
                    self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 14.0, border);
                    self.draw_text("Luma Files 选项", &self.font_ui_bold, mx + 18.0, my + 12.0, mx + mw - 44.0, my + 38.0, text_main);
                    self.draw_text("✕", &self.font_center, mx + mw - 38.0, my + 10.0, mx + mw - 10.0, my + 38.0, text_dim);
                    self.push_hit(mx + mw - 38.0, my + 10.0, mx + mw - 10.0, my + 38.0, HitTarget::SettingsClose);

                    // 2 Tabs: 常规设置 | 右键菜单管理
                    let stabs = [
                        (SettingsTab::General, "常规设置"),
                        (SettingsTab::ContextMenu, "右键菜单管理"),
                    ];
                    let mut tbx = mx + 16.0;
                    let tby = my + 42.0;
                    for (tid, tlbl) in stabs {
                        let tw = 128.0;
                        let active = state.settings_tab == tid;
                        self.fill_rr(tbx, tby, tbx + tw, tby + 28.0, 6.0, if active { rgba(0.36, 0.71, 0.99, 0.22) } else { rgba(1.0, 1.0, 1.0, 0.04) });
                        self.draw_text(tlbl, &self.font_center, tbx, tby, tbx + tw, tby + 28.0, if active { accent } else { text_dim });
                        self.push_hit(tbx, tby, tbx + tw, tby + 28.0, HitTarget::SettingsPickTab(tid));
                        tbx += tw + 8.0;
                    }
                    self.draw_line(mx + 14.0, tby + 34.0, mx + mw - 14.0, tby + 34.0, border);

                    let body_t = tby + 40.0;
                    let body_b = my + mh - 14.0;
                    let body_h = (body_b - body_t).max(60.0);
                    let content_r = mx + mw - 22.0;

                    let all_exts: Vec<_> = match state.ctx_scope_tab {
                        CtxScopeTab::File => state.shell_ext_catalog.file.iter().collect(),
                        CtxScopeTab::Folder => state.shell_ext_catalog.directory.iter().collect(),
                        CtxScopeTab::Background | CtxScopeTab::Desktop => state.shell_ext_catalog.background.iter().collect(),
                    };
                    let content_h = match state.settings_tab {
                        SettingsTab::General => 7.0 * 38.0 + 8.0 + 38.0 + 36.0 + 12.0,
                        SettingsTab::ContextMenu => {
                            let ext_rows = all_exts.len().max(1) as f32;
                            38.0 + 22.0 + 6.0 * 29.0 + 4.0 + 30.0 + 22.0 + ext_rows * 28.0 + 16.0
                        }
                    };
                    self.settings_max_scroll = (content_h - body_h).max(0.0);
                    let sy = state.settings_scroll_y.clamp(0.0, self.settings_max_scroll);

                    self.push_clip(mx + 6.0, body_t, mx + mw - 6.0, body_b);
                    let mut cy = body_t + 2.0 - sy;
                    let push_clipped_hit = |hits: &mut Vec<HitRegion>, x1: f32, y1: f32, x2: f32, y2: f32, target: HitTarget| {
                        let cy1 = y1.max(body_t);
                        let cy2 = y2.min(body_b);
                        if cy2 > cy1 + 1.0 {
                            hits.push(HitRegion { rect: rect_f(x1, cy1, x2, cy2), target });
                        }
                    };

                    match state.settings_tab {
                        SettingsTab::General => {
                            let toggles: [(bool, &str, HitTarget); 7] = [
                                (state.show_hidden, "显示隐藏的文件和文件夹", HitTarget::ToggleHidden),
                                (state.show_system, "显示受保护的操作系统文件", HitTarget::ToggleSystem),
                                (state.show_extensions, "显示已知文件类型的扩展名", HitTarget::ToggleExtensions),
                                (state.show_checkboxes, "使用复选框选择项目", HitTarget::ToggleCheckboxes),
                                (state.show_nav_pane, "显示左侧导航窗格", HitTarget::ToggleNavPane),
                                (state.compact_rows, "使用紧凑行距视图", HitTarget::ToggleCompact),
                                (state.preview_open, "显示右侧预览与详细信息窗格", HitTarget::BtnTogglePreview),
                            ];
                            for (on, lbl, tgt) in toggles {
                                if cy + 32.0 >= body_t && cy <= body_b {
                                    self.fill_rr(mx + 16.0, cy, content_r, cy + 32.0, 7.0, rgba(1.0, 1.0, 1.0, 0.04));
                                    let mark = if on { "☑" } else { "☐" };
                                    self.draw_text(
                                        &format!("{mark}  {lbl}"),
                                        &self.font_ui,
                                        mx + 26.0,
                                        cy,
                                        content_r - 10.0,
                                        cy + 32.0,
                                        if on { text_main } else { text_dim },
                                    );
                                    push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r, cy + 32.0, tgt);
                                }
                                cy += 38.0;
                            }
                            cy += 8.0;
                            if cy + 28.0 >= body_t && cy <= body_b {
                                self.draw_text("默认视图：", &self.font_small, mx + 18.0, cy, mx + 92.0, cy + 28.0, text_dim);
                                let mut vx = mx + 94.0;
                                for v in [ViewStyle::Details, ViewStyle::LargeIcons, ViewStyle::List, ViewStyle::Columns] {
                                    let active = state.view_style == v;
                                    let vw = 88.0;
                                    self.fill_rr(
                                        vx,
                                        cy,
                                        vx + vw,
                                        cy + 28.0,
                                        6.0,
                                        if active { rgba(0.36, 0.71, 0.99, 0.24) } else { rgba(1.0, 1.0, 1.0, 0.05) },
                                    );
                                    self.draw_text(v.label(), &self.font_center, vx, cy, vx + vw, cy + 28.0, if active { accent } else { text_main });
                                    push_clipped_hit(&mut self.hits, vx, cy, vx + vw, cy + 28.0, HitTarget::SettingsDefaultView(v));
                                    vx += vw + 6.0;
                                }
                            }
                            cy += 38.0;
                            if cy + 28.0 >= body_t && cy <= body_b {
                                self.draw_text("动效级别：", &self.font_small, mx + 18.0, cy, mx + 92.0, cy + 28.0, text_dim);
                                let mut mx_btn = mx + 94.0;
                                for m in MotionLevel::ALL {
                                    let active = state.motion_level == m;
                                    let bw = 88.0;
                                    self.fill_rr(
                                        mx_btn,
                                        cy,
                                        mx_btn + bw,
                                        cy + 28.0,
                                        6.0,
                                        if active { rgba(0.36, 0.71, 0.99, 0.24) } else { rgba(1.0, 1.0, 1.0, 0.05) },
                                    );
                                    self.draw_text(m.label(), &self.font_center, mx_btn, cy, mx_btn + bw, cy + 28.0, if active { accent } else { text_main });
                                    push_clipped_hit(&mut self.hits, mx_btn, cy, mx_btn + bw, cy + 28.0, HitTarget::SettingsMotionLevel(m));
                                    mx_btn += bw + 6.0;
                                }
                            }
                        }
                        SettingsTab::ContextMenu => {
                            let cfg = &state.ctx_menu_cfg;
                            if cy + 30.0 >= body_t && cy <= body_b {
                                self.fill_rr(mx + 16.0, cy, content_r - 108.0, cy + 30.0, 7.0, rgba(0.36, 0.71, 0.99, 0.12));
                                let ext_mark = if cfg.load_shell_extensions { "☑" } else { "☐" };
                                self.draw_text(
                                    &format!("{ext_mark}  加载系统 Shell 扩展与第三方右键项"),
                                    &self.font_ui,
                                    mx + 24.0,
                                    cy,
                                    content_r - 112.0,
                                    cy + 30.0,
                                    text_main,
                                );
                                push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r - 108.0, cy + 30.0, HitTarget::CtxCfgToggle("load_shell_extensions"));

                                self.fill_rr(content_r - 100.0, cy, content_r, cy + 30.0, 7.0, rgba(1.0, 1.0, 1.0, 0.07));
                                self.draw_text("↻ 重新扫描", &self.font_center, content_r - 100.0, cy, content_r, cy + 30.0, accent);
                                push_clipped_hit(&mut self.hits, content_r - 100.0, cy, content_r, cy + 30.0, HitTarget::CtxCfgRescanExt);
                            }
                            cy += 38.0;

                            if cy + 20.0 >= body_t && cy <= body_b {
                                self.draw_text("内置右键项（勾选显示 / 调整顺序）：", &self.font_small, mx + 18.0, cy, content_r, cy + 20.0, text_dim);
                            }
                            cy += 22.0;
                            let builtin_rows: [(&str, &str, bool); 6] = [
                                ("open_with", "打开方式…", cfg.show_open_with),
                                ("open_new_tab", "在新标签页中打开", cfg.show_new_tab),
                                ("copy_path", "复制路径", cfg.show_copy_path),
                                ("zip", "压缩为 ZIP", cfg.show_zip),
                                ("sendto", "发送到 ▸（系统 SendTo）", cfg.show_sendto),
                                ("tags_row", "底部颜色标记栏", cfg.show_tags_row),
                            ];
                            for (key, lbl, on) in builtin_rows {
                                if cy + 26.0 >= body_t && cy <= body_b {
                                    self.fill_rr(mx + 16.0, cy, content_r, cy + 26.0, 6.0, rgba(1.0, 1.0, 1.0, 0.035));
                                    let mk = if on { "☑" } else { "☐" };
                                    self.draw_text(&format!("{mk}  {lbl}"), &self.font_small, mx + 24.0, cy, content_r - 72.0, cy + 26.0, if on { text_main } else { text_dim });
                                    push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r - 70.0, cy + 26.0, HitTarget::CtxCfgToggle(key));
                                    if key != "tags_row" {
                                        self.fill_rr(content_r - 64.0, cy + 2.0, content_r - 36.0, cy + 24.0, 4.0, rgba(1.0, 1.0, 1.0, 0.06));
                                        self.draw_text("↑", &self.font_center, content_r - 64.0, cy + 2.0, content_r - 36.0, cy + 24.0, text_main);
                                        push_clipped_hit(&mut self.hits, content_r - 64.0, cy + 2.0, content_r - 36.0, cy + 24.0, HitTarget::CtxCfgMove(key, -1));
                                        self.fill_rr(content_r - 32.0, cy + 2.0, content_r - 4.0, cy + 24.0, 4.0, rgba(1.0, 1.0, 1.0, 0.06));
                                        self.draw_text("↓", &self.font_center, content_r - 32.0, cy + 2.0, content_r - 4.0, cy + 24.0, text_main);
                                        push_clipped_hit(&mut self.hits, content_r - 32.0, cy + 2.0, content_r - 4.0, cy + 24.0, HitTarget::CtxCfgMove(key, 1));
                                    }
                                }
                                cy += 29.0;
                            }

                            cy += 4.0;
                            if cy + 24.0 >= body_t && cy <= body_b {
                                let scopes = [
                                    (CtxScopeTab::File, "文件"),
                                    (CtxScopeTab::Folder, "文件夹"),
                                    (CtxScopeTab::Background, "目录空白"),
                                    (CtxScopeTab::Desktop, "桌面(全局同步)"),
                                ];
                                let mut sx = mx + 16.0;
                                for (sc, slbl) in scopes {
                                    let sw = if sc == CtxScopeTab::Desktop { 118.0 } else { 86.0 };
                                    let sact = state.ctx_scope_tab == sc;
                                    self.fill_rr(sx, cy, sx + sw, cy + 24.0, 5.0, if sact { rgba(0.36, 0.71, 0.99, 0.24) } else { rgba(1.0, 1.0, 1.0, 0.05) });
                                    self.draw_text(slbl, &self.font_center, sx, cy, sx + sw, cy + 24.0, if sact { accent } else { text_dim });
                                    push_clipped_hit(&mut self.hits, sx, cy, sx + sw, cy + 24.0, HitTarget::SettingsPickCtxScope(sc));
                                    sx += sw + 6.0;
                                }
                            }
                            cy += 30.0;
                            if cy + 20.0 >= body_t && cy <= body_b {
                                self.draw_text(
                                    &format!("已发现的第三方 Shell 扩展（{} 项，按需勾选启用）：", all_exts.len()),
                                    &self.font_small,
                                    mx + 18.0,
                                    cy,
                                    content_r,
                                    cy + 20.0,
                                    text_dim,
                                );
                            }
                            cy += 22.0;
                            if all_exts.is_empty() {
                                if cy + 22.0 >= body_t && cy <= body_b {
                                    self.draw_text("未检测到额外第三方 Shell 扩展（或尚未扫描）。", &self.font_small, mx + 24.0, cy, content_r, cy + 22.0, text_dim);
                                }
                            } else {
                                for ext in all_exts.iter() {
                                    if cy + 25.0 >= body_t && cy <= body_b {
                                        let on = cfg.is_ext_enabled(&ext.id);
                                        let mk = if on { "☑" } else { "☐" };
                                        self.fill_rr(mx + 16.0, cy, content_r, cy + 25.0, 5.0, rgba(1.0, 1.0, 1.0, 0.035));
                                        self.draw_text(&format!("{mk}  {}", ext.label), &self.font_small, mx + 24.0, cy, content_r - 8.0, cy + 25.0, if on { text_main } else { text_dim });
                                        push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r, cy + 25.0, HitTarget::CtxCfgToggleExt(ext.id.clone()));
                                    }
                                    cy += 28.0;
                                }
                            }
                        }
                    }
                    self.pop_clip();
                    if self.settings_max_scroll > 0.5 {
                        let thumb_h = ((body_h / (body_h + self.settings_max_scroll)) * body_h).clamp(28.0, body_h);
                        let frac = sy / self.settings_max_scroll;
                        let ty = body_t + frac * (body_h - thumb_h);
                        self.fill_rr(mx + mw - 12.0, ty, mx + mw - 8.0, ty + thumb_h, 2.0, rgba(0.75, 0.82, 0.94, 0.50));
                    }
                }
                ActivePopup::CrossVolumeBackupsModal => {
                    self.fill_rr(0.0, 0.0, width, height, 0.0, rgba(0.0, 0.0, 0.0, 0.56));
                    self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                    let mw = 640.0f32.min(width - 40.0);
                    let mh = 420.0f32.min(height - 48.0);
                    let mx = (width - mw) * 0.5;
                    let my = (height - mh) * 0.5;
                    self.fill_rr(mx, my, mx + mw, my + mh, 12.0, panel);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 12.0, border);
                    self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                    self.draw_text("跨卷目录移动备份管理（v0.7.0 事务记录）", &self.font_ui_bold, mx + 18.0, my + 12.0, mx + mw - 120.0, my + 36.0, text_main);
                    let ref_l = mx + mw - 96.0;
                    self.fill_rr(ref_l, my + 12.0, mx + mw - 42.0, my + 34.0, 6.0, rgba(1.0, 1.0, 1.0, 0.08));
                    self.draw_text("刷新", &self.font_center, ref_l, my + 12.0, mx + mw - 42.0, my + 34.0, text_main);
                    self.push_hit(ref_l, my + 12.0, mx + mw - 42.0, my + 34.0, HitTarget::CrossVolRefresh);
                    self.draw_text("×", &self.font_center, mx + mw - 36.0, my + 10.0, mx + mw - 12.0, my + 36.0, text_dim);
                    self.push_hit(mx + mw - 36.0, my + 10.0, mx + mw - 12.0, my + 36.0, HitTarget::ModalBackdrop);

                    let mut cy = my + 46.0;
                    if state.cross_vol_backups.is_empty() {
                        self.draw_text("暂无跨卷目录移动备份记录。", &self.font_ui, mx + 20.0, cy + 20.0, mx + mw - 20.0, cy + 44.0, text_dim);
                    } else {
                        for rec in state.cross_vol_backups.iter().take(5) {
                            let rh = 66.0f32;
                            if cy + rh > my + mh - 14.0 {
                                break;
                            }
                            self.fill_rr(mx + 14.0, cy, mx + mw - 14.0, cy + rh - 6.0, 8.0, rgba(1.0, 1.0, 1.0, 0.04));
                            let space_txt = match (rec.files, rec.logical_bytes) {
                                (Some(f), Some(b)) => format!(" · {f} 个文件 ({})", format_bytes_adaptive(b)),
                                _ => String::new(),
                            };
                            let hdr = format!("#{} [{}]{space_txt}", rec.id, rec.state.label());
                            self.draw_text(&hdr, &self.font_ui_bold, mx + 22.0, cy + 4.0, mx + mw - 190.0, cy + 22.0, text_main);
                            let p1 = format!("原路径：{}  →  目标：{}", rec.original, rec.destination);
                            self.draw_text(&p1, &self.font_small, mx + 22.0, cy + 22.0, mx + mw - 190.0, cy + 38.0, text_dim);
                            let p2 = format!("保留备份：{}", rec.backup_path);
                            self.draw_text(&p2, &self.font_small, mx + 22.0, cy + 38.0, mx + mw - 190.0, cy + 54.0, text_dim);

                            if rec.state == crate::state::CrossVolumeBackupStateUi::Available {
                                let ul = mx + mw - 182.0;
                                self.fill_rr(ul, cy + 16.0, ul + 74.0, cy + 42.0, 6.0, rgba(0.24, 0.56, 0.96, 0.24));
                                self.draw_text("撤销恢复", &self.font_center, ul, cy + 16.0, ul + 74.0, cy + 42.0, text_main);
                                self.push_hit(ul, cy + 16.0, ul + 74.0, cy + 42.0, HitTarget::CrossVolUndo(rec.id));
                            }
                            if matches!(
                                rec.state,
                                crate::state::CrossVolumeBackupStateUi::Available
                                    | crate::state::CrossVolumeBackupStateUi::Restored
                            ) {
                                let dl = mx + mw - 102.0;
                                let armed = state.cross_vol_confirm_discard_id == Some(rec.id);
                                let bg = if armed {
                                    rgba(0.86, 0.22, 0.22, 0.85)
                                } else {
                                    rgba(0.86, 0.28, 0.28, 0.22)
                                };
                                self.fill_rr(dl, cy + 16.0, dl + 82.0, cy + 42.0, 6.0, bg);
                                self.draw_text(
                                    if armed { "确认清理!" } else { "清理备份" },
                                    &self.font_center,
                                    dl,
                                    cy + 16.0,
                                    dl + 82.0,
                                    cy + 42.0,
                                    text_main,
                                );
                                self.push_hit(
                                    dl,
                                    cy + 16.0,
                                    dl + 82.0,
                                    cy + 42.0,
                                    if armed {
                                        HitTarget::CrossVolDiscardConfirm(rec.id, rec.state)
                                    } else {
                                        HitTarget::CrossVolDiscardArm(rec.id)
                                    },
                                );
                            }
                            cy += rh;
                        }
                    }
                }
                ActivePopup::PropertiesModal => {
                    if let Some(pm) = &state.properties_modal {
                        let mw = 524.0;
                        let mh = 526.0;
                        let mx = (width - mw) * 0.5;
                        let my = (height - mh) * 0.5;
                        self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                        self.fill_rr(0.0, 0.0, width, height, 0.0, rgba(0.0, 0.0, 0.0, 0.50));
                        self.fill_rr(mx, my, mx + mw, my + mh, 14.0, panel);
                        self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                        self.stroke_rr(mx, my, mx + mw, my + mh, 14.0, border);
                        if pm.is_dir {
                            self.draw_luma_folder_icon(mx + 18.0, my + 14.0, 18.0);
                        } else {
                            self.draw_luma_file_icon(mx + 18.0, my + 14.0, 18.0);
                        }
                        self.draw_text(
                            &format!("{} 属性", pm.name),
                            &self.font_ui_bold,
                            mx + 42.0,
                            my + 12.0,
                            mx + mw - 44.0,
                            my + 36.0,
                            text_main,
                        );
                        self.draw_text("✕", &self.font_center, mx + mw - 38.0, my + 10.0, mx + mw - 10.0, my + 38.0, text_dim);
                        self.push_hit(mx + mw - 38.0, my + 10.0, mx + mw - 10.0, my + 38.0, HitTarget::PropertiesClose);

                        // Native Win11 Context-Aware Tabs:
                        // - Folder: 常规 | 共享 | 安全 | 以前的版本 | 自定义 (matches native Explorer)
                        // - PE/Signed binary: 常规 | 数字签名 | 安全 | 详细信息 | 以前的版本
                        // - Regular file: 常规 | 安全 | 详细信息 | 以前的版本
                        let ext_low = pm
                            .path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .unwrap_or_default();
                        let _ = &ext_low;
                        let supports_sig = !pm.is_dir && pm.is_valid_pe;
                        let tabs: Vec<(PropsTab, &str)> = if pm.is_dir {
                            vec![
                                (PropsTab::General, "常规"),
                                (PropsTab::Sharing, "共享"),
                                (PropsTab::Security, "安全"),
                                (PropsTab::Versions, "以前的版本"),
                                (PropsTab::Customize, "自定义"),
                            ]
                        } else if supports_sig {
                            vec![
                                (PropsTab::General, "常规"),
                                (PropsTab::Signatures, "数字签名"),
                                (PropsTab::Security, "安全"),
                                (PropsTab::Details, "详细信息"),
                                (PropsTab::Versions, "以前的版本"),
                            ]
                        } else {
                            vec![
                                (PropsTab::General, "常规"),
                                (PropsTab::Security, "安全"),
                                (PropsTab::Details, "详细信息"),
                                (PropsTab::Versions, "以前的版本"),
                            ]
                        };
                        let tab_count = tabs.len() as f32;
                        let tw = ((mw - 28.0 - (tab_count - 1.0) * 6.0) / tab_count).floor();
                        let mut tbx = mx + 14.0;
                        let tby = my + 42.0;
                        for (t_id, t_lbl) in tabs {
                            let active = pm.tab == t_id;
                            self.fill_rr(
                                tbx,
                                tby,
                                tbx + tw,
                                tby + 28.0,
                                6.0,
                                if active { rgba(0.36, 0.71, 0.99, 0.22) } else { rgba(1.0, 1.0, 1.0, 0.04) },
                            );
                            self.draw_text(t_lbl, &self.font_center, tbx, tby, tbx + tw, tby + 28.0, if active { accent } else { text_dim });
                            self.push_hit(tbx, tby, tbx + tw, tby + 28.0, HitTarget::PropertiesTab(t_id));
                            tbx += tw + 6.0;
                        }
                        self.draw_line(mx + 14.0, tby + 34.0, mx + mw - 14.0, tby + 34.0, border);

                        let path_s = pm.path.to_string_lossy().into_owned();
                        let parent_s = pm
                            .path
                            .parent()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path_s.clone());
                        let mut cy = tby + 42.0;
                        match pm.tab {
                            PropsTab::General => {
                                // Top Icon + Filename header box
                                if pm.is_dir {
                                    self.draw_luma_folder_icon(mx + 22.0, cy + 2.0, 28.0);
                                } else {
                                    self.draw_luma_file_icon(mx + 22.0, cy + 2.0, 28.0);
                                }
                                self.fill_rr(mx + 64.0, cy + 2.0, mx + mw - 20.0, cy + 30.0, 6.0, rgba(1.0, 1.0, 1.0, 0.05));
                                self.stroke_rr(mx + 64.0, cy + 2.0, mx + mw - 20.0, cy + 30.0, 6.0, border);
                                self.draw_text(&pm.name, &self.font_ui, mx + 72.0, cy + 4.0, mx + mw - 26.0, cy + 28.0, text_main);
                                cy += 38.0;
                                self.draw_line(mx + 18.0, cy, mx + mw - 18.0, cy, border);
                                cy += 8.0;

                                // 文件类型 & 打开方式 + 更改(C)...
                                self.draw_text("文件类型：", &self.font_small, mx + 20.0, cy, mx + 104.0, cy + 24.0, text_dim);
                                self.draw_text(&pm.file_type, &self.font_ui, mx + 106.0, cy, mx + mw - 20.0, cy + 24.0, text_main);
                                cy += 26.0;
                                self.draw_text("打开方式：", &self.font_small, mx + 20.0, cy, mx + 104.0, cy + 24.0, text_dim);
                                self.draw_text(&pm.opens_with, &self.font_ui, mx + 106.0, cy, mx + mw - 118.0, cy + 24.0, text_main);
                                if !pm.is_dir {
                                    self.fill_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 24.0, 5.0, rgba(1.0, 1.0, 1.0, 0.07));
                                    self.stroke_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 24.0, 5.0, border);
                                    self.draw_text("更改(C)...", &self.font_center, mx + mw - 110.0, cy, mx + mw - 20.0, cy + 24.0, text_main);
                                    self.push_hit(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 24.0, HitTarget::PropertiesChangeOpenWith);
                                }
                                cy += 30.0;
                                self.draw_line(mx + 18.0, cy, mx + mw - 18.0, cy, border);
                                cy += 8.0;

                                let size_exact = pm.size_display.clone();
                                let mut mid_rows: Vec<(&str, String)> = vec![
                                    ("位置：", middle_ellipsis_path(&parent_s, 48)),
                                    ("大小：", size_exact),
                                    ("占用空间：", pm.size_on_disk_display.clone()),
                                ];
                                if let Some(cs) = &pm.child_summary {
                                    mid_rows.push(("包含：", cs.clone()));
                                }
                                for (k, v) in mid_rows {
                                    self.draw_text(k, &self.font_small, mx + 20.0, cy, mx + 104.0, cy + 22.0, text_dim);
                                    self.draw_text(&v, &self.font_ui, mx + 106.0, cy, mx + mw - 20.0, cy + 22.0, text_main);
                                    cy += 24.0;
                                }
                                cy += 4.0;
                                self.draw_line(mx + 18.0, cy, mx + mw - 18.0, cy, border);
                                cy += 8.0;

                                for (k, v) in [
                                    ("创建时间：", pm.created_display.as_str()),
                                    ("修改时间：", pm.modified_display.as_str()),
                                    ("访问时间：", pm.accessed_display.as_str()),
                                ] {
                                    self.draw_text(k, &self.font_small, mx + 20.0, cy, mx + 104.0, cy + 22.0, text_dim);
                                    self.draw_text(v, &self.font_ui, mx + 106.0, cy, mx + mw - 20.0, cy + 22.0, text_main);
                                    cy += 24.0;
                                }
                                cy += 6.0;
                                self.draw_line(mx + 18.0, cy, mx + mw - 18.0, cy, border);
                                cy += 10.0;

                                self.draw_text("属性：", &self.font_small, mx + 20.0, cy, mx + 104.0, cy + 26.0, text_dim);
                                let ro_lbl = if pm.readonly { "☑ 只读(R)" } else { "☐ 只读(R)" };
                                self.fill_rr(mx + 106.0, cy, mx + 196.0, cy + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.05));
                                self.draw_text(ro_lbl, &self.font_center, mx + 106.0, cy, mx + 196.0, cy + 26.0, text_main);
                                self.push_hit(mx + 106.0, cy, mx + 196.0, cy + 26.0, HitTarget::PropertiesToggleReadonly);

                                let hid_lbl = if pm.hidden { "☑ 隐藏(H)" } else { "☐ 隐藏(H)" };
                                self.fill_rr(mx + 204.0, cy, mx + 294.0, cy + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.05));
                                self.draw_text(hid_lbl, &self.font_center, mx + 204.0, cy, mx + 294.0, cy + 26.0, text_main);
                                self.push_hit(mx + 204.0, cy, mx + 294.0, cy + 26.0, HitTarget::PropertiesToggleHidden);

                                self.fill_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.16));
                                self.stroke_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.45));
                                self.draw_text("高级(D)...", &self.font_center, mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, HitTarget::PropertiesNativeTab("常规"));
                            }
                            PropsTab::Sharing => {
                                // Card 1: 网络文件和文件夹共享
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, rgba(1.0, 1.0, 1.0, 0.03));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, border);
                                self.draw_text("网络文件和文件夹共享", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_luma_folder_icon(mx + 34.0, cy + 36.0, 26.0);
                                self.draw_text(&pm.name, &self.font_ui_bold, mx + 72.0, cy + 34.0, mx + mw - 30.0, cy + 52.0, text_main);
                                self.draw_text("不共享", &self.font_small, mx + 72.0, cy + 52.0, mx + mw - 30.0, cy + 68.0, text_dim);
                                self.draw_text("网络路径(N)：不共享", &self.font_small, mx + 32.0, cy + 72.0, mx + mw - 140.0, cy + 92.0, text_dim);
                                self.fill_rr(mx + 32.0, cy + 92.0, mx + 124.0, cy + 114.0, 6.0, rgba(1.0, 1.0, 1.0, 0.08));
                                self.draw_text("共享(S)...", &self.font_center, mx + 32.0, cy + 92.0, mx + 124.0, cy + 114.0, text_main);
                                self.push_hit(mx + 32.0, cy + 92.0, mx + 124.0, cy + 114.0, HitTarget::PropertiesNativeTab("共享"));
                                cy += 132.0;

                                // Card 2: 高级共享
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 96.0, 8.0, rgba(1.0, 1.0, 1.0, 0.03));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 96.0, 8.0, border);
                                self.draw_text("高级共享", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("设置自定义权限，创建多个共享，并设置其他高级共享选项。", &self.font_small, mx + 30.0, cy + 30.0, mx + mw - 30.0, cy + 52.0, text_dim);
                                self.fill_rr(mx + 30.0, cy + 58.0, mx + 178.0, cy + 84.0, 6.0, rgba(0.36, 0.71, 0.99, 0.22));
                                self.stroke_rr(mx + 30.0, cy + 58.0, mx + 178.0, cy + 84.0, 6.0, accent);
                                self.draw_text("🛡 高级共享(D)...", &self.font_center, mx + 30.0, cy + 58.0, mx + 178.0, cy + 84.0, text_main);
                                self.push_hit(mx + 30.0, cy + 58.0, mx + 178.0, cy + 84.0, HitTarget::PropertiesNativeTab("共享"));
                                cy += 106.0;

                                // Card 3: 密码保护
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 92.0, 8.0, rgba(1.0, 1.0, 1.0, 0.03));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 92.0, 8.0, border);
                                self.draw_text("密码保护", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("用户必须具有此计算机的用户帐户和密码，才能访问共享文件夹。", &self.font_small, mx + 30.0, cy + 30.0, mx + mw - 30.0, cy + 52.0, text_dim);
                                self.draw_text("若要更改此设置，请打开：网络和共享中心 ↗", &self.font_small, mx + 30.0, cy + 58.0, mx + mw - 30.0, cy + 80.0, accent);
                                self.push_hit(mx + 30.0, cy + 56.0, mx + 290.0, cy + 82.0, HitTarget::PropertiesNativeTab("共享"));
                            }
                            PropsTab::Customize => {
                                // Card 1: 你想要哪种文件夹？
                                let tpl_label = crate::state::detect_folder_template(&path_s, &[]).label();
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 106.0, 8.0, rgba(1.0, 1.0, 1.0, 0.03));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 106.0, 8.0, border);
                                self.draw_text("你想要哪种文件夹？", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("优化此文件夹(T)：", &self.font_small, mx + 30.0, cy + 32.0, mx + 160.0, cy + 52.0, text_dim);
                                self.fill_rr(mx + 30.0, cy + 54.0, mx + mw - 32.0, cy + 80.0, 6.0, rgba(1.0, 1.0, 1.0, 0.06));
                                self.stroke_rr(mx + 30.0, cy + 54.0, mx + mw - 32.0, cy + 80.0, 6.0, border);
                                self.draw_text(tpl_label, &self.font_ui, mx + 40.0, cy + 56.0, mx + mw - 60.0, cy + 78.0, text_main);
                                self.draw_text("▾", &self.font_center, mx + mw - 56.0, cy + 56.0, mx + mw - 34.0, cy + 78.0, text_dim);
                                self.push_hit(mx + 30.0, cy + 54.0, mx + mw - 32.0, cy + 80.0, HitTarget::PropertiesNativeTab("自定义"));
                                self.draw_text("☐ 把此模板应用到所有子文件夹(S)", &self.font_small, mx + 30.0, cy + 84.0, mx + mw - 30.0, cy + 102.0, text_dim);
                                cy += 116.0;

                                // Card 2: 文件夹图片
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, rgba(1.0, 1.0, 1.0, 0.03));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, border);
                                self.draw_text("文件夹图片", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("选择要在此文件夹图标上显示的文件。", &self.font_small, mx + 30.0, cy + 30.0, mx + mw - 30.0, cy + 50.0, text_dim);
                                self.fill_rr(mx + 30.0, cy + 56.0, mx + 152.0, cy + 84.0, 6.0, rgba(1.0, 1.0, 1.0, 0.08));
                                self.draw_text("选择文件(F)...", &self.font_center, mx + 30.0, cy + 56.0, mx + 152.0, cy + 84.0, text_main);
                                self.push_hit(mx + 30.0, cy + 56.0, mx + 152.0, cy + 84.0, HitTarget::PropertiesNativeTab("自定义"));
                                self.fill_rr(mx + 162.0, cy + 56.0, mx + 296.0, cy + 84.0, 6.0, rgba(1.0, 1.0, 1.0, 0.08));
                                self.draw_text("还原默认图标(R)", &self.font_center, mx + 162.0, cy + 56.0, mx + 296.0, cy + 84.0, text_main);
                                self.push_hit(mx + 162.0, cy + 56.0, mx + 296.0, cy + 84.0, HitTarget::PropertiesNativeTab("自定义"));
                                cy += 114.0;

                                // Card 3: 文件夹图标
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, rgba(1.0, 1.0, 1.0, 0.03));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, border);
                                self.draw_text("文件夹图标", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("可以更改文件夹图标。如果更改了图标，它将不再显示文件夹内容的预览。", &self.font_small, mx + 30.0, cy + 30.0, mx + mw - 30.0, cy + 52.0, text_dim);
                                self.fill_rr(mx + 30.0, cy + 60.0, mx + 152.0, cy + 88.0, 6.0, rgba(1.0, 1.0, 1.0, 0.08));
                                self.draw_text("更改图标(I)...", &self.font_center, mx + 30.0, cy + 60.0, mx + 152.0, cy + 88.0, text_main);
                                self.push_hit(mx + 30.0, cy + 60.0, mx + 152.0, cy + 88.0, HitTarget::PropertiesNativeTab("自定义"));
                                self.draw_luma_folder_icon(mx + mw - 92.0, cy + 56.0, 32.0);
                            }
                            PropsTab::Signatures => {
                                // Section 1: 嵌入式签名
                                self.draw_text("嵌入式签名", &self.font_small, mx + 20.0, cy, mx + 200.0, cy + 20.0, text_main);
                                cy += 22.0;
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, rgba(0.06, 0.07, 0.09, 0.95));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, border);
                                self.draw_text("签名者姓名", &self.font_small, mx + 26.0, cy + 6.0, mx + 200.0, cy + 24.0, text_dim);
                                self.draw_text("摘要算法", &self.font_small, mx + 210.0, cy + 6.0, mx + 330.0, cy + 24.0, text_dim);
                                self.draw_text("时间戳", &self.font_small, mx + 340.0, cy + 6.0, mx + mw - 24.0, cy + 24.0, text_dim);
                                self.draw_line(mx + 22.0, cy + 26.0, mx + mw - 22.0, cy + 26.0, border);
                                if pm.embedded_signatures.is_empty() {
                                    self.draw_text(&pm.signature_status, &self.font_small, mx + 26.0, cy + 44.0, mx + mw - 26.0, cy + 68.0, text_dim);
                                } else {
                                    let mut sy = cy + 32.0;
                                    for (sn, al, ts) in pm.embedded_signatures.iter().take(4) {
                                        self.draw_text(sn, &self.font_small, mx + 26.0, sy, mx + 200.0, sy + 20.0, text_main);
                                        self.draw_text(al, &self.font_small, mx + 210.0, sy, mx + 330.0, sy + 20.0, text_main);
                                        self.draw_text(ts, &self.font_small, mx + 340.0, sy, mx + mw - 24.0, sy + 20.0, text_main);
                                        sy += 21.0;
                                    }
                                }
                                cy += 128.0;
                                self.fill_rr(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.16));
                                self.draw_text("详细信息(D)", &self.font_center, mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("数字签名"));
                                cy += 36.0;

                                // Section 2: 目录签名
                                self.draw_text("目录签名", &self.font_small, mx + 20.0, cy, mx + 200.0, cy + 20.0, text_main);
                                cy += 22.0;
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, rgba(0.06, 0.07, 0.09, 0.95));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, border);
                                self.draw_text("签名者姓名", &self.font_small, mx + 26.0, cy + 6.0, mx + 150.0, cy + 24.0, text_dim);
                                self.draw_text("目录名称", &self.font_small, mx + 156.0, cy + 6.0, mx + 276.0, cy + 24.0, text_dim);
                                self.draw_text("摘要算法", &self.font_small, mx + 282.0, cy + 6.0, mx + 372.0, cy + 24.0, text_dim);
                                self.draw_text("时间戳", &self.font_small, mx + 378.0, cy + 6.0, mx + mw - 24.0, cy + 24.0, text_dim);
                                self.draw_line(mx + 22.0, cy + 26.0, mx + mw - 22.0, cy + 26.0, border);
                                if pm.catalog_signatures.is_empty() {
                                    self.draw_text("无目录签名记录（点击下方“详细信息”打开系统证书页）", &self.font_small, mx + 26.0, cy + 44.0, mx + mw - 26.0, cy + 68.0, text_dim);
                                }
                                cy += 128.0;
                                self.fill_rr(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.16));
                                self.draw_text("详细信息(E)", &self.font_center, mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("数字签名"));
                            }
                            PropsTab::Security => {
                                self.draw_text("对象名称：", &self.font_small, mx + 20.0, cy, mx + 92.0, cy + 20.0, text_dim);
                                self.draw_text(&middle_ellipsis_path(&path_s, 52), &self.font_small, mx + 94.0, cy, mx + mw - 20.0, cy + 20.0, text_main);
                                cy += 24.0;
                                self.draw_text("组或用户名(G)：", &self.font_small, mx + 20.0, cy, mx + mw - 20.0, cy + 18.0, text_dim);
                                cy += 20.0;

                                let parsed: Vec<(String, [bool; 6], [bool; 6])> = pm
                                    .security_acl_lines
                                    .iter()
                                    .map(|l| crate::state::parse_icacls_line(l))
                                    .collect();
                                let sel_i = pm.security_selected_idx.min(parsed.len().saturating_sub(1));

                                // User/Group list box
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 116.0, 8.0, rgba(0.06, 0.07, 0.09, 0.95));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 116.0, 8.0, border);
                                if parsed.is_empty() {
                                    self.draw_text("当前虚拟位置无独立 NTFS ACL 记录。", &self.font_small, mx + 28.0, cy + 10.0, mx + mw - 28.0, cy + 32.0, text_dim);
                                } else {
                                    let mut uy = cy + 6.0;
                                    for (idx, (principal, _, _)) in parsed.iter().take(5).enumerate() {
                                        let is_sel = idx == sel_i;
                                        if is_sel {
                                            self.fill_rr(mx + 22.0, uy, mx + mw - 22.0, uy + 20.0, 4.0, rgba(0.36, 0.71, 0.99, 0.28));
                                        }
                                        self.draw_text(principal, &self.font_small, mx + 28.0, uy, mx + mw - 28.0, uy + 20.0, if is_sel { accent } else { text_main });
                                        self.push_hit(mx + 22.0, uy, mx + mw - 22.0, uy + 20.0, HitTarget::PropertiesSecUser(idx));
                                        uy += 21.0;
                                    }
                                }
                                cy += 122.0;

                                self.draw_text("要更改权限，请单击“编辑”。", &self.font_small, mx + 20.0, cy + 2.0, mx + mw - 134.0, cy + 24.0, text_dim);
                                self.fill_rr(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.16));
                                self.draw_text("编辑(E)...", &self.font_center, mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("安全"));
                                cy += 32.0;

                                let cur_name = parsed.get(sel_i).map(|(n, _, _)| n.as_str()).unwrap_or("选中对象");
                                self.draw_text(&format!("{cur_name} 的权限(P)"), &self.font_small, mx + 20.0, cy, mx + 340.0, cy + 18.0, text_main);
                                self.draw_text("允许", &self.font_center, mx + 348.0, cy, mx + 418.0, cy + 18.0, text_dim);
                                self.draw_text("拒绝", &self.font_center, mx + 422.0, cy, mx + 492.0, cy + 18.0, text_dim);
                                cy += 20.0;

                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 132.0, 8.0, rgba(0.06, 0.07, 0.09, 0.95));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 132.0, 8.0, border);
                                let perm_names = ["完全控制", "修改", "读取和执行", "读取", "写入", "特殊权限"];
                                let (allow_arr, deny_arr) = parsed.get(sel_i).map(|(_, a, d)| (*a, *d)).unwrap_or(([false; 6], [false; 6]));
                                let mut py = cy + 6.0;
                                for (pi, pname) in perm_names.iter().enumerate() {
                                    self.draw_text(pname, &self.font_small, mx + 28.0, py, mx + 340.0, py + 20.0, text_main);
                                    if allow_arr[pi] {
                                        self.draw_text("✓", &self.font_center, mx + 348.0, py, mx + 418.0, py + 20.0, accent);
                                    }
                                    if deny_arr[pi] {
                                        self.draw_text("✓", &self.font_center, mx + 422.0, py, mx + 492.0, py + 20.0, rgba(0.95, 0.42, 0.42, 1.0));
                                    }
                                    py += 20.5;
                                }
                                cy += 138.0;

                                self.draw_text("有关特殊权限或高级设置，请单击“高级”。", &self.font_small, mx + 20.0, cy + 2.0, mx + mw - 134.0, cy + 24.0, text_dim);
                                self.fill_rr(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.16));
                                self.draw_text("高级(V)", &self.font_center, mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("安全"));
                            }
                            PropsTab::Details => {
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 324.0, 8.0, rgba(0.06, 0.07, 0.09, 0.95));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 324.0, 8.0, border);
                                self.draw_text("属性", &self.font_small, mx + 28.0, cy + 6.0, mx + 132.0, cy + 24.0, text_dim);
                                self.draw_text("值", &self.font_small, mx + 140.0, cy + 6.0, mx + mw - 24.0, cy + 24.0, text_dim);
                                self.draw_line(mx + 22.0, cy + 26.0, mx + mw - 22.0, cy + 26.0, border);
                                self.draw_text("文件", &self.font_ui_bold, mx + 28.0, cy + 30.0, mx + 120.0, cy + 50.0, accent);

                                let mut attr_letters = String::new();
                                if pm.readonly { attr_letters.push('R'); }
                                if pm.hidden { attr_letters.push('H'); }
                                if pm.archive { attr_letters.push('A'); }
                                if pm.system_attr { attr_letters.push('S'); }
                                if attr_letters.is_empty() { attr_letters.push('—'); }

                                let det_rows = [
                                    ("名称", pm.name.clone()),
                                    ("类型", pm.file_type.clone()),
                                    ("文件位置", middle_ellipsis_path(&parent_s, 42)),
                                    ("大小", pm.size_display.clone()),
                                    ("创建日期", pm.created_display.clone()),
                                    ("修改日期", pm.modified_display.clone()),
                                    ("属性", attr_letters),
                                    ("所有者", pm.owner_name.clone()),
                                    ("计算机", pm.computer_name.clone()),
                                ];
                                let mut dy = cy + 54.0;
                                for (k, v) in det_rows {
                                    self.draw_text(k, &self.font_small, mx + 28.0, dy, mx + 132.0, dy + 24.0, text_dim);
                                    self.draw_text(&v, &self.font_ui, mx + 140.0, dy, mx + mw - 24.0, dy + 24.0, text_main);
                                    dy += 29.0;
                                }
                                cy += 334.0;
                                self.draw_text("删除属性和个人信息", &self.font_small, mx + 20.0, cy + 2.0, mx + 210.0, cy + 26.0, accent);
                                self.push_hit(mx + 20.0, cy, mx + 210.0, cy + 26.0, HitTarget::PropertiesNativeTab("详细信息"));
                            }
                            PropsTab::Versions => {
                                self.draw_text("以前的版本来自文件历史记录或来自还原点。", &self.font_small, mx + 20.0, cy + 4.0, mx + mw - 20.0, cy + 26.0, text_main);
                                cy += 36.0;
                                self.draw_text("文件版本(F)：", &self.font_small, mx + 20.0, cy, mx + 200.0, cy + 20.0, text_dim);
                                cy += 22.0;
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 260.0, 8.0, rgba(0.06, 0.07, 0.09, 0.95));
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 260.0, 8.0, border);
                                self.draw_text("名称", &self.font_small, mx + 28.0, cy + 6.0, mx + 250.0, cy + 24.0, text_dim);
                                self.draw_text("修改日期", &self.font_small, mx + 260.0, cy + 6.0, mx + mw - 24.0, cy + 24.0, text_dim);
                                self.draw_line(mx + 22.0, cy + 26.0, mx + mw - 22.0, cy + 26.0, border);
                                if pm.previous_versions.is_empty() {
                                    self.draw_text("没有早期版本", &self.font_center, mx + 24.0, cy + 88.0, mx + mw - 24.0, cy + 114.0, text_dim);
                                } else {
                                    let mut vy = cy + 32.0;
                                    for (vn, vd) in pm.previous_versions.iter().take(8) {
                                        self.draw_text(vn, &self.font_small, mx + 28.0, vy, mx + 250.0, vy + 22.0, text_main);
                                        self.draw_text(vd, &self.font_small, mx + 260.0, vy, mx + mw - 24.0, vy + 22.0, text_main);
                                        vy += 24.0;
                                    }
                                }
                                cy += 270.0;
                                self.fill_rr(mx + mw - 210.0, cy, mx + mw - 120.0, cy + 26.0, 5.0, rgba(1.0, 1.0, 1.0, 0.06));
                                self.draw_text("打开(O)", &self.font_center, mx + mw - 210.0, cy, mx + mw - 120.0, cy + 26.0, text_main);
                                self.push_hit(mx + mw - 210.0, cy, mx + mw - 120.0, cy + 26.0, HitTarget::PropertiesNativeTab("以前的版本"));

                                self.fill_rr(mx + mw - 110.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, rgba(0.36, 0.71, 0.99, 0.16));
                                self.draw_text("还原(R)", &self.font_center, mx + mw - 110.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 110.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("以前的版本"));
                            }
                        }

                        // Unified footer
                        let btn_y = my + mh - 44.0;
                        self.draw_line(mx + 14.0, btn_y - 10.0, mx + mw - 14.0, btn_y - 10.0, border);
                        self.fill_rr(mx + 18.0, btn_y, mx + 140.0, btn_y + 30.0, 6.0, rgba(1.0, 1.0, 1.0, 0.06));
                        self.draw_text("复制完整路径", &self.font_center, mx + 18.0, btn_y, mx + 140.0, btn_y + 30.0, text_main);
                        self.push_hit(mx + 18.0, btn_y, mx + 140.0, btn_y + 30.0, HitTarget::PropertiesCopyPath);

                        self.fill_rr(mx + mw - 196.0, btn_y, mx + mw - 112.0, btn_y + 30.0, 6.0, rgba(0.36, 0.71, 0.99, 0.24));
                        self.draw_text("确定", &self.font_center, mx + mw - 196.0, btn_y, mx + mw - 112.0, btn_y + 30.0, accent);
                        self.push_hit(mx + mw - 196.0, btn_y, mx + mw - 112.0, btn_y + 30.0, HitTarget::PropertiesClose);

                        self.fill_rr(mx + mw - 104.0, btn_y, mx + mw - 18.0, btn_y + 30.0, 6.0, rgba(1.0, 1.0, 1.0, 0.06));
                        self.draw_text("取消", &self.font_center, mx + mw - 104.0, btn_y, mx + mw - 18.0, btn_y + 30.0, text_main);
                        self.push_hit(mx + mw - 104.0, btn_y, mx + mw - 18.0, btn_y + 30.0, HitTarget::PropertiesClose);
                    }
                }
                ActivePopup::ConflictModal => {}
            }

            // Sleek Windows 11 Hover Tooltip Pill (topmost z-order)
            if let Some((tip, tx, ty)) = &state.hovered_tooltip
                && !tip.is_empty()
            {
                let tw = tip
                    .chars()
                    .map(|c| if c.is_ascii() { 6.8 } else { 11.8 })
                    .sum::<f32>()
                    .clamp(48.0, (width - 24.0).min(520.0))
                    + 18.0;
                let th = 26.0;
                let tl = (*tx + 10.0).min(width - tw - 8.0).max(8.0);
                let tt = if *ty + 22.0 + th > height - 8.0 {
                    (*ty - th - 8.0).max(40.0)
                } else {
                    *ty + 20.0
                };
                self.fill_rr(tl, tt, tl + tw, tt + th, 6.0, rgba(0.10, 0.12, 0.16, 0.97));
                self.stroke_rr(tl, tt, tl + tw, tt + th, 6.0, rgba(1.0, 1.0, 1.0, 0.18));
                self.draw_text(tip, &self.font_small, tl + 9.0, tt, tl + tw - 9.0, tt + th, text_main);
            }
        }
    }
}

/// Returns true if a Direct2D/DXGI HRESULT indicates the render target or GPU device was lost.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_d2d_target_lost_hr(hr: u32) -> bool {
    const D2DERR_RECREATE_TARGET: u32 = 0x8899_000C;
    const DXGI_ERROR_DEVICE_REMOVED: u32 = 0x887A_0005;
    const DXGI_ERROR_DEVICE_RESET: u32 = 0x887A_0007;
    matches!(
        hr,
        D2DERR_RECREATE_TARGET | DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn compute_details_column_widths(
    pane_w: f32,
    sb_gutter: f32,
    vis_mod: bool,
    vis_created: bool,
    vis_type: bool,
    vis_ext: bool,
    vis_size: bool,
    vis_tag: bool,
) -> (bool, bool, bool, bool, bool, bool, f32, f32, f32, f32, f32, f32, f32) {
    compute_details_column_widths_with_prefs(
        pane_w,
        sb_gutter,
        vis_mod,
        vis_created,
        vis_type,
        vis_ext,
        vis_size,
        vis_tag,
        &crate::state::DetailsColumnWidths::default(),
    )
}

/// Computes responsive Details-view column visibility and widths honoring user-dragged preferences
/// while guaranteeing `name_w + sum(other_cols) + sb_gutter <= pane_w` with zero right-edge overflow.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_details_column_widths_with_prefs(
    pane_w: f32,
    sb_gutter: f32,
    vis_mod: bool,
    vis_created: bool,
    vis_type: bool,
    vis_ext: bool,
    vis_size: bool,
    vis_tag: bool,
    prefs: &crate::state::DetailsColumnWidths,
) -> (bool, bool, bool, bool, bool, bool, f32, f32, f32, f32, f32, f32, f32) {
    let show_size = vis_size && pane_w > 280.0;
    let show_mod = vis_mod && pane_w > 340.0;
    let show_type = vis_type && pane_w > 440.0;
    let show_ext = vis_ext && pane_w > 480.0;
    let show_created = vis_created && pane_w > 500.0;
    let show_tag = vis_tag && pane_w > 520.0;

    let mut col_mod_w = if show_mod { prefs.modified.clamp(60.0, 420.0) } else { 0.0 };
    let mut col_created_w = if show_created { prefs.created.clamp(60.0, 420.0) } else { 0.0 };
    let mut col_type_w = if show_type { prefs.file_type.clamp(48.0, 360.0) } else { 0.0 };
    let mut col_ext_w = if show_ext { prefs.extension.clamp(44.0, 220.0) } else { 0.0 };
    let mut col_size_w = if show_size { prefs.size.clamp(50.0, 260.0) } else { 0.0 };
    let mut col_tag_w = if show_tag { prefs.tag.clamp(44.0, 240.0) } else { 0.0 };

    let total_avail = (pane_w - sb_gutter).max(60.0);
    let min_name_w = 100.0f32.min(total_avail);
    let desired_name_w = prefs.name.map(|w| w.clamp(min_name_w, total_avail));
    let other_sum = col_mod_w + col_created_w + col_type_w + col_ext_w + col_size_w + col_tag_w;

    let name_w = if let Some(mut nw) = desired_name_w {
        let avail_other = (total_avail - nw).max(0.0);
        if other_sum > avail_other && other_sum > 0.0 {
            let ratio = avail_other / other_sum;
            col_mod_w = (col_mod_w * ratio).floor();
            col_created_w = (col_created_w * ratio).floor();
            col_type_w = (col_type_w * ratio).floor();
            col_ext_w = (col_ext_w * ratio).floor();
            col_size_w = (col_size_w * ratio).floor();
            col_tag_w = (col_tag_w * ratio).floor();
        }
        let final_other = col_mod_w + col_created_w + col_type_w + col_ext_w + col_size_w + col_tag_w;
        nw = nw.min((total_avail - final_other).max(min_name_w));
        nw
    } else {
        let avail_other = (total_avail - min_name_w).max(0.0);
        if other_sum > avail_other && other_sum > 0.0 {
            let ratio = avail_other / other_sum;
            col_mod_w = (col_mod_w * ratio).floor();
            col_created_w = (col_created_w * ratio).floor();
            col_type_w = (col_type_w * ratio).floor();
            col_ext_w = (col_ext_w * ratio).floor();
            col_size_w = (col_size_w * ratio).floor();
            col_tag_w = (col_tag_w * ratio).floor();
        }
        let final_other = col_mod_w + col_created_w + col_type_w + col_ext_w + col_size_w + col_tag_w;
        (total_avail - final_other).max(min_name_w)
    };
    (
        show_mod,
        show_created,
        show_type,
        show_ext,
        show_size,
        show_tag,
        name_w,
        col_mod_w,
        col_created_w,
        col_type_w,
        col_ext_w,
        col_size_w,
        col_tag_w,
    )
}

#[cfg(test)]
mod d2d_recovery_tests {
    #[test]
    fn details_column_widths_never_overflow_pane_and_preserve_all_six_cols() {
        use super::compute_details_column_widths;
        for pane_w in [320.0f32, 480.0, 540.0, 620.0, 760.0, 1024.0] {
            let (sm, sc, st, se, ss, stg, nw, wm, wc, wt, we, ws, wtg) =
                compute_details_column_widths(pane_w, 16.0, true, true, true, true, true, true);
            let total = nw + wm + wc + wt + we + ws + wtg + 16.0;
            assert!(
                total <= pane_w + 0.01,
                "columns overflowed pane_w={pane_w}: total={total}"
            );
            if pane_w >= 540.0 {
                assert!(sm && sc && st && se && ss && stg, "all 6 metadata cols visible at {pane_w}");
                assert!(wm > 0.0 && wc > 0.0 && wt > 0.0 && we > 0.0 && ws > 0.0 && wtg > 0.0);
            }
        }
    }
    use super::is_d2d_target_lost_hr;

    #[test]
    fn classifies_all_d2d_and_dxgi_device_lost_hresults() {
        assert!(is_d2d_target_lost_hr(0x8899_000C)); // D2DERR_RECREATE_TARGET
        assert!(is_d2d_target_lost_hr(0x887A_0005)); // DXGI_ERROR_DEVICE_REMOVED
        assert!(is_d2d_target_lost_hr(0x887A_0007)); // DXGI_ERROR_DEVICE_RESET
        assert!(!is_d2d_target_lost_hr(0x0000_0000)); // S_OK
        assert!(!is_d2d_target_lost_hr(0x8007_0005)); // E_ACCESSDENIED
    }

    #[test]
    fn custom_dragged_column_widths_are_honored_without_overflowing_pane() {
        use super::compute_details_column_widths_with_prefs;
        let mut prefs = crate::state::DetailsColumnWidths::default();
        prefs.set_clamped(crate::state::DetailsColKind::Name, 320.0);
        prefs.set_clamped(crate::state::DetailsColKind::Modified, 160.0);
        prefs.set_clamped(crate::state::DetailsColKind::Size, 120.0);
        let (_, _, _, _, _, _, nw, wm, wc, wt, we, ws, wtg) =
            compute_details_column_widths_with_prefs(960.0, 16.0, true, true, true, true, true, true, &prefs);
        assert_eq!(nw, 320.0);
        assert_eq!(wm, 160.0);
        assert_eq!(ws, 120.0);
        assert!(nw + wm + wc + wt + we + ws + wtg + 16.0 <= 960.01);
    }
}

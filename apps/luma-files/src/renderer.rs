//! Direct2D + DirectWrite renderer for Luma Files (Windows 11 Dark Mica + Borderless Custom Chrome).

#[cfg(any(windows,test))]
#[derive(Default)]
struct ThumbBudget {
    entries: std::collections::VecDeque<(String, usize)>,
    bytes: usize,
}

#[cfg(any(windows,test))]
impl ThumbBudget {
    fn touch(&mut self, key: &str) {
        if let Some(i) = self.entries.iter().position(|(k, _)| k == key)
            && let Some(entry) = self.entries.remove(i)
        {
            self.entries.push_back(entry);
        }
    }

    fn admit(&mut self, key: String, bytes: usize) -> Vec<String> {
        if let Some(i) = self.entries.iter().position(|(k, _)| k == &key)
            && let Some((_, old)) = self.entries.remove(i)
        {
            self.bytes -= old;
        }
        self.bytes += bytes;
        self.entries.push_back((key, bytes));
        let mut evicted = Vec::new();
        while self.bytes > 64 * 1024 * 1024 || self.entries.len() > 256 {
            let Some((old, size)) = self.entries.pop_front() else { break };
            self.bytes -= size;
            evicted.push(old);
        }
        evicted
    }
}

#[cfg(any(windows,test))]
fn thumbnail_key(path: &str, px: i32, modified: i64, size: Option<u64>) -> String {
    format!("thumb:{px}:{modified}:{size:?}:{path}")
}

#[cfg(test)]
#[test]
fn file_grid_thumbnail_cache_separates_size_revision_and_keeps_hot_items() {
    assert_ne!(thumbnail_key("x", 128, 1, None), thumbnail_key("x", 256, 1, None));
    assert_ne!(thumbnail_key("x", 256, 1, Some(9)), thumbnail_key("x", 256, 2, Some(9)));
    let mut lru = ThumbBudget::default();
    for i in 0..64 {
        assert!(lru.admit(i.to_string(), 1024 * 1024).is_empty());
    }
    lru.touch("0");
    assert_eq!(lru.admit("64".to_string(), 1024 * 1024), ["1"]);
    assert_eq!(lru.bytes, 64 * 1024 * 1024);
}

#[cfg(windows)]
pub mod win {
    use crate::state::{
        format_bytes_adaptive, normalize_path_key, path_breadcrumbs, ActivePopup, BlankSubmenu, CtxScopeTab, FileCtxSubmenu, FileTag, InputFocus, SettingsTab, LumaFilesState, PaneId, PaneState, PropsTab, TextInputState,
        DetailsColKind, GroupByField, MotionLevel, PreviewContentUi, SidebarGroup, SortField, ViewStyle,
    };
    use std::collections::HashMap;
    use windows::core::{w, HSTRING};
    use crate::image_queue::{Job, Pixels, Queue, Source};
    use windows::Win32::Graphics::Gdi::DeleteObject;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
        SHGFI_USEFILEATTRIBUTES,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
        D2D_RECT_F, D2D_SIZE_U,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory,
        ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
        D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_HWND_RENDER_TARGET_PROPERTIES,
        D2D1_PRESENT_OPTIONS_NONE,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED,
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
        AddressHistory,
        CrumbList(String),
        AddressChoice(usize),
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
        BtnToggleDetails,
        BtnMoreMenu,
        ToggleSidebarGroup(SidebarGroup),
        ToggleSidebarDir(String),
        SidebarPlace(String),
        TagAction(luma_ui::file_tags::TagAction<FileTag>),
        PaneBar(PaneId),
        PaneSwap,
        PaneSync,
        PaneCopyToOther(PaneId),
        PaneMoveToOther(PaneId),
        PaneSelectDiff(PaneId),
        ColHeader(SortField),
        PropertyHeader(String),
        ColDivider { pane: PaneId, col: DetailsColKind, start_w: f32 },
        ExtraColDivider { pane: PaneId, canonical: String, start_w: f32 },
        OpenColumnChooser,
        ColumnCommand(luma_ui::column_chooser::Command),
        ToggleRecursiveFolderSizes,
        GroupHeaderToggle(String),
        FileRow { pane: PaneId, idx: usize },
        FileNameZone { pane: PaneId, idx: usize },
        FileCheckbox { pane: PaneId, idx: usize },
        PaneBlank(PaneId),
        CopyStatusPath,
        PreviewOpen(std::path::PathBuf),
        PreviewOpenWith,
        PreviewTransport,
        PreviewQuickLook,
        PreviewCopyText,
        PreviewSetTag(Option<FileTag>),
        ScrollbarTrack { pane: PaneId, top: f32, bottom: f32 },
        SidebarScrollbarTrack { top: f32, bottom: f32 },
        ViewPick(ViewStyle),
        FolderTemplatePick(usize),
        FolderShortcut(PaneId, String),
        ToggleNavPane,
        ToggleCompact,
        ToggleCheckboxes,
        ToggleSingleClick,
        ToggleHoverSelect,
        EditSelection,
        ToggleRecent,
        ToggleIconsOnly,
        ShowCategory,
        TemplateDefault(crate::state::FolderTemplate, bool),
        ToggleExtensions,
        ToggleHidden,
        ToggleSystem,
        SettingsClose,
        SettingsDefaultView(ViewStyle),
        SettingsMotionLevel(MotionLevel),
        PropertiesClose,
        PropertiesCopyPath,
        PropertiesTab(PropsTab, usize),
        ShareRefresh,
        ShareNext(bool),
        ShareDraft(u32),
        SharePicker(usize),
        ShareAdd(usize),
        ShareRemove,
        ShareMemberApply(u64,usize,usize,u32),
        ShareList(Option<usize>),
        ShareChoose(usize),
        ShareApply(u64,usize,usize,u32),
        ShareCopy(bool),
        ShareManage,
        PropertiesToggleReadonly,
        PropertiesToggleHidden,
        SortPick(SortField),
        SortDir(bool),
        GroupByPick(GroupByField),
        ColToggle(&'static str),
        ResetColWidths,
        MoreAction(&'static str),
        BlankAction(&'static str),
        RightDragAction(&'static str),
        CtxAction(&'static str),
        CtxSetTag(Option<FileTag>),
        OpenWith(luma_ui::open_with::Action),
        CrossVolUndo(i64),
        CrossVolRepair(i64),
        CrossVolDiscardArm(i64),
        CrossVolDiscardConfirm(i64, crate::state::CrossVolumeBackupStateUi),
        CrossVolRefresh,
    CrossVolPage(usize),
        QuickLookClose,
        PdfStep(i32),
        SheetAction(luma_ui::sheet_grid::Action),
        RenameInput,
        PreviewTextArea,
        SidebarCtxAction(&'static str),
        NewItem(&'static str),
        EditCtxAction(&'static str),
        PropertiesAdvancedSec,
        PropertiesChangeOpenWith,
        PropertiesSecUser(usize),
        PropertiesNativeTab(&'static str),
        IndexRefresh(bool),
        TextAction(crate::fulltext::Action),
        SettingsStartup(u8),
        SettingsResetFolder,
        SettingsPickTab(SettingsTab),
        SettingsPickCtxScope(CtxScopeTab),
        ModalBackdrop,
        ModalBody,
        CtxCfgToggle(&'static str),
        CtxCfgMove(&'static str, isize),
        CtxCfgToggleExt(shell_protocol::menu_policy::MenuOption),
        CtxCfgRescanExt,
        CtxRunShellExt(String),
        BlankGroup(usize),
        CtxRunSendTo(usize),
    }

    pub struct HitRegion {
        pub rect: D2D_RECT_F,
        pub target: HitTarget,
    }

    #[derive(PartialEq, Eq, Hash)]
    struct LayoutKey {
        text: String,
        format: usize,
        width: u32,
        height: u32,
    }

    #[derive(Default)]
    struct TextLayouts {
        entries: HashMap<LayoutKey, (IDWriteTextLayout, bool)>,
    }

    impl TextLayouts {
        // 只保留上一帧绘制过的排版。
        fn begin_frame(&mut self) {
            self.entries.retain(|_, (_, used)| std::mem::take(used));
        }

        fn get(
            &mut self,
            factory: &IDWriteFactory,
            text: &str,
            format: &IDWriteTextFormat,
            width: f32,
            height: f32,
        ) -> Option<IDWriteTextLayout> {
            if text.len() > 1024 {
                return None;
            }
            let key = LayoutKey {
                text: text.to_owned(),
                format: windows_core::Interface::as_raw(format) as usize,
                width: width.to_bits(),
                height: height.to_bits(),
            };
            if let Some((layout, used)) = self.entries.get_mut(&key) {
                *used = true;
                return Some(layout.clone());
            }
            if self.entries.len() >= 512 {
                return None;
            }
            let wide: Vec<u16> = text.encode_utf16().collect();
            let layout = unsafe { factory.CreateTextLayout(&wide, format, width, height).ok()? };
            self.entries.insert(key, (layout.clone(), true));
            Some(layout)
        }
    }

    impl HitTarget {
        pub fn context_target(self, selected: impl FnOnce(PaneId, usize) -> bool) -> Self {
            match self {
                Self::FileRow { pane, idx } | Self::FileCheckbox { pane, idx } => {
                    if selected(pane, idx) { Self::FileRow { pane, idx } }
                    else { Self::PaneBlank(pane) }
                }
                target => target,
            }
        }
    }

    #[cfg(test)]
    mod layout_tests {
        use super::*;

        #[test]
        fn context_target_expands_only_for_selected_rows() {
            let pane = PaneId::Left;
            let row = HitTarget::FileRow { pane, idx: 2 };
            let name = HitTarget::FileNameZone { pane, idx: 2 };
            let check = HitTarget::FileCheckbox { pane, idx: 2 };
            for hit in [row.clone(), check] {
                assert_eq!(hit.clone().context_target(|_, _| false), HitTarget::PaneBlank(pane));
                assert_eq!(hit.context_target(|p, i| p == pane && i == 2), row);
            }
            assert_eq!(name.clone().context_target(|_, _| false), name);
        }

        #[test]
        fn text_layout_uses_format_and_bounds_and_expires() {
            let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.unwrap();
            let normal = make_font(&dw, 12.0, false, false, false, false).unwrap();
            let bold = make_font(&dw, 12.0, true, false, false, false).unwrap();
            let mut cache = TextLayouts::default();
            let label = "滚动 📁";
            let first = cache.get(&dw, label, &normal, 120., 24.).unwrap();
            cache.begin_frame();
            let reused = cache.get(&dw, label, &normal, 120., 24.).unwrap();
            assert_eq!(first, reused);
            assert_ne!(first, cache.get(&dw, label, &bold, 120., 24.).unwrap());
            assert_ne!(first, cache.get(&dw, label, &normal, 112., 24.).unwrap());
            assert_ne!(first, cache.get(&dw, label, &normal, 120., 26.).unwrap());
            assert_ne!(first, cache.get(&dw, "更名", &normal, 120., 24.).unwrap());
            assert!(cache.get(&dw, &"X".repeat(1025), &normal, 120., 24.).is_none());
            assert_eq!(cache.entries.len(), 5);
            cache.begin_frame();
            cache.get(&dw, label, &normal, 120., 24.).unwrap();
            cache.begin_frame();
            assert_eq!(cache.entries.len(), 1);
        }
    }

    pub struct FilesRenderer {
        hwnd: HWND,
        // r146: Rust drops struct fields in declaration order. Keep child bitmaps & text formats
        // BEFORE target and factories so every D2D/DWrite child COM object releases before its parent.
        cached_preview_bmp: Option<ID2D1Bitmap>,
        icon_cache: HashMap<String, Option<ID2D1Bitmap>>,
        icon_jobs: Queue,
        thumb_jobs: Queue,
        icon_order: std::collections::VecDeque<String>,
        thumb_budget: super::ThumbBudget,
        pub ink: std::cell::RefCell<crate::ink::Frame>,
        text_layouts: std::cell::RefCell<TextLayouts>,
        font_ui: IDWriteTextFormat,
        font_ui_bold: IDWriteTextFormat,
        font_ui_italic: IDWriteTextFormat,
        font_small: IDWriteTextFormat,
        font_small_wrap: IDWriteTextFormat,
        font_center: IDWriteTextFormat,
        font_right: IDWriteTextFormat,
        menu_canvas: Option<luma_ui::LumaCanvas>,
        pub embedded_menus: [luma_ui::menu::EmbeddedMenu; 2],
        target: ID2D1HwndRenderTarget,
        _dw_factory: IDWriteFactory,
        _d2d_factory: ID2D1Factory,
        pub hits: Vec<HitRegion>,
        pub headers: Vec<(PaneId,Vec<luma_ui::details_header::Column>)>,
        popup_hit_start: usize,
        submenu_hit_start: Option<usize>,
        /// Ordered list of currently enabled focusable toolbar/nav/command targets (zero black-hole Tab slots).
        pub focusable_hits: Vec<HitTarget>,
        pub max_scroll_left: f32,
        pub max_scroll_right: f32,
        pub breadcrumb_max_scroll: f32,
        crumb_metrics:std::collections::HashMap<String,(String,f32)>,
        pub addr_text_left: f32,
        pub search_text_left: f32,
        pub rename_text_left: f32,
        pub active_caret_pos: (f32, f32),
        pub sidebar_rect: (f32, f32, f32, f32),
        pub status_bar_rect: (f32, f32, f32, f32),
        pub inspector_rect: (f32, f32, f32, f32),
        pub sidebar_max_scroll: f32,
        pub tab_strip_rect: (f32, f32, f32, f32),
        pub tab_max_scroll_x: f32,
        pub tab_rects: Vec<(f32, f32)>,
        pub left_pane_rect: (f32, f32, f32, f32),
        pub right_pane_rect: (f32, f32, f32, f32),
        pub preview_pane_rect: (f32, f32, f32, f32),
        pub preview_box_rect: (f32, f32, f32, f32),
        pub transport_layout: Option<luma_ui::media_transport::Layout>,
        pub preview_max_scroll: f32,
        pub quick_look_max_scroll: f32,
        pub settings_max_scroll: f32,
        pub settings_metrics:Option<luma_ui::ScrollMetrics>,
        pub col_chooser_max_scroll: f32,
        pub col_chooser_height: f32,
        pub details_max_scroll_x_left: f32,
        pub details_max_scroll_x_right: f32,
        pub cached_preview_body: String,
        cached_preview_sig: (usize, usize, u32, u32),
        icon_fade_started: HashMap<String, std::time::Instant>,
        pub has_active_thumb_fade: bool,
        pub has_deferred_icons: bool,
        /// r142: Client-space DIP center of the active pane's primary-selected file/drive icon (QuickLook zoom origin).
        pub primary_icon_center: Option<(f32, f32)>,
    }

    impl Drop for FilesRenderer {
        fn drop(&mut self) {
            self.icon_cache.clear();
            self.thumb_budget = Default::default();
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

    fn file_accent(alpha: f32) -> D2D1_COLOR_F {
        crate::appearance::palette().accent.with_alpha(alpha).to_d2d()
    }

    #[test]
    fn file_accent_preserves_interaction_opacity() {
        let accent = crate::appearance::palette().accent;
        for a in [0., 0.18, 0.95, 1.] {
            let color = file_accent(a);
            assert_eq!((color.r, color.g, color.b, color.a), (accent.r, accent.g, accent.b, a));
        }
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

    fn system_text_scale() -> f32 {
        use windows::Win32::System::Registry::*;
        let mut percent=100u32;
        let mut bytes=4;
        let result=unsafe{RegGetValueW(HKEY_CURRENT_USER,w!("Software\\Microsoft\\Accessibility"),w!("TextScaleFactor"),
            RRF_RT_REG_DWORD,None,Some((&mut percent as *mut u32).cast()),Some(&mut bytes))};
        // 固定高度的工具栏和 24 像素紧凑行需要保留上下内边距。
        if result.is_ok(){percent.clamp(100,135) as f32/100.0}else{1.0}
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
                let text_factor=system_text_scale();
                let font_ui = make_font(&dw_factory, 12.5 * text_factor, false, false, false, false)?;
                let font_ui_bold = make_font(&dw_factory, 12.5 * text_factor, true, false, false, false)?;
                let font_ui_italic = {
                    let fmt = dw_factory.CreateTextFormat(
                        w!("Segoe UI Variable"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_ITALIC,
                        DWRITE_FONT_STRETCH_NORMAL,
                        12.0 * text_factor,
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
                let font_small = make_font(&dw_factory, 11.0 * text_factor, false, false, false, false)?;
                let font_small_wrap = make_font(&dw_factory, 11.5 * text_factor, false, false, false, true)?;
                let font_center = make_font(&dw_factory, 12.0 * text_factor, false, true, false, false)?;
                let font_right = make_font(&dw_factory, 11.5 * text_factor, false, false, true, false)?;

                Ok(Self {
                    hwnd,
                    menu_canvas: None,
                    embedded_menus: Default::default(),
                    _d2d_factory: d2d_factory,
                    _dw_factory: dw_factory,
                    target,
                    text_layouts: Default::default(),
                    font_ui,
                    font_ui_bold,
                    font_ui_italic,
                    font_small,
                    font_small_wrap,
                    font_center,
                    font_right,
                    hits: Vec::with_capacity(256),
                    headers: Vec::new(),
                    popup_hit_start: 0,
                    submenu_hit_start: None,
                    focusable_hits: Vec::with_capacity(32),
                    max_scroll_left: 0.0,
                    max_scroll_right: 0.0,
                    breadcrumb_max_scroll: 0.0,
                    crumb_metrics:Default::default(),
                    addr_text_left: 150.0,
                    search_text_left: 900.0,
                    rename_text_left: 0.0,
                    active_caret_pos: (200.0, 68.0),
                    sidebar_rect: (0.0, 0.0, 0.0, 0.0),
                    status_bar_rect: (0.0, 0.0, 0.0, 0.0),
                    inspector_rect: (0.0, 0.0, 0.0, 0.0),
                    sidebar_max_scroll: 0.0,
                    tab_strip_rect: (10.0, 0.0, 600.0, 38.0),
                    tab_max_scroll_x: 0.0,
                    tab_rects: Vec::new(),
                    left_pane_rect: (0.0, 0.0, 0.0, 0.0),
                    right_pane_rect: (0.0, 0.0, 0.0, 0.0),
                    preview_pane_rect: (0.0, 0.0, 0.0, 0.0),
                    preview_box_rect: (0.0, 0.0, 0.0, 0.0),
                    transport_layout: None,
                    preview_max_scroll: 0.0,
                    quick_look_max_scroll: 0.0,
                settings_max_scroll: 0.0,
                settings_metrics:None,
                    col_chooser_max_scroll: 0.0,
                    col_chooser_height: 0.0,
                    details_max_scroll_x_left: 0.0,
                    details_max_scroll_x_right: 0.0,
                    cached_preview_body: String::new(),
                    cached_preview_sig: (0, 0, 0, 0),
                    cached_preview_bmp: None,
                    icon_cache: HashMap::with_capacity(64),
                    icon_jobs: Queue::default(),
                    thumb_jobs: Queue::default(),
                    icon_order: Default::default(),
                    thumb_budget: Default::default(),
                    ink: Default::default(),
                    icon_fade_started: HashMap::with_capacity(64),
                    has_active_thumb_fade: false,
                    has_deferred_icons: false,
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

        // 收起时移除菜单和子菜单的命中区域。
        pub fn popup_contains(&self, x: f32, y: f32) -> bool {
            self.hits.get(self.popup_hit_start..).unwrap_or_default().iter().any(|h| {
                x >= h.rect.left && x <= h.rect.right && y >= h.rect.top && y <= h.rect.bottom
            })
        }

        pub fn discard_submenu_hits(&mut self) {
            if let Some(start) = self.submenu_hit_start.take() { self.hits.truncate(start); }
        }

        pub fn discard_popup_hits(&mut self) {
            self.submenu_hit_start = None;
            self.hits.truncate(self.popup_hit_start);
        }

        pub fn hit_test(&self, x: f32, y: f32) -> Option<HitTarget> {
            self.hit_test_with_rect(x, y).map(|(t, _)| t)
        }

        pub fn hit_test_with_rect(&self, x: f32, y: f32) -> Option<(HitTarget, D2D_RECT_F)> {
            for h in self.hits.iter().rev() {
                if x >= h.rect.left && x <= h.rect.right && y >= h.rect.top && y <= h.rect.bottom {
                    return Some((h.target.clone(), h.rect));
                }
            }
            None
        }

        fn draw_card_ink(&self, state: &LumaFilesState, rect: luma_ui::RectF, radius: f32) {
            self.ink.borrow_mut().add_card(rect, radius);
            if let Some(canvas) = &self.menu_canvas {
                canvas.draw_ripples_for_card(&state.ripples, rect, &crate::appearance::palette(), 1.);
            }
        }

        pub fn rect_for_file_row(&self, pane: PaneId, idx: usize) -> Option<(f32, f32, f32, f32)> {
            self.hits.iter().find_map(|h| match h.target {
                HitTarget::FileRow { pane: p, idx: i } if p == pane && i == idx => {
                    Some((h.rect.left, h.rect.top, h.rect.right, h.rect.bottom))
                }
                _ => None,
            })
        }

        pub fn fit_extra_column(&self, state: &LumaFilesState, pane: PaneId, key: &str) -> f32 {
            let header = crate::property_columns::find_property_column(key).map(|p|p.display_name).unwrap_or(key);
            let rows = &state.current_tab().pane(pane).extra_props;
            let width = state.fit_rows(pane)
                .filter_map(|row| rows.get(&row.full_path)?.get(key))
                .map(|value| self.measure_text_width(value, &self.font_small) + 18.)
                .fold(self.measure_text_width(header, &self.font_small) + 28., f32::max);
            crate::property_columns::clamp_extra_col_width(width)
        }

        pub fn auto_fit_col_width(
            &self,
            state: &LumaFilesState,
            pane: PaneId,
            col: crate::state::DetailsColKind,
        ) -> f32 {
            let header_lbl = match col {
                crate::state::DetailsColKind::Name => "名称",
                crate::state::DetailsColKind::Modified => "修改日期",
                crate::state::DetailsColKind::Created => "创建时间",
                crate::state::DetailsColKind::FileType => "类型",
                crate::state::DetailsColKind::Extension => "扩展名",
                crate::state::DetailsColKind::Size => "大小",
                crate::state::DetailsColKind::Tag => "标记",
            };
            let mut max_w = self.measure_text_width(header_lbl, &self.font_small) + 28.0;
            for row in state.fit_rows(pane) {
                let w = match col {
                    crate::state::DetailsColKind::Name => {
                        let extra = if state.show_checkboxes { 58.0 } else { 38.0 };
                        let name = state.format_display_name(row);
                        if let Some(alias) = state.effective_alias(&row.full_path)
                            && alias != name
                        {
                            self.measure_text_width(&alias, &self.font_ui)
                                + 6.0 + self.measure_text_width(name, &self.font_ui_italic) + extra
                        } else {
                            self.measure_text_width(name, &self.font_ui) + extra
                        }
                    }
                    crate::state::DetailsColKind::Modified => {
                        self.measure_text_width(&row.modified_display, &self.font_small) + 18.0
                    }
                    crate::state::DetailsColKind::Created => {
                        let s = if row.created_display.is_empty() { "—" } else { &row.created_display };
                        self.measure_text_width(s, &self.font_small) + 18.0
                    }
                    crate::state::DetailsColKind::FileType => {
                        self.measure_text_width(&row.type_display(), &self.font_small) + 18.0
                    }
                    crate::state::DetailsColKind::Extension => {
                        let ext = if row.is_dir {
                            "—".to_string()
                        } else {
                            row.full_path
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| format!(".{e}"))
                                .unwrap_or_else(|| "—".to_string())
                        };
                        self.measure_text_width(&ext, &self.font_small) + 18.0
                    }
                    crate::state::DetailsColKind::Size => {
                        self.measure_text_width(&row.size_display, &self.font_right) + 20.0
                    }
                    crate::state::DetailsColKind::Tag => 58.0,
                };
                if w > max_w {
                    max_w = w;
                }
            }
            max_w.ceil()
        }

        fn item_zones(&mut self, pane: PaneId, idx: usize, bounds: luma_ui::RectF, zones: [luma_ui::RectF; 2]) {
            for z in zones {
                let (l,t) = (bounds.x.max(z.x), bounds.y.max(z.y));
                let (r,b) = (bounds.right().min(z.right()), bounds.bottom().min(z.bottom()));
                if l < r && t < b {
                    self.push_hit(l,t,r,b,HitTarget::FileNameZone { pane, idx });
                }
            }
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
                if matches!(h.target, HitTarget::FileNameZone { .. } | HitTarget::FileCheckbox { .. }) {
                    continue;
                }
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

        fn bind_row(&self, rect: luma_ui::RectF, radius: f32, selected: bool, hover: f32, down: bool, alpha: f32) {
            self.ink.borrow_mut().rows.push(luma_ui::click_feedback::ClickSurface::new(rect, radius));
            if let Some(c) = &self.menu_canvas {
                c.draw_file_row(rect, radius, &crate::appearance::palette(), selected, hover, down, alpha);
            }
        }

        fn bind_reveal(&self, rect: luma_ui::RectF, radius: f32, hover: f32, alpha: f32) {
            self.ink.borrow_mut().rows.push(luma_ui::click_feedback::ClickSurface::new(rect, radius));
            if let Some(c) = &self.menu_canvas {
                c.draw_file_reveal(rect, radius, &crate::appearance::palette(), hover, alpha);
            }
        }

        /// r140: 140ms smooth hover/press background for in-window popup menu rows (exact-keyed to push_hit rect).
        fn draw_popup_row_bg(&self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32, enabled: bool) -> f32 {
            if !enabled {
                return 0.0;
            }
            let (raw_hov, prs) = self.modal_btn_state(state, l, t, r, b);
            let ht = state.hover_t(Self::rect_hover_key(l, t, r, b), raw_hov);
            let dy = if prs { 1.0 } else { 0.0 };
            self.bind_row(luma_ui::RectF::new(l + 5., t + dy, r - l - 10., b - t), 6., false, ht, prs, 1.);
            dy
        }

        // 绘制跟随强调色的键盘焦点环。
        fn draw_focus_ring(&self, l: f32, t: f32, r: f32, b: f32, rad: f32) {
            let col = file_accent(0.95);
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

        fn draw_vector_checkbox(
            &self,
            x: f32,
            y: f32,
            size: f32,
            checked: bool,
            _accent: D2D1_COLOR_F,
            _border_col: D2D1_COLOR_F,
        ) {
            if let Some(canvas) = &self.menu_canvas {
                let box_rect = luma_ui::RectF::new(x.round(), y.round(), size, size);
                self.ink.borrow_mut().checks.push(luma_ui::click_feedback::ClickSurface::new(box_rect, (size - 1.3) * 0.24 + 0.65));
                canvas.draw_checkbox_mark(box_rect,
                    if checked { 1. } else { 0. }, false, &crate::appearance::palette(), 0., 1.);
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
            if text.is_empty() {
                return;
            }
            if let Some(br) = self.brush(col) {
                if let Some(layout) = self.text_layouts.borrow_mut().get(&self._dw_factory, text, fmt, r - l, b - t) {
                    let mut origin = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default().point;
                    origin.X = l;
                    origin.Y = t;
                    unsafe {
                        self.target.DrawTextLayout(origin, &layout, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    }
                    return;
                }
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
                    self.fill_rr(sl, t + 4.0, sr, b - 4.0, 3.0, file_accent(0.36));
                }
            }
            self.draw_text(&input.text, &self.font_ui, l - scroll_x, t, (r - scroll_x).max(l + 16000.0), b, text_col);
            let caret_x = (l + caret_rel - scroll_x).clamp(l, r - 2.0);
            self.fill_rr(caret_x, t + 5.0, caret_x + 1.5, b - 5.0, 0.5, accent);
            self.active_caret_pos = (caret_x, b + 2.0);
            self.pop_clip();
        }

        fn draw_ui_icon(&self, icon: luma_ui::icons::LumaIcon, cx: f32, cy: f32, sz: f32, col: D2D1_COLOR_F) {
            if let Some(br) = self.brush(col) {
                luma_ui::icons::d2d::draw_icon(
                    &self.target,
                    &br,
                    icon,
                    cx,
                    cy,
                    sz,
                    luma_ui::theme::Rgba::new(col.r, col.g, col.b, col.a),
                );
            }
        }

        fn draw_luma_pc_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::ThisPc, x + sz * 0.5, y + sz * 0.5, sz, pal.accent.to_d2d());
        }

        fn draw_luma_printer_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::Printer, x + sz * 0.5, y + sz * 0.5, sz, pal.accent.to_d2d());
        }

        fn get_drive_native_icon_bitmap(&mut self, drive_root: &str, large: bool) -> Option<ID2D1Bitmap> {
            self.drive_bitmap(drive_root, if large { 64 } else { 16 })
        }

        fn drive_bitmap(&mut self, drive_root: &str, px: i32) -> Option<ID2D1Bitmap> {
            let key = format!("drive_icon:{px}:{drive_root}");
            if let Some(cached) = self.icon_cache.get(&key) {
                return cached.clone();
            }
            self.icon_jobs.request(key, Job { path: drive_root.into(), large: px > 16, source: Source::Drive(px) });
            None
        }

        pub fn invalidate_volume_images(&mut self) {
            self.icon_jobs.reset();
            self.thumb_jobs.reset();
            self.icon_cache.clear();
            self.icon_order.clear();
            self.thumb_budget = Default::default();
            self.icon_fade_started.clear();
        }
        fn draw_luma_drive_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::Drive, x + sz * 0.5, y + sz * 0.5, sz, pal.text_secondary.to_d2d());
        }

        fn draw_luma_recycle_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::RecycleBin, x + sz * 0.5, y + sz * 0.5, sz, pal.text_secondary.to_d2d());
        }

        fn draw_luma_network_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::Network, x + sz * 0.5, y + sz * 0.5, sz, pal.accent.to_d2d());
        }

        /// Unified `luma-ui` Fluent Folder Vector Icon
        fn draw_luma_folder_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::Folder, x + sz * 0.5, y + sz * 0.5, sz, pal.accent.to_d2d());
        }

        /// Unified `luma-ui` fallback vector file icon
        fn draw_luma_file_icon(&self, x: f32, y: f32, sz: f32) {
            let pal = crate::appearance::palette();
            self.draw_ui_icon(luma_ui::icons::LumaIcon::File, x + sz * 0.5, y + sz * 0.5, sz, pal.text_secondary.to_d2d());
        }

        fn extract_image(job: Job) -> Option<Pixels> {
            let mut flags = SHGFI_ICON | if job.large { SHGFI_LARGEICON } else { SHGFI_SMALLICON };
            let attrs = match job.source {
                Source::Thumbnail(px) => return Self::extract_shell_image_bgra(&job.path, px, false),
                Source::Folder => {
                    if !job.path.join("desktop.ini").exists() {
                        return None;
                    }
                    FILE_ATTRIBUTE_DIRECTORY
                }
                Source::Drive(px) => {
                    if px > 16 && let Some(icon) = Self::extract_shell_image_bgra(&job.path, px, true) {
                        return Some(icon);
                    }
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0)
                }
                Source::File => FILE_ATTRIBUTE_NORMAL,
                Source::GenericFile => {
                    flags |= SHGFI_USEFILEATTRIBUTES;
                    FILE_ATTRIBUTE_NORMAL
                }
                Source::GenericFolder => {
                    flags |= SHGFI_USEFILEATTRIBUTES;
                    FILE_ATTRIBUTE_DIRECTORY
                }
            };
            let mut sfi = SHFILEINFOW::default();
            let path = HSTRING::from(job.path.as_os_str());
            unsafe {
                let result = SHGetFileInfoW(&path, attrs, Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, flags);
                if result == 0 || sfi.hIcon.is_invalid() {
                    return None;
                }
                let mut info = ICONINFO::default();
                let got = GetIconInfo(sfi.hIcon, &mut info);
                let _ = DestroyIcon(sfi.hIcon);
                got.ok()?;
                let mut pixels = None;
                if !info.hbmColor.is_invalid() {
                    pixels = Self::hbitmap_to_bgra_pixels(info.hbmColor);
                    let _ = DeleteObject(info.hbmColor.into());
                }
                if !info.hbmMask.is_invalid() {
                    let _ = DeleteObject(info.hbmMask.into());
                }
                pixels
            }
        }
        fn hbitmap_to_bgra_pixels(hbm: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
            use windows::Win32::Graphics::Gdi::{
                BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, GetDC, GetDIBits,
                GetObjectW, ReleaseDC,
            };
            unsafe {
                let mut bm = BITMAP::default();
                let got = GetObjectW(
                    hbm.into(),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some(&mut bm as *mut _ as *mut _),
                );
                if got == 0 || bm.bmWidth <= 0 || bm.bmHeight == 0 {
                    return None;
                }
                let w = bm.bmWidth as u32;
                let h = bm.bmHeight.unsigned_abs();
                let (stride, total_bytes) = super::compute_checked_bgra_layout(
                    w,
                    h,
                    super::MAX_THUMB_BITMAP_DIM,
                    super::MAX_THUMB_BITMAP_BYTES,
                )?;
                let mut pixels = Vec::new();
                pixels.try_reserve_exact(total_bytes).ok()?;
                pixels.resize(total_bytes, 0);
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = w as i32;
                bmi.bmiHeader.biHeight = -(h as i32);
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = BI_RGB.0;
                let hdc = GetDC(None);
                if hdc.is_invalid() {
                    return None;
                }
                let lines = GetDIBits(
                    hdc,
                    hbm,
                    0,
                    h,
                    Some(pixels.as_mut_ptr() as *mut _),
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
                ReleaseDC(None, hdc);
                if lines <= 0 || (lines as u32) > h {
                    return None;
                }
                if super::validate_bgra_buffer(
                    w,
                    h,
                    pixels.len(),
                    super::MAX_THUMB_BITMAP_DIM,
                    super::MAX_THUMB_BITMAP_BYTES,
                ) != Some(stride)
                {
                    return None;
                }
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
                Some((w, h, pixels))
            }
        }

        fn extract_shell_image_bgra(full_path: &std::path::Path, size_px: i32, icon: bool) -> Option<(u32, u32, Vec<u8>)> {
            use windows::Win32::Foundation::SIZE;
            use windows::Win32::Graphics::Gdi::DeleteObject;
            use windows::Win32::UI::Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT,
                SIIGBF_THUMBNAILONLY, SIIGBF_ICONONLY,
            };
            let path_s = full_path.to_string_lossy();
            if path_s.is_empty() || path_s.contains('\0') {
                return None;
            }
            let clamped_px = size_px.clamp(16, 512);
            let wide: Vec<u16> = path_s.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let factory: IShellItemImageFactory =
                    SHCreateItemFromParsingName(windows::core::PCWSTR(wide.as_ptr()), None).ok()?;
                let hbm = factory
                    .GetImage(
                        SIZE { cx: clamped_px, cy: clamped_px },
                        (if icon { SIIGBF_ICONONLY } else { SIIGBF_THUMBNAILONLY }) | SIIGBF_RESIZETOFIT,
                    )
                    .ok()?;
                if hbm.is_invalid() {
                    return None;
                }
                let out = Self::hbitmap_to_bgra_pixels(hbm);
                let _ = DeleteObject(hbm.into());
                out
            }
        }

        fn drain_ready_images(&mut self) {
            let started = std::time::Instant::now();
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let mut uploads = 0;
            for (thumb, limit) in [(true, 2), (false, 8)] {
                for _ in 0..limit {
                    if started.elapsed() >= std::time::Duration::from_millis(2) {
                        break;
                    }
                    let queue = if thumb { &self.thumb_jobs } else { &self.icon_jobs };
                    let Some((key, data)) = queue.pop() else { break };
                    self.upload_image(key, data, thumb, &props);
                    uploads += 1;
                }
            }
            if uploads > 0 && std::env::var_os("LUMA_LOCATION_PROBE").is_some() {
                tracing::info!(uploads, us = started.elapsed().as_micros() as u64, "image_upload");
            }
        }

        fn upload_image(&mut self, cache_key: String, bgra_opt: Option<Pixels>, thumb: bool, props: &D2D1_BITMAP_PROPERTIES) {
                let bytes = bgra_opt.as_ref().map_or(0, |(_, _, data)| data.len());
                let bmp = bgra_opt.and_then(|(w, h, pixels)| {
                    let stride = w.checked_mul(4)?;
                    unsafe {
                        self.target
                            .CreateBitmap(
                                D2D_SIZE_U { width: w, height: h },
                                Some(pixels.as_ptr() as *const _),
                                stride,
                                props,
                            )
                            .ok()
                    }
                });
                if bmp.is_some() && shell_core::anim::effective_motion_level() > 0 {
                    self.icon_fade_started.insert(cache_key.clone(), std::time::Instant::now());
                }
                self.icon_cache.insert(cache_key.clone(), bmp);
                if thumb {
                    for key in self.thumb_budget.admit(cache_key, bytes) {
                        self.icon_cache.remove(&key);
                        self.icon_fade_started.remove(&key);
                    }
                } else {
                    self.icon_order.push_back(cache_key);
                    if self.icon_order.len() > 1024 && let Some(old) = self.icon_order.pop_front() {
                        self.icon_cache.remove(&old);
                        self.icon_fade_started.remove(&old);
                    }
                }
        }

        fn load_grid_bitmap(&mut self, row: &crate::state::FileRow, large: bool, thumb_px: i32) -> Option<(ID2D1Bitmap, f32, bool)> {
            if let Some(root) = row.drive_root() {
                return self.drive_bitmap(root, if large { thumb_px.max(64) } else { 16 })
                    .map(|icon| (icon, 1., false));
            }
            let full_path = &row.full_path;
            let is_dir = row.is_dir;
            let ext = if is_dir {
                String::new()
            } else {
                full_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default()
            };
            let is_media_thumb = large && thumb_px > 0
                && (is_dir || matches!(
                    ext.as_str(),
                    "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "flv" | "m4v"
                        | "ts" | "mts" | "3gp" | "mpeg" | "mpg"
                        | "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
                        | "avif" | "heic" | "heif" | "tif" | "tiff" | "jpe" | "jfif"
                        | "dng" | "cr2" | "cr3" | "nef" | "arw" | "orf" | "raf" | "rw2" | "pdf" | "docx" | "pptx" | "xlsx" | "svg"
                ));
            let size_tag = if large { "L:" } else { "S:" };
            let per_file = matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "msi");
            let mut specific = None;
            if !row.cloud_placeholder && (is_dir || per_file || is_media_thumb) {
                let path = normalize_path_key(&full_path.to_string_lossy());
                let (key, source) = if is_media_thumb {
                    (super::thumbnail_key(&path, thumb_px, row.modified_epoch, row.size_bytes), Source::Thumbnail(thumb_px))
                } else if is_dir {
                    (format!("{size_tag}d:{path}"), Source::Folder)
                } else {
                    (format!("{size_tag}p:{}:{:?}:{path}", row.modified_epoch, row.size_bytes), Source::File)
                };
                match self.icon_cache.get(&key).cloned() {
                    Some(Some(bmp)) => {
                        if is_media_thumb { self.thumb_budget.touch(&key); }
                        return self.icon_alpha(bmp, &key).map(|(bmp, a)| (bmp, a, is_media_thumb));
                    }
                    Some(None) => {}
                    None => specific = Some((key, Job { path: full_path.clone(), large, source })),
                }
            }
            let generic = if is_dir { format!("{size_tag}__dir__") } else { format!("{size_tag}e:.{ext}") };
            let cached = self.icon_cache.get(&generic).cloned();
            if cached.is_none() {
                let (path, source) = if is_dir {
                    ("folder".into(), Source::GenericFolder)
                } else if ext.is_empty() {
                    ("file".into(), Source::GenericFile)
                } else {
                    (format!("dummy.{ext}").into(), Source::GenericFile)
                };
                self.icon_jobs.request(generic.clone(), Job { path, source, large });
            }
            if let Some((key, job)) = specific {
                let queue = if is_media_thumb { &mut self.thumb_jobs } else { &mut self.icon_jobs };
                queue.request(key, job);
            }
            self.icon_alpha(cached.flatten()?, &generic).map(|(bmp, a)| (bmp, a, false))
        }
        fn icon_alpha(&mut self, bmp: ID2D1Bitmap, cache_key: &str) -> Option<(ID2D1Bitmap, f32)> {
            if shell_core::anim::effective_motion_level() == 0 {
                self.icon_fade_started.clear();
                return Some((bmp, 1.0));
            }
            let alpha = if let Some(&t0) = self.icon_fade_started.get(cache_key) {
                let p = (t0.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
                if p >= 1.0 {
                    self.icon_fade_started.remove(cache_key);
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

        pub fn invalidate_preview_bitmap(&mut self) {
            self.cached_preview_sig = (0,0,0,0);
            self.cached_preview_bmp = None;
        }

        fn draw_sheet(&mut self,state:&LumaFilesState,b:luma_ui::RectF,large:bool)->Option<f32>{
            let PreviewContentUi::Table{sheet,rows,sheet_index,sheet_count,truncated}=state.displayed_preview() else{return None;};
            let canvas=self.menu_canvas.as_ref()?;
            let data=luma_ui::sheet_grid::Sheet{name:sheet,rows,page:*sheet_index,count:*sheet_count,truncated:*truncated,has_original:state.registered_preview.is_some()};
            let scroll=if large{state.quick_look_scroll_y}else{state.preview_scroll_y};
            let interactive=if large{!state.closing_quicklook && !state.modal_anim.active}else{state.active_popup==ActivePopup::None};
            if interactive {self.hits.push(HitRegion{rect:b.to_d2d(),target:HitTarget::ModalBody});}
            let cursor=if interactive{state.hover_pos}else{(-1.,-1.)};
            Some(state.sheet_grids[large as usize].borrow_mut().draw(canvas,&crate::appearance::palette(),b,data,state.sheet_cursor,scroll,
                cursor,state.pressed_pos,|rect,a|if interactive{self.hits.push(HitRegion{rect:rect.to_d2d(),target:HitTarget::SheetAction(a)});}))
        }

        fn sheet_return(&mut self,state:&LumaFilesState,b:luma_ui::RectF){
            if !state.sheet_cursor.original || !matches!(state.preview,PreviewContentUi::Table{..}){return;}
            if let Some(canvas)=self.menu_canvas.as_ref(){
                let hot=b.contains(state.hover_pos.0,state.hover_pos.1);
                let down=hot && state.pressed_pos.is_some_and(|(x,y)|b.contains(x,y));
                canvas.draw_button(b,"返回表格",luma_ui::ButtonTone::Tinted,&crate::appearance::palette(),hot as u8 as f32,down as u8 as f32,1.);
                self.hits.push(HitRegion{rect:b.to_d2d(),target:HitTarget::SheetAction(luma_ui::sheet_grid::Action::Original)});
            }
        }

        fn document_controls(&mut self, state:&LumaFilesState, large:bool, l:f32, r:f32, y:f32) {
            let PreviewContentUi::Image {pdf_page:page,pdf_page_count:Some(total),..} = &state.preview else {return};
            let Some(c) = self.menu_canvas.as_ref() else {return};
            let interactive = if large {
                !state.closing_quicklook && !state.modal_anim.active
            } else { state.active_popup == ActivePopup::None };
            let pointer = if interactive { state.hover_pos } else { (-1., -1.) };
            state.document_pagers[large as usize].borrow_mut().pending(*page, state.preview_pdf_page);
            let controls = state.document_pagers[large as usize].borrow_mut().draw(
                &crate::appearance::palette(), state.pressed_pos, c, l, r, y, *page, *total, pointer,
            );
            if !interactive { return; }
            for (rect,delta) in controls {
                self.push_hit(rect.x,rect.y,rect.x+rect.w,rect.y+rect.h,HitTarget::PdfStep(delta));
            }
        }

        fn ensure_preview_bitmap(&mut self, png_bytes: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap> {
            if png_bytes.is_empty()
                || png_bytes.len() > super::MAX_PREVIEW_BITMAP_BYTES
                || w == 0
                || h == 0
            {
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
                let (stride, total_bytes) = super::compute_checked_bgra_layout(
                    bw,
                    bh,
                    super::MAX_PREVIEW_BITMAP_DIM,
                    super::MAX_PREVIEW_BITMAP_BYTES,
                )?;
                let mut pixels = Vec::new();
                pixels.try_reserve_exact(total_bytes).ok()?;
                pixels.resize(total_bytes, 0);
                conv.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
                if super::validate_bgra_buffer(
                    bw,
                    bh,
                    pixels.len(),
                    super::MAX_PREVIEW_BITMAP_DIM,
                    super::MAX_PREVIEW_BITMAP_BYTES,
                ) != Some(stride)
                {
                    return None;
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
            self.draw_page_bitmap(bmp,l,t,r,b,(0.,1.));
        }

        fn draw_page_bitmap(&self, bmp:&ID2D1Bitmap,l:f32,t:f32,r:f32,b:f32,(dx,opacity):(f32,f32)) {
            if r<=l || b<=t {return;}
            let bw = (r - l).max(1.0);
            let bh = (b - t).max(1.0);
            let sz = unsafe { bmp.GetSize() };
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return;
            }
            let scale = (bw / sz.width).min(bh / sz.height).min(1.0);
            let dw = sz.width * scale;
            let dh = sz.height * scale;
            let dl = l + dx + (bw - dw) * 0.5;
            let dt = t + (bh - dh) * 0.5;
            let dst = rect_f(dl, dt, dl + dw, dt + dh);
            if dx != 0. { self.push_clip(l,t,r,b); }
            unsafe {
                self.target.DrawBitmap(
                    bmp,
                    Some(&dst),
                    opacity,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            if dx != 0. { self.pop_clip(); }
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
            self.transport_layout=None;
            self.drain_ready_images();
            if self.menu_canvas.is_none() {
                use windows::core::Interface;
                self.menu_canvas = self.target.cast().ok().and_then(|target|
                    luma_ui::LumaCanvas::from_render_target(self._d2d_factory.clone(), self._dw_factory.clone(), target).ok());
            }
            if let Some(canvas) = self.menu_canvas.as_mut() {
                canvas.set_file_reveal(state.hover_pos, matches!(state.active_popup, ActivePopup::None)
                    && !state.conflict_dialog.is_visible());
            }
            self.text_layouts.get_mut().begin_frame();
            self.hits.clear();
            self.headers.clear();
            self.ink.get_mut().clear();
            self.focusable_hits.clear();
            self.has_active_thumb_fade = false;
            self.has_deferred_icons = false;
            self.primary_icon_center = None;
            let pal = crate::appearance::palette();
            let bg = pal.window_bg.to_d2d();
            let surface = pal.sidebar_bg.to_d2d();
            let surface2 = pal.card_bg.to_d2d();
            let border = pal.card_border.to_d2d();
            let text_main = pal.text_primary.to_d2d();
            let text_dim = pal.text_secondary.to_d2d();
            let accent = pal.accent.to_d2d();
            let accent_bg = pal.accent_soft.to_d2d();

            unsafe {
                self.target.BeginDraw();
                self.target.Clear(Some(&bg));
            }
            if let Some(canvas) = &self.menu_canvas {
                canvas.draw_ripples_for_layer(&state.ripples, luma_ui::RippleLayer::Base, &pal, 1.);
            }

            // 1. Custom Borderless Titlebar + Connected Folder-Tab Bar (0..38, r206)
            self.fill_rr(0.0, 0.0, width, 38.0, 0.0, bg);
            self.draw_card_ink(state, luma_ui::RectF::new(0., 0., width, 38.), 0.);
            // Continuous 1px rail seam at bottom of titlebar (bridged seamlessly by active tab)
            let rail_seam = crate::appearance::palette().text_primary.with_alpha(0.12).to_d2d();
            self.draw_line_w(0.0, 37.5, width, 37.5, 1.0, rail_seam);
            let win_ctrl_w = 138.0;
            let add_btn_w = 28.0;
            let add_gap = 6.0;
            let strip_left = 10.0f32;
            let strip_right = (width - win_ctrl_w - add_btn_w - add_gap - 12.0).max(strip_left + 120.0);
            let strip_w = (strip_right - strip_left).max(1.0);
            let n_tabs = state.tabs.len().max(1);
            let tab_layout = luma_ui::tab_bar::compute_tab_strip_layout(strip_w, n_tabs, state.tab_scroll_x);
            let tab_gap = tab_layout.tab_gap;
            let tw = tab_layout.tab_width;
            let total_tabs_w = tab_layout.total_width;
            self.tab_strip_rect = (strip_left, 0.0, strip_right, 38.0);
            self.tab_max_scroll_x = tab_layout.max_scroll_x;
            let scroll_x = tab_layout.clamped_scroll_x;
            self.tab_rects.clear();

            unsafe {
                self.target.PushAxisAlignedClip(
                    &D2D_RECT_F { left: strip_left, top: 0.0, right: strip_right, bottom: 38.5 },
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
                let close_w = 32.0;
                let hit_l = tx.max(strip_left);
                let hit_r = (tx + tw - close_w).min(strip_right);
                let (tab_ht, tab_prs) = self.btn_hover_t(state, hit_l, 5.0, hit_r.max(hit_l), 38.0);
                let fill = if dragging_this {
                    pal.card_hover.to_d2d()
                } else if active {
                    // Match toolbar `surface` seamlessly so the active tab fuses into the panel below
                    surface
                } else if tab_prs {
                    crate::appearance::palette().card_bg.with_alpha(0.96).to_d2d()
                } else {
                    rgba(
                        0.085 + 0.042 * tab_ht,
                        0.096 + 0.050 * tab_ht,
                        0.124 + 0.068 * tab_ht,
                        0.92 + 0.06 * tab_ht,
                    )
                };
                let ty_off = if tab_prs && !dragging_this && !active { 1.0 } else { 0.0 };
                if active || dragging_this {
                    // Active folder-tab: rounded top, open bottom, fuses seamlessly into toolbar at y = 38.0
                    let top_y = 5.0;
                    unsafe {
                        self.target.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: tx - 1.0,
                                top: top_y - 1.0,
                                right: tx + tw + 1.0,
                                bottom: 38.5,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                    }
                    self.fill_rr(tx, top_y, tx + tw, 46.0, 8.0, fill);
                    self.bind_reveal(luma_ui::RectF::new(tx, top_y, tw, 46. - top_y), 8., tab_ht, 1.);
                    let active_edge = if dragging_this {
                        accent
                    } else {
                        crate::appearance::palette().text_primary.with_alpha(0.16 + 0.08 * tab_ht).to_d2d()
                    };
                    self.stroke_rr(tx + 0.5, top_y + 0.5, tx + tw - 0.5, 46.0, 8.0, active_edge);
                    // Crisp top accent bar on active tab
                    let bar_pad = 10.0f32.min(tw * 0.2);
                    self.fill_rr(tx + bar_pad, top_y + 0.5, tx + tw - bar_pad, top_y + 2.7, 1.2, accent);
                    unsafe {
                        self.target.PopAxisAlignedClip();
                    }
                } else {
                    // Inactive folder-tab: crisp individual outline clearly delineating each tab above rail seam
                    let top_y = 6.5 + ty_off;
                    unsafe {
                        self.target.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: tx - 1.0,
                                top: top_y - 1.0,
                                right: tx + tw + 1.0,
                                bottom: 37.0,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                    }
                    self.fill_rr(tx, top_y, tx + tw, 44.0, 7.0, fill);
                    self.bind_reveal(luma_ui::RectF::new(tx, top_y, tw, 44. - top_y), 7., tab_ht, 1.);
                    let inactive_edge = rgba(
                        1.0,
                        1.0,
                        1.0,
                        0.12 + 0.11 * tab_ht.max(if tab_prs { 1.0 } else { 0.0 }),
                    );
                    self.stroke_rr(tx + 0.5, top_y + 0.5, tx + tw - 0.5, 44.0, 7.0, inactive_edge);
                    unsafe {
                        self.target.PopAxisAlignedClip();
                    }
                }
                let cur_p = &tab.active().current_path;
                if cur_p == "shell:ThisPc" {
                    self.draw_luma_pc_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else if cur_p.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
                    self.draw_luma_network_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else if cur_p.eq_ignore_ascii_case("shell:PrintersFolder") {
                    self.draw_luma_printer_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else if cur_p.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                    self.draw_luma_recycle_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                } else {
                    self.draw_luma_folder_icon(tx + 9.0, 14.0 + ty_off, 15.0);
                }
                let title_r = tx + tw - close_w;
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
                {
                    let ch_l = (tx + tw - close_w).max(strip_left);
                    let ch_r = (tx + tw).min(strip_right);
                    let (cht, cprs) = self.btn_hover_t(state, ch_l, 4.0, ch_r.max(ch_l), 38.0);
                    let c_bg = if cprs {
                        rgba(0.77, 0.17, 0.11, 0.85)
                    } else {
                        crate::appearance::palette().text_primary.with_alpha(0.06 + 0.12 * cht).to_d2d()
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
                crate::appearance::palette().text_primary.with_alpha(0.06).to_d2d()
            } else {
                rgba(
                    surface2.r + (0.24 - surface2.r) * aht,
                    surface2.g + (0.26 - surface2.g) * aht,
                    surface2.b + (0.31 - surface2.b) * aht,
                    1.0,
                )
            };
            self.fill_rr(add_x, 9.0 + ay_off, add_x + add_btn_w, 34.0 + ay_off, 6.0, add_bg);
            self.bind_reveal(luma_ui::RectF::new(add_x, 9. + ay_off, add_btn_w, 25.), 6., aht, 1.);
            if aht > 0.01 || aprs {
                self.stroke_rr(add_x, 9.0 + ay_off, add_x + add_btn_w, 34.0 + ay_off, 6.0, crate::appearance::palette().text_primary.with_alpha(0.18 * if aprs { 1.0 } else { aht }).to_d2d());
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
                self.fill_rr(bx, 0.0, bx + 46.0, cap_h, 0.0, crate::appearance::palette().text_primary.with_alpha(0.050).to_d2d());
            } else if min_h {
                self.fill_rr(bx, 0.0, bx + 46.0, cap_h, 0.0, crate::appearance::palette().text_primary.with_alpha(0.085).to_d2d());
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
                self.fill_rr(max_l, 0.0, max_l + 46.0, cap_h, 0.0, crate::appearance::palette().text_primary.with_alpha(0.050).to_d2d());
            } else if max_h {
                self.fill_rr(max_l, 0.0, max_l + 46.0, cap_h, 0.0, crate::appearance::palette().text_primary.with_alpha(0.085).to_d2d());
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
            let cls_ic = if cls_h || cls_p { crate::appearance::palette().text_primary.with_alpha(1.0).to_d2d() } else { text_main };
            let cls_cx = cls_l + 23.0;
            let cls_cy = cap_h * 0.5;
            self.draw_line_w(cls_cx - 5.0, cls_cy - 5.0, cls_cx + 5.0, cls_cy + 5.0, 1.1, cls_ic);
            self.draw_line_w(cls_cx + 5.0, cls_cy - 5.0, cls_cx - 5.0, cls_cy + 5.0, 1.1, cls_ic);
            self.push_hit(cls_l, 0.0, width, cap_h, HitTarget::WinClose);

            // 2. Navigation + Address Bar + Copy Path + Search Bar (38..80)
            self.fill_rr(0.0, 38.0, width, 80.0, 0.0, surface);
            self.draw_card_ink(state, luma_ui::RectF::new(0., 38., width, 42.), 0.);
            let nav_pane = state.current_tab().active();
            let can_back = !nav_pane.history_back.is_empty();
            let can_fwd = !nav_pane.history_forward.is_empty();
            let can_up = !nav_pane.current_path.eq_ignore_ascii_case("shell:ThisPc");
            let nav_btns = [
                (luma_ui::icons::LumaIcon::Back, HitTarget::NavBack, can_back),
                (luma_ui::icons::LumaIcon::Forward, HitTarget::NavForward, can_fwd),
                (luma_ui::icons::LumaIcon::Up, HitTarget::NavUp, can_up),
                (luma_ui::icons::LumaIcon::Refresh, HitTarget::NavRefresh, true),
            ];
            let mut nx = 10.0;
            for (icon, tgt, enabled) in nav_btns {
                let (ht, prs) = if enabled {
                    self.btn_hover_t(state, nx, 45.0, nx + 28.0, 73.0)
                } else {
                    (0.0, false)
                };
                let dy = if prs { 1.0 } else { 0.0 };
                let bg_c = if !enabled {
                    crate::appearance::palette().text_primary.with_alpha(0.015).to_d2d()
                } else if prs {
                    crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
                } else {
                    crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * ht).to_d2d()
                };
                self.fill_rr(nx, 45.0 + dy, nx + 28.0, 73.0 + dy, 6.0, bg_c);
                if enabled { self.bind_reveal(luma_ui::RectF::new(nx, 45. + dy, 28., 28.), 6., ht, 1.); }
                if enabled && (ht > 0.02 || prs) {
                    self.stroke_rr(nx, 45.0 + dy, nx + 28.0, 73.0 + dy, 6.0, crate::appearance::palette().text_primary.with_alpha(0.18 * ht.max(if prs { 1.0 } else { 0.0 })).to_d2d());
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
                self.draw_ui_icon(icon, nx + 14.0, 59.0 + dy, 14.5, txt_c);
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
            let addr_inner_r = addr_r - copy_btn_w - 32.0;
            let (addr_ht, _) = self.btn_hover_t(state, addr_l, 45.0, addr_inner_r, 73.0);
            let addr_bg = if !addr_focused && addr_ht > 0.01 {
                rgba(surface2.r + 0.025 * addr_ht, surface2.g + 0.028 * addr_ht, surface2.b + 0.036 * addr_ht, 1.0)
            } else {
                surface2
            };
            self.fill_rr(addr_l, 45.0, addr_r, 73.0, 6.0, addr_bg);
            self.bind_reveal(luma_ui::RectF::new(addr_l, 45., addr_r - addr_l, 28.), 6., addr_ht, 1.);
            self.stroke_rr(
                addr_l,
                45.0,
                addr_r,
                73.0,
                6.0,
                if addr_shaking { rgba(0.95, 0.35, 0.40, 0.92) } else if addr_focused { accent } else { crate::appearance::palette().text_primary.with_alpha(border.a + (0.22 - border.a) * addr_ht).to_d2d() },
            );
            if addr_focused {
                self.draw_focus_ring(addr_l, 45.0, addr_r, 73.0, 6.0);
            }
            self.addr_text_left = addr_l + 10.0;
            if let Some(canvas)=&self.menu_canvas {
                let r=luma_ui::RectF::new(addr_inner_r+2.,47.,24.,24.);
                let (hover,press)=self.btn_hover_t(state,r.x,r.y,r.right(),r.bottom());
                canvas.draw_button_rounded(r,5.,"⌄",luma_ui::ButtonTone::Ghost,&pal,hover,if press{1.}else{0.},1.);
                self.push_hit(r.x,r.y,r.right(),r.bottom(),HitTarget::AddressHistory);
            }
            // Register blank AddressBar click underneath breadcrumbs so clicking empty right space enters edit mode!
            self.push_hit(addr_l, 45.0, addr_inner_r, 73.0, HitTarget::AddressBar);
            if addr_focused {
                self.push_clip(addr_l + 6.0, 45.0, addr_inner_r, 73.0);
                self.draw_text_input(&state.address_input, addr_l + 10.0, 45.0, addr_inner_r, 73.0, text_main, accent);
                self.pop_clip();
            } else {
                // Tail-priority scrollable breadcrumbs: ALWAYS shows current folder, wheel scrolls ancestors!
                self.push_clip(addr_l + 4.0, 45.0, addr_inner_r, 73.0);
                let mut crumbs = path_breadcrumbs(&active_pane.current_path);
                if self.crumb_metrics.len()>256 {self.crumb_metrics.clear();}
                let mut seg_widths=Vec::with_capacity(crumbs.len());
                for (label,_) in &mut crumbs {
                    if let Some(canvas)=&self.menu_canvas{
                        let (display,width)=self.crumb_metrics.entry(label.clone())
                            .or_insert_with(||canvas.breadcrumb_label(label,244.));
                        label.clone_from(display);
                        seg_widths.push(*width);
                    }else{
                        seg_widths.push(40.);
                    }
                }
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
                            let parent=&crumbs[ci-1].1;
                            if std::path::Path::new(parent).is_absolute() && let Some(canvas)=&self.menu_canvas {
                                let (h,p)=self.btn_hover_t(state,bx,46.,bx+12.,72.);
                                canvas.draw_button_rounded(luma_ui::RectF::new(bx,46.,12.,26.),4.,"›",luma_ui::ButtonTone::Ghost,&pal,h,if p{1.}else{0.},1.);
                                self.push_hit(bx.max(bc_clip_l),46.,(bx+12.).min(bc_clip_r),72.,HitTarget::CrumbList(parent.clone()));
                            }else{self.draw_text("/", &self.font_center, bx, 45.0, bx + 12.0, 73.0, text_dim);}
                        }
                        bx += 12.0;
                    }
                    let is_last = ci + 1 == crumbs.len();
                    if bx + est_w >= bc_clip_l && bx <= bc_clip_r {
                        let vis_l = bx.max(bc_clip_l);
                        let vis_r = (bx + est_w).min(bc_clip_r);
                        let (bht, bp) = self.btn_hover_t(state, vis_l, 47.0, vis_r, 71.0);
                        if let Some(canvas)=&self.menu_canvas{
                            let rect=luma_ui::RectF::new(bx,47.,est_w,24.);
                            let tone=if is_last{luma_ui::ButtonTone::Tinted}else{luma_ui::ButtonTone::Ghost};
                            canvas.draw_button_rounded(rect,5.,seg_lbl,tone,&pal,bht,if bp{1.}else{0.},1.);
                            self.ink.borrow_mut().rows.push(luma_ui::click_feedback::ClickSurface::new(
                                luma_ui::RectF::new(vis_l,47.,(vis_r-vis_l).max(0.),24.),5.));
                        }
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
            let cbg = if cp { crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d() } else { crate::appearance::palette().text_primary.with_alpha(0.06 + 0.08 * cht).to_d2d() };
            self.fill_rr(addr_r - copy_btn_w, 48.0 + cdy, addr_r - 3.0, 70.0 + cdy, 5.0, cbg);
            self.bind_reveal(luma_ui::RectF::new(addr_r - copy_btn_w, 48. + cdy, copy_btn_w - 3., 22.), 5., cht, 1.);
            if cht > 0.01 || cp {
                self.stroke_rr(addr_r - copy_btn_w, 48.0 + cdy, addr_r - 3.0, 70.0 + cdy, 5.0, crate::appearance::palette().text_primary.with_alpha(0.22 * if cp { 1.0 } else { cht }).to_d2d());
            }
            self.draw_ui_icon(luma_ui::icons::LumaIcon::Copy, addr_r - copy_btn_w * 0.5 - 1.5, 59.0 + cdy, 14.0, accent);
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
            self.bind_reveal(luma_ui::RectF::new(sb_l, 45., sb_r - sb_l, 28.), 6., sbht, 1.);
            self.stroke_rr(
                sb_l,
                45.0,
                sb_r,
                73.0,
                6.0,
                if search_focused { accent } else { crate::appearance::palette().text_primary.with_alpha(border.a + (0.22 - border.a) * sbht).to_d2d() },
            );
            if search_focused {
                self.draw_focus_ring(sb_l, 45.0, sb_r, 73.0, 6.0);
            }
            self.draw_ui_icon(luma_ui::icons::LumaIcon::Search, sb_l + 14.0, 59.0, 14.0, text_dim);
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
                let xbg = if xp { crate::appearance::palette().text_primary.with_alpha(0.04).to_d2d() } else { crate::appearance::palette().text_primary.with_alpha(0.05 + 0.11 * xht).to_d2d() };
                self.fill_rr(clr_l, 49.0 + xdy, clr_r, 69.0 + xdy, 5.0, xbg);
                if xht > 0.01 || xp {
                    self.stroke_rr(clr_l, 49.0 + xdy, clr_r, 69.0 + xdy, 5.0, crate::appearance::palette().text_primary.with_alpha(0.24 * if xp { 1.0 } else { xht }).to_d2d());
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
            self.fill_rr(0.0, 80.0, width, 118.0, 0.0, surface);
            self.draw_card_ink(state, luma_ui::RectF::new(0., 80., width, 38.), 0.);
            self.draw_line(0.0, 117.5, width, 117.5, border);
            let has_sel = !active_pane.selected_paths.is_empty();
            let has_clip = !state.clipboard_paths.is_empty();
            let mut cx = 10.0;
            let left_cmds: [(luma_ui::icons::LumaIcon, &str, f32, HitTarget, bool, bool); 10] = [
                (luma_ui::icons::LumaIcon::Plus, "新建", 68.0, HitTarget::CmdNewFolder, true, true),
                (luma_ui::icons::LumaIcon::Cut, "", 30.0, HitTarget::CmdCut, false, has_sel),
                (luma_ui::icons::LumaIcon::Copy, "", 30.0, HitTarget::CmdCopy, false, has_sel),
                (luma_ui::icons::LumaIcon::Paste, "", 30.0, HitTarget::CmdPaste, false, has_clip),
                (luma_ui::icons::LumaIcon::Rename, "", 30.0, HitTarget::CmdRename, false, has_sel),
                (luma_ui::icons::LumaIcon::Zip, "", 30.0, HitTarget::CmdZip, false, has_sel),
                (luma_ui::icons::LumaIcon::Delete, "", 30.0, HitTarget::CmdDelete, false, has_sel),
                (luma_ui::icons::LumaIcon::SelectAll, "全选", 58.0, HitTarget::CmdSelectAll, false, true),
                (luma_ui::icons::LumaIcon::InvertSel, "反选", 58.0, HitTarget::CmdInvertSel, false, true),
                (luma_ui::icons::LumaIcon::ClearSel, "取消", 58.0, HitTarget::CmdClearSel, false, has_sel),
            ];
            for (icon, lbl, bw, tgt, primary, enabled) in left_cmds {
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
                    crate::appearance::palette().text_primary.with_alpha(0.015).to_d2d()
                } else if primary {
                    if prs {
                        file_accent(0.42)
                    } else {
                        file_accent(accent_bg.a + (0.30 - accent_bg.a) * ht)
                    }
                } else if prs {
                    crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
                } else {
                    crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * ht).to_d2d()
                };
                self.fill_rr(cx, 86.0 + dy, cx + bw, 111.0 + dy, 6.0, bg_c);
                if enabled { self.bind_reveal(luma_ui::RectF::new(cx, 86. + dy, bw, 25.), 6., ht, 1.); }
                if enabled && (ht > 0.02 || prs) {
                    let sa = ht.max(if prs { 1.0 } else { 0.0 });
                    self.stroke_rr(
                        cx,
                        86.0 + dy,
                        cx + bw,
                        111.0 + dy,
                        6.0,
                        if primary { file_accent(sa) } else { crate::appearance::palette().text_primary.with_alpha(0.20 * sa).to_d2d() },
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
                if lbl.is_empty() {
                    self.draw_ui_icon(icon, cx + bw * 0.5, 98.5 + dy, 14.0, txt_c);
                } else {
                    self.draw_ui_icon(icon, cx + 14.0, 98.5 + dy, 13.5, txt_c);
                    self.draw_text(lbl, &self.font_center, cx + 22.0, 86.0 + dy, cx + bw - 3.0, 111.0 + dy, txt_c);
                }
                cx += bw + 5.0;
            }

            // Sort dropdown button
            let sort_lbl = format!(
                "{}{}",
                state.sort_field.label(),
                if state.sort_asc { "↑" } else { "↓" }
            );
            if cx + 78.0 < width - 260.0 {
                let (sht, sp) = self.btn_hover_t(state, cx, 86.0, cx + 78.0, 111.0);
                let dy = if sp { 1.0 } else { 0.0 };
                let sbg = if sp { crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d() } else { crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * sht).to_d2d() };
                self.fill_rr(cx, 86.0 + dy, cx + 78.0, 111.0 + dy, 6.0, sbg);
                if sht > 0.01 || sp {
                    self.stroke_rr(cx, 86.0 + dy, cx + 78.0, 111.0 + dy, 6.0, crate::appearance::palette().text_primary.with_alpha(if sp { 0.20 } else { 0.20 * sht }).to_d2d());
                }
                self.bind_reveal(luma_ui::RectF::new(cx, 86. + dy, 78., 25.), 6., sht, 1.);
                self.draw_ui_icon(luma_ui::icons::LumaIcon::Sort, cx + 14.0, 98.5 + dy, 13.5, text_main);
                self.draw_text(&sort_lbl, &self.font_center, cx + 22.0, 86.0 + dy, cx + 76.0, 111.0 + dy, text_main);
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
                crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
            } else {
                crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * mht).to_d2d()
            };
            self.fill_rr(rx - more_w, 86.0 + mdy, rx, 111.0 + mdy, 6.0, mbg);
            self.bind_reveal(luma_ui::RectF::new(rx - more_w, 86. + mdy, more_w, 25.), 6., mht, 1.);
            if mht > 0.01 || mp {
                self.stroke_rr(rx - more_w, 86.0 + mdy, rx, 111.0 + mdy, 6.0, crate::appearance::palette().text_primary.with_alpha(if mp { 0.20 } else { 0.20 * mht }).to_d2d());
            }
            self.draw_ui_icon(luma_ui::icons::LumaIcon::MoreDots, rx - more_w * 0.5, 98.5 + mdy, 15.0, text_main);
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
                if pp { file_accent(0.40) } else { file_accent(0.18 + 0.12 * pht) }
            } else if pp {
                crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
            } else {
                crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * pht).to_d2d()
            };
            self.fill_rr(rx - prev_w, 86.0 + pdy, rx, 111.0 + pdy, 6.0, pbg);
            self.bind_reveal(luma_ui::RectF::new(rx - prev_w, 86. + pdy, prev_w, 25.), 6., pht, 1.);
            if pht > 0.01 || pp {
                let pa = if pp { 1.0 } else { pht };
                self.stroke_rr(rx - prev_w, 86.0 + pdy, rx, 111.0 + pdy, 6.0, if state.preview_open { rgba(accent.r, accent.g, accent.b, pa) } else { crate::appearance::palette().text_primary.with_alpha(0.20 * pa).to_d2d() });
            }
            let prev_c = if state.preview_open { accent } else { text_main };
            self.draw_ui_icon(luma_ui::icons::LumaIcon::PreviewPane, rx - prev_w + 14.0, 98.5 + pdy, 13.5, prev_c);
            self.draw_text(
                if state.details_mode { "详情" } else { "预览" },
                &self.font_center,
                rx - prev_w + 22.0,
                86.0 + pdy,
                rx - 3.0,
                111.0 + pdy,
                prev_c,
            );
            let p_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(p_slot) {
                self.draw_focus_ring(rx - prev_w, 86.0, rx, 111.0, 6.0);
            }
            let pane_button = if state.details_mode { HitTarget::BtnToggleDetails } else { HitTarget::BtnTogglePreview };
            self.focusable_hits.push(pane_button.clone());
            self.push_hit(rx - prev_w, 86.0, rx, 111.0, pane_button);
            rx -= prev_w + 6.0;

            let dual_w = 62.0;
            let dual_on = state.current_tab().dual_pane;
            let (dht, dp) = self.btn_hover_t(state, rx - dual_w, 86.0, rx, 111.0);
            let ddy = if dp { 1.0 } else { 0.0 };
            let dbg = if dual_on {
                if dp { file_accent(0.40) } else { file_accent(0.18 + 0.12 * dht) }
            } else if dp {
                crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
            } else {
                crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * dht).to_d2d()
            };
            self.fill_rr(rx - dual_w, 86.0 + ddy, rx, 111.0 + ddy, 6.0, dbg);
            self.bind_reveal(luma_ui::RectF::new(rx - dual_w, 86. + ddy, dual_w, 25.), 6., dht, 1.);
            if dht > 0.01 || dp {
                let da = if dp { 1.0 } else { dht };
                self.stroke_rr(rx - dual_w, 86.0 + ddy, rx, 111.0 + ddy, 6.0, if dual_on { rgba(accent.r, accent.g, accent.b, da) } else { crate::appearance::palette().text_primary.with_alpha(0.20 * da).to_d2d() });
            }
            let dual_c = if dual_on { accent } else { text_main };
            self.draw_ui_icon(luma_ui::icons::LumaIcon::DualPane, rx - dual_w + 14.0, 98.5 + ddy, 13.5, dual_c);
            self.draw_text(
                "双栏",
                &self.font_center,
                rx - dual_w + 22.0,
                86.0 + ddy,
                rx - 3.0,
                111.0 + ddy,
                dual_c,
            );
            let d_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(d_slot) {
                self.draw_focus_ring(rx - dual_w, 86.0, rx, 111.0, 6.0);
            }
            self.focusable_hits.push(HitTarget::BtnToggleDual);
            self.push_hit(rx - dual_w, 86.0, rx, 111.0, HitTarget::BtnToggleDual);
            rx -= dual_w + 6.0;

            let view_w = 96.0;
            let view_lbl = format!("{} ▾", state.active_view().label());
            let (vht, vp) = self.btn_hover_t(state, rx - view_w, 86.0, rx, 111.0);
            let vdy = if vp { 1.0 } else { 0.0 };
            let vbg = if matches!(state.active_popup, ActivePopup::ViewMenu) {
                accent_bg
            } else if vp {
                crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
            } else {
                crate::appearance::palette().text_primary.with_alpha(0.045 + 0.085 * vht).to_d2d()
            };
            self.fill_rr(rx - view_w, 86.0 + vdy, rx, 111.0 + vdy, 6.0, vbg);
            self.bind_reveal(luma_ui::RectF::new(rx - view_w, 86. + vdy, view_w, 25.), 6., vht, 1.);
            if vht > 0.01 || vp {
                self.stroke_rr(rx - view_w, 86.0 + vdy, rx, 111.0 + vdy, 6.0, crate::appearance::palette().text_primary.with_alpha(if vp { 0.20 } else { 0.20 * vht }).to_d2d());
            }
            let v_slot = self.focusable_hits.len();
            if state.kb_focus_idx == Some(v_slot) {
                self.draw_focus_ring(rx - view_w, 86.0, rx, 111.0, 6.0);
            }
            self.focusable_hits.push(HitTarget::BtnViewMenu);
            self.draw_ui_icon(luma_ui::icons::LumaIcon::ViewGrid, rx - view_w + 14.0, 98.5 + vdy, 13.5, text_main);
            self.draw_text(&view_lbl, &self.font_center, rx - view_w + 22.0, 86.0 + vdy, rx - 3.0, 111.0 + vdy, text_main);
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
            self.fill_rr(0.0, body_top, sidebar_w, body_bottom, 0.0, surface);
            self.draw_card_ink(state, luma_ui::RectF::new(0., body_top, sidebar_w, body_bottom - body_top), 0.);
            self.draw_line(sidebar_w - 0.5, body_top, sidebar_w - 0.5, body_bottom, border);

            const MAX_SIDEBAR_TREE_DEPTH: usize = crate::navigation::MAX_DEPTH;
            let active_norm = normalize_path_key(&active_pane.current_path);
            let sb_vis_h = (body_bottom - body_top).max(40.0);
            let mut est_h = 8.0 + 22.0;
            est_h += 3. * luma_ui::SIDE_NAV_ROW_STRIDE + 6.;
            if !state.quick_access_collapsed {
                est_h += (state.sidebar_places.len() as f32) * 27.0;
            }
            est_h += 6.0 + 24.0;
            if !state.this_pc_collapsed {
                let mut stack: Vec<(String, usize)> = state
                    .sidebar_drives
                    .iter()
                    .map(|d| (normalize_path_key(&d.path), 0))
                    .collect();
                let mut tree_rows: usize = 0;
                while let Some((key, depth)) = stack.pop() {
                    tree_rows += 1;
                    if depth < MAX_SIDEBAR_TREE_DEPTH
                        && state.sidebar_expanded_dirs.contains(&key)
                        && let Some(kids) = state.sidebar_dir_children.get(&key)
                    {
                        for (_, cpath) in kids {
                            stack.push((normalize_path_key(cpath), depth + 1));
                        }
                    }
                }
                est_h += (tree_rows as f32) * 25.0;
            }
            est_h += 6.0 + 78.0 + luma_ui::SIDE_NAV_ROW_STRIDE + 6.0 + luma_ui::file_tags::height(
                FileTag::ALL.len() + state.tag_catalog.names.len(), !state.tags_collapsed);
            self.sidebar_max_scroll = (est_h - sb_vis_h + 12.0).max(0.0);
            let sb_scroll = state.sidebar_scroll_y.clamp(0.0, self.sidebar_max_scroll);
            let mut sy = body_top + 8.0 - sb_scroll + state.overscroll_sidebar.offset_dip;

            for (index,(path,label,icon)) in [
                ("shell:Home","主页",luma_ui::LumaIcon::ShowDesktop),
                ("shell:Gallery","图库",luma_ui::LumaIcon::ViewGrid),
                ("shell:Libraries","库",luma_ui::LumaIcon::Folder),
            ].into_iter().enumerate() {
                let pr_bounds = luma_ui::RectF::new(8.0, sy, (sidebar_w - 16.0).max(0.0), luma_ui::SIDE_NAV_ROW_HEIGHT);
                let sidebar_viewport = luma_ui::RectF::new(0.0, body_top, sidebar_w, (body_bottom - body_top).max(0.0));
                let pr_sel = active_norm == normalize_path_key(path);
                {
                    let mut pr_row = state.workspace_rows[index].borrow_mut();
                    let pr_visible = luma_ui::SideNavRow::visible_rect(pr_bounds, sidebar_viewport);
                    let popup_none = matches!(state.active_popup, ActivePopup::None);
                    let pr_hov = popup_none
                        && pr_visible.is_some_and(|r| r.contains(state.hover_pos.0, state.hover_pos.1));
                    let pr_prs = pr_hov
                        && state.pressed_pos.is_some_and(|(px, py)| {
                            pr_visible.is_some_and(|r| r.contains(px, py))
                        });
                    pr_row.set_hover(pr_hov);
                    pr_row.set_pressed(pr_prs);
                    if let Some(canvas) = self.menu_canvas.as_ref() {
                        let spec = luma_ui::SideNavRowSpec {
                            label,
                            icon,
                            selected: pr_sel,
                        };
                        if let Some(visible) =
                            canvas.draw_side_nav_row(pr_bounds, sidebar_viewport, &spec, &pr_row, &pal, 1.0)
                        {
                            if let Some(surface) = luma_ui::SideNavRow::click_surface(pr_bounds, sidebar_viewport) {
                                self.ink.borrow_mut().rows.push(surface);
                            }
                            self.push_hit(
                                visible.x,
                                visible.y,
                                visible.right(),
                                visible.bottom(),
                                HitTarget::SidebarPlace(path.to_string()),
                            );
                        }
                    }
                }
                sy += luma_ui::SIDE_NAV_ROW_STRIDE;
            }
            sy += 6.;
            // Group 1: 快速访问
            let qa_arrow = if state.quick_access_collapsed { "▸" } else { "▾" };
            let qa_ht = sy.max(body_top);
            let qa_hb = (sy + 20.0).min(body_bottom);
            if qa_hb > qa_ht {
                let (hot, down) = self.btn_hover_t(state, 6., qa_ht, sidebar_w - 6., qa_hb);
                self.bind_row(luma_ui::RectF::new(6., sy, sidebar_w - 12., 20.), 6., false, hot, down, 1.);
                self.draw_text(
                    &format!("{qa_arrow} 快速访问"),
                    &self.font_small,
                    10.0,
                    sy,
                    sidebar_w - 10.0,
                    sy + 20.0,
                    text_dim,
                );
                self.push_hit(6.0, qa_ht, sidebar_w - 6.0, qa_hb, HitTarget::ToggleSidebarGroup(SidebarGroup::QuickAccess));
            }
            sy += 22.0;
            if !state.quick_access_collapsed {
                let mut order:Vec<usize>=(0..state.sidebar_places.len()).collect();
                if let (Some((path,_,_,true)),Some(to))=(&state.quick.dragging,state.quick.drop_at)
                    && let Some(from)=state.sidebar_places.iter().position(|p|p.path==*path)
                    && to<order.len() {
                    order.remove(from);order.insert(to,from);
                }
                for (slot,i) in order.into_iter().enumerate() {
                    let place=&state.sidebar_places[i];
                    let bounds=luma_ui::RectF::new(8.,sy,sidebar_w-16.,26.);
                    let view=luma_ui::RectF::new(0.,body_top,sidebar_w,body_bottom-body_top);
                    if let Some(row)=state.quick.rows.get(i) && let Some(canvas)=self.menu_canvas.as_ref() {
                        let mut row=row.borrow_mut();
                        let hot=state.active_popup==ActivePopup::None && luma_ui::SideNavRow::visible_rect(bounds,view)
                            .is_some_and(|r|r.contains(state.hover_pos.0,state.hover_pos.1));
                        row.set_hover(hot);
                        let dragging=state.quick.dragging.as_ref().is_some_and(|(p,_,_,moving)|*moving&&*p==place.path);
                        row.set_pressed(dragging || hot && state.pressed_pos.is_some());
                        let spec=luma_ui::SideNavRowSpec{label:&place.label,
                            icon:if state.quick.config.file(&place.path){luma_ui::LumaIcon::File}else{luma_ui::LumaIcon::Folder},
                            selected:dragging || active_norm==normalize_path_key(&place.path)};
                        if let Some(r)=canvas.draw_side_nav_row(bounds,view,&spec,&row,&pal,1.) {
                            if let Some(surface)=luma_ui::SideNavRow::click_surface(bounds,view){self.ink.borrow_mut().rows.push(surface);}
                            self.push_hit(r.x,r.y,r.right(),r.bottom(),HitTarget::SidebarPlace(state.sidebar_places[slot].path.clone()));
                        }
                    }
                    sy += 27.0;
                }
            }

            // Group 2: 此电脑
            sy += 6.0;
            let pc_arrow = if state.this_pc_collapsed { "▸" } else { "▾" };
            let pc_sel = active_norm == normalize_path_key("shell:ThisPc");
            let pc_ht = sy.max(body_top);
            let pc_hb = (sy + 22.0).min(body_bottom);
            if pc_hb > pc_ht {
                let (pcht_lbl, pcp_lbl) = self.btn_hover_t(state, 26.0, pc_ht, sidebar_w - 8.0, pc_hb);
                let (pcht_chv, pcp_chv) = self.btn_hover_t(state, 6.0, pc_ht, 26.0, pc_hb);
                let pcht = pcht_lbl.max(pcht_chv);
                let pcp = pcp_lbl || pcp_chv;
                self.bind_row(luma_ui::RectF::new(8., sy + if pcp { 1. } else { 0. }, sidebar_w - 16., 22.),
                    6., pc_sel, pcht, pcp, 1.);
                self.draw_text(
                    pc_arrow,
                    &self.font_center,
                    8.0,
                    sy,
                    24.0,
                    sy + 22.0,
                    text_dim,
                );
                self.push_hit(6.0, pc_ht, 26.0, pc_hb, HitTarget::ToggleSidebarGroup(SidebarGroup::ThisPc));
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
                self.push_hit(26.0, pc_ht, sidebar_w - 8.0, pc_hb, HitTarget::SidebarPlace("shell:ThisPc".to_string()));
            }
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
                            let max_indent = (sidebar_w - 96.0).max(56.0);
                            let indent = ((depth as f32) * 14.0).min(max_indent);
                            let row_l = 8.0 + indent;
                            let chev_r = (row_l + 16.0).min(sidebar_w - 16.0);
                            let node_key = normalize_path_key(&node_path);
                            let node_sel = active_norm == node_key;
                            let is_expanded = state.sidebar_expanded_dirs.contains(&node_key);
                            let draw_y = sy + slide_y;
                            let hit_t = draw_y.max(body_top);
                            let hit_b = (draw_y + 24.0).min(body_bottom);
                            if hit_b > hit_t {
                                let (sht_lbl, sp_lbl) = self.btn_hover_t(state, chev_r, hit_t, sidebar_w - 8.0, hit_b);
                                let (sht_chv, sp_chv) = if depth < MAX_SIDEBAR_TREE_DEPTH {
                                    self.btn_hover_t(state, row_l, hit_t, chev_r, hit_b)
                                } else {
                                    (0.0, false)
                                };
                                let sht = sht_lbl.max(sht_chv);
                                let sp = sp_lbl || sp_chv;
                                let sdy = if sp { 1.0 } else { 0.0 };
                                self.bind_row(luma_ui::RectF::new(row_l, draw_y + sdy, sidebar_w - 8. - row_l, 24.),
                                    6., node_sel, sht, sp, alpha);
                                if depth < MAX_SIDEBAR_TREE_DEPTH {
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
                                    self.push_hit(row_l, hit_t, chev_r, hit_b, HitTarget::ToggleSidebarDir(node_path.clone()));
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
                                self.push_hit(chev_r, hit_t, sidebar_w - 8.0, hit_b, HitTarget::SidebarPlace(node_path.clone()));
                            }
                            sy += 25.0;

                            // Render children while expanded OR while collapsing smoothly (`anim_t > 0.005`)!
                            let anim_t = state
                                .sidebar_tree_anim
                                .get(&node_key)
                                .map(|a| a.value.clamp(0.0, 1.0))
                                .unwrap_or(if is_expanded { 1.0 } else { 0.0 });
                            if depth < MAX_SIDEBAR_TREE_DEPTH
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
            let net_ht = sy.max(body_top);
            let net_hb = (sy + 24.0).min(body_bottom);
            if net_hb > net_ht {
                let net_sel = active_norm == normalize_path_key("shell:NetworkPlacesFolder");
                let (sh_net_sel, sp_net_sel) = self.btn_hover_t(state, 8.0, net_ht, sidebar_w - 8.0, net_hb);
                self.bind_row(luma_ui::RectF::new(8., sy + if sp_net_sel { 1. } else { 0. }, sidebar_w - 16., 24.),
                    6., net_sel, sh_net_sel, sp_net_sel, 1.);
                self.draw_luma_network_icon(14.0, sy + 4.0, 16.0);
                self.draw_text("网络", &self.font_ui, 36.0, sy, sidebar_w - 10.0, sy + 24.0, if net_sel { accent } else { text_main });
                self.push_hit(8.0, net_ht, sidebar_w - 8.0, net_hb, HitTarget::SidebarPlace("shell:NetworkPlacesFolder".to_string()));
            }
            sy += 26.0;

            // Group 3b: Linux (WSL)
            let wsl_ht = sy.max(body_top);
            let wsl_hb = (sy + 24.0).min(body_bottom);
            if wsl_hb > wsl_ht {
                let wsl_sel = active_norm == normalize_path_key("shell:Wsl");
                let (sh_wsl_sel, sp_wsl_sel) = self.btn_hover_t(state, 8.0, wsl_ht, sidebar_w - 8.0, wsl_hb);
                self.bind_row(luma_ui::RectF::new(8., sy + if sp_wsl_sel { 1. } else { 0. }, sidebar_w - 16., 24.),
                    6., wsl_sel, sh_wsl_sel, sp_wsl_sel, 1.);
                self.draw_luma_pc_icon(14.0, sy + 4.0, 16.0);
                self.draw_text("Linux (WSL)", &self.font_ui, 36.0, sy, sidebar_w - 10.0, sy + 24.0, if wsl_sel { accent } else { text_main });
                self.push_hit(8.0, wsl_ht, sidebar_w - 8.0, wsl_hb, HitTarget::SidebarPlace("shell:Wsl".to_string()));
            }
            sy += 26.0;

            // Group 3c: 打印机 (Windows 打印队列拖放目标；行绘制/命中/裁剪/动效由 luma-ui::side_nav 提供)
            let pr_bounds = luma_ui::RectF::new(8.0, sy, (sidebar_w - 16.0).max(0.0), luma_ui::SIDE_NAV_ROW_HEIGHT);
            let sidebar_viewport = luma_ui::RectF::new(0.0, body_top, sidebar_w, (body_bottom - body_top).max(0.0));
            let pr_sel = active_norm == normalize_path_key("shell:PrintersFolder");
            {
                let mut pr_row = state.printer_nav_row.borrow_mut();
                let pr_visible = luma_ui::SideNavRow::visible_rect(pr_bounds, sidebar_viewport);
                let popup_none = matches!(state.active_popup, ActivePopup::None);
                let pr_hov = popup_none
                    && pr_visible.is_some_and(|r| r.contains(state.hover_pos.0, state.hover_pos.1));
                let pr_prs = pr_hov
                    && state.pressed_pos.is_some_and(|(px, py)| {
                        pr_visible.is_some_and(|r| r.contains(px, py))
                    });
                pr_row.set_hover(pr_hov);
                pr_row.set_pressed(pr_prs);
                if let Some(canvas) = self.menu_canvas.as_ref() {
                    let spec = luma_ui::SideNavRowSpec {
                        label: "打印机",
                        icon: luma_ui::LumaIcon::Printer,
                        selected: pr_sel,
                    };
                    if let Some(visible) =
                        canvas.draw_side_nav_row(pr_bounds, sidebar_viewport, &spec, &pr_row, &pal, 1.0)
                    {
                        if let Some(surface) = luma_ui::SideNavRow::click_surface(pr_bounds, sidebar_viewport) {
                            self.ink.borrow_mut().rows.push(surface);
                        }
                        self.push_hit(
                            visible.x,
                            visible.y,
                            visible.right(),
                            visible.bottom(),
                            HitTarget::SidebarPlace("shell:PrintersFolder".to_string()),
                        );
                    }
                }
            }
            sy += luma_ui::SIDE_NAV_ROW_STRIDE;

            // Group 4: 回收站 (Windows native standalone top-level)
            let rb_ht = sy.max(body_top);
            let rb_hb = (sy + 24.0).min(body_bottom);
            if rb_hb > rb_ht {
                let rb_sel = active_norm == normalize_path_key("shell:RecycleBinFolder");
                let (sh_rb_sel, sp_rb_sel) = self.btn_hover_t(state, 8.0, rb_ht, sidebar_w - 8.0, rb_hb);
                self.bind_row(luma_ui::RectF::new(8., sy + if sp_rb_sel { 1. } else { 0. }, sidebar_w - 16., 24.),
                    6., rb_sel, sh_rb_sel, sp_rb_sel, 1.);
                self.draw_luma_recycle_icon(14.0, sy + 4.0, 16.0);
                self.draw_text("回收站", &self.font_ui, 36.0, sy, sidebar_w - 10.0, sy + 24.0, if rb_sel { accent } else { text_main });
                self.push_hit(8.0, rb_ht, sidebar_w - 8.0, rb_hb, HitTarget::SidebarPlace("shell:RecycleBinFolder".to_string()));
            }
            sy += 26.0;

            // F6 以首个可见导航项为入口，Tab 可遍历同组。
            for hit in &self.hits {
                if matches!(hit.target, HitTarget::SidebarPlace(_)) {
                    if state.kb_focus_idx == Some(self.focusable_hits.len()) {
                        let r = hit.rect;
                        self.draw_focus_ring(r.left, r.top, r.right, r.bottom, 6.);
                    }
                    self.focusable_hits.push(hit.target.clone());
                }
            }

            // Group 3: 标记
            sy += 6.0;
            if let Some(canvas) = self.menu_canvas.as_ref() {
                let items: Vec<_> = state.tag_catalog.all().map(|id| luma_ui::file_tags::Item {
                    id, label: state.tag_catalog.label(id), rgb: id.color_rgb(),
                    custom: matches!(id, FileTag::Custom(_)),
                }).collect();
                let clip = luma_ui::RectF::new(8., body_top, sidebar_w - 20., body_bottom - body_top);
                let hits = luma_ui::file_tags::draw(canvas, &pal, clip, sy, &items, !state.tags_collapsed,
                    state.tag_filter, has_sel, |r| self.btn_hover_t(state, r.x, r.y, r.right(), r.bottom()));
                for (r, action) in hits {
                    let hit = HitTarget::TagAction(action);
                    if state.kb_focus_idx == Some(self.focusable_hits.len()) {
                        self.draw_focus_ring(r.x, r.y, r.right(), r.bottom(), 6.);
                    }
                    self.focusable_hits.push(hit.clone());
                    self.push_hit(r.x, r.y, r.right(), r.bottom(), hit);
                }
            }
            if self.sidebar_max_scroll > 0.5 {
                let track_t = body_top + 6.0;
                let track_b = (body_bottom - 6.0).max(track_t + 28.0);
                let track_h = track_b - track_t;
                let thumb_h = ((sb_vis_h / (sb_vis_h + self.sidebar_max_scroll)) * track_h).clamp(24.0, track_h);
                let frac = (sb_scroll / self.sidebar_max_scroll).clamp(0.0, 1.0);
                let thumb_y = track_t + frac * (track_h - thumb_h);
                let (sb_hov, sb_prs) = self.btn_state(state, sidebar_w - 16.0, track_t, sidebar_w, track_b);
                let sb_t = if sb_hov || sb_prs || state.sidebar_scrollbar_dragging {
                    1.0f32
                } else {
                    state.scrollbar_expand_sidebar.value.clamp(0.0, 1.0)
                };
                let thumb_w = 5.0 + 3.5 * sb_t;
                let thumb_r = sidebar_w - 3.0;
                let thumb_l = thumb_r - thumb_w;
                let thumb_a = 0.34 + 0.30 * sb_t;
                if sb_t > 0.05 {
                    self.fill_rr(sidebar_w - 12.0, track_t, sidebar_w - 2.0, track_b, 5.0, crate::appearance::palette().text_primary.with_alpha(0.055 * sb_t).to_d2d());
                }
                self.fill_rr(thumb_l, thumb_y, thumb_r, thumb_y + thumb_h, thumb_w * 0.5, crate::appearance::palette().text_secondary.with_alpha(thumb_a).to_d2d());
                self.stroke_rr(thumb_l, thumb_y, thumb_r, thumb_y + thumb_h, thumb_w * 0.5, crate::appearance::palette().text_primary.with_alpha(0.12 + 0.14 * sb_t).to_d2d());
                self.push_hit(
                    sidebar_w - 16.0,
                    track_t,
                    sidebar_w,
                    track_b,
                    HitTarget::SidebarScrollbarTrack {
                        top: track_t,
                        bottom: track_b,
                    },
                );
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
                self.draw_line(mid, body_top, mid, body_bottom, crate::appearance::palette().text_primary.with_alpha(0.14 * dual_t.max(0.2)).to_d2d());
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
            self.status_bar_rect = (0.0, foot_t, width, height);
            self.fill_rr(0.0, foot_t, width, height, 0.0, crate::appearance::palette().sidebar_bg.with_alpha(1.0).to_d2d());
            self.draw_card_ink(state, luma_ui::RectF::new(0., foot_t, width, height - foot_t), 0.);
            self.draw_line(0.0, foot_t, width, foot_t, border);

            let raw_path_display = active_pane
                .primary_selected
                .as_deref()
                .unwrap_or(&active_pane.current_path);
            let hint = active_pane.primary_selected.is_none().then(|| {
                match crate::state::workspace_label(&active_pane.current_path)? {
                    "图库" => Some("图库  ·  图片库及子文件夹中的本地图片"),
                    "主页" if state.hide_recent => Some("主页  ·  常用位置"),
                    "主页" => Some("主页  ·  常用位置与最近访问"),
                    "库" => Some("库  ·  文档、音乐、图片和视频的本地位置"),
                    _ => None,
                }
            }).flatten();
            let status_copy_w = if hint.is_some() { 0. } else { 84.0 };
            let category = state.local_template(active_pane).filter(|_| width >= 365.);
            let category_w = if category.is_some() { 138. } else { 0. };
            if let Some(t) = category && let Some(canvas) = &self.menu_canvas {
                let x = width - status_copy_w - category_w - 10.;
                let rect = luma_ui::RectF::new(x, foot_t + 2., category_w - 6., 21.);
                let (hover, pressed) = self.modal_btn_state(state, x, rect.y, x+rect.w, rect.y+rect.h);
                let amount = state.hover_t(Self::rect_hover_key(x,rect.y,x+rect.w,rect.y+rect.h), hover);
                canvas.draw_button(rect, &format!("当前目录 · {}", t.category()), luma_ui::ButtonTone::Tinted,
                    &crate::appearance::palette(), amount, pressed as u8 as f32, 1.);
                self.push_hit(x, rect.y, x+rect.w, rect.y+rect.h, HitTarget::ShowCategory);
            }
            let page=crate::state::gallery_page(&active_pane.current_path);
            let pages=active_pane.gallery.pages();
            let mut footer_end=width-status_copy_w-category_w-12.;
            let mut pager_visible=false;
            if let Some(i)=page && pages>1 && i<pages && !active_pane.loading && !active_pane.search_active
                && state.toast_message.is_none() && footer_end>=355.
                && let Ok(idx)=u16::try_from(i) && let Some(canvas)=&self.menu_canvas {
                let left=footer_end-if footer_end>=520.{226.}else{162.};
                let interactive=state.active_popup==ActivePopup::None;
                let pointer=if interactive{state.hover_pos}else{(-1.,-1.)};
                let controls=state.document_pagers[2].borrow_mut().draw(
                    &crate::appearance::palette(),state.pressed_pos,canvas,left,footer_end,foot_t+8.,
                    idx,pages as u32,pointer);
                if interactive {
                    for (rect,delta) in controls {
                        let action=if delta<0{"gallery_prev"}else{"gallery_next"};
                        self.push_hit(rect.x,rect.y,rect.right(),rect.bottom(),HitTarget::MoreAction(action));
                    }
                }
                pager_visible=true;
                footer_end=left-10.;
            }
            let path_avail_w = (footer_end - 20.0).max(80.0);
            let max_chars = ((path_avail_w / 6.6) as usize).max(20);
            let path_display = middle_ellipsis_path(hint.unwrap_or(raw_path_display), max_chars);
            self.draw_text(
                &path_display,
                &self.font_small,
                12.0,
                foot_t + 3.0,
                (footer_end - 8.).max(80.0),
                foot_t + 22.0,
                text_dim,
            );
            if hint.is_none() {
                self.fill_rr(
                    width - status_copy_w - 10.0,
                    foot_t + 3.0,
                    width - 10.0,
                    foot_t + 22.0,
                    4.0,
                    crate::appearance::palette().text_primary.with_alpha(0.06).to_d2d(),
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

            }
            let visible_cnt = state.row_layout(active_pane, state.pane_view(active_pane)).count();
            let sel_cnt = active_pane.selected_paths.len();
            let mut status_left = if active_pane.loading && visible_cnt == 0 {
                if active_pane.current_path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                    "正在加载回收站…".to_string()
                } else {
                    "正在加载…".to_string()
                }
            } else {
                format!("{visible_cnt} 个项目")
            };
            if let Some(tf) = state.tag_filter {
                status_left.push_str(&format!(" · 筛选标记「{}」", state.tag_catalog.label(tf)));
            }
            if sel_cnt > 0 {
                status_left.push_str(&format!(" · 已选择 {sel_cnt} 个项目"));
                if sel_cnt == 1 && let Some(path) = active_pane.primary_selected.as_ref()
                    && let Some(&tag) = state.tags.get(&normalize_path_key(path))
                {
                    status_left.push_str(&format!(" · Luma 标记「{}」", state.tag_catalog.label(tag)));
                }
            }
            if let Some(index)=page && !active_pane.loading && !active_pane.search_active {
                status_left.push_str(&format!(" · 共 {} 张",active_pane.gallery.total));
                if !pager_visible {status_left.push_str(&format!(" · 第 {} / {} 页",index+1,pages));}
                if let Some((a,b))=active_pane.gallery.dates {
                    let date=|v:u64|format!("{}-{:02}-{:02}",v/10000,v/100%100,v%100);
                    status_left.push_str(&format!(" · {}",date(a)));
                    if a!=b {status_left.push_str(&format!(" 至 {}",date(b)));}
                }
            }
            if active_pane.property_sort.is_some(){status_left.push_str(" · Ctrl + 单击属性列筛选");}
            if !active_pane.search_query.is_empty() && !active_pane.search_status.is_empty() {
                status_left.push_str(" · ");
                status_left.push_str(&active_pane.search_status);
            } else if state.search_focused() {
                status_left.push_str(" · ↑↓ 历史 · Ctrl+Shift+Del 清除历史 · ext:pdf size:>1MB");
            }
            if state.indexing_warming_hint {
                status_left.push_str(" · 正在准备快速搜索…");
            }
            // Q16-P1 FL-Studio-style Hint Bar: when hovering interactive controls, float hint text in diagonally
            if !state.hint_text.is_empty() {
                let ml = state.motion_level as u8;
                let rev = shell_core::anim::DiagonalReveal::evaluate(state.hint_anim.value, 0, 1, ml);
                let hint_col = pal.text_secondary.with_alpha(0.92 * rev.opacity).to_d2d();
                self.draw_text(
                    &state.hint_text,
                    &self.font_small,
                    12.0 + rev.dx,
                    foot_t + 23.0 + rev.dy,
                    (width * 0.65).min(footer_end),
                    height - 3.0 + rev.dy,
                    hint_col,
                );
            } else {
                self.draw_text(
                    &status_left,
                    &self.font_small,
                    12.0,
                    foot_t + 23.0,
                    (width * 0.65).min(footer_end),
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
                self.fill_rr(cl, ct, cl + cw, ct + ch, 10.0, crate::appearance::palette().card_bg.with_alpha(0.96).to_d2d());
                self.stroke_rr(cl, ct, cl + cw, ct + ch, 10.0, file_accent(0.45));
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
                self.fill_rr(bar_l, ct + 50.0, bar_r, ct + 56.0, 3.0, crate::appearance::palette().text_primary.with_alpha(0.10).to_d2d());
                self.fill_rr(bar_l, ct + 50.0, bar_l + (bar_r - bar_l) * ratio, ct + 56.0, 3.0, accent);
            }

            // 6. Active Popups / Modals (drawn last, top z-order)
            if let Some(canvas) = &self.menu_canvas {
                canvas.draw_ripples_for_layer(&state.ripples, luma_ui::RippleLayer::Top, &pal, 1.);
            }
            self.ink.get_mut().overlays_begin();
            self.popup_hit_start = self.hits.len();
            self.submenu_hit_start = None;
            if let Some(canvas) = self.menu_canvas.as_mut() {
                canvas.set_file_reveal(state.hover_pos, !state.closing_ctx_menu && !state.conflict_dialog.is_visible());
            }
            let panel_motion=state.active_popup.uses_panel_motion();
            if panel_motion && state.ctx_menu_anim.active && state.motion_level as u8>0
                && let Some(target)=self.menu_canvas.as_ref().map(|c|c.target.clone()) {
                luma_ui::flyout::draw_modal_transition(&target,state.ctx_menu_anim.progress.value,
                    ||self.render_popups(state,width,height));
            } else {
                self.render_popups(state,width,height);
            }
            if state.closing_ctx_menu && (state.active_popup.is_animated_context_menu() || panel_motion) {
                self.discard_popup_hits();
            }

            // r174: In-place collapse + glowing particle dissolve VFX for deleted rows
            for fx in &state.delete_fx {
                let p = fx.t.clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - p).powi(3);
                let (l, t, r, b) = fx.rect;
                let cy = (t + b) * 0.5;
                let half_h = ((b - t) * 0.5) * (1.0 - ease).max(0.0);
                let strip_a = (1.0 - p) * 0.38;
                if half_h > 0.6 && strip_a > 0.01 {
                    let col = if fx.permanent {
                        rgba(0.96, 0.36, 0.36, strip_a)
                    } else {
                        pal.accent_hover.with_alpha(strip_a).to_d2d()
                    };
                    self.fill_rr(l + 4.0, cy - half_h, (r - 4.0).max(l + 8.0), cy + half_h, 5.0, col);
                }
                let pa = (1.0 - p).powf(1.35);
                if pa > 0.01 {
                    for pt in &fx.particles {
                        let rad = (pt.size * (1.0 - p * 0.45)).max(0.8);
                        let pcol = if fx.permanent {
                            rgba(0.99, 0.52, 0.42, pa * 0.90)
                        } else {
                            pal.accent_hover.with_alpha(pa * 0.88).to_d2d()
                        };
                        self.fill_rr(pt.x - rad, pt.y - rad, pt.x + rad, pt.y + rad, rad, pcol);
                    }
                }
            }

            if state.active_popup != ActivePopup::None && !state.closing_ctx_menu && !state.closing_quicklook
                && let Some(canvas) = self.menu_canvas.as_ref() {
                canvas.draw_ripples_for_layer(&state.ripples, luma_ui::RippleLayer::Overlay, &pal, 1.);
            }

            let list=&state.suggestions;
            if let Some(canvas)=&self.menu_canvas {
                let search=state.search_focused();
                let (l,r)=if search{(sb_l.min(sb_r-286.).max(6.),sb_r)}else{(addr_l,addr_r)};
                let visible=(addr_focused||search) && state.active_popup==ActivePopup::None;
                list.flyout.borrow_mut().draw(canvas,&pal,luma_ui::RectF::new(l,76.,r-l,0.),
                    if visible {&list.paths}else{&[]},list.first,list.highlight,list.history,search,
                    state.hover_pos,state.pressed_pos.is_some(),state.motion_level as u8==0 || state.active_popup!=ActivePopup::None,
                    &list.rows,&list.scroll,&list.metrics,|i,b|self.hits.push(HitRegion{rect:b.to_d2d(),target:HitTarget::AddressChoice(i)}));
            }
            if state.conflict_dialog.is_visible() {
                use windows_core::Interface;
                if self.menu_canvas.is_none() {
                    self.menu_canvas = self.target.cast().ok().and_then(|target|
                        luma_ui::LumaCanvas::from_render_target(self._d2d_factory.clone(), self._dw_factory.clone(), target).ok());
                }
                if let Some(canvas) = self.menu_canvas.as_mut() {
                    canvas.set_file_reveal(state.hover_pos, true);
                    canvas.draw_dialog(luma_ui::RectF::new(0., 0., width, height),
                        &state.conflict_dialog, Some(state.hover_pos), &pal);
                }
            }

            self.has_deferred_icons = self.icon_jobs.publish(self.hwnd, "luma-icon", 16, Self::extract_image);
            self.has_deferred_icons |= self.thumb_jobs.publish(self.hwnd, "luma-thumb", 4, Self::extract_image);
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
                            self.menu_canvas = None;
                            self.target = new_rt;
                            self.cached_preview_bmp = None;
                            self.cached_preview_sig = (0, 0, 0, 0);
                            self.invalidate_volume_images();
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
            let text_main = crate::appearance::palette().text_primary.to_d2d();
            let text_dim = crate::appearance::palette().text_secondary.to_d2d();
            let accent = file_accent(1.0);
            let border = crate::appearance::palette().text_primary.with_alpha(0.08).to_d2d();
            let pane_w = (r - l).max(120.0);

            // Strict pane viewport clip so nothing EVER overflows into command bar, other pane, or preview!
            self.push_clip(l, t, r, b);

            let mut cur_y = t;
            if dual {
                let bar_bg = if is_active {
                    file_accent(0.14)
                } else {
                    crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d()
                };
                self.fill_rr(l, cur_y, r, cur_y + 30.0, 0.0, bar_bg);
                let label = format!(
                    "{} · {}",
                    if pane_id == PaneId::Left { "左栏" } else { "右栏" },
                    pane.display_title()
                );
                let btns_reserved_w = if pane_id == PaneId::Left { 168.0 } else { 220.0 };
                let title_r = (r - btns_reserved_w).max(l + 48.0);
                self.draw_text(
                    &label,
                    &self.font_ui_bold,
                    l + 10.0,
                    cur_y,
                    title_r,
                    cur_y + 30.0,
                    if is_active { accent } else { text_dim },
                );
                self.push_hit(l, cur_y, title_r, cur_y + 30.0, HitTarget::PaneBar(pane_id));

                // Luma UI Studio standard interactive pill button helper (smooth hover fill, border highlight, pressed sink)
                let draw_pane_btn = |renderer: &mut Self, bx: f32, bw: f32, text: &str, text_col: D2D1_COLOR_F, is_accent: bool, hit: HitTarget| {
                    let bt = cur_y + 4.0;
                    let bb = cur_y + 26.0;
                    let br = bx + bw;
                    let (ht, prs) = renderer.btn_hover_t(state, bx, bt, br, bb);
                    let dy = if prs { 1.0 } else { -0.5 * ht };
                    let bg = if is_accent {
                        rgba(
                            accent.r,
                            accent.g,
                            accent.b,
                            if prs { 0.24 } else { 0.08 + 0.12 * ht },
                        )
                    } else {
                        rgba(
                            1.0,
                            1.0,
                            1.0,
                            if prs { 0.14 } else { 0.065 + 0.075 * ht },
                        )
                    };
                    let bd = if is_accent {
                        rgba(
                            accent.r,
                            accent.g,
                            accent.b,
                            if prs { 0.55 } else { 0.18 + 0.30 * ht },
                        )
                    } else {
                        rgba(
                            1.0,
                            1.0,
                            1.0,
                            if prs { 0.32 } else { 0.08 + 0.18 * ht },
                        )
                    };
                    renderer.fill_rr(bx, bt + dy, br, bb + dy, 5.5, bg);
                    renderer.bind_reveal(luma_ui::RectF::new(bx, bt + dy, bw, bb - bt), 5.5, ht, 1.);
                    renderer.stroke_rr(bx, bt + dy, br, bb + dy, 5.5, bd);
                    renderer.draw_text(text, &renderer.font_center, bx, bt + dy, br, bb + dy, text_col);
                    renderer.push_hit(bx, bt, br, bb, hit);
                };

                let mut drx = r - 6.0;
                let mv_lbl = if pane_id == PaneId::Left { "移动→" } else { "←移动" };
                draw_pane_btn(self, drx - 50.0, 50.0, mv_lbl, text_main, false, HitTarget::PaneMoveToOther(pane_id));
                drx -= 54.0;

                let cp_lbl = if pane_id == PaneId::Left { "复制→" } else { "←复制" };
                draw_pane_btn(self, drx - 50.0, 50.0, cp_lbl, text_main, false, HitTarget::PaneCopyToOther(pane_id));
                drx -= 54.0;

                if pane_id == PaneId::Left {
                    draw_pane_btn(self, drx - 48.0, 48.0, "⇄ 交换", accent, true, HitTarget::PaneSwap);
                } else {
                    draw_pane_btn(self, drx - 48.0, 48.0, "≡ 同步", accent, true, HitTarget::PaneSync);
                    drx -= 52.0;
                    draw_pane_btn(self, drx - 50.0, 50.0, "≠ 差异", text_main, false, HitTarget::PaneSelectDiff(pane_id));
                }
                cur_y += 30.0;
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
                    crate::appearance::palette().danger.to_d2d(),
                );
                self.pop_clip();
                return 0.0;
            }

            // Compute responsive Details column widths (NO gear button — pure right-click!)
            let sb_gutter = 16.0;
            let header_right_pad = 10.0;
            let cols_right_gutter = sb_gutter + header_right_pad;
            let (
                _, _, _, _, _, _,
                name_w,
                col_mod_w,
                col_created_w,
                col_type_w,
                col_ext_w,
                col_size_w,
                col_tag_w,
            ) = super::compute_details_column_widths_with_prefs(
                if state.column_order.is_empty() { pane_w } else { pane_w.max(540.) },
                cols_right_gutter,
                state.visible_cols.modified,
                state.visible_cols.created,
                state.visible_cols.file_type,
                state.visible_cols.extension,
                state.visible_cols.size,
                state.visible_cols.tag,
                &state.col_widths,
            );

            let extra_cols_w = crate::property_columns::compute_extra_columns_total_width(
                &state.extra_columns,
                &state.extra_col_widths,
            );
            let base_cols_w = name_w + col_mod_w + col_created_w + col_type_w + col_ext_w + col_size_w + col_tag_w;
            let pane_view = state.pane_view(pane);
            let details_max_scroll_x = if pane_view == ViewStyle::Details {
                (base_cols_w + extra_cols_w - (pane_w - cols_right_gutter)).max(0.0)
            } else {
                0.0
            };
            match pane_id {
                PaneId::Left => self.details_max_scroll_x_left = details_max_scroll_x,
                PaneId::Right => self.details_max_scroll_x_right = details_max_scroll_x,
            }
            let scroll_x = if details_max_scroll_x > 0.5 {
                pane.details_scroll_x.clamp(0.0, details_max_scroll_x)
            } else {
                0.0
            };
            let mut arranged = crate::property_columns::catalog::arrange(
                &state.column_order, &state.extra_columns, &state.extra_col_widths,
                [col_mod_w, col_created_w, col_type_w, col_ext_w, col_size_w, col_tag_w],
                l - scroll_x);
            let name_id = crate::property_columns::catalog::BASE[0].0;
            let name_pos = state.column_order.iter().position(|key| key == name_id).unwrap_or(0);
            let before = &state.column_order[..name_pos];
            let index = arranged.iter().take_while(|(key,_,_)| before.iter().any(|k| k == key)).count();
            let name_x = arranged.get(index).map_or(l - scroll_x + base_cols_w + extra_cols_w - name_w, |col| col.1);
            for (_, x, _) in &mut arranged[index..] { *x += name_w; }


            if pane_view == ViewStyle::Details {
                let hdr_h = 28.0;
                self.fill_rr(l, cur_y, r, cur_y + hdr_h, 0.0, crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d());
                self.draw_line(l, cur_y + hdr_h - 0.5, r, cur_y + hdr_h - 0.5, border);
                let arrow = |f: SortField| -> &'static str {
                    if pane.property_sort.is_none() && state.sort_field == f {
                        if state.sort_asc { " ▴" } else { " ▾" }
                    } else {
                        ""
                    }
                };
                let (hx, hy) = if matches!(state.active_popup, ActivePopup::None) { state.hover_pos } else { (-9999.0, -9999.0) };
                let mut dividers: Vec<(f32, DetailsColKind, f32)> = Vec::new();
                let mut extra_dividers: Vec<(f32, String, f32)> = Vec::new();
                let cols_max_r = r - cols_right_gutter;
                self.push_clip(l, cur_y, cols_max_r, cur_y + hdr_h);
                let mut columns = Vec::new();
                let mut head = arranged.clone();
                head.insert(index, (name_id,name_x,name_w));
                let push_hdr_hit = |hits: &mut Vec<HitRegion>, x1: f32, x2: f32, target: HitTarget| {
                    let cx1 = x1.max(l);
                    let cx2 = x2.min(cols_max_r);
                    if cx2 > cx1 + 1.0 {
                        hits.push(HitRegion { rect: rect_f(cx1, cur_y, cx2, cur_y + hdr_h), target });
                    }
                };
                for (key,x,w) in head {
                    use DetailsColKind as C;
                    let (label, kind, sort) = match key {
                        "System.ItemNameDisplay" => ("名称",Some(C::Name),Some(SortField::Name)),
                        "System.DateModified" => ("修改日期",Some(C::Modified),Some(SortField::Modified)),
                        "System.DateCreated" => ("创建时间",Some(C::Created),None),
                        "System.ItemTypeText" => ("类型",Some(C::FileType),Some(SortField::FileType)),
                        "System.FileExtension" => ("扩展名",Some(C::Extension),None),
                        "System.Size" => ("大小",Some(C::Size),Some(SortField::Size)),
                        "Luma.Tag" => ("标记",Some(C::Tag),Some(SortField::Tag)),
                        _ => {
                            let title = state.col_chooser.columns.iter().find(|c| c.id == key)
                                .map(|c|c.title.as_str())
                                .or_else(||crate::property_columns::find_property_column(key).map(|d|d.display_name))
                                .unwrap_or(key);
                            (title,None,None)
                        }
                    };
                    columns.push(luma_ui::details_header::Column {
                        id:key.to_owned(), title:format!("{label}{}",pane.property_sort.as_ref().filter(|(id,_)|id==key).map(|(_,asc)|if *asc{" ▴"}else{" ▾"}).unwrap_or_else(||sort.map(&arrow).unwrap_or(""))),
                        rect:luma_ui::RectF::new(x,cur_y,w,hdr_h),
                    });
                    let target = sort.map(HitTarget::ColHeader).unwrap_or_else(||HitTarget::PropertyHeader(key.to_owned()));
                    push_hdr_hit(&mut self.hits,x,x+w,target);
                    if let Some(kind) = kind {
                        dividers.push((x+w,kind,w));
                    } else {
                        extra_dividers.push((x+w,key.to_owned(),w));
                    }
                }
                if let Some(canvas) = &self.menu_canvas {
                    let idle = luma_ui::details_header::Header::default();
                    let header = if state.header_pane == pane_id { &state.header } else { &idle };
                    header.draw(canvas, &columns, (hx,hy), state.pressed_pos.is_some(), &crate::appearance::palette());
                }
                self.headers.push((pane_id,columns));
                for (edge_x, col_kind, start_w) in dividers {
                    if edge_x >= l && edge_x <= cols_max_r {
                        push_hdr_hit(
                            &mut self.hits,
                            edge_x - 5.0,
                            edge_x + 5.0,
                            HitTarget::ColDivider { pane: pane_id, col: col_kind, start_w },
                        );
                    }
                }
                for (edge_x, canonical, start_w) in extra_dividers {
                    if edge_x >= l && edge_x <= cols_max_r {
                        push_hdr_hit(
                            &mut self.hits,
                            edge_x - 5.0,
                            edge_x + 5.0,
                            HitTarget::ExtraColDivider { pane: pane_id, canonical, start_w },
                        );
                    }
                }
                self.pop_clip();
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
            let old_vs_opt = if is_active && state.view_switch_anim.active && eff_ml_pane > 0 {
                state.prev_view_style.filter(|&ov| ov != pane_view)
            } else {
                None
            };
            let (nav_tx, nav_sc, nav_a) = if is_active && state.nav_axis_anim.active && eff_ml_pane > 0 {
                let e = state.nav_axis_anim.progress.clamp(0.0, 1.0);
                let dir = state.nav_transition_dir;
                let sc = if dir > 0 {
                    // Shallow -> Deep (从后到前飞): scale up 0.94 -> 1.0
                    0.94 + 0.06 * e
                } else if dir < 0 {
                    // Deep -> Shallow (从前到后飞): scale down 1.06 -> 1.0
                    1.06 - 0.06 * e
                } else {
                    1.0
                };
                let alpha = if dir == 0 {
                    (0.35 + 0.65 * e).clamp(0.0, 1.0)
                } else {
                    (0.12 + 0.88 * e).clamp(0.0, 1.0)
                };
                (0.0, sc, alpha)
            } else {
                (0.0, 1.0, 1.0)
            };
            let nav_stagger_active = is_active && state.nav_axis_anim.active && eff_ml_pane > 0 && state.nav_transition_dir != 0;
            let nav_stagger_p = state.nav_axis_anim.progress.clamp(0.0, 1.0);
            let nav_stagger_dir = state.nav_transition_dir;
            let (view_tx, view_sc, view_a) = if is_active { state.view_switch_anim.eval() } else { (0., 1., 1.) };
            let mut final_max_scroll = 0.0f32;
            let pass_styles: [Option<(ViewStyle, bool)>; 2] = [
                old_vs_opt.map(|ov| (ov, true)),
                Some((pane_view, false)),
            ];
            for pass in pass_styles.into_iter().flatten() {
                let (render_vs, is_ghost_pass) = pass;
                let hits_len_before_ghost = if is_ghost_pass { self.hits.len() } else { 0 };
                let ink = self.ink.get_mut();
                let (rows_before, checks_before) = (ink.rows.len(), ink.checks.len());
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
                if let Some(canvas) = self.menu_canvas.as_mut() {
                    canvas.set_file_reveal(state.hover_pos, !is_ghost_pass
                        && matches!(state.active_popup, ActivePopup::None) && !state.conflict_dialog.is_visible());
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

            use crate::state::DisplayItem as DetailsDisplayItem;
            let visible = state.row_layout(pane, render_vs);
            let total_items = visible.count();

            // Compute exact content_h & max_scroll for the active ViewStyle
            let devices = state.device_grid(&visible, pane_w);
            let content_h = if let Some(grid) = &devices { grid.height } else { match render_vs {
                ViewStyle::Details | ViewStyle::List | ViewStyle::Content => {
                    visible.height + 12.0
                }
                _ => render_vs.grid(pane_w).map_or(0., |grid| grid.height(total_items)),
            }};
            let max_scroll = (content_h - list_h).max(0.0);
            let scroll = pane.scroll_y.clamp(0.0, max_scroll);

            let overscroll_y = if pane_id == PaneId::Left {
                state.overscroll_left.offset_dip
            } else {
                state.overscroll_right.offset_dip
            };
            if total_items == 0 && pane.loading {
                let loading_msg = if pane.current_path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                    "正在加载回收站…"
                } else if pane.current_path.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
                    "正在扫描网络位置…"
                } else if pane.current_path.eq_ignore_ascii_case("shell:PrintersFolder") {
                    "正在读取打印机…"
                } else {
                    "正在加载目录…"
                };
                self.draw_text(
                    loading_msg,
                    &self.font_center,
                    l,
                    list_top + 18.0,
                    r,
                    list_top + 46.0,
                    accent,
                );
                // Q16-P3: Soft loading skeleton rows below loading label
                let sk_base = list_top + 54.0;
                for si in 0..6usize {
                    let sy = sk_base + (si as f32) * 32.0;
                    if sy + 24.0 > b {
                        break;
                    }
                    let pulse = if shell_core::anim::effective_motion_level() == 0 {
                        0.09
                    } else {
                        0.075 + 0.050 * (0.5 + 0.5 * (state.skeleton_phase + (si as f32) * 0.5).sin())
                    };
                    let sk_c = crate::appearance::palette().text_secondary.with_alpha(pulse).to_d2d();
                    self.fill_rr(l + 12.0, sy + 4.0, l + 28.0, sy + 20.0, 4.0, sk_c);
                    let w_name = (160.0 + ((si * 47) % 110) as f32).min((r - l - 120.0).max(60.0));
                    self.fill_rr(l + 36.0, sy + 6.0, l + 36.0 + w_name, sy + 18.0, 4.0, sk_c);
                    if r - l > 340.0 {
                        self.fill_rr(r - 92.0, sy + 6.0, r - 24.0, sy + 18.0, 4.0, sk_c);
                    }
                }
            } else if total_items == 0 && devices.as_ref().is_none_or(|grid| grid.cells.is_empty()) {
                let empty_msg = if state.indexing_warming_hint && !state.search_input.text.trim().is_empty() {
                    "正在建立索引，请稍候…"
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
                } else if pane.current_path.eq_ignore_ascii_case("shell:PrintersFolder") {
                    "未检测到打印机，请先在系统设置中添加打印机"
                } else if pane.current_path=="shell:Devices" {
                    "未发现手机或相机，请解锁设备并允许文件传输"
                } else if crate::state::gallery_page(&pane.current_path).is_some() {
                    "图片库中暂无本地图片"
                } else if pane.current_path.eq_ignore_ascii_case("shell:Libraries") {
                    "暂无可访问的本地库位置"
                } else {
                    "此文件夹为空"
                };
                self.draw_text(empty_msg, &self.font_center, l, list_top + 32.0, r, list_top + 64.0, text_dim);
            } else if let Some(devices) = devices {
                use luma_ui::device_grid::Item;
                let palette = crate::appearance::palette();
                let entrance = if eff_ml_pane > 0 { state.this_pc_cards_anim.value } else { 1. };
                for cell in devices.cells {
                    let cell = cell.place(l, list_top - scroll + overscroll_y, entrance);
                    let Some(hit) = cell.hit(list_top, b) else { continue };
                    let (hover, pressed) = self.btn_hover_t(state, hit.x, hit.y, hit.right(), hit.bottom());
                    let (target, name, size, ratio, bitmap, selected) = match cell.item {
                        Item::Heading(s) => (HitTarget::GroupHeaderToggle(s.label.to_owned()), "", "", None, None, false),
                        Item::Folder(i) => {
                            let place = &state.sidebar_places[i];
                            (HitTarget::FolderShortcut(pane_id, place.path.clone()), place.label.as_str(), "", None, None, false)
                        }
                        Item::Drive(pos) => {
                            let idx = visible.original(pos);
                            let row = &pane.entries[idx];
                            let key = row.full_path.to_string_lossy();
                            if is_active && !is_ghost_pass && pane.primary_selected.as_deref() == Some(key.as_ref()) {
                                self.primary_icon_center = Some((cell.rect.x + 30., cell.rect.y + cell.rect.h * 0.5));
                            }
                            let selected = pane.selected_paths.contains(key.as_ref());
                            let icon = self.get_drive_native_icon_bitmap(&row.id, true);
                            (HitTarget::FileRow { pane: pane_id, idx }, row.name.as_str(), row.size_display.as_str(),
                                row.drive_used_ratio, icon, selected)
                        }
                    };
                    if let Some(canvas) = &self.menu_canvas {
                        self.ink.get_mut().rows.push(luma_ui::click_feedback::ClickSurface::new(cell.rect, 6.));
                        cell.draw(canvas, &palette, name, size, ratio, bitmap.as_ref(), selected, hover, pressed);
                        let zones = cell.context_zones(canvas.measure_text_width(name, luma_ui::TextStyle::Body));
                        let drive = if let HitTarget::FileRow { idx, .. } = &target { Some(*idx) } else { None };
                        self.push_hit(hit.x, hit.y, hit.right(), hit.bottom(), target);
                        if let Some(idx) = drive { self.item_zones(pane_id, idx, hit, zones); }
                    }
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
                        let origin = list_top + 2.0 - scroll + overscroll_y;
                        let details_items = if state.reorder_anim.active && total_items <= 80 {
                            visible.window(0.0, visible.height)
                        } else {
                            visible.window(list_top - origin, list_h)
                        };
                        for (vis_slot, (top, item)) in details_items.iter().enumerate() {
                            let nav_item_dy = if nav_stagger_active {
                                let delay = ((vis_slot.min(12) as f32) * 0.025).min(0.30);
                                let le = shell_core::anim::ease_out_cubic(((nav_stagger_p - delay) / (1.0 - delay).max(0.1)).clamp(0.0, 1.0));
                                (nav_stagger_dir as f32) * 10.0 * (1.0 - le)
                            } else {
                                0.0
                            };
                            let cur_y = origin + top + nav_item_dy;
                            let (orig_idx, row) = match item {
                                DetailsDisplayItem::GroupHeader { label, count, collapsed } => {
                                    let gh = 28.0f32;
                                    let gh_t = cur_y.max(list_top);
                                    let gh_b = (cur_y + gh).min(b);
                                    if gh_b > gh_t {
                                        let hovered_grp = hx >= l + 4.0
                                            && hx <= r - sb_gutter
                                            && hy >= gh_t
                                            && hy <= gh_b;
                                        let hot = state.hover_t(Self::rect_hover_key(l + 4., gh_t, r - sb_gutter, gh_b), hovered_grp);
                                        self.bind_row(luma_ui::RectF::new(l + 4., cur_y + 1., r - sb_gutter - l - 4., gh - 3.),
                                            5., false, hot, false, 1.);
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
                                            gh_t,
                                            r - sb_gutter,
                                            gh_b,
                                            HitTarget::GroupHeaderToggle(label.clone()),
                                        );
                                    }
                                    continue;
                                }
                                DetailsDisplayItem::Row(oi) => {
                                    let Some(r) = pane.entries.get(*oi) else {
                                        continue;
                                    };
                                    (*oi, r)
                                }
                            };
                            let target_y = cur_y;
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
                            let row_hit_t = y.max(list_top);
                            let row_hit_b = (y + row_h).min(b);
                            let row_x_off = if render_vs == ViewStyle::Details { l - name_x } else { 0.0 };
                            let name_r = if render_vs == ViewStyle::Details {
                                l - row_x_off + name_w
                            } else {
                                r - sb_gutter - 8.0
                            };
                            let row_rect = luma_ui::RectF::new(l+4.,row_hit_t,r-sb_gutter-l-4.,row_hit_b-row_hit_t);
                            let label_x = l-row_x_off + if state.show_checkboxes {52.} else {32.};
                            let real_disp = state.format_display_name(row);
                            let alias = state.effective_alias(&row.full_path).filter(|a| a!=real_disp);
                            let text_end = if let Some(a) = alias.as_ref() {
                                let end = label_x + self.measure_text_width(a,&self.font_ui);
                                if end+18. < name_r-4. {
                                    end+6.+self.measure_text_width(real_disp,&self.font_ui_italic)
                                } else {end}
                            } else {
                                label_x+self.measure_text_width(real_disp,&self.font_ui)
                            };
                            let (checkbox, name) = luma_ui::details_header::row_zones(
                                row_rect,l-row_x_off,name_r,text_end,state.show_checkboxes);
                            let row_hovered = row_hit_b > row_hit_t && row_rect.contains(hx,hy);
                            let row_pressed = row_hovered && state.pressed_pos.is_some();
                            let row_dy = if row_pressed { 1.0 } else { 0.0 };
                            let is_primary = pane.primary_selected.as_deref() == Some(path_str.as_ref());
                            let hot = state.hover_t(Self::rect_hover_key(l + 4., row_hit_t, r - sb_gutter, row_hit_b), row_hovered);
                            self.bind_row(luma_ui::RectF::new(l + 4., y + 1. + row_dy, r - sb_gutter - l - 4., row_h - 2.),
                                5., sel, hot, row_pressed, 1.);
                            if is_primary && is_active {
                                self.draw_focus_ring(l + 4.0, y + 1.0, r - sb_gutter, y + row_h - 1.0, 5.0);
                            }
                            let is_renaming = state.input_focus == InputFocus::InlineRename
                                && state.rename_target_path.as_ref() == Some(&row.full_path);
                            let mut text_x = l - row_x_off + 10.0;
                            if state.show_checkboxes {
                                let cb_y = y + (row_h - 14.0) * 0.5;
                                self.draw_vector_checkbox(text_x + 1.0, cb_y, 14.0, sel, accent, text_dim);
                                text_x += 20.0;
                            }
                            if is_active && !is_ghost_pass && is_primary {
                                self.primary_icon_center = Some((text_x + 8.0, y + row_h * 0.5));
                            }
                            let fp_str = row.full_path.to_string_lossy();
                            if row.drive_root().is_some() {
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
                            } else if let Some((icon_bmp, icon_a, _)) = self.load_grid_bitmap(row, false, 0) {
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
                                self.fill_rr(rx1, y + 2.0, rx2, y + row_h - 2.0, 5.0, crate::appearance::palette().card_bg.with_alpha(0.98).to_d2d());
                                self.stroke_rr(rx1, y + 2.0, rx2, y + row_h - 2.0, 5.0, accent);
                                self.rename_text_left = rx1 + 5.0;
                                self.draw_text_input(&state.rename_input, rx1 + 5.0, y, rx2 - 5.0, y + row_h, text_main, accent);
                                rename_rect = Some((rx1, rx2));
                            } else {
                                if let Some(alias) = alias {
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
                                let props = pane.extra_props.get(&row.full_path);
                                for &(key, col_x, w) in &arranged {
                                    if col_x+w < l || col_x > r-cols_right_gutter { continue; }
                                    let ext;
                                    let value: &str = match key {
                                        "System.DateModified" => &row.modified_display,
                                        "System.DateCreated" => if row.created_display.is_empty() { "—" } else { &row.created_display },
                                        "System.ItemTypeText" => { ext = row.type_display().into_owned(); &ext },
                                        "System.FileExtension" => {
                                            ext = if row.is_dir { "—".to_string() } else {
                                                row.full_path.extension().and_then(|e|e.to_str()).map(|e|format!(".{e}")).unwrap_or_else(||"—".to_string())
                                            };
                                            &ext
                                        }
                                        "System.Size" => {
                                            self.draw_text(&row.size_display, &self.font_right, col_x + 4.0, y, col_x + w - 8.0, y + row_h, text_dim);
                                            continue;
                                        }
                                        "Luma.Tag" => {
                                            if let Some(tg) = state.tag_for_row(row) {
                                                let (tr, tg_c, tb) = tg.color_rgb();
                                                self.fill_rr(col_x + 12.0, y + row_h * 0.5 - 4.0, col_x + 20.0, y + row_h * 0.5 + 4.0, 4.0, rgba(tr, tg_c, tb, 1.0));
                                            }
                                            continue;
                                        }
                                        _ => props.and_then(|m|m.get(key)).map(|s|s.as_str()).unwrap_or(""),
                                    };
                                    if !value.is_empty() {
                                        self.draw_text(value, &self.font_small, col_x + 8., y, col_x+w-4., y + row_h, text_dim);
                                    }
                                }
                            }
                            if row_hit_b > row_hit_t {
                            if let Some((rx1, rx2)) = rename_rect {
                                self.push_hit(rx1, row_hit_t, rx2, row_hit_b, HitTarget::RenameInput);
                            } else {
                                self.push_hit(row_rect.x, row_hit_t, row_rect.right(), row_hit_b,
                                    HitTarget::FileRow { pane: pane_id, idx: orig_idx });
                                if let Some(zone) = name {
                                    self.push_hit(zone.x,row_hit_t,zone.right(),row_hit_b,
                                        HitTarget::FileNameZone { pane:pane_id,idx:orig_idx });
                                }
                                if let Some(zone) = checkbox {
                                    self.push_hit(zone.x,row_hit_t,zone.right(),row_hit_b,
                                        HitTarget::FileCheckbox { pane:pane_id,idx:orig_idx });
                                }
                            }
                            }
                        }
                    }
                    _ => {
                        use windows::core::Interface;
                        let grid = render_vs.grid(pane_w).expect("grid view");
                        let (cols, cell_w, cell_h) = (grid.columns, grid.cell_w, grid.cell_h);
                        let palette = crate::appearance::palette();
                        if self.menu_canvas.is_none() {
                            self.menu_canvas = self.target.cast().ok().and_then(|target|
                                luma_ui::LumaCanvas::from_render_target(self._d2d_factory.clone(), self._dw_factory.clone(), target).ok());
                        }
                        let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd) } as f32 / 96.;
                        let requested = if state.icons_only { 0 } else { grid.thumbnail_px(scale) };
                        let first = ((scroll / cell_h).floor() as usize).saturating_sub(1) * cols;
                        let end = total_items.min(first + ((list_h / cell_h).ceil() as usize + 3) * cols);
                        for vis_idx in first..end {
                            let orig_idx = visible.original(vis_idx);
                            let Some(row) = pane.entries.get(orig_idx) else {
                                continue;
                            };
                            let nav_item_dy = if nav_stagger_active {
                                let slot = vis_idx.saturating_sub(first).min(14);
                                let delay = ((slot as f32) * 0.022).min(0.30);
                                let le = shell_core::anim::ease_out_cubic(((nav_stagger_p - delay) / (1.0 - delay).max(0.1)).clamp(0.0, 1.0));
                                (nav_stagger_dir as f32) * 10.0 * (1.0 - le)
                            } else {
                                0.0
                            };
                            let cell = grid.cell(vis_idx, l, list_top - scroll + overscroll_y + nav_item_dy);
                            let (x, y) = (cell.x, cell.y);
                            if y + cell_h < list_top || y > b {
                                continue;
                            }
                            let path_str = row.full_path.to_string_lossy();
                            let sel = pane.selected_paths.contains(path_str.as_ref());
                            let primary = is_active && !is_ghost_pass && pane.primary_selected.as_deref() == Some(path_str.as_ref());
                            if primary {
                                let img = grid.image_rect(cell);
                                self.primary_icon_center = Some((img.x + img.w * 0.5, img.y + img.h * 0.5));
                            }
                            let (hover, pressed) = self.btn_hover_t(state, x, y.max(list_top), cell.right(), cell.bottom().min(b));
                            let large = grid.image > 0. || render_vs == ViewStyle::Tiles;
                            let image = self.load_grid_bitmap(row, large, requested);
                            let zones = if let Some(canvas) = &self.menu_canvas {
                                self.ink.get_mut().rows.push(luma_ui::click_feedback::ClickSurface::new(cell, 7.));
                                Some(grid.draw(canvas, &palette, cell, luma_ui::file_grid::FileTile {
                                    label: state.effective_alias(&row.full_path).as_deref().unwrap_or_else(|| state.format_display_name(row)),
                                    fallback: if row.drive_root().is_some() {
                                        luma_ui::icons::LumaIcon::Drive
                                    } else if row.is_dir {
                                        luma_ui::icons::LumaIcon::Folder
                                    } else {
                                        luma_ui::icons::LumaIcon::File
                                    },
                                    icon_scale: image.as_ref().and_then(|(_, _, thumbnail)| (!*thumbnail).then_some(scale)),
                                    bitmap: image.as_ref().map(|(bmp, alpha, _)| (bmp, *alpha)),
                                    selected: sel, primary, hover, pressed,
                                }))
                            } else { None };
                            if let Some(tg) = state.tag_for_row(row) {
                                let (tr, tg_c, tb) = tg.color_rgb();
                                self.fill_rr(x + cell_w - 16.0, y + 6.0, x + cell_w - 10.0, y + 12.0, 3.0, rgba(tr, tg_c, tb, 1.0));
                            }
                            if state.show_checkboxes {
                                self.draw_vector_checkbox(x + 5.0, y + 4.0, 14.0, sel, accent, text_dim);
                            }
                            let card_hit_t = y.max(list_top);
                            let card_hit_b = cell.bottom().min(b);
                            if card_hit_b > card_hit_t {
                                self.push_hit(
                                    x,
                                    card_hit_t,
                                    cell.right().min(r - sb_gutter),
                                    card_hit_b,
                                    HitTarget::FileRow { pane: pane_id, idx: orig_idx },
                                );
                                if let Some(zones) = zones {
                                    self.item_zones(pane_id, orig_idx, luma_ui::RectF::new(x, card_hit_t,
                                        cell.right().min(r - sb_gutter) - x, card_hit_b - card_hit_t), zones);
                                }
                                if state.show_checkboxes {
                                    let cb_hit_b = (y + 23.0).min(b);
                                    if cb_hit_b > card_hit_t {
                                        self.push_hit(
                                            x + 1.0,
                                            card_hit_t,
                                            (x + 23.0).min(r - sb_gutter),
                                            cb_hit_b,
                                            HitTarget::FileCheckbox { pane: pane_id, idx: orig_idx },
                                        );
                                    }
                                }
                            }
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
                self.fill_rr(ml, mt, mr, mb, 3.0, file_accent(0.18));
                self.stroke_rr(ml, mt, mr, mb, 3.0, file_accent(0.85));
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
                let sb_t = if sb_hov || sb_prs || state.scrollbar_dragging_pane == Some(pane_id) {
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
                    self.fill_rr(r - 12.0, track_t, r - 2.0, track_b, 5.0, crate::appearance::palette().text_primary.with_alpha(0.055 * sb_t).to_d2d());
                }
                self.fill_rr(thumb_l, thumb_y, thumb_r, thumb_y + thumb_h, thumb_w * 0.5, crate::appearance::palette().text_secondary.with_alpha(thumb_a).to_d2d());
                self.stroke_rr(thumb_l, thumb_y, thumb_r, thumb_y + thumb_h, thumb_w * 0.5, crate::appearance::palette().text_primary.with_alpha(0.12 + 0.14 * sb_t).to_d2d());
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
                    let ink = self.ink.get_mut();
                    ink.rows.truncate(rows_before);
                    ink.checks.truncate(checks_before);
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
            if pane.loading && !pane.entries.is_empty() {
                let (pl, pt, pr, pb) =
                    super::compute_loading_pill_rect(l, list_top, r - sb_gutter, b);
                self.fill_rr(pl, pt, pr, pb, 12.0, crate::appearance::palette().card_bg.with_alpha(0.92).to_d2d());
                self.stroke_rr(pl, pt, pr, pb, 12.0, file_accent(0.45));
                self.draw_text("正在加载目录…", &self.font_center, pl, pt, pr, pb, accent);
            }
            self.pop_clip(); // list clip
            self.pop_clip(); // pane clip
            final_max_scroll
        }

        fn render_preview_pane(&mut self, state: &LumaFilesState, l: f32, t: f32, r: f32, b: f32) {
            if state.details_mode {
                self.preview_pane_rect = (0.,0.,0.,0.);
                if let Some(canvas) = self.menu_canvas.as_ref() {
                    let pane = state.current_tab().active();
                    let summary = crate::state::Inspection::from_rows(&pane.entries, &pane.selected_paths, pane.display_title());
                    let fields: Vec<_> = summary.fields.iter().map(|(k,v)| (*k,v.as_str())).collect();
                    canvas.draw_file_inspector(luma_ui::RectF::new(l,t,r-l,b-t), &luma_ui::file_inspector::Inspector {
                        icon: summary.icon, name: &summary.name, kind: &summary.kind,
                        stats: [(summary.stats[0].0,&summary.stats[0].1),(summary.stats[1].0,&summary.stats[1].1)],
                        fields: &fields,
                    }, &crate::appearance::palette(), 1.);
                }
                return;
            }
            let border = crate::appearance::palette().text_primary.with_alpha(0.08).to_d2d();
            let text_main = crate::appearance::palette().text_primary.with_alpha(1.0).to_d2d();
            let text_dim = crate::appearance::palette().text_secondary.to_d2d();
            let accent = file_accent(1.0);

            self.push_clip(l, t, r, b);
            self.fill_rr(l, t, r, b, 0.0, crate::appearance::palette().sidebar_bg.with_alpha(1.0).to_d2d());
            self.draw_card_ink(state, luma_ui::RectF::new(l, t, r - l, b - t), 0.);
            self.draw_line(l, t, l, b, border);

            // Header
            let has_copyable = matches!(&state.preview, PreviewContentUi::Text { .. }
                | PreviewContentUi::Archive { .. } | PreviewContentUi::Folder { .. });
            self.draw_text(
                state.document_source().unwrap_or("预览"),
                &self.font_ui_bold,
                l + 12.0,
                t + 10.0,
                if has_copyable { r - 126.0 } else { r - 70.0 },
                t + 32.0,
                text_main,
            );
            if let Some(canvas) = self.menu_canvas.as_ref() {
                for (x, label, target) in [
                    (r - 64., "放大 ↗", HitTarget::PreviewQuickLook),
                    (r - 124., "复制", HitTarget::PreviewCopyText),
                ].into_iter().take(1 + usize::from(has_copyable)) {
                    let rect = luma_ui::RectF::new(x, t + 7., 56., 26.);
                    let hot = rect.contains(state.hover_pos.0, state.hover_pos.1);
                    let down = hot && state.pressed_pos.is_some_and(|(x,y)| rect.contains(x,y));
                    canvas.draw_button(rect, label, luma_ui::ButtonTone::Ghost,
                        &crate::appearance::palette(), hot as u8 as f32, down as u8 as f32, 1.);
                    self.hits.push(HitRegion { rect: rect.to_d2d(), target });
                }
            }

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
            self.fill_rr(l + 12.0, box_t, r - 12.0, box_b, 10.0, crate::appearance::palette().window_bg.with_alpha(1.0).to_d2d());
            self.draw_card_ink(state, luma_ui::RectF::new(l + 12., box_t, r - l - 24., box_b - box_t), 10.);
            self.stroke_rr(l + 12.0, box_t, r - 12.0, box_b, 10.0, border);
            let body = match state.displayed_preview() {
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
                    if state.document_source().is_some() {
                        format!("预览尺寸  {width} × {height}")
                    } else if let Some(total) = pdf_page_count {
                        format!("第 {}/{} 页 ({width}×{height})", u32::from(*pdf_page) + 1, total)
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
            let mut txt_b=txt_b;
            if matches!(state.preview,PreviewContentUi::Media{..}) && let Some(canvas)=&self.menu_canvas
                && selected_row.is_some_and(|row|row.full_path.is_absolute())
                && let Some(layout)=luma_ui::media_transport::Layout::fit(
                    luma_ui::RectF::new(txt_l,txt_t,txt_r-txt_l,txt_b-txt_t),state.media.mode) {
                state.media.draw(canvas,layout,&crate::appearance::palette(),1.);
                self.transport_layout=Some(layout);
                self.push_hit(txt_l,layout.top,txt_r,txt_b,HitTarget::PreviewTransport);
                txt_b=layout.top;
                self.preview_box_rect.3=txt_b;
            }
            self.cached_preview_body = body.clone();
            self.preview_max_scroll = 0.0;

            if self.transport_layout.is_some()
                && matches!(&state.preview,PreviewContentUi::Media{mime_type,..} if mime_type.starts_with("video/"))
                && matches!(state.media.mode,luma_ui::media_transport::Mode::Playing | luma_ui::media_transport::Mode::Paused) {
                // 视频子窗口两侧保留面板底色，避免露出静态缩略图。
                self.cached_preview_body.clear();
            } else if let Some(max)=self.draw_sheet(state,luma_ui::RectF::new(l+13.,box_t+6.,r-l-26.,box_b-box_t-12.),false){
                self.preview_max_scroll=max;
                self.cached_preview_body.clear();
            } else if let PreviewContentUi::Image { width: iw, height: ih, png_bytes, .. } = state.displayed_preview() {
                if let Some(bmp) = self.ensure_preview_bitmap(png_bytes, *iw, *ih) {
                    if self.transport_layout.is_some() {
                        if txt_b>txt_t {self.draw_bitmap_fitted(&bmp,txt_l,txt_t,txt_r,txt_b);}
                    } else if matches!(state.preview, PreviewContentUi::Image {pdf_page_count:Some(_),..}) {
                        self.draw_page_bitmap(&bmp, l+12., box_t+8., r-12., box_b-42.,state.document_pagers[0].borrow().frame());
                        self.document_controls(state,false,l+14.,r-14.,box_b-36.);
                    } else {
                        self.draw_bitmap_fitted(&bmp, l + 18.0, box_t + 10.0, r - 18.0, box_b - 28.0);
                        self.draw_text(&body, &self.font_center, l + 16.0, box_b - 24.0, r - 16.0, box_b - 4.0, text_dim);
                    }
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
                        let sy_eff = sy - state.overscroll_preview.offset_dip;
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
                                                self.fill_rr(hr.left, hr.top, hr.left + hr.width, hr.top + hr.height, 2.0, file_accent(0.38));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.draw_text(&body, &self.font_small_wrap, txt_l, txt_t - sy_eff, txt_r, txt_t - sy_eff + 100000.0, text_main);
                        if self.preview_max_scroll > 0.5 {
                            let track_h = vis_h;
                            let thumb_h = ((vis_h / (vis_h + self.preview_max_scroll)) * track_h).clamp(24.0, track_h);
                            let frac = sy / self.preview_max_scroll;
                            let ty = txt_t + frac * (track_h - thumb_h);
                            self.fill_rr(r - 19.0, ty, r - 15.0, ty + thumb_h, 2.0, crate::appearance::palette().text_secondary.with_alpha(0.45).to_d2d());
                        }
                    } else {
                        self.draw_text(&body, &self.font_small_wrap, txt_l, txt_t, txt_r, txt_b, text_main);
                    }
                }
                self.pop_clip();
                let text_bottom=if matches!(state.displayed_preview(),PreviewContentUi::Media{..}){txt_b}else{box_b};
                self.push_hit(l + 12.0, box_t, r - 12.0, text_bottom, HitTarget::PreviewTextArea);
            }

            self.sheet_return(state,luma_ui::RectF::new(l+16.,box_t+10.,84.,28.));
            // Bottom-Anchored Metadata & Tag Card
            self.inspector_rect = (l, meta_top - 4.0, r, b);
            self.draw_card_ink(state, luma_ui::RectF::new(l, meta_top - 4., r - l, b - meta_top + 4.), 0.);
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
                        self.stroke_rr(tx - 2.0, my + 1.0, tx + 16.0, my + 19.0, 9.0, crate::appearance::palette().text_primary.with_alpha(0.85).to_d2d());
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

                if !row.is_dir && let Some(canvas) = &self.menu_canvas {
                    let [open, pick] = canvas.draw_document_actions(
                        luma_ui::RectF::new(l + 12., my, r - l - 24., 28.),
                        &crate::appearance::palette(),
                        |a| self.btn_hover_t(state, a.x, a.y, a.right(), a.bottom()),
                    );
                    self.push_hit(open.x, open.y, open.right(), open.bottom(), HitTarget::PreviewOpen(row.full_path.clone()));
                    self.push_hit(pick.x, pick.y, pick.right(), pick.bottom(), HitTarget::PreviewOpenWith);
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

        // 把命令树统一映射为库内菜单行与命中目标，展示与执行共用同一份命令来源。
        fn command_menu_model<'a>(
            state: &'a LumaFilesState,
            cm: &crate::menu_model::CommandMenu,
            plain_width: Option<f32>,
            multi_selection: bool,
            show_tags: bool,
        ) -> (luma_ui::file_menu::FileMenu<'a>, Vec<HitTarget>, Vec<HitTarget>) {
            use luma_ui::file_menu::{FileMenu, FileRow};
            use luma_ui::icons::LumaIcon;
            fn static_hint(hint: &str) -> &'static str {
                match hint {
                    "Ctrl+X" => "Ctrl+X",
                    "Ctrl+C" => "Ctrl+C",
                    "Ctrl+V" => "Ctrl+V",
                    "Ctrl+Z" => "Ctrl+Z",
                    "Ctrl+A" => "Ctrl+A",
                    "F2" => "F2",
                    "Del" => "Del",
                    "Shift+Del" => "Shift+Del",
                    "Alt+Enter" => "Alt+Enter",
                    "F5" => "F5",
                    "▸" => "▸",
                    "↑" => "↑",
                    "↓" => "↓",
                    "✓" => "✓",
                    _ => "",
                }
            }
            let mut menu = FileMenu {
                plain_width,
                multi_selection,
                tags_above_items: true,
                fixed_rows: cm.fixed_rows,
                ..Default::default()
            };
            if show_tags {
                menu.tags = FileTag::ALL.iter().map(|tag| {
                    let (r, g, b) = tag.color_rgb();
                    luma_ui::theme::Rgba::new(r, g, b, 1.)
                }).collect();
            }
            let mut actions = Vec::with_capacity(cm.commands.len());
            for command in &cm.commands {
                let target = command.exec.clone();
                let (icon, fallback) = match &target {
                    HitTarget::CtxAction("cut") => (Some(LumaIcon::Cut), ""),
                    HitTarget::CtxAction("copy" | "copy_path") => (Some(LumaIcon::Copy), ""),
                    HitTarget::CtxAction("rename") => (Some(LumaIcon::Rename), ""),
                    HitTarget::CtxAction("delete" | "delete_permanent") => (Some(LumaIcon::Delete), ""),
                    HitTarget::CtxAction("zip" | "unzip_here") => (Some(LumaIcon::Zip), ""),
                    HitTarget::CtxAction("open_new_tab") => (Some(LumaIcon::Plus), ""),
                    HitTarget::CtxAction("open") => (None, "↗"),
                    HitTarget::CtxAction("open_with") => (None, "⌘"),
                    HitTarget::CtxAction("pin_quick" | "set_alias") => (None, "★"),
                    HitTarget::CtxAction("set_wallpaper") => (None, "▣"),
                    HitTarget::CtxAction("properties") => (None, "ⓘ"),
                    HitTarget::CtxAction("sendto") => (None, "➤"),
                    HitTarget::CtxRunShellExt(_) => (None, "◆"),
                    HitTarget::BlankAction("new_menu") => (Some(LumaIcon::Plus), ""),
                    _ => (None, "•"),
                };
                let bitmap = match &target {
                    HitTarget::BlankGroup(i) => state.active_ext_verbs.get(*i).and_then(|e| e.icon_bgra.as_ref()),
                    HitTarget::CtxRunShellExt(cmd) => state.active_ext_verbs.iter()
                        .find(|ext| &ext.command == cmd).and_then(|ext| ext.icon_bgra.as_ref()),
                    _ => None,
                }.or_else(|| {
                    let lower = command.label.to_ascii_lowercase();
                    if matches!(target, HitTarget::CtxAction("run_as_admin") | HitTarget::BlankAction("open_terminal"))
                        || command.label.contains("管理员") || lower.contains("administrator")
                    {
                        crate::shell_ext::cached_menu_icon(true)
                    } else if matches!(target, HitTarget::BlankAction("open_terminal"))
                        || command.label.contains("终端") || lower.contains("terminal") || lower.contains("powershell")
                    {
                        crate::shell_ext::cached_menu_icon(false)
                    } else { None }
                });
                let danger = command.danger
                    || matches!(target, HitTarget::CtxAction("delete_permanent"))
                    || (matches!(target, HitTarget::CtxAction("delete")) && command.label.starts_with("永久删除"));
                menu.rows.push(FileRow {
                    label: command.label.clone(),
                    hint: static_hint(&command.hint),
                    separator: command.separator_before,
                    disabled: !command.enabled,
                    active: command.checked,
                    danger,
                    icon,
                    fallback,
                    bitmap,
                });
                actions.push(target);
            }
            let mut children = Vec::with_capacity(cm.children.len());
            for child in &cm.children {
                menu.children.push(child.label.clone());
                let mark = if !child.hint.is_empty() { child.hint.as_str() } else if child.checked { "✓" } else { "" };
                menu.child_marks.push(static_hint(mark));
                menu.child_separators.push(child.separator_before);
                children.push(child.exec.clone());
            }
            (menu, actions, children)
        }

        pub fn background_menu_model<'a>(
            state: &'a LumaFilesState,
            pane: PaneId,
            submenu: Option<BlankSubmenu>,
        ) -> (luma_ui::file_menu::FileMenu<'a>, Vec<HitTarget>, Vec<HitTarget>) {
            let cm = crate::menu_model::build_background_menu(state, pane, submenu);
            Self::command_menu_model(state, &cm, Some(248.), false, false)
        }

        pub fn file_menu_model<'a>(
            state: &'a LumaFilesState,
            pane: PaneId,
            submenu: Option<FileCtxSubmenu>,
        ) -> (luma_ui::file_menu::FileMenu<'a>, Vec<HitTarget>, Vec<HitTarget>) {
            let cm = crate::menu_model::build_item_menu(state, pane, submenu);
            let p = state.current_tab().pane(pane);
            let sel_cnt = p.selected_paths.len().max(p.primary_selected.is_some() as usize);
            let drives = sel_cnt > 0 && p.selected_paths.iter().all(|s| crate::shell_ext::is_drive_root(s));
            let show_tags = state.ctx_menu_cfg.show_tags_row && !drives;
            Self::command_menu_model(state, &cm, drives.then_some(256.), sel_cnt > 1, show_tags)
        }

        pub fn menu_target(slot: luma_ui::file_menu::FileSlot, actions: &[HitTarget], children: &[HitTarget]) -> HitTarget {
            use luma_ui::file_menu::FileSlot;
            match slot {
                FileSlot::Quick(i) => HitTarget::CtxAction(["cut", "copy", "rename", "delete"][i]),
                FileSlot::Row(i) => actions[i].clone(),
                FileSlot::Tag(i) => HitTarget::CtxSetTag(Some(FileTag::ALL[i])),
                FileSlot::Clear => HitTarget::CtxSetTag(None),
                FileSlot::Child(i) => children[i].clone(),
            }
        }

        pub fn render_floating_ctx_on_dc(
            &mut self, dc_rt: &ID2D1DCRenderTarget, state: &LumaFilesState,
            menu: &luma_ui::file_menu::FileMenu<'_>, layout: &luma_ui::file_menu::FileMenuLayout,
            actions: &[HitTarget], children: &[HitTarget],
            hover: (f32, f32), pressed: Option<(f32, f32)>,
            bars: &luma_ui::file_menu::FileMenuBars,
        ) -> Vec<HitRegion> {
            use windows::core::Interface;
            if self.menu_canvas.is_none() {
                self.menu_canvas = self.target.cast().ok().and_then(|target|
                    luma_ui::LumaCanvas::from_render_target(self._d2d_factory.clone(), self._dw_factory.clone(), target).ok());
            }
            let palette = crate::appearance::palette();
            let Some(canvas) = self.menu_canvas.as_ref().and_then(|base|
                base.file_overlay(dc_rt.cast().ok()?, &palette, hover, !state.closing_ctx_menu)) else {
                return Vec::new();
            };
            canvas.draw_file_menu_with_bars(menu, layout, bars, &palette, hover, pressed, |r, inside|
                state.hover_t(Self::rect_hover_key(r.x, r.y, r.right(), r.bottom()), inside));
            layout.hits().map(|(slot, r)| {
                let target = Self::menu_target(slot, actions, children);
                HitRegion { rect: D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }, target }
            }).collect()
        }

        pub fn floating_model(state: &LumaFilesState)
            -> (luma_ui::file_menu::FileMenu<'_>, Vec<HitTarget>, Vec<HitTarget>)
        {
            use luma_ui::file_menu::{FileMenu, FileRow};
            use luma_ui::icons::LumaIcon;
            if let ActivePopup::BlankContextMenu { pane, submenu, .. } = &state.active_popup {
                return Self::background_menu_model(state, *pane, *submenu);
            }
            let new_items = [("文件夹", "folder"), ("文本文档 (.txt)", "txt"), ("Markdown 文档 (.md)", "md"),
                ("JSON 文件 (.json)", "json"), ("快捷方式 (.url)", "url"), ("ZIP 压缩包 (.zip)", "zip")];
            let mut menu = FileMenu::default();
            let mut children = Vec::new();
            let (width, rows) = match &state.active_popup {
                ActivePopup::ContextMenu { pane, submenu, .. } => return Self::file_menu_model(state, *pane, *submenu),
                ActivePopup::TabContextMenu { tab_idx, .. } => {
                    let tab_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = vec![
                        ("复制标签页".into(), "", false, true, false, HitTarget::CtxAction("tab_dup")),
                        ("在新窗口中打开".into(), "", false, true, false, HitTarget::CtxAction("tab_new_win")),
                        ("关闭标签页".into(), "Ctrl+W", true, true, false, HitTarget::CtxAction("tab_close")),
                        ("关闭其他标签页".into(), "", false, state.tabs.len() > 1, false, HitTarget::CtxAction("tab_close_others")),
                        ("关闭右侧标签页".into(), "", false, *tab_idx + 1 < state.tabs.len(), false, HitTarget::CtxAction("tab_close_right")),
                    ];
                    (232., tab_items)
                }
                ActivePopup::ColumnMenu { .. } => {
                    let mut rows: Vec<_> = [
                        (state.visible_cols.modified, "修改日期", "modified"),
                        (state.visible_cols.created, "创建时间", "created"),
                        (state.visible_cols.file_type, "类型", "file_type"),
                        (state.visible_cols.extension, "扩展名", "extension"),
                        (state.visible_cols.size, "大小", "size"),
                        (state.visible_cols.tag, "标记", "tag"),
                    ].into_iter().map(|(checked, label, key)|
                        (label.to_string(), "", false, true, checked, HitTarget::ColToggle(key))).collect();
                    let more = if state.extra_columns.is_empty() { "更多列…".to_string() }
                        else { format!("更多列… (已选 {})", state.extra_columns.len()) };
                    rows.push((more, "", true, true, false, HitTarget::OpenColumnChooser));
                    rows.push(("重置默认列宽".into(), "", false, true, false, HitTarget::ResetColWidths));
                    (214., rows)
                }
                ActivePopup::EditContextMenu { .. } => {
                    let rows = [("剪切", "Ctrl+X", "cut"), ("复制", "Ctrl+C", "copy"),
                        ("粘贴", "Ctrl+V", "paste"), ("删除", "", "delete"), ("全选", "Ctrl+A", "select_all")]
                        .into_iter().map(|(label, hint, key)|
                            (label.to_string(), hint, false, true, false, HitTarget::EditCtxAction(key))).collect();
                    (192., rows)
                }
                ActivePopup::BlankContextMenu { submenu, pane, .. } => {
                    let submenu = *submenu;
                    let current = &state.current_tab().pane(*pane).current_path;
                    let computer = current.eq_ignore_ascii_case("shell:ThisPc");
                    let recycle = current.eq_ignore_ascii_case("shell:RecycleBinFolder");
                    let archive = crate::state::is_archive_virtual_path(current);
                    let shell_root = current.starts_with("shell:");
                    let drive_root = crate::shell_ext::is_drive_root(current);
                    let has_clip = !state.clipboard_paths.is_empty() || state.system_clipboard_has_files;
                    let mut menu_items: Vec<(String, &'static str, bool, bool, bool, HitTarget)> = vec![
                        ("查看".into(), "▸", false, true, submenu == Some(BlankSubmenu::View), HitTarget::BlankAction("view")),
                        ("排序方式".into(), "▸", false, true, submenu == Some(BlankSubmenu::Sort), HitTarget::BlankAction("sort")),
                        ("分组依据".into(), "▸", false, true, submenu == Some(BlankSubmenu::GroupBy), HitTarget::BlankAction("group_by")),
                        ("刷新".into(), "F5", false, true, false, HitTarget::BlankAction("refresh")),
                    ];
                    if computer {
                        menu_items.push(("粘贴".into(), "Ctrl+V", true, false, false, HitTarget::BlankAction("paste")));
                        if let Some(label) = &state.last_undo_label {
                            menu_items.push((format!("撤销 {label}"), "Ctrl+Z", false, true, false, HitTarget::BlankAction("undo")));
                        }
                        menu_items.push(("添加一个网络位置".into(), "", true, true, false, HitTarget::BlankAction("add_network")));
                        menu_items.push(("属性".into(), "Alt+Enter", true, true, false, HitTarget::BlankAction("computer_properties")));
                    } else if recycle {
                        // 回收站空白只保留视图与刷新，不提供新建、写入或终端动作。
                    } else if archive || shell_root {
                        // 归档与虚拟根没有真实目录句柄，只提供视图与只读选择动作。
                        menu_items.push(("全选".into(), "Ctrl+A", true, true, false, HitTarget::BlankAction("select_all")));
                    } else {
                        if !drive_root {
                            menu_items.push(("新建".into(), "▸", true, true, submenu == Some(BlankSubmenu::New), HitTarget::BlankAction("new_menu")));
                        }
                        menu_items.push(("粘贴".into(), "Ctrl+V", false, has_clip, false, HitTarget::BlankAction("paste")));
                        menu_items.push(("粘贴快捷方式".into(), "", false, has_clip, false, HitTarget::BlankAction("paste_shortcut")));
                        menu_items.push(("在终端中打开".into(), "", false, true, false, HitTarget::BlankAction("open_terminal")));
                        menu_items.push(("全选".into(), "Ctrl+A", true, true, false, HitTarget::BlankAction("select_all")));
                        menu_items.push(("反选".into(), "", false, true, false, HitTarget::BlankAction("invert_sel")));
                        menu_items.push(("属性".into(), "Alt+Enter", true, true, false, HitTarget::BlankAction("properties")));
                    }

                    let keys: Vec<_> = menu_items.iter().map(|row| {
                        let HitTarget::BlankAction(key) = row.5 else { unreachable!() };
                        (key, row.2)
                    }).collect();
                    let menu_items: Vec<_> = state.arranged_menu(&keys).0
                        .into_iter().map(|(ext, i, sep)| {
                            if ext {
                                let item = &state.active_ext_verbs[i];
                                if item.sub_items.is_empty() {
                                    (item.label.clone(), "", sep, true, false, HitTarget::CtxRunShellExt(item.command.clone()))
                                } else {
                                    (item.label.clone(), "▸", sep, true, submenu == Some(BlankSubmenu::Extension(i)), HitTarget::BlankGroup(i))
                                }
                            } else {
                                let mut row = menu_items[i].clone();
                                row.2 = sep;
                                row
                            }
                        }).collect();
                    if let Some(sub) = submenu {
                        let child_rows: Vec<(&str, &'static str, bool, HitTarget)> = match sub {
                            BlankSubmenu::View => ViewStyle::ALL.into_iter().map(|v|
                                (v.label(), if state.active_view() == v { "✓" } else { "" }, false, HitTarget::ViewPick(v))).collect(),
                            BlankSubmenu::Sort => [(SortField::Name, "名称"), (SortField::Modified, "修改日期"),
                                (SortField::FileType, "类型"), (SortField::Size, "大小"), (SortField::Tag, "标记")]
                                .into_iter().map(|(sf, label)| {
                                    let hint = if state.sort_field != sf { "" } else if state.sort_asc { "↑" } else { "↓" };
                                    (label, hint, false, HitTarget::SortPick(sf))
                                }).collect(),
                            BlankSubmenu::GroupBy => GroupByField::ALL.into_iter().map(|g|
                                (g.label(), if state.group_by == g { "✓" } else { "" }, false, HitTarget::GroupByPick(g))).collect(),
                            BlankSubmenu::New => new_items.into_iter().map(|(label,kind)|
                                (label, "", false, HitTarget::NewItem(kind))).collect(),
                            BlankSubmenu::Extension(index) => state.active_ext_verbs.get(index).into_iter()
                                .flat_map(|e| &e.sub_items)
                                .map(|sub| (crate::shell_ext::display_label(&sub.label), "", sub.separator_before,
                                    HitTarget::CtxRunShellExt(sub.command.clone()))).collect(),
                        };
                        for (label, mark, separator, action) in child_rows {
                            menu.children.push(label.to_owned());
                            menu.child_marks.push(mark);
                            menu.child_separators.push(separator);
                            children.push(action);
                        }
                    }
                    (248., menu_items)
                }
                ActivePopup::RightDragMenu { default, allow_move, .. } => {
                    let hint = |effect: crate::state::DragEffect| {
                        if *default == effect { "默认" } else { "" }
                    };
                    let rows = vec![
                        ("复制到此处".to_string(), hint(crate::state::DragEffect::Copy), false, true,
                            *default == crate::state::DragEffect::Copy, HitTarget::RightDragAction("copy")),
                        ("移动到此处".to_string(), hint(crate::state::DragEffect::Move), false, *allow_move,
                            *default == crate::state::DragEffect::Move, HitTarget::RightDragAction("move")),
                        ("在当前位置创建快捷方式".to_string(), hint(crate::state::DragEffect::Link), false, true,
                            *default == crate::state::DragEffect::Link, HitTarget::RightDragAction("link")),
                        ("取消".to_string(), "", true, true, false, HitTarget::RightDragAction("cancel")),
                    ];
                    (300., rows)
                }
                ActivePopup::NewMenu { .. } => (218., new_items.into_iter().map(|(label, kind)|
                    (label.to_string(), "", false, true, false, HitTarget::NewItem(kind))).collect()),
                ActivePopup::SidebarContextMenu { path, label, .. } => {
                    let is_this_pc = path.eq_ignore_ascii_case("shell:ThisPc");
                    let is_recycle = path.eq_ignore_ascii_case("shell:RecycleBinFolder");
                    let is_network = path.eq_ignore_ascii_case("shell:NetworkPlacesFolder");
                    let mut items: Vec<(String, &'static str)> = vec![
                        (format!("打开 {label}"), "open"),
                    ];
                    if std::path::Path::new(path).is_absolute() {
                        let label=if !state.is_pinned(path) {"固定到快速访问"} else if state.quick.config.file(path) {"取消收藏"} else {"取消固定"};
                        items.push((label.into(),"pin_quick"));
                        if state.is_pinned(path){items.push(("移到顶部".into(),"quick_top"));}
                    }
                    if !is_recycle && !is_network && !state.quick.config.file(path) {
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

                    let rows: Vec<_> = items.into_iter().map(|(label, act)|
                        (label, "", false, true, false, HitTarget::SidebarCtxAction(act))).collect();
                    (238., rows)
                }
                _ => return (menu, Vec::new(), children),
            };
            menu.plain_width = Some(width);
            let mut actions = Vec::with_capacity(rows.len());
            for (label, hint, separator, enabled, selected, target) in rows {
                let bitmap = match &target {
                    HitTarget::BlankGroup(i) => state.active_ext_verbs.get(*i).and_then(|e| e.icon_bgra.as_ref()),
                    HitTarget::CtxRunShellExt(cmd) => state.active_ext_verbs.iter()
                        .find(|e| &e.command == cmd).and_then(|e| e.icon_bgra.as_ref()),
                    HitTarget::BlankAction("open_terminal") => crate::shell_ext::cached_menu_icon(false),
                    _ => None,
                };
                let icon = match &target {
                    HitTarget::EditCtxAction("cut") => Some(LumaIcon::Cut),
                    HitTarget::EditCtxAction("copy") | HitTarget::SidebarCtxAction("copy_path") => Some(LumaIcon::Copy),
                    HitTarget::EditCtxAction("delete") => Some(LumaIcon::Delete),
                    HitTarget::BlankAction("new_menu") | HitTarget::SidebarCtxAction("open_new_tab") => Some(LumaIcon::Plus),
                    _ => None,
                };
                let checked = matches!(target, HitTarget::ColToggle(_)) && selected;
                menu.rows.push(FileRow { label, hint, separator, disabled: !enabled, active: selected && !checked,
                    icon, fallback: if checked { "✓" } else { "" }, bitmap, ..Default::default() });
                actions.push(target);
            }
            (menu, actions, children)
        }

        fn draw_unified_menu(
            &mut self,
            state: &LumaFilesState,
            anchor: (f32, f32),
            width: f32,
            items: &[(String, &'static str, bool, bool, bool, HitTarget)],
            parent: Option<f32>,
        ) -> (luma_ui::RectF, Option<f32>) {
            use windows::core::Interface;
            let mut rows = Vec::new();
            let mut actions = Vec::new();
            let mut active = None;
            for (i, (label, hint, sep, enabled, selected, target)) in items.iter().enumerate() {
                if *sep {
                    rows.push(luma_ui::LumaMenuItem::separator());
                    actions.push(None);
                }
                if *selected { active = Some(rows.len()); }
                rows.push(luma_ui::LumaMenuItem::action_owned(i.to_string(), label.clone(), *hint)
                    .with_disabled(!enabled));
                actions.push(Some(target));
            }
            let size = unsafe { self.target.GetSize() };
            let reduced = shell_core::anim::effective_motion_level().min(state.motion_level as u8) == 0;
            let progress = if parent.is_some() { state.submenu_anim.progress.value } else { state.ctx_menu_anim.progress.value };
            let menu = &mut self.embedded_menus[usize::from(parent.is_some())];
            let (panel, sub_y, hits) = menu.bind_toolbar_right(luma_ui::RectF::new(0., 32., size.width, (size.height - 32.).max(0.)),
                anchor, width, parent, rows, active, state.hover_pos, state.pressed_pos, progress, reduced);
            if self.menu_canvas.is_none() {
                self.menu_canvas = self.target.cast().ok().and_then(|rt|
                    luma_ui::LumaCanvas::from_render_target(self._d2d_factory.clone(), self._dw_factory.clone(), rt).ok());
            }
            if let Some(canvas) = self.menu_canvas.as_mut() {
                let interactive = !state.closing_ctx_menu && (parent.is_none() || state.submenu_anim.opening);
                canvas.set_file_reveal(state.hover_pos, interactive);
                canvas.draw_embedded_menu(menu, &crate::appearance::palette(), interactive);
                if interactive {
                    if parent.is_some() { self.submenu_hit_start = Some(self.hits.len()); }
                    for (idx, rect) in hits {
                        if let Some(action) = actions[idx] {
                            self.hits.push(HitRegion { rect: rect.to_d2d(), target: action.clone() });
                        }
                    }
                }
            }
            (panel, sub_y)
        }

        fn render_popups(&mut self, state: &LumaFilesState, width: f32, height: f32) {
            let panel = crate::appearance::palette().card_bg.with_alpha(0.98).to_d2d();
            let border = crate::appearance::palette().text_primary.with_alpha(0.15).to_d2d();
            let text_main = crate::appearance::palette().text_primary.with_alpha(1.0).to_d2d();
            let text_dim = crate::appearance::palette().text_secondary.with_alpha(1.0).to_d2d();
            let accent = file_accent(1.0);

            match &state.active_popup {
                ActivePopup::None | ActivePopup::RightDragMenu { .. } => {}
                ActivePopup::ViewMenu => {
                    let mw = 204.0;
                    let mh = 376.0;
                    let mx = (width - mw - 140.0).max(12.0);
                    let my = 114.0;
                    let p = state.ctx_menu_anim.progress.value.clamp(0.0, 1.0);
                    let anim_s = 0.88 + 0.12 * p;
                    let anim_a = p;
                    if anim_a > 0.01 {
                        let piv_x = mx + mw;
                        let piv_y = my;
                        let slide_y = (1.0 - anim_a) * -6.0;
                        let mut prev_xf = Default::default();
                        unsafe {
                            self.target.GetTransform(&mut prev_xf);
                            let mut anim_xf = prev_xf;
                            anim_xf.M11 = anim_s;
                            anim_xf.M12 = 0.0;
                            anim_xf.M21 = 0.0;
                            anim_xf.M22 = anim_s;
                            anim_xf.M31 = piv_x * (1.0 - anim_s);
                            anim_xf.M32 = piv_y * (1.0 - anim_s) + slide_y;
                            self.target.SetTransform(&anim_xf);
                        }
                        let panel_a = D2D1_COLOR_F { a: panel.a * anim_a, ..panel };
                        let border_a = D2D1_COLOR_F { a: border.a * anim_a, ..border };
                        let text_a = D2D1_COLOR_F { a: text_main.a * anim_a, ..text_main };
                        self.fill_rr(mx + 1.0, my + 4.0, mx + mw + 1.0, my + mh + 5.0, 11.0, rgba(0.0, 0.0, 0.0, 0.28 * anim_a));
                        self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel_a);
                        self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border_a);
                        let mut y = my + 8.0;
                        for v in ViewStyle::ALL {
                            let dy = if !state.closing_ctx_menu { self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true) } else { 0.0 };
                            let mark = if state.active_view() == v { "● " } else { "   " };
                            self.draw_text(&format!("{mark}{}", v.label()), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_a);
                            if !state.closing_ctx_menu {
                                self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::ViewPick(v));
                            }
                            y += 24.0;
                        }
                        self.draw_line(mx + 10.0, y + 4.0, mx + mw - 10.0, y + 4.0, border_a);
                        y += 10.0;
                        for (checked, lbl, tgt) in [
                            (state.show_nav_pane, "导航窗格", HitTarget::ToggleNavPane),
                            (state.compact_rows, "紧凑视图", HitTarget::ToggleCompact),
                            (state.show_checkboxes, "项目复选框", HitTarget::ToggleCheckboxes),
                            (state.show_extensions, "文件扩展名", HitTarget::ToggleExtensions),
                            (state.show_hidden, "隐藏的项目", HitTarget::ToggleHidden),
                        ] {
                            let dy = if !state.closing_ctx_menu { self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true) } else { 0.0 };
                            let mark = if checked { "✓ " } else { "   " };
                            self.draw_text(&format!("{mark}{lbl}"), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_a);
                            if !state.closing_ctx_menu {
                                self.push_hit(mx, y, mx + mw, y + 24.0, tgt);
                            }
                            y += 26.0;
                        }
                        unsafe { self.target.SetTransform(&prev_xf); }
                    }
                }
                ActivePopup::SortMenu => {
                    let mw = 188.0;
                    let mh = 374.0;
                    let mx = 420.0f32.min(width - mw - 12.0).max(12.0);
                    let my = 114.0;
                    let p = state.ctx_menu_anim.progress.value.clamp(0.0, 1.0);
                    let anim_s = 0.88 + 0.12 * p;
                    let anim_a = p;
                    if anim_a > 0.01 {
                        let piv_x = mx;
                        let piv_y = my;
                        let slide_y = (1.0 - anim_a) * -6.0;
                        let mut prev_xf = Default::default();
                        unsafe {
                            self.target.GetTransform(&mut prev_xf);
                            let mut anim_xf = prev_xf;
                            anim_xf.M11 = anim_s;
                            anim_xf.M12 = 0.0;
                            anim_xf.M21 = 0.0;
                            anim_xf.M22 = anim_s;
                            anim_xf.M31 = piv_x * (1.0 - anim_s);
                            anim_xf.M32 = piv_y * (1.0 - anim_s) + slide_y;
                            self.target.SetTransform(&anim_xf);
                        }
                        let panel_a = D2D1_COLOR_F { a: panel.a * anim_a, ..panel };
                        let border_a = D2D1_COLOR_F { a: border.a * anim_a, ..border };
                        let text_a = D2D1_COLOR_F { a: text_main.a * anim_a, ..text_main };
                        let dim_a = D2D1_COLOR_F { a: text_dim.a * anim_a, ..text_dim };
                        self.fill_rr(mx + 1.0, my + 4.0, mx + mw + 1.0, my + mh + 5.0, 11.0, rgba(0.0, 0.0, 0.0, 0.28 * anim_a));
                        self.fill_rr(mx, my, mx + mw, my + mh, 10.0, panel_a);
                        self.stroke_rr(mx, my, mx + mw, my + mh, 10.0, border_a);
                        let mut y = my + 8.0;
                        for f in [SortField::Name, SortField::Modified, SortField::FileType, SortField::Size, SortField::Tag] {
                            let dy = if !state.closing_ctx_menu { self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true) } else { 0.0 };
                            let mark = if state.sort_field == f { "● " } else { "   " };
                            self.draw_text(&format!("{mark}{}", f.label()), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_a);
                            if !state.closing_ctx_menu {
                                self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::SortPick(f));
                            }
                            y += 24.0;
                        }
                        self.draw_line(mx + 10.0, y + 4.0, mx + mw - 10.0, y + 4.0, border_a);
                        y += 10.0;
                        let dy_asc = if !state.closing_ctx_menu { self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true) } else { 0.0 };
                        self.draw_text(if state.sort_asc { "● 递增" } else { "   递增" }, &self.font_ui, mx + 12.0, y + dy_asc, mx + mw - 12.0, y + 24.0 + dy_asc, text_a);
                        if !state.closing_ctx_menu {
                            self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::SortDir(true));
                        }
                        y += 24.0;
                        let dy_desc = if !state.closing_ctx_menu { self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true) } else { 0.0 };
                        self.draw_text(if !state.sort_asc { "● 递减" } else { "   递减" }, &self.font_ui, mx + 12.0, y + dy_desc, mx + mw - 12.0, y + 24.0 + dy_desc, text_a);
                        if !state.closing_ctx_menu {
                            self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::SortDir(false));
                        }
                        y += 26.0;
                        self.draw_line(mx + 10.0, y + 2.0, mx + mw - 10.0, y + 2.0, border_a);
                        y += 8.0;
                        self.draw_text("分组依据", &self.font_small, mx + 12.0, y, mx + mw - 12.0, y + 20.0, dim_a);
                        y += 20.0;
                        for g in GroupByField::ALL {
                            let dy = if !state.closing_ctx_menu { self.draw_popup_row_bg(state, mx, y, mx + mw, y + 24.0, true) } else { 0.0 };
                            let mark = if state.group_by == g { "● " } else { "   " };
                            self.draw_text(&format!("{mark}{}", g.label()), &self.font_ui, mx + 12.0, y + dy, mx + mw - 12.0, y + 24.0 + dy, text_a);
                            if !state.closing_ctx_menu {
                                self.push_hit(mx, y, mx + mw, y + 24.0, HitTarget::GroupByPick(g));
                            }
                            y += 24.0;
                        }
                        unsafe { self.target.SetTransform(&prev_xf); }
                    }
                }
                ActivePopup::MoreMenu => {
                    let undo = state.last_undo_label.as_ref().map(|label| format!("撤销：{label}"))
                        .unwrap_or_else(|| "撤销（暂无可撤销操作）".into());
                    let mut items = vec![
                        ("文件夹选项…".into(), "luma_settings", false, true),
                        ("Luma 搜索索引…".into(), "index_options", false, true),
                        ("预览窗格".into(), "preview_pane", true, true),
                        ("详细信息窗格".into(), "details_pane", false, true),
                        (undo, "undo", false, state.last_undo_label.is_some()),
                        (state.last_redo_label.as_ref().map(|label| format!("重做：{label}")).unwrap_or_else(|| "重做".into()), "redo", false, state.last_redo_label.is_some()),
                        ("检查 ZIP 编辑…".into(), "zip_check", false, true),
                        ("打开 ZIP 编辑副本".into(), "zip_copies", false, true),
                        ("最近操作记录…".into(), "transfer_reports", false, state.transfer_history.available()),
                        ("替换备份与恢复…".into(), "review_replacements", false, true),
                        ("跨卷移动备份管理…".into(), "cross_vol_backups", false, true),
                        ("连接到媒体服务器".into(), "media_server", true, true),
                        ("手机与相机".into(),"devices",true,true),
                        ("添加一个网络位置".into(), "add_network", false, true),
                        ("映射网络驱动器".into(), "map_drive", false, true),
                        ("断开网络驱动器的连接".into(), "disconnect_drive", false, true),
                        ("属性".into(), "properties", true, true),
                    ];
                    let pane=state.current_tab().active();
                    if let Some(index)=crate::state::gallery_page(&pane.current_path) {
                        let current=crate::state::gallery_month(&pane.current_path);
                        if current.is_some(){items.insert(0,("显示所有月份".into(),"gallery_all",false,true));}
                        let months=&pane.gallery.months;
                        if let Some(m)=months.iter().rev().copied().find(|m|current.is_some_and(|c|*m>c)){
                            items.insert(0,(format!("下一月 · {} 年 {} 月",m/100,m%100),"gallery_newer",false,true));
                        }
                        if let Some(m)=months.iter().copied().find(|m|current.is_none_or(|c|*m<c)){
                            let title=if current.is_none(){"按月浏览"}else{"上一月"};
                            items.insert(0,(format!("{title} · {} 年 {} 月",m/100,m%100),"gallery_older",false,true));
                        }
                        items.insert(0,("下一页 · 更早的照片".into(),"gallery_next",false,pane.gallery_more));
                        items.insert(0,(format!("上一页 · 当前第 {} 页",index+1),"gallery_prev",false,index>0));
                    }
                    if pane.current_path.eq_ignore_ascii_case("shell:Home") && !state.quick.config.hidden_recent.is_empty() {
                        items.insert(0,("恢复隐藏的最近记录".into(),"recent_reset",false,true));
                    }
                    let items:Vec<_>=items.into_iter().map(|(label, action, sep, enabled)| (label, match action { "transfer_reports" => "Ctrl+Shift+J", "preview_pane" => "Alt+P", "details_pane" => "Alt+Shift+P", "redo" => "Ctrl+Y", "undo" => "Ctrl+Z", _ => "" }, sep, enabled, false, HitTarget::MoreAction(action))).collect();
                    self.draw_unified_menu(state, (width - 10., 114.), 264., &items, None);
                }
                ActivePopup::TabContextMenu { .. } | ActivePopup::ColumnMenu { .. } => {}
                ActivePopup::ColumnChooserModal => {
                    let bounds = luma_ui::RectF::new(0.,0.,width,height);
                    self.col_chooser_height = luma_ui::column_chooser::viewport(bounds).1.h;
                    let focused = state.input_focus == InputFocus::ColumnChooserSearch;
                    let mut search = luma_ui::TextFieldState::default();
                    search.text = state.col_chooser_search.text.clone();
                    search.anchor = state.col_chooser_search.anchor;
                    search.caret = state.col_chooser_search.caret;
                    search.focused = focused;
                    search.focus_spring.value = if focused { 1. } else { 0. };
                    if let Some(canvas) = &self.menu_canvas {
                        let (hits, max) = canvas.draw_column_chooser(bounds, &state.col_chooser, &search,
                            state.col_chooser_scroll_y, state.overscroll_col_chooser.offset_dip,
                            &crate::appearance::palette(), |r|
                                state.hover_t(Self::rect_hover_key(r.x,r.y,r.right(),r.bottom()),
                                    r.contains(state.hover_pos.0,state.hover_pos.1)));
                        self.col_chooser_max_scroll = max;
                        for (r, command) in hits {
                            self.push_hit(r.x,r.y,r.right(),r.bottom(),HitTarget::ColumnCommand(command));
                        }
                    }
                }
                ActivePopup::EditContextMenu { .. } | ActivePopup::BlankContextMenu { .. }
                | ActivePopup::NewMenu { .. } | ActivePopup::SidebarContextMenu { .. }
                | ActivePopup::ContextMenu { .. } => {}
                ActivePopup::OpenWithModal => {
                    if let (Some(m), Some(canvas)) = (&state.open_with, &self.menu_canvas) {
                        use luma_ui::open_with::Action;
                        let rows: Vec<_> = m.candidates.iter().map(|ch| ch.view()).collect();
                        let progress = if state.modal_anim.active && shell_core::anim::effective_motion_level().min(state.motion_level as u8) > 0 {
                            state.modal_anim.progress.value
                        } else { 1. };
                        let hits = canvas.draw_open_with(
                            luma_ui::RectF::new(0., 0., width, height), &m.chooser, &m.file_name, &m.extension,
                            &rows, m.stale_token, progress, &crate::appearance::palette(),
                            |r| {
                                let (hover, down) = self.modal_btn_state(state, r.x, r.y, r.right(), r.bottom());
                                (state.hover_t(Self::rect_hover_key(r.x, r.y, r.right(), r.bottom()), hover), down)
                            });
                        if m.chooser.searching()
                            && let Some((r, _)) = hits.iter().find(|(_, a)| *a == Action::Search)
                        {
                            self.active_caret_pos = (r.x + 34. + canvas.measure_text_x(&m.chooser.search.text,
                                m.chooser.search.caret), r.y + r.h * 0.5);
                        }
                        for (r, action) in hits {
                            let hit = if action == Action::Body { HitTarget::ModalBody } else { HitTarget::OpenWith(action) };
                            self.push_hit(r.x, r.y, r.right(), r.bottom(), hit);
                        }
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
                    let ql_animating = (state.modal_anim.active || state.closing_quicklook) && ql_ml > 0;
                    let msc = if ql_animating {
                        (0.60 + 0.40 * t_ql).clamp(0.60, 1.0)
                    } else {
                        1.0
                    };
                    let ql_alpha = if ql_animating {
                        ma.clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    if !state.closing_quicklook {
                        self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                    }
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
                    if !state.closing_quicklook {
                        self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                    }
                    self.stroke_rr(mx, my, mx + mw, my + mh, 14.0, border);
                    let title = if mw < 470. { "速览" } else if state.quick_look_hold_mode {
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
                    let qcol = if ql_ch || ql_cp { crate::appearance::palette().text_primary.with_alpha(1.0).to_d2d() } else { text_dim };
                    self.draw_line_w(qcx - 5.0, qcy - 5.0, qcx + 5.0, qcy + 5.0, 1.1, qcol);
                    self.draw_line_w(qcx + 5.0, qcy - 5.0, qcx - 5.0, qcy + 5.0, 1.1, qcol);
                    if !state.closing_quicklook {
                        self.push_hit(mx + mw - 46.0, my, mx + mw, my + 32.0, HitTarget::QuickLookClose);
                    }

                    let ql_body = match state.displayed_preview() {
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
                        PreviewContentUi::Text { text, .. } => {
                            let text: String = text.chars().take(2400).collect();
                            if let Some(source) = state.document_source() { format!("{source}\n{text}") } else { text }
                        }
                        PreviewContentUi::Table { sheet, .. } => sheet.clone(),
                        PreviewContentUi::Archive { entries, total_entries } => {
                            format!("压缩包 ({total_entries} 项)\n{}", entries.iter().take(24).cloned().collect::<Vec<_>>().join("\n"))
                        }
                        PreviewContentUi::Image { width, height, pdf_page, pdf_page_count, .. } => {
                            if let Some(source) = state.document_source() {
                                format!("{source}  ·  {width} × {height}")
                            } else if let Some(total) = pdf_page_count {
                                format!("第 {}/{} 页 ({width}×{height})", u32::from(*pdf_page) + 1, total)
                            } else {
                                format!("图像 ({width}×{height})")
                            }
                        }
                        PreviewContentUi::Unavailable(msg) => msg.clone(),
                        _ => "当前项目暂无扩展预览。".to_string(),
                    };
                    if let Some(max)=self.draw_sheet(state,luma_ui::RectF::new(mx+20.,my+44.,mw-40.,mh-60.),true){
                        self.quick_look_max_scroll=max;
                    } else if let PreviewContentUi::Image { width: iw, height: ih, png_bytes, .. } = state.displayed_preview() {
                        if let Some(bmp) = self.ensure_preview_bitmap(png_bytes, *iw, *ih) {
                            let area=luma_ui::RectF::new(mx+20.,my+48.,(mw-40.).max(1.),(mh-104.).max(1.));
                            let mut view=state.page_view.borrow_mut();
                            let sz=unsafe{bmp.GetSize()};
                            view.configure(area,(sz.width,sz.height));
                            let page=view.rect();
                            let (dx,opacity)=state.document_pagers[1].borrow().frame();
                            let dst=rect_f(page.x+dx,page.y,page.x+page.w+dx,page.y+page.h);
                            self.push_clip(area.x,area.y,area.x+area.w,area.y+area.h);
                            unsafe{self.target.DrawBitmap(&bmp,Some(&dst),opacity,D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,None);}
                            self.pop_clip();
                            if let Some(c)=self.menu_canvas.as_ref(){
                                let left=mx+if mw<470.{60.}else{206.};
                                let mouse=if ql_animating{(-1.,-1.)}else{state.hover_pos};
                                view.toolbar(c,&crate::appearance::palette(),luma_ui::RectF::new(left,my+9.,mx+mw-54.-left,28.),mouse);
                            }
                            if !matches!(state.preview, PreviewContentUi::Image {pdf_page_count:Some(_),..}) {
                                self.draw_text(&ql_body, &self.font_center, mx + 100.0, my + mh - 36.0, mx + mw - 100.0, my + mh - 10.0, text_dim);
                            }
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
                                let sy_eff = sy - state.overscroll_quick_look.offset_dip;
                                self.draw_text(&ql_body, &self.font_small_wrap, ql_l, ql_t - sy_eff, ql_r, ql_t - sy_eff + 100000.0, text_main);
                                if self.quick_look_max_scroll > 0.5 {
                                    let thumb_h = ((ql_h / (ql_h + self.quick_look_max_scroll)) * ql_h).clamp(28.0, ql_h);
                                    let frac = sy / self.quick_look_max_scroll;
                                    let ty = ql_t + frac * (ql_h - thumb_h);
                                    self.fill_rr(mx + mw - 18.0, ty, mx + mw - 14.0, ty + thumb_h, 2.0, crate::appearance::palette().text_secondary.with_alpha(0.45).to_d2d());
                                }
                            } else {
                                self.draw_text(&ql_body, &self.font_small_wrap, ql_l, ql_t, ql_r, ql_b, text_main);
                            }
                        }
                        self.pop_clip();
                    }

                    self.sheet_return(state,luma_ui::RectF::new(mx+20.,my+46.,84.,28.));
                    self.document_controls(state,true, mx + 20., mx + mw - 20., my + mh - 40.);
                    if _ql_layer_guard.is_some() {
                        unsafe { self.target.PopLayer(); }
                    }
                    if ql_xform {
                        unsafe { self.target.SetTransform(&saved_ql_mat); }
                    }
                }
                ActivePopup::SettingsModal => {
                    let mw = 646.0f32.min((width - 36.0).max(360.0));
                    let mh = 662.0f32.min((height - 36.0).max(320.0));
                    let mx = (width - mw) * 0.5;
                    let my = (height - mh) * 0.5;
                    self.push_hit(0.0, 0.0, width, height, HitTarget::ModalBackdrop);
                    self.fill_rr(0.0, 0.0, width, height, 0.0, rgba(0.0, 0.0, 0.0, 0.54));
                    self.fill_rr(mx, my, mx + mw, my + mh, 14.0, panel);
                    self.push_hit(mx, my, mx + mw, my + mh, HitTarget::ModalBody);
                    self.stroke_rr(mx, my, mx + mw, my + mh, 14.0, border);
                    self.draw_text("文件夹选项", &self.font_ui_bold, mx + 18.0, my + 12.0, mx + mw - 44.0, my + 38.0, text_main);
                    self.draw_text("✕", &self.font_center, mx + mw - 38.0, my + 10.0, mx + mw - 10.0, my + 38.0, text_dim);
                    self.push_hit(mx + mw - 38.0, my + 10.0, mx + mw - 10.0, my + 38.0, HitTarget::SettingsClose);

                    // 文件管理器内部设置
                    let stabs = [
                        (SettingsTab::General, "常规"),
                        (SettingsTab::View, "查看"),
                        (SettingsTab::Index, "搜索索引"),
                        (SettingsTab::ContextMenu, "右键菜单"),
                    ];
                    let tby = my + 42.0;
                    if let Some(canvas)=&self.menu_canvas {
                        let tabs=canvas.draw_segmented_control(luma_ui::RectF::new(mx+16.,tby,mw-32.,30.),6.,
                            &stabs.map(|(_,label)|label),state.settings_tab as usize,&state.settings_indicator,&crate::appearance::palette(),1.);
                        for ((tab,_),rect) in stabs.into_iter().zip(tabs) {
                            self.push_hit(rect.x,rect.y,rect.right(),rect.bottom(),HitTarget::SettingsPickTab(tab));
                        }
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
                    let template = state.local_template(state.current_tab().active());
                    use luma_ui::{LumaIcon as Icon,preference_group::{Item::*,PreferenceGroup}};
                    let mut options=Vec::new();
                    if state.settings_tab==SettingsTab::General {
                        let startup=if state.startup==0 && !state.restore_tabs {3}else{state.startup};
                        options.extend([
                            Section(Icon::Folder,"启动与浏览".into(),"在所有 Luma 文件窗口中生效，启动位置在下次打开时生效".into()),
                            Choices("启动时打开",["恢复上次标签","此电脑","主页","用户目录"].into_iter().enumerate()
                                .map(|(i,label)|(label,startup==i as u8,HitTarget::SettingsStartup(i as u8))).collect()),
                            Toggle("单击打开项目","关闭后双击打开，单击只选择",state.single_click,HitTarget::ToggleSingleClick),
                            Toggle("悬停选择","鼠标停留在项目上时自动选中",state.hover_select,HitTarget::ToggleHoverSelect),
                            Toggle("主页显示最近项目","在主页列出最近访问的文件和文件夹",!state.hide_recent,HitTarget::ToggleRecent),
                            Section(Icon::DualPane,"窗口布局".into(),"改变日常浏览时可见的区域和交互方式".into()),
                            Toggle("导航窗格","在左侧显示快速访问、设备和位置",state.show_nav_pane,HitTarget::ToggleNavPane),
                            Toggle("右侧窗格","显示预览或详细信息",state.preview_open,if state.details_mode {HitTarget::BtnToggleDetails}else{HitTarget::BtnTogglePreview}),
                            Choices("界面动效",MotionLevel::ALL.into_iter().map(|m|(m.label(),state.motion_level==m,HitTarget::SettingsMotionLevel(m))).collect()),
                        ]);
                    } else if state.settings_tab==SettingsTab::View {
                        if let Some(t)=template {
                            let pane=state.current_tab().active();
                            let key=normalize_path_key(&pane.current_path);
                            let manual=state.folder_templates.get(&key).copied();
                            let default=state.template_views.get(&t).copied().unwrap_or_else(||
                                if t==crate::state::FolderTemplate::Generic {state.default_view} else {t.default_view_style()});
                            let (others,custom)=state.category_scope(t);
                            options.push(Section(Icon::Folder,format!("{}  ·  {}  ·  当前视图为{}",t.category(),state.category_source(pane),state.active_view().label()),
                                middle_ellipsis_path(&pane.current_path,42)));
                            options.push(Section(Icon::Settings,format!("{}类默认视图 · {}    本窗口另有 {} 个同类目录，{} 个有单独设置",t.category(),default.label(),others,custom),
                                "同类目录今后沿用此视图、列宽、列顺序、排序和分组。其他目录的单独设置优先。".into()));
                            options.push(Choices("适用于所有窗口中的同类目录，不按子目录层级应用",vec![
                                (t.apply_label(),false,HitTarget::TemplateDefault(t,false)),
                                ("重置类别默认",false,HitTarget::TemplateDefault(t,true)),
                                ("重置此目录视图",false,HitTarget::SettingsResetFolder)]));
                            options.push(Choices("更改当前目录的类别后，将使用新类别的默认布局",
                                crate::state::FolderTemplate::CHOICES.into_iter().enumerate().map(|(i,value)|
                                    (value.map_or("自动识别",|v|v.category()),manual==value,HitTarget::FolderTemplatePick(i))).collect()));
                        } else {
                            options.push(Section(Icon::Folder,"文件夹视图".into(),"当前位置不使用目录模板。打开普通文件夹后可设置同类目录的默认布局。".into()));
                        }
                        options.push(Views("常规项目的默认视图", [ViewStyle::Details,ViewStyle::List,ViewStyle::Columns,ViewStyle::SmallIcons,ViewStyle::MediumIcons,ViewStyle::LargeIcons,ViewStyle::ExtraLargeIcons,ViewStyle::Tiles,ViewStyle::Content]
                            .into_iter().map(|v|(v.label(),state.default_view==v,HitTarget::SettingsDefaultView(v))).collect()));
                        options.extend([
                            Section(Icon::File,"文件与文件夹".into(),"以下显示偏好应用于所有 Luma 文件窗口".into()),
                            Toggle("文件扩展名","在文件名后显示类型，例如 .pdf 和 .zip",state.show_extensions,HitTarget::ToggleExtensions),
                            Toggle("隐藏的项目","显示具有隐藏属性的文件和目录",state.show_hidden,HitTarget::ToggleHidden),
                            Toggle("受保护的系统文件","修改系统文件可能影响 Windows 运行",state.show_system,HitTarget::ToggleSystem),
                            Toggle("只显示图标","关闭图片和文件夹缩略图",state.icons_only,HitTarget::ToggleIconsOnly),
                            Toggle("项目复选框","用复选框选择多个文件",state.show_checkboxes,HitTarget::ToggleCheckboxes),
                            Toggle("紧凑行距","减少列表项目之间的间距",state.compact_rows,HitTarget::ToggleCompact),
                            Toggle("递归计算文件夹大小","关闭后只使用索引估算，减少磁盘读取",state.recursive_folder_sizes,HitTarget::ToggleRecursiveFolderSizes),
                        ]);
                    }
                    if state.settings_tab==SettingsTab::Index {
                        use crate::fulltext::Action as Task;
                        use HitTarget::TextAction as Text;
                        let t=&state.text_info;
                        let active=t.folders.iter().any(|(_,exclude)|!*exclude);
                        let detail=if state.text_busy {format!("正在处理 · 已检查 {} 项 · 跳过 {} 项",t.scanned,t.skipped)}
                            else if !active {"选择本地文件夹开始，正文保存在本机，未加入的目录按需读取".to_owned()}
                            else{format!("{} · {} 份文档 · {:.1} MiB · 跳过 {} 项",if t.paused{"已暂停"}else if state.index_info.is_none(){"手动更新"}else{"自动更新 · 每 15 分钟核对"},t.count,t.bytes as f64/1048576.,t.skipped)};
                        options.push(Section(Icon::Search,"文档正文".into(),detail));
                        if state.text_busy{
                            options.push(ActionRow("后台更新".into(),"暂停后保留已有索引，可继续搜索".into(),"暂停",Text(Task::Pause(true))));
                        }else{
                            let mut choices=vec![("加入文件夹",false,Text(Task::Add(false)))];
                            if active{
                                choices.push(("排除子目录",false,Text(Task::Add(true))));
                                choices.push((if t.paused{"继续更新"}else{"暂停更新"},t.paused,Text(Task::Pause(!t.paused))));
                            }
                            if active {
                                options.push(Choices("本地文本、PDF、Office 和 ODF · 搜索示例  正文:项目",choices));
                            } else {
                                options.push(ActionRow("加入文件夹".into(),"本地文本、PDF、Office 和 ODF · 支持排除子目录".into(),"选择位置",Text(Task::Add(false))));
                            }
                            for (path,excluded) in &t.folders{
                                let leaf=std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy();
                                options.push(ActionRow(format!("{} · {leaf}",if *excluded{"排除"}else{"包含"}),path.clone(),"移除",Text(Task::Remove(path.clone()))));
                            }
                            if active || !t.folders.is_empty(){
                                if state.text_clear{
                                    options.push(Choices("移除全部范围和正文索引？原始文件保留",vec![("确认清空",false,Text(Task::Clear)),("取消",false,Text(Task::Status))]));
                                }else{
                                    let mut actions=Vec::new();
                                    if active && !t.paused{
                                        actions.extend([("更新变更",false,Text(Task::Update)),("重建正文",false,Text(Task::Rebuild))]);
                                    }
                                    if actions.is_empty(){
                                        options.push(ActionRow("清空索引".into(),"移除全部范围与已提取的正文，保留原始文件".into(),"清空索引",Text(Task::Clear)));
                                    }else{
                                        actions.push(("清空索引",false,Text(Task::Clear)));
                                        options.push(Choices("管理正文索引",actions));
                                    }
                                }
                            }
                        }
                        let info=state.index_info.as_ref();
                        let offline=info.is_none()&&!state.index_busy;
                        options.push(Section(Icon::Drive,"文件名与路径".into(),if state.index_busy{"正在读取卷状态…"}else if offline{"索引服务未响应"}else{"按卷跟踪名称与路径变化"}.into()));
                        if let Some((volumes,pending))=info {
                            for (drive,status) in volumes.iter().map(|v|(v.drive,v.state.as_str())).chain(pending.iter().filter(|d|!volumes.iter().any(|v|v.drive==**d)).map(|d|(*d,"Pending"))){
                                let name=match status{
                                    "Ready"=>"就绪","Building"=>"建立中","CatchingUp"=>"同步变更中","ReadOnly"=>"只读",
                                    "Rebuilding"=>"重建中","Unsupported"=>"不支持该文件系统","AccessDenied"=>"权限不足",
                                    "Offline"=>"离线","JournalUnavailable"=>"变更日志不可用","Error"=>"索引异常","Pending"=>"等待扫描",_=>"状态未知"
                                };
                                options.push(Section(Icon::Drive,format!("{drive}:"),name.into()));
                            }
                        }
                        if !state.index_busy {
                            options.push(ActionRow(if offline{"启动索引服务"}else{"刷新索引状态"}.into(),
                                if offline{"文件名索引离线，仍可手动更新文档正文"}else{"重新读取各卷和正文索引的状态"}.into(),
                                if offline{"启动并重试"}else{"刷新"},HitTarget::IndexRefresh(offline)));
                        }
                        options.push(Toggle("递归计算文件夹大小","关闭后仅使用索引估算，减少磁盘读取",state.recursive_folder_sizes,HitTarget::ToggleRecursiveFolderSizes));
                    }
                    let content_h = match state.settings_tab {
                        SettingsTab::Index | SettingsTab::General | SettingsTab::View => PreferenceGroup::height(&options),
                        SettingsTab::ContextMenu => {
                            let ext_rows = all_exts.len().max(1) as f32;
                            38.0 + 22.0 + 6.0 * 29.0 + 4.0 + 30.0 + 22.0 + ext_rows * 28.0 + 16.0
                        }
                    };
                    self.settings_max_scroll = (content_h - body_h).max(0.0);
                    let sy = state.settings_scroll_y.clamp(0.0, self.settings_max_scroll);

                    self.push_clip(mx + 6.0, body_t, mx + mw - 6.0, body_b);
                    let mut cy = body_t + 2.0 - sy + state.overscroll_settings.offset_dip;
                    let push_clipped_hit = |hits: &mut Vec<HitRegion>, x1: f32, y1: f32, x2: f32, y2: f32, target: HitTarget| {
                        let cy1 = y1.max(body_t);
                        let cy2 = y2.min(body_b);
                        if cy2 > cy1 + 1.0 {
                            hits.push(HitRegion { rect: rect_f(x1, cy1, x2, cy2), target });
                        }
                    };

                    match state.settings_tab {
                        SettingsTab::Index | SettingsTab::General | SettingsTab::View => if let Some(canvas)=&self.menu_canvas {
                            let viewport=luma_ui::RectF::new(mx+16.,body_t,content_r-mx-16.,body_h);
                            state.preferences.borrow_mut().draw(canvas,&crate::appearance::palette(),viewport,cy,
                                state.hover_pos,state.pressed_pos,&options,|r,target|self.hits.push(HitRegion{rect:r.to_d2d(),target}));
                        },
                        SettingsTab::ContextMenu => {
                            let cfg = &state.ctx_menu_cfg;
                            if cy + 30.0 >= body_t && cy <= body_b {
                                self.fill_rr(mx + 16.0, cy, content_r - 108.0, cy + 30.0, 7.0, file_accent(0.12));
                                self.draw_vector_checkbox(mx + 24., cy + 8., 14., cfg.load_shell_extensions, accent, text_dim);
                                self.draw_text(
                                    "加载系统 Shell 扩展与第三方右键项",
                                    &self.font_ui,
                                    mx + 46.0,
                                    cy,
                                    content_r - 112.0,
                                    cy + 30.0,
                                    text_main,
                                );
                                push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r - 108.0, cy + 30.0, HitTarget::CtxCfgToggle("load_shell_extensions"));

                                self.fill_rr(content_r - 100.0, cy, content_r, cy + 30.0, 7.0, crate::appearance::palette().text_primary.with_alpha(0.07).to_d2d());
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
                                    self.fill_rr(mx + 16.0, cy, content_r, cy + 26.0, 6.0, crate::appearance::palette().text_primary.with_alpha(0.035).to_d2d());
                                    self.draw_vector_checkbox(mx + 24., cy + 6., 14., on, accent, text_dim);
                                    self.draw_text(&lbl, &self.font_small, mx + 46.0, cy, content_r - 72.0, cy + 26.0, if on { text_main } else { text_dim });
                                    push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r - 70.0, cy + 26.0, HitTarget::CtxCfgToggle(key));
                                    if key != "tags_row" {
                                        self.fill_rr(content_r - 64.0, cy + 2.0, content_r - 36.0, cy + 24.0, 4.0, crate::appearance::palette().text_primary.with_alpha(0.06).to_d2d());
                                        self.draw_text("↑", &self.font_center, content_r - 64.0, cy + 2.0, content_r - 36.0, cy + 24.0, text_main);
                                        push_clipped_hit(&mut self.hits, content_r - 64.0, cy + 2.0, content_r - 36.0, cy + 24.0, HitTarget::CtxCfgMove(key, -1));
                                        self.fill_rr(content_r - 32.0, cy + 2.0, content_r - 4.0, cy + 24.0, 4.0, crate::appearance::palette().text_primary.with_alpha(0.06).to_d2d());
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
                                    self.fill_rr(sx, cy, sx + sw, cy + 24.0, 5.0, if sact { file_accent(0.24) } else { crate::appearance::palette().text_primary.with_alpha(0.05).to_d2d() });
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
                                        let scope = match state.ctx_scope_tab {
                                            CtxScopeTab::File => "file",
                                            CtxScopeTab::Folder => "dir",
                                            CtxScopeTab::Desktop | CtxScopeTab::Background => "bg",
                                        };
                                        let opt = shell_protocol::menu_policy::MenuOption::new(scope, &ext.label, &ext.id);
                                        let on = !cfg.disabled_shell_ext_ids.iter().any(|id| opt.matches(id));
                                        self.fill_rr(mx + 16.0, cy, content_r, cy + 25.0, 5.0, crate::appearance::palette().text_primary.with_alpha(0.035).to_d2d());
                                        self.draw_vector_checkbox(mx + 24., cy + 6., 14., on, accent, text_dim);
                                        self.draw_text(&ext.label, &self.font_small, mx + 46.0, cy, content_r - 8.0, cy + 25.0, if on { text_main } else { text_dim });
                                        push_clipped_hit(&mut self.hits, mx + 16.0, cy, content_r, cy + 25.0, HitTarget::CtxCfgToggleExt(opt));
                                    }
                                    cy += 28.0;
                                }
                            }
                        }
                    }
                    self.pop_clip();
                    self.settings_metrics=None;
                    if self.settings_max_scroll>0.5 && let Some(canvas)=&self.menu_canvas {
                        let m=luma_ui::ScrollMetrics::vertical(luma_ui::RectF::new(mx+8.,body_t,mw-12.,body_h),self.settings_max_scroll,sy);
                        self.settings_metrics=Some(m);
                        let mut scroll=state.settings_scrollbar.borrow_mut();
                        scroll.set_hover_from_cursor(m,Some(state.hover_pos));
                        scroll.draw(canvas,m,crate::appearance::palette().text_secondary);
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
                    self.draw_text("跨卷移动 · 恢复与备份", &self.font_ui_bold, mx + 18.0, my + 12.0, mx + mw - 120.0, my + 36.0, text_main);
                    use luma_ui::ButtonTone;
                    use crate::state::CrossVolumeBackupStateUi as Backup;
                    let button = |this: &mut Self, x: f32, y: f32, w: f32, h: f32, label: &str, tone, action| {
                        if let Some(canvas) = &this.menu_canvas {
                            let rect = luma_ui::RectF::new(x, y, w, h);
                            let (hover, pressed) = this.modal_btn_state(state, x, y, x+w, y+h);
                            let t = state.hover_t(Self::rect_hover_key(x, y, x+w, y+h), hover);
                            canvas.draw_button(rect, label, tone, &crate::appearance::palette(), t, pressed as u8 as f32, 1.);
                            this.ink.borrow_mut().rows.push(luma_ui::click_feedback::ClickSurface::new(rect, 7.));
                            this.push_hit(x, y, x+w, y+h, action);
                        }
                    };
                    let ref_l = mx + mw - 96.0;
                    button(self, ref_l, my + 9., 54., 28., "刷新", ButtonTone::Secondary, HitTarget::CrossVolRefresh);
                    button(self, mx + mw - 38., my + 9., 28., 28., "×", ButtonTone::Ghost, HitTarget::ModalBackdrop);
                    let mut cy = my + 46.0;
                    if state.cross_vol_backups.is_empty() {
                        self.draw_text("暂无跨卷目录移动备份记录。", &self.font_ui, mx + 20.0, cy + 20.0, mx + mw - 20.0, cy + 44.0, text_dim);
                    } else {
                        let capacity = (((mh - 84.0) / 66.0).floor() as usize).clamp(1, 5);
                        let pages = state.cross_vol_backups.len().div_ceil(capacity);
                        let page = state.cross_vol_page.min(pages - 1);
                        if pages > 1 {
                            let y = my + mh - 32.0;
                            let center = mx + mw * 0.5;
                            self.draw_text(&format!("{} / {pages}", page + 1), &self.font_center,
                                center - 54.0, y, center + 54.0, y + 24.0, text_dim);
                            for (title, x, dest) in [
                                ("上一页", center - 134.0, page.checked_sub(1)),
                                ("下一页", center + 56.0, (page + 1 < pages).then_some(page + 1)),
                            ] {
                                if let Some(to) = dest {
                                    button(self, x, y, 78., 24., title, ButtonTone::Secondary, HitTarget::CrossVolPage(to));
                                }
                            }
                        }
                        for rec in state.cross_vol_backups.iter().skip(page * capacity).take(capacity) {
                            let rh = 66.0f32;
                            self.fill_rr(mx + 14.0, cy, mx + mw - 14.0, cy + rh - 6.0, 8.0, crate::appearance::palette().text_primary.with_alpha(0.04).to_d2d());
                            let space_txt = match (rec.files, rec.logical_bytes) {
                                (Some(f), Some(b)) => format!(" · {f} 个文件 ({})", format_bytes_adaptive(b)),
                                _ => String::new(),
                            };
                            let label = match (rec.incomplete, rec.state) {
                                (true, Backup::Restored) => "原件在原位 · 暂存副本不完整",
                                (true, Backup::NeedsInspection) => "复制中断 · 待核对原件",
                                _ => rec.state.label(),
                            };
                            let hdr = format!("#{} [{label}]{space_txt}", rec.id);
                            self.draw_text(&hdr, &self.font_ui_bold, mx + 22.0, cy + 4.0, mx + mw - 190.0, cy + 22.0, text_main);
                            let p1 = format!("原路径：{}  →  目标：{}", rec.original, rec.destination);
                            self.draw_text(&p1, &self.font_small, mx + 22.0, cy + 22.0, mx + mw - 190.0, cy + 38.0, text_dim);
                            let p2 = format!("保留备份：{}", rec.backup_path);
                            self.draw_text(&p2, &self.font_small, mx + 22.0, cy + 38.0, mx + mw - 190.0, cy + 54.0, text_dim);

                            if rec.state == Backup::NeedsInspection {
                                button(self, mx+mw-152., cy+14., 132., 32., if rec.incomplete { "核对原件" } else { "核对并恢复原件" },
                                    ButtonTone::Tinted, HitTarget::CrossVolRepair(rec.id));
                            }
                            if rec.state == Backup::Available {
                                button(self, mx+mw-184., cy+14., 76., 32., "撤销移动",
                                    ButtonTone::Tinted, HitTarget::CrossVolUndo(rec.id));
                            }
                            if matches!(rec.state, Backup::Available | Backup::Restored | Backup::CleanupPending) {
                                let armed = state.cross_vol_confirm_discard_id == Some(rec.id);
                                let retry = rec.state == Backup::CleanupPending;
                                button(self, mx+mw-102., cy+14., 82., 32.,
                                    if armed { "确认清理!" } else if retry { "重试清理" } else if rec.incomplete { "清理暂存" } else { "清理备份" },
                                    if armed { ButtonTone::Danger } else { ButtonTone::Secondary },
                                    if armed { HitTarget::CrossVolDiscardConfirm(rec.id, rec.state) }
                                    else { HitTarget::CrossVolDiscardArm(rec.id) });
                            }
                            cy += rh;
                        }
                    }
                }
                ActivePopup::PropertiesModal => {
                    if let Some(summary) = &state.property_summary {
                        self.push_hit(0., 0., width, height, HitTarget::ModalBackdrop);
                        if let Some(canvas) = &self.menu_canvas {
                            let copy_label = match summary.paths.len() {
                                0 => None, 1 => Some("复制完整路径"), _ => Some("复制所有路径"),
                            };
                            let (panel, copy, close) = canvas.draw_property_summary(
                                luma_ui::RectF::new(0., 0., width, height), &summary.title, &summary.detail,
                                &summary.rows, summary.progress, copy_label, state.hover_pos, &crate::appearance::palette(),
                            );
                            self.push_hit(panel.x, panel.y, panel.right(), panel.bottom(), HitTarget::ModalBody);
                            if let Some(r) = copy {
                                self.push_hit(r.x, r.y, r.right(), r.bottom(), HitTarget::PropertiesCopyPath);
                            }
                            if summary.paths.len()>1 && summary.paths.iter().all(|p|p.is_absolute()&&p.file_name().is_some()) && panel.w>380.{
                                let r=luma_ui::RectF::new(panel.x+156.,close.y,108.,close.h);
                                if let Some(c)=self.menu_canvas.as_ref(){
                                    c.draw_button(r,"批量编辑…",luma_ui::ButtonTone::Secondary,&crate::appearance::palette(),if r.contains(state.hover_pos.0,state.hover_pos.1){1.}else{0.},0.,1.);
                                    self.push_hit(r.x,r.y,r.right(),r.bottom(),HitTarget::EditSelection);
                                }
                            }
                            self.push_hit(close.x, close.y, close.right(), close.bottom(), HitTarget::PropertiesClose);
                        }
                    } else if let Some(pm) = &state.properties_modal {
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
                        let tby = my + 42.0;
                        if let Some(canvas)=&self.menu_canvas {
                            let labels=tabs.iter().map(|(_,label)|*label).collect::<Vec<_>>();
                            let active=tabs.iter().position(|(tab,_)|*tab==pm.tab).unwrap_or(0);
                            let hits=canvas.draw_segmented_control(luma_ui::RectF::new(mx+14.,tby,mw-28.,32.),6.,
                                &labels,active,&pm.tab_indicator,&crate::appearance::palette(),1.);
                            for (index,((tab,_),rect)) in tabs.into_iter().zip(hits).enumerate(){
                                self.push_hit(rect.x,rect.y,rect.right(),rect.bottom(),HitTarget::PropertiesTab(tab,index));
                            }
                        }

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
                                self.fill_rr(mx + 64.0, cy + 2.0, mx + mw - 20.0, cy + 30.0, 6.0, crate::appearance::palette().text_primary.with_alpha(0.05).to_d2d());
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
                                    self.fill_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 24.0, 5.0, crate::appearance::palette().text_primary.with_alpha(0.07).to_d2d());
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
                                self.fill_rr(mx + 106.0, cy, mx + 196.0, cy + 26.0, 5.0, crate::appearance::palette().text_primary.with_alpha(0.05).to_d2d());
                                self.draw_vector_checkbox(mx + 113., cy + 6., 14., pm.readonly, accent, text_dim);
                                self.draw_text("只读(R)", &self.font_center, mx + 128.0, cy, mx + 196.0, cy + 26.0, text_main);
                                self.push_hit(mx + 106.0, cy, mx + 196.0, cy + 26.0, HitTarget::PropertiesToggleReadonly);

                                self.fill_rr(mx + 204.0, cy, mx + 294.0, cy + 26.0, 5.0, crate::appearance::palette().text_primary.with_alpha(0.05).to_d2d());
                                self.draw_vector_checkbox(mx + 211., cy + 6., 14., pm.hidden, accent, text_dim);
                                self.draw_text("隐藏(H)", &self.font_center, mx + 226.0, cy, mx + 294.0, cy + 26.0, text_main);
                                self.push_hit(mx + 204.0, cy, mx + 294.0, cy + 26.0, HitTarget::PropertiesToggleHidden);

                                self.fill_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, 5.0, file_accent(0.16));
                                self.stroke_rr(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, 5.0, file_accent(0.45));
                                self.draw_text("高级(D)...", &self.font_center, mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 110.0, cy, mx + mw - 20.0, cy + 26.0, HitTarget::PropertiesNativeTab("常规"));
                            }
                            PropsTab::Sharing => if let Some(canvas)=&self.menu_canvas {
                                use luma_ui::{LumaIcon,preference_group::Item::*};
                                let page=&pm.sharing;
                                let mut rows=Vec::new();
                                let mut manage=false;
                                match &page.result {
                                    None=>rows.push(Section(LumaIcon::Network,"正在读取共享信息…".into(),pm.name.clone())),
                                    Some(Err(code))=>{
                                        rows.push(Section(LumaIcon::Network,"共享状态未知".into(),crate::sharing::message(*code)));
                                        manage=!path_s.starts_with("\\");
                                    }
                                    Some(Ok(entries))=>{
                                        if let Some(entry)=page.current(){
                                            let remote=entry.root.as_os_str().is_empty();
                                            manage=!remote;
                                            let title=if remote{"网络文件夹"}else if entry.inherited{"通过上级目录共享"}else{"已共享"};
                                            rows.push(Section(LumaIcon::Network,title.into(),if remote{"访问权限由远程计算机管理".into()}else{"实际访问还受文件系统权限限制".into()}));
                                            rows.push(ActionRow(format!("网络路径  ·  {} / {}",page.index+1,entries.len()),entry.unc.clone(),"复制路径",HitTarget::ShareCopy(false)));
                                            if entries.len()>1{
                                                rows.push(ActionRow("多个共享入口".into(),"切换后同步显示对应的访问规则".into(),"下一路径",HitTarget::ShareNext(false)));
                                            }
                                            if let Some(rule)=entry.rules.get(page.rule){
                                                let n=entry.rules.len();
                                                rows.push(ActionRow(format!("共享权限  ·  {} / {}",page.rule+1,n),rule.clone(),
                                                    if n>1 || entry.local_acl(){"查看账户"}else{"复制权限"},if n>1 || entry.local_acl(){HitTarget::ShareList(Some(page.rule/4))}else{HitTarget::ShareCopy(true)}));
                                                if let Some(mask)=entry.editable(page.rule){
                                                    rows.push(ActionRow("调整此账户的权限".into(),"仅影响当前网络共享，不更改文件系统权限".into(),"编辑权限",HitTarget::ShareDraft(mask)));
                                                }else if n>1{
                                                    rows.push(ActionRow("完整权限列表".into(),format!("共 {n} 条共享访问规则"),"复制全部",HitTarget::ShareCopy(true)));
                                                }
                                            }else if !remote{
                                                rows.push(Section(LumaIcon::Network,"无法读取共享权限".into(),"请在 Windows 共享属性中核对".into()));
                                            }
                                        }else{
                                            manage=true;
                                            rows.push(Section(LumaIcon::Network,"未发现普通文件夹共享".into(),"不包含 Windows 管理共享".into()));
                                        }
                                    }
                                }
                                if manage{
                                    let inherited=page.current().is_some_and(|e|e.inherited);
                                    if inherited && matches!(&page.result,Some(Ok(entries)) if entries.len()==1){
                                        rows.push(ActionRow("单独共享此文件夹".into(),"为当前目录设置独立入口".into(),"设置共享",HitTarget::PropertiesNativeTab("共享")));
                                    }
                                    rows.push(ActionRow(if inherited{"管理上级共享"}else{"管理共享"}.into(),
                                        if inherited{"更改会影响该共享下的所有项目"}else{"在 Windows 中设置共享名称和访问权限"}.into(),"打开属性",HitTarget::ShareManage));
                                }
                                if page.result.is_some(){
                                    rows.push(ActionRow("更新共享信息".into(),"在系统属性中更改后，可重新读取".into(),"刷新",HitTarget::ShareRefresh));
                                }
                                if let Some(entry)=page.current()
                                    && let Some(old)=entry.editable(page.rule)
                                    && let Some(draft)=page.draft {
                                    let rule=&entry.rules[page.rule];
                                    rows.clear();
                                    rows.push(Section(LumaIcon::Network,"编辑共享权限".into(),entry.unc.clone()));
                                    rows.push(ActionRow("当前访问规则".into(),rule.clone(),"复制全部",HitTarget::ShareCopy(true)));
                                    rows.push(Choices("允许此账户通过网络访问",crate::sharing::LEVELS.iter()
                                        .map(|&(m,label)|(label,draft==m,HitTarget::ShareDraft(m))).collect()));
                                    let detail=match draft {
                                        0x1f01ff=>"可以读写、删除和修改权限，请仅授予受信任的账户",
                                        0x1301bf=>"可以读取、新建、修改和删除共享中的文件",
                                        _=>"可以浏览和读取文件，不能写入或删除",
                                    };
                                    if entry.local_acl(){
                                        rows.push(ActionRow("此共享下的所有文件夹和文件".into(),detail.into(),"移除规则",HitTarget::ShareRemove));
                                    }else{
                                        rows.push(Section(LumaIcon::Network,"此共享下的所有文件夹和文件".into(),detail.into()));
                                    }
                                    rows.push(ActionRow("保留原权限".into(),"返回共享详情，不保存修改".into(),"取消",HitTarget::ShareDraft(0)));
                                    if draft!=old {
                                        rows.push(ActionRow(format!("{} → {}",crate::sharing::rights(old),crate::sharing::rights(draft)),
                                            rule.clone(),"确认更改",HitTarget::ShareApply(page.request,page.index,page.rule,draft)));
                                    }
                                }
                                if let Some(entry)=page.current()
                                    && let Some(list)=page.list {
                                    let pages=entry.rules.len().div_ceil(4).max(1);
                                    let list=list.min(pages-1);
                                    rows.clear();
                                    rows.push(ActionRow(format!("共享访问规则  ·  第 {} / {} 页",list+1,pages),
                                        entry.unc.clone(),"复制全部",HitTarget::ShareCopy(true)));
                                    if pages>1 {
                                        rows.push(Choices("浏览账户",vec![
                                            ("上一页",false,HitTarget::ShareList(Some((list+pages-1)%pages))),
                                            ("返回共享",false,HitTarget::ShareList(None)),
                                            ("下一页",false,HitTarget::ShareList(Some((list+1)%pages))),
                                        ]));
                                    }
                                    for (i,rule) in entry.rules.iter().enumerate().skip(list*4).take(4) {
                                        let (right,account)=rule.split_once(" · ").unwrap_or((rule,""));
                                        let label=if account.is_empty(){right}else{account};
                                        let title=if page.rule==i{format!("当前  ·  {label}")}else{label.to_owned()};
                                        rows.push(ActionRow(title,if account.is_empty(){String::new()}else{right.into()},
                                            "选择",HitTarget::ShareChoose(i)));
                                    }
                                    if entry.local_acl(){
                                        rows.push(ActionRow("允许其他账户访问".into(),"选择本机用户或组，默认只读".into(),"添加账户",HitTarget::SharePicker(0)));
                                    }
                                    if pages==1 {
                                        rows.push(ActionRow("返回共享详情".into(),"保持当前账户选择".into(),"返回",HitTarget::ShareList(None)));
                                    }
                                }
                                if let Some(entry)=page.current() && let Some(start)=page.picker {
                                    rows.clear();
                                    if let Some(index)=page.adding && let Some(member)=page.member(index) && let Some(draft)=page.draft {
                                        rows.push(Section(LumaIcon::Network,"添加共享访问规则".into(),entry.unc.clone()));
                                        rows.push(Section(LumaIcon::Network,member.name.clone(),if member.group{"本地组 · 权限适用于组内所有成员"}else{"本机用户"}.into()));
                                        rows.push(Choices("允许通过网络访问",crate::sharing::LEVELS.iter()
                                            .map(|&(m,label)|(label,draft==m,HitTarget::ShareDraft(m))).collect()));
                                        let detail=match draft{0x1f01ff=>"允许读写、删除并修改权限",0x1301bf=>"允许读取、创建、修改及删除文件",_=>"只允许浏览和读取文件"};
                                        rows.push(Section(LumaIcon::Network,format!("授予{}",crate::sharing::rights(draft)),detail.into()));
                                        rows.push(Choices("仅对此共享生效",vec![
                                            ("确认添加",false,HitTarget::ShareMemberApply(page.request,page.index,index,draft)),
                                            ("取消",false,HitTarget::SharePicker(start)),
                                        ]));
                                    }else{
                                        rows.push(ActionRow("添加本机用户或组".into(),"已过滤停用用户和已有规则的账户".into(),"返回",HitTarget::ShareList(page.list)));
                                        match &page.candidates {
                                            None=>rows.push(Section(LumaIcon::Network,"正在读取本机账户…".into(),entry.unc.clone())),
                                            Some(Err(code))=>rows.push(Section(LumaIcon::Network,format!("读取账户失败（错误 {code}）"),"请刷新共享或使用系统属性".into())),
                                            Some(Ok(all)) if all.is_empty()=>rows.push(Section(LumaIcon::Network,"没有可添加的本机账户".into(),"其他账户可在系统共享属性中添加".into())),
                                            Some(Ok(all))=>{
                                                let pages=all.len().div_ceil(4);
                                                let n=start.min(pages-1);
                                                if pages>1{
                                                    rows.push(Choices("浏览本机账户",vec![
                                                        ("上一页",false,HitTarget::SharePicker((n+pages-1)%pages)),
                                                        ("下一页",false,HitTarget::SharePicker((n+1)%pages)),
                                                    ]));
                                                }
                                                for (i,m) in all.iter().enumerate().skip(n*4).take(4){
                                                    rows.push(ActionRow(m.name.clone(),format!("{}  ·  {} / {}",if m.group{"本地组"}else{"本机用户"},i+1,all.len()),"选择",HitTarget::ShareAdd(i)));
                                                }
                                            }
                                        }
                                    }
                                }
                                if let Some(entry)=page.current() && page.removing && let Some(rule)=entry.rules.get(page.rule){
                                    rows.clear();
                                    rows.push(Section(LumaIcon::Network,"移除此共享的允许规则？".into(),entry.unc.clone()));
                                    rows.push(Section(LumaIcon::Network,rule.clone(),"不删除账户或文件，也不会更改其他共享".into()));
                                    rows.push(Choices(if entry.rules.len()==1{"移除后权限列表为空，所有网络访问都将被拒绝"}else{"其他组规则仍可能授予访问权限"},vec![
                                        ("确认移除",false,HitTarget::ShareMemberApply(page.request,page.index,page.rule,0)),
                                        ("取消",false,HitTarget::ShareList(None)),
                                    ]));
                                }
                                let viewport=luma_ui::RectF::new(mx+20.,cy,mw-40.,mh-140.);
                                state.share_controls.borrow_mut().draw(canvas,&crate::appearance::palette(),viewport,cy,
                                    state.hover_pos,state.pressed_pos,&rows,|rect,target|self.hits.push(HitRegion{rect:rect.to_d2d(),target}));
                            },
                            PropsTab::Customize => {
                                let key = normalize_path_key(&path_s);
                                let picked = state.folder_templates.get(&key).copied();
                                let active = crate::state::FolderTemplate::CHOICES.iter().position(|v| *v == picked).unwrap_or(0);
                                let detected = state.tabs.iter().flat_map(|t| [&t.left, &t.right])
                                    .find(|p| normalize_path_key(&p.current_path) == key).map(|p| p.active_template)
                                    .unwrap_or_else(|| crate::state::detect_folder_template(&path_s, &[]));
                                if let Some(canvas) = &self.menu_canvas {
                                    let palette = crate::appearance::palette();
                                    let caption = format!("文件夹模板  ·  {}", state.template_for(&path_s, detected).label());
                                    canvas.draw_text(&caption, luma_ui::RectF::new(mx + 24., cy + 5., mw - 48., 24.),
                                        luma_ui::TextStyle::BodyBold, palette.text_primary);
                                    let automatic_only = matches!(detected, crate::state::FolderTemplate::Devices | crate::state::FolderTemplate::RecycleBin);
                                    let labels: &[&str] = if automatic_only { &["恢复模板默认视图"] }
                                        else { &["自动", "常规", "文档", "图片", "音乐", "视频", "下载"] };
                                    let hits = canvas.draw_segmented_control(
                                        luma_ui::RectF::new(mx + 24., cy + 32., mw - 48., 34.), 6.,
                                        labels, active,
                                        &pm.template_indicator, &palette, 1.);
                                    canvas.draw_text("选择后立即应用，并重置此文件夹记住的视图。",
                                        luma_ui::RectF::new(mx + 24., cy + 74., mw - 48., 22.),
                                        luma_ui::TextStyle::Caption, palette.text_secondary);
                                    for (i, r) in hits.into_iter().enumerate() {
                                        self.push_hit(r.x, r.y, r.right(), r.bottom(), HitTarget::FolderTemplatePick(i));
                                    }
                                }
                                cy += 116.0;

                                // Card 2: 文件夹图片
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d());
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, border);
                                self.draw_text("文件夹图片", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("选择要在此文件夹图标上显示的文件。", &self.font_small, mx + 30.0, cy + 30.0, mx + mw - 30.0, cy + 50.0, text_dim);
                                self.fill_rr(mx + 30.0, cy + 56.0, mx + 152.0, cy + 84.0, 6.0, crate::appearance::palette().text_primary.with_alpha(0.08).to_d2d());
                                self.draw_text("选择文件(F)...", &self.font_center, mx + 30.0, cy + 56.0, mx + 152.0, cy + 84.0, text_main);
                                self.push_hit(mx + 30.0, cy + 56.0, mx + 152.0, cy + 84.0, HitTarget::PropertiesNativeTab("自定义"));
                                self.fill_rr(mx + 162.0, cy + 56.0, mx + 296.0, cy + 84.0, 6.0, crate::appearance::palette().text_primary.with_alpha(0.08).to_d2d());
                                self.draw_text("还原默认图标(R)", &self.font_center, mx + 162.0, cy + 56.0, mx + 296.0, cy + 84.0, text_main);
                                self.push_hit(mx + 162.0, cy + 56.0, mx + 296.0, cy + 84.0, HitTarget::PropertiesNativeTab("自定义"));
                                cy += 114.0;

                                // Card 3: 文件夹图标
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, crate::appearance::palette().text_primary.with_alpha(0.03).to_d2d());
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 104.0, 8.0, border);
                                self.draw_text("文件夹图标", &self.font_ui_bold, mx + 30.0, cy + 8.0, mx + mw - 30.0, cy + 28.0, text_main);
                                self.draw_text("可以更改文件夹图标。如果更改了图标，它将不再显示文件夹内容的预览。", &self.font_small, mx + 30.0, cy + 30.0, mx + mw - 30.0, cy + 52.0, text_dim);
                                self.fill_rr(mx + 30.0, cy + 60.0, mx + 152.0, cy + 88.0, 6.0, crate::appearance::palette().text_primary.with_alpha(0.08).to_d2d());
                                self.draw_text("更改图标(I)...", &self.font_center, mx + 30.0, cy + 60.0, mx + 152.0, cy + 88.0, text_main);
                                self.push_hit(mx + 30.0, cy + 60.0, mx + 152.0, cy + 88.0, HitTarget::PropertiesNativeTab("自定义"));
                                self.draw_luma_folder_icon(mx + mw - 92.0, cy + 56.0, 32.0);
                            }
                            PropsTab::Signatures => {
                                // Section 1: 嵌入式签名
                                self.draw_text("嵌入式签名", &self.font_small, mx + 20.0, cy, mx + 200.0, cy + 20.0, text_main);
                                cy += 22.0;
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, crate::appearance::palette().window_bg.with_alpha(0.95).to_d2d());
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
                                self.fill_rr(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, file_accent(0.16));
                                self.draw_text("详细信息(D)", &self.font_center, mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("数字签名"));
                                cy += 36.0;

                                // Section 2: 目录签名
                                self.draw_text("目录签名", &self.font_small, mx + 20.0, cy, mx + 200.0, cy + 20.0, text_main);
                                cy += 22.0;
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 122.0, 8.0, crate::appearance::palette().window_bg.with_alpha(0.95).to_d2d());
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
                                self.fill_rr(mx + mw - 128.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, file_accent(0.16));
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
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 116.0, 8.0, crate::appearance::palette().window_bg.with_alpha(0.95).to_d2d());
                                self.stroke_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 116.0, 8.0, border);
                                if parsed.is_empty() {
                                    self.draw_text("当前虚拟位置无独立 NTFS ACL 记录。", &self.font_small, mx + 28.0, cy + 10.0, mx + mw - 28.0, cy + 32.0, text_dim);
                                } else {
                                    let mut uy = cy + 6.0;
                                    for (idx, (principal, _, _)) in parsed.iter().take(5).enumerate() {
                                        let is_sel = idx == sel_i;
                                        if is_sel {
                                            self.fill_rr(mx + 22.0, uy, mx + mw - 22.0, uy + 20.0, 4.0, file_accent(0.28));
                                        }
                                        self.draw_text(principal, &self.font_small, mx + 28.0, uy, mx + mw - 28.0, uy + 20.0, if is_sel { accent } else { text_main });
                                        self.push_hit(mx + 22.0, uy, mx + mw - 22.0, uy + 20.0, HitTarget::PropertiesSecUser(idx));
                                        uy += 21.0;
                                    }
                                }
                                cy += 122.0;

                                self.draw_text("要更改权限，请单击“编辑”。", &self.font_small, mx + 20.0, cy + 2.0, mx + mw - 134.0, cy + 24.0, text_dim);
                                self.fill_rr(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, file_accent(0.16));
                                self.draw_text("编辑(E)...", &self.font_center, mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("安全"));
                                cy += 32.0;

                                let cur_name = parsed.get(sel_i).map(|(n, _, _)| n.as_str()).unwrap_or("选中对象");
                                self.draw_text(&format!("{cur_name} 的权限(P)"), &self.font_small, mx + 20.0, cy, mx + 340.0, cy + 18.0, text_main);
                                self.draw_text("允许", &self.font_center, mx + 348.0, cy, mx + 418.0, cy + 18.0, text_dim);
                                self.draw_text("拒绝", &self.font_center, mx + 422.0, cy, mx + 492.0, cy + 18.0, text_dim);
                                cy += 20.0;

                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 132.0, 8.0, crate::appearance::palette().window_bg.with_alpha(0.95).to_d2d());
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
                                self.fill_rr(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, file_accent(0.16));
                                self.draw_text("高级(V)", &self.font_center, mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 124.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("安全"));
                            }
                            PropsTab::Details => {
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 324.0, 8.0, crate::appearance::palette().window_bg.with_alpha(0.95).to_d2d());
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
                                self.fill_rr(mx + 18.0, cy, mx + mw - 18.0, cy + 260.0, 8.0, crate::appearance::palette().window_bg.with_alpha(0.95).to_d2d());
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
                                self.fill_rr(mx + mw - 210.0, cy, mx + mw - 120.0, cy + 26.0, 5.0, crate::appearance::palette().text_primary.with_alpha(0.06).to_d2d());
                                self.draw_text("打开(O)", &self.font_center, mx + mw - 210.0, cy, mx + mw - 120.0, cy + 26.0, text_main);
                                self.push_hit(mx + mw - 210.0, cy, mx + mw - 120.0, cy + 26.0, HitTarget::PropertiesNativeTab("以前的版本"));

                                self.fill_rr(mx + mw - 110.0, cy, mx + mw - 18.0, cy + 26.0, 5.0, file_accent(0.16));
                                self.draw_text("还原(R)", &self.font_center, mx + mw - 110.0, cy, mx + mw - 18.0, cy + 26.0, accent);
                                self.push_hit(mx + mw - 110.0, cy, mx + mw - 18.0, cy + 26.0, HitTarget::PropertiesNativeTab("以前的版本"));
                            }
                        }

                        // Unified footer
                        let btn_y = my + mh - 44.0;
                        self.draw_line(mx + 14.0, btn_y - 10.0, mx + mw - 14.0, btn_y - 10.0, border);
                        if let Some(canvas)=&self.menu_canvas{
                            for (left,w,label,tone,action) in [
                                (mx+18.,122.,"复制完整路径",luma_ui::ButtonTone::Ghost,HitTarget::PropertiesCopyPath),
                                (mx+mw-102.,84.,"关闭",luma_ui::ButtonTone::Tinted,HitTarget::PropertiesClose)
                            ]{
                                let r=luma_ui::RectF::new(left,btn_y,w,30.);
                                let hot=r.contains(state.hover_pos.0,state.hover_pos.1);
                                let down=hot && state.pressed_pos.is_some_and(|(x,y)|r.contains(x,y));
                                canvas.draw_button(r,label,tone,&crate::appearance::palette(),hot as u8 as f32,down as u8 as f32,1.);
                                self.hits.push(HitRegion{rect:r.to_d2d(),target:action});
                            }
                        }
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
                self.fill_rr(tl, tt, tl + tw, tt + th, 6.0, crate::appearance::palette().card_bg.with_alpha(0.97).to_d2d());
                self.stroke_rr(tl, tt, tl + tw, tt + th, 6.0, crate::appearance::palette().text_primary.with_alpha(0.18).to_d2d());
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

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_THUMB_BITMAP_DIM: u32 = 2048;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_THUMB_BITMAP_BYTES: usize = 16 * 1024 * 1024;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_PREVIEW_BITMAP_DIM: u32 = 8192;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_PREVIEW_BITMAP_BYTES: usize = 64 * 1024 * 1024;

/// Validates BGRA32 bitmap dimensions and computes `(stride_bytes, total_bytes)` with checked
/// arithmetic, rejecting zero, oversized, or overflowing sizes.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_checked_bgra_layout(
    width: u32,
    height: u32,
    max_dim: u32,
    max_bytes: usize,
) -> Option<(u32, usize)> {
    if width == 0 || height == 0 || width > max_dim || height > max_dim {
        return None;
    }
    let stride = width.checked_mul(4)?;
    let total_bytes = (stride as usize).checked_mul(height as usize)?;
    if total_bytes == 0 || total_bytes > max_bytes {
        return None;
    }
    Some((stride, total_bytes))
}

/// Validates that `buf_len` can safely hold a `width x height` BGRA32 image and returns `stride`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn validate_bgra_buffer(
    width: u32,
    height: u32,
    buf_len: usize,
    max_dim: u32,
    max_bytes: usize,
) -> Option<u32> {
    let (stride, total_bytes) = compute_checked_bgra_layout(width, height, max_dim, max_bytes)?;
    if buf_len < total_bytes {
        return None;
    }
    Some(stride)
}

/// Computes the centered loading pill rectangle strictly inside the list content area `(l, list_top, r, b)`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_loading_pill_rect(l: f32, list_top: f32, r: f32, b: f32) -> (f32, f32, f32, f32) {
    let avail_w = (r - l).max(80.0);
    let pill_w = 148.0f32.min((avail_w - 24.0).max(80.0));
    let pill_h = 30.0f32;
    let cx = l + avail_w * 0.5;
    let cy = list_top + (b - list_top).max(pill_h + 16.0) * 0.5;
    let pl = cx - pill_w * 0.5;
    let pt = (cy - pill_h * 0.5).max(list_top + 12.0);
    (pl, pt, pl + pill_w, pt + pill_h)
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

    if prefs.manual {
        let width = |on: bool, value: f32, min:f32, max:f32| if on { value.clamp(min,max) } else { 0. };
        return (vis_mod,vis_created,vis_type,vis_ext,vis_size,vis_tag,
            prefs.name.unwrap_or(180.).clamp(100.,900.),width(vis_mod,prefs.modified,60.,420.),
            width(vis_created,prefs.created,60.,420.),width(vis_type,prefs.file_type,48.,360.),
            width(vis_ext,prefs.extension,44.,220.),width(vis_size,prefs.size,50.,260.),
            width(vis_tag,prefs.tag,44.,240.));
    }
    let mut col_mod_w = if show_mod { prefs.modified.clamp(128.0, 420.0) } else { 0.0 };
    let mut col_created_w = if show_created { prefs.created.clamp(128.0, 420.0) } else { 0.0 };
    let mut col_type_w = if show_type { prefs.file_type.clamp(80.0, 360.0) } else { 0.0 };
    let mut col_ext_w = if show_ext { prefs.extension.clamp(76.0, 220.0) } else { 0.0 };
    let mut col_size_w = if show_size { prefs.size.clamp(68.0, 260.0) } else { 0.0 };
    let mut col_tag_w = if show_tag { prefs.tag.clamp(64.0, 240.0) } else { 0.0 };

    let total_avail = (pane_w - sb_gutter).max(60.0);
    let min_name_w = 100.0f32.min(total_avail);
    let minimum = |visible: bool, width: f32| if visible { width } else { 0.0 };
    // Readable minimums so "扩展名" and "2026-12-18 21:11" never truncate on normal panes
    let readable_mins = [
        minimum(show_mod, 128.0),
        minimum(show_created, 128.0),
        minimum(show_type, 80.0),
        minimum(show_ext, 76.0),
        minimum(show_size, 68.0),
        minimum(show_tag, 64.0),
    ];
    let hard_mins = [
        minimum(show_mod, 60.0),
        minimum(show_created, 60.0),
        minimum(show_type, 48.0),
        minimum(show_ext, 44.0),
        minimum(show_size, 50.0),
        minimum(show_tag, 44.0),
    ];
    let mut widths = [col_mod_w, col_created_w, col_type_w, col_ext_w, col_size_w, col_tag_w];
    let pref_other_sum = widths.iter().sum::<f32>();
    // First let `name` yield down to `min_name_w` before squeezing metadata columns below readable minimums
    let readable_reserved = readable_mins.iter().sum::<f32>();
    let mut name_w = match prefs.name {
        Some(n) => {
            let max_for_name = (total_avail - pref_other_sum)
                .max(total_avail - readable_reserved)
                .max(min_name_w);
            n.clamp(min_name_w, max_for_name)
        }
        None => (total_avail - pref_other_sum).max(min_name_w),
    };
    let available = (total_avail - name_w).max(0.0);
    if pref_other_sum > available {
        if available >= readable_reserved {
            let ratio = ((available - readable_reserved) / (pref_other_sum - readable_reserved).max(1.0)).clamp(0.0, 1.0);
            for (width, rmin) in widths.iter_mut().zip(readable_mins) {
                *width = (rmin + (*width - rmin) * ratio).floor();
            }
        } else {
            let hard_reserved = hard_mins.iter().sum::<f32>();
            let ratio = ((available - hard_reserved) / (readable_reserved - hard_reserved).max(1.0)).clamp(0.0, 1.0);
            for ((width, hmin), rmin) in widths.iter_mut().zip(hard_mins).zip(readable_mins) {
                *width = (hmin + (rmin - hmin) * ratio).floor();
            }
        }
        [col_mod_w, col_created_w, col_type_w, col_ext_w, col_size_w, col_tag_w] = widths;
    }
    if prefs.name.is_none() {
        name_w = (total_avail - widths.iter().sum::<f32>()).max(min_name_w);
    }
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
    fn manual_widths_do_not_squeeze_again_after_dragging() {
        let prefs = crate::state::DetailsColumnWidths {manual:true,name:Some(315.),modified:72.,..Default::default()};
        let (_,_,_,_,_,_,name,modified,created,..) =
            super::compute_details_column_widths_with_prefs(440.,16.,true,true,true,true,true,true,&prefs);
        assert_eq!((name,modified,created),(315.,72.,152.));
    }

    #[test]
    fn long_names_leave_room_for_visible_columns() {
        let prefs = crate::state::DetailsColumnWidths { name: Some(900.0), ..Default::default() };
        for w in [285., 355., 445., 490., 510., 525., 630., 1024.] {
            let (m, c, t, e, s, tag, name, wm, wc, wt, we, ws, wtag) =
                super::compute_details_column_widths_with_prefs(w, 16., true, true, true, true, true, true, &prefs);
            for (visible, width, min) in [(m,wm,60.), (c,wc,60.), (t,wt,48.), (e,we,44.), (s,ws,50.), (tag,wtag,44.)] {
                assert!(if visible { width >= min } else { width == 0.0 });
            }
            assert!(name >= 100. && name + wm + wc + wt + we + ws + wtag + 16. <= w + 0.01);
        }
    }

    #[test]
    fn custom_dragged_column_widths_are_honored_without_overflowing_pane() {
        use super::compute_details_column_widths_with_prefs;
        let mut prefs = crate::state::DetailsColumnWidths::default();
        prefs.set_clamped(crate::state::DetailsColKind::Name, 320.0);
        prefs.set_clamped(crate::state::DetailsColKind::Modified, 160.0);
        prefs.set_clamped(crate::state::DetailsColKind::Size, 120.0);
        let (_, _, _, _, _, _, nw, wm, wc, wt, we, ws, wtg) =
            compute_details_column_widths_with_prefs(1120.0, 16.0, true, true, true, true, true, true, &prefs);
        assert_eq!(nw, 320.0);
        assert_eq!(wm, 160.0);
        assert_eq!(ws, 120.0);
        assert!(nw + wm + wc + wt + we + ws + wtg + 16.0 <= 1120.01);
    }

    #[test]
    fn default_details_column_widths_fit_datetime_and_metadata_without_truncation() {
        let def = crate::state::DetailsColumnWidths::default();
        assert!(def.modified >= 150.0, "modified col must fit YYYY-MM-DD HH:MM");
        assert!(def.created >= 150.0, "created col must fit YYYY-MM-DD HH:MM");
        assert!(def.file_type >= 110.0);
        assert!(def.extension >= 78.0);
        let (_, _, _, _, _, _, nw, wm, wc, wt, we, ws, wtg) =
            super::compute_details_column_widths_with_prefs(
                1080.0, 26.0, true, true, true, true, true, true, &def,
            );
        assert_eq!(wm, def.modified);
        assert_eq!(wc, def.created);
        assert_eq!(wt, def.file_type);
        assert_eq!(we, def.extension);
        assert!(nw + wm + wc + wt + we + ws + wtg + 26.0 <= 1080.01);
    }

    #[test]
    fn bgra_bitmap_layout_rejects_zero_overflow_and_short_buffers() {
        use super::{
            compute_checked_bgra_layout, validate_bgra_buffer, MAX_PREVIEW_BITMAP_BYTES,
            MAX_PREVIEW_BITMAP_DIM, MAX_THUMB_BITMAP_BYTES, MAX_THUMB_BITMAP_DIM,
        };
        assert_eq!(
            compute_checked_bgra_layout(0, 128, MAX_THUMB_BITMAP_DIM, MAX_THUMB_BITMAP_BYTES),
            None
        );
        assert_eq!(
            compute_checked_bgra_layout(128, 0, MAX_THUMB_BITMAP_DIM, MAX_THUMB_BITMAP_BYTES),
            None
        );
        assert_eq!(
            compute_checked_bgra_layout(u32::MAX, 4, MAX_PREVIEW_BITMAP_DIM, MAX_PREVIEW_BITMAP_BYTES),
            None
        );
        assert_eq!(
            compute_checked_bgra_layout(8192, 8192, MAX_PREVIEW_BITMAP_DIM, MAX_PREVIEW_BITMAP_BYTES),
            None
        );
        assert_eq!(
            compute_checked_bgra_layout(128, 128, MAX_THUMB_BITMAP_DIM, MAX_THUMB_BITMAP_BYTES),
            Some((512, 65536))
        );
        assert_eq!(
            validate_bgra_buffer(128, 128, 65535, MAX_THUMB_BITMAP_DIM, MAX_THUMB_BITMAP_BYTES),
            None
        );
        assert_eq!(
            validate_bgra_buffer(128, 128, 65536, MAX_THUMB_BITMAP_DIM, MAX_THUMB_BITMAP_BYTES),
            Some(512)
        );
    }

    #[test]
    fn loading_pill_rect_stays_centered_inside_list_content_below_header() {
        let list_top = 128.0;
        let (pl, pt, pr, pb) = super::compute_loading_pill_rect(220.0, list_top, 1020.0, 628.0);
        assert!(pt >= list_top + 12.0, "loading pill must never overlap header");
        assert!(pb <= 628.0);
        let cx = (pl + pr) * 0.5;
        let cy = (pt + pb) * 0.5;
        assert!((cx - 620.0).abs() < 0.01);
        assert!((cy - 378.0).abs() < 0.01);
    }

    #[test]
    fn d14_drag_capsule_rotation_lags_behind_cursor_motion() {
        let mut p = shell_core::anim::PendulumState::rest();
        // Moving cursor right (+vx) should swing hanging bottom to the LEFT (x' < px).
        p.apply_velocity(900.0);
        for _ in 0..5 {
            p.step(1.0 / 60.0);
        }
        let render_a = luma_ui::drag_capsule::swing(p.angle_rad);
        let h = 34.0f32;
        let bottom_dx = -h * render_a.sin();
        assert!(
            bottom_dx < 0.0,
            "moving right must make hanging capsule lag left (bottom_dx={bottom_dx}, angle_rad={}, render_a={render_a})",
            p.angle_rad
        );
    }
}

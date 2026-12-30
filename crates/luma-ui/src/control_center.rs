use self::grid::BASE;
#[derive(Debug, Clone)]
pub struct ControlCenterTelemetry {
    pub cpu_available: bool,
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_label: String,
    pub net_up_label: String,
    pub cpu_history: [u8; 10],
    pub bar_visible: bool,
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_net: bool,
}

impl Default for ControlCenterTelemetry {
    fn default() -> Self {
        Self {
            cpu_available: false,
            cpu_pct: 0,
            ram_pct: 0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            net_down_label: "—".to_string(),
            net_up_label: "—".to_string(),
            cpu_history: [0; 10],
            bar_visible: true,
            show_cpu: true,
            show_ram: true,
            show_net: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WifiRowInfo {
    pub signal: Option<u32>,
    pub secured: bool,
    pub saved: bool,
}

#[derive(Debug, Clone)]
pub struct QuickListItemVisual {
    pub wifi: Option<WifiRowInfo>,
    pub title: String,
    pub subtitle: String,
    pub active: bool,
    pub selected: bool,
    pub secondary_label: Option<String>,
    pub is_section_header: bool,
    pub expand_progress: f32,
    pub action_primary: Option<String>,
}

#[derive(Debug, Clone)]
pub struct QuickListWifiFormVisual {
    pub header: String,
    pub is_hidden: bool,
    pub ssid: String,
    pub password: String,

    pub focus_field: u8,
    pub show_password: bool,
    pub auto_connect: bool,
    pub connecting: bool,

    pub anchor_item_idx: Option<usize>,

    pub expand_progress: f32,

    pub protocol_label: String,

    pub needs_password: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickListAction {
    None,
    BackToControlCenter,
    Refresh,
    ToggleMaster,
    SelectItem(usize),
    PrimaryAction(usize),
    SecondaryItem(usize),
    OpenSettings,
    WifiFocusSsid,
    WifiFocusPassword,
    WifiToggleShowPassword,
    WifiToggleAutoConnect,
    WifiCycleProtocol,
    WifiSubmitConnect,
    WifiCancelForm,
    ToggleAdapterDropdown,
    SelectAdapter(usize),
}

#[derive(Debug, Clone, Default)]
pub struct QuickListAdapterDropdownVisual {
    pub adapters: Vec<String>,
    pub selected_idx: usize,

    pub open_progress: f32,
}

pub fn quick_list_adapter_bar_h_dip(adapter_dd: Option<&QuickListAdapterDropdownVisual>) -> f32 {
    if adapter_dd.is_some_and(|d| d.adapters.len() >= 2) {
        38.0
    } else {
        0.0
    }
}

pub const QUICK_LIST_WIDTH_DIP: f32 = 332.0;
pub const QUICK_LIST_PAD_DIP: f32 = 14.0;
pub const QUICK_LIST_ROW_H_DIP: f32 = 50.0;
pub const QUICK_LIST_SECTION_H_DIP: f32 = 26.0;
pub const QUICK_LIST_MAX_ROWS: usize = 8;

pub const QUICK_LIST_EXPAND_EXTRA_H_DIP: f32 = 38.0;

pub fn quick_list_item_h_dip(item: &QuickListItemVisual) -> f32 {
    if item.is_section_header {
        QUICK_LIST_SECTION_H_DIP
    } else {
        QUICK_LIST_ROW_H_DIP + item.expand_progress.clamp(0.0, 1.0) * QUICK_LIST_EXPAND_EXTRA_H_DIP
    }
}

pub fn quick_list_inplace_form_target_h(form: &QuickListWifiFormVisual) -> f32 {
    let mut h = 34.0;
    if form.is_hidden {
        h += 34.0;
    }
    h += 32.0; // protocol selector
    if form.needs_password {
        h += 34.0;
    }
    h += 28.0; // auto-connect
    h += 36.0; // connect button + bottom pad
    h + 10.0
}

pub fn quick_list_item_h_dip_ex(
    idx: usize,
    item: &QuickListItemVisual,
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> f32 {
    if let Some(form) = wifi_form
        && form.anchor_item_idx == Some(idx)
    {
        let ep = form.expand_progress.clamp(0.0, 1.0);
        if ep > 0.005 {
            let target = quick_list_inplace_form_target_h(form);
            return QUICK_LIST_ROW_H_DIP + (target - QUICK_LIST_ROW_H_DIP) * ep;
        }
    }
    quick_list_item_h_dip(item)
}

pub fn quick_list_content_h_dip(items: &[QuickListItemVisual]) -> f32 {
    items.iter().map(quick_list_item_h_dip).sum()
}

pub fn quick_list_content_h_dip_ex(
    items: &[QuickListItemVisual],
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> f32 {
    items
        .iter()
        .enumerate()
        .map(|(i, it)| quick_list_item_h_dip_ex(i, it, wifi_form))
        .sum()
}

pub fn compute_quick_list_height_dip_items(
    items: &[QuickListItemVisual],
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> f32 {
    let max_rows = if wifi_form.is_some() {
        5
    } else {
        QUICK_LIST_MAX_ROWS
    } as f32;
    let max_list_h = max_rows * QUICK_LIST_ROW_H_DIP;
    let list_h = quick_list_content_h_dip(items).clamp(QUICK_LIST_ROW_H_DIP, max_list_h);
    104.0
        + quick_list_status_banner_h_dip(has_status)
        + quick_list_wifi_form_h_dip(wifi_form)
        + list_h
}

pub fn quick_list_status_banner_h_dip(has_status: bool) -> f32 {
    if has_status { 32.0 } else { 0.0 }
}

pub fn quick_list_wifi_form_h_dip(form: Option<&QuickListWifiFormVisual>) -> f32 {
    match form {
        Some(f) if f.anchor_item_idx.is_some() => 0.0,
        Some(f) if f.is_hidden => 166.0,
        Some(_) => 132.0,
        None => 0.0,
    }
}

pub fn compute_quick_list_height_dip(item_count: usize) -> f32 {
    compute_quick_list_height_dip_ex(item_count, false, None)
}

pub fn compute_quick_list_height_dip_ex(
    item_count: usize,
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> f32 {
    let max_rows = if wifi_form.is_some() {
        5
    } else {
        QUICK_LIST_MAX_ROWS
    };
    let rows = item_count.clamp(1, max_rows) as f32;
    104.0
        + quick_list_status_banner_h_dip(has_status)
        + quick_list_wifi_form_h_dip(wifi_form)
        + rows * QUICK_LIST_ROW_H_DIP
}

pub fn hit_test_quick_list(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    items: &[QuickListItemVisual],
    has_master_toggle: bool,
) -> QuickListAction {
    hit_test_quick_list_ex(
        x_dip,
        y_dip,
        width_dip,
        height_dip,
        items,
        has_master_toggle,
        0.0,
        false,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_quick_list_ex(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    items: &[QuickListItemVisual],
    has_master_toggle: bool,
    scroll_y_dip: f32,
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
    adapter_dd: Option<&QuickListAdapterDropdownVisual>,
) -> QuickListAction {
    popup_ink::quick_target(
        x_dip,
        y_dip,
        width_dip,
        height_dip,
        items,
        has_master_toggle,
        scroll_y_dip,
        has_status,
        wifi_form,
        adapter_dd,
        true,
    )
    .0
}

#[allow(clippy::too_many_arguments)]
pub fn quick_list_hit_surface_dip(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    items: &[QuickListItemVisual],
    has_master_toggle: bool,
    scroll_y_dip: f32,
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
    adapter_dd: Option<&QuickListAdapterDropdownVisual>,
) -> Option<(f32, f32, f32, f32, f32)> {
    popup_ink::quick_target(
        x_dip,
        y_dip,
        width_dip,
        height_dip,
        items,
        has_master_toggle,
        scroll_y_dip,
        has_status,
        wifi_form,
        adapter_dd,
        true,
    )
    .1
    .map(|target| {
        let r = target.0.rect;
        (r.x, r.y, r.w, r.h, target.0.radius)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ControlCenterAction {
    LevelPage(Option<usize>),
    None,
    OpenNetworkSettings,
    OpenBluetoothSettings,
    BrightnessSlider(f32),
    ToggleVolumeMute,
    VolumeSlider(f32),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ToggleMicMute,
    CycleTheme,
    CycleDockStyle,
    QuickSnip,
    OpenNightLight,
    OpenDisplaySettings,
    OpenSystemSettings,
    OpenSoundSettings,
    LockScreen,
    ToggleMonitorOnBar,
    ToggleMonitorCpu,
    ToggleMonitorRam,
    ToggleMonitorNet,
    ToggleAirplaneMode,
    OpenAccessibility,
    ToggleEnergySaver,
    ToggleLiveCaptions,
    ToggleHotspot,
    ToggleNearbySharing,
    OpenCast,
    OpenProject,
    OpenVolumeMixer,
    OpenBrightnessSettings,
    SelectTab(u8),
    OpenTaskManager,
    OpenLumaSettings,
    OpenSearch,
    ToggleEditMode,
    CcGridTile(usize),
    CcTileArrow(usize),
    MonitorBrightnessSlider(usize, f32),
    EditCcGridItem(usize),
    EditCcPoolItem(usize),
    EditPreviewItem(usize),
    EditPoolItem(usize),
    EditGallery,
    EditUnlock,
    EditMoveMedia,
    EditSwapSliders,
    EditMoveSliders,
    EditApply,
    EditCancel,
    EditOpenBarSettings,
}

pub const CONTROL_CENTER_EDIT_WIDTH_DIP: f32 = 680.0;
pub const CONTROL_CENTER_EDIT_HEIGHT_DIP: f32 = 540.0;

#[derive(Debug, Clone)]
pub struct CcTileVisual {
    pub id: String,
    pub glyph: String,
    pub label: String,
    pub subtitle: String,
    pub active: bool,
}

pub struct ControlCenterSubpageVisual<'a> {
    pub progress: f32,
    pub source_tile_idx: usize,
    pub source_title_x: f32,
    pub source_title_y: f32,
    pub header_title: &'a str,
    pub footer_label: &'a str,
    pub master_toggle: Option<bool>,
    pub loading: bool,
    pub empty_label: &'a str,
    pub items: &'a [QuickListItemVisual],
    pub hovered_action: QuickListAction,
    pub pressed: bool,
    pub scroll_y_dip: f32,
    pub status_banner: Option<(&'a str, bool)>,
    pub wifi_form: Option<&'a QuickListWifiFormVisual>,
    pub adapter_dd: Option<&'a QuickListAdapterDropdownVisual>,
    pub scan_phase: f32,
    pub toggle_anim_t: f32,
    pub ripples: &'a crate::RipplePool,
    pub scrollbar_alpha: f32,
    pub top_toast: Option<(&'a str, bool, f32)>,
}

#[derive(Debug, Clone, Default)]
pub struct ControlCenterEditVisual {
    pub nav: CenterNav,
    pub active: bool,

    pub live: Option<ControlLayout>,
    pub save_error: bool,
    pub live_tiles: Vec<CcTileVisual>,
    pub sliders: Vec<(String, f32)>,
    pub sound: (f32, bool),
    pub media: (String, bool),
    pub tile_positions: Vec<(String, f32, f32)>,
    pub cc_grid_items: Vec<(String, String, String)>, // (id, glyph, label)
    pub cc_pool_items: Vec<(String, String, String)>, // (id, glyph, label)
    pub cc_insert_slot: Option<usize>,

    pub preview_items: Vec<(String, String)>,
    pub available_items: Vec<(String, String)>,
    pub insert_slot: Option<usize>,

    pub dragging_id: Option<String>,
    pub dragging_label: String,
    pub drag_pos_dip: Option<(f32, f32)>,
    pub fly_ghost: Option<(String, f32, f32, f32, f32)>,
    pub preview_scroll_x: f32,
    pub expand_t: f32,
}

impl ControlCenterEditVisual {
    pub fn layout(&self, w: f32, h: f32) -> EditLayout {
        self.live
            .map(|l| EditLayout::inplace(l, self.nav.unlocked).with_gallery(h,self.cc_pool_items.len(),&self.nav))
            .unwrap_or_else(|| {
                EditLayout::new(
                    w,
                    h,
                    self.cc_grid_items.len(),
                    self.cc_pool_items.len(),
                    self.preview_scroll_x,
                )
            })
    }
    // 直接复用 Studio 磁贴板的逐项弹簧，滚动偏移不参与弹簧计算。
    pub fn sync_board(&mut self, board: &mut crate::LumaReorderBoard, w: f32, h: f32) {
        let mut active = self.cc_grid_items.clone();
        if self.live.is_none_or(|l|l.board.is_none()) && let (Some(id), Some(slot)) = (&self.dragging_id, self.cc_insert_slot) {
            let item = active
                .iter()
                .position(|v| &v.0 == id)
                .map(|i| active.remove(i))
                .or_else(|| self.cc_pool_items.iter().find(|v| &v.0 == id).cloned());
            if let Some(item) = item
                && active.len() < BASE
            {
                active.insert(slot.min(active.len()), item);
            }
        }
        let layout = if let Some(mut l) = self.live {
            l.scroll = 0.0;
            if let Some(id) = self.dragging_id.as_ref()
                && let Some(old) = self.cc_grid_items.iter().position(|v| &v.0 == id)
                && let Some(new) = active.iter().position(|v| &v.0 == id)
            {
                if old < new {
                    l.sizes[old..=new].rotate_left(1);
                } else {
                    l.sizes[new..=old].rotate_right(1);
                }
            }
            EditLayout::inplace(l, self.nav.unlocked)
        } else {
            EditLayout::new(w, h, active.len(), self.cc_pool_items.len(), 0.0)
        };
        let mut old = std::mem::take(&mut board.active_items);
        old.append(&mut board.pool_items);
        board.columns = layout.cols;
        board.edit_mode = true;
        self.tile_positions.clear();
        for (pool, items) in [(false, &active), (true, &self.cc_pool_items)] {
            if pool && self.live.is_some() {
                continue;
            }
            for (i, (id, glyph, label)) in items.iter().enumerate() {
                if pool && active.iter().any(|v| &v.0 == id) {
                    continue;
                }
                let mut tile = old
                    .iter()
                    .position(|t| &t.id == id)
                    .map(|j| old.swap_remove(j))
                    .unwrap_or_else(|| {
                        crate::LumaTileItem::new(id, label, glyph, crate::Rgba::from_u8(0, 0, 0, 0))
                    });
                let r = layout.cell(i, pool);
                if self.dragging_id.as_ref() == Some(id)
                    && let Some((x, y)) = self.drag_pos_dip
                {
                    tile.snap_to(x - r.w * 0.5, y + self.preview_scroll_x - r.h * 0.5);
                } else {
                    tile.fly_to(r.x, r.y);
                }
                self.tile_positions.push((
                    id.clone(),
                    tile.x_spring.value,
                    tile.y_spring.value - self.preview_scroll_x,
                ));
                if pool {
                    board.pool_items.push(tile);
                } else {
                    board.active_items.push(tile);
                }
            }
        }
    }
}

pub fn control_center_vertical_brightness_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let pad = CONTROL_CENTER_PAD_DIP;
    let gap = 8.0f32;
    let col_w = (width_dip - pad * 2.0 - gap * 3.0) / 4.0;
    let l = pad + 2.0 * (col_w + gap);
    (l, 120.0, l + col_w, 232.0)
}

pub fn control_center_vertical_volume_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let pad = CONTROL_CENTER_PAD_DIP;
    let gap = 8.0f32;
    let col_w = (width_dip - pad * 2.0 - gap * 3.0) / 4.0;
    let l = pad + 3.0 * (col_w + gap);
    (l, 120.0, l + col_w, 232.0)
}

pub fn compute_cc_desktop_layout_dip(
    tile_count: usize,
    ddc_slider_count: usize,
    show_media_card: bool,
) -> (f32, f32) {
    let grid_h = ControlLayout::grid_height(CONTROL_CENTER_WIDTH_DIP, tile_count);

    let sliders_h = (ddc_slider_count as f32) * 44.0 + 44.0;
    let main_h = 54.0 + grid_h + 10.0 + sliders_h + 50.0;
    let total_h = if show_media_card {
        main_h + 10.0 + 62.0
    } else {
        main_h
    };
    (main_h, total_h)
}

use crate::RectF;
pub mod grid;
mod navigation;
pub mod popup_ink;
#[cfg(windows)]
pub mod volume;
pub use navigation::{Gallery, CenterNav, CenterPage, EditLayout, KeyAction};

#[derive(Debug, Clone, Copy)]
pub struct ControlLayout {
    pub detail:Option<usize>,
    pub board:Option<grid::Board>,
    pub sizes: [u8; BASE],
    pub modules: u8,
    pub width: f32,
    pub height: f32,
    pub tiles: usize,
    pub monitors: usize,
    pub bottom: bool,
    pub main_h: f32,
    pub main_y: f32,
    pub media_y: Option<f32>,
    pub scroll: f32,
    pub max_scroll: f32,
    pub columns: usize,
    pub audio_unavailable: bool,
    pub media_disabled: [bool; 3],
}

/// 紧凑卡片的图标、箭头、标题共用同一套坐标。二级入口只占上排。
#[derive(Clone, Copy)]
struct CompactTile {
    icon: (f32, f32),
    title: RectF,
    subtitle: Option<RectF>,
    arrow: RectF,
}

fn compact_tile(r: RectF, split: bool) -> Option<CompactTile> {
    if r.w >= 114. { return None; }
    let tall = r.h > 88.;
    let mid = r.x + r.w * 0.5;
    let gap = if split { (r.w * 0.19).clamp(12., 17.) } else { 0. };
    let cy = r.y + r.h * 0.5 - if tall { 20. } else { 10. };
    let title = RectF::new(r.x + 3., cy + if tall { 16. } else { 12. }, (r.w-6.).max(1.), 19.);
    Some(CompactTile {
        icon: (mid-gap, cy),
        title,
        subtitle: tall.then(|| RectF::new(title.x, title.bottom(), title.w, 17.)),
        arrow: RectF::new(mid+gap-14., cy-12., 28., 24.),
    })
}

fn detail_target(r: RectF) -> RectF {
    if let Some(tile)=compact_tile(r,true) { return tile.arrow; }
    if r.h>88. && (r.w < 211. || r.h > r.w * 0.8) {
        return RectF::new(r.right()-31., r.y+2., 29., 29.);
    }
    RectF::new(r.right()-29.,r.y,29.,r.h)
}

pub fn tile_has_subpage(id: &str) -> bool {
    matches!(
        id,
        "wifi" | "bluetooth" | "ethernet" | "usb" | "project" | "cast" | "accessibility"
    )
}

impl ControlLayout {
    pub fn new(
        width: f32,
        height: f32,
        tiles: usize,
        monitors: usize,
        media: bool,
        bottom: bool,
    ) -> Self {
        Self::configured(width, height, tiles, monitors, media, bottom, [0; BASE], 0)
    }
    fn configured(
        width: f32,
        height: f32,
        tiles: usize,
        monitors: usize,
        media: bool,
        bottom: bool,
        sizes: [u8; BASE],
        modules: u8,
    ) -> Self {
        let columns = Self::columns_for(width);
        let wanted = Self::sized_height(width, tiles, monitors, false, sizes, modules);
        let pin_media = media && height >= 210.0 && width >= 170.0;
        let main_h = wanted.min(if pin_media { height - 72.0 } else { height });
        let media_first = bottom ^ (modules & 1 != 0);
        let main_y = if pin_media && media_first {
            height - main_h
        } else if pin_media {
            0.0
        } else if bottom {
            height - main_h
        } else {
            0.0
        };
        let media_y = pin_media.then_some(if media_first {
            main_y - 72.0
        } else {
            main_h + 10.0
        });
        Self {
            width,
            height,
            sizes,
            modules,
            detail:None,board:None,
            tiles: tiles.min(BASE),
            monitors,
            bottom,
            main_h,
            main_y,
            media_y,
            scroll: 0.0,
            columns,
            max_scroll: (wanted - main_h).max(0.0),
            audio_unavailable: false,
            media_disabled: [false; 3],
        }
    }
    fn columns_for(width: f32) -> usize {
        if width < 330.0 { 1 } else { 2 }
    }
    pub fn full_height(width: f32, tiles: usize, monitors: usize, media: bool) -> f32 {
        Self::sized_height(width, tiles, monitors, media, [0; BASE], 0)
    }
    fn quick_columns(width: f32) -> usize {
        if width >= 350.0 {
            4
        } else if width >= 270.0 {
            3
        } else {
            2
        }
    }
    fn grid_height(width: f32, tiles: usize) -> f32 {
        Self::pack(width, tiles, 0, [0; BASE], 0).2
    }
    pub fn sized_height(
        width: f32,
        tiles: usize,
        monitors: usize,
        media: bool,
        sizes: [u8; BASE],
        modules: u8,
    ) -> f32 {
        114.0
            + Self::pack(width, tiles, monitors, sizes, modules).2
            + (monitors + 1) as f32 * 44.0
            + if media { 72.0 } else { 0.0 }
    }
    pub fn size(sizes: [u8; BASE], i: usize) -> u8 {
        match sizes.get(i).copied().unwrap_or(0) {
            n @ 1..=3 => n,
            _ if i < 2 => 2,
            _ => 1,
        }
    }
    // 宽卡占半行，大卡独占一行，滚动、绘制、键盘与拖动共享同一份格位。
    fn pack(
        width: f32,
        tiles: usize,
        monitors: usize,
        sizes: [u8; BASE],
        modules: u8,
    ) -> ([RectF; BASE], f32, f32) {
        let n = tiles.min(BASE);
        let boundary = match (modules >> 2) & 3 {
            1 => 0,
            2 => n,
            _ => n.min(2),
        };
        let cols = Self::quick_columns(width);
        let mut cells = [RectF::default(); BASE];
        let mut y = 0.0;
        let mut slider = 0.0;
        for (start, end) in [(0, boundary), (boundary, n)] {
            let mut i = start;
            while i < end {
                let mut used = 0;
                let mut row = 0.0f32;
                while i < end {
                    let size = Self::size(sizes, i);
                    let span = match size {
                        1 => 1,
                        2 if cols == 4 => 2,
                        _ => cols,
                    };
                    if used + span > cols {
                        break;
                    }
                    let pitch = (width - 2.0 * CONTROL_CENTER_PAD_DIP + 8.0) / cols as f32;
                    let h = match size {
                        1 => 74.0,
                        2 => 52.0,
                        _ => 92.0,
                    };
                    cells[i] = RectF::new(
                        CONTROL_CENTER_PAD_DIP + pitch * used as f32,
                        y,
                        pitch * span as f32 - 8.0,
                        h,
                    );
                    used += span;
                    row = row.max(h + 8.0);
                    i += 1;
                }
                y += row;
            }
            if start == 0 && end == boundary && slider == 0.0 {
                slider = y + 28.0;
                y += (monitors + 1) as f32 * 44.0 + 18.0;
            }
        }
        (
            cells,
            slider,
            y - (monitors + 1) as f32 * 44.0 - 18.0 + 10.0,
        )
    }
    pub fn with_nav(mut self, nav: &CenterNav) -> Self {
        self = Self::configured(
            self.width,
            self.height,
            self.tiles,
            self.monitors,
            self.media_y.is_some(),
            self.bottom,
            nav.sizes,
            nav.modules,
        );
        if let Some(b)=nav.board {
            self.board=Some(b);
            let wanted=68.+b.height();
            let media=self.media_y.is_some();
            self.main_h=wanted.min(self.height-if media{72.}else{0.});
            self.max_scroll=(wanted-self.main_h).max(0.);
            let first=self.bottom^(self.modules&1!=0);
            self.main_y=if if media{first}else{self.bottom}{self.height-self.main_h}else{0.};
            self.media_y=media.then_some(if first{self.main_y-72.}else{self.main_h+10.});
        }
        if let (Some(i),Some(mut b))=(nav.detail,self.board) && i<=self.monitors
            && b.cells.get(i+BASE).is_some_and(|c|c.small()){
            self.detail=Some(i);
            self.tiles=0;
            self.main_h=self.height;
            self.main_y=0.;
            self.media_y=None;
            b.cells.fill(Default::default());
            b.rows=1;
            b.cells[i+BASE]=grid::Cell{w:b.cols,h:1,..Default::default()};
            self.board=Some(b);
            self.max_scroll=0.;
        }
        self.scroll = nav.offset(self.max_scroll);
        self.audio_unavailable = nav.audio_unavailable;
        self.media_disabled = nav.media_disabled;
        self
    }
    pub fn viewport(self) -> RectF {
        RectF::new(
            0.0,
            self.main_y + if self.bottom || self.board.is_some() { 0.0 } else { 46.0 },
            self.width,
            (self.main_h - 46.0).max(0.0),
        )
    }
    pub fn header(self) -> f32 {
        if self.bottom || self.board.is_some() {
            self.main_y + self.main_h - 42.0
        } else {
            self.main_y + 12.0
        }
    }
    pub fn shift(self) -> f32 {
        (if self.bottom || self.board.is_some() {
            self.main_y - 42.0
        } else {
            self.main_y
        }) - self.scroll
    }
    pub fn tile(self, i: usize) -> RectF {
        if self.detail.is_some_and(|idx|idx+BASE==i){
            let view=self.viewport();
            let h=(view.h-58.).clamp(76.,280.);
            return RectF::new(CONTROL_CENTER_PAD_DIP,view.y+(view.h-h-38.).max(0.)*0.5,self.width-2.*CONTROL_CENTER_PAD_DIP,h)
        }
        if let Some(b)=self.board{return b.rect(i).translate(0.,self.shift()+54.)}
        Self::pack(
            self.width,
            self.tiles,
            self.monitors,
            self.sizes,
            self.modules,
        )
        .0[i.min(BASE-1)]
        .translate(0.0, self.shift() + 54.0)
    }
    pub fn level_ratio(self,i:usize,x:f32,y:f32)->f32{
        let r=self.slider(i);
        if self.board.is_some_and(|b|b.presentation(i+BASE).vertical()){
            ((r.bottom()-y)/r.h.max(1.)).clamp(0.,1.)
        }else{((x-r.x)/r.w.max(1.)).clamp(0.,1.)}
    }
    pub fn slider(self, i: usize) -> RectF {
        if let Some(b)=self.board{
            let r=self.tile(i+BASE);
            let c=b.presentation(i+BASE);
            if c.w==0||c.small()||c.fill(){return r}
            if self.detail==Some(i){return RectF::new(r.x+18.,r.y+r.h*0.76-11.,r.w-36.,22.)}
            return if c.vertical(){RectF::new(r.x+r.w*0.5-12.,r.y+48.,24.,(r.h-64.).max(1.))}
                else{RectF::new(r.x+12.,r.y+r.h*0.76-11.,r.w-24.,22.)}
        }
        let slot = if self.modules & 2 == 0 {
            i
        } else if i == self.monitors {
            0
        } else {
            i + 1
        };
        let y = self.shift()
            + 54.0
            + Self::pack(
                self.width,
                self.tiles,
                self.monitors,
                self.sizes,
                self.modules,
            )
            .1
            + slot as f32 * 44.0;
        RectF::new(20.0, y, (self.width - 40.0).max(40.0), 22.0)
    }
    pub fn footer_y(self) -> f32 {
        if let Some(i)=self.detail{return self.tile(BASE+i).bottom()+6.}
        if let Some(b)=self.board{return self.shift()+66.+b.height()}
        self.shift()
            + Self::sized_height(
                self.width,
                self.tiles,
                self.monitors,
                false,
                self.sizes,
                self.modules,
            )
            - 42.0
    }
    pub fn media_button(self, i: usize) -> RectF {
        RectF::new(
            self.width - CONTROL_CENTER_PAD_DIP - 92.0 + i as f32 * 32.0,
            self.media_y.unwrap_or(0.0) + 16.0,
            28.0,
            30.0,
        )
    }
    pub fn ratio(self, x: f32) -> f32 {
        let s = self.slider(0);
        ((x - s.x) / s.w).clamp(0.0, 1.0)
    }
    pub fn utility_buttons(self)->[RectF;2]{
        let w=((self.width-2.*CONTROL_CENTER_PAD_DIP-76.)*0.5).clamp(1.,116.);
        [RectF::new(CONTROL_CENTER_PAD_DIP,self.header(),w,30.),RectF::new(CONTROL_CENTER_PAD_DIP+w+4.,self.header(),w,30.)]
    }
    fn all_controls(self) -> Vec<(ControlCenterAction, RectF, f32)> {
        use ControlCenterAction as A;
        let end = self.width - CONTROL_CENTER_PAD_DIP;
        let mut v = Vec::with_capacity(self.tiles * 2 + self.monitors + 10);
        v.push((
            A::OpenSearch,
            RectF::new(end - 64.0, self.header(), 30.0, 30.0),
            9.0,
        ));
        v.push((
            A::ToggleEditMode,
            RectF::new(end - 30.0, self.header(), 30.0, 30.0),
            9.0,
        ));
        if self.detail.is_some(){
            v.clear();
            v.push((A::LevelPage(None),RectF::new(CONTROL_CENTER_PAD_DIP,self.header(),76.,30.),9.));
        }
        for i in 0..self.tiles {
            v.push((A::CcGridTile(i), self.tile(i), 12.0));
        }
        if let Some(b)=self.board{
            for i in 0..=self.monitors{
                let c=b.presentation(BASE+i);
                if c.w==0{continue}
                let r=self.tile(BASE+i);
                if c.small(){v.push((A::LevelPage(Some(i)),r,9.));continue;}
                let a=if i==self.monitors{A::VolumeSlider(0.)}else{A::MonitorBrightnessSlider(i,0.)};
                if i==self.monitors && !c.small() && !c.vertical(){
                    v.push((A::ToggleVolumeMute,RectF::new(r.x,r.y,40.,32.),8.));
                    v.push((A::OpenVolumeMixer,RectF::new(r.right()-56.,r.y,56.,32.),8.));
                }
                v.push((a,if c.fill()||c.small(){r}else{self.slider(i)},10.));
            }
        }else{
        for i in 0..self.monitors {
            v.push((A::MonitorBrightnessSlider(i, 0.0), self.slider(i), 10.0));
        }
        let vol = self.slider(self.monitors);
        v.push((
            A::ToggleVolumeMute,
            RectF::new(CONTROL_CENTER_PAD_DIP, vol.y - 18.0, 90.0, 18.0),
            8.0,
        ));
        v.push((
            A::OpenVolumeMixer,
            RectF::new(end - 72.0, vol.y - 18.0, 72.0, 18.0),
            8.0,
        ));
        v.push((A::VolumeSlider(0.0), vol, 10.0));
        }
        let [settings,lock]=self.utility_buttons();
        v.push((A::OpenSystemSettings,settings,9.));
        v.push((A::LockScreen,lock,9.));
        if self.detail.is_some(){v.retain(|(a,_,_)|!matches!(a,A::OpenSystemSettings|A::LockScreen));}
        if self.audio_unavailable {
            v.retain(|(a, _, _)| !matches!(a, A::VolumeSlider(_) | A::ToggleVolumeMute));
        }
        if self.media_y.is_some() {
            for (i, act) in [A::MediaPrev, A::MediaPlayPause, A::MediaNext]
                .into_iter()
                .enumerate()
            {
                if !self.media_disabled[i] {
                    v.push((act, self.media_button(i), 8.0));
                }
            }
        }
        v
    }
    pub fn controls(self) -> Vec<(ControlCenterAction, RectF, f32)> {
        self.page(&[]).visible()
    }
    pub fn hit(self, x: f32, y: f32) -> Option<(ControlCenterAction, RectF, f32)> {
        use ControlCenterAction as A;
        if !(0.0..self.width).contains(&x) || !(0.0..self.height).contains(&y) {
            return None;
        }
        let (action, r, radius) = self
            .controls()
            .into_iter()
            .find(|(_, r, _)| r.contains(x, y))?;
        let action = match action {
            A::CcGridTile(i) if self.board.is_none_or(|b| b.split.get(i).copied().unwrap_or(false))
                && detail_target(self.tile(i)).contains(x,y) => A::CcTileArrow(i),
            A::VolumeSlider(_) => A::VolumeSlider(self.level_ratio(self.monitors,x,y)),
            A::MonitorBrightnessSlider(i, _) => A::MonitorBrightnessSlider(i, self.level_ratio(i,x,y)),
            other => other,
        };
        Some((action, r, radius))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn cc_tile_title_pos_dip(
    idx: usize,
    w: f32,
    h: f32,
    tiles: usize,
    monitors: usize,
    media: bool,
    bottom: bool,
) -> (f32, f32) {
    let r = ControlLayout::new(w, h, tiles, monitors, media, bottom).tile(idx);
    if idx < 2 {
        (r.x + 42.0, r.y + 8.0)
    } else {
        (r.x + 6.0, r.y + 53.0)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_control_center_modular_ex(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    _tab: u8,
    tiles: usize,
    monitors: usize,
    media: bool,
    bottom: bool,
) -> ControlCenterAction {
    ControlLayout::new(w, h, tiles, monitors, media, bottom)
        .hit(x, y)
        .map(|v| v.0)
        .unwrap_or(ControlCenterAction::None)
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_control_center_modular(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tab: u8,
    tiles: usize,
    monitors: usize,
    media: bool,
) -> ControlCenterAction {
    hit_test_control_center_modular_ex(x, y, w, h, tab, tiles, monitors, media, false)
}

#[allow(clippy::too_many_arguments)]
pub fn cc_hit_surface_dip(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    _tab: u8,
    tiles: usize,
    monitors: usize,
    media: bool,
    bottom: bool,
) -> Option<(f32, f32, f32, f32, f32)> {
    ControlLayout::new(w, h, tiles, monitors, media, bottom)
        .hit(x, y)
        .map(|(_, r, b)| (r.x, r.y, r.w, r.h, b))
}

pub fn brightness_commit(
    dragging: bool,
    monitor: Option<usize>,
    merge: bool,
    ratio: f32,
) -> Option<(Option<usize>, f32)> {
    if !dragging {
        return None;
    }
    Some((
        if merge { None } else { Some(monitor?) },
        ratio.clamp(0.0, 1.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tile157_arrow_never_steals_title_or_toggle() {
        use ControlCenterAction::{CcTileArrow,CcGridTile};
        let sample = compact_tile(RectF::new(0.,0.,80.,54.),true).unwrap();
        assert!(sample.title.w >= 72. && sample.arrow.bottom() <= sample.title.y);
        for id in ["accessibility", "wifi", "night_light"] {
            for (w,h) in [(1,1),(1,2),(2,1),(2,2),(4,1),(4,2)] {
                let mut nav=CenterNav::default();
                let mut saved=grid::Saved::default();
                saved.insert(id.into(),[0,0,w,h,0]);
                nav.board=Some(grid::Board::resolve(372., &[id.into()], &[], &saved, [0;BASE],0,false));
                let l=ControlLayout::new(372.,480.,1,0,false,false).with_nav(&nav);
                let r=l.tile(0);
                let arrow=detail_target(r);
                let hit=|x,y|l.hit(x,y).unwrap().0;
                let split=tile_has_subpage(id);
                assert_eq!(hit(arrow.x+arrow.w*0.5,arrow.y+arrow.h*0.5),if split{CcTileArrow(0)}else{CcGridTile(0)});
                if split {
                    assert_eq!(l.page(&[0]).focus_rect(Some(CcTileArrow(0))).unwrap().0,arrow);
                }
                if let Some(slots)=compact_tile(r,split) {
                    assert_eq!(hit(slots.icon.0,slots.icon.1),CcGridTile(0));
                    assert_eq!(hit(slots.title.right()-2.,slots.title.y+2.),CcGridTile(0));
                }
            }
        }
    }

    #[test]
    fn volume_and_individual_drag_never_broadcast_brightness() {
        assert_eq!(brightness_commit(false, Some(0), true, 0.6), None);
        assert_eq!(
            brightness_commit(true, Some(1), false, 0.7),
            Some((Some(1), 0.7))
        );
        assert_eq!(brightness_commit(true, None, false, 0.3), None);
        assert_eq!(brightness_commit(true, None, true, 0.8), Some((None, 0.8)));
    }
    #[test]
    fn independent_media_targets_and_slider_geometry() {
        use ControlCenterAction::*;
        for bottom in [true, false] {
            let height = compute_cc_desktop_layout_dip(8, 2, true).1;
            let layout = ControlLayout::new(372.0, height, 8, 2, true, bottom);
            for (i, a) in [MediaPrev, MediaPlayPause, MediaNext].iter().enumerate() {
                let r = layout.media_button(i);
                assert_eq!(layout.hit(r.x + 12.0, r.y + 15.0).unwrap().0, *a);
                assert!(layout.hit(r.x + 12.0, r.y - 4.0).is_none());
            }
            let r = layout.slider(2);
            assert_eq!(
                layout.hit(r.x + r.w * 0.5, r.y + 8.0).unwrap().0,
                VolumeSlider(0.5)
            );
            assert!(layout.hit(-1.0, layout.footer_y() + 3.0).is_none());
            assert!(layout.hit(370.0, layout.footer_y() + 3.0).is_none());
        }
    }
    #[test]
    fn narrow_viewport_clips_body_and_keeps_media() {
        let layout = ControlLayout::new(300.0, 300.0, 12, 2, true, true);
        assert!(layout.media_y.is_some());
        assert!(
            layout
                .controls()
                .iter()
                .all(|(_, r, _)| r.bottom() <= 300.0)
        );
    }
}
pub fn compute_cc_edit_preview_max_scroll(width_dip: f32, count: usize) -> f32 {
    let pad = CONTROL_CENTER_PAD_DIP;
    let right_l = width_dip * 0.5 + 8.0;
    let avail_w = (width_dip - pad - 6.0 - (right_l + 6.0)).max(80.0);
    if count == 0 {
        return 0.0;
    }
    let pill_w = 52.0f32;
    let gap = 5.0f32;
    let total_w = pill_w * (count as f32) + gap * (count.saturating_sub(1) as f32);
    (total_w - avail_w).max(0.0)
}

pub fn compute_cc_edit_preview_rects(
    width_dip: f32,
    count: usize,
    scroll_x: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let pad = CONTROL_CENTER_PAD_DIP;
    let right_l = width_dip * 0.5 + 8.0;
    let strip_l = right_l + 6.0;
    let strip_r = width_dip - pad - 6.0;
    let avail_w = (strip_r - strip_l).max(80.0);
    if count == 0 {
        return Vec::new();
    }
    let pill_w = 52.0f32;
    let gap = 5.0f32;
    let total_w = pill_w * (count as f32) + gap * (count.saturating_sub(1) as f32);
    let max_s = (total_w - avail_w).max(0.0);
    let sx = scroll_x.clamp(0.0, max_s);
    let start_x = if total_w <= avail_w {
        strip_r - total_w
    } else {
        strip_l - sx
    };
    let mut rects = Vec::with_capacity(count);
    for i in 0..count {
        let l = start_x + (i as f32) * (pill_w + gap);
        rects.push((l, 77.0, l + pill_w, 105.0));
    }
    rects
}

pub fn compute_cc_edit_insert_slot(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    preview_count: usize,
    scroll_x: f32,
) -> Option<usize> {
    let right_l = width_dip * 0.5 + 4.0;
    if y_dip < 62.0
        || y_dip > 124.0
        || x_dip < right_l
        || x_dip > width_dip - CONTROL_CENTER_PAD_DIP
    {
        return None;
    }
    let rects = compute_cc_edit_preview_rects(width_dip, preview_count, scroll_x);
    if rects.is_empty() {
        return Some(0);
    }
    for (i, &(l, _, r, _)) in rects.iter().enumerate() {
        let mid = (l + r) * 0.5;
        if x_dip < mid {
            return Some(i);
        }
    }
    Some(preview_count)
}

pub fn compute_cc_edit_grid_slot(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    cc_count: usize,
) -> Option<usize> {
    EditLayout::new(width_dip, CONTROL_CENTER_EDIT_HEIGHT_DIP, cc_count, 0, 0.0).slot(x_dip, y_dip)
}

pub fn hit_test_control_center_edit(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    edit: &ControlCenterEditVisual,
) -> ControlCenterAction {
    edit.layout(width_dip, height_dip)
        .hit(x_dip, y_dip)
        .map_or(ControlCenterAction::None, |v| v.0)
}

#[derive(Debug, Clone, Default)]
pub struct ControlCenterExtras {
    pub nav: CenterNav,
    pub wifi_ssid: String,
    pub bt_device: String,
    pub airplane_mode: bool,
    pub energy_saver: bool,
    pub live_captions: bool,
    pub night_light: bool,
    pub hotspot_active: bool,
    pub nearby_sharing: bool,
    pub media_label: String,
}

impl ControlCenterAction {
    pub const fn pin_id(self) -> Option<&'static str> {
        match self {
            Self::OpenNetworkSettings => Some("wifi"),
            Self::OpenBluetoothSettings => Some("bluetooth"),
            Self::ToggleMicMute => Some("mic"),
            Self::CycleTheme => Some("theme"),
            Self::CycleDockStyle => Some("dock"),
            Self::QuickSnip => Some("snip"),
            Self::OpenNightLight => Some("night"),
            Self::OpenDisplaySettings => Some("display"),
            Self::OpenSystemSettings => Some("settings"),
            _ => None,
        }
    }
}

pub const CONTROL_CENTER_WIDTH_DIP: f32 = 372.0;
pub const CONTROL_CENTER_TIER2_DY: f32 = 0.0;
pub const CONTROL_CENTER_HEIGHT_DIP: f32 = 544.0;
pub const CONTROL_CENTER_MEDIA_EXTRA_H_DIP: f32 = 0.0;
pub const CONTROL_CENTER_PAD_DIP: f32 = 14.0;

pub fn cc_edit_hit_surface_dip(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    cc_grid_len: usize,
    cc_pool_len: usize,
    scroll_y_dip: f32,
) -> Option<(f32, f32, f32, f32, f32)> {
    EditLayout::new(
        width_dip,
        height_dip,
        cc_grid_len,
        cc_pool_len,
        scroll_y_dip,
    )
    .hit(x_dip, y_dip)
    .map(|(_, r, rad)| (r.x, r.y, r.w, r.h, rad))
}

#[cfg(windows)]
pub mod view;

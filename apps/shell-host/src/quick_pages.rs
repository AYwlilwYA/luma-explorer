//! 仅在同一次控制中心会话中保留子页面。关闭时释放草稿，不落盘。
use platform_win32::QuickFlyoutEntry;
use shell_core::SpringValue;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum QuickListMode {
    Wifi,
    Ethernet,
    NetworkDual,
    Usb,
    Bluetooth,
    Ime,
    Accessibility,
    Project,
    Cast,
}

#[derive(Clone)]
pub(super) struct WifiFormState {
    pub(super) ssid: String,
    pub(super) password: String,
    pub(super) auth_alg: String,
    pub(super) cipher_alg: String,
    pub(super) is_hidden: bool,
    pub(super) focus_field: u8,
    pub(super) show_password: bool,
    pub(super) auto_connect: bool,
    pub(super) anchor_item_idx: Option<usize>,
}

impl WifiFormState {
    pub(super) fn protocol_label(&self) -> &'static str {
        match self.auth_alg.as_str() {
            "WPA3SAE" => "WPA3-个人",
            "open" => "开放网络（无密码）",
            _ => "WPA2-个人",
        }
    }
    pub(super) fn needs_password(&self) -> bool {
        self.auth_alg != "open"
    }
    pub(super) fn cycle_protocol(&mut self) {
        match self.auth_alg.as_str() {
            "WPA2PSK" => {
                self.auth_alg = "WPA3SAE".to_string();
                self.cipher_alg = "AES".to_string();
            }
            "WPA3SAE" => {
                self.auth_alg = "open".to_string();
                self.cipher_alg = "none".to_string();
                if self.focus_field == 1 {
                    self.focus_field = 0;
                }
            }
            _ => {
                self.auth_alg = "WPA2PSK".to_string();
                self.cipher_alg = "AES".to_string();
            }
        }
    }
}

pub(super) struct Update {
    pub(super) bt_radio: Option<bool>,
    pub(super) scanning:bool,
    pub(super) mode: QuickListMode,
    pub(super) items: Vec<QuickFlyoutEntry>,
    pub(super) adapters: Vec<String>,
    pub(super) selected_adapter: Option<usize>,
}

pub(super) struct Page {
    pub(super) mode: QuickListMode,
    pub(super) items: Vec<QuickFlyoutEntry>,
    pub(super) scroll_y: f32,
    pub(super) scroll_target_y: f32,
    pub(super) scroll_spring: SpringValue,
    pub(super) scrollbar_alpha: f32,
    pub(super) wifi_form: Option<WifiFormState>,
    pub(super) form_spring: SpringValue,
    pub(super) closing_wifi_form: bool,
    pub(super) wifi_adapters: Vec<String>,
    pub(super) selected_wifi_adapter_idx: Option<usize>,
    pub(super) adapter_dropdown_open: bool,
    pub(super) adapter_dropdown_spring: SpringValue,
    pub(super) scan_phase: f32,
    pub(super) toggle_spring: SpringValue,
    pub(super) selected_wifi_id: Option<String>,
    pub(super) prev_selected_wifi_id: Option<String>,
    pub(super) expand_spring: SpringValue,
    pub(super) prev_expand_spring: SpringValue,
    pub(super) status_toast: Option<(String, bool, f32)>,
    pub(super) scroll_overscroll: SpringValue,
    pub(super) kb_focus_idx: Option<usize>,
}
impl Page {
    fn new(mode: QuickListMode) -> Self {
        Self {
            mode,
            items: vec![],
            scroll_y: 0.0,
            scroll_target_y: 0.0,
            scroll_spring: SpringValue::scroll(0.0),
            scrollbar_alpha: 0.0,
            wifi_form: None,
            form_spring: SpringValue::snappy(0.0),
            closing_wifi_form: false,
            wifi_adapters: Vec::new(),
            selected_wifi_adapter_idx: None,
            adapter_dropdown_open: false,
            adapter_dropdown_spring: SpringValue::snappy(0.0),
            scan_phase: 0.0,
            toggle_spring: SpringValue::snappy(1.0),
            selected_wifi_id: None,
            prev_selected_wifi_id: None,
            expand_spring: SpringValue::snappy(0.0),
            prev_expand_spring: SpringValue::snappy(0.0),
            status_toast: None,
            scroll_overscroll: SpringValue::snappy(0.0),
            kb_focus_idx: None,
        }
    }

    pub(super) fn clamp_scroll(&mut self, max: f32) {
        self.scroll_target_y = self.scroll_target_y.clamp(0., max);
        self.scroll_y = self.scroll_y.clamp(0., max);
        if self.scroll_spring.value != self.scroll_y {
            self.scroll_spring.snap(self.scroll_y);
        }
        self.scroll_spring.set_target(self.scroll_target_y);
    }

    pub(super) fn auto_refreshable(&self) -> bool {
        matches!(self.mode, QuickListMode::Wifi | QuickListMode::NetworkDual)
            && self.wifi_form.is_none()
            && !self.adapter_dropdown_open
    }

    pub(super) fn rows_changed(&self, update: &Update) -> bool {
        self.wifi_adapters != update.adapters
            || self
                .items
                .iter()
                .map(|r| &r.id)
                .ne(update.items.iter().map(|r| &r.id))
    }

    pub(super) fn conceal(&mut self) {
        if let Some(f) = &mut self.wifi_form {
            f.show_password = false;
        }
    }

    pub(super) fn apply_update(&mut self, update: Update) {
        let old = self
            .wifi_adapters
            .get(self.selected_wifi_adapter_idx.unwrap_or(0));
        if old.is_some() && old != update.adapters.get(update.selected_adapter.unwrap_or(0)) {
            self.wifi_form = None;
            self.closing_wifi_form = false;
            self.form_spring.snap(0.);
            self.selected_wifi_id = None;
            self.expand_spring.snap(0.);
        }
        self.wifi_adapters = update.adapters;
        self.selected_wifi_adapter_idx = update.selected_adapter;
        self.replace_rows(update.items);
    }

    pub(super) fn replace_rows(&mut self, items: Vec<QuickFlyoutEntry>) {
        // 扫描期间信号强弱可能引起重排，表单和焦点跟随设备。
        let remap = |idx: usize| {
            let id = &self.items.get(idx)?.id;
            items.iter().position(|item| &item.id == id)
        };
        self.kb_focus_idx = self.kb_focus_idx.and_then(remap);
        if let Some(form) = &mut self.wifi_form
            && let Some(idx) = form.anchor_item_idx
        {
            if let Some(next) = remap(idx) {
                form.anchor_item_idx = Some(next);
            } else {
                self.wifi_form = None;
                self.closing_wifi_form = false;
                self.form_spring.snap(0.);
            }
        }
        if self
            .selected_wifi_id
            .as_ref()
            .is_some_and(|id| !items.iter().any(|row| &row.id == id))
        {
            self.selected_wifi_id = None;
            self.expand_spring.snap(0.);
        }
        self.items = items;
    }
}

pub(super) struct Pages {
    pub(super) active: Page,
    pub(super) embedded: bool,
    saved: HashMap<QuickListMode, Page>,
}
impl Pages {
    pub(super) fn new() -> Self {
        Self {
            active: Page::new(QuickListMode::Wifi),
            embedded: false,
            saved: HashMap::new(),
        }
    }

    pub(super) fn enter(&mut self, mode: QuickListMode) -> bool {
        if !self.embedded {
            self.active = Page::new(mode);
            self.embedded = true;
            return false;
        }
        if self.active.mode == mode {
            return true;
        }
        self.active.conceal();
        let next = self.saved.remove(&mode);
        let resume = next.is_some();
        let old = std::mem::replace(&mut self.active, next.unwrap_or_else(|| Page::new(mode)));
        self.saved.insert(old.mode, old);
        resume
    }

    pub(super) fn finish(&mut self) {
        self.saved.clear();
        self.embedded = false;
        self.active = Page::new(self.active.mode);
    }

    pub(super) fn wifi(&mut self) -> Option<&mut Page> {
        if self.active.mode == QuickListMode::Wifi {
            Some(&mut self.active)
        } else {
            self.saved.get_mut(&QuickListMode::Wifi)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: &str) -> QuickFlyoutEntry {
        QuickFlyoutEntry {
            id: id.to_string(),
            title: id.to_string(),
            subtitle: String::new(),
            wifi: None,
            active: false,
            secondary_action: None,
        }
    }
    fn form() -> WifiFormState {
        WifiFormState {
            ssid: "lab".into(),
            password: String::new(),
            auth_alg: "WPA2PSK".into(),
            cipher_alg: "AES".into(),
            is_hidden: false,
            focus_field: 1,
            show_password: true,
            auto_connect: true,
            anchor_item_idx: Some(0),
        }
    }

    #[test]
    fn session_keeps_scroll_and_form_but_clears_drafts_on_close() {
        let mut pages = Pages::new();
        assert!(!pages.enter(QuickListMode::Wifi));
        pages.active.wifi_form = Some(form());
        pages.active.scroll_y = 127.;
        pages.active.scroll_spring.snap(127.);
        pages.active.scroll_spring.set_target(180.);
        pages.active.adapter_dropdown_open = true;
        assert!(pages.enter(QuickListMode::Wifi));
        assert_eq!(pages.active.scroll_spring.value, 127.);
        assert!(!pages.enter(QuickListMode::Bluetooth));
        assert_eq!(pages.active.scroll_y, 0.);
        assert!(pages.active.wifi_form.is_none());
        assert!(!pages.active.adapter_dropdown_open);
        assert!(
            !pages
                .wifi()
                .unwrap()
                .wifi_form
                .as_ref()
                .unwrap()
                .show_password
        );
        pages.active.scroll_y = 65.;
        assert!(pages.enter(QuickListMode::Wifi));
        assert!(pages.active.adapter_dropdown_open);
        assert_eq!(pages.active.scroll_y, 127.);
        assert_eq!(pages.active.scroll_spring.target, 180.);
        assert_eq!(pages.active.wifi_form.as_ref().unwrap().ssid, "lab");
        assert!(pages.enter(QuickListMode::Bluetooth));
        assert_eq!(pages.active.scroll_y, 65.);
        pages.finish();
        assert!(pages.saved.is_empty());
        assert!(!pages.enter(QuickListMode::Wifi));
        assert!(pages.active.wifi_form.is_none());
        assert_eq!(pages.active.scroll_y, 0.);
    }

    #[test]
    fn rows_reordered_reanchor_focus_form_and_remove_missing_targets() {
        let mut p = Page::new(QuickListMode::Wifi);
        p.items = vec![row("lab"), row("oth")];
        p.wifi_form = Some(form());
        p.kb_focus_idx = Some(1);
        p.selected_wifi_id = Some("lab".into());
        p.replace_rows(vec![row("oth"), row("lab")]);
        assert_eq!(p.kb_focus_idx, Some(0));
        assert_eq!(p.wifi_form.as_ref().unwrap().anchor_item_idx, Some(1));
        p.replace_rows(vec![row("new")]);
        assert!(p.kb_focus_idx.is_none() && p.wifi_form.is_none() && p.selected_wifi_id.is_none());
    }

    #[test]
    fn refreshing_does_not_interrupt_typing_or_scroll_beyond_new_end() {
        let mut p = Page::new(QuickListMode::Wifi);
        assert!(p.auto_refreshable());
        p.adapter_dropdown_open = true;
        assert!(!p.auto_refreshable());
        p.adapter_dropdown_open = false;
        p.wifi_form = Some(form());
        assert!(!p.auto_refreshable());
        p.scroll_spring.snap(213.);
        p.scroll_y = 213.;
        p.scroll_target_y = 296.;
        p.clamp_scroll(174.);
        assert_eq!(
            (p.scroll_spring.value, p.scroll_spring.target),
            (174., 174.)
        );
        p.items = vec![row("lab"), row("other")];
        let mut u = Update {
            bt_radio:None,scanning:false,
            mode: p.mode,
            items: p.items.clone(),
            adapters: vec![],
            selected_adapter: None,
        };
        assert!(!p.rows_changed(&u));
        u.items.reverse();
        assert!(p.rows_changed(&u));
    }
    #[test]
    fn changing_adapter_retires_form_even_for_identical_ssid() {
        let mut p = Page::new(QuickListMode::Wifi);
        p.items = vec![row("lab")];
        p.wifi_form = Some(form());
        p.wifi_adapters = vec!["old".into()];
        p.apply_update(Update {
            bt_radio:None,scanning:false,
            mode: QuickListMode::Wifi,
            items: vec![row("lab")],
            adapters: vec!["new".into()],
            selected_adapter: None,
        });
        assert!(p.wifi_form.is_none());
    }
}

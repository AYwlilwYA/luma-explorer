use super::*;
use device::wlan::{self, Adapter, Mode, Network};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const TIMER: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Event {
    Scan,
    Select(GUID, Network),
    Connect(GUID, Network),
    Disconnect(GUID, Network),
    Forget(GUID, String),
    Submit,
}

#[derive(Clone)]
pub(super) struct Item {
    pub(super) signal: Option<u32>,
    pub(super) secured: bool,
    pub(super) connected: bool,
    pub(super) saved: bool,
    pub(super) label: &'static str,
    pub(super) action: Option<Action>,
}

impl Item {
    pub(super) fn widget(&self) -> luma_ui::control_panel::PanelWidget<Action> {
        luma_ui::control_panel::PanelWidget::Wireless {
            signal: self.signal,
            secured: self.secured,
            connected: self.connected,
            saved: self.saved,
            label: self.label,
            action: self.action.clone(),
        }
    }
}

struct Secret {
    bytes: [u8; 64],
    len: usize,
}
impl Default for Secret {
    fn default() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        for b in self.bytes.iter_mut() {
            unsafe {
                std::ptr::write_volatile(b, 0);
            }
        }
    }
}

type Snapshot = Result<Vec<Adapter>, String>;
struct Reply {
    data: Snapshot,
    status: Option<Result<String, String>>,
}
#[derive(Default)]
pub(super) struct State {
    adapters: Vec<Adapter>,
    error: Option<String>,
    initialized: bool,
    selected: Option<(GUID, Network)>,
    secret: Option<Secret>,
    job: Option<Receiver<Reply>>,
    busy: Option<&'static str>,
}

fn action(e: Event) -> Action {
    Action::Wireless(e)
}
fn can_join(n: &Network) -> bool {
    n.connectable && (n.profile.is_some() || n.mode != Mode::Unsupported)
}
fn needs_key(n: &Network) -> bool {
    !n.connected && n.profile.is_none() && n.mode == Mode::Wpa2Personal && can_join(n)
}
fn group(name: &'static str) -> Row {
    Row::new(7, name, "", Widget::Group(name))
}

impl State {
    pub(super) fn is_scanning(&self) -> bool { self.busy==Some("正在刷新附近网络…") }
    pub(super) fn progress(&self)->Option<&'static str> { self.busy.filter(|_| !self.is_scanning()) }
    pub(super) fn show_radio(&self, row:&Row) -> bool {
        matches!(row.widget,Widget::Toggle(..))
            || (!self.is_fixture() && self.error.is_none() && !self.adapters.is_empty())
    }
    fn is_fixture(&self) -> bool {
        #[cfg(test)]
        {
            demo_active()
        }
        #[cfg(not(test))]
        {
            false
        }
    }
    pub(super) fn collapse(&mut self) {
        self.selected = None;
        self.secret = None;
    }
    pub(super) fn mask(&self) -> String {
        "•".repeat(self.secret.as_ref().map_or(0, |s| s.len))
    }
    fn toggle(&mut self, id: GUID, n: Network) {
        let same = self
            .selected
            .as_ref()
            .is_some_and(|(owner, old)| *owner == id && old == &n);
        self.collapse();
        if !same {
            self.secret = needs_key(&n).then(Secret::default);
            self.selected = Some((id, n));
        }
    }
    fn network(&self, rows: &mut Vec<Row>, id: GUID, n: &Network) {
        let expanded = self
            .selected
            .as_ref()
            .is_some_and(|(owner, old)| *owner == id && old == n);
        let (label, event) = if !n.connected && !can_join(n) {
            ("", None)
        } else if !expanded || needs_key(n) {
            ("", Some(Event::Select(id, n.clone())))
        } else if n.connected {
            ("断开", Some(Event::Disconnect(id, n.clone())))
        } else {
            ("连接", Some(Event::Connect(id, n.clone())))
        };
        let state = if n.connected {
            "已连接  ·  "
        } else if !n.connectable {
            "不可用  ·  "
        } else if n.profile.is_some() {
            "已保存  ·  "
        } else if n.mode == Mode::Unsupported {
            "需要专用配置  ·  "
        } else {
            ""
        };
        let hint = if expanded && n.profile.is_none() && !n.connected {
            "  ·  仅本次连接"
        } else {
            ""
        };
        rows.push(Row::new(
            7,
            &n.name,
            format!("{state}{}  ·  {}%{hint}", n.security, n.signal),
            Widget::Network(Item {
                signal: Some(n.signal),
                secured: n.mode != Mode::Open,
                connected: n.connected,
                saved: n.profile.is_some(),
                label,
                action: event.map(action),
            }),
        ));
        if expanded && self.secret.is_some() {
            rows.push(Row::new(7, "网络密码", "", Widget::Secret));
        }
    }
    pub(super) fn rows(&self, page: &Page) -> Vec<Row> {
        let saved = *page == Page::SavedWifi;
        let mut out = Vec::new();
        if let Some(error) = &self.error {
            out.push(Row::new(
                7,
                "无线网络不可用",
                error,
                Widget::Button("重试", action(Event::Scan)),
            ));
        } else if !self.initialized {
            out.push(Row::new(7, "正在查找无线网卡…", "", Widget::Info));
        } else if self.adapters.is_empty() {
            out.push(Row::new(
                7,
                "未检测到无线网卡",
                "请检查无线设备或驱动",
                Widget::Button("重试", action(Event::Scan)),
            ));
        }
        for a in &self.adapters {
            if self.adapters.len() > 1 {
                out.push(Row::new(7, &a.name, "", Widget::Info));
            }
            if saved {
                if a.saved.is_empty() && a.warnings.is_empty() {
                    out.push(Row::new(7, "还没有已保存的网络", "", Widget::Info));
                }
                for profile in &a.saved {
                    let found = a
                        .current
                        .iter()
                        .chain(&a.nearby)
                        .find(|n| n.profile.as_ref() == Some(profile));
                    let connected = found.is_some_and(|n| n.connected);
                    let state = if connected {
                        "正在使用，断开后可忘记"
                    } else if found.is_some() {
                        "在附近"
                    } else {
                        "不在附近"
                    };
                    out.push(Row::new(
                        7,
                        profile,
                        state,
                        Widget::Network(Item {
                            signal: found.map(|n| n.signal),
                            secured: found.is_some_and(|n| n.mode != Mode::Open),
                            connected,
                            saved: true,
                            label: if connected { "" } else { "忘记" },
                            action: (!connected)
                                .then(|| action(Event::Forget(a.id, profile.clone()))),
                        }),
                    ));
                }
            } else {
                if let Some(n) = &a.current {
                    self.network(&mut out, a.id, n);
                }
                out.push(group("附近网络"));
                let before = out.len();
                for n in a.nearby.iter().filter(|n| !n.connected) {
                    self.network(&mut out, a.id, n);
                }
                if before == out.len() && a.warnings.is_empty() {
                    out.push(Row::new(
                        7,
                        "暂未发现其他网络",
                        "请确认无线开关已开启",
                        Widget::Button("扫描", action(Event::Scan)),
                    ));
                }
            }
            for warning in &a.warnings {
                out.push(Row::new(7, "部分信息不可用", warning, Widget::Warning));
            }
        }
        if !saved && !self.adapters.is_empty() {
            let count: usize = self.adapters.iter().map(|a| a.saved.len()).sum();
            let hint = if count > 0 {
                format!("{count} 个配置，包含不在附近的网络")
            } else {
                "查看并管理已有配置".into()
            };
            out.push(Row::new(
                7,
                "已保存的网络",
                hint,
                Widget::Link(LumaIcon::Wifi, Action::Visit(Page::SavedWifi)),
            ));
        }
        for (i, row) in out.iter_mut().enumerate() {
            row.id = 230_000_000 + i as u32 * 8;
            row.page = page.clone();
        }
        out
    }
}

impl AppState {
    fn refresh_wireless_view(&mut self) {
        self.filter_rows();
        self.scroll.set_max_scroll(self.max_scroll());
        self.render();
    }
    pub(super) fn clear_wireless_input(&mut self) {
        if self.wireless.selected.is_some() {
            self.wireless.collapse();
            self.filter_rows();
        }
    }
    pub(super) fn wifi_snapshot(&mut self) {
        #[cfg(test)]
        if demo_active() {
            self.wireless.adapters = wlan::demo();
            self.wireless.initialized = true;
            self.filter_rows();
            return;
        }
        if self.wireless.selected.is_none() && self.wireless.job.is_none() {
            self.wifi_job(None, || Ok(String::new()));
        }
    }
    fn wifi_job(
        &mut self,
        busy: Option<&'static str>,
        work: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        #[cfg(test)]
        if demo_active() {
            if busy==Some("正在刷新附近网络…") {
                let (tx,rx)=mpsc::channel();
                self.wireless.job=Some(rx);
                self.wireless.busy=busy;
                std::thread::spawn(move||{
                    std::thread::sleep(std::time::Duration::from_millis(1250));
                    let _=tx.send(Reply{data:Ok(wlan::demo()),status:None});
                });
                unsafe {let _=SetTimer(Some(self.hwnd),TIMER,100,None);}
                self.render();
                return;
            }
            self.report(Err("演示数据不执行网络操作".into()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let task = std::thread::Builder::new()
            .name("settings-wlan".into())
            .spawn(move || {
                let status = busy.map(|_| work());
                let _ = tx.send(Reply {
                    data: wlan::snapshot(),
                    status,
                });
            });
        if task.is_err() {
            self.report(Err("无法启动无线网络任务".into()));
            return;
        }
        self.wireless.job = Some(rx);
        self.wireless.busy = busy;
        if busy.is_some(){self.render();}
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER, 100, None);
        }
    }
    pub(super) fn poll_wireless(&mut self) {
        if self.pressed_id.is_some() || self.confirm.is_some() {
            return;
        }
        let Some(rx) = &self.wireless.job else { return };
        let reply = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Reply {
                data: Err("读取失败，请重试".into()),
                status: None,
            },
            Ok(value) => value,
        };
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        self.wireless.job = None;
        self.wireless.busy = None;
        if self.wireless.selected.is_some() {
            return;
        }
        self.wireless.initialized = true;
        match reply.data {
            Ok(data) => {
                self.wireless.adapters = data;
                self.wireless.error = None;
            }
            Err(e) => {
                self.wireless.adapters.clear();
                self.wireless.error = Some(e);
            }
        }
        if matches!(self.page, Page::Wifi | Page::SavedWifi) {
            if let Some(result) = reply.status && (result.is_err() || (self.wireless.error.is_none() && !matches!(&result,Ok(text) if text=="已刷新附近网络"))) {
                self.report(result);
            }
            self.refresh_wireless_view();
        }
    }
    pub(super) fn wifi_event(&mut self, event: Event) {
        if !matches!(self.page, Page::Wifi | Page::SavedWifi) {
            return;
        }
        if self.wireless.busy.is_some() {
            return;
        }
        self.status_toast.clear();
        if let Event::Select(id, n) = event {
            self.wireless.toggle(id, n);
            self.refresh_wireless_view();
            if let Some(i) = self
                .visible
                .iter()
                .position(|&i| matches!(self.rows[i].widget, Widget::Secret))
            {
                self.show_selected(i);
            }
            return;
        }
        // 忽略已经失去时效的只读快照。
        self.wireless.job = None;
        let mut secret = self.wireless.secret.take();
        let next = if event == Event::Submit {
            let Some((id, n)) = self.wireless.selected.take() else {
                return;
            };
            if !needs_key(&n) || secret.is_none() {
                return;
            }
            Event::Connect(id, n)
        } else {
            event
        };
        self.wireless.collapse();
        self.filter_rows();
        match next {
            Event::Scan => self.wifi_job(Some("正在刷新附近网络…"), || {
                wlan::scan()?;
                std::thread::sleep(std::time::Duration::from_secs(2));
                Ok("已刷新附近网络".into())
            }),
            Event::Connect(id, n) => self.wifi_job(Some("正在连接…"), move || {
                let result = if let Some(name) = &n.profile {
                    wlan::connect_saved(id, name)
                } else {
                    let pass = secret
                        .as_ref()
                        .and_then(|s| std::str::from_utf8(&s.bytes[..s.len]).ok())
                        .unwrap_or("");
                    wlan::connect_new(id, &n, pass)
                };
                drop(secret.take());
                result.map(|_| "已连接".into())
            }),
            Event::Disconnect(id, expected) => self.wifi_job(Some("正在断开…"), move || {
                wlan::disconnect(id, &expected).map(|_| "已断开".into())
            }),
            Event::Forget(id, name) => self.wifi_job(Some("正在移除…"), move || {
                wlan::forget(id, &name).map(|_| "已忘记该网络".into())
            }),
            _ => {}
        }
    }
    pub(super) fn wifi_input(&mut self, msg: u32, key: u16, ctrl: bool, repeat: bool) -> bool {
        if msg == WM_KEYDOWN && key == 27 && self.wireless.selected.is_some() {
            self.clear_wireless_input();
            self.render();
            return true;
        }
        let Some(secret) = self.wireless.secret.as_mut() else {
            return false;
        };
        if msg == WM_KEYDOWN {
            if key == 13 && !repeat {
                self.execute_action(action(Event::Submit));
            } else if key == 8 && secret.len > 0 {
                secret.len -= 1;
                secret.bytes[secret.len] = 0;
                self.render();
            } else if key == 9 {
                self.clear_wireless_input();
                self.render();
            }
        } else if msg == WM_CHAR
            && !ctrl
            && (32..=126).contains(&key)
            && secret.len < secret.bytes.len()
        {
            secret.bytes[secret.len] = key as u8;
            secret.len += 1;
            self.render();
        }
        true
    }
}

#[cfg(test)]
fn demo_active() -> bool {
    std::env::var("LUMA_SETTINGS_DEMO").as_deref() == Ok("guest-fixture")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "客机内使用模拟网络检查布局"]
    fn settings_fixture_window() {
        assert!(demo_active());
        super::super::run();
    }
    #[test]
    fn unavailable_service_displays_one_retry_without_stale_networks(){
        let mut state=State::default();
        let row=Row::new(7,"Wi-Fi","无可用开关",Widget::Info);
        assert!(!state.show_radio(&row));
        assert_eq!(state.rows(&Page::Wifi).len(),1);
        state.error=Some("服务未运行".into());
        state.initialized=true;
        for page in [Page::Wifi,Page::SavedWifi] {
            let rows=state.rows(&page);
            assert_eq!(rows.len(),1);
            assert_eq!(rows[0].action(),Some(action(Event::Scan)));
        }
    }
    #[test]
    fn nearby_and_profiles_are_separate_and_credentials_never_reach_rows() {
        let mut state = State {
            adapters: wlan::demo(),
            initialized: true,
            ..Default::default()
        };
        let rows = state.rows(&Page::Wifi);
        assert_eq!(
            rows.iter().filter(|r| r.title == "Luma Studio 5G").count(),
            1
        );
        assert!(!rows.iter().any(|r| r.title.contains("图书馆")));
        let saved = state.rows(&Page::SavedWifi);
        assert!(
            saved
                .iter()
                .any(|r| r.title.contains("图书馆") && r.guarded())
        );
        assert!(
            saved
                .iter()
                .find(|r| r.title == "Luma Studio 5G")
                .unwrap()
                .action()
                .is_none()
        );
        let Some(Action::Wireless(Event::Select(id, n))) =
            rows.iter().find(|r| r.title == "Maple").unwrap().action()
        else {
            panic!()
        };
        state.toggle(id, n.clone());
        assert!(state.secret.is_some());
        assert_eq!(
            state
                .rows(&Page::Wifi)
                .iter()
                .filter(|r| matches!(r.widget, Widget::Secret))
                .count(),
            1
        );
        state.secret.as_mut().unwrap().len = 7;
        assert_eq!(state.mask(), "•••••••");
        state.toggle(id, n);
        assert!(state.secret.is_none());
        let Some(Action::Wireless(Event::Select(id, n))) =
            rows.iter().find(|r| r.title == "书房").unwrap().action()
        else {
            panic!()
        };
        state.toggle(id, n);
        assert!(state.secret.is_none());
        assert!(
            state
                .rows(&Page::Wifi)
                .iter()
                .any(|r| matches!(r.action(), Some(Action::Wireless(Event::Connect(..)))))
        );
        assert!(
            rows.iter()
                .find(|r| r.title == "Office")
                .unwrap()
                .action()
                .is_none()
        );
    }
}

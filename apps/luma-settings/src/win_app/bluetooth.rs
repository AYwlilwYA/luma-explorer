use super::*;
use luma_ui::{DialogHit, LumaDialog};
use platform_win32::bluetooth::{self as api, Device, Snapshot};

pub(super) const LANE: usize = usize::MAX - 1;
pub(super) const RADIO: &str = "device/bt/master";
const LIMIT: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Event {
    Expand,
    Link(String, bool),
    More(String),
    Rename(String),
    Save(String, String),
    Properties(String),
    AskRemove(String),
    Remove(String),
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Inventory {
    pub snapshot: Snapshot,
    aliases: HashMap<String, String>,
    outputs: Vec<(GUID, String)>,
}

fn aliases_path() -> PathBuf {
    sys_backend::luma_config_dir().join("bluetooth-aliases.json")
}
fn aliases() -> Result<HashMap<String, String>, String> {
    match std::fs::read(aliases_path()) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|_| "设备别名格式错误，未覆盖原文件".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        _ => Err("读取设备别名失败".into()),
    }
}
fn alias_key(d: &Device) -> String {
    d.container
        .filter(|g| *g != GUID::zeroed())
        .map_or_else(|| d.id.clone(), |v| format!("{v:?}"))
}
#[cfg(test)]
fn fixture() -> Option<std::sync::MutexGuard<'static, Inventory>> {
    use std::sync::{Mutex, OnceLock};
    if std::env::var("LUMA_SETTINGS_DEMO").as_deref() != Ok("guest-fixture") {
        return None;
    }
    static DEVICE: OnceLock<Mutex<Inventory>> = OnceLock::new();
    Some(
        DEVICE
            .get_or_init(|| {
                let names = [
                    "Studio Headphones",
                    "蓝牙键盘",
                    "MX Master",
                    "无线麦克风",
                    "客厅音箱",
                    "蓝牙手柄",
                    "便携键盘",
                    "Surface Pen",
                    "Laptop",
                ];
                let devices = names
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| Device {
                        id: format!("fixture-{i}"),
                        name: name.to_owned(),
                        protocol: if i % 3 == 0 { "经典" } else { "BLE" },
                        connected: (i != 8).then_some(i < 2),
                        battery: if i == 0 {
                            Some(82)
                        } else if i == 1 {
                            Some(54)
                        } else {
                            None
                        },
                        can_unpair: true,
                        ..Default::default()
                    })
                    .collect();
                Mutex::new(Inventory {
                    snapshot: Snapshot {
                        name: Some("Luma Lab".into()),
                        enabled: Some(true),
                        discoverable: Some(false),
                        devices,
                        ..Default::default()
                    },
                    ..Default::default()
                })
            })
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
    )
}
pub(super) fn radio(on: bool) -> Result<(), String> {
    #[cfg(test)]
    if let Some(mut b) = fixture() {
        b.snapshot.enabled = Some(on);
        return Ok(());
    }
    api::radio(Some(on))?;
    Ok(())
}
pub(super) fn read() -> Inventory {
    #[cfg(test)]
    if let Some(b) = fixture() {
        return b.clone();
    }
    let snapshot = api::snapshot();
    let outputs = if snapshot
        .devices
        .iter()
        .any(|d| d.connected == Some(true) && d.container.is_some())
    {
        media::audio::bluetooth_outputs()
    } else {
        Vec::new()
    };
    if std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1") {
        eprintln!(
            "settings bluetooth radio={:?} paired={} partial={} outputs={}",
            snapshot.enabled,
            snapshot.devices.len(),
            snapshot.partial,
            outputs.len()
        );
    }
    Inventory {
        snapshot,
        aliases: aliases().unwrap_or_default(),
        outputs,
    }
}
pub(super) fn write(event: Event) -> Result<String, String> {
    #[cfg(test)]
    if let Some(mut b) = fixture() {
        match event {
            Event::Save(key, name) => {
                if name.is_empty() {
                    b.aliases.remove(&key);
                } else {
                    b.aliases.insert(key, name);
                }
            }
            Event::Remove(id) => b.snapshot.devices.retain(|d| d.id != id),
            _ => return Err("设备操作已过期".into()),
        }
        return Ok(String::new());
    }
    match event {
        Event::Save(key, name) => {
            let mut map = aliases()?;
            if name.is_empty() {
                map.remove(&key);
            } else {
                map.insert(key, name);
            }
            sys_backend::write_json_atomic(&aliases_path(), &json!(map))
                .map_err(|_| "无法写入设备别名")?;
            Ok(String::new())
        }
        Event::Link(id, on) => {
            api::set_audio_link(&id, on)?;
            Ok(String::new())
        }
        Event::Remove(id) => {
            api::unpair(&id)?;
            Ok(String::new())
        }
        _ => Err("设备操作已过期".into()),
    }
}
pub(super) fn verify(data: &Data, event: &Event) -> bool {
    let Some(b) = &data.bt else { return false };
    match event {
        Event::Save(key, name) => b.aliases.get(key).map_or("", String::as_str) == name,
        Event::Link(id, on) => b.snapshot.devices.iter().any(|d| &d.id == id && d.audio_link && d.connected == Some(*on)),
        Event::Remove(id) => !b.snapshot.partial && !b.snapshot.devices.iter().any(|d| &d.id == id),
        _ => false,
    }
}

#[derive(Default)]
pub(super) struct State {
    pub menu_actions: Vec<Action>,
    pub online: usize,
    pub standby: usize,
    expanded: bool,
    pub dialog: LumaDialog,
    prompt: Option<Event>,
    dragging: bool,
}
fn connected(d: &Device, enabled: Option<bool>) -> Option<bool> {
    if enabled == Some(false) {
        Some(false)
    } else {
        d.connected
    }
}
fn detail(d: &Device, enabled: Option<bool>) -> String {
    let mut detail = match (enabled, d.connected) {
        (Some(false), _) => "已配对 · 蓝牙已关闭",
        (_, Some(true)) => "已连接",
        (_, Some(false)) => "未连接",
        (_, None) => "已配对 · 连接状态未知",
    }
    .to_owned();
    if let Some(n) = d.battery.filter(|&n| n <= 100)
        && connected(d, enabled) == Some(true)
    {
        detail.push_str(&format!(" · {n}%"));
    }
    if !d.protocol.is_empty() {
        detail.push_str(" · ");
        detail.push_str(d.protocol);
    }
    detail
}

impl State {
    pub fn dismiss(&mut self) {
        if self.dialog.open {
            self.dialog.close();
        }
        self.prompt = None;
        self.menu_actions.clear();
        self.dragging = false;
    }
    pub fn rows(&mut self, data: &Data, hardware: &mut Vec<Row>) -> Vec<Row> {
        let bt = data.bt.as_ref();
        let s = bt.map(|v| &v.snapshot);
        let on = s.and_then(|s| s.enabled);
        let name = s
            .and_then(|s| s.name.as_deref())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("本机");
        let mut info = match s {
            None => "正在读取蓝牙状态",
            Some(s) => match (s.enabled, s.discoverable) {
                (None, _) => "未检测到可用的蓝牙开关",
                (Some(false), _) => "蓝牙已关闭",
                (_, Some(true)) => "附近的设备可发现此电脑",
                (_, Some(false)) => "此电脑当前不可被发现",
                _ => "蓝牙已开启",
            },
        }
        .to_owned();
        if s.is_some_and(|s| s.partial) {
            info.push_str(" · 部分设备状态未读取");
        }
        let toggle = Action::Change(RADIO.into(), i32::from(on != Some(true)), None);
        let mut rows = vec![Row::new(6, name, info, Widget::BluetoothMaster(on, toggle))];
        self.online = 0;
        self.standby = 0;
        if let Some(b) = bt {
            let (online, standby): (Vec<_>, Vec<_>) = b
                .snapshot
                .devices
                .iter()
                .partition(|d| connected(d, on) == Some(true));
            self.online = online.len();
            let limit = if self.expanded { standby.len() } else { LIMIT };
            for d in online.iter().chain(standby.iter().take(limit)) {
                let label = b.aliases.get(&alias_key(d)).unwrap_or(&d.name);
                rows.push(Row::new(
                    6,
                    label,
                    detail(d, on),
                    Widget::BluetoothDevice(
                        connected(d, on),
                        Action::Bluetooth(Event::More(d.id.clone())),
                    ),
                ));
            }
            if standby.len() > LIMIT {
                let text = if self.expanded {
                    "收起备用设备".into()
                } else {
                    format!("展开其余 {} 台", standby.len() - LIMIT)
                };
                rows.push(Row::new(
                    6,
                    text,
                    "",
                    Widget::Link(
                        if self.expanded {
                            LumaIcon::Up
                        } else {
                            LumaIcon::MoreDots
                        },
                        Action::Bluetooth(Event::Expand),
                    ),
                ));
            }
            self.standby = rows.len() - 1 - self.online;
        }
        for (i, row) in rows.iter_mut().enumerate() {
            row.id = 380_000_000 + i as u32 * 8;
        }
        for r in hardware.iter_mut() {
            if let Some(Action::Visit(dest)) = r.action() {
                let prefix = match dest {
                    Page::Displays => {
                        use windows::Win32::UI::WindowsAndMessaging::{
                            SM_CMONITORS, SM_CXSCREEN, SM_CYSCREEN,
                        };
                        let (count, w, h) = unsafe {
                            (
                                GetSystemMetrics(SM_CMONITORS),
                                GetSystemMetrics(SM_CXSCREEN),
                                GetSystemMetrics(SM_CYSCREEN),
                            )
                        };
                        if count > 0 && w > 0 && h > 0 {
                            r.detail = format!("{count} 台 · 主屏 {w} × {h}");
                        }
                        continue;
                    }
                    Page::Output => "audio/out/device/",
                    Page::Input => "audio/in/device/",
                    _ => continue,
                };
                if let Some(d) = data
                    .media
                    .iter()
                    .find(|d| d.id.starts_with(prefix) && matches!(d.value, Ok(1 | 3)))
                {
                    r.detail = d.title.clone();
                }
            }
        }
        rows.append(hardware);
        rows
    }
}

fn options(b: &Inventory, d: &Device) -> Vec<(&'static str, Action)> {
    let mut entries = vec![("重命名", Action::Bluetooth(Event::Rename(d.id.clone())))];
    if let Some(guid) = d.container
        && guid != GUID::zeroed()
        && connected(d, b.snapshot.enabled) == Some(true)
    {
        let mut matches = b.outputs.iter().filter(|(id, _)| *id == guid);
        if let Some((_, id)) = matches.next() {
            entries.push(if matches.next().is_none() {
                ("设为默认音频输出", Action::Change(id.clone(), 1, None))
            } else {
                ("选择默认音频输出", Action::Visit(Page::Output))
            });
        }
    }
    entries.push(("属性", Action::Bluetooth(Event::Properties(d.id.clone()))));
    if let Some(label) = api::link_label(d) {
        entries.push((label, Action::Bluetooth(Event::Link(d.id.clone(), d.connected != Some(true)))));
    }
    if d.can_unpair {
        entries.push((
            "取消配对",
            Action::Bluetooth(Event::AskRemove(d.id.clone())),
        ));
    }
    entries
}

impl AppState {
    pub(super) fn bluetooth_action(&mut self, event: Event) {
        if !matches!(self.page, Page::Bluetooth | Page::Category(6))
            || !self.search.text.trim().is_empty()
        {
            return;
        }
        let id = match &event {
            Event::Link(_, _) => {
                self.start_job(LANE, Some(Action::Bluetooth(event)));
                return;
            }
            Event::Expand => {
                self.bluetooth.expanded = !self.bluetooth.expanded;
                self.filter_rows();
                self.scroll.set_max_scroll(self.max_scroll());
                self.selected = self.visible.iter().position(|&i| {
                    self.rows[i].action_ref() == Some(&Action::Bluetooth(Event::Expand))
                });
                if let Some(n) = self.selected {
                    self.show_selected(n);
                }
                return;
            }
            Event::More(id) | Event::Rename(id) | Event::Properties(id) | Event::AskRemove(id) => {
                id
            }
            _ => return,
        };
        let Some(b) = self.data.bt.as_ref() else {
            return;
        };
        let Some(d) = b.snapshot.devices.iter().find(|d| &d.id == id) else {
            self.report(Err("设备列表已更新，请重新选择".into()));
            return;
        };
        let key = alias_key(d);
        let label = b.aliases.get(&key).unwrap_or(&d.name);
        match event {
            Event::More(_) => {
                let Some(anchor) = self
                    .hits
                    .iter()
                    .find(|h| h.action == Action::Bluetooth(event.clone()))
                    .map(|h| h.rect.translate(0., TITLE_BAR_H))
                else {
                    return;
                };
                let options = options(b, d);
                let items = options
                    .iter()
                    .enumerate()
                    .map(|(i, (label, _))| {
                        luma_ui::LumaMenuItem::action_owned(format!("bt:{i}"), *label, "")
                    })
                    .collect();
                self.bluetooth.menu_actions = options.into_iter().map(|(_, a)| a).collect();
                self.scroll.jump_to(self.scroll.offset());
                self.search_menu.show_dropdown(
                    389_000_000,
                    anchor,
                    RectF::new(
                        0.,
                        TITLE_BAR_H,
                        self.width_dip,
                        self.height_dip - TITLE_BAR_H,
                    ),
                    items,
                );
            }
            Event::Rename(_) => {
                self.bluetooth.dialog.open_prompt(
                    "重命名设备",
                    "仅更改 Luma 设置中的名称，留空恢复原名",
                    &d.name,
                    label,
                    "保存",
                );
                self.bluetooth.dialog.enable_prompt_editing_limit(64);
                self.bluetooth.prompt = Some(Event::Save(key, String::new()));
            }
            Event::AskRemove(_) if d.can_unpair => {
                self.bluetooth.dialog.open_guarded(
                    "取消配对？",
                    format!("移除“{label}”后，如需再次使用，请重新配对。"),
                    "取消配对",
                );
                self.bluetooth.prompt = Some(Event::Remove(d.id.clone()));
            }
            Event::Properties(_) => {
                let mut text = detail(d, b.snapshot.enabled);
                if let Some(addr) = d.addresses.first() {
                    text.push_str(&format!("\n地址  {addr}"));
                }
                if label != &d.name {
                    text.push_str(&format!("\n原名  {}", d.name));
                }
                self.bluetooth
                    .dialog
                    .open_prompt(label, text, "", "", "复制");
                self.bluetooth.dialog.show_input = false;
                self.bluetooth.dialog.cancel_label = "关闭".into();
                self.bluetooth.prompt = None;
            }
            _ => {}
        }
        self.ensure_anim_timer();
    }
}

pub(super) fn intercept(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    if !matches!(
        msg,
        WM_KEYDOWN
            | WM_CHAR
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_MOUSEMOVE
            | WM_MOUSEWHEEL
            | WM_RBUTTONUP
            | WM_CANCELMODE
            | WM_CAPTURECHANGED
            | WM_KILLFOCUS
            | WM_MOUSELEAVE
            | WM_XBUTTONUP
    ) {
        return false;
    }
    let handled = APP.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(app) = guard.as_mut() else {
            return false;
        };
        let d = &mut app.bluetooth.dialog;
        if !d.is_visible() {
            return false;
        }
        if !d.open {
            return true;
        }
        let vp = RectF::new(0., 0., app.width_dip, app.height_dip);
        let x = (l.0 as i16) as f32 * 96. / app.dpi;
        let y = ((l.0 >> 16) as i16) as f32 * 96. / app.dpi;
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let mut hit = None;
        match msg {
            WM_LBUTTONDOWN => {
                d.press(vp, x, y);
                if let Some(c) = app.canvas.as_ref()
                    && let Some(i) = d.prompt_hit_index(vp, x, y, |s, i| c.measure_text_x(s, i))
                    && let Some(f) = d.prompt_input.as_mut()
                {
                    f.set_caret_from_click(i, shift);
                    app.bluetooth.dragging = true;
                }
            }
            WM_MOUSEMOVE => {
                app.cursor_pos = Some((x, y));
                d.pointer_move(vp, x, y);
                if app.bluetooth.dragging
                    && let Some(c) = app.canvas.as_ref()
                    && let Some(i) = d.prompt_index_at_x(vp, x, |s, i| c.measure_text_x(s, i))
                    && let Some(f) = d.prompt_input.as_mut()
                {
                    f.set_caret_from_click(i, true);
                }
            }
            WM_LBUTTONUP => {
                app.bluetooth.dragging = false;
                hit = d.release(vp, x, y);
            }
            WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS => {
                d.cancel_pointer();
                app.bluetooth.dragging = false;
            }
            WM_MOUSELEAVE => {
                app.tracking_mouse = false;
                app.cursor_pos = None;
                d.leave();
            }
            WM_KEYDOWN => {
                if let Some(f) = d.prompt_input.as_mut()
                    && !matches!(w.0, 9 | 13 | 27)
                {
                    match w.0 {
                        65 if ctrl => f.select_all(),
                        67 | 88 if ctrl => {
                            if sys_backend::copy(&f.selected_text()) && w.0 == 88 {
                                f.delete_selection();
                            }
                        }
                        86 if ctrl => {
                            if let Some(s) = sys_backend::paste() {
                                f.insert_str(&s);
                            }
                        }
                        90 if ctrl => {
                            f.undo();
                        }
                        89 if ctrl => {
                            f.redo();
                        }
                        8 => f.backspace(),
                        46 => f.delete_forward(),
                        35 => f.move_end(shift),
                        36 => f.move_home(shift),
                        37 => f.move_left(shift),
                        39 => f.move_right(shift),
                        _ => {}
                    }
                } else {
                    hit = d.key(w.0 as u32, l.0 & (1 << 30) != 0);
                }
            }
            WM_CHAR if !ctrl => {
                if let Some(f) = d.prompt_input.as_mut() {
                    let u = w.0 as u16;
                    if (0xd800..=0xdbff).contains(&u) {
                        app.high_surrogate = Some(u);
                    } else {
                        for c in
                            char::decode_utf16(app.high_surrogate.take().into_iter().chain([u]))
                                .flatten()
                        {
                            if !c.is_control() {
                                f.insert_char(c);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(DialogHit::Confirm | DialogHit::Cancel | DialogHit::Backdrop) = hit {
            let event = if hit == Some(DialogHit::Confirm) {
                match app.bluetooth.prompt.take() {
                    Some(Event::Save(key, _)) => d
                        .prompt_input
                        .as_ref()
                        .map(|f| Event::Save(key, f.text.trim().to_owned())),
                    Some(Event::Remove(id))
                        if app.data.bt.as_ref().is_some_and(|b| {
                            b.snapshot
                                .devices
                                .iter()
                                .any(|v| v.id == id && v.can_unpair)
                        }) =>
                    {
                        Some(Event::Remove(id))
                    }
                    None => {
                        sys_backend::copy(&format!("{}\n{}", d.title, d.message));
                        None
                    }
                    _ => None,
                }
            } else {
                None
            };
            app.bluetooth.dismiss();
            app.high_surrogate = None;
            if let Some(e) = event {
                app.start_job(LANE, Some(Action::Bluetooth(e)));
            }
        }
        app.ensure_anim_timer();
        app.render();
        msg != WM_KILLFOCUS
    });
    if handled {
        unsafe {
            if msg == WM_LBUTTONDOWN {
                let _ = SetCapture(hwnd);
            }
            if msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
        }
    }
    handled
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bluetooth_group_counts_and_partial_snapshot() {
        let mut s = State::default();
        let mut data = Data::default();
        let devices = (0..7)
            .map(|i| Device {
                id: i.to_string(),
                name: format!("设备{i}"),
                connected: (i != 2).then_some(i == 6),
                battery: Some(50),
                protocol: "BLE",
                ..Default::default()
            })
            .collect();
        data.bt = Some(Inventory {
            snapshot: Snapshot {
                name: Some("工作站".into()),
                enabled: Some(true),
                devices,
                ..Default::default()
            },
            ..Default::default()
        });
        let rows = s.rows(&data, &mut vec![]);
        assert_eq!((s.online, s.standby, rows.len()), (1, 6, 8));
        assert_eq!(rows[0].title, "工作站");
        assert_eq!(rows[1].title, "设备6");
        assert_eq!(rows[1].detail, "已连接 · 50% · BLE");
        assert!(rows[4].detail.contains("未知"));
        assert_eq!(rows[7].title, "展开其余 1 台");
        s.expanded = true;
        let rows = s.rows(&data, &mut vec![]);
        assert_eq!((s.online, s.standby, rows.len()), (1, 7, 9));
        data.bt.as_mut().unwrap().snapshot.enabled = Some(false);
        let rows = s.rows(&data, &mut vec![]);
        assert_eq!(s.online, 0);
        assert!(rows.iter().all(|r| !r.detail.contains("50%")));
        let old = Event::Remove("旧设备".into());
        assert!(verify(&data, &old));
        data.bt.as_mut().unwrap().snapshot.partial = true;
        assert!(!verify(&data, &old));
    }
    #[test]
    fn bluetooth_audio_requires_matching_container() {
        let mut b = Inventory::default();
        let a = GUID::from_u128(1);
        let mut device = Device {
            container: Some(a),
            connected: Some(true),
            ..Default::default()
        };
        b.outputs.push((GUID::from_u128(2), "b".into()));
        assert!(
            options(&b, &device)
                .iter()
                .all(|(_, a)| !matches!(a, Action::Change(..)))
        );
        b.outputs.push((a, "a".into()));
        assert!(
            options(&b, &device)
                .iter()
                .any(|(_, a)| *a == Action::Change("a".into(), 1, None))
        );
        b.outputs.push((a, "a2".into()));
        assert!(
            options(&b, &device)
                .iter()
                .any(|(_, a)| *a == Action::Visit(Page::Output))
        );
        device.connected = Some(false);
        assert!(
            options(&b, &device)
                .iter()
                .all(|(_, a)| !matches!(a, Action::Change(..) | Action::Visit(Page::Output)))
        );
    }
}

use super::*;

pub(super) use luma_ui::control_panel::{FOOT, TOP};
use luma_ui::control_panel::{
    PanelKind, PanelLayout, PanelPage, PanelPainter, PanelRow, PanelSummary, PanelWidget,
};
pub(super) fn nav_index(tab: usize) -> usize {
    NAV.iter().position(|&t| t == tab).unwrap_or(0)
}
fn icon(tab: usize) -> LumaIcon {
    [
        LumaIcon::Battery,
        LumaIcon::ShowDesktop,
        LumaIcon::ViewGrid,
        LumaIcon::Settings,
        LumaIcon::Folder,
        LumaIcon::DualPane,
        LumaIcon::ControlCenter,
        LumaIcon::Wifi,
        LumaIcon::ThisPc,
    ]
    .get(tab)
    .copied()
    .unwrap_or(LumaIcon::Settings)
}
fn value_at(c: &Control, t: f32) -> i32 {
    let step = c.step.max(1) as f32;
    let v = (((c.max - c.min) as f32 * t.clamp(0., 1.)) / step).round() * step;
    (c.min + v as i32).clamp(c.min, c.max)
}
pub(super) fn step(c: &Control, up: bool) -> i32 {
    let cur = c.value.as_ref().copied().unwrap_or(c.min);
    let step = c.step.max(1);
    let value = if !c.id.starts_with("power/") {
        cur + if up { step } else { -step }
    } else if up {
        (cur / step + 1) * step
    } else {
        ((cur - 1) / step) * step
    };
    value.clamp(c.min, c.max)
}
fn format_value(c: &Control, v: i32) -> String {
    if c.id == "personal/language/week" {
        ["周一", "周二", "周三", "周四", "周五", "周六", "周日"][(v.clamp(1, 7) - 1) as usize]
            .into()
    } else if c.id.starts_with("power/") {
        if v == 0 {
            "从不".into()
        } else if v % 60 == 0 {
            format!("{} 分", v / 60)
        } else {
            format!("{v} 秒")
        }
    } else if c.id == "input/wheel" && v == 31 {
        "整页".into()
    } else if c.max == 100
        && (c.id.starts_with("audio/")
            || c.id.starts_with("display/")
            || c.id.starts_with("mixer/"))
    {
        format!("{v}%")
    } else {
        v.to_string()
    }
}

fn endpoint_labels(name: &str, input: bool) -> (String, String) {
    if let Some((title, driver)) = name.strip_suffix(')').and_then(|s| s.split_once(" ("))
        && !title.trim().is_empty()
        && !driver.trim().is_empty()
    {
        (title.into(), driver.into())
    } else {
        (
            name.into(),
            if input {
                "录音输入"
            } else {
                "音频输出"
            }
            .into(),
        )
    }
}

impl AppState {
    pub(super) fn panel_layout(&self) -> PanelLayout {
        let kind = if self.on_home() {
            PanelKind::Home
        } else if matches!(self.page,Page::Category(6)|Page::Bluetooth) && self.search.text.trim().is_empty() {
            PanelKind::DevicesHome(self.bluetooth.online,self.bluetooth.standby)
        } else if self.page == Page::QuickTiles && self.search.text.trim().is_empty() {
            PanelKind::QuickTiles(self.visible.iter().filter(|&&i|self.rows[i].module.as_ref().is_some_and(|(_,on,_)|*on)).count())
        } else if self.page == Page::TrayIcons && self.search.text.trim().is_empty() {
            PanelKind::TrayIcons
        } else if self.page == Page::Bar && self.search.text.trim().is_empty() {
            PanelKind::Bar
        } else if matches!(self.page, Page::Wifi | Page::SavedWifi)
            && self.search.text.trim().is_empty()
        {
            let count = self
                .visible
                .iter()
                .take_while(|&&i| matches!(self.rows[i].widget, Widget::Toggle(..)))
                .count();
            if count > 0 {
                PanelKind::WirelessWithToggle(count)
            } else {
                PanelKind::Wireless
            }
        } else if self.search.text.trim().is_empty() && self.page.is_takeover() {
            PanelKind::Integration
        } else if self.search.text.trim().is_empty()
            && self.page == Page::About
            && !self.visible.is_empty()
        {
            PanelKind::About
        } else if self.search.text.trim().is_empty()
            && matches!(
                self.page,
                Page::Printers
                    | Page::Output
                    | Page::Input
                    | Page::Sound
                    | Page::Displays
                    | Page::Mixer
            )
        {
            PanelKind::Devices
        } else if self.search.text.trim().is_empty()
            && matches!(
                self.page,
                Page::Category(_) | Page::Displays
            )
        {
            PanelKind::Links
        } else {
            PanelKind::Details
        };
        PanelLayout {
            width: self.width_dip,
            height: (self.height_dip - TITLE_BAR_H).max(1.0),
            count: if kind == PanelKind::About {
                3
            } else {
                self.visible.len()
            },
            kind,
        }
    }
    pub(super) fn nav_h(&self) -> f32 {
        self.panel_layout().nav_h(NAV.len())
    }
    pub(super) fn nav_y(&self, tab: usize) -> f32 {
        self.panel_layout().nav_y(NAV.len(), nav_index(tab))
    }
    pub(super) fn max_scroll(&self) -> f32 {
        self.panel_layout().max_scroll()
    }
    pub(super) fn panel_hit(&self, x: f32, y: f32) -> Option<usize> {
        self.panel_layout().target_index(x, y, &self.hits)
    }
    pub(super) fn show_selected(&mut self, n: usize) {
        let layout = self.panel_layout();
        let n = if layout.kind == PanelKind::About {
            self.visible
                .get(n)
                .map(|&i| match self.rows[i].title.as_str() {
                    "处理器" | "系统类型" | "物理内存" => 1,
                    "系统运行时间" | "供电状态" => 2,
                    _ => 0,
                })
                .unwrap_or_default()
        } else {
            n
        };
        let target = layout.scroll_target(n, self.scroll.target());
        self.scroll.set_max_scroll(self.max_scroll());
        self.scroll.scroll_by(target - self.scroll.target());
    }
    pub(super) fn drag_to(&mut self, x: f32, y: f32) {
        if let Some((id, r, v)) = &mut self.dragging
            && let Some(c) = self.rows.iter().find_map(|row| match &row.widget {
                Widget::Range(c) if c.id == *id => Some(c),
                _ => None,
            })
        {
            *v = value_at(c, PanelLayout::fraction(*r, x));
        }

        self.preview_audio();
        let metrics = self.panel_layout().metrics(self.scroll.offset());
        let offset = if self.scrollbar.is_some() && !self.panel_scroll.dragging() {
            self.panel_scroll.press(metrics, x, y)
        } else {
            if self.scrollbar.is_none() {
                self.panel_scroll.release();
            }
            self.panel_scroll.move_to(metrics, x, y)
        };
        if let Some(value) = offset {
            self.scroll.jump_to(value);
        }
    }
    fn panel_summary(&self) -> PanelSummary<Action> {
        let about = |key: &str| {
            self.data
                .details
                .iter()
                .find(|c| c.id == key && c.value.is_ok() && !c.detail.trim().is_empty())
                .map(|c| c.detail.as_str())
        };
        let title = about("about/model")
            .filter(|model| model.chars().count() <= 21)
            .unwrap_or("此电脑");
        let label = about("about/version").unwrap_or("查看 Windows 版本与设备规格");
        let count = self
            .data
            .displays
            .iter()
            .filter(|c| !c.id.ends_with("/contrast"))
            .count();
        let devices = if count == 0 {
            "显示设备".to_owned()
        } else {
            format!("{count} 台显示器")
        };
        let volume = self
            .data
            .media
            .iter()
            .find(|c| c.id.starts_with("audio/out/level"))
            .and_then(|c| c.value.as_ref().ok())
            .map(|v| {
                let muted = self
                    .data
                    .media
                    .iter()
                    .any(|c| c.id.starts_with("audio/out/mute") && c.value == Ok(1));
                if muted {
                    ("已静音".to_owned(), 0.)
                } else {
                    (format!("音量 {v}%"), *v as f32 / 100.)
                }
            });
        PanelSummary {
            title: title.to_owned(),
            detail: label.to_owned(),
            devices,
            volume,
            open: Action::Visit(Page::About),
        }
    }
    fn panel_row(&self, n: usize) -> PanelRow<Action> {
        if self.panel_layout().kind == PanelKind::About {
            use luma_ui::control_panel::device_panel::Overview;
            let value = |key: &str| {
                self.data
                    .details
                    .iter()
                    .find(|v| v.id == key && v.value.is_ok())
                    .map(|v| v.detail.clone())
                    .unwrap_or_else(|| "未能读取".to_owned())
            };
            let (title, overview) = match n {
                0 => (
                    value("about/name"),
                    Overview::Identity {
                        model: value("about/model"),
                        system: value("about/version"),
                    },
                ),
                1 => (
                    value("about/cpu"),
                    Overview::Hardware {
                        arch: value("about/arch"),
                        memory: value("about/memory"),
                    },
                ),
                _ => (
                    value("about/uptime"),
                    Overview::Activity {
                        power: value("about/power"),
                    },
                ),
            };
            return PanelRow {
                id: 237_000_000 + n as u32 * 8,
                title,
                detail: String::new(),
                widget: PanelWidget::Overview(overview),
                selected: false,
                locate: None,
            };
        }
        let index = self.visible[n];
        let row = &self.rows[index];
        let searching = !self.search.text.trim().is_empty();
        let confirm = self
            .confirm
            .as_ref()
            .filter(|a| Some(*a) == row.action_ref());
        let detail = if confirm.is_some() {
            match &row.widget {
                Widget::Button(_, Action::Defaults(defaults::Event::Clear(ext))) =>
                    format!("清除 {ext} 的 Luma 选择，恢复跟随 Windows？"),
                Widget::Button(_, Action::Defaults(defaults::Event::Select(ext,_,_))) =>
                    format!("仅在 Luma 中用此应用打开 {ext} 文件？"),
                Widget::Button(_, Action::SetDesktop(mode)) => takeover::confirmation(*mode).into(),
                Widget::Toggle(_, Action::SetTakeover(4, enabled)) => {
                    if *enabled { "下次登录时随 Explorer 启动混合桌面？" }
                    else { "关闭混合自启？当前桌面不变，下次登录使用原生桌面。" }.into()
                }
                Widget::Toggle(_, Action::SetTakeover(_, enabled)) => {
                    format!("确认{}？{}", if *enabled { "开启" } else { "关闭" }, row.detail)
                }
                Widget::Toggle(..) => "确认切换此快捷键？".into(),
                Widget::Network(_) => "忘记此网络后，重新连接时可能需要密码".into(),
                Widget::Button("卸载", _) => "确认启动此程序的卸载命令？".into(),
                _ => "将移除登录启动项，无法在这里恢复".into(),
            }
        } else if searching && !app_sort::is_control(row) && !matches!(row.widget, Widget::Link(..)) {
            format!(
                "{}  ›  {}   ·   {}",
                tab_title(row.page.section()),
                row.page.title(),
                row.detail
            )
        } else {
            row.detail.clone()
        };
        let widget = if let Some(accept) = confirm {
            PanelWidget::Confirm {
                origin: match &row.widget {
                    Widget::Toggle(on,_)=>luma_ui::control_panel::confirm_pill::Origin::Switch(*on),
                    Widget::Button(label,_)=>luma_ui::control_panel::confirm_pill::Origin::Button(label),
                    _=>luma_ui::control_panel::confirm_pill::Origin::Button("确认"),
                },
                cancel: Action::Cancel,
                accept: accept.clone(),
            }
        } else {
            match &row.widget {
                Widget::Link(_, action @ Action::Visit(Page::App(key, _))) => {
                    PanelWidget::App(self.app_icons.bitmap(*key), action.clone())
                }
                Widget::Link(icon, action) => PanelWidget::Link(*icon, action.clone()),
                Widget::Extension(focus) => PanelWidget::FileExtension {
                    field: self.defaults.field.clone(), focus:focus.clone(),
                    submit:Action::Defaults(defaults::Event::Submit),
                    presets:defaults::PRESETS.map(|ext|(ext, Action::Defaults(defaults::Event::Preset(ext)))),
                },
                Widget::BluetoothMaster(enabled,toggle)=>PanelWidget::BluetoothMaster {
                    enabled:*enabled, toggle:toggle.clone(), add:Action::SystemUi(SystemUi::AddDevice),
                    pending:self.pending_toggle(toggle),
                },
                Widget::BluetoothDevice(connected,action)=>PanelWidget::BluetoothDevice{
                    connected:*connected, action:action.clone(),
                    link: match action {
                        Action::Bluetooth(bluetooth::Event::More(id)) => self.data.bt.as_ref()
                            .and_then(|b| b.snapshot.devices.iter().find(|d| &d.id == id))
                            .and_then(|d| platform_win32::bluetooth::link_label(d))
                            .map(|label| (label.into(), Action::Bluetooth(bluetooth::Event::Link(id.clone(),*connected!=Some(true))))),
                        _ => None,
                    }
                },
                Widget::Info => PanelWidget::Info,
                Widget::Network(item) => item.widget(),
                Widget::Group(title) => PanelWidget::WirelessHeader {
                    label: title,
                    refresh: Action::Wireless(wireless::Event::Scan),
                    busy: self.wireless.is_scanning(),
                },
                Widget::Endpoint {
                    main,
                    comm,
                    default,
                    communication,
                } if !searching => PanelWidget::Endpoint {
                    input: self.page == Page::Input,
                    main: *main,
                    comm: *comm,
                    default: default.clone(),
                    communication: communication.clone(),
                },
                Widget::Endpoint { .. } => {
                    PanelWidget::Link(LumaIcon::Volume, Action::Locate(index))
                }
                Widget::Button(_, Action::Printer(name, _)) => self.printers.widget(name),
                Widget::Secret => PanelWidget::Secret {
                    masked: self.wireless.mask(),
                    label: "连接",
                    action: Action::Wireless(wireless::Event::Submit),
                },
                Widget::Warning => PanelWidget::Warning,
                Widget::Toggle(on, action) => {
                    if let Some((target, phase)) = self.pending_toggle(action) {
                        PanelWidget::PendingToggle(target, phase)
                    } else {
                        PanelWidget::Toggle(*on, action.clone())
                    }
                }
                Widget::Button(label,Action::PickAccent) => PanelWidget::ColorButton(label,luma_ui::color_picker::color(self.accent_value()),Action::PickAccent),
                Widget::Button(label, action) => PanelWidget::Button(label, action.clone()),
                Widget::Choices(current, values) => PanelWidget::Choices(
                    if matches!(values.first(), Some((_, Action::Surface(_)))) {
                        luma_ui::theme::surface_index()
                    } else { *current },
                    values.clone(),
                ),
                Widget::Range(ctrl) => {
                    let drag = self.dragging.as_ref().filter(|(key, ..)| key == &ctrl.id);
                    let value = drag
                        .map(|d| d.2)
                        .unwrap_or_else(|| ctrl.value.as_ref().copied().unwrap_or_default());
                    if let Some((muted, mute)) = &row.mute {
                        PanelWidget::Volume {
                            progress: value as f32 / 100.,
                            label: format_value(ctrl, value),
                            dragging: drag.is_some(),
                            slider: Action::Slider(ctrl.id.clone()),
                            muted: *muted,
                            mute: mute.clone(),
                            input: ctrl.id.starts_with("audio/in/"),
                        }
                    } else {
                        PanelWidget::Range {
                            progress: (value - ctrl.min) as f32
                                / (ctrl.max - ctrl.min).max(1) as f32,
                            label: format_value(ctrl, value),
                            wide: ctrl.id.starts_with("power/"),
                            dragging: drag.is_some(),
                            slider: Action::Slider(ctrl.id.clone()),
                            steps: [false, true]
                                .map(|up| self.slider_action(&ctrl.id, step(ctrl, up))),
                        }
                    }
                }
            }
        };
        let widget=match widget {
            _ if !searching && row.module.is_some() => {
                let (glyph,added,change)=row.module.as_ref().unwrap();
                let resize=if let Widget::Choices(active,choices)=&row.widget {
                    Some(Action::Choose(row.id,*active,choices.clone()))
                }else{None};
                PanelWidget::Module{glyph,added:*added,change:change.clone(),resize,progress:self.search_menu.dropdown_progress(row.id)}
            }
            PanelWidget::Choices(active,choices) if choices.len()>3 || choices.iter().any(|(s,_)|s.chars().count()>4) => {
                let label=choices.get(active).map(|v|v.0).unwrap_or("自定义");
                PanelWidget::Dropdown(label,Action::Choose(row.id,active,choices),self.search_menu.dropdown_progress(row.id))
            }
            other if !searching && self.page==Page::TrayIcons => {
                let glyph=match &row.widget {
                    Widget::Toggle(_,Action::Set(_,key,_))=>panels::tray_module(key).unwrap_or("notif"),
                    _=>"notif"
                };
                match other {
                    PanelWidget::Toggle(on,action)=>PanelWidget::Tray(glyph,on,Some(action),0.),
                    PanelWidget::PendingToggle(on,phase)=>PanelWidget::Tray(glyph,on,None,phase),
                    other=>other,
                }
            }
            other=>other,
        };
        let (title, detail) = if let Widget::Endpoint { .. } = row.widget
            && !searching
        {
            endpoint_labels(&row.title, self.page == Page::Input)
        } else {
            (row.title.clone(), detail)
        };
        PanelRow {
            id: row.id,
            title,
            detail: if matches!(&row.widget,Widget::Button(_,Action::PickAccent)) {
                format!("#{:06X}  ·  调色板、HEX 或 RGB 输入",self.accent_value())
            } else { detail },
            widget,
            selected: self.keyboard_focus && self.selected == Some(n),
            locate: (searching && !app_sort::is_control(row)).then_some(Action::Locate(index)),
        }
    }
    pub(super) fn render(&mut self) {
        let p = self.palette();
        let Some(mut c) = self.canvas.take() else {
            return;
        };
        let layout = self.panel_layout();
        self.scroll.set_max_scroll(layout.max_scroll());
        let offset = self.scroll.offset();
        let transition_y = self.page_transition.offset_y() + self.scroll_overscroll.offset_dip;
        let content_offset = offset - transition_y;
        self.ripples.shift_y(self.last_scroll_y - content_offset);
        self.last_scroll_y = content_offset;
        if self.scrollbar.is_none() {
            self.panel_scroll.release();
        }
        if self.cursor_pos.is_none() {
            self.panel_scroll.leave();
        }
        let searching = !self.search.text.trim().is_empty();
        let busy = self.jobs.iter().any(|j| {
            if j.write || j.timed_out {
                return false;
            }
            if searching {
                return true;
            }
            match self.page {
                Page::About
                | Page::Storage
                | Page::Connections
                | Page::Disk(_)
                | Page::Adapter(_) => j.tab == 7 && j.displays,
                Page::Category(6)|Page::Bluetooth => j.tab==bluetooth::LANE && self.data.bt.is_none(),
                Page::Wifi | Page::Proxy => j.tab == 7 && !j.displays,
                Page::Display(..) | Page::Displays => j.tab == 1 && j.displays,
                Page::Sound | Page::Input | Page::Output | Page::Mixer => j.tab == 1 && !j.displays,
                Page::Personalize(_)
                | Page::Profile
                | Page::Clock
                | Page::Language
                | Page::GameMode
                | Page::Captures => j.tab == ACCOUNT,
                Page::Multitasking
                | Page::Clipboard
                | Page::AccessibleInput
                | Page::Permissions
                | Page::UpdateHistory
                | Page::UpdateStatus => j.tab == UPDATE,
                _ => j.tab == self.page.tab(),
            }
        });

        let mut parents = Vec::new();
        let mut parent = if self.device_shortcut() {
            if matches!(self.page, Page::Display(..)) {
                parents.push((Page::Displays.title().to_owned(), Action::Back));
            }
            Some(Page::Category(6))
        } else {
            self.page.parent()
        };
        while let Some(node) = parent {
            parent = node.parent();
            parents.push((node.title().to_owned(), Action::Breadcrumb(node)));
        }
        let empty = if busy {
            "正在读取设备和设置…"
        } else if searching {
            "没有匹配项，请尝试其他关键词"
        } else {
            self.page.no_data()
        };
        let status = if self.confirm.is_some() {
            Some(("按 Esc 取消", p.warning))
        } else if self.page.is_takeover() && self.takeover.writing() {
            Some(("正在应用并核对实际状态，请稍候…", p.text_secondary))
        } else if matches!(self.page, Page::Wifi | Page::SavedWifi)
            && let Some(task) = self.wireless.progress()
        {
            Some((task, p.text_secondary))
        } else if !self.status_toast.is_empty() {
            Some((
                self.status_toast.as_str(),
                if self.failed { p.danger } else { p.success },
            ))
        } else {
            None
        };
        let keys: Vec<_> = layout
            .visible(offset)
            .filter_map(|n| self.visible.get(n).copied())
            .filter_map(|n| match self.rows[n].action_ref() {
                Some(Action::Visit(Page::App(key, _))) => Some(*key),
                _ => None,
            })
            .chain(self.popup.key.filter(|_| self.popup.panel.visible()))
            .collect();
        self.app_icons.prepare(&c, self.hwnd, &keys);
        let target = if searching {
            NativeTarget::Panel
        } else {
            self.page.native_target()
        };
        let page = PanelPage {
            layout,
            nav: NAV
                .into_iter()
                .map(|tab| (tab_title(tab), icon(tab), Action::SelectTab(tab)))
                .collect(),
            active: nav_index(self.active_section()),
            search: &self.search,
            title: self.page.title(),
            parents,
            back: (searching || self.page != Page::Home).then_some(Action::Back),
            focus: Action::Search,
            clear: Action::Clear,
            refresh: Action::Refresh,
            system: if !searching && self.page==Page::Integration {
                Some(("默认应用",Action::Visit(Page::Defaults)))
            } else { (!searching
                && !matches!(
                    self.page,
                    Page::Home
                        | Page::SystemCatalog(_)
                        | Page::Wifi
                        | Page::SavedWifi
                        | Page::Terminal
                        | Page::Integration
                        | Page::DesktopMode
                        | Page::Defaults
                ))
            .then_some((target.label(), Action::SystemUi(SystemUi::Native(target)))) },
            scroll: Action::Scroll,
            summary: self.on_home().then(|| self.panel_summary()),
            empty,
            status,
            cursor: self
                .cursor_pos
                .filter(|_| !self.popup.panel.visible() && !self.search_menu.is_visible() && !self.bluetooth.dialog.is_visible())
                .map(|(x, y)| (x, y - TITLE_BAR_H)),
            offset,
            transition: (self.page_transition.opacity(), transition_y),
        };
        let rows = layout.visible(offset).map(|n| self.panel_row(n)).collect();
        let title_r = self.title_bar_rect();
        self.title_bar.maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
        c.begin_draw(p.window_bg);
        c.set_reveal(
            self.cursor_pos,
            self.ui_tokens.reveal_radius,
            self.ui_tokens.reveal_intensity,
        );
        c.draw_title_bar(title_r, &self.title_bar, self.cursor_pos, &p, 1.0);
        c.draw_luma_icon(
            LumaIcon::Settings,
            title_r.x + 21.0,
            title_r.y + title_r.h * 0.5,
            13.0,
            p.accent,
        );

        let panel_cursor = page.cursor;
        c.set_translation(0.0, TITLE_BAR_H);
        c.set_reveal(
            panel_cursor,
            self.ui_tokens.reveal_radius,
            self.ui_tokens.reveal_intensity,
        );
        let mut painter = PanelPainter {
            hover_deck: &mut self.hover_deck,
            seg_indicators: &mut self.seg_indicators,
            hits: Vec::with_capacity(self.hits.len()),
        };
        painter.draw(
            &c,
            &p,
            page,
            rows,
            &mut self.tab_indicator,
            &self.panel_scroll,
            &self.ripples,
            self.ui_tokens.ripple_strength,
        );
        c.reset_transform();
        self.hits = painter.hits;
        if self.popup.panel.visible() {
            let image = self.popup.key.and_then(|key| self.app_icons.bitmap(key));
            self.popup
                .panel
                .draw(&c, &p, self.popup_bounds(), image.as_ref());
        }
        if self.search_menu.is_visible() {
            c.draw_luma_menu(&self.search_menu, 10.0, &p);
        }
        if self.bluetooth.dialog.is_visible() {
            c.draw_dialog(RectF::new(0.,0.,self.width_dip,self.height_dip),&self.bluetooth.dialog,self.cursor_pos,&p);
        }
        if let Some(picker)=self.picker.as_ref() {
            picker.draw(&c,&p,self.width_dip,self.height_dip);
        }
        if c.end_draw().is_ok() {
            self.canvas = Some(c);
        } else {
            self.canvas = LumaCanvas::new(
                self.hwnd,
                (self.width_dip * self.dpi / 96.) as u32,
                (self.height_dip * self.dpi / 96.) as u32,
                self.dpi,
            )
            .ok();
        }
        self.ensure_anim_timer();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sliders_clamp_and_format_units() {
        let mut c = Control {
            id: "power/screen".into(),
            title: "".into(),
            detail: "".into(),
            min: 0,
            max: 7200,
            step: 60,
            value: Ok(90),
        };
        assert_eq!(value_at(&c, -1.), 0);
        assert_eq!(value_at(&c, 1.5), 7200);
        assert_eq!(value_at(&c, 0.5), 3600);
        assert_eq!(step(&c, false), 60);
        assert_eq!(step(&c, true), 120);
        assert_eq!(format_value(&c, 0), "从不");
        c.id = "input/wheel".into();
        assert_eq!(format_value(&c, 31), "整页");
    }
    #[test]
    fn long_device_names_keep_driver_subtitles() {
        assert_eq!(
            endpoint_labels("DP (NVIDIA High Definition Audio)", false),
            ("DP".into(), "NVIDIA High Definition Audio".into())
        );
        assert_eq!(
            endpoint_labels("USB Mic", true),
            ("USB Mic".into(), "录音输入".into())
        );
    }
    #[test]
    fn navigation_is_a_permutation() {
        assert_eq!(NAV.map(tab_title), luma_ui::control_panel::CATEGORY_NAMES);
        for tab in NAV {
            assert_eq!(NAV[nav_index(tab)], tab);
            let page = Page::entry(tab);
            assert_eq!(page.section(), tab);
            let _ = icon(tab);
        }
    }
}

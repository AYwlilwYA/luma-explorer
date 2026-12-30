use super::*;
#[derive(Clone)]
pub(super) enum Widget {
    Extension(Action),
    Link(LumaIcon, Action),
    Info,
    Network(wireless::Item),
    BluetoothMaster(Option<bool>, Action),
    BluetoothDevice(Option<bool>, Action),
    Endpoint { main: bool, comm: bool, default: Action, communication: Action },
    Secret,
    Group(&'static str),
    Warning,
    Toggle(bool, Action),
    Range(Control),
    Choices(usize, Vec<(&'static str, Action)>),
    Button(&'static str, Action),
}
#[derive(Clone)]
pub(super) struct Row {
    pub tab: usize,
    pub page: Page,
    pub title: String,
    pub detail: String,
    pub widget: Widget,
    pub module: Option<(&'static str, bool, Action)>,
    pub mute: Option<(bool, Action)>,
    pub id: u32,
    index: String,
}
impl Row {
    pub(super) fn new(
        tab: usize,
        title: impl Into<String>,
        detail: impl Into<String>,
        widget: Widget,
    ) -> Self {
        let title = title.into();
        let detail = detail.into();
        let alias = match tab {
            0 => "power sleep",
            1 => "显示与声音",
            2 => "apps",
            3 => "theme",
            4 => "files",
            5 => "menu",
            6 => "mouse keyboard",
            7 => "network",
            ACCOUNT => "account 用户",
            TIME => "time language",
            GAMING => "game xbox",
            ACCESS => "accessibility",
            PRIVACY => "privacy",
            UPDATE => "update",
            _ => "",
        };
        let index = format!("{title} {detail} {} {alias}", tab_title(tab)).to_lowercase();
        Self {
            tab,
            page: Page::category(tab),
            title,
            detail,
            widget,
            module: None,
            mute: None,
            id: 0,
            index,
        }
    }
    fn module(mut self,id:&'static str,shown:bool,change:Action)->Self {
        self.module=Some((id,shown,change));
        self.at(Page::QuickTiles)
    }
    fn aliases(mut self, words: &str) -> Self {
        self.index.push(' ');
        self.index.push_str(words);
        self
    }
    pub(super) fn at(mut self, page: Page) -> Self {
        self.index.push(' ');
        self.index.push_str(&page.title().to_lowercase());
        if page.section() != self.tab {
            self.index.push(' ');
            self.index
                .push_str(&tab_title(page.section()).to_lowercase());
        }
        self.page = page;
        self
    }
    pub(super) fn control(tab: usize, c: &Control) -> Self {
        let mut detail = c.detail.clone();
        let widget = match &c.value {
            Err(e) => {
                detail = e.clone();
                Widget::Warning
            }
            Ok(mask) if endpoint(&c.id) && (0..=3).contains(mask) => Widget::Endpoint {
                main: mask & 1 != 0,
                comm: mask & 2 != 0,
                default: Action::Change(c.id.clone(), 1, None),
                communication: Action::Change(c.id.clone(), 2, None),
            },
            Ok(_) if c.max <= c.min => Widget::Info,
            Ok(_) if c.id == windows_pages::updates::CHECK =>
                Widget::Button("检查更新", Action::Change(c.id.clone(), 1, None)),
            Ok(v) if c.min == 0 && c.max == 1 => Widget::Toggle(
                *v != 0,
                Action::Change(c.id.clone(), i32::from(*v == 0), None),
            ),
            Ok(v)
                if matches!(
                    c.id.as_str(),
                    "personal/game/mode" | "personal/game/controller"
                ) && (0..=2).contains(v) =>
            {
                Widget::Choices(
                    *v as usize,
                    ["关", "开", "系统默认"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, label)| (label, Action::Change(c.id.clone(), i as i32, None)))
                        .collect(),
                )
            }
            Ok(_) => Widget::Range(c.clone()),
        };

        let mut title = c.title.clone();
        if c.id.starts_with("display/")
            && let Some((monitor, setting)) = c.title.rsplit_once(" · ")
            && matches!(setting, "亮度" | "对比度")
        {
            title = format!("{setting} · {monitor}");
        }
        let mut row = Self::new(tab, title, detail, widget).at(Page::control(c));
        let aliases = if c.id.starts_with("audio/") {
            " volume 音量 sound audio 声音"
        } else if c.id.starts_with("mixer/") {
            " mixer volume 混音器"
        } else if c.id.starts_with("device/wifi/") {
            " wifi wi-fi 无线"
        } else if c.id.starts_with("device/bt/") {
            " bluetooth 蓝牙"
        } else if c.id.starts_with("display/") {
            " monitor display 显示器"
        } else if c.id.starts_with("device/disk/") {
            " disk 存储 磁盘 硬盘"
        } else if c.id.starts_with("device/if/") {
            " 网卡 网络连接 适配器"
        } else if c.id == "about/cpu" {
            " cpu 处理器"
        } else if c.id == "about/memory" {
            " ram 物理内存"
        } else {
            ""
        };
        if let Some(ident) = c.id.strip_prefix("device/disk/") {
            if !ident.contains('/') {
                row.widget = Widget::Link(LumaIcon::Drive, Action::Visit(Page::Disk(ident.into())));
            }
        } else if let Some(ident) = c.id.strip_prefix("device/if/")
            && !ident.contains('/')
        {
            row.widget = Widget::Link(
                LumaIcon::Network,
                Action::Visit(Page::Adapter(ident.into())),
            );
        }
        row.index.push_str(aliases);
        row
    }
    pub(super) fn key(&self) -> String {
        match &self.widget {
            Widget::Range(c) => c.id.clone(),
            Widget::BluetoothDevice(_, Action::Bluetooth(bluetooth::Event::More(id))) => id.clone(),
            Widget::Toggle(_, Action::Change(id, ..))
            | Widget::Endpoint { default: Action::Change(id, ..), .. } => id.clone(),
            Widget::Toggle(_, Action::SetMenuItem(item, _)) => item.id(),
            Widget::Link(_, Action::Visit(Page::ExtensionOrder(id, _))) => id.clone(),
            Widget::Link(_, Action::Visit(Page::App(key, _))) => key.to_string(),
            Widget::Link(
                _,
                Action::Visit(Page::Display(key, _) | Page::Adapter(key) | Page::Disk(key)),
            ) => key.clone(),
            _ => String::new(),
        }
    }
    pub fn guarded(&self) -> bool {
        matches!(
            &self.widget,
            Widget::Button(_, Action::Remove(..) | Action::Uninstall(..) | Action::SetDesktop(_))
                | Widget::Button(_, Action::Defaults(defaults::Event::Clear(_) | defaults::Event::Select(..)))
                | Widget::Toggle(_, Action::SetTakeover(..))
                | Widget::Network(wireless::Item { action: Some(Action::Wireless(wireless::Event::Forget(..))), .. })
                | Widget::Toggle(
                    _,
                    Action::Set(
                        Area::Shell,
                        "takeover_win_i"
                            | "enable_alt_space_hotkey",
                        _
                    )
                )
        )
    }
    pub fn action(&self) -> Option<Action> {
        self.action_ref().cloned()
    }
    pub fn action_ref(&self) -> Option<&Action> {
        match &self.widget {
            Widget::Extension(a) | Widget::Link(_, a) | Widget::Toggle(_, a) | Widget::Button(_, a) => Some(a),
            Widget::BluetoothMaster(Some(_),a) | Widget::BluetoothDevice(_,a) => Some(a),
            Widget::BluetoothMaster(None,_) => Some(&Action::SystemUi(SystemUi::AddDevice)),
            Widget::Network(item) => item.action.as_ref(),
            Widget::Endpoint { default, .. } => Some(default),
            Widget::Group(_) => Some(&Action::Wireless(wireless::Event::Scan)),
            _ => self.mute.as_ref().map(|(_, a)| a),
        }
    }
}
pub(super) fn filtered(rows: &[Row], tab: usize, query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    if terms.is_empty() {
        return rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (r.tab == tab).then_some(i))
            .collect();
    }
    let mut out = Vec::new();
    let mut matches = Vec::new();
    let mut related = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if !terms.iter().all(|term| row.index.contains(term)) {
            continue;
        }
        let title = row.title.to_lowercase();
        if title == query.trim() {
            out.push(i);
        } else if title.contains(query.trim()) {
            matches.push(i);
        } else {
            related.push(i);
        }
    }
    out.extend(matches);
    out.extend(related);
    out
}
pub(super) fn catalog(data: &Data, s: &ShellConfig, f: &FilesPrefs) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut media = data.media.iter().peekable();
    while let Some(c) = media.next() {
        let mut row = Row::control(1, c);
        if matches!(&row.widget, Widget::Range(_))
            && c.max == 100
            && let Some((kind, rest)) = c.id.split_once("/level/")
            && matches!(kind, "audio/out" | "audio/in" | "mixer")
            && let Some(mute) = media.peek()
            && mute.id == format!("{kind}/mute/{rest}")
            && let Ok(v @ 0..=1) = mute.value
        {
            row.mute = Some((v == 1, Action::Change(mute.id.clone(), 1 - v, None)));
            row.index.push_str(" 静音 取消静音 mute");
            media.next();
        }
        rows.push(row);
    }
    for c in &data.displays {
        rows.push(Row::control(1, c));
    }
    for c in &data.power {
        rows.push(Row::control(0, c));
    }
    for p in &data.plans {
        let w = if p.active {
            Widget::Info
        } else {
            Widget::Button("启用", Action::Activate(p.id))
        };
        rows.push(
            Row::new(
                0,
                &p.label,
                if p.active {
                    "当前电源计划"
                } else {
                    "可用电源计划"
                },
                w,
            )
            .at(Page::Plans),
        );
    }
    for c in &data.inputs {
        rows.push(Row::control(6, c));
    }
    if let Some(proxy) = &data.proxy {
        let (hint, w) = match proxy {
            Ok(p) if !p.enabled && p.server.trim().is_empty() => {
                ("未配置代理地址，无法启用".into(), Widget::Info)
            }
            Ok(p) => (
                if p.enabled {
                    "正在使用已配置的代理地址"
                } else {
                    "已配置地址，当前未开启"
                }
                .into(),
                Widget::Toggle(p.enabled, Action::Proxy(!p.enabled)),
            ),
            Err(e) => (e.clone(), Widget::Warning),
        };
        rows.push(Row::new(7, "手动代理", hint, w).at(Page::Proxy));
    }
    let mut device_names = HashMap::new();
    for c in &data.details {
        let mut row = Row::control(if c.id.starts_with("about/") { 1 } else { 7 }, c);
        if matches!(row.widget, Widget::Link(..)) {
            device_names.insert(c.id.as_str(), c.title.to_lowercase());
        } else if let Some((parent, _)) = c.id.rsplit_once('/')
            && let Some(title) = device_names.get(parent)
        {
            row.index.push(' ');
            row.index.push_str(title);
        }
        rows.push(row);
    }
    let (switches, status): (Vec<_>, Vec<_>) = data
        .devices
        .iter()
        .partition(|c| !c.id.contains("/status/"));
    for c in switches {
        let mut row = Row::control(7, c);
        if c.id.starts_with("device/bt/") && c.value.is_ok() && row.title == row.detail {
            let connected = status
                .iter()
                .filter(|d| d.id.starts_with("device/bt/status/") && d.detail == "已连接")
                .count();
            row.detail = match c.value {
                Ok(0) => "已关闭".into(),
                _ if connected > 0 => format!("已连接 {connected} 台设备"),
                _ => "已开启".into(),
            };
        }
        rows.push(row);
    }
    for (page, title, hint, label, target) in [
        (
            Page::Bluetooth,
            "添加设备",
            "打开 Windows 配对窗口，选择蓝牙设备",
            "添加",
            SystemUi::AddDevice,
        ),
        (
            Page::Bluetooth,
            "管理已配对设备",
            "在 Windows 中连接、断开或移除设备",
            "管理",
            SystemUi::Devices,
        ),
    ] {
        rows.push(
            Row::new(
                7,
                title,
                hint,
                Widget::Button(label, Action::SystemUi(target)),
            )
            .at(page),
        );
    }
    for c in status {
        rows.push(Row::control(7, c));
    }
    let mut choices =
        |key, title: &str, detail: &str, current: Value, options: &[(&'static str, Value)]| {
            let active = options.iter().position(|(_, v)| *v == current).unwrap_or(0);
            let mut row = Row::new(
                3,
                title,
                detail,
                Widget::Choices(
                    active,
                    options
                        .iter()
                        .map(|(label, v)| (*label, Action::Set(Area::Shell, key, v.clone())))
                        .collect(),
                ),
            );
            for (label, _) in options {
                row.index.push_str(label);
            }
            rows.push(row.at(Page::setting(key)));
        };
    choices(
        "theme_mode",
        "界面主题",
        "状态栏、Dock 和设置窗口",
        json!(s.theme_mode),
        &[
            ("深色", json!(ThemeMode::Dark)),
            ("浅色", json!(ThemeMode::Light)),
            ("跟随系统", json!(ThemeMode::System)),
        ],
    );
    choices(
        "topbar_bottom",
        "状态栏位置",
        "",
        json!(s.topbar_bottom),
        &[("顶部", json!(false)), ("底部", json!(true))],
    );
    choices(
        "start_anchor",
        "开始菜单位置",
        "自动时按 Win 从 Dock 上方展开",
        json!(s.start_anchor),
        &[("自动", json!("auto")), ("Dock 上方", json!("dock")), ("开始按钮旁", json!("button"))],
    );
    choices(
        "dock_style",
        "Dock 任务栏",
        "",
        json!(s.dock_style),
        &[
            ("合并", json!(DockStyle::MergedCompact)),
            ("紧凑", json!(DockStyle::ExpandedCompact)),
            ("详细标签", json!(DockStyle::DetailedPill)),
        ],
    );
    choices(
        "dock_maximize_mode",
        "窗口最大化时 Dock 行为",
        "全屏时始终隐藏",
        json!(s.dock_maximize_mode),
        &[
            (
                "悬浮缩小透明",
                json!(shell_protocol::DockMaximizeMode::FloatCompact),
            ),
            (
                "预留工作区",
                json!(shell_protocol::DockMaximizeMode::ReserveWorkArea),
            ),
            (
                "最大化时隐藏",
                json!(shell_protocol::DockMaximizeMode::AutoHide),
            ),
        ],
    );
    choices(
        "secondary_dock_delay_ms",
        "副屏底边唤出邻屏 Dock",
        "按停留方向显示相邻屏幕的 Dock",
        json!(s.secondary_dock_delay_ms),
        &[
            ("关闭", json!(0)),
            ("250 毫秒", json!(250)),
            ("500 毫秒", json!(500)),
            ("1 秒", json!(1000)),
        ],
    );
    choices(
        "peek_occlusion_mode",
        "预览时其他窗口",
        "",
        json!(s.peek_occlusion_mode),
        &[
            ("隐藏（推荐）", json!(shell_protocol::PeekOcclusionMode::Hide)),
            ("透明变淡", json!(shell_protocol::PeekOcclusionMode::Dim)),
        ],
    );
    choices(
        "motion_level",
        "界面动效",
        "同时遵循系统的减少动画偏好",
        json!(s.motion_level),
        &[
            ("完整", json!(MotionLevel::Full)),
            ("精简", json!(MotionLevel::Reduced)),
            ("关闭", json!(MotionLevel::Off)),
        ],
    );
    let modes = [
        ("完整", MotionLevel::Full),
        ("精简", MotionLevel::Reduced),
        ("关闭", MotionLevel::Off),
    ];
    let selected = modes
        .iter()
        .position(|(_, mode)| *mode == f.files_motion)
        .unwrap_or(0);
    rows.push(
        Row::new(
            4,
            "文件管理器动效",
            "调整滚动和交互动效，独立于 Shell",
            Widget::Choices(
                selected,
                modes
                    .into_iter()
                    .map(|(label, m)| (label, Action::Set(Area::Files, "motion_level", json!(m))))
                    .collect(),
            ),
        )
        .at(Page::Layout)
        .aliases("文件动画 文件管理器动画 完整 精简 关闭"),
    );
    rows.push(Row::new(4,"文件夹选项","启动位置、单击打开、同类视图、搜索索引与右键菜单",
        Widget::Button("打开选项",Action::FolderOptions)).at(Page::Layout)
        .aliases("文件管理器 资源管理器 文件夹设置 文件夹选项 索引 文件视图 explorer folder options"));
    rows.push(Row::new(3,"自动补位","移除磁贴后填补空位",Widget::Toggle(s.cc_auto_fill,
        Action::Set(Area::Shell,"cc_auto_fill",json!(!s.cc_auto_fill)))).at(Page::QuickTiles));
    let first_tile=rows.len();
    let mut devices=vec![("volume".to_owned(),"音量".to_owned())];
    if s.merge_brightness {
        devices.push(("brightness:merged".into(),"合并亮度".into()));
    } else {
        for (key,name) in &data.level_names {
            devices.push((key.clone(),format!("亮度 · {name}")));
        }
        for key in s.cc_grid.keys().filter(|k|k.starts_with("brightness:") && *k!="brightness:merged"){
            if !devices.iter().any(|(id,_)|id==key) {
                let label=key.split('#').nth(1).unwrap_or("显示器");
                devices.push((key.clone(),format!("亮度 · {label}（未连接）")));
            }
        }
    }
    if devices.len()==1{devices.push(("brightness.default".into(),"显示器亮度".into()));}
    for (key,name) in devices{
        let id=if key=="volume"&&!s.cc_grid.contains_key("volume"){"volume.default"}else{&key};
        let dims=s.cc_grid.get(id).or_else(||if key!="volume"{s.cc_grid.get("brightness.default")}else{None}).copied().unwrap_or([0,0,4,1,0]);
        let mut layout=s.cc_grid.clone();
        let options=[("1×1",1,1),("1×2",2,1),("1×4",4,1),("2×1",1,2),("4×1",1,4)];
        let active=options.iter().position(|(_,w,h)|(*w,*h)==(dims[2],dims[3])).unwrap_or(options.len());
        let choices=options.into_iter().map(|(label,w,h)|{
            layout.insert(id.to_string(),[dims[0],dims[1],w,h,dims[4]&1]);
            (label,Action::Set(Area::Shell,"cc_grid",json!(layout)))
        }).collect();
        let mut flipped=dims;
        flipped[4]^=2;
        layout.insert(id.to_string(),flipped);
        rows.push(Row::new(3,name,format!("{}×{}",dims[3],dims[2]),Widget::Choices(active,choices))
            .module(if key=="volume"{"volume"}else{"brightness"},dims[4]&2==0,Action::Set(Area::Shell,"cc_grid",json!(layout))));
    }
    let sizes=shell_protocol::cc_tile_sizes(&s.cc_tiles,&s.cc_sizes);
    for (i,id) in s.cc_tiles.iter().take(sizes.len()).enumerate() {
        let Some(&(glyph,_,name))=shell_protocol::CC_CATALOG.iter().find(|t|t.0==id) else { continue };
        let dim=s.cc_grid.get(id);
        let (w,h)=dim.map(|slot|(slot[2],slot[3])).unwrap_or(([1,2,4][sizes[i].saturating_sub(1).min(2) as usize],1));
        let choices=["1×1","1×2","1×4"].into_iter().enumerate().map(|(j,label)|{
            let mut map=s.cc_grid.clone();
            if let Some(slot)=map.get_mut(id){
                slot[2]=[1,2,4][j];slot[3]=1;
                (label,Action::Set(Area::Shell,"cc_grid",json!(map)))
            } else {
                let mut map=s.cc_sizes.clone();
                map.insert(id.clone(),j as u8+1);
                (label,Action::Set(Area::Shell,"cc_sizes",json!(map)))
            }
        }).collect();
        let active=match (h,w){(1,1)=>0,(1,2)=>1,(1,4)=>2,_=>3};
        let mut ids=s.cc_tiles.clone();
        ids.retain(|v|v!=id);
        rows.push(Row::new(3,name,format!("{h}×{w}"),Widget::Choices(active,choices))
            .module(glyph,true,Action::Set(Area::Shell,"cc_tiles",json!(ids))).aliases("控制中心 快捷磁贴 大小 调整"));
    }
    for &(id,_,name) in shell_protocol::CC_CATALOG {
        if s.cc_tiles.iter().any(|v|v==id) {continue;}
        let mut ids=s.cc_tiles.clone();
        ids.push(id.to_owned());
        let add=Action::Set(Area::Shell,"cc_tiles",json!(ids));
        rows.push(Row::new(3,name,"",Widget::Button("添加",add.clone())).module(id,false,add));
    }
    rows[first_tile..].sort_by_key(|r| !r.module.as_ref().is_some_and(|(_,shown,_)|*shown));
    let mut toggles = |tab, area, items: &[(&'static str, &str, &str, bool)]| {
        for &(key, title, detail, value) in items {
            rows.push(
                Row::new(
                    tab,
                    title,
                    detail,
                    Widget::Toggle(value, Action::Set(area, key, json!(!value))),
                )
                .at(Page::setting(key))
                .aliases(match key {
                    "restore_tabs_on_startup" => "恢复标签 记住标签 启动恢复 历史窗口",
                    "recursive_folder_sizes" => "目录大小 文件夹大小 预加载 索引 低性能",
                    "show_extensions" => "显示后缀名 文件后缀",
                    "show_open_with" => "选择程序 打开程序",
                    "show_checkboxes" => "多选框",
                    "preview_open" => "预览面板",
                    "show_nav_pane" => "导航窗格",
                    "takeover_win_i" => "设置快捷键",
                    "tray_show_touch_keyboard" => "托盘状态栏 屏幕键盘 touch keyboard",
                    "tray_show_pen" => "托盘状态栏 墨迹 手写笔 pen ink",
                    k if k.starts_with("tray_show_") => "托盘状态栏 图标",
                    k if k.starts_with("monitor_") => "性能 实时监控",
                    "enable_alt_space_hotkey" => "启动器 快捷键 alt space",
                    "enable_input_log" => "故障排查 卡死 看门狗 日志",
                    _ => "",
                }),
            );
        }
    };
    for &(key, id, title, detail) in TRAY_SWITCHES {
        toggles(3, Area::Shell, &[(key, title, detail, s.topbar_modules.iter().any(|m| m == id))]);
    }
    toggles(
        3,
        Area::Shell,
        &[
            (
                "monitor_on_topbar",
                "在状态栏显示实时数据",
                "关闭后保留监控图标，点击可查看全部数据",
                s.monitor_on_topbar && s.topbar_modules.iter().any(|id| id == "monitor"),
            ),
            (
                "monitor_show_cpu",
                "显示 CPU 占用",
                "在状态栏监控中包含处理器负载",
                s.monitor_show_cpu,
            ),
            (
                "monitor_show_ram",
                "显示内存占用",
                "在状态栏监控中包含物理内存用量",
                s.monitor_show_ram,
            ),
            (
                "monitor_show_net",
                "显示实时网速",
                "在状态栏监控中包含上传和下载速率",
                s.monitor_show_net,
            ),
            (
                "show_desktop_icons",
                "桌面图标",
                "在 Luma 桌面上展示文件和文件夹",
                s.show_desktop_icons,
            ),
            (
                "merge_brightness",
                "合并亮度控制",
                "在控制中心用一条滑块调整多台显示器",
                s.merge_brightness,
            ),
            (
                "clock_show_seconds",
                "时钟显示秒数",
                "",
                s.clock_show_seconds,
            ),
            (
                "clock_show_date",
                "时钟显示日期",
                "显示在时间下方",
                s.clock_show_date,
            ),
            (
                "clock_show_year",
                "日期显示年份",
                "关闭后只显示月和日",
                s.clock_show_year,
            ),
            (
                "clock_show_weekday",
                "日期显示星期",
                "在日期旁附带星期（如 周五）",
                s.clock_show_weekday,
            ),
            (
                "show_notification_center",
                "显示通知中心",
                "在状态栏固定位置显示通知中心入口（不可拖拽，控制中心常驻不可关闭）",
                s.show_notification_center,
            ),
        ],
    );
    toggles(
        4,
        Area::Files,
        &[
            (
                "show_hidden",
                "显示隐藏文件",
                "显示隐藏属性文件和文件夹",
                f.show_hidden,
            ),
            (
                "show_system",
                "显示受保护的系统文件",
                "显示系统关键文件",
                f.show_system,
            ),
            (
                "show_extensions",
                "显示文件扩展名",
                "显示 .exe、.zip 等后缀",
                f.show_extensions,
            ),
            (
                "show_checkboxes",
                "项目复选框",
                "勾选多个项目",
                f.show_checkboxes,
            ),
            (
                "show_nav_pane",
                "左侧导航栏",
                "显示快速访问和驱动器",
                f.show_nav_pane,
            ),
            (
                "recursive_folder_sizes",
                "递归计算文件夹大小",
                "仅计算可见目录。关闭时只显示索引估算值，适合低性能电脑",
                f.recursive_folder_sizes,
            ),
            (
                "compact_rows",
                "紧凑列表",
                "缩小文件列表的行间距",
                f.compact_rows,
            ),
            (
                "restore_tabs_on_startup",
                "启动时恢复标签页",
                "直接启动文件管理器时恢复上次的标签和分屏",
                f.restore_tabs_on_startup,
            ),
            (
                "preview_open",
                "右侧预览窗格",
                "查看图片、文本或代码",
                f.show_preview_pane,
            ),
        ],
    );
    toggles(
        5,
        Area::Shell,
        &[
            (
                "enable_alt_space_hotkey",
                "Alt+Space 打开启动器",
                "下次启动 Shell 时尝试注册，可能与其他快捷键冲突",
                s.enable_alt_space_hotkey,
            ),
            (
                "enable_input_log",
                "Shell 诊断日志",
                "记录卡顿、输入钩子和看门狗事件，下次启动 Shell 生效",
                s.enable_input_log,
            ),
            (
                "snap_zones",
                "Shift 拖动分屏",
                "按住 Shift 拖动窗口，松开鼠标可左右平分。靠近顶边或底边可四分屏",
                s.snap_zones,
            ),
            (
                "hot_corners",
                "屏幕四角热区",
                "停留 600 毫秒。左上启动器、右上控制中心、左下通知、右下时钟。避开拼接边",
                s.hot_corners,
            ),
            (
                "takeover_win_i",
                "Win+I 设置快捷键",
                "按 Win+I 打开 Luma 设置",
                s.takeover_win_i,
            ),
        ],
    );
    toggles(
        5,
        Area::Menu,
        &[
            (
                "load_shell_extensions",
                "第三方右键菜单",
                "载入应用提供的 Shell 扩展",
                f.ctx_third_party,
            ),
            (
                "show_open_with",
                "打开方式",
                "右键单个文件时显示选择应用的入口",
                f.ctx_open_with,
            ),
            (
                "show_new_tab",
                "在新标签页打开",
                "为文件夹提供新标签页入口",
                f.ctx_new_tab,
            ),
            (
                "show_copy_path",
                "复制完整路径",
                "提供文件和文件夹路径复制操作",
                f.ctx_copy_path,
            ),
            ("show_zip", "压缩快捷项", "显示 ZIP 压缩选项", f.ctx_zip),
            ("show_sendto", "发送到", "显示发送到子菜单", f.ctx_sendto),
            (
                "show_tags_row",
                "彩色标签行",
                "在右键菜单顶部显示颜色标签",
                f.ctx_tags_row,
            ),
        ],
    );
    use crate::workspace::Command as Layout;
    for (title, detail, label, command) in [
        ("保存工作区", "记录当前桌面普通窗口的位置和大小，覆盖上次快照", "保存", Layout::Save),
        ("预检工作区", "查看仍在运行的窗口数量和缺失的屏幕", "检查", Layout::Preview),
        ("恢复工作区", "只移动匹配的窗口，屏幕断开时放在当前屏幕", "恢复", Layout::Restore),
        ("撤销工作区排布", "回到上次恢复前的位置，跳过已关闭窗口", "撤销", Layout::Undo),
    ] {
        rows.push(Row::new(5, title, detail, Widget::Button(label, Action::Workspace(command))).at(Page::ShellTools));
    }
    let after_switch = rows.iter().position(|row| matches!(row.action_ref(),
        Some(Action::Set(Area::Menu, "load_shell_extensions", _)))).map_or(rows.len(), |i| i + 1);
    rows.insert(after_switch, f.menu_layout.mode_row());
    rows.push(Row::new(5, "Shell 扩展项",
        if f.ctx_third_party { "按位置单独显示。打开相应右键菜单后按 F5 更新列表" }
        else { "总开关已关闭。单项偏好会保留，重新开启后生效" },
        Widget::Button("刷新列表", Action::Refresh)).at(Page::Menu));
    f.menu_layout.add_options(&mut rows, &f.menu_options);
    for a in &data.startups {
        let w = if a.is_hkcu {
            Widget::Button(
                "移除自启",
                Action::Remove(a.name.clone(), a.command.clone()),
            )
        } else {
            Widget::Info
        };
        rows.push(
            Row::new(
                2,
                &a.name,
                if a.is_hkcu {
                    "登录启动项 · 当前用户"
                } else {
                    "登录启动项 · 所有用户，只读"
                },
                w,
            )
            .at(Page::Startup),
        );
    }
    let colors_page = Page::Personalize(PersonalPage::Colors);
    rows.push(Row::new(3, "Luma 主题色", "调整窗口、侧栏和卡片的底色", Widget::Choices(
        luma_ui::theme::surface_index(),
        luma_ui::theme::SURFACES.iter().enumerate()
            .map(|(i, &label)| (label, Action::Surface(Some(i)))).collect(),
    )).at(colors_page.clone()));
    rows.push(Row::new(3, "Luma 强调色", "调色板 · 自定义颜色 · HEX · RGB", Widget::Button(
        "选择颜色", Action::PickAccent
    )).at(colors_page.clone()));
    rows.push(Row::new(3, "恢复默认配色", "还原底色和强调色，保留深浅模式", Widget::Button(
        "恢复默认", Action::Surface(None)
    )).at(colors_page));
    rows.extend(appearance_rows(&data.appearance));
    for a in data
        .installed
        .iter()
        .filter(|a| data.include_components || !a.system_component)
    {
        let mut row = Row::new(
            2,
            &a.name,
            format!("已安装 · {}", data.app_sort.detail(a)),
            Widget::Link(LumaIcon::ViewGrid, Action::Visit(Page::app(a))),
        );
        row.index.push_str(" 卸载");
        rows.push(row.at(Page::app(a)));
    }
    for c in data.personal.iter().chain(&data.windows) {
        rows.push(Row::control(Page::control(c).tab(), c));
    }
    let mut n = [0u32; LAST_CATEGORY + 1];
    for row in &mut rows {
        row.id = 1000 + row.tab as u32 * 10_000_000 + n[row.tab] * 8;
        n[row.tab] += 1
    }
    rows
}

fn read(tab: usize, displays: bool) -> Result<Data, String> {
    let mut d = Data::default();
    match tab {
        0 => {
            d.plans = native::plans()?;
            if let Some(plan) = d.plans.iter().find(|p| p.active) {
                d.power = native::timeout_controls(plan.id)
            }
        }
        1 => d.media = media::read(displays),
        3 => d.level_names = media::level_names(),
        2 => {
            d.startups = sys_backend::list_startup_apps();
            d.installed = sys_backend::list_installed_apps();
        }
        ACCOUNT => {
            d.personal = personal::read();
            d.appearance = appearance_snapshot();
        }
        UPDATE => d.windows = windows_pages::read(),
        6 => d.inputs = native::input_controls(),
        bluetooth::LANE => d.bt = Some(bluetooth::read()),
        7 if displays => d.details = device::details(),
        7 => {
            d.proxy = Some(sys_backend::read_system_proxy());
            d.devices = device::read_radios();
        }
        _ => {}
    }
    Ok(d)
}
fn endpoint(id: &str) -> bool {
    ["audio/out/device/", "audio/in/device/"].iter()
        .any(|prefix| id.strip_prefix(prefix).is_some_and(|key| !key.is_empty()))
}

fn audio_level(id: &str) -> bool {
    ["audio/out/level/", "audio/in/level/", "mixer/level/"]
        .iter()
        .any(|prefix| id.starts_with(prefix))
}
fn stream_levels(
    first: i32,
    rx: std::sync::mpsc::Receiver<i32>,
    mut apply: impl FnMut(i32) -> Result<i32, String>,
) -> Result<String, String> {
    let mut next = first;
    loop {
        let actual = apply(next)?;
        std::thread::sleep(std::time::Duration::from_millis(32));
        match rx.recv() {
            Ok(v) => next = rx.try_iter().last().unwrap_or(v),
            Err(_) if actual == next => return Ok(String::new()),
            Err(_) => return Err(format!("设备实际返回 {actual}，请求值为 {next}")),
        }
    }
}
fn write(action: Action) -> Result<String, String> {
    match action {
        Action::Workspace(command) => return crate::workspace::run(command),
        Action::Bluetooth(event) => return bluetooth::write(event),
        Action::Change(id,v,_) if id==bluetooth::RADIO => {
            bluetooth::radio(v!=0)?;
        }
        Action::Change(id, v, plan) => {
            let actual = if id.starts_with("appearance/") {
                appearance_write(&id, v)
            } else if id.starts_with("personal/") {
                personal::write(&id, v)
            } else if id.starts_with("sys/") {
                windows_pages::write(&id, v)
            } else if id.starts_with("input/") {
                native::input_write(&id, v)
            } else if id.starts_with("power/") {
                native::timeout_write(&id, plan.ok_or("找不到活动电源计划")?, v)
            } else if id.starts_with("device/") {
                device::write(&id, v)
            } else {
                media::write(&id, v)
            }?;
            if !endpoint(&id) && actual != v {
                return Err(format!("设备实际返回 {actual}，请求值为 {v}"));
            }
        }
        Action::Activate(id) => native::activate(id)?,
        Action::Proxy(enabled) => {
            let current = sys_backend::read_system_proxy()?;
            if enabled && current.server.trim().is_empty() {
                return Err("缺少代理地址".into());
            }
            sys_backend::set_system_proxy_enabled(enabled)?;
        }
        Action::Remove(name, command) => {
            let exists = |a: &sys_backend::StartupAppEntry| {
                a.is_hkcu && a.name == name && a.command == command
            };
            if !sys_backend::list_startup_apps().iter().any(exists) {
                return Err("启动项已变化，请重新选择".into());
            }
            if !sys_backend::remove_hkcu_startup_app(&name)
                || sys_backend::list_startup_apps().iter().any(exists)
            {
                return Err("启动项移除失败，请检查权限".into());
            }
            return Ok("已移除当前用户的登录启动项".into());
        }
        Action::Uninstall(name, cmd) => {
            if !sys_backend::list_installed_apps()
                .iter()
                .any(|app| app.name == name && app.uninstall_cmd == cmd && !app.system_component)
            {
                return Err("安装信息已变化，请刷新后重新选择".into());
            }
            sys_backend::launch_uninstall(&cmd)?;
            return Ok("已启动卸载程序，完成后按 F5 刷新".into());
        }
        _ => return Err("无效操作".into()),
    }
    Ok(String::new())
}
fn set_menu_item(menu: &mut Value, item: &shell_protocol::menu_policy::MenuOption, on: bool) {
    let mut ids = menu["disabled_shell_ext_ids"].as_array().cloned().unwrap_or_default();
    ids.retain(|id| !id.as_str().is_some_and(|s| item.matches(s)));
    if !on { ids.push(json!(item.id())); }
    menu["disabled_shell_ext_ids"] = Value::Array(ids);
}

const TRAY_SWITCHES: &[(&str, &str, &str, &str)] = &[
    ("tray_show_touch_keyboard", "touch_kb", "触摸键盘", "托盘中的触摸键盘入口"),
    ("tray_show_pen", "pen", "笔菜单", "托盘中的手写笔和 Windows Ink 入口"),
    ("tray_show_ime", "ime", "输入法指示器", "在托盘显示当前输入法"),
    ("tray_show_network", "network", "网络图标", "在托盘显示当前网络连接"),
    ("tray_show_bluetooth", "bluetooth", "蓝牙图标", "在托盘显示蓝牙状态"),
    ("tray_show_volume", "volume", "音量图标", "在托盘显示音量和静音状态"),
    ("tray_show_usb", "usb", "安全删除硬件", "连接可移除设备时显示托盘入口"),
    ("tray_show_monitor", "monitor", "实时监控入口", "保留性能面板入口，数字显示可在实时监控中调整"),
];

pub(super) fn tray_module(key: &str) -> Option<&'static str> {
    TRAY_SWITCHES.iter().find(|t| t.0 == key).map(|t| t.1)
}

// 在最新配置上切换指定模块，并保留其他托盘项的自定义顺序。
fn update_module(m: &mut serde_json::Map<String, Value>, id: &str, on: bool) {
    let defaults = shell_protocol::default_topbar_modules();
    let mut modules: Vec<String> = match m.get("topbar_modules") {
        None => defaults.clone(),
        Some(v) => match serde_json::from_value(v.clone()) { Ok(modules) => modules, Err(_) => return },
    };
    let signature = format!("@luma-layout:{}", modules.join(","));
    if on {
        if !modules.iter().any(|name| name == id) {
            let at = defaults.iter().position(|v| v == id).and_then(|i| defaults[i + 1..].iter()
                .find_map(|next| modules.iter().position(|entry| entry == next))).unwrap_or(modules.len());
            modules.insert(at, id.to_owned());
        }
    } else {
        modules.retain(|name| name != id);
    }
    if let Some(order) = m.get_mut("exposed_tray_apps").and_then(Value::as_array_mut) {
        if order.first().and_then(Value::as_str) == Some(signature.as_str()) {
            order[0] = json!(format!("@luma-layout:{}", modules.join(",")));
        }
        if on {
            let folded = format!("@luma-fold:@luma-module:{id}");
            for entry in order {
                if entry.as_str() == Some(folded.as_str()) {
                    *entry = json!(format!("@luma-module:{id}"));
                }
            }
        }
    }
    m.insert("topbar_modules".into(), json!(modules));
}

fn update_shell_setting(m: &mut serde_json::Map<String, Value>, key: &str, value: Value) {
    if let Some(id) = tray_module(key) {
        if let Some(on) = value.as_bool() { update_module(m, id, on); }
        return;
    }
    if key.starts_with("monitor_") && value == true {
        update_module(m, "monitor", true);
        m.insert("monitor_on_topbar".into(), json!(true));
        if key == "monitor_on_topbar" && ["monitor_show_cpu", "monitor_show_ram", "monitor_show_net"]
            .iter().all(|k| m.get(*k).and_then(Value::as_bool) == Some(false)) {
            m.insert("monitor_show_cpu".into(), json!(true));
        }
    }
    m.insert(key.into(), value);
}

fn store(area: Area, key: &str, value: Value) -> std::io::Result<()> {
    match area {
        Area::Shell => sys_backend::mutate_shell_config(|m| update_shell_setting(m, key, value)),
        Area::Files => sys_backend::mutate_files_config(|m| {
            m.insert(key.into(), value);
        }),
        Area::Menu if key == "extension_layout" && value == "custom" => sys_backend::try_mutate_files_config(|m| {
            let menu = m.entry("context_menu").or_insert_with(|| json!({}));
            let options = load_menu_options(Some(menu));
            menu_layout::seed_order(menu, &options)?;
            menu[key] = value;
            Ok(())
        }),
        Area::Menu => sys_backend::mutate_files_config(|m| {
            m.entry("context_menu").or_insert_with(|| json!({}))[key] = value;
        }),
    }
}
fn device_selection(count: usize, cols: usize, selected: Option<usize>, key: u16) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let cols = cols.max(1);
    let Some(current) = selected.filter(|&i| i < count) else {
        return Some(if matches!(key, 0x25 | 0x26) { last } else { 0 });
    };
    Some(match key {
        0x25 if current % cols > 0 => current - 1,
        0x27 if current % cols + 1 < cols => (current + 1).min(last),
        0x26 if current >= cols => current - cols,
        0x28 if current / cols < last / cols => (current + cols).min(last),
        _ => current,
    })
}

fn search_owns_key(focused: bool, query: &str, key: u16) -> bool {
    focused && query.trim().is_empty() && matches!(key, 0x0d | 0x26 | 0x28 | 0x21 | 0x22)
}
fn can_adjust(focused: bool, query: &str) -> bool {
    !focused && query.trim().is_empty()
}
const CONFIG_LANE: usize = usize::MAX;
const JOB_TIMEOUT_SECS: u64 = 20;

fn pending_action_key(action: &Action) -> Option<String> {
    match action {
        Action::Set(area, key, _) => Some(format!("{area:?}/{key}")),
        Action::SetMenuItem(item, _) => Some(format!("extension/{}", item.id())),
        Action::Arrange(edit) => Some(format!("arrange/{}", edit.id)),
        Action::ReloadFiles => Some("reload-files".into()),
        Action::Bluetooth(bluetooth::Event::Save(id,_)|bluetooth::Event::Link(id,_)|bluetooth::Event::Remove(id)) => Some(format!("bt/{id}")),
        Action::Change(id, role, _) if endpoint(id) =>
            Some(format!("{}/role/{role}", id.split_once("/device/")?.0)),
        Action::Change(id, ..) => Some(id.clone()),
        Action::Activate(_) => Some("__activate__".into()),
        Action::Proxy(_) => Some("__proxy__".into()),
        _ => None,
    }
}
fn requested_toggle(action: &Action) -> Option<bool> {
    match action {
        Action::Change(id, n @ (0 | 1), _) if !endpoint(id) => Some(*n == 1),
        Action::Set(_, _, v) => v.as_bool(),
        Action::SetMenuItem(_, on) | Action::Proxy(on) => Some(*on),
        _ => None,
    }
}

fn toggle_in_flight(jobs: &[Job], queue: &crate::pending_queue::PendingActionQueue<Action>,
    action: &Action) -> Option<(bool, std::time::Instant)> {
    if !jobs.iter().any(|j| j.write && !j.timed_out) && queue.is_empty() { return None; }
    let target = |a: &Action| match (action, a) {
        (Action::Change(id, ..), Action::Change(other, ..)) => id == other,
        (Action::Set(area, key, _), Action::Set(other_area, other_key, _)) =>
            area == other_area && key == other_key,
        (Action::SetMenuItem(item, _), Action::SetMenuItem(other, _)) => item == other || item.id() == other.id(),
        (Action::Proxy(_), Action::Proxy(_)) => true,
        _ => false,
    };
    let waiting = queue.values().find(|a| target(a));
    let job = jobs.iter().find(|j| !j.timed_out && (j.action.as_ref().is_some_and(target)
        || waiting.is_some() && j.tab == action_tab(action)
            && j.displays == matches!(action, Action::Change(id, ..) if id.starts_with("display/"))))?;
    Some((requested_toggle(waiting.or(job.action.as_ref())?)?, job.start))
}

fn action_tab(action: &Action) -> usize {
    match action {
        Action::Set(..) | Action::SetMenuItem(..) | Action::Arrange(_) => CONFIG_LANE,
        Action::Proxy(_) => 7,
        Action::Change(id, ..) if id.starts_with("personal/") || id.starts_with("appearance/") => ACCOUNT,
        Action::Change(id, ..) if id.starts_with("sys/") => UPDATE,
        Action::Change(id, ..) if id.starts_with("input/") => 6,
        Action::Change(id, ..) if id==bluetooth::RADIO => bluetooth::LANE,
        Action::Change(id, ..) if id.starts_with("device/") => 7,
        Action::Change(id, ..) if id.starts_with("power/") => 0,
        _ => 1,
    }
}

fn config_write(action: &Action) -> Result<(Data, Result<String, String>), String> {
    let (path, shell, status) = match action {
        Action::Set(area, key, value) => {
            let shell = *area == Area::Shell;
            let path = if shell { sys_backend::shell_config_path() } else { sys_backend::files_config_path() };
            let message = match *key {
                "enable_alt_space_hotkey" | "enable_input_log" => "已保存，下次启动 Shell 生效",
                "restore_tabs_on_startup" => "已保存，下次直接打开文件管理器生效",
                _ => "",
            };
            (path, shell, store(*area, key, value.clone()).map(|_| message.to_owned()))
        }
        Action::SetMenuItem(item, on) => {
            let result = sys_backend::mutate_files_config(|m| {
                set_menu_item(m.entry("context_menu").or_insert_with(|| json!({})), item, *on);
            });
            (sys_backend::files_config_path(), false, result.map(|_| "已保存，下次打开右键菜单时生效".into()))
        }
        Action::Arrange(edit) => {
            let result = sys_backend::try_mutate_files_config(|m| {
                let menu = m.entry("context_menu").or_insert_with(|| json!({}));
                let options = load_menu_options(Some(menu));
                edit.apply(menu, &options)
            });
            (sys_backend::files_config_path(), false, result.map(|_| "排列已保存，下次打开右键菜单时生效".into()))
        }
        _ => return Err("配置操作无效".into()),
    };
    let status = status.map_err(|e| format!("保存配置失败 · {e}"));
    let data = std::fs::read(&path).map_err(|_| status.as_ref().err().cloned()
        .unwrap_or_else(|| "无法确认配置是否保存，请刷新".into()))?;
    let raw: Value = serde_json::from_slice(&data).map_err(|_| "配置回读失败，请刷新".to_owned())?;
    if !raw.is_object() { return Err("配置内容无效，请检查文件格式".into()); }
    let status = status.and_then(|message| {
        if config_matches(&raw, action) { Ok(message) } else { Err("配置已变化，请重新确认".into()) }
    });
    let config = if shell {
        ConfigSnapshot::Shell(serde_json::from_value(raw).map_err(|_| "无法读取 Shell 配置".to_owned())?)
    } else {
        ConfigSnapshot::Files(files_prefs_from(&raw))
    };
    Ok((Data { config: Some(config), ..Default::default() }, status))
}

fn config_matches(raw: &Value, action: &Action) -> bool {
    match action {
        Action::Arrange(edit) => edit.matches(&raw["context_menu"]),
        Action::Set(Area::Menu, key, expected) => raw["context_menu"].get(*key) == Some(expected),
        Action::Set(Area::Shell, key, expected) if tray_module(key).is_some() =>
            raw["topbar_modules"].as_array().is_some_and(|modules| {
                let id = tray_module(key);
                Some(modules.iter().any(|v| v.as_str() == id)) == expected.as_bool()
            }),
        Action::Set(_, key, expected) => raw.get(*key) == Some(expected),
        Action::SetMenuItem(item, on) =>
            raw["context_menu"]["disabled_shell_ext_ids"].as_array().is_some_and(|disabled|
                *on != disabled.iter().any(|id| id.as_str().is_some_and(|v| item.matches(v)))),
        _ => false,
    }
}

fn verify_readback(data: &Data, action: &Action) -> Result<(), String> {
    let confirmed = match action {
        Action::Proxy(on) => data.proxy.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|p| p.enabled == *on)),
        Action::Change(id, expected, _) if id==bluetooth::RADIO =>
            data.bt.as_ref().and_then(|b|b.snapshot.enabled)==Some(*expected!=0),
        Action::Bluetooth(e) => bluetooth::verify(data,e),
        Action::Change(id, expected, _) if endpoint(id) || id.starts_with("device/")
            || requested_toggle(action).is_some() && !audio_level(id) && !id.starts_with("display/") => {
            let observed = [&data.devices, &data.media, &data.inputs, &data.windows, &data.personal,
                &data.appearance, &data.power].into_iter().flatten().find(|c| c.id == *id)
                .ok_or_else(|| "设置已变化，无法确认结果，请刷新".to_owned())?;
            let actual = observed.value.clone()?;
            if endpoint(id) {
                matches!(expected, 1 | 2) && (0..=3).contains(&actual) && actual & expected != 0
            } else {
                actual == *expected
            }
        }
        _ => true,
    };
    if confirmed { Ok(()) } else { Err("系统回读状态与请求不一致，请检查设备或策略".into()) }
}

impl AppState {
    pub(super) fn pending_toggle(&self, action: &Action) -> Option<(bool, f32)> {
        let (on, start) = self.takeover.pending_toggle(action)
            .or_else(|| toggle_in_flight(&self.jobs, &self.pending_changes, action))?;
        let phase = if luma_ui::effective_motion_level() == 0 {
            0.
        } else {
            (start.elapsed().as_secs_f32() / 0.9).fract()
        };
        Some((on, phase))
    }

    pub(super) fn pending_visible(&self) -> bool {
        if luma_ui::effective_motion_level() == 0 { return false; }
        if self.wireless.is_scanning() && matches!(self.page, Page::Wifi | Page::SavedWifi) {
            return true;
        }
        if self.page.is_takeover() && self.takeover.writing() { return true; }
        if self.pending_changes.is_empty() && !self.jobs.iter().any(|j| j.write && !j.timed_out) {
            return false;
        }
        let layout = self.panel_layout();
        if layout.kind == luma_ui::control_panel::PanelKind::About { return false; }
        layout.visible(self.scroll.offset()).any(|n| {
            let row = self.visible.get(n).and_then(|&i| self.rows.get(i));
            matches!(row.map(|r| &r.widget), Some(Widget::Toggle(_, action)|Widget::BluetoothMaster(_,action))
                if self.pending_toggle(action).is_some())
        })
    }

    fn record_issue(&mut self, action: Option<&Action>, message: &str) {
        if let Some(key) = action.and_then(pending_action_key) {
            self.toggle_errors.insert(key, message.to_owned());
        }
    }

    pub(super) fn rebuild(&mut self) {
        let prev = self.selected.and_then(|n| self.visible.get(n)).map(|&i| {
            let row = &self.rows[i];
            (row.page.clone(), row.title.clone(), row.key())
        });
        self.rows = catalog(&self.data, &self.shell_cfg, &self.files_prefs);
        if !self.toggle_errors.is_empty() {
            for row in &mut self.rows {
                if let Widget::Toggle(_, action) = &row.widget
                    && let Some(key) = pending_action_key(action)
                    && let Some(detail) = self.toggle_errors.get(&key)
                {
                    row.detail = detail.clone();
                }
            }
        }
        self.catalog_len = self.rows.len();
        self.filter_rows();
        if let Some((page, title, key)) = prev {
            self.selected = self.visible.iter().position(|&i| {
                let row = &self.rows[i];
                row.page == page && row.title == title && row.key() == key
            });
        }
    }
    pub(super) fn report(&mut self, status: Result<String, String>) {
        self.failed = status.is_err();
        unsafe {
            let _ = SetTimer(
                Some(self.hwnd),
                ID_STATUS_TIMER,
                if self.failed { 11000 } else { 4500 },
                None,
            );
        }
        self.status_toast = status.unwrap_or_else(|e| {
            eprintln!("luma-settings: {e}");
            e
        });
    }
    pub(super) fn refresh_after_system_page(&mut self) {
        let requested = std::mem::take(&mut self.refresh_on_return);
        if requested && self.page.live_source().is_none() {
            match self.page {
                Page::Display(..) | Page::Displays => self.queue_job(1, None, true),
                Page::Storage
                | Page::Disk(_)
                | Page::Adapter(_)
                | Page::Connections
                | Page::About => self.queue_job(7, None, true),
                Page::Sleep | Page::Plans | Page::Category(0) => self.start_job(0, None),
                Page::UpdateHistory
                | Page::UpdateStatus
                | Page::Permissions
                | Page::Multitasking
                | Page::Clipboard => self.start_job(UPDATE, None),
                Page::GameMode | Page::Captures | Page::Language | Page::Clock | Page::Profile => {
                    self.start_job(ACCOUNT, None)
                }
                Page::Installed | Page::Startup | Page::Category(2) => self.start_job(2, None),
                Page::Proxy => self.start_job(7, None),
                _ => {}
            }
        }
        if matches!(
            self.page,
            Page::Personalize(_)
                | Page::Category(3)
                | Page::Pointer
                | Page::Keyboard
                | Page::Effects
                | Page::AccessibleInput
        ) {
            self.start_job(ACCOUNT, None);
            self.start_job(6, None);
        }
    }
    pub(super) fn schedule_live(&mut self) {
        if matches!(self.page,Page::Category(6)|Page::Bluetooth) { self.start_job(bluetooth::LANE,None); }
        if self.page == Page::Printers { self.refresh_printers(); }
        if matches!(self.page, Page::Wifi | Page::SavedWifi) {
            self.wifi_snapshot();
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), ID_LIVE_TIMER);
        }
        if let Some((_, interval)) = self.page.live_source() {
            self.live_refresh();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), ID_LIVE_TIMER, interval, None);
            }
        }
    }
    pub(super) fn live_refresh(&mut self) {
        if let Some((tab, _)) = self.page.live_source()
            && self.confirm.is_none() && !self.bluetooth.dialog.open && !self.search_menu.open
            && self.search.text.is_empty()
            && self.pressed_id.is_none()
            && self.dragging.is_none()
            && self.scrollbar.is_none()
            && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                == self.hwnd
        {
            if matches!(self.page, Page::Wifi | Page::SavedWifi) {
                self.wifi_snapshot();
            }
            if matches!(self.page,Page::PrintQueue(_)) { self.request_queue(None); return; }
            if self.page.is_takeover() {
                self.refresh_takeover();
            } else {
                self.queue_job(tab, None, false);
            }
        }
    }
    pub(super) fn refresh_system_data(&mut self) {
        self.rebuild();
        self.queue_job(3, None, false);
        self.queue_job(1, None, false);
        self.queue_job(1, None, true);
        self.queue_job(7, None, true);
        if matches!(self.page,Page::Category(6)|Page::Bluetooth) { self.start_job(bluetooth::LANE,None); }
        for tab in [0, 6, 7, 2, ACCOUNT, UPDATE] {
            self.start_job(tab, None);
        }
    }
    pub(super) fn request_files_reload(&mut self) {
        self.queue_job(CONFIG_LANE, Some(Action::ReloadFiles), false);
    }
    pub(super) fn start_job(&mut self, tab: usize, action: Option<Action>) {
        let displays =
            matches!(&action, Some(Action::Change(id, ..)) if id.starts_with("display/"));
        self.queue_job(tab, action, displays);
    }
    fn queue_job(&mut self, tab: usize, action: Option<Action>, displays: bool) {
        if self.jobs.iter().any(|j| j.tab == tab && j.displays == displays && j.timed_out) {
            if action.is_some() { self.report(Err("上次写入尚未返回，请稍后重试".into())); }
            return;
        }
        if matches!(action, Some(Action::Change(..))) && matches!(tab, 1 | 7) && !displays
            && self.pending_changes.is_empty() {
            self.jobs
                .retain(|job| job.write || job.tab != tab || job.displays);
        }
        if self
            .jobs
            .iter()
            .any(|j| j.tab == tab && j.displays == displays)
        {
            if let Some(act) = action {
                if let Some(key) = pending_action_key(&act) {
                    self.pending_changes.enqueue(tab, displays, key, act);
                    self.ensure_anim_timer();
                } else {
                    self.report(Err("该页正在更新，请稍后再试".into()));
                }
            }
            return;
        }
        let writing = action.is_some() && !matches!(&action, Some(Action::ReloadFiles));
        let stream = if let Some(Action::Change(id, v, _)) = &action
            && self.dragging.as_ref().is_some_and(|(key, ..)| key == id)
            && audio_level(id)
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.audio_stream = Some((tx, *v));
            Some((id.clone(), *v, rx))
        } else {
            None
        };
        let mut media_update = if tab == 1
            && stream.is_none()
            && let Some(Action::Change(id, v, _)) = &action
            && (displays || audio_level(id))
        {
            let mut list = if displays {
                self.data.displays.clone()
            } else {
                self.data.media.clone()
            };
            if let Some(c) = list.iter_mut().find(|c| &c.id == id) {
                c.value = Ok(*v);
                Some(list)
            } else {
                None
            }
        } else {
            None
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let raw = self.hwnd.0 as isize;
        let pending = action.clone();
        match std::thread::Builder::new()
            .name(format!("luma-settings-{tab}"))
            .spawn(move || {
                let reply = if matches!(&action, Some(Action::ReloadFiles)) {
                    Ok((Data { config: Some(ConfigSnapshot::Files(load_files_prefs())), ..Default::default() },
                        Ok(String::new())))
                } else if let Some(request @ (Action::Set(..) | Action::SetMenuItem(..) | Action::Arrange(_))) = &action {
                    config_write(request)
                } else {
                    let result = if let Some((id, first, rx)) = stream {
                        stream_levels(first, rx, |v| media::write(&id, v))
                    } else {
                        action.clone().map_or_else(|| Ok(String::new()), write)
                    };
                    let snapshot = if result.is_ok() && let Some(media) = media_update.take() {
                        Ok(Data { media, ..Default::default() })
                    } else {
                        read(tab, displays)
                    };
                    match snapshot {
                        Ok(d) => {
                            let status = result.and_then(|message| {
                                if let Some(request) = &action { verify_readback(&d, request)?; }
                                Ok(message)
                            });
                            Ok((d, status))
                        }
                        Err(e) => Err(result.err().unwrap_or(e)),
                    }
                };
                if tx.send(reply).is_ok() {
                    let _ = unsafe {
                        PostMessageW(
                            Some(HWND(raw as *mut _)),
                            SYSTEM_DATA_READY,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                }
            }) {
            Ok(_) => {
                self.jobs.push(Job {
                    displays,
                    tab,
                    start: std::time::Instant::now(),
                    write: writing,
                    action: pending,
                    timed_out: false,
                    rx,
                });
                if writing {
                    if !self.failed { self.status_toast.clear(); }
                    self.ensure_anim_timer();
                }
                unsafe {
                    let _ = SetTimer(Some(self.hwnd), ID_DATA_TIMER, 300, None);
                }
            }
            Err(e) => {
                if tab == 1 && !displays { self.audio_stream = None; }
                let discarded = self.pending_changes.discard_lane(tab, displays);
                self.report(Err(format!("后台任务启动失败，已取消 {discarded} 项排队操作 · {e}")))
            }
        }
    }
    pub(super) fn receive_system_data(&mut self) {
        if self.pressed_id.is_some() || self.dragging.is_some() || self.scrollbar.is_some() {
            if !self.jobs.is_empty() {
                unsafe { let _ = SetTimer(Some(self.hwnd), ID_DATA_TIMER, 300, None); }
            }
            return;
        }
        let mut changed = false;
        let mut finished_lanes = Vec::new();
        for i in (0..self.jobs.len()).rev() {
            let job = &self.jobs[i];
            let result = job.rx.try_recv();
            let tab = job.tab;
            let displays = job.displays;
            let writing = job.write;
            let label = if tab == CONFIG_LANE { "配置" } else if tab==bluetooth::LANE {"蓝牙"} else { tab_title(tab) };
            if matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
                if job.timed_out || job.start.elapsed().as_secs() < JOB_TIMEOUT_SECS { continue; }
                if writing {
                    // 保留失去响应的写线程，避免迟到的操作覆盖新请求。
                    self.jobs[i].timed_out = true;
                    let dropped = self.pending_changes.discard_lane(tab, displays);
                    let extra = if dropped > 0 { format!("，已取消 {dropped} 项排队操作") } else { String::new() };
                    let message = format!("{label}写入超时，结果未确认{extra}");
                    let action = self.jobs[i].action.clone();
                    self.record_issue(action.as_ref(), &message);
                    self.report(Err(message));
                    changed = true;
                    continue;
                }
            }
            let done = self.jobs.swap_remove(i);
            finished_lanes.push((tab, displays));
            let reply = result.unwrap_or_else(|_| Err(format!("{label}响应超时或处理失败，请刷新")));
            let (d, result) = match reply {
                Ok(reply) => reply,
                Err(e) => {
                    changed = true;
                    self.record_issue(done.action.as_ref(), &e);
                    self.report(Err(e));
                    continue;
                }
            };
            if !writing
                && !displays
                && matches!(&result,Ok(v) if v.is_empty())
                && ((tab == 1 && self.data.media == d.media)
                    || (tab == bluetooth::LANE && self.data.bt == d.bt)
                    || (tab == 7 && self.data.devices == d.devices && self.data.proxy == d.proxy))
            {
                continue;
            }
            changed = true;
            match tab {
                CONFIG_LANE => match d.config {
                    Some(ConfigSnapshot::Shell(config)) => {
                        self.shell_cfg = config;
                        set_global_motion_level(motion_level_to_u8(self.shell_cfg.motion_level));
                        self.apply_motion_tokens();
                        self.apply_dwm_theme();
                    }
                    Some(ConfigSnapshot::Files(prefs)) => self.files_prefs = prefs,
                    None => {}
                },
                ACCOUNT => {
                    self.data.personal = d.personal;
                    self.data.appearance = d.appearance;
                }
                UPDATE => {
                    self.data.windows = d.windows;
                    windows_pages::updates::merge_check(&mut self.data.windows);
                }
                0 => {
                    self.data.power = d.power;
                    self.data.plans = d.plans;
                }
                1 if displays => self.data.displays = d.media,
                1 => self.data.media = d.media,
                        3 => self.data.level_names = d.level_names,
                2 => {
                    self.popup.panel.close();
                    self.data.installed = d.installed;
                    self.data.app_sort.apply(&mut self.data.installed);
                    self.app_icons.reset(&self.data.installed);
                    self.data.startups = d.startups;
                }
                6 => self.data.inputs = d.inputs,
                bluetooth::LANE => self.data.bt = d.bt,
                7 if displays => self.data.details = d.details,
                7 => {
                    self.data.devices = d.devices;
                    self.data.proxy = d.proxy;
                }
                _ => {}
            }
            if writing && tab == 7 && matches!(self.page, Page::Wifi | Page::SavedWifi) {
                self.clear_wireless_input();
                self.wifi_snapshot();
            }
            if let Err(e) = &result {
                self.record_issue(done.action.as_ref(), e);
            } else if let Some(key) = done.action.as_ref().and_then(pending_action_key) {
                self.toggle_errors.remove(&key);
            }
            if result.is_err() || !done.timed_out && !self.failed && matches!(&result, Ok(v) if !v.is_empty()) {
                self.report(result)
            }
        }
        for (tab, displays) in finished_lanes {
            if let Some(next_action) = self.pending_changes.pop_next(tab, displays) {
                changed = true;
                self.queue_job(tab, Some(next_action), displays);
            }
        }
        if self.jobs.iter().all(|job| job.timed_out) {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), ID_DATA_TIMER);
            }
        }
        if changed {
            self.pressed_id = None;
            self.hover_deck.set_pressed(None);
            self.rebuild();
            self.render();
        }
    }
    pub(super) fn preview_audio(&mut self) {
        if let Some((id, _, value)) = &self.dragging
            && audio_level(id)
        {
            if let Some((sender, last)) = &mut self.audio_stream {
                if value != last {
                    let _ = sender.send(*value);
                    *last = *value;
                }
            } else if !self
                .jobs
                .iter()
                .any(|j| j.tab == 1 && !j.displays && j.write)
                && let Some(action) = self.slider_action(id, *value)
            {
                self.start_job(1, Some(action));
            }
        }
    }
    pub(super) fn slider_action(&self, id: &str, value: i32) -> Option<Action> {
        let plan = self.data.plans.iter().find(|p| p.active).map(|p| p.id);
        self.rows.iter().find_map(|r| match &r.widget {
            Widget::Range(c) if c.id == id && c.value.as_ref() != Ok(&value) => {
                Some(Action::Change(id.to_string(), value, plan))
            }
            _ => None,
        })
    }
    pub(super) fn update_progress(&mut self) {
        let busy = windows_pages::updates::merge_check(&mut self.data.windows);
        if !busy {
            unsafe { let _ = KillTimer(Some(self.hwnd), ID_UPDATE_TIMER); }
        }
        if !busy || self.page == Page::UpdateStatus || !self.search.text.is_empty() {
            self.rebuild();
            self.render();
        }
    }

    pub(super) fn execute_action(&mut self, action: Action) {
        if let Action::Choose(id,current,options)=action {
            let Some(anchor)=self.hits.iter().find(|h|h.id==id).map(|h|h.rect.translate(0.,TITLE_BAR_H)) else{return};
            let items=options.iter().enumerate().map(|(i,(label,_))|{
                let mut item=luma_ui::LumaMenuItem::action_owned(format!("choice:{i}"),*label,"");
                item.checked=i==current;
                item
            }).collect();
            self.choice_actions=options.into_iter().map(|(_,act)|act).collect();
            self.scroll.jump_to(self.scroll.offset());
            self.search_menu.show_dropdown(id,anchor,RectF::new(0.,TITLE_BAR_H,self.width_dip,self.height_dip-TITLE_BAR_H),items);
            self.ensure_anim_timer();
            self.render();
            return;
        }
        if matches!(&action, Action::Change(id, ..) if id == windows_pages::updates::CHECK) {
            if unsafe { SetTimer(Some(self.hwnd), ID_UPDATE_TIMER, 1000, None) } == 0 {
                self.report(Err("无法跟踪更新检查，请重试".into()));
                return;
            }
            if let Err(e) = windows_pages::updates::trigger_com_check() { self.report(Err(e)); }
            self.update_progress();
            return;
        }
        if !matches!(action,Action::Scroll) { self.defaults.field.set_focused(false); }
        if let Action::Defaults(event) = &action {
            if self.page != Page::Defaults || !self.search.text.trim().is_empty()
                || (event.writes() && !self.visible.iter().any(|&i| self.rows[i].action_ref()==Some(&action))) {
                self.confirm = None;
                return;
            }
        }
        if self.pending_toggle(&action).is_some()
            && self.rows.iter().any(|row| matches!(&row.widget, Widget::Toggle(_, a)|Widget::BluetoothMaster(_,a) if a == &action)) {
            return;
        }
        if !matches!(action, Action::Search | Action::Clear) {
            self.focus_search(false);
        }
        if !matches!(action, Action::Wireless(_) | Action::Scroll) {
            self.clear_wireless_input();
        }
        let desktop = matches!(&action, Action::SetDesktop(_) | Action::SetTakeover(4, _));
        if matches!(&action, Action::SetTakeover(..) | Action::SetDesktop(_) | Action::LaunchTakeover(_))
            && (self.page != (if desktop { Page::DesktopMode } else { Page::Integration }) || !self.search.text.trim().is_empty()
            || !self.visible.iter().any(|&i| self.rows[i].action_ref()==Some(&action))) {
            self.confirm = None;
            return;
        }
        if matches!(&action, Action::SetTakeover(..) | Action::SetDesktop(_)) && self.takeover.writing() {
            self.report(Err("请等待当前接管项完成回读".into()));
            self.render();
            return;
        }
        if matches!(&action, Action::Wireless(wireless::Event::Forget(..)))
            && (self.page != Page::SavedWifi || !self.search.text.is_empty()
                || !self.visible.iter().any(|&i| self.rows[i].action_ref()==Some(&action))) {
            self.confirm=None;
            return;
        }
        let confirmed = self.confirm.take().as_ref() == Some(&action);
        if !confirmed
            && matches!(
                action,
                Action::Defaults(_) | Action::SetTakeover(..) | Action::SetDesktop(_) | Action::Set(Area::Shell, ..) | Action::Uninstall(..) | Action::Remove(..) | Action::Wireless(wireless::Event::Forget(..))
            )
            && self
                .rows
                .iter()
                .any(|r| r.guarded() && r.action_ref() == Some(&action))
        {
            self.confirm = Some(action);
            self.render();
            return;
        }
        match action {
            Action::FolderOptions=>{
                let launch=std::env::current_exe().and_then(|path|
                    std::process::Command::new(path.with_file_name("luma-files.exe")).arg("--folder-options").spawn());
                if let Err(err)=launch {self.report(Err(format!("无法启动文件管理器 · {err}")));}
            }
            Action::SelectTab(idx) => self.switch_tab(idx),
            Action::Surface(index) => {
                let result = sys_backend::save_surface(index)
                    .map_err(|e| format!("配色保存失败 · {e}"))
                    .map(|_| {
                        if index.is_none() { "已恢复默认配色" } else { "已应用 Luma 底色" }.to_owned()
                    });
                self.report(result);
            }
            Action::PickAccent => {
                self.search.set_focused(false);
                self.picker=Some(luma_ui::color_picker::Picker::new(self.accent_value()));
                self.render();
            }
            Action::SortApps(order) if self.page == Page::Installed && self.data.app_sort != order => {
                self.data.app_sort = order;
                self.popup.panel.close();
                self.data.app_sort.apply(&mut self.data.installed);
                self.rebuild();
                self.scroll.jump_to(0.);
                if !self.selected.and_then(|n| self.visible.get(n)).is_some_and(|&i| app_sort::is_control(&self.rows[i])) {
                    self.selected = self.first_app_result();
                }
            }
            Action::ShowComponents => {
                self.data.include_components = !self.data.include_components;
                self.rebuild();
                self.scroll.jump_to(0.);
                self.selected = None;
            }
            Action::Visit(page) => self.follow(page),
            Action::Wireless(event) => self.wifi_event(event),
            Action::Queue(action) => self.queue_action(action),
            Action::Printer(name, 0) => self.follow(Page::PrintQueue(name)),
            Action::Printer(name, op) => self.printer_action(name, op),
            Action::Refresh if matches!(self.page,Page::PrintQueue(_)) => self.request_queue(None),
            Action::Refresh if self.page == Page::Printers => self.refresh_printers(),
            Action::Defaults(event) if !event.writes() || confirmed => self.default_action(event),
            Action::Refresh if self.page == Page::Defaults => self.refresh_defaults(),
            Action::SetDesktop(mode) if confirmed => self.set_desktop_mode(mode),
            Action::SetTakeover(index, on) if confirmed => self.set_takeover(index,on),
            Action::LaunchTakeover(index) => self.launch_takeover(index),
            Action::Refresh if self.page.is_takeover() => self.refresh_takeover(),
            Action::Terminal(name) if self.page==Page::Terminal => self.request_fonts(Some(name)),
            Action::Refresh if self.page==Page::Terminal => self.request_fonts(None),
            Action::External(index) => self.launch_system(system_launch::Request::Catalog(index)),
            Action::Refresh if matches!(self.page, Page::Wifi | Page::SavedWifi) =>
                self.wifi_event(wireless::Event::Scan),
            Action::SystemUi(target) => self.launch_system(system_launch::Request::Page(target)),
            Action::Breadcrumb(page) => self.breadcrumb(page),
            Action::Locate(idx) => self.locate(idx),
            Action::Back => self.back(),
            Action::Search => {
                self.focus_search(true);
                self.search.select_all();
            }
            Action::Clear => {
                self.clear_query();
                self.focus_search(true);
            }
            Action::Bluetooth(event) => self.bluetooth_action(event),
            Action::Workspace(_) => self.start_job(5, Some(action)),
            Action::Refresh => {
                self.selected = None;
                self.status_toast.clear();
                self.toggle_errors.clear();
                self.failed = false;
                self.reload_from_disk();
                self.refresh_system_data();
            }
            Action::Arrange(..) | Action::SetMenuItem(..) | Action::Set(..) | Action::Change(..) | Action::Proxy(_) => {
                self.start_job(action_tab(&action), Some(action));
            }
            Action::Activate(_) => self.start_job(0, Some(action)),
            Action::Uninstall(..) | Action::Remove(..) => self.start_job(2, Some(action)),
            _ => {}
        }
        self.render();
    }
    pub(super) fn focus_search(&mut self, focus: bool) {
        if focus { self.defaults.field.set_focused(false); }
        self.search.set_focused(focus);
        if focus && self.search.text.trim().is_empty() {
            self.selected = None;
            self.confirm = None;
        }
        self.high_surrogate = None;
        unsafe {
            if focus {
                let _ = SetTimer(Some(self.hwnd), ID_CARET_TIMER, 500, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), ID_CARET_TIMER);
            }
        }
    }
    fn move_device(&mut self, key: u16, ctrl: bool) -> bool {
        use luma_ui::control_panel::{PanelKind, device_panel::grid_shape};
        let layout = self.panel_layout();
        if let PanelKind::DevicesHome(on,_)=layout.kind && can_adjust(self.search.focused,&self.search.text)
            && layout.content().2>=604. && let Some(i)=self.selected && (1..=on).contains(&i) {
            let next=match key {
                0x25 if i%2==0=>i-1,
                0x27 if i%2==1 && i<on=>i+1,
                0x26=>i.saturating_sub(2),
                0x28=>(i+2).min(on+1),
                _=>return false,
            };
            if next<self.visible.len(){ self.selected=Some(next); self.show_selected(next); }
            return true;
        }
        if !matches!(layout.kind, PanelKind::Devices | PanelKind::Integration) || !can_adjust(self.search.focused, &self.search.text) {
            return false;
        }
        if matches!(key, 0x25 | 0x27) && !ctrl
            && let Some(&i) = self.selected.and_then(|n| self.visible.get(n))
            && matches!(self.rows[i].widget, Widget::Range(_)) {
            return false;
        }
        let cols = if layout.kind == PanelKind::Integration {
            luma_ui::control_panel::takeover_cards::columns(layout.content().2)
        } else { grid_shape(layout.content().2).0 };
        self.selected = device_selection(self.visible.len(), cols, self.selected, key);
        if let Some(next) = self.selected { self.show_selected(next); }
        true
    }

    fn move_selection(&mut self, down: bool) {
        if self.visible.is_empty() {
            return;
        }
        let last = self.visible.len() - 1;
        let next = match self.selected {
            None if down => 0,
            None => last,
            Some(n) if down => (n + 1).min(last),
            Some(n) => n.saturating_sub(1),
        };
        self.selected = Some(next);
        self.show_selected(next);
    }
    pub(super) fn key(
        &mut self,
        msg: u32,
        key: u16,
        ctrl: bool,
        shift: bool,
        repeat: bool,
    ) -> bool {
        if self.search_menu.dropdown_open() {
            if msg==WM_KEYDOWN {
                if let Some(id)=self.search_menu.dropdown_key(key,repeat){
                    self.handle_search_menu_action(&id);
                }
                self.ensure_anim_timer();
                self.render();
            }
            return true;
        }
        if self.default_input(msg,key,ctrl,shift,repeat) { return true; }
        if self.wifi_input(msg, key, ctrl, repeat) { return true; }
        let old = self.search.text.clone();
        if msg == WM_KEYDOWN && key == 0x1b && self.search_menu.open {
            self.search_menu.close();
            self.ensure_anim_timer();
            self.render();
            return true;
        }
        if msg == WM_KEYDOWN && key == 0x1b && self.confirm.take().is_some() {
            self.render();
            return true;
        }
        if msg == WM_KEYDOWN && key == 0x0d {
            if let Some(action) = self.confirm.clone() {
                if !repeat && !ctrl && !shift && !self.search.focused
                    && self.hits.iter().any(|hit| hit.action == action)
                    && self.visible.iter().any(|&i|self.rows[i].action_ref()==Some(&action)) {
                    self.execute_action(action);
                }
                return true;
            }
        }
        if msg == WM_KEYDOWN && key != 0x0d {
            self.confirm = None;
        }
        if msg == WM_CHAR {
            if ctrl || key < 32 || key == 127 {
                return false;
            }
            if !self.search.focused {
                self.focus_search(true);
            }
            if (0xd800..=0xdbff).contains(&key) {
                self.high_surrogate = Some(key);
                return true;
            }
            let hi = self.high_surrogate.take();
            if let Some(Ok(c)) = char::decode_utf16(hi.into_iter().chain([key])).next() {
                self.search.insert_char(c);
            }
        } else {
            match key {
                _ if search_owns_key(self.search.focused, &self.search.text, key) => {
                    self.selected = None;
                }
                0x46 | 0x4b if ctrl => {
                    self.focus_search(true);
                    self.search.select_all();
                }
                0x74 => self.execute_action(Action::Refresh),
                0x30..=0x39 if ctrl => self.switch_tab(NAV[(key - 0x30) as usize]),
                0x09 => {
                    let idx = nav_index(self.active_section());
                    self.switch_tab(NAV[(idx + if shift { NAV.len() - 1 } else { 1 }) % NAV.len()]);
                }
                0x1b => {
                    self.back();
                    return true;
                }
                0x08 if !self.search.focused && !repeat => {
                    self.back();
                    return true;
                }
                0x25..=0x28 if self.move_device(key, ctrl) => {}
                0x26 | 0x28 => self.move_selection(key == 0x28),
                0x0d if !repeat && !self.search.text.trim().is_empty() => {
                    if let Some(&idx) = self.visible.get(self.selected.or_else(|| self.first_app_result()).unwrap_or(0)) {
                        self.locate(idx);
                        return true;
                    }
                }
                0x0d if !repeat => {
                    if let Some(a) = self
                        .selected
                        .and_then(|n| self.visible.get(n))
                        .and_then(|&idx| match &self.rows[idx].widget {
                            _ if self.rows[idx].module.as_ref().is_some_and(|(_,shown,_)| !shown || ctrl) =>
                        self.rows[idx].module.as_ref().map(|(_,_,a)|a.clone()),
                    Widget::Choices(active,choices) if choices.len()>3 || self.rows[idx].module.is_some()
                        || choices.iter().any(|(label,_)|label.chars().count()>4) =>
                        Some(Action::Choose(self.rows[idx].id,*active,choices.clone())),
                    Widget::BluetoothMaster(..) if ctrl => Some(Action::SystemUi(SystemUi::AddDevice)),
                    Widget::Endpoint { communication, .. } if ctrl => Some(communication.clone()),
                            _ => self.rows[idx].action(),
                        })
                    {
                        self.execute_action(a);
                    }
                }
                0x21 | 0x22 => {
                    self.scroll.scroll_by(
                        (self.height_dip - TITLE_BAR_H - TOP - FOOT - 32.) * if key == 0x21 { -1. } else { 1. },
                    );
                    self.selected = None;
                }
                0x24 if !self.search.focused => self.scroll.jump_to(0.),
                0x23 if !self.search.focused => self.scroll.jump_to(f32::MAX),
                0x25 | 0x27 if can_adjust(self.search.focused, &self.search.text)
                    || (self.page == Page::Installed && self.selected.and_then(|n| self.visible.get(n))
                        .is_some_and(|&i| app_sort::is_control(&self.rows[i]))) => {
                    if let Some(&i) = self.selected.and_then(|n| self.visible.get(n)) {
                        let action = match &self.rows[i].widget {
                            Widget::Range(c) => self.slider_action(&c.id, step(c, key == 0x27)),
                            Widget::Choices(active, v) => {
                                let current = if matches!(v.first(), Some((_, Action::Surface(_)))) {
                                    luma_ui::theme::surface_index()
                                } else { *active };
                                Some(v[if key == 0x27 {
                                    (current + 1).min(v.len() - 1)
                                } else {
                                    current.saturating_sub(1)
                                }].1.clone())
                            }
                            _ => None,
                        };
                        if let Some(a) = action {
                            self.execute_action(a)
                        }
                    }
                }
                _ if self.search.focused => match key {
                    0x41 if ctrl => self.search.select_all(),
                    0x43 if ctrl => {
                        let _ = sys_backend::copy(&self.search.selected_text());
                    }
                    0x58 if ctrl => {
                        if sys_backend::copy(&self.search.selected_text()) {
                            self.search.delete_selection();
                        }
                    }
                    0x56 if ctrl => {
                        if let Some(s) = sys_backend::paste() {
                            self.search.insert_str(&s)
                        }
                    }
                    0x08 => self.search.backspace(),
                    0x2e => self.search.delete_forward(),
                    0x25 => self.search.move_left(shift),
                    0x27 => self.search.move_right(shift),
                    0x24 => self.search.move_home(shift),
                    0x23 => self.search.move_end(shift),
                    _ => return false,
                },
                _ => return false,
            }
        }
        self.sync_search_text_change(&old);
        self.render();
        true
    }
    fn first_app_result(&self) -> Option<usize> {
        if self.page != Page::Installed || self.search.text.trim().is_empty() { return None; }
        self.visible.iter().position(|&i| matches!(self.rows[i].page, Page::App(..)))
    }
    pub(super) fn sync_search_text_change(&mut self, old: &str) {
        if old != self.search.text {
            if old.trim().is_empty() {
                self.remember();
            }
            self.pressed_id = None;
            self.dragging = None;
            self.audio_stream = None;
            self.scrollbar = None;
            self.filter_rows();
            if self.search.text.trim().is_empty() {
                self.restore_position();
            } else {
                self.scroll.jump_to(0.);
            }
            self.confirm = None;
            self.selected =
                (!self.visible.is_empty() && !self.search.text.trim().is_empty())
                    .then(|| self.first_app_result().unwrap_or(0));
        }
    }
    pub(super) fn handle_search_menu_action(&mut self, id: &str) {
        if let Some(i)=id.strip_prefix("bt:").and_then(|v|v.parse::<usize>().ok()) {
            let actions=std::mem::take(&mut self.bluetooth.menu_actions);
            if matches!(self.page,Page::Category(6)|Page::Bluetooth) && self.search.text.trim().is_empty()
                && let Some(action)=actions.get(i).cloned() { self.execute_action(action); }
            return;
        }
        if let Some(i)=id.strip_prefix("choice:").and_then(|v|v.parse::<usize>().ok()){
            if let Some(action)=self.choice_actions.get(i).cloned(){
                self.choice_actions.clear();
                self.execute_action(action);
            }
            return;
        }
        let old = self.search.text.clone();
        match id {
            "settings_search:cut" => {
                if sys_backend::copy(&self.search.selected_text()) {
                    self.search.delete_selection();
                }
            }
            "settings_search:copy" => {
                let _ = sys_backend::copy(&self.search.selected_text());
            }
            "settings_search:paste" => {
                if let Some(s) = sys_backend::paste() {
                    self.search.insert_str(&s);
                }
            }
            "settings_search:delete" => {
                self.search.delete_selection();
            }
            "settings_search:select_all" => self.search.select_all(),
            _ => {}
        }
        self.sync_search_text_change(&old);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_check_is_a_command_and_cannot_repeat_while_running() {
        let id = windows_pages::updates::CHECK;
        let ready = Control::adjust(id, "check", "", Ok(0), 1, 1);
        let row = Row::control(UPDATE, &ready);
        assert_eq!(row.page, Page::UpdateStatus);
        assert!(matches!(row.widget, Widget::Button(_, Action::Change(..))));
        let pending = Row::control(UPDATE, &Control::info(id, "checking", ""));
        assert!(pending.action_ref().is_none());
    }
    #[test]
    fn empty_search_focus_never_activates_or_adjusts_controls() {
        for q in ["", " ", "　"] {
            for key in [0x0d, 0x26, 0x28, 0x21, 0x22] {
                assert!(search_owns_key(true, q, key));
            }
            assert!(!can_adjust(true, q));
        }
        assert!(!search_owns_key(true, "显示隐藏文件", 0x0d));
        assert!(!can_adjust(false, "音量"));
        assert!(can_adjust(false, ""));
        assert!(!search_owns_key(false, "", 0x0d));
    }
    #[test]
    fn volume_stream_keeps_last_drag_value_and_propagates_failures() {
        let (tx, rx) = std::sync::mpsc::channel();
        for v in 1..=80 {
            tx.send(v).unwrap();
        }
        drop(tx);
        let mut writes = Vec::new();
        assert_eq!(
            stream_levels(0, rx, |v| {
                writes.push(v);
                Ok(v)
            }),
            Ok(String::new())
        );
        assert_eq!(writes, vec![0, 80]);
        assert!(stream_levels(50, std::sync::mpsc::channel().1, |_| Err("已断开".into())).is_err());
        assert!(!audio_level("display/a/brightness"));
        assert!(!audio_level("mixer/mute/a"));
    }
    #[test]
    fn volume_pairs_only_the_matching_endpoint_and_preserves_search() {
        let mut d = Data::default();
        for (id, value, max) in [
            ("audio/out/level/a/b", 39, 100),
            ("audio/out/mute/a/b", 1, 1),
            ("mixer/level/xyz", 40, 100),
            ("mixer/mute/other", 0, 1),
        ] {
            d.media
                .push(Control::adjust(id, "音量", "设备", Ok(value), max, 1));
        }
        let rows = catalog(&d, &ShellConfig::default(), &FilesPrefs::default());
        assert_eq!(
            rows[0].action(),
            Some(Action::Change("audio/out/mute/a/b".into(), 0, None))
        );
        assert_eq!(filtered(&rows, 1, "静音")[0], 0);
        assert_eq!(rows[1].action(), None);
        assert!(matches!(rows[2].widget, Widget::Toggle(..)));
        assert!(
            !rows.iter().any(|r| r.page == Page::Wifi
                && matches!(r.action(), Some(Action::SystemUi(_))))
        );
        assert!(rows.iter().any(|r| r.page == Page::Bluetooth
            && r.action() == Some(Action::SystemUi(SystemUi::AddDevice))));
    }
    #[test]
    fn audio_controls_survive_display_discovery() {
        let mut d = Data::default();
        d.media.push(Control::adjust(
            "audio/out/level",
            "输出音量",
            "耳机",
            Ok(37),
            100,
            2,
        ));
        let rows = || catalog(&d, &ShellConfig::default(), &FilesPrefs::default());
        let id = rows()[0].id;
        d.displays.push(Control::adjust(
            "display/device/0/brightness",
            "亮度",
            "屏幕",
            Ok(54),
            100,
            5,
        ));
        let all = catalog(&d, &ShellConfig::default(), &FilesPrefs::default());
        assert_eq!(all[0].id, id);
        assert_eq!(filtered(&all, 1, "输出音量"), vec![0]);
        assert_eq!(filtered(&all, 1, "亮度 屏幕"), vec![1]);
        assert!(matches!(&all[0].widget, Widget::Range(c) if c.value == Ok(37)));
    }
    #[test]
    fn folder_options_can_be_found_and_launched_from_files() {
        let rows=catalog(&Data::default(),&ShellConfig::default(),&FilesPrefs::default());
        let row=&rows[filtered(&rows,HOME,"文件夹选项")[0]];
        assert_eq!(row.page,Page::Layout);
        assert_eq!(row.action(),Some(Action::FolderOptions));
    }
    #[test]
    fn app_preferences_use_their_own_storage() {
        let prefs = FilesPrefs {
            restore_tabs_on_startup: false,
            ctx_open_with: false,
            files_motion: MotionLevel::Reduced,
            ..Default::default()
        };
        let rows = catalog(&Data::default(), &ShellConfig::default(), &prefs);
        for (name, area, key) in [
            ("递归计算文件夹大小", Area::Files, "recursive_folder_sizes"),
            ("启动时恢复标签页", Area::Files, "restore_tabs_on_startup"),
            ("打开方式", Area::Menu, "show_open_with"),
            (
                "Alt+Space 打开启动器",
                Area::Shell,
                "enable_alt_space_hotkey",
            ),
        ] {
            let r = &rows[filtered(&rows, HOME, name)[0]];
            assert_eq!(r.action(), Some(Action::Set(area, key, json!(true))));
            assert_eq!(r.guarded(), area == Area::Shell);
        }
        let r = &rows[filtered(&rows, HOME, "文件管理器动效")[0]];
        let Widget::Choices(1, choices) = &r.widget else {
            panic!()
        };
        assert_eq!(r.page, Page::Layout);
        assert_eq!(
            choices[2].1,
            Action::Set(Area::Files, "motion_level", json!("Off"))
        );
    }
    #[test]
    fn system_component_visibility_is_consistent_in_search_and_list() {
        let mut data = Data::default();
        data.installed.push(sys_backend::InstalledAppEntry {
            name: "HiddenComponent".into(),
            system_component: true,
            ..Default::default()
        });
        for show in [false, true] {
            data.include_components = show;
            let rows = catalog(&data, &ShellConfig::default(), &FilesPrefs::default());
            let matches = filtered(&rows, 2, "hiddencomponent");
            assert_eq!(matches.len(), usize::from(show));
            if show {
                assert!(matches!(
                    rows[matches[0]].action(),
                    Some(Action::Visit(Page::App(..)))
                ));
            }
        }
    }
    #[test]
    fn control_center_device_choices_keep_locations_and_restore_hidden_levels(){
        let mut config=ShellConfig::default();
        config.cc_grid.insert("volume".into(),[2,3,1,2,3]);
        let rows=catalog(&Data::default(),&config,&FilesPrefs::default());
        let row=rows.iter().find(|r|r.title=="音量"&&r.page==Page::QuickTiles).unwrap();
        let Widget::Choices(3,options)=&row.widget else{panic!()};
        let Action::Set(Area::Shell,"cc_grid",map)=&options[0].1 else{panic!()};
        assert_eq!(map["volume"],json!([2,3,1,1,1]));
    }
    #[test]
    fn quick_tile_editor_lists_each_module_once_and_keeps_saved_order() {
        let mut config=ShellConfig::default();
        config.cc_tiles=vec!["wifi".into(),"theme".into()];
        config.merge_brightness=false;
        let mut data=Data::default();
        data.level_names.push(("brightness:ABC".into(),"主屏 · U2723".into()));
        let rows=catalog(&data,&config,&FilesPrefs::default());
        let tiles=rows.iter().filter(|r|r.page==Page::QuickTiles).collect::<Vec<_>>();
        assert!(tiles[0].module.is_none());
        assert!(tiles.iter().any(|r|r.title=="亮度 · 主屏 · U2723"));
        for &(id,_,_) in shell_protocol::CC_CATALOG{
            assert_eq!(tiles.iter().filter(|r|r.module.as_ref().is_some_and(|(key,_,_)|*key==id)).count(),1);
        }
        let (_,_,Action::Set(_,"cc_tiles",ids))=tiles.iter().find(|r|r.title=="WLAN").unwrap().module.as_ref().unwrap() else{panic!()};
        assert_eq!(ids,&json!(["theme"]));
        assert!(rows.iter().filter(|r|r.page==Page::TrayIcons).count()>=TRAY_SWITCHES.len());
    }
    #[test]
    fn control_center_sizes_follow_ids_and_keep_other_tiles() {
        let mut config=ShellConfig::default();
        config.cc_tiles=vec!["theme".into(),"wifi".into()];
        config.cc_sizes.insert("theme".into(),3);
        let rows=catalog(&Data::default(),&config,&FilesPrefs::default());
        let wifi=rows.iter().find(|r|r.title=="WLAN" && r.page==Page::QuickTiles).unwrap();
        let Widget::Choices(active,options)=&wifi.widget else{panic!()};
        assert_eq!(*active,1);
        let Action::Set(Area::Shell,"cc_sizes",map)=&options[0].1 else{panic!()};
        assert_eq!(map,&json!({"theme":3,"wifi":1}));
    }

    #[test]
    fn tray_switches_round_trip_without_overwriting_drag_order() {
        let mut raw = json!({"topbar_modules":["tray","pen","touch_kb","clock"],"future":7,
            "exposed_tray_apps":["@luma-layout:tray,pen,touch_kb,clock","@luma-module:clock","third","@luma-fold:@luma-module:pen"]});
        for (key,on) in [("tray_show_pen",false),("tray_show_touch_keyboard",false),("tray_show_pen",true)] {
            update_shell_setting(raw.as_object_mut().unwrap(),key,json!(on));
            assert!(config_matches(&raw,&Action::Set(Area::Shell,key,json!(on))));
            assert!(raw.get(key).is_none());
        }
        assert_eq!(raw["topbar_modules"],json!(["tray","pen","clock"]));
        assert_eq!(raw["exposed_tray_apps"],json!(["@luma-layout:tray,pen,clock","@luma-module:clock","third","@luma-module:pen"]));
        assert_eq!(raw["future"],7);
        let mut old = json!(ShellConfig::default());
        old.as_object_mut().unwrap().remove("topbar_modules");
        update_shell_setting(old.as_object_mut().unwrap(),"tray_show_touch_keyboard",json!(false));
        let config: ShellConfig = serde_json::from_value(old).unwrap();
        assert!(config.topbar_modules.iter().any(|v| v == "pen"));
        assert!(!config.topbar_modules.iter().any(|v| v == "touch_kb"));
        let rows = catalog(&Data::default(), &config, &FilesPrefs::default());
        assert!(rows.iter().any(|r| r.page == Page::TrayIcons && r.action() == Some(Action::Set(Area::Shell,"tray_show_touch_keyboard",json!(true)))));
        assert_eq!(Page::entry(shell_protocol::settings_page::STATS), Page::Stats);
    }

    #[test]
    fn secondary_dock_delay_is_searchable_and_can_be_disabled() {
        let rows = catalog(&Data::default(), &ShellConfig::default(), &FilesPrefs::default());
        let row = rows.iter().find(|r| r.title == "副屏底边唤出邻屏 Dock").unwrap();
        assert_eq!(row.page, Page::Bar);
        let Widget::Choices(selected, options) = &row.widget else { panic!() };
        assert_eq!(*selected, 2);
        assert!(matches!(&options[0].1, Action::Set(Area::Shell, "secondary_dock_delay_ms", v) if v == &json!(0)));
        assert_eq!(filtered(&rows, 3, "副屏 底边").len(), 1);
    }

    #[test]
    fn searches_all_categories_and_apps() {
        let mut d = Data::default();
        for i in 0..5000 {
            d.installed.push(sys_backend::InstalledAppEntry {
                name: format!("App{i}"),
                publisher: "Luma".into(),
                version: "1".into(),
                uninstall_cmd: "fixture".into(),
                ..Default::default()
            });
        }
        let rows = catalog(&d, &ShellConfig::default(), &FilesPrefs::default());
        assert_eq!(filtered(&rows, 1, "app4999 LUMA").len(), 1);
        assert_eq!(filtered(&rows, 6, "隐藏 文件").len(), 1);
        assert_eq!(filtered(&rows, 6, "Win+I").len(), 1);
        let menu = filtered(&rows, 5, "   ");
        let mut settings: Vec<_> = menu.iter().map(|&i| {
            let row = &rows[i];
            assert_eq!(row.tab, 5);
            match row.action_ref() {
                Some(Action::Set(Area::Menu | Area::Shell, key, _)) => {
                    assert_eq!(row.page, Page::setting(key));
                    *key
                }
                Some(Action::Refresh) => {
                    assert_eq!(row.page, Page::Menu);
                    assert_eq!(row.title, "Shell 扩展项");
                    "refresh_menu"
                }
                Some(Action::Workspace(cmd)) => {
                    assert_eq!(row.page, Page::ShellTools);
                    match cmd {
                        crate::workspace::Command::Save => "workspace_save",
                        crate::workspace::Command::Preview => "workspace_preview",
                        crate::workspace::Command::Restore => "workspace_restore",
                        crate::workspace::Command::Undo => "workspace_undo",
                    }
                }
                None if matches!(&row.widget, Widget::Choices(_, values)
                    if matches!(values.first(), Some((_, Action::Set(Area::Menu, "extension_layout", _))))) => "extension_layout",
                _ => panic!("unexpected row: {}", row.title),
            }
        }).collect();
        settings.sort_unstable();
        assert_eq!(settings, [
            "enable_alt_space_hotkey", "enable_input_log", "extension_layout", "hot_corners", "load_shell_extensions", "refresh_menu",
            "show_copy_path", "show_new_tab", "show_open_with", "show_sendto", "show_tags_row", "show_zip",
            "snap_zones", "takeover_win_i",
            "workspace_preview", "workspace_restore", "workspace_save", "workspace_undo",
        ]);
        assert!(filtered(&rows, 7, "无匹配zz").is_empty());
        assert_eq!(rows.iter().filter(|r| r.guarded()).count(), 2);
        assert_eq!(Page::setting("takeover_win_i"), Page::ShellTools);
        assert_eq!(
            rows.iter()
                .filter(|r| matches!(r.action_ref(), Some(Action::Visit(Page::App(..)))))
                .count(),
            5000
        );
    }
    #[test]
    fn display_name_does_not_hide_the_setting() {
        let c = Control {
            id: "display/1/brightness".into(),
            title: "1 · Very long monitor description · 亮度".into(),
            detail: "屏幕".into(),
            min: 0,
            max: 100,
            step: 1,
            value: Ok(52),
        };
        let r = Row::control(1, &c);
        assert!(r.title.starts_with("亮度"));
        assert_eq!(filtered(&[r], 3, "monitor 亮度").len(), 1);
    }
    #[test]
    fn readonly_and_error_have_no_action() {
        for value in [Ok(0), Err("已禁用".into())] {
            let c = Control {
                id: "a".into(),
                title: "".into(),
                detail: "".into(),
                min: 0,
                max: 0,
                step: 1,
                value,
            };
            assert!(Row::control(1, &c).action().is_none());
        }
    }
    #[test]
    fn pending_toggle_queue_is_scoped_and_clears_on_timeout() {
        let mut queue = crate::pending_queue::PendingActionQueue::default();
        let key_a = Action::Change("device/wifi/a".into(), 1, None);
        let key_b = Action::Change("device/wifi/b".into(), 0, None);
        let start = std::time::Instant::now();
        let mut jobs = vec![Job {
            tab: 7, displays: false, write: true, start, action: Some(key_a.clone()),
            timed_out: false, rx: std::sync::mpsc::channel().1,
        }];
        let before = Action::Change("device/wifi/a".into(), 0, None);
        assert_eq!(toggle_in_flight(&jobs, &queue, &before), Some((true, start)));
        assert_eq!(toggle_in_flight(&jobs, &queue, &key_b), None);
        queue.enqueue(7, false, pending_action_key(&key_b).unwrap(), key_b.clone());
        assert_eq!(toggle_in_flight(&jobs, &queue, &key_b), Some((false, start)));
        let other = Action::Set(Area::Files, "show_hidden", json!(true));
        queue.enqueue(CONFIG_LANE, false, pending_action_key(&other).unwrap(), other.clone());
        jobs[0].timed_out = true;
        assert_eq!(queue.discard_lane(7, false), 1);
        assert_eq!(toggle_in_flight(&jobs, &queue, &before), None);
        assert_eq!(toggle_in_flight(&jobs, &queue, &key_b), None);
        assert_eq!(queue.pop_next(CONFIG_LANE, false), Some(other));
    }

    #[test]
    fn pending_toggle_readback_preserves_scope_and_detects_disagreement() {
        let a = Action::Set(Area::Menu, "show_zip", json!(true));
        let b = Action::Set(Area::Files, "show_zip", json!(true));
        let config = json!({"show_zip":false, "context_menu":{"show_zip":true}});
        assert_ne!(pending_action_key(&a), pending_action_key(&b));
        assert!(config_matches(&config, &a));
        assert!(!config_matches(&config, &b));
        let mut data = Data::default();
        let id = "device/wifi/demo";
        let requested = Action::Change(id.into(), 1, None);
        assert!(verify_readback(&data, &requested).is_err());
        data.devices.push(Control::adjust(id, "无线", "", Ok(0), 1, 1));
        assert!(verify_readback(&data, &requested).is_err());
        data.devices[0].value = Ok(1);
        assert!(verify_readback(&data, &requested).is_ok());
        assert!(verify_readback(&data, &Action::Proxy(true)).is_err());
    }

    #[test]
    fn device_grid_keeps_columns_and_clamps_short_final_row() {
        assert_eq!(device_selection(0, 3, None, 0x28), None);
        assert_eq!(device_selection(7, 3, None, 0x28), Some(0));
        assert_eq!(device_selection(7, 3, None, 0x26), Some(6));
        for (before, key, after) in [(3, 0x25, 3), (2, 0x27, 2), (2, 0x28, 5),
            (1, 0x26, 1), (3, 0x27, 4), (5, 0x25, 4), (5, 0x28, 6), (6, 0x26, 3)] {
            assert_eq!(device_selection(7, 3, Some(before), key), Some(after));
        }
        assert_eq!(device_selection(7, 1, Some(3), 0x28), Some(4));
    }

    #[test]
    fn audio_endpoints_check_each_role_against_fresh_mask() {
        let mut data = Data::default();
        let device = "audio/out/device/one";
        let mut control = Control::info(device, "音箱", "默认设备");
        let main = Action::Change(device.into(), 1, None);
        let comm = Action::Change(device.into(), 2, None);
        assert_ne!(pending_action_key(&main), pending_action_key(&comm));
        for mask in 0..=3 {
            control.value = Ok(mask);
            data.media = vec![control.clone()];
            let row = Row::control(1, &control);
            assert_eq!(row.action(), Some(main.clone()));
            assert_eq!(row.page, Page::Output);
            assert!(matches!(row.widget, Widget::Endpoint { communication, .. } if communication == comm));
            assert_eq!(verify_readback(&data, &main).is_ok(), mask & 1 != 0);
            assert_eq!(verify_readback(&data, &comm).is_ok(), mask & 2 != 0);
        }
        let other = Action::Change("audio/in/device/one".into(), 1, None);
        assert_ne!(pending_action_key(&other), pending_action_key(&main));
        assert!(verify_readback(&data, &other).is_err());
        let rows = catalog(&data, &ShellConfig::default(), &FilesPrefs::default());
        assert!(!rows.iter().any(|r| matches!(r.title.as_str(), "选择输出设备" | "选择输入设备")));
    }

    #[test]
    fn studio_tokens_and_wireless_group_share_feedback_defaults() {
        let tokens = UiTokens::default();
        assert_eq!((tokens.stiffness, tokens.damping), (340., 22.));
        assert_eq!((tokens.reveal_radius, tokens.reveal_intensity), (140., 0.95));
        assert_eq!(tokens.ripple_strength, luma_ui::click_feedback::DEFAULT_STRENGTH);
        let row = Row::new(7, "附近网络", "", Widget::Group("附近网络"));
        assert_eq!(row.action(), Some(Action::Wireless(wireless::Event::Scan)));
    }

    #[test]
    fn pending_change_actions_coalesce_and_drain_in_order() {
        let mut q = crate::pending_queue::PendingActionQueue::default();
        let a1 = Action::Change("input/mouse_speed".into(), 10, None);
        let b1 = Action::Change("input/wheel_lines".into(), 5, None);
        let a2 = Action::Change("input/mouse_speed".into(), 14, None);
        for act in [a1, b1.clone(), a2.clone()] {
            let key = pending_action_key(&act).expect("change action should be queueable");
            q.enqueue(6, false, key, act);
        }
        assert_eq!(q.pop_next(6, false), Some(b1));
        assert_eq!(q.pop_next(6, false), Some(a2));
        assert_eq!(q.pop_next(6, false), None);
        assert!(pending_action_key(&Action::Remove("a".into(), "b".into())).is_none());
    }
}

#[test]
fn menu_item_switch_preserves_other_ids_and_options() {
    use shell_protocol::menu_policy::MenuOption;
    let mut menu = json!({"disabled_shell_ext_ids":["ext:dir:zip"],"show_zip":true});
    let item = MenuOption::new("file", "Zip ▸", "icom:zip");
    set_menu_item(&mut menu, &item, false);
    set_menu_item(&mut menu, &item, false);
    assert_eq!(menu["disabled_shell_ext_ids"], json!(["ext:dir:zip","menu:file:icom:zip"]));
    set_menu_item(&mut menu, &item, true);
    assert_eq!(menu, json!({"disabled_shell_ext_ids":["ext:dir:zip"],"show_zip":true}));
}

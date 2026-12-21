//! Zero-prefix dual-mode cursor-anchored Start Menu state machine:
//! - Silent mode (empty query): visible section tabs (`全部` / `项目` / `应用` / `系统`),
//!   clipboard-first intent card, one-click Project Jump (Terminal / VS Code / Folder),
//!   and top applications.
//! - Typing mode (non-empty query): seamless unified cross-category fuzzy search with
//!   automatic inline math evaluation — zero `@`/`>`/`=` prefix syntax required.

use crate::launcher::AppEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuTab {
    #[default]
    All,
    Projects,
    Apps,
    System,
}

impl MenuTab {
    pub const ALL: [MenuTab; 4] = [
        MenuTab::All,
        MenuTab::Projects,
        MenuTab::Apps,
        MenuTab::System,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            MenuTab::All => "全部",
            MenuTab::Projects => "项目",
            MenuTab::Apps => "应用",
            MenuTab::System => "系统",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            MenuTab::All => MenuTab::Projects,
            MenuTab::Projects => MenuTab::Apps,
            MenuTab::Apps => MenuTab::System,
            MenuTab::System => MenuTab::All,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            MenuTab::All => MenuTab::System,
            MenuTab::Projects => MenuTab::All,
            MenuTab::Apps => MenuTab::Projects,
            MenuTab::System => MenuTab::Apps,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEntry {
    pub name: String,
    pub path: String,
    pub marker: String,
    lower_name: String,
    lower_path: String,
}

impl ProjectEntry {
    pub fn new(name: impl Into<String>, path: impl Into<String>, marker: impl Into<String>) -> Self {
        let name = name.into();
        let path = path.into();
        let lower_name = name.to_lowercase();
        let lower_path = path.to_lowercase();
        Self {
            name,
            path,
            marker: marker.into(),
            lower_name,
            lower_path,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemActionKind {
    LockScreen,
    TaskManager,
    Terminal,
    Settings,
    ControlPanel,
    ToggleDockStyle,
    RestartExplorer,
    SafeExitShell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemActionEntry {
    pub kind: SystemActionKind,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub keywords: &'static [&'static str],
}

pub const SYSTEM_ACTIONS: &[SystemActionEntry] = &[
    SystemActionEntry {
        kind: SystemActionKind::LockScreen,
        title: "锁定电脑",
        subtitle: "立即锁定当前 Windows 会话",
        keywords: &["锁屏", "锁定", "lock", "suoping"],
    },
    SystemActionEntry {
        kind: SystemActionKind::TaskManager,
        title: "任务管理器",
        subtitle: "查看进程、资源占用与性能趋势",
        keywords: &["任务管理器", "taskmgr", "task", "进程"],
    },
    SystemActionEntry {
        kind: SystemActionKind::Settings,
        title: "Luma 设置",
        subtitle: "管理系统设备、外观和文件偏好",
        keywords: &["设置", "settings", "系统设置", "shezhi"],
    },
    SystemActionEntry {
        kind: SystemActionKind::Terminal,
        title: "Luma 终端",
        subtitle: "打开交互式 PowerShell 或命令提示符",
        keywords: &["终端", "terminal", "zhongduan", "命令行"],
    },
    SystemActionEntry {
        kind: SystemActionKind::ControlPanel,
        title: "控制面板",
        subtitle: "打开 Windows 系统控制面板 (control.exe)",
        keywords: &["控制面板", "control", "control panel", "kzmb", "面板", "kongzhimianban"],
    },
    SystemActionEntry {
        kind: SystemActionKind::RestartExplorer,
        title: "重启资源管理器",
        subtitle: "重启 explorer.exe 并保持顶栏与 Dock 接管",
        keywords: &["重启资源管理器", "explorer", "restart", "资源管理器"],
    },
    SystemActionEntry {
        kind: SystemActionKind::ToggleDockStyle,
        title: "切换 Dock 风格 (合并 / 展开 / 详细)",
        subtitle: "实时切换底栏外观并保存配置",
        keywords: &["dock", "mac", "风格", "样式", "切换", "图标"],
    },
    SystemActionEntry {
        kind: SystemActionKind::SafeExitShell,
        title: "安全退出 LumaShell",
        subtitle: "无损恢复原生双屏任务栏与工作区并退出",
        keywords: &["退出", "安全退出", "exit", "quit", "lumashell", "myshell"],
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardIntent {
    Url(String),
    Path(String),
    Math { expr: String, result: String },
    Text(String),
}

impl ClipboardIntent {
    /// Detects user intent from clipboard text without requiring any prefix syntax.
    pub fn detect(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        // Take first non-empty line for single-line intent classification
        let first_line = trimmed.lines().next().unwrap_or(trimmed).trim();
        if first_line.is_empty() {
            return None;
        }

        let lower = first_line.to_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://"))
            && !first_line.contains(char::is_whitespace)
            && first_line.len() <= 512
        {
            return Some(Self::Url(first_line.to_string()));
        }

        if looks_like_windows_path(first_line) {
            return Some(Self::Path(first_line.trim_matches('"').to_string()));
        }

        if first_line.len() <= 64
            && let Some(result) = eval_simple_math(first_line)
        {
            return Some(Self::Math {
                expr: first_line.to_string(),
                result,
            });
        }

        let preview: String = first_line.chars().take(72).collect();
        Some(Self::Text(preview))
    }
}

fn looks_like_windows_path(s: &str) -> bool {
    let s = s.trim_matches('"');
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    s.starts_with("\\\\") && s.len() > 4
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartMenuAction {
    LaunchApp(String),
    OpenProjectTerminal(String),
    OpenProjectCode(String),
    OpenProjectFolder(String),
    OpenUrl(String),
    OpenPath(String),
    CopyText(String),
    System(SystemActionKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartMenuRow {
    pub badge: &'static str,
    pub title: String,
    pub subtitle: String,
    pub primary_action: StartMenuAction,
    pub secondary_actions: Vec<(&'static str, StartMenuAction)>,
}

#[derive(Debug, Default)]
pub struct StartMenuState {
    pub visible: bool,
    pub tab: MenuTab,
    pub query: String,
    pub selected: usize,
    pub scroll_offset: usize,
    clipboard: Option<ClipboardIntent>,
    projects: Vec<ProjectEntry>,
    apps: Vec<AppEntry>,
    rows: Vec<StartMenuRow>,
}

impl StartMenuState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_apps(&mut self, mut apps: Vec<AppEntry>) {
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        apps.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
        self.apps = apps;
        self.rebuild_rows();
    }

    pub fn set_projects(&mut self, mut projects: Vec<ProjectEntry>) {
        projects.sort_by(|a, b| a.lower_name.cmp(&b.lower_name));
        projects.dedup_by(|a, b| a.lower_path == b.lower_path);
        self.projects = projects;
        self.rebuild_rows();
    }

    pub fn app_count(&self) -> usize {
        self.apps.len()
    }

    pub fn project_count(&self) -> usize {
        self.projects.len()
    }

    pub fn open(&mut self, clipboard_text: Option<&str>) {
        self.visible = true;
        self.tab = MenuTab::All;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.clipboard = clipboard_text.and_then(ClipboardIntent::detect);
        self.rebuild_rows();
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn is_typing_mode(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn set_tab(&mut self, tab: MenuTab) {
        if self.tab != tab {
            self.tab = tab;
            self.selected = 0;
            self.scroll_offset = 0;
            self.rebuild_rows();
        }
    }

    pub fn cycle_tab(&mut self, forward: bool) {
        let next = if forward {
            self.tab.next()
        } else {
            self.tab.prev()
        };
        self.set_tab(next);
    }

    pub fn push_char(&mut self, ch: char) {
        if !ch.is_control() && self.query.chars().count() < 64 {
            self.query.push(ch);
            self.selected = 0;
            self.scroll_offset = 0;
            self.rebuild_rows();
        }
    }

    pub fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.selected = 0;
            self.scroll_offset = 0;
            self.rebuild_rows();
        }
    }

    pub fn move_selection(&mut self, delta: isize, max_visible: usize) {
        let len = self.rows.len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        let next = (self.selected as isize + delta).rem_euclid(len as isize) as usize;
        self.selected = next;
        self.ensure_selected_visible(max_visible);
    }

    /// Returns an inline completion hint for the top matched item when typing (zero IME required).
    pub fn autocomplete_hint(&self) -> Option<String> {
        if self.query.trim().is_empty() {
            return None;
        }
        self.rows.get(self.selected).map(|it| it.title.clone())
    }

    pub fn scroll_by(&mut self, delta: isize, max_visible: usize) {
        let len = self.rows.len();
        if len <= max_visible {
            self.scroll_offset = 0;
            return;
        }
        let max_off = len - max_visible;
        let next = (self.scroll_offset as isize + delta).clamp(0, max_off as isize) as usize;
        self.scroll_offset = next;
        if self.selected < self.scroll_offset {
            self.selected = self.scroll_offset;
        } else if self.selected >= self.scroll_offset + max_visible {
            self.selected = self.scroll_offset + max_visible - 1;
        }
    }

    pub fn select_visible_row(&mut self, visible_idx: usize) {
        let abs = self.scroll_offset + visible_idx;
        if abs < self.rows.len() {
            self.selected = abs;
        }
    }

    fn ensure_selected_visible(&mut self, max_visible: usize) {
        if max_visible == 0 {
            return;
        }
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + max_visible {
            self.scroll_offset = self.selected + 1 - max_visible;
        }
    }

    pub fn selected_action(&self) -> Option<StartMenuAction> {
        self.rows
            .get(self.selected)
            .map(|r| r.primary_action.clone())
    }

    pub fn row_action(&self, visible_idx: usize, sub_btn: Option<usize>) -> Option<StartMenuAction> {
        let row = self.rows.get(self.scroll_offset + visible_idx)?;
        if let Some(sub) = sub_btn {
            row.secondary_actions.get(sub).map(|(_, act)| act.clone())
        } else {
            Some(row.primary_action.clone())
        }
    }

    pub fn total_rows(&self) -> usize {
        self.rows.len()
    }

    pub fn visible_rows(&self, max_visible: usize) -> Vec<(&StartMenuRow, bool)> {
        self.rows
            .iter()
            .enumerate()
            .skip(self.scroll_offset)
            .take(max_visible)
            .map(|(abs_idx, row)| (row, abs_idx == self.selected))
            .collect()
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let q = self.query.trim().to_lowercase();

        if !q.is_empty() {
            self.build_search_rows(&q);
        } else {
            self.build_silent_tab_rows();
        }

        if self.selected >= self.rows.len() {
            self.selected = 0;
        }
        if self.scroll_offset >= self.rows.len() {
            self.scroll_offset = 0;
        }
    }

    fn build_silent_tab_rows(&mut self) {
        match self.tab {
            MenuTab::All => {
                if let Some(cb) = self.clipboard.clone() {
                    self.rows.push(clipboard_row(&cb));
                }
                for p in self.projects.iter().take(3) {
                    self.rows.push(project_row(p));
                }
                for app in preferred_quick_apps(&self.apps, 6) {
                    self.rows.push(app_row(app));
                }
            }
            MenuTab::Projects => {
                for p in &self.projects {
                    self.rows.push(project_row(p));
                }
            }
            MenuTab::Apps => {
                for app in &self.apps {
                    self.rows.push(app_row(app));
                }
            }
            MenuTab::System => {
                for sa in SYSTEM_ACTIONS {
                    self.rows.push(system_row(sa));
                }
            }
        }
    }

    fn build_search_rows(&mut self, q: &str) {
        // 1. Automatic inline math evaluation (zero '=' prefix needed)
        if let Some(result) = eval_simple_math(q) {
            self.rows.push(StartMenuRow {
                badge: "计算",
                title: format!("= {result}"),
                subtitle: format!("表达式: {q}（回车或点击复制结果）"),
                primary_action: StartMenuAction::CopyText(result),
                secondary_actions: Vec::new(),
            });
        }

        // 2. Unified ranked fuzzy search across Projects + Apps + System Actions
        let mut scored: Vec<(i32, StartMenuRow)> = Vec::new();

        for p in &self.projects {
            let best = fuzzy_score(&p.lower_name, q)
                .map(|s| s + 40) // slight boost for local workspaces
                .or_else(|| fuzzy_score(&p.lower_path, q).map(|s| s - 50));
            if let Some(s) = best {
                scored.push((s, project_row(p)));
            }
        }

        for app in &self.apps {
            let lower = app.name.to_lowercase();
            if let Some(s) = fuzzy_score(&lower, q) {
                scored.push((s, app_row(app)));
            }
        }

        for sa in SYSTEM_ACTIONS {
            if sa.kind == SystemActionKind::SafeExitShell
                && !["退出", "exit", "quit"].iter().any(|word| q.contains(word))
                && !matches!(q, "lumashell" | "myshell")
            {
                continue;
            }
            let mut best: Option<i32> = fuzzy_score(&sa.title.to_lowercase(), q);
            for kw in sa.keywords {
                if let Some(s) = fuzzy_score(&kw.to_lowercase(), q) {
                    best = Some(best.map_or(s, |b| b.max(s)));
                }
            }
            if let Some(s) = best {
                let priority = if sa.keywords.iter().any(|k| k.eq_ignore_ascii_case(q)) { 40 } else { 0 };
                if matches!(sa.kind, SystemActionKind::Settings | SystemActionKind::Terminal)
                    && let Some((score, row)) = scored.iter_mut().find(|(_, row)|
                        matches!(row.primary_action, StartMenuAction::LaunchApp(_))
                            && row.title.eq_ignore_ascii_case(sa.title))
                {
                    *score = (*score).max(s + priority);
                    *row = system_row(sa);
                    continue;
                }
                scored.push((s + priority, system_row(sa)));
            }
        }

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        for (_, row) in scored.into_iter().take(24) {
            self.rows.push(row);
        }
    }

}

fn preferred_quick_apps(apps: &[AppEntry], limit: usize) -> Vec<&AppEntry> {
        const PREFERRED: &[&str] = &[
            "terminal",
            "visual studio code",
            "notepad",
            "edge",
            "chrome",
            "powershell",
            "explorer",
        ];
        let mut out = Vec::new();
        for kw in PREFERRED {
            if out.len() >= limit {
                break;
            }
            if let Some(app) = apps
                .iter()
                .find(|a| a.name.to_lowercase().contains(kw) && !out.iter().any(|x: &&AppEntry| x.path == a.path))
            {
                out.push(app);
            }
        }
        for app in apps {
            if out.len() >= limit {
                break;
            }
            if !out.iter().any(|x| x.path == app.path) {
                out.push(app);
            }
        }
        out
    }

fn clipboard_row(cb: &ClipboardIntent) -> StartMenuRow {
    match cb {
        ClipboardIntent::Url(url) => StartMenuRow {
            badge: "剪贴板",
            title: format!("打开链接: {}", truncate_chars(url, 44)),
            subtitle: "回车用默认浏览器打开".to_string(),
            primary_action: StartMenuAction::OpenUrl(url.clone()),
            secondary_actions: vec![("复制", StartMenuAction::CopyText(url.clone()))],
        },
        ClipboardIntent::Path(path) => StartMenuRow {
            badge: "剪贴板",
            title: format!("路径: {}", truncate_chars(path, 46)),
            subtitle: "回车打开目录，或右侧一键进终端 / 复制".to_string(),
            primary_action: StartMenuAction::OpenPath(path.clone()),
            secondary_actions: vec![
                ("终端", StartMenuAction::OpenProjectTerminal(path.clone())),
                ("复制", StartMenuAction::CopyText(path.clone())),
            ],
        },
        ClipboardIntent::Math { expr, result } => StartMenuRow {
            badge: "剪贴板",
            title: format!("{expr} = {result}"),
            subtitle: "已自动计算剪贴板表达式（回车复制结果）".to_string(),
            primary_action: StartMenuAction::CopyText(result.clone()),
            secondary_actions: Vec::new(),
        },
        ClipboardIntent::Text(text) => StartMenuRow {
            badge: "剪贴板",
            title: truncate_chars(text, 48),
            subtitle: "剪贴板最近文本（回车重新复制）".to_string(),
            primary_action: StartMenuAction::CopyText(text.clone()),
            secondary_actions: Vec::new(),
        },
    }
}

fn project_row(p: &ProjectEntry) -> StartMenuRow {
    StartMenuRow {
        badge: "项目",
        title: format!("{}  [{}]", p.name, p.marker),
        subtitle: p.path.clone(),
        primary_action: StartMenuAction::OpenProjectCode(p.path.clone()),
        secondary_actions: vec![
            ("终端", StartMenuAction::OpenProjectTerminal(p.path.clone())),
            ("Code", StartMenuAction::OpenProjectCode(p.path.clone())),
            ("目录", StartMenuAction::OpenProjectFolder(p.path.clone())),
        ],
    }
}

fn app_row(app: &AppEntry) -> StartMenuRow {
    StartMenuRow {
        badge: "应用",
        title: app.name.clone(),
        subtitle: "启动新实例（不劫持已有窗口）".to_string(),
        primary_action: StartMenuAction::LaunchApp(app.path.clone()),
        secondary_actions: Vec::new(),
    }
}

fn system_row(sa: &SystemActionEntry) -> StartMenuRow {
    StartMenuRow {
        badge: "系统",
        title: sa.title.to_string(),
        subtitle: sa.subtitle.to_string(),
        primary_action: StartMenuAction::System(sa.kind),
        secondary_actions: Vec::new(),
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

fn zh_char_pinyin(ch: char) -> Option<&'static str> {
    Some(match ch {
        '设' => "she", '置' => "zhi", '系' => "xi", '统' => "tong",
        '任' => "ren", '务' => "wu", '管' => "guan", '理' => "li", '器' => "qi",
        '计' => "ji", '算' => "suan", '记' => "ji", '事' => "shi", '本' => "ben",
        '画' => "hua", '图' => "tu", '终' => "zhong", '端' => "duan",
        '浏' => "liu", '览' => "lan", '微' => "wei", '信' => "xin",
        '网' => "wang", '易' => "yi", '火' => "huo", '绒' => "rong",
        '安' => "an", '全' => "quan", '软' => "ruan", '件' => "jian",
        '文' => "wen", '资' => "zi", '源' => "yuan", '控' => "kong", '制' => "zhi",
        '面' => "mian", '板' => "ban", '声' => "sheng", '音' => "yin",
        '络' => "luo", '蓝' => "lan", '牙' => "ya", '电' => "dian", '脑' => "nao",
        '锁' => "suo", '屏' => "ping", '重' => "chong", '启' => "qi",
        '关' => "guan", '机' => "ji", '睡' => "shui", '眠' => "mian", '休' => "xiu",
        '字' => "zi", '符' => "fu", '映' => "ying", '射' => "she", '表' => "biao",
        '截' => "jie", '命' => "ming", '令' => "ling", '提' => "ti", '示' => "shi",
        '商' => "shang", '店' => "dian", '相' => "xiang", '日' => "ri", '历' => "li",
        '邮' => "you", '乐' => "yue", '视' => "shi", '频' => "pin", '下' => "xia",
        '载' => "zai", '档' => "dang", '桌' => "zhuo", '目' => "mu", '录' => "lu",
        '代' => "dai", '码' => "ma", '调' => "diao", '试' => "shi",
        '构' => "gou", '建' => "jian", '托' => "tuo", '盘' => "pan",
        '剪' => "jian", '贴' => "tie", '远' => "yuan", '程' => "cheng",
        '虚' => "xu", '拟' => "ni", '磁' => "ci", '性' => "xing", '能' => "neng",
        '隐' => "yin", '私' => "si", '更' => "geng", '新' => "xin",
        '打' => "da", '开' => "kai", '退' => "tui", '出' => "chu",
        '搜' => "sou", '索' => "suo", '应' => "ying", '用' => "yong",
        '项' => "xiang", '注' => "zhu", '销' => "xiao", '切' => "qie", '换' => "huan",
        '风' => "feng", '格' => "ge", '快' => "kuai", '速' => "su", '静' => "jing",
        '量' => "liang", '亮' => "liang", '度' => "du", '显' => "xian", '卡' => "ka",
        '驱' => "qu", '动' => "dong", '工' => "gong", '具' => "ju", '箱' => "xiang",
        '输' => "shu", '入' => "ru", '法' => "fa", '云' => "yun", '游' => "you", '戏' => "xi",
        '播' => "bo", '放' => "fang", '编' => "bian", '辑' => "ji",
        '刷' => "shua", '清' => "qing", '空' => "kong", '复' => "fu",
        '查' => "cha", '看' => "kan", '帮' => "bang", '助' => "zhu",
        _ => return None,
    })
}

/// Converts text into `(full_pinyin_lower, initials_lower)` supporting both Chinese characters
/// and English word/CamelCase initials (e.g. `"Visual Studio Code"` -> `"vsc"`, `"任务管理器"` -> `("renwuguanliqi", "rwglq")`).
pub fn build_pinyin_and_initials(text: &str) -> (String, String) {
    let mut full = String::with_capacity(text.len() * 2);
    let mut initials = String::with_capacity(text.len());
    let mut prev_sep = true;
    let mut prev_lower = false;

    for ch in text.chars() {
        if let Some(py) = zh_char_pinyin(ch) {
            full.push_str(py);
            if let Some(first) = py.chars().next() {
                initials.push(first);
            }
            prev_sep = true;
            prev_lower = false;
        } else if ch.is_ascii_alphanumeric() {
            let low = ch.to_ascii_lowercase();
            full.push(low);
            let is_upper = ch.is_ascii_uppercase();
            if prev_sep || (is_upper && prev_lower) {
                initials.push(low);
            }
            prev_sep = false;
            prev_lower = ch.is_ascii_lowercase();
        } else {
            prev_sep = true;
            prev_lower = false;
        }
    }
    (full, initials)
}

fn fuzzy_score_raw(haystack: &str, needle: &str) -> Option<i32> {
    if needle.is_empty() || haystack.is_empty() {
        return None;
    }
    if haystack == needle {
        return Some(1000);
    }
    if haystack.starts_with(needle) {
        return Some(800 - (haystack.len().min(200) as i32));
    }
    if let Some(pos) = haystack.find(needle) {
        return Some(500 - (pos.min(200) as i32));
    }
    let mut h_chars = haystack.chars();
    let mut matched = 0i32;
    for nc in needle.chars() {
        let mut found = false;
        for hc in h_chars.by_ref() {
            if hc == nc {
                found = true;
                matched += 10;
                break;
            }
        }
        if !found {
            return None;
        }
    }
    Some(100 + matched - (haystack.len().min(100) as i32))
}

fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
    let mut best = fuzzy_score_raw(haystack, needle);
    if needle.is_ascii() {
        let (full_py, initials) = build_pinyin_and_initials(haystack);
        if let Some(sc) = fuzzy_score_raw(&full_py, needle) {
            let adj = sc - 20;
            best = Some(best.map_or(adj, |b| b.max(adj)));
        }
        if let Some(sc) = fuzzy_score_raw(&initials, needle) {
            let adj = sc - 10;
            best = Some(best.map_or(adj, |b| b.max(adj)));
        }
    }
    best
}

/// Evaluates simple arithmetic (`+`, `-`, `*`, `/`, parentheses) or `0x...` hex literals
/// without requiring any `=` prefix.
pub fn eval_simple_math(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.len() > 64 {
        return None;
    }

    // Pure hex literal like `0xff` or `0x1A2B`
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))
        && !hex.is_empty()
        && hex.chars().all(|c| c.is_ascii_hexdigit())
    {
        let val = u64::from_str_radix(hex, 16).ok()?;
        return Some(val.to_string());
    }

    // Must contain at least one arithmetic operator so plain numbers like "2026" don't trigger.
    let has_op = s.contains('+') || s.contains('-') || s.contains('*') || s.contains('/');
    if !has_op {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | ' '))
    {
        return None;
    }

    let mut parser = MathParser::new(s);
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || !val.is_finite() {
        return None;
    }
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        Some(format!("{}", val.round() as i64))
    } else {
        let formatted = format!("{val:.6}");
        Some(formatted.trim_end_matches('0').trim_end_matches('.').to_string())
    }
}

struct MathParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> MathParser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos] == b' ' {
            self.pos += 1;
        }
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut left = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'+') => {
                    self.pos += 1;
                    left += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    left -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut left = self.parse_factor()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'*') => {
                    self.pos += 1;
                    left *= self.parse_factor()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let right = self.parse_factor()?;
                    if right.abs() < 1e-12 {
                        return None;
                    }
                    left /= right;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_factor(&mut self) -> Option<f64> {
        self.skip_ws();
        match self.bytes.get(self.pos).copied()? {
            b'+' => {
                self.pos += 1;
                self.parse_factor()
            }
            b'-' => {
                self.pos += 1;
                Some(-self.parse_factor()?)
            }
            b'(' => {
                self.pos += 1;
                let v = self.parse_expr()?;
                self.skip_ws();
                if self.bytes.get(self.pos).copied() != Some(b')') {
                    return None;
                }
                self.pos += 1;
                Some(v)
            }
            _ => {
                let start = self.pos;
                let mut seen_dot = false;
                while self.pos < self.bytes.len() {
                    let b = self.bytes[self.pos];
                    if b.is_ascii_digit() {
                        self.pos += 1;
                    } else if b == b'.' && !seen_dot {
                        seen_dot = true;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == start {
                    return None;
                }
                std::str::from_utf8(&self.bytes[start..self.pos])
                    .ok()?
                    .parse::<f64>()
                    .ok()
            }
        }
    }
}


/// Stage H1: Iconic Win10/11 4-column A–Z jump matrix (`🕒 & # A` .. `Z 🌐`, 30 slots).
pub const ALPHA_JUMP_SLOTS: [&str; 30] = [
    "🕒", "&", "#", "A",
    "B", "C", "D", "E",
    "F", "G", "H", "I",
    "J", "K", "L", "M",
    "N", "O", "P", "Q",
    "R", "S", "T", "U",
    "V", "W", "X", "Y",
    "Z", "…",
];

/// Classifies an application display name into its Win10/11 A–Z bucket, automatically
/// folding Chinese app names into `A`–`Z` via their first pinyin initial.
pub fn app_alpha_bucket(name: &str) -> &'static str {
    let trimmed = name.trim();
    let Some(ch) = trimmed.chars().next() else {
        return "#";
    };
    if ch.is_ascii_alphabetic() {
        let up = ch.to_ascii_uppercase();
        let idx = (up as u8 - b'A') as usize;
        if idx < 26 {
            return ALPHA_JUMP_SLOTS[3 + idx];
        }
    }
    if ch.is_ascii_digit() {
        return "#";
    }
    if ch.is_ascii_punctuation() || ch.is_ascii_graphic() {
        return "&";
    }
    if let Some(py) = zh_char_pinyin(ch)
        && let Some(first) = py.chars().next()
        && first.is_ascii_alphabetic()
    {
        let idx = (first.to_ascii_uppercase() as u8 - b'A') as usize;
        if idx < 26 {
            return ALPHA_JUMP_SLOTS[3 + idx];
        }
    }
    ALPHA_JUMP_SLOTS[29]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlphaListRow {
    Header { letter: &'static str },
    Folder { name: String, expanded: bool, count: usize },
    App { app_idx: usize, name: String, path: String, indented: bool },
}

impl StartMenuState {
    /// Builds the Win10/11 A–Z grouped app list (collapsed folders by default) plus the 30-slot
    /// availability mask for the 4-column letter jump matrix.
    /// Returns every cataloged app path (including apps inside collapsed folders)
    /// so icon extraction preloads folder children before the user expands them.
    pub fn all_app_paths(&self) -> Vec<String> {
        self.apps.iter().map(|a| a.path.clone()).collect()
    }

    pub fn build_alpha_rows(&self) -> (Vec<AlphaListRow>, [bool; 30]) {
        self.build_alpha_rows_with_folders(&std::collections::HashSet::new())
    }

    /// Builds the native Windows Start Menu A–Z list where subfolder apps are grouped under
    /// collapsible `AlphaListRow::Folder` rows that expand inline only when clicked.
    pub fn build_alpha_rows_with_folders(
        &self,
        expanded_folders: &std::collections::HashSet<String>,
    ) -> (Vec<AlphaListRow>, [bool; 30]) {
        enum BucketItem {
            App(usize, String, String),
            Folder(String, Vec<(usize, String, String)>),
        }
        impl BucketItem {
            fn sort_key(&self) -> String {
                match self {
                    Self::App(_, n, _) => n.to_lowercase(),
                    Self::Folder(n, _) => n.to_lowercase(),
                }
            }
        }

        let mut folder_map: std::collections::BTreeMap<String, (Option<&'static str>, Vec<(usize, String, String)>)> =
            std::collections::BTreeMap::new();
        let mut buckets: [Vec<BucketItem>; 30] = std::array::from_fn(|_| Vec::new());

        for (idx, app) in self.apps.iter().enumerate() {
            if let Some(ref folder_name) = app.folder {
                let entry = folder_map
                    .entry(folder_name.clone())
                    .or_insert_with(|| (app.sort_bucket, Vec::new()));
                entry.1.push((idx, app.name.clone(), app.path.clone()));
            } else {
                let b = app.sort_bucket.unwrap_or_else(|| app_alpha_bucket(&app.name));
                if let Some(slot_i) = ALPHA_JUMP_SLOTS.iter().position(|&s| s == b) {
                    buckets[slot_i].push(BucketItem::App(idx, app.name.clone(), app.path.clone()));
                }
            }
        }

        for (fname, (f_bucket, mut children)) in folder_map {
            children.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            let b = f_bucket.unwrap_or_else(|| app_alpha_bucket(&fname));
            if let Some(slot_i) = ALPHA_JUMP_SLOTS.iter().position(|&s| s == b) {
                buckets[slot_i].push(BucketItem::Folder(fname, children));
            }
        }

        let mut rows = Vec::new();
        let mut mask = [false; 30];
        for (slot_i, list) in buckets.iter_mut().enumerate() {
            if list.is_empty() {
                continue;
            }
            mask[slot_i] = true;
            list.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
            rows.push(AlphaListRow::Header {
                letter: ALPHA_JUMP_SLOTS[slot_i],
            });
            for item in list.drain(..) {
                match item {
                    BucketItem::App(app_idx, name, path) => {
                        rows.push(AlphaListRow::App { app_idx, name, path, indented: false });
                    }
                    BucketItem::Folder(name, children) => {
                        let expanded = expanded_folders.contains(&name);
                        let count = children.len();
                        rows.push(AlphaListRow::Folder { name, expanded, count });
                        if expanded {
                            for (app_idx, cname, cpath) in children {
                                rows.push(AlphaListRow::App {
                                    app_idx,
                                    name: cname,
                                    path: cpath,
                                    indented: true,
                                });
                            }
                        }
                    }
                }
            }
        }
        (rows, mask)
    }

    /// Returns the row index of `Header { letter }` inside `rows` for instant jump scrolling.
    pub fn alpha_header_row_index(rows: &[AlphaListRow], letter: &str) -> Option<usize> {
        rows.iter().position(|r| matches!(r, AlphaListRow::Header { letter: l } if *l == letter))
    }

    /// Returns the active clipboard quick-execute bar `(badge, preview, action_labels, actions)`
    /// directly from `StartMenuState` (single source of truth; no fragile badge string matching).
    pub fn clipboard_quick_bar(&self) -> Option<(String, String, Vec<String>, Vec<StartMenuAction>)> {
        let row = self
            .visible_rows(8)
            .into_iter()
            .map(|(r, _)| r)
            .find(|r| r.badge.starts_with("剪贴"))?;
        let primary_lbl = match &row.primary_action {
            StartMenuAction::OpenUrl(_) => "打开网址",
            StartMenuAction::OpenPath(_) | StartMenuAction::OpenProjectFolder(_) => "打开目录",
            StartMenuAction::CopyText(_) => "复制",
            _ => "执行",
        };
        let mut labels = vec![primary_lbl.to_string()];
        let mut actions = vec![row.primary_action.clone()];
        for (lbl, act) in row.secondary_actions.iter().take(2) {
            labels.push((*lbl).to_string());
            actions.push(act.clone());
        }
        Some((row.badge.to_string(), row.title.clone(), labels, actions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_intent_classification() {
        assert_eq!(
            ClipboardIntent::detect("https://github.com/rust-lang/rust"),
            Some(ClipboardIntent::Url("https://github.com/rust-lang/rust".into()))
        );
        assert_eq!(
            ClipboardIntent::detect(r"F:\PC\key-shell\iter12\my-shell"),
            Some(ClipboardIntent::Path(r"F:\PC\key-shell\iter12\my-shell".into()))
        );
        assert_eq!(
            ClipboardIntent::detect("(1920 + 2560) / 2"),
            Some(ClipboardIntent::Math {
                expr: "(1920 + 2560) / 2".into(),
                result: "2240".into()
            })
        );
        assert_eq!(
            ClipboardIntent::detect("0xFF"),
            Some(ClipboardIntent::Math {
                expr: "0xFF".into(),
                result: "255".into()
            })
        );
        assert_eq!(ClipboardIntent::detect("   "), None);
    }

    #[test]
    fn start_menu_silent_tabs_and_zero_prefix_search() {
        let mut menu = StartMenuState::new();
        menu.set_projects(vec![ProjectEntry::new(
            "my-shell",
            r"F:\PC\key-shell\my-shell",
            "Rust",
        )]);
        menu.set_apps(vec![
            AppEntry::new("Windows Terminal", "wt.lnk"),
            AppEntry::new("Notepad++", "npp.lnk"),
        ]);

        // Open with clipboard URL
        menu.open(Some("https://example.com"));
        let rows = menu.visible_rows(8);
        assert_eq!(rows[0].0.badge, "剪贴板");
        assert_eq!(rows[1].0.badge, "项目");
        assert_eq!(rows[1].0.secondary_actions.len(), 3);
        assert_eq!(rows[1].0.secondary_actions[0].0, "终端");

        // Switch to System tab
        menu.set_tab(MenuTab::System);
        assert_eq!(menu.visible_rows(8)[0].0.badge, "系统");

        // Zero-prefix natural Chinese search for system action
        menu.push_char('锁');
        menu.push_char('屏');
        assert_eq!(
            menu.selected_action(),
            Some(StartMenuAction::System(SystemActionKind::LockScreen))
        );

        // Zero-prefix inline math
        menu.close();
        menu.open(None);
        for c in "128*45".chars() {
            menu.push_char(c);
        }
        assert_eq!(menu.selected_action(), Some(StartMenuAction::CopyText("5760".into())));
    }

    #[test]
    fn pinyin_initials_and_fuzzy_subsequence_search() {
        let (py, init) = build_pinyin_and_initials("任务管理器");
        assert_eq!(py, "renwuguanliqi");
        assert_eq!(init, "rwglq");
        let (_, en_init) = build_pinyin_and_initials("Visual Studio Code");
        assert_eq!(en_init, "vsc");
        assert!(fuzzy_score("任务管理器", "rwglq").is_some());
        assert!(fuzzy_score("任务管理器", "renwu").is_some());
        assert!(fuzzy_score("系统设置", "sz").is_some());
        assert!(fuzzy_score("系统设置", "shezhi").is_some());
        assert!(fuzzy_score("Visual Studio Code", "vsc").is_some());
        assert!(fuzzy_score("火绒安全软件", "hr").is_some());
    }

    #[test]
    fn suite_search_prefers_exact_tools() {
        for (text,expected) in [("terminal",SystemActionKind::Terminal),("终端",SystemActionKind::Terminal),("设置",SystemActionKind::Settings),("taskmgr",SystemActionKind::TaskManager)] {
            let mut sm=StartMenuState::new();
            sm.open(None);
            for c in text.chars(){sm.push_char(c);}
            assert_eq!(sm.selected_action(),Some(StartMenuAction::System(expected)));
        }
    }

    #[test]
    fn suite_search_merges_duplicate_tools_and_requires_exit_intent() {
        let mut menu = StartMenuState::new();
        menu.set_apps(vec![
            AppEntry::new("Luma 设置", "settings.lnk"),
            AppEntry::new("Luma 终端", "terminal.lnk"),
            AppEntry::new("Luma 任务管理器", "tasks.lnk"),
        ]);
        menu.open(None);
        for ch in "luma".chars() { menu.push_char(ch); }
        assert_eq!(menu.rows.len(), 3);
        for title in ["Luma 设置", "Luma 终端", "Luma 任务管理器"] {
            assert_eq!(menu.rows.iter().filter(|r| r.title == title).count(), 1);
        }
        menu.open(None);
        for ch in "退出".chars() { menu.push_char(ch); }
        assert_eq!(menu.selected_action(), Some(StartMenuAction::System(SystemActionKind::SafeExitShell)));
    }

    #[test]
    fn alpha_bucket_and_30_slot_jump_matrix() {
        assert_eq!(app_alpha_bucket("《战地风云 5》"), "…");
        assert_eq!(app_alpha_bucket("Chrome"), "C");
        assert_eq!(app_alpha_bucket("7-Zip"), "#");
        assert_eq!(app_alpha_bucket("设置"), "S");
        assert_eq!(app_alpha_bucket("任务管理器"), "R");
        let mut sm = StartMenuState::new();
        sm.open(None);
        for c in "控制面板".chars() {
            sm.push_char(c);
        }
        assert_eq!(
            sm.selected_action(),
            Some(StartMenuAction::System(SystemActionKind::ControlPanel))
        );
        sm.close();
        sm.open(None);
        for c in "kzmb".chars() {
            sm.push_char(c);
        }
        assert_eq!(
            sm.selected_action(),
            Some(StartMenuAction::System(SystemActionKind::ControlPanel))
        );
        let mut st = StartMenuState::new();
        st.set_apps(vec![
            AppEntry::new("设置", "ms-settings:"),
            AppEntry::new("Chrome", r"C:\chrome.exe"),
            AppEntry::new("7-Zip", r"C:z.exe"),
        ]);
        let (rows, mask) = st.build_alpha_rows();
        assert!(mask[2]); // '#'
        assert!(mask[5]); // 'C'
        assert!(mask[21]); // 'S'
        assert!(!mask[3]); // 'A' empty
        assert!(StartMenuState::alpha_header_row_index(&rows, "S").is_some());
    }

    #[test]
    fn clipboard_quick_bar_extracts_url_and_path_actions() {
        let mut st = StartMenuState::new();
        st.open(Some("https://example.com"));
        let bar = st.clipboard_quick_bar().expect("URL clipboard bar must be Some");
        assert_eq!(bar.0, "剪贴板");
        assert!(bar.2.len() >= 1 && bar.2.len() == bar.3.len());
        assert_eq!(bar.2[0], "打开网址");

        st.open(Some(r"C:\Windows"));
        let bar2 = st.clipboard_quick_bar().expect("Path clipboard bar must be Some");
        assert_eq!(bar2.2, vec!["打开目录", "终端", "复制"]);
    }
}

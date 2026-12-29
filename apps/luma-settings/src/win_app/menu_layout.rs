use super::*;
use shell_protocol::menu_policy::MenuOption;
use std::collections::{BTreeMap, HashMap};

const MODES: [(&str, &str); 3] = [
    ("统一置底", "bottom"), ("扩展声明位置", "system"), ("自定义", "custom"),
];
const FILE: &[(&str, &str)] = &[
    ("open", "打开"), ("open_with", "打开方式"), ("open_new_tab", "在新标签页打开"),
    ("cut", "剪切"), ("copy", "复制"), ("copy_path", "复制完整路径"),
    ("rename", "重命名"), ("zip", "压缩"), ("sendto", "发送到"),
    ("delete", "删除"), ("properties", "属性"), ("open_location", "打开文件所在位置"),
];
const BACKGROUND: &[(&str, &str)] = &[
    ("view", "查看"), ("sort", "排序方式"), ("group_by", "分组依据"),
    ("refresh", "刷新"), ("new_menu", "新建"), ("paste", "粘贴"),
    ("open_terminal", "在终端中打开"), ("select_all", "全选"), ("invert_sel", "反向选择"),
    ("properties", "属性"), ("display", "显示设置"), ("personalize", "个性化"),
    ("settings", "设置"),
];

impl Default for Layout {
    fn default() -> Self { Self { mode: 1, order: vec![], anchors: BTreeMap::new(), items: vec![] } }
}

pub(super) struct Layout {
    mode: usize,
    order: Vec<String>,
    anchors: BTreeMap<String, String>,
    items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Edit {
    pub id: String,
    anchor: String,
    change: Change,
}

#[derive(Clone, Debug, PartialEq)]
enum Change {
    Anchor(&'static str),
    Move { neighbor: String, up: bool },
}

fn scope_label(scope: &str) -> &'static str {
    match scope {
        "bg" => "桌面与文件夹空白处",
        "dir" => "文件夹",
        "drive" => "磁盘",
        _ => "文件",
    }
}

fn label(key: &str) -> String {
    match key {
        "top" => "菜单顶部".into(),
        "bottom" => "菜单末尾".into(),
        _ => FILE.iter().chain(BACKGROUND).find(|(k, _)| *k == key)
            .map_or_else(|| "菜单末尾".to_owned(), |(_, name)| format!("「{name}」之前")),
    }
}

impl Layout {
    pub fn read(menu: Option<&Value>) -> Self {
        let Some(m) = menu else { return Self::default(); };
        let mode = MODES.iter().position(|&(_, key)| m["extension_layout"].as_str() == Some(key)).unwrap_or(1);
        Self {
            mode,
            anchors: serde_json::from_value(m["extension_anchors"].clone()).unwrap_or_default(),
            order: serde_json::from_value(m["extension_order"].clone()).unwrap_or_default(),
            items: serde_json::from_value(m["item_order"].clone()).unwrap_or_default(),
        }
    }

    fn anchor(&self, id: &str) -> &str {
        self.anchors.get(id).map(String::as_str).unwrap_or("bottom")
    }

    fn positions(&self, scope: &str) -> Vec<&'static str> {
        let mut keys = if scope == "bg" {
            BACKGROUND.iter().map(|&(k, _)| k).collect::<Vec<_>>()
        } else {
            let mut keys = FILE.iter().map(|&(k, _)| k)
                .filter(|&k| scope != "drive" || k != "open_location").collect::<Vec<_>>();
            keys.sort_by_key(|&key| self.items.iter().position(|v| v == key).unwrap_or(usize::MAX));
            keys
        };
        keys.insert(0, "top");
        keys.push("bottom");
        keys
    }

    fn group<'a>(&self, item: &MenuOption, options: &'a [(MenuOption, bool)]) -> Vec<&'a MenuOption> {
        let anchor = self.anchor(&item.id());
        let order: HashMap<_, _> = self.order.iter().enumerate().rev().map(|(i, id)| (id, i)).collect();
        let mut group: Vec<_> = options.iter().map(|(other, _)| other)
            .filter(|other| other.scope == item.scope && other.parent.is_none() && self.anchor(&other.id()) == anchor)
            .collect();
        group.sort_by_cached_key(|other| order.get(&other.id()).copied().unwrap_or(usize::MAX));
        group
    }

    pub fn mode_row(&self) -> Row {
        let detail = [
            "所有一级扩展统一放在内置命令之后",
            "遵循扩展声明位置，未提供位置的扩展放在末尾",
            "选择扩展的插入位置，调整同一位置的先后顺序",
        ][self.mode];
        Row::new(5, "扩展排序", detail, Widget::Choices(self.mode,
            MODES.iter().map(|&(label, key)| (label, Action::Set(Area::Menu, "extension_layout", json!(key)))).collect()
        )).at(Page::Menu)
    }

    pub fn add_options(&self, rows: &mut Vec<Row>, options: &[(MenuOption, bool)]) {
        let mut by_label = HashMap::new();
        for (item, _) in options.iter().filter(|(item, _)| item.parent.is_none()) {
            *by_label.entry((&item.scope, &item.label)).or_insert(0usize) += 1;
        }
        let mut ordered: Vec<_> = options.iter().collect();
        if self.mode == 2 {
            let ranks: HashMap<_, _> = self.order.iter().enumerate().rev().map(|(i, id)| (id, i)).collect();
            ordered.sort_by_cached_key(|(item, _)| {
                let id = item.id();
                let pos = self.positions(&item.scope).iter().position(|k| *k == self.anchor(&id)).unwrap_or(usize::MAX);
                (item.scope.clone(), item.parent.is_some(), pos, ranks.get(&id).copied().unwrap_or(usize::MAX))
            });
        }
        for (item, on) in ordered {
            let scope = scope_label(&item.scope);
            let detail = match &item.parent {
                Some(parent) => format!("Shell 扩展 · {scope} · {parent} 子菜单"),
                None if by_label.get(&(&item.scope, &item.label)).copied().unwrap_or(0) > 1 =>
                    format!("Shell 扩展 · {scope} · {}", item.legacy_id),
                None => format!("Shell 扩展 · {scope}"),
            };
            rows.push(Row::new(5, &item.label, detail,
                Widget::Toggle(*on, Action::SetMenuItem(item.clone(), !on))).at(Page::Menu));
            if self.mode == 2 && item.parent.is_none() {
                let id = item.id();
                let detail = format!("{scope} · {} · 调整位置与顺序", label(self.anchor(&id)));
                rows.push(Row::new(5, format!("排列「{}」", item.label), detail,
                    Widget::Link(LumaIcon::Sort, Action::Visit(Page::ExtensionOrder(id, item.label.clone())))).at(Page::Menu));
            }
        }
    }

    pub fn details(&self, page: &Page, id: &str, options: &[(MenuOption, bool)]) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut push = |title: String, detail: String, widget| {
            let mut row = Row::new(5, title, detail, widget).at(page.clone());
            row.id = 235_000_000 + rows.len() as u32 * 8;
            rows.push(row);
        };
        let Some((item, _)) = options.iter().find(|(item, _)| item.parent.is_none() && item.id() == id && self.mode == 2) else {
            push("暂不可排列".into(), "请返回右键菜单，确认处于自定义模式并刷新扩展列表".into(),
                Widget::Button("返回", Action::Back));
            return rows;
        };
        let anchor = self.anchor(id);
        let edit = |change| Action::Arrange(Edit { id: id.into(), anchor: anchor.into(), change });
        let group = self.group(item, options);
        let pos = group.iter().position(|v| v.id() == id).unwrap_or(0);
        push(format!("{} · {}", scope_label(&item.scope), label(anchor)),
            format!("同位置第 {} 项，共 {} 项。菜单缺少目标命令时置底", pos + 1, group.len()), Widget::Info);
        for (up, i, title) in [(true, pos.checked_sub(1), "上移"), (false, Some(pos + 1), "下移")] {
            let adjacent = i.and_then(|i| group.get(i));
            let (detail, widget) = if let Some(other) = adjacent {
                (format!("与「{}」交换位置", other.label),
                 Widget::Button(title, edit(Change::Move { neighbor: other.id(), up })))
            } else {
                (if up { "已是同位置第一项" } else { "已是同位置最后一项" }.into(), Widget::Info)
            };
            push(format!("同组{title}"), detail, widget);
        }
        for key in self.positions(&item.scope) {
            let effect = match key {
                "open_location" | "display" | "personalize" | "settings" => "桌面",
                "group_by" | "paste" | "select_all" | "invert_sel" | "properties" |
                "open_with" | "open_new_tab" | "cut" | "copy" | "zip" | "sendto" | "delete" => "文件管理器",
                _ => "桌面和文件管理器",
            };
            let (detail, widget) = if anchor == key {
                (format!("已选中 · {effect}"), Widget::Info)
            } else {
                (effect.to_owned(), Widget::Button("放在此处", edit(Change::Anchor(key))))
            };
            push(label(key), detail, widget);
        }
        rows
    }
}

// 记录尚未手动排列的一级项，保留以前设置的顺序及未加载的扩展。
pub(super) fn seed_order(menu: &mut Value, options: &[(MenuOption, bool)]) -> std::io::Result<()> {
    let mut order = match menu.get("extension_order") {
        Some(raw) => serde_json::from_value::<Vec<String>>(raw.clone())?,
        None => Vec::new(),
    };
    let mut seen = std::collections::HashSet::new();
    order.retain(|id| seen.insert(id.clone()));
    for (item, _) in options.iter().filter(|(item, _)| item.parent.is_none()) {
        let id = item.id();
        if seen.insert(id.clone()) { order.push(id); }
    }
    menu["extension_order"] = json!(order);
    Ok(())
}

pub(super) fn reload_requested(msg: u32) -> bool {
    static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    msg >= 0xc000 && msg == *MESSAGE.get_or_init(|| unsafe {
        windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(
            windows::core::w!("LumaShell.ReloadFilesConfig"))
    })
}

impl Edit {
    pub fn apply(&self, menu: &mut Value, options: &[(MenuOption, bool)]) -> std::io::Result<()> {
        let stale = || std::io::Error::other("扩展列表或排列已变化，请刷新后重试");
        let layout = Layout::read(Some(menu));
        let (item, _) = options.iter().find(|(i, _)| i.parent.is_none() && i.id() == self.id).ok_or_else(stale)?;
        if layout.mode != 2 || layout.anchor(&self.id) != self.anchor { return Err(stale()); }
        match &self.change {
            Change::Anchor(key) => {
                if !layout.positions(&item.scope).contains(key) { return Err(stale()); }
                seed_order(menu, options)?;
                let anchors = menu.as_object_mut().ok_or_else(stale)?.entry("extension_anchors").or_insert_with(|| json!({}));
                anchors.as_object_mut().ok_or_else(stale)?.insert(self.id.clone(), json!(key));
            }
            Change::Move { neighbor, up } => {
                let group = layout.group(item, options);
                let ids: Vec<_> = group.iter().map(|i| i.id()).collect();
                let pos = ids.iter().position(|id| id == &self.id).ok_or_else(stale)?;
                let adjacent = if *up { pos.checked_sub(1).ok_or_else(stale)? } else { pos + 1 };
                if ids.get(adjacent) != Some(neighbor) { return Err(stale()); }
                seed_order(menu, options)?;
                let mut order: Vec<String> = serde_json::from_value(menu["extension_order"].clone())?;
                let left = order.iter().position(|id| id == &self.id).ok_or_else(stale)?;
                let right = order.iter().position(|id| id == neighbor).ok_or_else(stale)?;
                order.swap(left, right);
                menu["extension_order"] = json!(order);
            }
        }
        Ok(())
    }

    pub fn matches(&self, menu: &Value) -> bool {
        let layout = Layout::read(Some(menu));
        layout.mode == 2 && match &self.change {
            Change::Anchor(key) => layout.anchor(&self.id) == *key,
            Change::Move { neighbor, up } => {
                let find = |key: &str| layout.order.iter().position(|v| v == key);
                matches!((find(&self.id), find(neighbor)), (Some(i), Some(j)) if (i < j) == *up)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<(MenuOption, bool)> {
        let a = MenuOption::new("file", "扩展", "ext:file:alpha");
        vec![
            (a.clone(), true),
            (a.child("子菜单"), true),
            (MenuOption::new("file", "扩展", "ext:file:beta"), false),
            (MenuOption::new("dir", "扩展", "ext:dir:alpha"), true),
            (MenuOption::new("bg", "背景", "ext:bg:other"), true),
        ]
    }

    #[test]
    fn menu_modes_keep_switches_and_show_only_root_arrangement() {
        let options = catalog();
        for (value, index) in [("unknown", 1), ("bottom", 0), ("system", 1), ("custom", 2)] {
            let menu = json!({"extension_layout": value});
            let layout = Layout::read(Some(&menu));
            let Widget::Choices(active, choices) = layout.mode_row().widget else { panic!() };
            assert_eq!(active, index);
            assert_eq!(choices.len(), 3);
            let mut rows = Vec::new();
            layout.add_options(&mut rows, &options);
            assert_eq!(rows.iter().filter(|r| matches!(r.action_ref(), Some(Action::SetMenuItem(..)))).count(), options.len());
            assert_eq!(rows.iter().filter(|r| matches!(r.action_ref(),
                Some(Action::Visit(Page::ExtensionOrder(..))))).count(), if index == 2 { 4 } else { 0 });
        }
        assert_eq!(Layout::read(None).mode, 1);
        let page = Page::ExtensionOrder(options[0].0.id(), "扩展".into());
        assert_eq!(page.parent(), Some(Page::Menu));
    }

    #[test]
    fn menu_positions_cover_desktop_and_files_without_item_leakage() {
        let layout = Layout::read(Some(&json!({"item_order":["copy","open"]})));
        let file = layout.positions("file");
        assert_eq!(&file[..3], &["top", "copy", "open"]);
        assert!(file.contains(&"open_location") && !file.contains(&"settings"));
        let bg = layout.positions("bg");
        assert!(bg.contains(&"view") && bg.contains(&"group_by") && bg.contains(&"display"));
        assert!(!bg.contains(&"cut"));
        assert_eq!(bg.last(), Some(&"bottom"));
        assert_eq!(file.last(), Some(&"bottom"));
    }

    #[test]
    fn menu_moves_reject_stale_neighbors_and_preserve_foreign_fields() {
        let options = catalog();
        let (a, b, d) = (options[0].0.id(), options[2].0.id(), options[3].0.id());
        let mut menu = json!({
            "extension_layout":"custom", "extension_order":[a, "unseen", d],
            "extension_anchors":{"unseen":"copy"}, "disabled_shell_ext_ids":[b], "show_zip":false,
        });
        let step = Edit { id: b.clone(), anchor: "bottom".into(), change: Change::Move { neighbor: a.clone(), up: true } };
        step.apply(&mut menu, &options).unwrap();
        assert!(step.matches(&menu));
        assert_eq!(menu["extension_order"], json!([b, "unseen", d, a, options[4].0.id()]));
        let before = menu.clone();
        assert!(step.apply(&mut menu, &options).is_err());
        assert_eq!(menu, before);
        let set = Edit { id: b.clone(), anchor: "bottom".into(), change: Change::Anchor("open_with") };
        set.apply(&mut menu, &options).unwrap();
        assert!(set.matches(&menu));
        assert_eq!(menu["extension_anchors"]["unseen"], "copy");
        assert_eq!(menu["disabled_shell_ext_ids"], json!([b]));
        assert_eq!(menu["show_zip"], false);
        let before = menu.clone();
        assert!(set.apply(&mut menu, &options).is_err());
        assert_eq!(menu, before);
        menu["extension_layout"] = json!("system");
        assert!(step.apply(&mut menu, &options).is_err());
    }
}

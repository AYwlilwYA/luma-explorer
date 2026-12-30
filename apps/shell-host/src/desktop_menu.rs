use platform_win32::ShellMenuEntry;
use shell_protocol::menu_policy::{MenuOption, arrange_menu};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum DesktopItem {
    View,
    Sort,
    Refresh,
    New,
    Terminal,
    Display,
    Personalize,
    Settings,
    Open,
    OpenLocation,
    CopyPath,
    Rename,
    Extension(ShellMenuEntry),
}

use DesktopItem::*;

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub item: DesktopItem,
    before: bool,
}

pub(super) type Viewport = luma_ui::menu_viewport::MenuViewport<Row>;

const BACKGROUND: &[(&str, bool, DesktopItem)] = &[
    ("view", false, View),
    ("sort", false, Sort),
    ("refresh", false, Refresh),
    ("new_menu", true, New),
    ("open_terminal", false, Terminal),
    ("display", true, Display),
    ("personalize", false, Personalize),
    ("settings", false, Settings),
];
const FILE: &[(&str, bool, DesktopItem)] = &[
    ("open", false, Open),
    ("open_location", false, OpenLocation),
    ("copy_path", false, CopyPath),
    ("rename", false, Rename),
];

// 打开时固定动作与分隔，热加载仅影响下一次菜单。
pub(super) fn build(prefs: &serde_json::Value, entries: Vec<ShellMenuEntry>, scope: &str) -> Viewport {
    let mut entries = crate::filter_shared_context_menu_exts(prefs, entries, scope);
    let source = if scope == "bg" {
        entries.retain(|e| !e.id.eq_ignore_ascii_case("ext:lumaterminal"));
        BACKGROUND
    } else {
        FILE
    };
    let builtins = source.iter().map(|(key, before, _)| (*key, *before)).collect::<Vec<_>>();
    let extensions = entries.iter().map(|e| {
        (MenuOption::new(scope, &e.label, &e.id).id(), e.placement.clone())
    }).collect::<Vec<_>>();
    let cm = prefs.get("context_menu").unwrap_or(prefs);
    let layout = match cm.get("extension_layout").and_then(|v| v.as_str()) {
        Some("system") => "system",
        Some("custom") => "custom",
        _ => "bottom",
    };
    let order: Vec<String> = cm.get("extension_order")
        .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let anchors = cm.get("extension_anchors")
        .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let sorted = arrange_menu(&builtins, &extensions, layout, &order, &anchors);
    #[cfg(not(test))]
    platform_win32::log_input_event("menu", &format!(
        "desktop scope={scope} layout={layout} rows={} extensions={}", sorted.len(), entries.len()
    ));
    sorted.into_iter().map(|(ext, index, before)| Row {
        item: if ext { Extension(entries[index].clone()) } else { source[index].2.clone() },
        before,
    }).collect::<Vec<_>>().into()
}

pub(super) fn fit(rows: &mut Viewport, space: f32) {
    // 用零行净边距推导滚动步长。
    rows.fit(space, 0, |n| if n == 0 {
        2. * gpu_raw::CTX_MENU_PAD_DIP - gpu_raw::CTX_MENU_ROW_GAP_DIP
    } else {
        gpu_raw::compute_context_menu_height_dip(n)
    });
}

pub(super) fn separator_at(rows: &Viewport, index: usize, y: f32) -> bool {
    let stride = gpu_raw::CTX_MENU_ROW_H_DIP + gpu_raw::CTX_MENU_ROW_GAP_DIP;
    rows.get(index + 1).is_some_and(|r| r.before)
        && y >= gpu_raw::CTX_MENU_PAD_DIP + index as f32 * stride + gpu_raw::CTX_MENU_ROW_H_DIP
}

pub(super) fn labels(rows: &[Row], truncate: fn(&str, usize) -> String) -> Vec<String> {
    rows.iter().enumerate().map(|(index, row)| {
        let mut label = match &row.item {
            View => "查看  ▸".into(),
            Sort => "排序方式  ▸".into(),
            Refresh => "刷新\tF5".into(),
            New => "新建  ▸".into(),
            Terminal => "在终端中打开".into(),
            Display => "显示设置".into(),
            Personalize => "个性化".into(),
            Settings => "Luma 设置".into(),
            Open => "打开".into(),
            OpenLocation => "打开文件所在位置".into(),
            CopyPath => "复制路径".into(),
            Rename => "重命名\tF2".into(),
            Extension(e) => truncate(&e.label.replace(['\x1f', '\r', '\n', '\t'], " "), 22),
        };
        if index != 0 && row.before { label.insert(0, '\x1f'); }
        label
    }).collect()
}

pub(super) fn open_terminal() {
    crate::launch_placement::open_project_terminal(&platform_win32::user_desktop_dir());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(verb: &str) -> ShellMenuEntry {
        ShellMenuEntry {
            id: format!("ext:{verb}"),
            label: "同名".into(),
            command: format!("command-{verb}"),
            placement: Default::default(),
        }
    }

    #[test]
    fn native_entry_survives_disabled_extensions() {
        let rows = build(&json!({"load_shell_extensions":false}), vec![entry("x")], "bg");
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[4].item, Terminal);
        let all = build(&json!({}), vec![entry("LumaTerminal"), entry("x")], "bg");
        assert_eq!(all.len(), 9);
        assert_eq!(all[8].item, Extension(entry("x")));
    }

    #[test]
    fn system_top_moves_submenus_and_keeps_separator_noninteractive() {
        let mut ext = entry("abc");
        ext.placement.anchor = "top".into();
        ext.placement.after = true;
        let rows = build(&json!({"context_menu":{"extension_layout":"system"}}), vec![ext.clone()], "bg");
        assert_eq!(rows[0].item, Extension(ext));
        assert_eq!(rows[1].item, View);
        assert_eq!(rows[4].item, New);
        let captions=labels(&rows, |s,_|s.into());
        assert!(captions.iter().any(|s|s.ends_with("刷新\tF5")));
        assert!(captions.iter().any(|s|s.ends_with("Luma 设置")));
        assert_eq!(labels(&rows, |s, _| s.into())[1], "\x1f查看  ▸");
        let y = gpu_raw::CTX_MENU_PAD_DIP + gpu_raw::CTX_MENU_ROW_H_DIP;
        assert!(!separator_at(&rows, 0, y - 1.));
        assert!(separator_at(&rows, 0, y + 1.));
    }

    #[test]
    fn custom_anchor_preserves_same_label_actions_and_scope() {
        let mut prefs = json!({"extension_layout":"custom",
            "extension_order":["menu:file:verb:b","menu:file:verb:a"],
            "extension_anchors":{"menu:file:verb:a":"rename","menu:file:verb:b":"rename"}});
        let rows = build(&prefs, vec![entry("a"),entry("b")], "file");
        let dirs = build(&prefs, vec![entry("a"),entry("b")], "dir");
        assert_eq!(dirs[3].item, Rename);
        prefs["disabled_shell_ext_ids"] = json!(["menu:file:verb:b"]);
        let next = build(&prefs, vec![entry("a"),entry("b")], "file");
        assert_eq!(next[3].item, Extension(entry("a")));
        assert_eq!(rows[3].item, Extension(entry("b")));
        assert_eq!(rows[4].item, Extension(entry("a")));
        assert_eq!(rows[5].item, Rename);
    }

    #[test]
    fn scroll_and_keyboard_address_the_visible_command() {
        let entries = (0..40).map(|n| entry(&n.to_string())).collect();
        let mut rows = build(&json!({}), entries, "file");
        fit(&mut rows, gpu_raw::compute_context_menu_height_dip(5));
        assert_eq!(rows.len(), 5);
        assert!(rows.wheel(-120));
        assert_eq!(rows[0].item, Rename);
        assert_eq!(rows.navigate(0x23, None, 0), Some(4));
        assert_eq!(rows[4].item, Extension(entry("39")));
        assert_eq!(rows.navigate(0x24, None, 0), Some(0));
        assert_eq!(rows[0].item, Open);
    }
}

use serde::{Deserialize, Serialize};

pub const FILES_INDEX: &str = "menu-files-index.json";
pub const DESKTOP_INDEX: &str = "menu-desktop-index.json";

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct MenuOption {
    pub scope: String,
    pub label: String,
    pub parent: Option<String>,
    pub legacy_id: String,
}

pub fn clean(label: &str) -> String {
    let mut label = label.trim().trim_end_matches('▸').trim().to_owned();
    // 隐去压缩菜单中的动态文件名
    while let Some(start) = label.find('"') {
        let Some(len) = label[start + 1..].find('"') else {
            break;
        };
        let end = start + 1 + len;
        let suffix = label[start + 1..end]
            .rsplit_once('.')
            .filter(|(_, ext)| ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
            .map(|(_, ext)| format!(".{ext}"))
            .unwrap_or_default();
        label.replace_range(start..=end, &format!("〈名称〉{suffix}"));
    }
    label
}

pub fn key(scope: &str, label: &str) -> String {
    format!("ext:{scope}:{}", clean(label).to_ascii_lowercase())
}

pub fn child_key(scope: &str, parent: &str, label: &str) -> String {
    format!(
        "{}\t{}",
        key(scope, parent),
        clean(label).to_ascii_lowercase()
    )
}

impl MenuOption {
    pub fn new(scope: &str, label: &str, legacy: &str) -> Self {
        Self {
            scope: scope.into(),
            label: clean(label),
            parent: None,
            legacy_id: clean(legacy),
        }
    }
    pub fn child(&self, label: &str) -> Self {
        Self {
            scope: self.scope.clone(),
            label: clean(label),
            parent: Some(self.label.clone()),
            legacy_id: self.legacy_id.clone(),
        }
    }
    pub fn id(&self) -> String {
        let source = self.legacy_id.to_ascii_lowercase();
        let identity = if let Some(verb) = source.strip_prefix("ext:") {
            format!(
                "verb:{}",
                verb.strip_prefix(&format!("{}:", self.scope))
                    .unwrap_or(verb)
            )
        } else if source.is_empty() {
            format!(
                "label:{}",
                self.parent
                    .as_ref()
                    .unwrap_or(&self.label)
                    .to_ascii_lowercase()
            )
        } else {
            source
        };
        let root = format!("menu:{}:{}", self.scope, identity);
        if self.parent.is_some() {
            format!("{root}\t{}", self.label.to_ascii_lowercase())
        } else {
            root
        }
    }
    pub fn matches(&self, value: &str) -> bool {
        if self.id().eq_ignore_ascii_case(value) {
            return true;
        }
        if let Some(parent) = &self.parent {
            return child_key(&self.scope, parent, &self.label).eq_ignore_ascii_case(value);
        }
        key(&self.scope, &self.label).eq_ignore_ascii_case(value)
            || (self.parent.is_none()
                && (self.label.eq_ignore_ascii_case(value)
                    || (!self.legacy_id.is_empty() && self.legacy_id.eq_ignore_ascii_case(value))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_label_verbs_and_children_are_independent() {
        let first = MenuOption::new("file", "打开", "ext:file:alpha");
        let second = MenuOption::new("file", "打开", "ext:file:beta");
        assert_ne!(first.id(), second.id());
        assert!(!first.matches(&second.id()));
        assert_ne!(first.child("预览").id(), second.child("预览").id());
        assert_eq!(
            first.id(),
            MenuOption::new("file", "Open", "ext:alpha").id()
        );
        assert!(first.matches("ext:file:打开"));
    }

    #[test]
    fn distinguishes_scope_and_submenu() {
        let folder = MenuOption::new("dir", "7-Zip ▸", "icom:7-zip");
        assert!(folder.matches("ext:dir:7-ZIP"));
        assert!(folder.matches("ICOM:7-ZIP"));
        assert!(!folder.matches("ext:file:7-zip"));
        let child = folder.child("压缩到 \"alpha.7z\"");
        assert_eq!(child.id(), folder.child("压缩到 \"beta.7z\"").id());
        assert!(!child.matches("ext:dir:7-zip"));
        assert_ne!(child.id(), folder.child("压缩到 \"alpha.zip\"").id());
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(default)]
pub struct MenuPlacement {
    pub before: bool,
    pub after: bool,
    pub anchor: String,
    pub next_anchors: Vec<String>,
    pub app: Option<(String, String)>,
}

// 返回扩展标记、原始索引和行前分隔标记，保持命中与绘制使用同一顺序。
pub fn arrange_menu(
    builtins: &[(&str, bool)],
    extensions: &[(String, MenuPlacement)],
    layout: &str,
    order: &[String],
    anchors: &std::collections::HashMap<String, String>,
) -> Vec<(bool, usize, bool)> {
    let mut rows = Vec::with_capacity(builtins.len() + extensions.len());
    let mut pending = false;
    let mut push = |ext, index, before, after| {
        rows.push((ext, index, !rows.is_empty() && (pending || before)));
        pending = after;
    };
    if !matches!(layout, "system" | "custom") || extensions.is_empty() {
        for (i, &(_, sep)) in builtins.iter().enumerate() {
            push(false, i, sep, false);
        }
        for (i, (_, pos)) in extensions.iter().enumerate() {
            push(true, i, i == 0 || pos.before, pos.after);
        }
        return rows;
    }
    let mut slots = vec![Vec::new(); builtins.len() + 1];
    let custom = layout == "custom";
    for (i, (id, pos)) in extensions.iter().enumerate() {
        let anchor = if custom { anchors.get(id).map_or("bottom", String::as_str) } else { &pos.anchor };
        let slot = match anchor {
            "top" => 0,
            "" | "bottom" => builtins.len(),
            key => builtins.iter().position(|row| row.0 == key)
                .or_else(|| if custom { None } else {
                    pos.next_anchors.iter().find_map(|next| builtins.iter().position(|row| row.0 == next))
                }).unwrap_or(builtins.len()),
        };
        slots[slot].push(i);
    }
    if custom && !order.is_empty() {
        let ranks: std::collections::HashMap<_,_> = order.iter().enumerate().rev()
            .map(|(rank, id)| (id.as_str(), rank)).collect();
        for slot in &mut slots {
            slot.sort_by_key(|&i| ranks.get(extensions[i].0.as_str()).copied().unwrap_or(usize::MAX));
        }
    }
    for (slot, indexes) in slots.iter().enumerate() {
        let line = builtins.get(slot).is_none_or(|b| b.1);
        for (n, &index) in indexes.iter().enumerate() {
            let meta = &extensions[index].1;
            push(true, index, meta.before || (n == 0 && line), meta.after);
        }
        if slot < builtins.len() {
            push(false, slot, line && indexes.is_empty(), false);
        }
    }
    rows
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use std::collections::HashMap;
    #[test]
    fn placement_uses_visible_anchors_and_keeps_action_indices() {
        let commands = [("open",false), ("cut",true), ("copy",false)];
        let exts = [("a","copy"), ("b","top"), ("c","hidden"), ("d","cut")].map(|(id, anchor)|
            (id.to_owned(), MenuPlacement { anchor: anchor.into(), ..Default::default() }));
        let empty = HashMap::new();
        let system = arrange_menu(&commands, &exts, "system", &[], &empty);
        assert_eq!(system, [(true,1,false),(false,0,false),(true,3,true),(false,1,false),
            (true,0,false),(false,2,false),(true,2,true)]);
        let anchors = HashMap::from([("b".into(),"copy".into()),("a".into(),"copy".into())]);
        let custom = arrange_menu(&commands, &exts, "custom", &["d".into(),"b".into()], &anchors);
        assert_eq!(custom, [(false,0,false),(false,1,true),(true,1,false),(true,0,false),
            (false,2,false),(true,3,true),(true,2,false)]);
        assert_eq!(arrange_menu(&commands, &exts, "unknown", &[], &anchors),
            arrange_menu(&commands, &exts, "bottom", &[], &empty));
    }

    #[test]
    fn menu_hidden_anchor_uses_next_visible_shell_neighbor() {
        let extensions=[("a".into(),MenuPlacement{anchor:"run_as_admin".into(),
            next_anchors:vec!["open_with".into(),"sendto".into()],..Default::default()})];
        let rows=arrange_menu(&[("open",false),("sendto",false)],&extensions,"system",&[],&HashMap::new());
        assert_eq!(rows,[(false,0,false),(true,0,false),(false,1,false)]);
    }

    #[test]
    fn adjacent_breaks_coalesce_without_creating_clickable_rows() {
        let entries = ["a","b"].map(|id| (id.into(), MenuPlacement {
            before:true, after:true, anchor:"top".into(), ..Default::default()
        }));
        for layout in ["bottom","system","custom"] {
            assert_eq!(arrange_menu(&[], &entries, layout, &[], &Default::default()),
                [(true,0,false),(true,1,true)]);
        }
        assert_eq!(arrange_menu(&[("open",true)], &entries, "system", &[], &Default::default()),
            [(true,0,false),(true,1,true),(false,0,true)]);
    }
}

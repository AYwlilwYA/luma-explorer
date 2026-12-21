use super::*;
use targets::{SYSTEM_TARGETS, search_system_targets};

fn categories() -> &'static Vec<&'static str> {
    static SECTIONS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    SECTIONS.get_or_init(|| {
        let mut names = vec!["更多系统选项"];
        for t in SYSTEM_TARGETS.iter().skip(2) {
            if !names.contains(&t.category) {
                names.push(t.category);
            }
        }
        names
    })
}

pub(super) fn category(i: usize) -> &'static str {
    categories().get(i).copied().unwrap_or("更多系统选项")
}

fn target(i: usize) -> Row {
    let t = SYSTEM_TARGETS[i];
    let detail = if t.note.is_empty() {
        t.category.into()
    } else {
        format!("{}  ·  {}", t.category, t.note)
    };
    let mut row = Row::new(
        HOME,
        t.title,
        detail,
        Widget::Button(t.source, Action::External(i)),
    )
    .at(Page::SystemCatalog(0));
    row.id = 210_000_000 + i as u32 * 8;
    row
}

pub(super) fn rows(n: usize) -> Vec<Row> {
    if n == 0 {
        let mut items = Vec::new();
        for (i, &name) in categories().iter().enumerate().skip(1) {
            let hints = SYSTEM_TARGETS
                .iter()
                .filter(|t| t.category == name)
                .take(3)
                .map(|t| t.title)
                .collect::<Vec<_>>()
                .join("、");
            let mut row = Row::new(
                HOME,
                name,
                hints,
                Widget::Link(LumaIcon::Settings, Action::Visit(Page::SystemCatalog(i))),
            );
            row.id = 220_000_000 + i as u32 * 8;
            items.push(row);
        }
        items.extend([target(0), target(1)]);
        return items;
    }
    SYSTEM_TARGETS
        .iter()
        .enumerate()
        .filter(|(_, t)| t.category == category(n))
        .map(|(i, _)| target(i))
        .collect()
}

pub(super) fn append_results(query: &str, rows: &mut Vec<Row>, found: &mut Vec<usize>) {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return;
    }
    let explicit = ["控制面板", "windows", "ms-settings:", "microsoft."]
        .iter()
        .any(|key| q.contains(key));
    for i in search_system_targets(query) {
        let t = SYSTEM_TARGETS[i];
        if !explicit
            && found.iter().any(|&id| {
                rows[id].title == t.title
                    || (matches!(rows[id].action_ref(), Some(Action::Visit(Page::Wifi)))
                        && t.title == "无线网络")
                    || (matches!(rows[id].action_ref(), Some(Action::Visit(Page::SavedWifi)))
                        && t.title == "管理已知网络")
            })
        {
            continue;
        }
        found.push(rows.len());
        rows.push(target(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_reaches_every_route_once_and_never_dispatches_on_navigation() {
        let mut ids = Vec::new();
        for row in rows(0) {
            match row.action().unwrap() {
                Action::External(i) => ids.push(i),
                Action::Visit(Page::SystemCatalog(n)) => {
                    for entry in rows(n) {
                        let Some(Action::External(i)) = entry.action() else {
                            panic!()
                        };
                        ids.push(i);
                    }
                }
                _ => panic!(),
            }
        }
        ids.sort();
        assert_eq!(ids, (0..SYSTEM_TARGETS.len()).collect::<Vec<_>>());
        let mut rows = vec![Row::new(
            7,
            "Wi-Fi",
            "",
            Widget::Link(LumaIcon::Wifi, Action::Visit(Page::Wifi)),
        )];
        let mut found = vec![0];
        append_results("wi-fi", &mut rows, &mut found);
        assert_eq!(found[0], 0);
        assert!(!rows.iter().any(|r| r.title == "无线网络"));
        eprintln!(
            "settings categories={} destinations={}",
            categories().len() - 1,
            ids.len()
        );
    }
}

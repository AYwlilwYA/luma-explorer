use super::*;
use std::cmp::{Ordering, Reverse};
use sys_backend::InstalledAppEntry as App;
use windows::{Win32::UI::Shell::StrCmpLogicalW, core::HSTRING};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Field {
    #[default]
    Name,
    Date,
    Size,
    Publisher,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Order {
    field: Field,
    descending: bool,
}

// 文本排序使用系统的自然数字比较。
struct Text(HSTRING);
impl Ord for Text {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe { StrCmpLogicalW(&self.0, &other.0) }.cmp(&0)
    }
}
impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}
impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool { self.cmp(other).is_eq() }
}
impl Eq for Text {}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Rank<T> {
    Asc(T),
    Desc(Reverse<T>),
    Missing,
}

fn text(value: &str) -> Option<Text> {
    let label = value.trim();
    (!label.is_empty()).then(|| Text(HSTRING::from(label)))
}

pub(super) fn date(value: u32) -> String {
    format!("{:04}-{:02}-{:02}", value / 10000, value / 100 % 100, value % 100)
}

pub(super) fn size(kib: u32) -> String {
    match kib {
        0..1024 => format!("{kib} KB"),
        1024..1048576 => format!("{:.1} MB", kib as f64 / 1024.),
        _ => format!("{:.2} GB", kib as f64 / 1048576.),
    }
}

impl Order {
    fn rank<T>(self, value: Option<T>) -> Rank<T> {
        match value {
            Some(v) if self.descending => Rank::Desc(Reverse(v)),
            Some(v) => Rank::Asc(v),
            None => Rank::Missing,
        }
    }

    pub(super) fn apply(self, apps: &mut [App]) {
        match self.field {
            Field::Name => apps.sort_by_cached_key(|a| self.rank(text(&a.name))),
            Field::Date => apps.sort_by_cached_key(|a| (self.rank(a.install_date), text(&a.name))),
            Field::Size => apps.sort_by_cached_key(|a| (self.rank(a.estimated_kib), text(&a.name))),
            Field::Publisher => apps.sort_by_cached_key(|a| (self.rank(text(&a.publisher)), text(&a.name))),
        }
        if std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1") {
            eprintln!("settings installed sort={:?} descending={} count={}", self.field, self.descending, apps.len());
        }
    }

    fn choose(self, field: Field) -> Self {
        if field == self.field { self }
        else { Self { field, descending: matches!(field, Field::Date | Field::Size) } }
    }

    pub(super) fn detail(self, app: &App) -> String {
        let mut parts = Vec::with_capacity(4);
        let publisher = app.publisher.trim();
        let date = app.install_date.map(date);
        let size = app.estimated_kib.map(|n| format!("约 {}", size(n)));
        if self.field == Field::Date {
            parts.push(date.as_deref().unwrap_or("日期未知"));
        }
        if self.field == Field::Size {
            parts.push(size.as_deref().unwrap_or("大小未知"));
        }
        if !publisher.is_empty() { parts.push(publisher); }
        else if self.field == Field::Publisher { parts.push("发布者未知"); }
        if !app.version.is_empty() { parts.push(&app.version); }
        if self.field != Field::Date && let Some(v) = date.as_deref() { parts.push(v); }
        if self.field != Field::Size && let Some(v) = size.as_deref() { parts.push(v); }
        if parts.is_empty() { "查看应用信息".into() } else { parts.join("   ·   ") }
    }

    pub(super) fn controls(self, count: usize) -> [Row; 2] {
        use Field::*;
        let fields = [(Name, "名称"), (Date, "安装日期"), (Size, "占用大小"), (Publisher, "发布者")];
        let choices = fields.into_iter().map(|(field, label)| (label, Action::SortApps(self.choose(field)))).collect();
        let directions = [("升序", false), ("降序", true)].into_iter()
            .map(|(label, descending)| (label, Action::SortApps(Self { descending, ..self }))).collect();
        let subtitle = match self.field {
            Name => "按应用名称排列",
            Date => "应用登记日期，未知置后",
            Size => "应用登记的估算值，未知置后",
            Publisher => "未提供发布者的应用置后",
        };
        let mut field = Row::new(2, "排序方式", format!("{count} 个应用"), Widget::Choices(self.field as usize, choices)).at(Page::Installed);
        let mut direction = Row::new(2, "排列顺序", subtitle, Widget::Choices(usize::from(self.descending), directions)).at(Page::Installed);
        field.id = 99_999_960;
        direction.id = 99_999_976;
        [field, direction]
    }
}

pub(super) fn is_control(row: &Row) -> bool {
    matches!(&row.widget, Widget::Choices(_, options) if matches!(options.first(), Some((_,Action::SortApps(_)))))
}

// 已安装页的搜索先列出应用，保留后面的全局设置结果。
pub(super) fn group_results(rows: &mut Vec<Row>, found: &mut Vec<usize>, order: Order) {
    let mut apps = Vec::new();
    found.retain(|&i| {
        if matches!(rows[i].page, Page::App(..)) { apps.push(i); false } else { true }
    });
    if apps.is_empty() { return; }
    apps.sort_unstable();
    let first = rows.len();
    rows.extend(order.controls(apps.len()));
    found.splice(0..0, (first..first + 2).chain(apps));
}

#[cfg(test)]
mod tests {
    use super::*;
    use Field::*;

    fn fixture() -> Vec<App> {
        [("App10", "Alpha", Some(20250117), Some(7)),
         ("App2", "Beta", Some(20240229), Some(1153433)),
         ("App1", " ", None, None)]
            .into_iter().map(|(name, publisher, install_date, estimated_kib)| App {
                name: name.into(), publisher: publisher.into(), install_date, estimated_kib,
                ..Default::default()
            }).collect()
    }

    #[test]
    fn app_order_is_natural_numeric_and_unknown_last_both_ways() {
        for (field, ascending, descending) in [
            (Name, ["App1","App2","App10"], ["App10","App2","App1"]),
            (Publisher, ["App10","App2","App1"], ["App2","App10","App1"]),
            (Date, ["App2","App10","App1"], ["App10","App2","App1"]),
            (Size, ["App10","App2","App1"], ["App2","App10","App1"]),
        ] {
            for (descending, expected) in [(false, ascending), (true, descending)] {
                let mut items = fixture();
                Order { field, descending }.apply(&mut items);
                assert_eq!(items.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), expected);
            }
        }
    }

    #[test]
    fn sort_uses_current_key_on_refresh_and_exposes_numeric_metadata() {
        let order = Order::default().choose(Size);
        assert!(order.descending && order.choose(Date).descending);
        assert!(!order.choose(Publisher).descending);
        let mut items = fixture();
        order.apply(&mut items);
        assert!(order.detail(&items[0]).starts_with("约 1.10 GB"));
        assert!(order.detail(&items[0]).contains("2024-02-29"));
        assert!(order.detail(&items[2]).starts_with("大小未知"));
        items[2].estimated_kib = Some(2_097_152);
        order.apply(&mut items);
        assert_eq!(items[0].name, "App1");
    }

    #[test]
    fn sort_controls_keep_equal_values_stable_and_direction_independent() {
        let mut apps = fixture();
        apps[0].estimated_kib = apps[1].estimated_kib;
        let key = Page::app(&apps[0]);
        let by_size = Order::default().choose(Size);
        let [field, direction] = by_size.controls(apps.len());
        let Widget::Choices(2, fields) = field.widget else { panic!() };
        let Widget::Choices(1, directions) = direction.widget else { panic!() };
        assert_eq!(fields.len(), 4);
        assert_eq!(directions.len(), 2);
        let Action::SortApps(asc) = &directions[0].1 else { panic!() };
        assert_eq!(*asc, Order { field: Size, descending: false });
        for order in [by_size, *asc] {
            order.apply(&mut apps);
            assert_eq!(apps[0].name, "App2");
            assert_eq!(Page::app(&apps[1]), key);
        }
    }

    #[test]
    fn search_reapplies_app_order_and_keeps_other_matches() {
        let order = Order::default().choose(Date);
        let mut items = fixture();
        order.apply(&mut items);
        let mut rows = vec![Row::new(2, "其他设置", "", Widget::Info)];
        rows.extend(items.iter().map(|a| Row::new(2, &a.name, "", Widget::Info).at(Page::app(a))));
        let mut found = vec![3,0,2,1];
        group_results(&mut rows, &mut found, order);
        assert!(is_control(&rows[found[0]]) && is_control(&rows[found[1]]));
        assert_eq!(&found[2..], &[1,2,3,0]);
    }
}

use crate::state::*;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::HashMap, path::Path};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub visible_cols: VisibleColumns,
    pub col_widths: DetailsColumnWidths,
    pub column_order: Vec<String>,
    pub extra_columns: Vec<String>,
    pub extra_col_widths: HashMap<String, f32>,
    #[serde(default)]
    pub property_sort:Option<(String,bool)>,
    pub sort: SortField,
    pub asc: bool,
    pub group_by: GroupByField,
}
impl Layout {
    pub fn capture(s: &LumaFilesState) -> Self {
        Self {
            visible_cols: s.visible_cols,
            col_widths: s.col_widths,
            column_order: s.column_order.clone(),
            extra_columns: s.extra_columns.clone(),
            extra_col_widths: s.extra_col_widths.clone(),
            property_sort:s.current_tab().active().property_sort.clone(),
            sort: s.sort_field,
            asc: s.sort_asc,
            group_by: s.group_by,
        }
    }
    fn apply(self, s: &mut LumaFilesState) {
        s.visible_cols = self.visible_cols;
        s.col_widths = self.col_widths;
        s.column_order = self.column_order;
        s.extra_columns = self.extra_columns;
        s.extra_col_widths = self.extra_col_widths;
        s.sort_field = self.sort;
        s.sort_asc = self.asc;
        s.group_by = self.group_by;
        s.collapsed_groups.clear();
        s.invalidate_layouts();
        let id = s.current_tab().active_pane;
        let mut rows = std::mem::take(&mut s.current_tab_mut().pane_mut(id).entries);
        let path=&s.current_tab().active().current_path;
        if crate::state::gallery_page(path).is_none() && !path.eq_ignore_ascii_case("shell:Home") {s.sort_rows(&mut rows);}
        let property_sort=self.property_sort.filter(|(key,_)|matches!(key.as_str(),"System.FileExtension"|"System.DateCreated")||s.extra_columns.contains(key));
        let pane = s.current_tab_mut().pane_mut(id);
        pane.entries = rows;
        pane.property_sort=property_sort;
        pane.apply_property_sort();
        pane.size_requests.clear();
    }
    fn for_template(mut self, t: Option<FolderTemplate>) -> Self {
        self.property_sort=None;
        use FolderTemplate::*;
        if self.extra_columns.is_empty() && self.column_order.is_empty() {
            self.extra_columns = match t {
                Some(Pictures) => vec!["System.Image.Dimensions", "System.Photo.DateTaken"],
                Some(Music) => vec![
                    "System.Music.Artist",
                    "System.Music.AlbumTitle",
                    "System.Media.Duration",
                ],
                Some(Videos) => vec![
                    "System.Media.Duration",
                    "System.Video.FrameWidth",
                    "System.Video.FrameHeight",
                ],
                Some(Documents) => vec!["System.Author"],
                _ => vec![],
            }
            .into_iter()
            .map(str::to_owned)
            .collect();
        }
        if t == Some(Downloads) {
            self.sort = SortField::Modified;
            self.asc = false;
            self.group_by = GroupByField::Modified;
        }
        self
    }
}
#[derive(Default)]
pub struct Layouts {
    pub defaults: Option<Layout>,
    pub dirs: HashMap<String, Layout>,
    pub templates: HashMap<FolderTemplate, Layout>,
    pub current: Option<(u64, PaneId, String, Option<FolderTemplate>)>,
}
impl LumaFilesState {
    pub fn sync_directory_layout(&mut self) -> bool {
        let tab = self.current_tab();
        let pane = tab.active();
        let t = self.local_template(pane);
        let scope = (
            tab.id,
            tab.active_pane,
            normalize_path_key(&pane.current_path),
            t,
        );
        if self.layouts.current.as_ref() == Some(&scope) {
            return false;
        }
        let Some(default) = self.layouts.defaults.clone() else {
            return false;
        };
        let layout = t
            .and_then(|template| {
                self.layouts
                    .dirs
                    .get(&scope.2)
                    .or_else(|| self.layouts.templates.get(&template))
            })
            .cloned()
            .unwrap_or_else(|| default.for_template(t));
        self.layouts.current = Some(scope);
        let changed = self.extra_columns != layout.extra_columns;
        layout.apply(self);
        changed
    }
    pub fn save_directory_layout(&mut self, edit: impl FnOnce(&mut Layout)) -> bool {
        let mut layout = Layout::capture(self);
        edit(&mut layout);
        let pane = self.current_tab().active();
        if self.local_template(pane).is_none() {
            return true;
        }
        let key = normalize_path_key(&pane.current_path);
        let ok = crate::config::update_views(|store| {
            store.layouts.insert(key.clone(), layout.clone());
        });
        if ok {
            self.layouts.dirs.insert(key, layout);
        }
        ok
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pin {
    pub path: String,
    pub file: bool,
}
impl Pin {
    fn place(&self) -> SidebarPlace {
        let label = Path::new(&self.path)
            .file_name()
            .unwrap_or(self.path.as_ref())
            .to_string_lossy()
            .into_owned();
        SidebarPlace {
            label,
            path: self.path.clone(),
            is_drive: false,
            free_hint: String::new(),
            used_ratio: 0.,
        }
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct QuickConfig {
    #[serde(default)]
    pub gallery_roots: Vec<String>,
    #[serde(default)]
    pub hidden_recent: Vec<String>,
    pub pins: Vec<Pin>,
    pub hidden: Vec<String>,
    pub order: Vec<String>,
}
impl QuickConfig {
    pub fn has_gallery_root(&self, path: &str) -> bool {
        let key = normalize_path_key(path);
        self.gallery_roots.iter().any(|v| normalize_path_key(v) == key)
    }

    // 按菜单打开时的动作执行，另一窗口已完成同一操作时不反向切换。
    pub fn set_gallery_root(&mut self, path: String, add: bool) -> bool {
        if self.has_gallery_root(&path) == add { return false; }
        if add {
            self.gallery_roots.push(path);
        } else {
            let key = normalize_path_key(&path);
            self.gallery_roots.retain(|v| normalize_path_key(v) != key);
        }
        true
    }

    pub fn toggle(&mut self, pin: Pin, remove: bool) {
        let key = normalize_path_key(&pin.path);
        self.hidden.retain(|k| k != &key);
        self.order.retain(|k| k != &key);
        self.pins.retain(|p| normalize_path_key(&p.path) != key);
        if remove {
            self.hidden.push(key)
        } else {
            self.order.insert(0, key);
            self.pins.insert(0, pin)
        }
    }
    pub fn file(&self, path: &str) -> bool {
        self.pins
            .iter()
            .any(|p| p.file && p.path.eq_ignore_ascii_case(path))
    }
}
#[derive(Default)]
pub struct Quick {
    pub config: QuickConfig,
    pub known: Vec<SidebarPlace>,
    pub rows: Vec<RefCell<luma_ui::SideNavRow>>,
    pub last_visited: Option<String>,
    pub visits: Vec<(String, u32)>,
    pub frequent: Vec<String>,
    pub dragging: Option<(String, f32, f32, bool)>,
    pub drop_at: Option<usize>,
}
impl LumaFilesState {
    pub fn is_pinned(&self, path: &str) -> bool {
        self.sidebar_places
            .iter()
            .any(|p| normalize_path_key(&p.path) == normalize_path_key(path))
            && !self
                .quick
                .frequent
                .iter()
                .any(|p| p.eq_ignore_ascii_case(path))
    }
    pub fn rebuild_quick(&mut self) {
        let q = &mut self.quick;
        let cfg = &q.config;
        let mut seen = std::collections::HashSet::new();
        let mut places: Vec<_> = cfg
            .pins
            .iter()
            .map(Pin::place)
            .chain(q.known.iter().cloned())
            .filter(|p| {
                let key = normalize_path_key(&p.path);
                !cfg.hidden.contains(&key) && seen.insert(key)
            })
            .collect();
        places.sort_by_cached_key(|p| {
            cfg.order
                .iter()
                .position(|k| k == &normalize_path_key(&p.path))
                .unwrap_or(usize::MAX)
        });
        q.frequent.clear();
        if !self.hide_recent {
            for (path, n) in &q.visits {
                let key = normalize_path_key(path);
                if *n >= 2 && !cfg.hidden.contains(&key) && seen.insert(key) {
                    q.frequent.push(path.clone());
                    let mut place = Pin {
                        path: path.clone(),
                        file: false,
                    }
                    .place();
                    place.label = format!("常用 · {}", place.label);
                    places.push(place);
                    if q.frequent.len() == 4 {
                        break;
                    }
                }
            }
        }
        q.rows.resize_with(places.len(), Default::default);
        self.sidebar_places = places;
        self.invalidate_layouts();
    }
    pub fn visit_quick(&mut self, path: String) {
        let key = normalize_path_key(&path);
        if self.quick.last_visited.as_ref() == Some(&key) {
            return;
        }
        self.quick.last_visited = Some(key);
        if self.hide_recent || !Path::new(&path).is_absolute() {
            return;
        }
        let q = &mut self.quick;
        let count = q
            .visits
            .iter()
            .position(|(p, _)| p.eq_ignore_ascii_case(&path))
            .map(|i| q.visits.remove(i).1)
            .unwrap_or(0);
        q.visits.insert(0, (path, count.saturating_add(1)));
        q.visits.sort_by_key(|p| std::cmp::Reverse(p.1));
        q.visits.truncate(64);
        self.rebuild_quick();
    }
}

#[derive(Debug, Clone)]
pub struct RenameSet {
    pub tab: u64,
    pub pane: PaneId,
    pub items: Vec<(std::path::PathBuf, DeleteIdentity)>,
}
impl RenameSet {
    pub fn name(&self, i: usize, base: &str) -> Result<String, String> {
        let base = base.trim();
        if base.is_empty()
            || base.ends_with('.')
            || base
                .chars()
                .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        {
            return Err("请输入有效名称，不能包含路径或特殊字符".into());
        }
        let (path, id) = &self.items[i];
        let mut name = format!("{base} ({})", i + 1);
        if !id.is_dir
            && let Some(ext) = path.extension()
        {
            name.push('.');
            name.push_str(ext.to_str().ok_or("扩展名无法表示")?);
        }
        if name.encode_utf16().count() > 255 {
            return Err("生成的名称过长，请缩短名称".into());
        }
        Ok(name)
    }
    pub fn preview(&self, base: &str) -> String {
        let end = self.items.len() - 1;
        match (self.name(0, base), self.name(end, base)) {
            (Ok(a), Ok(b)) => format!("预览    {a}\n          …  {b}"),
            (Err(e), _) | (_, Err(e)) => e,
        }
    }
}

#[derive(Default)]
pub struct Suggestions {
    pub flyout:RefCell<luma_ui::suggestion_flyout::SuggestionFlyout>,
    pub search_draft:Option<String>,
    pub history: bool,
    pub sibling: bool,
    pub scroll: RefCell<luma_ui::ScrollBar>,
    pub metrics: std::cell::Cell<Option<luma_ui::ScrollMetrics>>,
    pub seen: Option<(u64, String)>,
    pub paths: Vec<String>,
    pub highlight: Option<usize>,
    pub first: usize,
    pub rows: [std::cell::RefCell<luma_ui::SideNavRow>; 7],
}
impl Suggestions {
    pub fn replace(&mut self, paths: Vec<String>) {
        self.metrics.set(None);
        self.scroll.get_mut().release();
        self.history = false;
        self.sibling = false;
        self.paths = paths;
        self.highlight = None;
        self.first = 0;
    }
    pub fn step(&mut self, up: bool) {
        let n = self.paths.len();
        if n == 0 {
            return;
        }
        let i = if up {
            self.highlight.unwrap_or(n).saturating_sub(1)
        } else {
            self.highlight.map_or(0, |i| (i + 1).min(n - 1))
        };
        self.highlight = Some(i);
        self.first = self.first.clamp((i + 1).saturating_sub(self.rows.len()), i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gallery_commands_from_two_windows_keep_the_original_intent() {
        let mut config = QuickConfig::default();
        assert!(config.set_gallery_root(r"C:\Photos".into(), true));
        assert!(!config.set_gallery_root(r"c:\photos".into(), true));
        assert_eq!(config.gallery_roots.len(), 1);
        assert!(config.set_gallery_root(r"C:\Other".into(), true));
        assert!(config.set_gallery_root(r"c:\PHOTOS".into(), false));
        assert!(!config.set_gallery_root(r"C:\Photos".into(), false));
        assert_eq!(config.gallery_roots, [r"C:\Other"]);
    }

    #[test]
    fn legacy_and_custom_layout_roundtrip() {
        let mut store: crate::config::FolderViewsStore = serde_json::from_str("{}").unwrap();
        assert!(store.quick.pins.is_empty() && store.layouts.is_empty());
        let mut s = LumaFilesState::new(r"C:\One".into());
        let original = Layout::capture(&s);
        let mut a = original.clone();
        a.asc = !a.asc;
        a.extra_columns = vec!["System.Author".into()];
        a.extra_col_widths.insert("System.Author".into(), 192.);
        store
            .layouts
            .insert(normalize_path_key(r"C:\One"), a.clone());
        let data = serde_json::to_vec(&store).unwrap();
        s.layouts.dirs = serde_json::from_slice::<crate::config::FolderViewsStore>(&data)
            .unwrap()
            .layouts;
        s.layouts.defaults = Some(original.clone());
        s.sync_directory_layout();
        assert_eq!(Layout::capture(&s), a);
        s.current_tab_mut().active_mut().current_path = r"C:\Two".into();
        s.sync_directory_layout();
        assert_eq!(Layout::capture(&s), original);
        s.current_tab_mut().active_mut().current_path = r"C:\ONE".into();
        s.sync_directory_layout();
        assert_eq!(Layout::capture(&s), a);
    }
    #[test]
    fn pins_keep_custom_order_and_do_not_duplicate_frequent_places() {
        let mut s = LumaFilesState::new(r"C:\One".into());
        s.hide_recent = false;
        for p in [r"C:\One", r"C:\ONE", r"C:\note.txt"] {
            s.quick.config.toggle(
                Pin {
                    path: p.into(),
                    file: p.ends_with("txt"),
                },
                false,
            );
        }
        s.quick.config.order.reverse();
        s.rebuild_quick();
        assert_eq!(s.sidebar_places[0].path, r"C:\ONE");
        assert!(s.quick.config.file(r"C:\Note.txt"));
        for p in [r"C:\Two", r"C:\Two", r"C:\One"] {
            s.visit_quick(p.into());
        }
        assert!(s.quick.frequent.is_empty());
        s.visit_quick(r"C:\Two".into());
        assert_eq!(s.sidebar_places.len(), 3);
        s.quick.config.toggle(
            Pin {
                path: r"C:\One".into(),
                file: false,
            },
            true,
        );
        s.rebuild_quick();
        assert!(!s.is_pinned(r"C:\One"));
        assert_eq!(s.sidebar_places.len(), 2);
    }
    #[test]
    fn rename_validates_and_keeps_file_extensions_only() {
        let items = [("a.JPG", false), ("b.v1", true), ("c", false)]
            .into_iter()
            .map(|(p, is_dir)| {
                (
                    p.into(),
                    DeleteIdentity {
                        volume: None,
                        index: None,
                        is_dir,
                        size: 0,
                        modified: 0,
                    },
                )
            })
            .collect();
        let set = RenameSet {
            tab: 1,
            pane: PaneId::Left,
            items,
        };
        assert_eq!(set.name(0, "相册").unwrap(), "相册 (1).JPG");
        assert_eq!(set.name(1, "相册").unwrap(), "相册 (2)");
        assert_eq!(set.name(2, "相册").unwrap(), "相册 (3)");
        for bad in ["  ", "x:", "../x", "x.", &"名".repeat(255)] {
            assert!(set.name(0, bad).is_err());
        }
    }
    #[test]
    fn suggestion_selection_stays_in_view() {
        let mut s = Suggestions::default();
        s.replace((0..12).map(|i| i.to_string()).collect());
        s.step(true);
        assert_eq!((s.first, s.highlight), (5, Some(11)));
        for _ in 0..14 {
            s.step(true);
        }
        assert_eq!((s.first, s.highlight), (0, Some(0)));
        s.replace(vec![]);
        assert_eq!(s.highlight, None);
    }
}

impl PaneState {
    pub fn apply_property_sort(&mut self) {
        let Some((name,ascending))=&self.property_sort else{return};
        let values=&self.extra_props;
        let anchor=self.selection_anchor.and_then(|i|self.entries.get(i)).map(|r|r.id.clone());
        self.entries.sort_by_cached_key(|row|{
            let value=match name.as_str(){
                "System.DateCreated"=>row.created_display.as_str(),
                "System.FileExtension"=>row.full_path.extension().and_then(|x|x.to_str()).filter(|_|!row.is_dir).unwrap_or(""),
                _=>values.get(&row.full_path).and_then(|props|props.get(name)).map(String::as_str).unwrap_or("")
            }.trim().to_lowercase();
            let missing=value.is_empty()||value=="—";
            let numeric=self.property_keys.get(&row.full_path).and_then(|v|v.get(name)).copied()
                .or_else(||value.parse::<i128>().ok());
            let key=(numeric,value);
            let order=if *ascending{Ok(key)}else{Err(std::cmp::Reverse(key))};
            (!row.is_dir,missing,order,row.name.to_lowercase())
        });
        self.selection_anchor=anchor.and_then(|id|self.entries.iter().position(|r|r.id==id));
        self.invalidate_layout();
        self.size_requests.clear();
    }
}

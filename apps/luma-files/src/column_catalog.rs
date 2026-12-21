//! 详细信息的列身份、可见性和本地化标题。
use super::{find_property_column, property_column_catalog};
use crate::state::VisibleColumns;
use luma_ui::column_chooser::{Column, ColumnChooser};
use std::collections::HashSet;

pub const BASE: [(&str, &str); 7] = [
    ("System.ItemNameDisplay", "名称"),
    ("System.DateModified", "修改日期"),
    ("System.DateCreated", "创建时间"),
    ("System.ItemTypeText", "类型"),
    ("System.FileExtension", "扩展名"),
    ("System.Size", "大小"),
    ("Luma.Tag", "标记"),
];

pub fn selected(visible: VisibleColumns, extra: &[String], order: &[String]) -> Vec<String> {
    let enabled = [
        true,
        visible.modified,
        visible.created,
        visible.file_type,
        visible.extension,
        visible.size,
        visible.tag,
    ];
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for k in BASE
        .iter()
        .zip(enabled)
        .filter(|(_, on)| *on)
        .map(|(c, _)| c.0)
        .chain(
            extra
                .iter()
                .map(String::as_str)
                .filter(|k| !k.is_empty() && !BASE.iter().any(|c| c.0.eq_ignore_ascii_case(k))),
        )
    {
        if seen.insert(k.to_ascii_lowercase()) {
            out.push(k.to_owned());
        }
    }
    let first = usize::from(!order.iter().any(|s|s == BASE[0].0));
    out[first..].sort_by_cached_key(|k| {
        order
            .iter()
            .position(|o| o.eq_ignore_ascii_case(k))
            .unwrap_or(usize::MAX)
    });
    out
}

pub fn split(order: &[String]) -> (VisibleColumns, Vec<String>) {
    let has = |n: usize| order.iter().any(|k| k.eq_ignore_ascii_case(BASE[n].0));
    let visible = VisibleColumns {
        modified: has(1),
        created: has(2),
        file_type: has(3),
        extension: has(4),
        size: has(5),
        tag: has(6),
    };
    let extra = order
        .iter()
        .filter(|k| !BASE.iter().any(|c| c.0.eq_ignore_ascii_case(k)))
        .cloned()
        .collect();
    (visible, extra)
}

fn group(id: &str) -> &'static str {
    if luma_ui::column_chooser::extension_property(id) { return "扩展"; }
    if let Some(d) = find_property_column(id) {
        return d.category.label();
    }
    match id.split('.').nth(1).unwrap_or("") {
        "Music" | "Audio" => "音频",
        "Photo" | "Image" | "GPS" => "照片",
        "Video" => "视频",
        "Contact" => "联系人",
        "Document" => "文档",
        "Media" => "媒体",
        "Message" => "邮件",
        _ => "系统",
    }
}

pub fn chooser(
    selected: Vec<String>,
    native: Vec<(String, String)>,
    loading: bool,
) -> ColumnChooser {
    let source = if loading {
        "正在读取系统列"
    } else if native.is_empty() {
        "内置备用列"
    } else {
        "当前文件夹"
    };
    let mut seen = HashSet::new();
    let mut columns = Vec::new();
    let mut add = |id: &str, title: &str, group: &str| {
        if id.is_empty() || !seen.insert(id.to_ascii_lowercase()) {
            return;
        }
        let key = selected
            .iter()
            .find(|k| k.eq_ignore_ascii_case(id))
            .cloned()
            .unwrap_or_else(|| id.to_owned());
        columns.push(Column {
            id: key,
            title: title.to_owned(),
            group: group.to_owned(),
        });
    };
    for (id, title) in BASE {
        add(id, title, if id == "Luma.Tag" { "Luma" } else { "基本" });
    }
    if native.is_empty() {
        for d in property_column_catalog() {
            add(d.canonical_name, d.display_name, d.category.label());
        }
    } else {
        for (id, title) in native {
            add(&id, &title, group(&id));
        }
    }
    for id in &selected {
        add(
            id,
            find_property_column(id)
                .map(|d| d.display_name)
                .unwrap_or(id),
            "本目录不可用",
        );
    }
    ColumnChooser {
        columns,
        selected,
        source,
        cursor: None,
    }
}

#[cfg(any(windows, test))]
pub fn arrange<'a>(
    order: &[String],
    extra: &'a [String],
    widths: &std::collections::HashMap<String, f32>,
    base: [f32; 6],
    x: f32,
) -> Vec<(&'a str, f32, f32)> {
    let mut columns: Vec<_> = BASE[1..]
        .iter()
        .zip(base)
        .map(|(c, w)| (c.0, 0., w))
        .filter(|c| c.2 > 0.)
        .collect();
    columns.extend(extra.iter().map(|id| {
        (
            id.as_str(),
            0.,
            super::effective_extra_col_width(id, widths),
        )
    }));
    if !order.is_empty() {
        columns.sort_by_cached_key(|c| order.iter().position(|s| s == c.0).unwrap_or(usize::MAX));
    }
    let mut left = x;
    for (_, offset, w) in &mut columns {
        *offset = left;
        left += *w;
    }
    columns
}

#[cfg(windows)]
pub const LIMIT: u32 = 4096;

#[cfg(windows)]
pub fn enumerate(dir: &str) -> Vec<(String, String)> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        Common::{ITEMIDLIST, SHCOLSTATE_HIDDEN, SHELLDETAILS},
        IShellFolder2,
        PropertiesSystem::PSGetNameFromPropertyKey,
        SHBindToObject, SHParseDisplayName, StrRetToBufW,
    };
    use windows::core::{HSTRING, PCWSTR};
    if dir.is_empty() || dir.starts_with("shell:") {
        return Vec::new();
    }
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return Vec::new();
        }
        let result = (|| -> windows::core::Result<Vec<(String, String)>> {
            let path = HSTRING::from(dir);
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut pidl, 0, None)?;
            if pidl.is_null() {
                return Ok(Vec::new());
            }
            let folder: windows::core::Result<IShellFolder2> = SHBindToObject(None, pidl, None);
            CoTaskMemFree(Some(pidl.cast()));
            let folder = folder?;
            let mut rows = Vec::new();
            for i in 0..LIMIT {
                let mut header = SHELLDETAILS::default();
                if folder
                    .GetDetailsOf(std::ptr::null(), i, &mut header)
                    .is_err()
                {
                    break;
                }
                let mut buf = [0u16; 512];
                let mut s = header.str;
                if StrRetToBufW(&mut s, None, &mut buf).is_err() {
                    continue;
                }
                if folder
                    .GetDefaultColumnState(i)
                    .is_ok_and(|state| state.0 & SHCOLSTATE_HIDDEN.0 != 0)
                {
                    continue;
                }
                let mut key = PROPERTYKEY::default();
                if folder.MapColumnToSCID(i, &mut key).is_err() {
                    continue;
                }
                let Ok(ptr) = PSGetNameFromPropertyKey(&key) else {
                    continue;
                };
                if ptr.is_null() {
                    continue;
                }
                let id = ptr.to_string();
                CoTaskMemFree(Some(ptr.0.cast()));
                let Ok(id) = id else {
                    continue;
                };
                let len = buf.iter().position(|v| *v == 0).unwrap_or(buf.len());
                let title = String::from_utf16_lossy(&buf[..len]).trim().to_owned();
                if !title.is_empty() {
                    rows.push((id, title));
                }
            }
            Ok(rows)
        })();
        CoUninitialize();
        result.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basic_and_additional_columns_keep_one_order_across_save() {
        let order = [
            "System.ItemNameDisplay",
            "System.Author",
            "System.Size",
            "Luma.Tag",
        ]
        .map(String::from);
        let (visible, extra) = split(&order);
        assert_eq!(extra, ["System.Author"]);
        assert!(!visible.created && !visible.modified && visible.size && visible.tag);
        assert_eq!(selected(visible, &extra, &order), order);
        let layout = arrange(
            &order,
            &extra,
            &Default::default(),
            [0., 0., 0., 0., 82., 66.],
            -5.,
        );
        assert_eq!(layout[0].0, "System.Author");
        assert_eq!(layout[1], ("System.Size", layout[0].2 - 5., 82.));
        assert_eq!(layout[2], ("Luma.Tag", layout[1].1 + 82., 66.));
        assert!(selected(VisibleColumns::default(), &[], &[]).len() >= 4);
    }
    #[test]
    fn native_names_override_fallback_and_preserve_unavailable_selections() {
        let list = chooser(
            vec!["System.ItemNameDisplay".into(), "Vendor.Unknown".into()],
            vec![
                ("System.SIZE".into(), "Size".into()),
                ("Vendor.Special".into(), "自定义".into()),
                ("vendor.special".into(), "自定义重复".into()),
            ],
            false,
        );
        assert_eq!(list.columns.len(), BASE.len() + 2);
        assert_eq!(list.matches("自定义 SPECIAL")[0].id, "Vendor.Special");
        assert_eq!(list.matches("自定义 SPECIAL")[0].group, "扩展");
        assert!(list.matches("")[..BASE.len()].iter().all(|col| !luma_ui::column_chooser::extension_property(&col.id)));
        assert_eq!(list.matches("Unknown")[0].group, "本目录不可用");
        assert!(list.matches("System.Photo").is_empty());
    }
    #[cfg(windows)]
    #[test]
    fn windows_folder_headers_include_size_and_modified() {
        let Some(root) = std::env::var_os("SystemRoot") else {
            return;
        };
        let native = enumerate(&root.to_string_lossy());
        println!("folder columns = {}", native.len());
        for id in ["System.Size", "System.DateModified"] {
            assert!(
                native
                    .iter()
                    .any(|(key, title)| key == id && !title.is_empty()),
                "{id}"
            );
        }
    }
}

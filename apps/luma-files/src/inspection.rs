pub struct Inspection {
    pub icon: luma_ui::LumaIcon,
    pub name: String,
    pub kind: String,
    pub stats: [(&'static str, String); 2],
    pub fields: Vec<(&'static str, String)>,
}

impl Inspection {
    pub fn from_rows(rows: &[FileRow], selected: &HashSet<String>, title: String) -> Self {
        use luma_ui::LumaIcon;
        let all = selected.is_empty();
        let mut dirs = 0usize;
        let mut files = 0usize;
        let mut bytes = 0u128;
        let mut unknown = 0usize;
        let mut first = None;
        for row in rows {
            if !all && !selected.contains(row.full_path.to_string_lossy().as_ref()) {
                continue;
            }
            first.get_or_insert(row);
            if row.is_dir {
                dirs += 1;
            } else {
                files += 1;
            }
            if let Some(size) = row.size_bytes {
                bytes += size as u128;
            } else {
                unknown += 1;
            }
        }
        let count = dirs + files;
        let size = if unknown > 0 && count == unknown {
            "未统计".into()
        } else {
            format_bytes_adaptive(bytes.min(u64::MAX as u128) as u64)
        };
        if !all
            && count == 1
            && let Some(row) = first
        {
            let mut fields = vec![
                ("位置", row.full_path.to_string_lossy().into_owned()),
                ("修改时间", row.modified_display.clone()),
                ("创建时间", row.created_display.clone()),
            ];
            if unknown == 0 {
                fields.push(("精确大小", format!("{bytes} 字节")));
            }
            if let Some(status) = row.cloud {
                fields.push(("存储状态", status.label().into()));
            } else if row.cloud_placeholder {
                fields.push(("存储状态", "云端占位".into()));
            }
            return Self {
                icon: if row.is_dir {
                    LumaIcon::Folder
                } else {
                    LumaIcon::File
                },
                name: row.name.clone(),
                kind: row.file_type.clone(),
                stats: [
                    ("大小", size),
                    (
                        "类型",
                        if row.is_dir {
                            "目录".into()
                        } else {
                            row.full_path
                                .extension()
                                .map(|s| s.to_string_lossy().to_uppercase())
                                .unwrap_or_else(|| "文件".into())
                        },
                    ),
                ],
                fields,
            };
        }
        let mut fields = vec![("包含", format!("{files} 个文件 · {dirs} 个文件夹"))];
        if unknown > 0 {
            fields.push(("统计范围", format!("{unknown} 项大小未知，未计入")));
        }
        Self {
            icon: LumaIcon::Folder,
            name: title,
            kind: if all { "当前位置" } else { "多项选择" }.into(),
            stats: [
                (if all { "项目" } else { "已选择" }, count.to_string()),
                ("已知大小", size),
            ],
            fields,
        }
    }
}

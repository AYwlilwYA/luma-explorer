//! Windows Property System (`System.*`) extensible Details-view column catalog & query engine.
//!
//! Covers 130+ standard Windows Shell / Property System properties across General, Document,
//! Photo/EXIF, Audio, Video, Media, and System categories. On Windows, values are queried
//! asynchronously via `IShellFolder2::GetDetailsOf` + `MapColumnToSCID` + `PSGetPropertyKeyFromName`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropertyColumnCategory {
    General,
    Document,
    Photo,
    Audio,
    Video,
    Media,
    System,
}

impl PropertyColumnCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Document => "文档",
            Self::Photo => "照片",
            Self::Audio => "音频",
            Self::Video => "视频",
            Self::Media => "媒体",
            Self::System => "系统",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropertyColumnDef {
    pub canonical_name: &'static str,
    pub display_name: &'static str,
    pub category: PropertyColumnCategory,
    pub default_width: f32,
    pub align_right: bool,
}

macro_rules! prop_col {
    ($name:expr, $label:expr, $cat:ident, $w:expr) => {
        PropertyColumnDef {
            canonical_name: $name,
            display_name: $label,
            category: PropertyColumnCategory::$cat,
            default_width: $w,
            align_right: false,
        }
    };
    ($name:expr, $label:expr, $cat:ident, $w:expr, right) => {
        PropertyColumnDef {
            canonical_name: $name,
            display_name: $label,
            category: PropertyColumnCategory::$cat,
            default_width: $w,
            align_right: true,
        }
    };
}

/// 132 standard Windows Property System (`System.*`) columns matching Windows Explorer "Choose Details".
pub const PROPERTY_COLUMNS_CATALOG: &[PropertyColumnDef] = &[
    // --- General (通用) ---
    prop_col!("System.Title", "标题", General, 150.0),
    prop_col!("System.Subject", "主题", General, 140.0),
    prop_col!("System.Author", "作者", General, 130.0),
    prop_col!("System.Keywords", "标记", General, 130.0),
    prop_col!("System.Comment", "备注", General, 160.0),
    prop_col!("System.Rating", "评分", General, 88.0),
    prop_col!("System.Category", "类别", General, 120.0),
    prop_col!("System.Copyright", "版权", General, 150.0),
    prop_col!("System.Company", "公司", General, 130.0),
    prop_col!("System.FileDescription", "文件说明", General, 160.0),
    prop_col!("System.FileVersion", "文件版本", General, 110.0),
    prop_col!("System.Software.ProductName", "产品名称", General, 140.0),
    prop_col!("System.Software.ProductVersion", "产品版本", General, 110.0),
    prop_col!("System.Language", "语言", General, 96.0),
    prop_col!("System.ItemFolderNameDisplay", "文件夹名称", General, 140.0),
    prop_col!("System.ItemFolderPathDisplay", "文件夹路径", General, 200.0),
    prop_col!("System.ItemPathDisplay", "路径", General, 220.0),
    prop_col!("System.ItemUrl", "URL", General, 180.0),
    prop_col!("System.DateAccessed", "访问日期", General, 152.0),
    prop_col!("System.DateImported", "导入日期", General, 152.0),
    prop_col!("System.DateArchived", "存档日期", General, 152.0),
    prop_col!("System.DateCompleted", "完成日期", General, 152.0),
    prop_col!("System.ContentStatus", "内容状态", General, 110.0),
    prop_col!("System.ContentType", "内容类型", General, 120.0),
    prop_col!("System.PerceivedType", "感知类型", General, 100.0),
    prop_col!("System.MIMEType", "MIME 类型", General, 130.0),
    prop_col!("System.SensitivityText", "敏感度", General, 100.0),
    prop_col!("System.PriorityText", "优先级", General, 96.0),
    prop_col!("System.Project", "项目", General, 120.0),
    prop_col!("System.Status", "状态", General, 100.0),
    // --- Document (文档) ---
    prop_col!("System.Document.PageCount", "页数", Document, 80.0, right),
    prop_col!("System.Document.WordCount", "字数", Document, 88.0, right),
    prop_col!("System.Document.CharacterCount", "字符数", Document, 92.0, right),
    prop_col!("System.Document.LineCount", "行数", Document, 80.0, right),
    prop_col!("System.Document.ParagraphCount", "段落数", Document, 84.0, right),
    prop_col!("System.Document.SlideCount", "幻灯片数", Document, 88.0, right),
    prop_col!("System.Document.ByteCount", "文档字节数", Document, 96.0, right),
    prop_col!("System.Document.LastAuthor", "最后一次保存者", Document, 130.0),
    prop_col!("System.Document.DateSaved", "上次保存日期", Document, 152.0),
    prop_col!("System.Document.DateCreated", "内容创建时间", Document, 152.0),
    prop_col!("System.Document.DatePrinted", "上次打印日期", Document, 152.0),
    prop_col!("System.Document.TotalEditingTime", "总编辑时间", Document, 110.0),
    prop_col!("System.Document.RevisionNumber", "修订号", Document, 88.0),
    prop_col!("System.Document.Version", "版本号", Document, 92.0),
    prop_col!("System.Document.Template", "模板", Document, 120.0),
    prop_col!("System.Document.Manager", "经理", Document, 110.0),
    prop_col!("System.Document.Division", "部门", Document, 110.0),
    prop_col!("System.Document.Contributor", "参与者", Document, 120.0),
    prop_col!("System.Document.DocumentID", "文档 ID", Document, 120.0),
    prop_col!("System.Document.PresentationFormat", "演示文稿格式", Document, 120.0),
    prop_col!("System.ApplicationName", "程序名称", Document, 130.0),
    // --- Photo / Image / EXIF (照片) ---
    prop_col!("System.Image.Dimensions", "尺寸", Photo, 112.0),
    prop_col!("System.Image.HorizontalSize", "宽度", Photo, 84.0, right),
    prop_col!("System.Image.VerticalSize", "高度", Photo, 84.0, right),
    prop_col!("System.Image.BitDepth", "位深度", Photo, 84.0, right),
    prop_col!("System.Image.HorizontalResolution", "水平分辨率", Photo, 96.0, right),
    prop_col!("System.Image.VerticalResolution", "垂直分辨率", Photo, 96.0, right),
    prop_col!("System.Image.ColorSpace", "颜色表示", Photo, 100.0),
    prop_col!("System.Image.CompressionText", "压缩方式", Photo, 100.0),
    prop_col!("System.Photo.DateTaken", "拍摄日期", Photo, 152.0),
    prop_col!("System.Photo.CameraManufacturer", "照相机制造商", Photo, 130.0),
    prop_col!("System.Photo.CameraModel", "相机型号", Photo, 130.0),
    prop_col!("System.Photo.CameraSerialNumber", "相机序列号", Photo, 120.0),
    prop_col!("System.Photo.LensManufacturer", "镜头制造商", Photo, 120.0),
    prop_col!("System.Photo.LensModel", "镜头型号", Photo, 140.0),
    prop_col!("System.Photo.FNumber", "光圈值", Photo, 84.0, right),
    prop_col!("System.Photo.ExposureTime", "曝光时间", Photo, 96.0, right),
    prop_col!("System.Photo.ISOSpeed", "ISO 速度", Photo, 88.0, right),
    prop_col!("System.Photo.ExposureBias", "曝光补偿", Photo, 92.0, right),
    prop_col!("System.Photo.FocalLength", "焦距", Photo, 84.0, right),
    prop_col!("System.Photo.FocalLengthInFilm", "35mm 焦距", Photo, 92.0, right),
    prop_col!("System.Photo.MaxAperture", "最大光圈", Photo, 88.0, right),
    prop_col!("System.Photo.MeteringModeText", "测光模式", Photo, 100.0),
    prop_col!("System.Photo.FlashText", "闪光灯模式", Photo, 110.0),
    prop_col!("System.Photo.WhiteBalanceText", "白平衡", Photo, 96.0),
    prop_col!("System.Photo.OrientationText", "方向", Photo, 92.0),
    prop_col!("System.Photo.ContrastText", "对比度", Photo, 88.0),
    prop_col!("System.Photo.SaturationText", "饱和度", Photo, 88.0),
    prop_col!("System.Photo.SharpnessText", "清晰度", Photo, 88.0),
    prop_col!("System.Photo.PeopleNames", "人物", Photo, 130.0),
    prop_col!("System.GPS.Latitude", "纬度", Photo, 110.0),
    prop_col!("System.GPS.Longitude", "经度", Photo, 110.0),
    prop_col!("System.GPS.Altitude", "海拔", Photo, 92.0, right),
    // --- Audio / Music (音频) ---
    prop_col!("System.Audio.EncodingBitrate", "比特率", Audio, 96.0, right),
    prop_col!("System.Audio.SampleRate", "采样率", Audio, 96.0, right),
    prop_col!("System.Audio.SampleSize", "采样大小", Audio, 88.0, right),
    prop_col!("System.Audio.ChannelCount", "声道", Audio, 80.0, right),
    prop_col!("System.Audio.Format", "音频格式", Audio, 110.0),
    prop_col!("System.Music.Artist", "参与创作的艺术家", Audio, 140.0),
    prop_col!("System.Music.AlbumArtist", "唱片集艺术家", Audio, 130.0),
    prop_col!("System.Music.AlbumTitle", "唱片集", Audio, 140.0),
    prop_col!("System.Music.TrackNumber", "曲目号", Audio, 76.0, right),
    prop_col!("System.Music.DiscNumber", "光盘号", Audio, 76.0, right),
    prop_col!("System.Music.Genre", "流派", Audio, 110.0),
    prop_col!("System.Music.Composer", "作曲者", Audio, 120.0),
    prop_col!("System.Music.Conductor", "指挥者", Audio, 110.0),
    prop_col!("System.Music.BeatsPerMinute", "每分钟节拍数", Audio, 100.0, right),
    prop_col!("System.Music.Mood", "心情", Audio, 96.0),
    prop_col!("System.Music.Lyrics", "歌词", Audio, 150.0),
    // --- Video (视频) ---
    prop_col!("System.Video.FrameWidth", "帧宽度", Video, 88.0, right),
    prop_col!("System.Video.FrameHeight", "帧高度", Video, 88.0, right),
    prop_col!("System.Video.FrameRate", "帧率", Video, 92.0, right),
    prop_col!("System.Video.EncodingBitrate", "数据速率", Video, 100.0, right),
    prop_col!("System.Video.TotalBitrate", "总比特率", Video, 100.0, right),
    prop_col!("System.Video.Director", "导演", Video, 120.0),
    prop_col!("System.Video.Compression", "视频压缩", Video, 110.0),
    prop_col!("System.Video.StreamName", "视频流名称", Video, 120.0),
    prop_col!("System.Video.IsSpherical", "全景视频", Video, 88.0),
    prop_col!("System.Video.Orientation", "视频方向", Video, 88.0),
    // --- Media (媒体) ---
    prop_col!("System.Media.Duration", "时长", Media, 96.0, right),
    prop_col!("System.Media.Year", "年份", Media, 76.0, right),
    prop_col!("System.Media.Publisher", "发布者", Media, 120.0),
    prop_col!("System.Media.Producer", "制片人", Media, 120.0),
    prop_col!("System.Media.Writer", "编剧", Media, 120.0),
    prop_col!("System.Media.EncodedBy", "编码人员", Media, 120.0),
    prop_col!("System.Media.SubTitle", "副标题", Media, 140.0),
    prop_col!("System.Media.DateReleased", "发布日期", Media, 120.0),
    prop_col!("System.Media.ParentalRating", "分级", Media, 92.0),
    prop_col!("System.Media.ContentDistributor", "内容提供商", Media, 120.0),
    // --- System / File Attributes (系统) ---
    prop_col!("System.FileAttributesDisplay", "属性", System, 92.0),
    prop_col!("System.FileOwner", "所有者", System, 130.0),
    prop_col!("System.ComputerName", "计算机", System, 120.0),
    prop_col!("System.FileAllocationSize", "占用空间", System, 100.0, right),
    prop_col!("System.FileCount", "文件数", System, 84.0, right),
    prop_col!("System.Link.TargetParsingPath", "链接目标", System, 180.0),
    prop_col!("System.Link.Arguments", "链接参数", System, 140.0),
    prop_col!("System.Link.Status", "链接状态", System, 100.0),
    prop_col!("System.OfflineAvailability", "脱机可用性", System, 110.0),
    prop_col!("System.OfflineStatus", "脱机状态", System, 100.0),
    prop_col!("System.SharedWith", "共享对象", System, 130.0),
    prop_col!("System.SharingStatus", "共享状态", System, 100.0),
    prop_col!("System.StorageProviderState", "云同步状态", System, 110.0),
    prop_col!("System.Volume.FileSystem", "文件系统", System, 96.0),
    prop_col!("System.Capacity", "总大小", System, 100.0, right),
    prop_col!("System.FreeSpace", "可用空间", System, 100.0, right),
];

pub fn property_column_catalog() -> &'static [PropertyColumnDef] {
    PROPERTY_COLUMNS_CATALOG
}

pub fn find_property_column(canonical_name: &str) -> Option<&'static PropertyColumnDef> {
    PROPERTY_COLUMNS_CATALOG
        .iter()
        .find(|d| d.canonical_name.eq_ignore_ascii_case(canonical_name))
}

/// Filters the 130+ Windows Property System catalog by case-insensitive multi-token search
/// matching Chinese display name, canonical `System.*` name, or category label.
#[cfg(test)]
pub fn search_property_columns(query: &str) -> Vec<&'static PropertyColumnDef> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return PROPERTY_COLUMNS_CATALOG.iter().collect();
    }
    let tokens: Vec<String> = trimmed
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    PROPERTY_COLUMNS_CATALOG
        .iter()
        .filter(|def| {
            let disp_low = def.display_name.to_lowercase();
            let canon_low = def.canonical_name.to_ascii_lowercase();
            let cat_low = def.category.label().to_lowercase();
            tokens.iter().all(|tok| {
                disp_low.contains(tok) || canon_low.contains(tok) || cat_low.contains(tok)
            })
        })
        .collect()
}

pub fn clamp_extra_col_width(width: f32) -> f32 {
    width.round().clamp(60.0, 480.0)
}

pub fn effective_extra_col_width(
    canonical_name: &str,
    custom_widths: &HashMap<String, f32>,
) -> f32 {
    if let Some(&w) = custom_widths.get(canonical_name) {
        return clamp_extra_col_width(w);
    }
    find_property_column(canonical_name)
        .map(|d| d.default_width)
        .unwrap_or(120.0)
}

pub fn compute_extra_columns_total_width(
    enabled: &[String],
    custom_widths: &HashMap<String, f32>,
) -> f32 {
    enabled
        .iter()
        .map(|k| effective_extra_col_width(k, custom_widths))
        .sum()
}

#[path = "column_catalog.rs"]
pub mod catalog;

/// 读取指定目录项目的本地化列值。
#[cfg(windows)]
pub fn query_file_properties_for_dir(
    dir_path: &Path,
    files: &[PathBuf],
    canonical_names: &[String],
) -> HashMap<PathBuf, HashMap<String, String>> {
    query_details(dir_path,files,canonical_names,&mut HashMap::new(),false)
}

pub type SortValues=HashMap<PathBuf,HashMap<String,i128>>;

#[cfg(windows)]
fn numeric_key(v:&windows::Win32::System::Variant::VARIANT)->Option<i128>{
    use windows::Win32::System::Variant::*;
    // 只读取当前类型对应的值，日期按 OLE 天数、浮点按有序位模式排列。
    let inner=unsafe{&*v.Anonymous.Anonymous};
    match inner.vt {
        VT_I1|VT_I2|VT_I4|VT_I8|VT_INT=>i64::try_from(v).ok().map(i128::from),
        VT_UI1|VT_UI2|VT_UI4|VT_UI8|VT_UINT=>u64::try_from(v).ok().map(i128::from),
        VT_R4|VT_R8|VT_DATE=>{
            let n=if inner.vt==VT_DATE{
                let d=unsafe{inner.Anonymous.date};
                d.trunc()+d.fract().abs()
            }else{f64::try_from(v).ok()?};
            if !n.is_finite(){return None}
            let b=n.to_bits() as i64;
            Some(i128::from(if b<0 {b^i64::MAX}else{b}))
        }
        _=>None,
    }
}

#[cfg(windows)]
pub fn query_details(dir_path:&Path,files:&[PathBuf],canonical_names:&[String],keys:&mut SortValues,typed:bool)
    -> HashMap<PathBuf,HashMap<String,String>>{
    use std::ffi::c_void;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::Common::{ITEMIDLIST, SHELLDETAILS};
    use windows::Win32::UI::Shell::{
        IShellFolder2, SHBindToObject, SHParseDisplayName, StrRetToBufW,
    };

    let mut result: HashMap<PathBuf, HashMap<String, String>> = HashMap::new();
    if files.is_empty() || canonical_names.is_empty() {
        return result;
    }

    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mut target_keys: Vec<(String, PROPERTYKEY)> = Vec::new();
        for name in canonical_names {
            let wide = HSTRING::from(name.as_str());
            let mut pkey = PROPERTYKEY::default();
            if PSGetPropertyKeyFromName(PCWSTR(wide.as_ptr()), &mut pkey).is_ok() {
                target_keys.push((name.clone(), pkey));
            }
        }
        if target_keys.is_empty() {
            if com_ok {
                CoUninitialize();
            }
            return result;
        }

        // Bind to parent directory as IShellFolder2
        let dir_wide = HSTRING::from(dir_path.to_string_lossy().as_ref());
        let mut dir_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(dir_wide.as_ptr()), None, &mut dir_pidl, 0, None).is_err()
            || dir_pidl.is_null()
        {
            if com_ok {
                CoUninitialize();
            }
            return result;
        }

        let folder_res: windows::core::Result<IShellFolder2> =
            SHBindToObject(None, dir_pidl, None);
        CoTaskMemFree(Some(dir_pidl as *const c_void));

        let Ok(folder2) = folder_res else {
            if com_ok {
                CoUninitialize();
            }
            return result;
        };

        let mut col_map: Vec<(String, u32, PROPERTYKEY)> = Vec::new();
        for icol in 0..catalog::LIMIT {
            let mut scid = PROPERTYKEY::default();
            if folder2.MapColumnToSCID(icol, &mut scid).is_err() {
                if folder2.GetDefaultColumnState(icol).is_err() { break; }
                continue;
            }
            for (cname, pkey) in &target_keys {
                if scid.fmtid == pkey.fmtid && scid.pid == pkey.pid {
                    if !col_map.iter().any(|(n, _, _)| n == cname) {
                        col_map.push((cname.clone(), icol,*pkey));
                    }
                }
            }
            if col_map.len() == target_keys.len() {
                break;
            }
        }

        if !col_map.is_empty() {
            let mut str_buf = [0u16; 512];
            for file in files {
                let Some(fname) = file.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let fname_w = HSTRING::from(fname);
                let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                let mut eaten = 0u32;
                let mut attrs = 0u32;
                if folder2
                    .ParseDisplayName(
                        windows::Win32::Foundation::HWND::default(),
                        None,
                        PCWSTR(fname_w.as_ptr()),
                        Some(&mut eaten),
                        &mut child_pidl,
                        &mut attrs,
                    )
                    .is_err()
                    || child_pidl.is_null()
                {
                    continue;
                }

                let mut row_vals: HashMap<String, String> = HashMap::new();
                for (cname, icol, pkey) in &col_map {
                    let mut details = SHELLDETAILS::default();
                    if folder2
                        .GetDetailsOf(child_pidl as *const ITEMIDLIST, *icol, &mut details)
                        .is_ok()
                    {
                        str_buf[0] = 0;
                        let mut strret = details.str;
                        if StrRetToBufW(
                            &mut strret,
                            Some(child_pidl as *const ITEMIDLIST),
                            &mut str_buf,
                        )
                        .is_ok()
                        {
                            let len = str_buf.iter().position(|&c| c == 0).unwrap_or(str_buf.len());
                            let val = String::from_utf16_lossy(&str_buf[..len]).trim().to_string();
                            if !val.is_empty() {
                                if typed && let Ok(v)=folder2.GetDetailsEx(child_pidl,pkey)
                                    && let Some(key)=numeric_key(&v){
                                    keys.entry(file.clone()).or_default().insert(cname.clone(),key);
                                }
                                row_vals.insert(cname.clone(), val);
                            }
                        }
                    }
                }
                CoTaskMemFree(Some(child_pidl as *const c_void));
                if !row_vals.is_empty() {
                    result.insert(file.clone(), row_vals);
                }
            }
        }

        drop(folder2);
        if com_ok {
            CoUninitialize();
        }
    }
    result
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn query_file_properties_for_dir(
    _dir_path: &Path,
    _files: &[PathBuf],
    _canonical_names: &[String],
) -> HashMap<PathBuf, HashMap<String, String>> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn property_catalog_has_over_120_unique_windows_system_properties() {
        let cat = property_column_catalog();
        assert!(
            cat.len() >= 120,
            "expected >= 120 Windows System.* properties, got {}",
            cat.len()
        );
        let mut seen = HashSet::new();
        for def in cat {
            assert!(
                def.canonical_name.starts_with("System."),
                "canonical name must start with System.: {}",
                def.canonical_name
            );
            assert!(!def.display_name.is_empty());
            assert!(def.default_width >= 60.0);
            assert!(
                seen.insert(def.canonical_name.to_ascii_lowercase()),
                "duplicate canonical_name: {}",
                def.canonical_name
            );
        }
        // Verify key requested properties exist
        for required in [
            "System.Author",
            "System.Title",
            "System.Audio.EncodingBitrate",
            "System.Image.Dimensions",
            "System.Photo.CameraModel",
            "System.Rating",
            "System.Keywords",
            "System.Comment",
            "System.Photo.DateTaken",
            "System.Media.Duration",
            "System.Video.FrameRate",
        ] {
            assert!(
                find_property_column(required).is_some(),
                "missing required property {required}"
            );
        }
    }

    #[test]
    fn property_catalog_search_filters_by_chinese_label_canonical_name_and_category() {
        let all = search_property_columns("");
        assert_eq!(all.len(), property_column_catalog().len());

        let by_cn = search_property_columns("相机型号");
        assert!(by_cn.iter().any(|d| d.canonical_name == "System.Photo.CameraModel"));

        let by_canon = search_property_columns("FrameRate");
        assert!(by_canon.iter().any(|d| d.canonical_name == "System.Video.FrameRate"));

        let by_multi = search_property_columns("照片 焦距");
        assert!(by_multi.iter().any(|d| d.canonical_name == "System.Photo.FocalLength"));
        assert!(by_multi.iter().all(|d| d.category == PropertyColumnCategory::Photo));
    }

    #[test]
    fn extra_column_widths_clamp_and_sum_with_custom_overrides() {
        let mut custom = HashMap::new();
        custom.insert("System.Author".to_string(), 220.0);
        custom.insert("System.Rating".to_string(), 12.0); // below floor -> clamped to 60.0
        let enabled = vec![
            "System.Author".to_string(),
            "System.Rating".to_string(),
            "System.Video.FrameRate".to_string(),
        ];
        assert_eq!(effective_extra_col_width("System.Author", &custom), 220.0);
        assert_eq!(effective_extra_col_width("System.Rating", &custom), 60.0);
        assert_eq!(effective_extra_col_width("System.Video.FrameRate", &custom), 92.0);
        assert_eq!(compute_extra_columns_total_width(&enabled, &custom), 220.0 + 60.0 + 92.0);
    }
}

#[cfg(all(windows,test))]
#[test]
#[ignore="固定客机"]
fn shell_property_keys(){
    let dir=PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("typed");
    std::fs::create_dir_all(&dir).unwrap();
    let file=dir.join("demo.txt");
    std::fs::write(&file,[b'a';2137]).unwrap();
    let mut keys=HashMap::new();
    let labels=query_details(&dir,std::slice::from_ref(&file),&["System.Size".into(),"System.DateModified".into()],&mut keys,true);
    eprintln!("labels={:?} keys={:?}",labels.get(&file),keys.get(&file));
    assert_eq!(keys[&file]["System.Size"],2137);
    assert!(keys[&file].contains_key("System.DateModified"));
}

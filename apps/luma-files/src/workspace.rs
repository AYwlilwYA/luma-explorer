use super::*;
use std::os::windows::fs::MetadataExt;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, PWSTR};

fn take(raw: PWSTR) -> Option<PathBuf> {
    let path = unsafe { raw.to_string() }.ok().map(PathBuf::from);
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    path
}

fn known(id: GUID) -> Option<PathBuf> {
    take(unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None) }.ok()?)
}

fn folders(id: GUID, default: GUID) -> Vec<PathBuf> {
    let read = || -> windows::core::Result<Vec<PathBuf>> {
        unsafe {
            let lib: IShellLibrary = CoCreateInstance(&ShellLibrary, None, CLSCTX_INPROC_SERVER)?;
            lib.LoadLibraryFromKnownFolder(&id, 0)?;
            let items: IShellItemArray = lib.GetFolders(LFF_FORCEFILESYSTEM)?;
            let mut paths = vec![];
            for i in 0..items.GetCount()? {
                if let Ok(raw) = items
                    .GetItemAt(i)
                    .and_then(|it| it.GetDisplayName(SIGDN_FILESYSPATH))
                    && let Some(p) = take(raw)
                {
                    paths.push(p);
                }
            }
            Ok(paths)
        }
    };
    let paths = read().unwrap_or_default();
    if paths.is_empty() {
        known(default).into_iter().collect()
    } else {
        paths
    }
}

fn picture(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "bmp"
            | "gif"
            | "heic"
            | "heif"
            | "avif"
            | "tif"
            | "tiff"
            | "jxl"
            | "dng"
            | "arw"
            | "nef"
            | "cr2"
            | "cr3"
    )
}

fn safe_local(p: &Path) -> bool {
    p.is_absolute()
        && p.to_str()
            .is_some_and(|s| s.as_bytes().get(1) == Some(&b':'))
}

fn visible(m: &std::fs::Metadata) -> bool {
    // 跳过隐藏、系统、重解析点和脱机项目，不使云文件落地。
    m.file_attributes() & (2 | 4 | 0x400 | 0x1000 | 0x40000 | 0x400000) == 0
}

pub(super) fn load(
    browser: &Browser,
    path: &str,
    stale: impl Fn() -> bool,
    partial: impl Fn(&[FileRow]),
    months_ready:impl FnOnce(Vec<u32>),
) -> Vec<FileRow> {
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let home = path.eq_ignore_ascii_case("shell:Home");
    let page=crate::state::gallery_page(path);
    let gallery=page.is_some();
    let month=crate::state::gallery_month(path);
    let mut months=std::collections::BTreeSet::new();
    let mut photos=std::collections::BinaryHeap::new();
    let take=page.unwrap_or(0).saturating_add(1).saturating_mul(crate::state::GALLERY_LIMIT).saturating_add(1);
    let mut paths = vec![];
    if home {
        let quick=crate::config::load_folder_views().quick;
        let mut pins=quick.pins;
        pins.sort_by_cached_key(|p|quick.order.iter().position(|k|k==&crate::state::normalize_path_key(&p.path)).unwrap_or(usize::MAX));
        paths.extend(pins.into_iter().map(|pin|PathBuf::from(pin.path)));
        paths.extend(
            [
                FOLDERID_Desktop,
                FOLDERID_Downloads,
                FOLDERID_Documents,
                FOLDERID_Pictures,
                FOLDERID_Music,
                FOLDERID_Videos,
            ]
            .into_iter()
            .filter_map(known).filter(|path|!quick.hidden.contains(&crate::state::normalize_path_key(&path.to_string_lossy()))),
        );
        if !crate::config::load_config().hide_recent
            && let Some(dir) = known(FOLDERID_Recent).and_then(|p| std::fs::read_dir(p).ok())
        {
            let mut links: Vec<_> = dir
                .flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
                })
                .collect();
            links.sort_by_cached_key(|e| {
                std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok())
            });
            for e in links.into_iter().take(24) {
                if stale() {
                    break;
                }
                if let Ok(req) = browser.read_shortcut(e.path())
                    && let Ok(Some(p)) = req.wait(Duration::from_millis(180))
                    && !quick.hidden_recent.contains(&crate::state::normalize_path_key(&p.to_string_lossy()))
                    && safe_local(&p)
                    && is_local_fixed_non_cloud_drive(p.to_string_lossy().chars().next().unwrap())
                {
                    paths.push(p);
                }
            }
        }
    } else {
        paths.extend(folders(FOLDERID_PicturesLibrary, FOLDERID_Pictures));
        if gallery {
            paths.extend(crate::config::load_folder_views().quick.gallery_roots.into_iter().map(PathBuf::from));
        } else {
            paths.extend(folders(FOLDERID_DocumentsLibrary, FOLDERID_Documents));
            paths.extend(folders(FOLDERID_MusicLibrary, FOLDERID_Music));
            paths.extend(folders(FOLDERID_VideosLibrary, FOLDERID_Videos));
        }
    }
    if com {
        unsafe { CoUninitialize() };
    }
    let mut seen = std::collections::HashSet::new();
    let mut todo = std::collections::VecDeque::from(paths);
    let mut rows = vec![];
    let mut folders = std::collections::VecDeque::new();
    let mut current: Option<std::fs::ReadDir> = None;
    loop {
        let p = if let Some(dir) = current.as_mut() {
            match dir.next() {
                Some(Ok(e)) if e.file_type().is_ok_and(|t| t.is_dir()) || picture(&e.path()) => {
                    e.path()
                }
                Some(_) => {
                    if stale() {
                        break;
                    }
                    continue;
                }
                None => {
                    current = None;
                    continue;
                }
            }
        } else if let Some(root) = todo.pop_front().or_else(|| folders.pop_front()) {
            root
        } else {
            break;
        };
        if stale() {
            break;
        }
        if !safe_local(&p) || !seen.insert(p.to_string_lossy().to_lowercase()) {
            continue;
        }
        let Ok(m) = p.symlink_metadata() else {
            continue;
        };
        if !visible(&m) {
            continue;
        }
        if gallery && m.is_dir() {
            if current.is_some() {
                seen.remove(&p.to_string_lossy().to_lowercase());
                folders.push_back(p);
            } else {
                current = p.read_dir().ok();
            }
            continue;
        }
        if gallery {
            if picture(&p) {
                let stamp=m.modified().ok();
                let bucket=stamp.and_then(crate::search_expr::local).map(|(y,m,_)|(y*100+m) as u32);
                if let Some(key)=bucket {months.insert(key);}
                if month.is_some() && month!=bucket {continue;}
                photos.push((std::cmp::Reverse(stamp),p.clone(),m.created().ok(),m.len()));
                if photos.len()>take {photos.pop();}
                if page!=Some(0) || rows.len()>=48 { continue; }
            } else {continue;}
        }
        if let (Some(parent), Some(name)) = (p.parent(), p.file_name().and_then(|n| n.to_str())) {
            rows.push(query_row(
                parent,
                name.into(),
                m.is_dir(),
                false,
                m.is_file().then_some(m.len()),
                m.modified().ok(),
                m.created().ok(),
            ));
            if gallery && rows.len() == 48 {
                partial(&rows);
            }
        }
    }
    if let Some(index)=page {
        if stale() {return Vec::new();}
        let n=crate::state::GALLERY_LIMIT;
        months_ready(months.into_iter().rev().collect());
        rows=photos.into_sorted_vec().into_iter().skip(index.saturating_mul(n)).take(n+1)
            .filter_map(|(modified,path,created,len)|Some(query_row(path.parent()?,path.file_name()?.to_str()?.into(),false,false,Some(len),modified.0,created))).collect();
    }
    rows
}

#[test]
fn picture_paths_are_case_insensitive() {
    assert!(picture(Path::new("资料.JPEG")));
    assert!(!picture(Path::new("图.jpg.exe")));
    assert!(!safe_local(Path::new(r"\\server\share\test.png")));
}

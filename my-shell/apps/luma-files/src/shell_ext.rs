#![allow(dead_code)]
//! Controlled Windows Shell Extension & SendTo discovery for Luma Files context menus.
//! Never dumps raw registry clutter: filters out LegacyDisable / ProgrammaticAccessOnly /
//! duplicate / built-in verbs, assigns stable IDs, and respects user opt-in settings.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShellExtScope {
    File,
    Directory,
    Background,
    Drive,
    FileExt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellExtSubItem {
    pub label: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellExtEntry {
    pub id: String,
    pub label: String,
    pub command: String,
    pub scope: ShellExtScope,
    /// Optional 16–32px premultiplied BGRA icon `(width, height, bgra_bytes)` for context menu display.
    pub icon_bgra: Option<(u32, u32, Vec<u8>)>,
    /// Pre-enumerated second-level submenu items (e.g. Huorong, 7-Zip, CRC SHA) for instant native-style flyout.
    pub sub_items: Vec<ShellExtSubItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendToEntry {
    pub label: String,
    pub target_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct ShellExtCatalog {
    pub file: Vec<ShellExtEntry>,
    pub directory: Vec<ShellExtEntry>,
    pub background: Vec<ShellExtEntry>,
    pub drive: Vec<ShellExtEntry>,
    pub send_to: Vec<SendToEntry>,
}

impl ShellExtCatalog {
    /// Returns a deduplicated list of all discovered Shell extensions for the Settings Manager UI.
    pub fn all_extensions(&self) -> Vec<&ShellExtEntry> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for e in self.file.iter().chain(self.directory.iter()).chain(self.background.iter()) {
            if seen.insert(e.id.as_str()) {
                out.push(e);
            }
        }
        out
    }
}

/// Expands Windows Shell command placeholders (`%1`, `%V`, `%L`, `%W`) cleanly.
pub fn expand_shell_command(template: &str, target_path: &str) -> String {
    let mut out = template.trim().to_string();
    let has_placeholder = out.contains("%1")
        || out.contains("%V")
        || out.contains("%v")
        || out.contains("%L")
        || out.contains("%l")
        || out.contains("%W")
        || out.contains("%w");
    let quoted = format!("\"{target_path}\"");
    for ph in ["\"%1\"", "\"%V\"", "\"%v\"", "\"%L\"", "\"%l\"", "\"%W\"", "\"%w\""] {
        out = out.replace(ph, &quoted);
    }
    for ph in ["%1", "%V", "%v", "%L", "%l", "%W", "%w"] {
        out = out.replace(ph, &quoted);
    }
    if !has_placeholder && !target_path.is_empty() {
        out.push(' ');
        out.push_str(&quoted);
    }
    out
}

fn clean_menu_label(raw: &str) -> String {
    raw.replace('&', "").trim().to_string()
}

fn is_builtin_or_noisy_verb(key_name: &str) -> bool {
    let k = key_name.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "open"
            | "opennewprocess"
            | "opennewtab"
            | "opennewwindow"
            | "explore"
            | "find"
            | "print"
            | "printto"
            | "runas"
            | "runasuser"
            | "properties"
            | "delete"
            | "rename"
            | "cut"
            | "copy"
            | "paste"
            | "pintohome"
            | "pintostartscreen"
            | "updateencryption"
            | "windows.modernshare"
            | "windows.share"
    )
}

pub fn scan_send_to() -> Vec<SendToEntry> {
    let mut out = Vec::new();
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return out;
    };
    let dir = PathBuf::from(appdata).join("Microsoft\\Windows\\SendTo");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(fname)
            .trim()
            .to_string();
        if stem.is_empty() {
            continue;
        }
        out.push(SendToEntry {
            label: stem,
            target_path: p,
        });
    }
    out.sort_by(|a, b| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()));
    out.truncate(12);
    out
}

/// Normalizes a GUID string to `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` uppercase if valid.
pub fn normalize_braced_guid(raw: &str) -> Option<String> {
    let inner = raw.trim().trim_start_matches('{').trim_end_matches('}').trim();
    if inner.len() != 36 {
        return None;
    }
    let bytes = inner.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        let is_dash = matches!(i, 8 | 13 | 18 | 23);
        if is_dash {
            if b != b'-' {
                return None;
            }
        } else if !b.is_ascii_hexdigit() {
            return None;
        }
    }
    Some(format!("{{{}}}", inner.to_ascii_uppercase()))
}

fn extract_xml_attr_ci(tag: &str, attr_name_lower: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        while i < n && (bytes[i].is_ascii_whitespace() || bytes[i] == b'<' || bytes[i] == b'/' || bytes[i] == b'>') {
            i += 1;
        }
        let name_start = i;
        while i < n && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'>' && bytes[i] != b'/' {
            i += 1;
        }
        let name_end = i;
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n || (bytes[i] != b'"' && bytes[i] != b'\'') {
            continue;
        }
        let quote = bytes[i];
        i += 1;
        let val_start = i;
        while i < n && bytes[i] != quote {
            i += 1;
        }
        let val_end = i;
        if i < n {
            i += 1;
        }
        let name = &tag[name_start..name_end];
        let local_name = name.rsplit(':').next().unwrap_or(name);
        if local_name.eq_ignore_ascii_case(attr_name_lower) {
            return Some(tag[val_start..val_end].trim().to_string());
        }
    }
    None
}

/// Parses `<*FileExplorerContextMenus>` sections in a Windows 11 `AppxManifest.xml`
/// and returns deduplicated `(item_type_lower, braced_clsid_upper)` pairs
/// (e.g. `("directory", "{1C6DF0C0-192A-4451-BE36-6A59A86A692E}")`).
pub fn parse_appx_context_menu_verbs(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !xml.contains("FileExplorerContextMenus") && !xml.contains("fileExplorerContextMenus") {
        return out;
    }
    let mut seen = HashSet::new();
    let mut cur_item_type: Option<String> = None;
    let mut pos = 0usize;
    let bytes = xml.as_bytes();
    while pos < bytes.len() {
        let Some(rel_lt) = xml[pos..].find('<') else {
            break;
        };
        let lt = pos + rel_lt;
        let Some(rel_gt) = xml[lt..].find('>') else {
            break;
        };
        let gt = lt + rel_gt;
        let tag = &xml[lt..=gt];
        pos = gt + 1;

        let inner = tag.trim_start_matches('<').trim_end_matches('>').trim();
        if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let is_closing = inner.starts_with('/');
        let is_self_closing = inner.ends_with('/');
        let name_part = inner
            .trim_start_matches('/')
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let local_tag = name_part.rsplit(':').next().unwrap_or(name_part);

        if local_tag.eq_ignore_ascii_case("ItemType") {
            if is_closing {
                cur_item_type = None;
            } else {
                cur_item_type = extract_xml_attr_ci(tag, "type").map(|t| t.to_ascii_lowercase());
                if is_self_closing {
                    cur_item_type = None;
                }
            }
        } else if local_tag.eq_ignore_ascii_case("Verb") && !is_closing {
            if let Some(ref item_type) = cur_item_type
                && let Some(raw_clsid) = extract_xml_attr_ci(tag, "clsid")
                && let Some(clsid) = normalize_braced_guid(&raw_clsid)
            {
                let key = (item_type.clone(), clsid);
                if seen.insert(key.clone()) {
                    out.push(key);
                }
            }
        }
    }
    out
}

/// Parses `<*Class Id="..." Path="..." />` entries from an `AppxManifest.xml`
/// and maps normalized uppercase braced CLSIDs to their relative DLL paths.
pub fn parse_appx_com_class_dlls(xml: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    if !xml.contains("ComServer") && !xml.contains("comServer") {
        return map;
    }
    let mut pos = 0usize;
    let bytes = xml.as_bytes();
    while pos < bytes.len() {
        let Some(rel_lt) = xml[pos..].find('<') else {
            break;
        };
        let lt = pos + rel_lt;
        let Some(rel_gt) = xml[lt..].find('>') else {
            break;
        };
        let gt = lt + rel_gt;
        let tag = &xml[lt..=gt];
        pos = gt + 1;

        let inner = tag.trim_start_matches('<').trim_end_matches('>').trim();
        if inner.is_empty() || inner.starts_with('/') || inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let name_part = inner
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let local_tag = name_part.rsplit(':').next().unwrap_or(name_part);
        if local_tag.eq_ignore_ascii_case("Class")
            && let Some(raw_id) = extract_xml_attr_ci(tag, "id")
            && let Some(clsid) = normalize_braced_guid(&raw_id)
            && let Some(dll_rel) = extract_xml_attr_ci(tag, "path")
            && !dll_rel.is_empty()
        {
            map.entry(clsid).or_insert(dll_rel);
        }
    }
    map
}

static LIVE_CTX_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
const LIVE_CTX_MAX_WORKERS: usize = 4;
const LIVE_CTX_MAX_QUEUE: usize = 32;

struct CtxScheduler {
    epoch: u64,
    active_workers: usize,
    queue: std::collections::VecDeque<(String, String, u64)>,
    waiters: std::collections::HashMap<String, Vec<(isize, u32, u64)>>,
}

fn ctx_scheduler() -> &'static std::sync::Mutex<CtxScheduler> {
    static SCHED: std::sync::OnceLock<std::sync::Mutex<CtxScheduler>> = std::sync::OnceLock::new();
    SCHED.get_or_init(|| {
        std::sync::Mutex::new(CtxScheduler {
            epoch: 1,
            active_workers: 0,
            queue: std::collections::VecDeque::new(),
            waiters: std::collections::HashMap::new(),
        })
    })
}

/// Atomically advances epoch, clears pending queue & waiters in ONE critical section (eliminating
/// fresh-epoch races), clears the snapshot cache, and notifies cancelled waiters outside the lock.
pub fn invalidate_live_context_menu_cache() {
    let (new_epoch, cancelled): (u64, Vec<(isize, u32, u64)>) = if let Ok(mut s) = ctx_scheduler().lock() {
        s.epoch = s.epoch.wrapping_add(1);
        LIVE_CTX_EPOCH.store(s.epoch, std::sync::atomic::Ordering::Release);
        s.queue.clear();
        let drained = s.waiters.drain().flat_map(|(_, v)| v).collect();
        (s.epoch, drained)
    } else {
        (LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire), Vec::new())
    };
    if let Ok(mut g) = live_ctx_cache().lock() {
        // Retain entries belonging to new_epoch or later so a concurrent fresh-epoch store is never wiped!
        let keep_prefix = format!("g{new_epoch}:");
        g.retain(|k, _| {
            k.starts_with(&keep_prefix)
                || k.strip_prefix('g')
                    .and_then(|rest| rest.split_once(':'))
                    .and_then(|(ep, _)| ep.parse::<u64>().ok())
                    .is_some_and(|ep| ep >= new_epoch)
        });
    }
    win_reg::notify_ctx_waiters(&cancelled);
}

/// Computes an exact normalized object-identity cache key for a specific epoch.
pub fn cache_key_for_path_at_epoch(target_path: &str, epoch: u64) -> String {
    let trimmed = target_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let norm = trimmed.replace('/', "\\");
    let stripped = if norm.len() > 3 {
        norm.trim_end_matches('\\')
    } else {
        norm.as_str()
    };
    format!("g{epoch}:{}", stripped.to_ascii_lowercase())
}

/// Computes an exact normalized object-identity cache key scoped by current epoch so distinct files,
/// folders, non-existent paths, or UNC shares NEVER alias each other in cache.
pub fn cache_key_for_path(target_path: &str) -> String {
    let epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    cache_key_for_path_at_epoch(target_path, epoch)
}

/// Parses a Windows icon location string such as `"C:\\App\\foo.dll,-101"` or `"\"C:\\a.ico\""`
/// into `(clean_path, icon_index)`.
pub fn parse_icon_location_spec(raw: &str) -> (String, i32) {
    let s = raw.trim().trim_matches('"').trim();
    if let Some((left, right)) = s.rsplit_once(',')
        && let Ok(idx) = right.trim().parse::<i32>()
    {
        return (left.trim().trim_matches('"').to_string(), idx);
    }
    (s.to_string(), 0)
}

/// Distinguishes real Windows GDI HBITMAP handles (including 64-bit sign-extended handles like
/// `0xffffffffec0535ff`) from null and Win32 `HBMMENU_*` pseudo-handles (`-1` and `1..=16`).
pub fn is_valid_menu_hbitmap_raw(raw_ptr: isize) -> bool {
    !(raw_ptr == 0 || raw_ptr == -1 || (1..=16).contains(&raw_ptr))
}

const LIVE_CTX_TTL_OK_SECS: u64 = 1800;
const LIVE_CTX_TTL_EMPTY_SECS: u64 = 3;
const LIVE_CTX_MAX_ENTRIES: usize = 128;

fn live_ctx_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<ShellExtEntry>)>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<ShellExtEntry>)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Computes a type-bucket cache key (`drive` / `dir` / `ext:.txt` / `file_noext`) scoped by epoch
/// so right-clicking any `.txt` file or folder reuses the already-warmed Shell extension set in <0.1ms.
pub fn type_bucket_key_for_path_at_epoch(target_path: &str, is_dir: bool, epoch: u64) -> String {
    let trimmed = target_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let norm = trimmed.replace('/', "\\");
    let b = norm.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || (b.len() == 3 && b[2] == b'\\')) {
        return format!("g{epoch}:bucket:drive");
    }
    if is_dir {
        return format!("g{epoch}:bucket:dir");
    }
    if let Some(ext) = Path::new(&norm).extension().and_then(|e| e.to_str()) {
        let low = ext.trim().to_ascii_lowercase();
        if !low.is_empty() {
            return format!("g{epoch}:bucket:ext:.{low}");
        }
    }
    format!("g{epoch}:bucket:file_noext")
}

const LUMA_STEM_TOKEN: &str = "{__LUMA_STEM__}";

fn stem_for_bucket_template(target_path: &str) -> Option<String> {
    let trimmed = target_path.trim().trim_end_matches(['\\', '/']);
    let leaf = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
    let stem = match leaf.rfind('.') {
        Some(idx) if idx > 0 => &leaf[..idx],
        _ => leaf,
    };
    if stem.len() >= 2 {
        Some(stem.to_string())
    } else {
        None
    }
}

fn replace_quoted_stem(text: &str, from_stem: &str, to_stem: &str) -> String {
    if from_stem.is_empty() || from_stem == to_stem {
        return text.to_string();
    }
    // Replace stem inside quotes (e.g. `"probe.7z"` -> `"alpha-review.7z"`, `"probe.zip"` -> `"alpha-review.zip"`)
    // and standalone `probe.` filename prefixes generated by archivers (7-Zip / WinRAR / Bandizip).
    let quoted_dot = format!("\"{from_stem}.");
    let repl_quoted_dot = format!("\"{to_stem}.");
    let mut out = text.replace(&quoted_dot, &repl_quoted_dot);
    let quoted_exact = format!("\"{from_stem}\"");
    let repl_quoted_exact = format!("\"{to_stem}\"");
    out = out.replace(&quoted_exact, &repl_quoted_exact);
    out
}

fn templatize_bucket_entries(items: &[ShellExtEntry], source_path: &str) -> Vec<ShellExtEntry> {
    let Some(stem) = stem_for_bucket_template(source_path) else {
        return items.to_vec();
    };
    items
        .iter()
        .map(|e| {
            let mut c = e.clone();
            c.label = replace_quoted_stem(&c.label, &stem, LUMA_STEM_TOKEN);
            c.command = replace_quoted_stem(&c.command, &stem, LUMA_STEM_TOKEN);
            for sub in &mut c.sub_items {
                sub.label = replace_quoted_stem(&sub.label, &stem, LUMA_STEM_TOKEN);
                sub.command = replace_quoted_stem(&sub.command, &stem, LUMA_STEM_TOKEN);
            }
            c
        })
        .collect()
}

fn materialize_bucket_entries(items: &[ShellExtEntry], target_path: &str) -> Vec<ShellExtEntry> {
    let Some(stem) = stem_for_bucket_template(target_path) else {
        return items.to_vec();
    };
    items
        .iter()
        .map(|e| {
            let mut c = e.clone();
            c.label = c.label.replace(LUMA_STEM_TOKEN, &stem);
            c.command = c.command.replace(LUMA_STEM_TOKEN, &stem);
            for sub in &mut c.sub_items {
                sub.label = sub.label.replace(LUMA_STEM_TOKEN, &stem);
                sub.command = sub.command.replace(LUMA_STEM_TOKEN, &stem);
            }
            c
        })
        .collect()
}

/// Returns cached live context menu entries in O(1) (<0.1ms) if within TTL (exact path first, then type-bucket).
pub fn get_cached_live_context_menu_items(target_path: &str) -> Option<Vec<ShellExtEntry>> {
    let epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    let exact_key = cache_key_for_path_at_epoch(target_path, epoch);
    if exact_key.is_empty() {
        return None;
    }
    let is_dir = Path::new(target_path).is_dir();
    let bucket_key = type_bucket_key_for_path_at_epoch(target_path, is_dir, epoch);
    let mut guard = live_ctx_cache().lock().ok()?;
    for (idx, key) in [exact_key, bucket_key].into_iter().enumerate() {
        if key.is_empty() {
            continue;
        }
        if let Some((ts, items)) = guard.get(&key) {
            let ttl = if items.is_empty() { LIVE_CTX_TTL_EMPTY_SECS } else { LIVE_CTX_TTL_OK_SECS };
            if ts.elapsed().as_secs() < ttl {
                return Some(if idx == 1 {
                    materialize_bucket_entries(items, target_path)
                } else {
                    items.clone()
                });
            }
            guard.remove(&key);
        }
    }
    None
}

fn store_live_ctx_cache_for_epoch(target_path: &str, req_epoch: u64, items: &[ShellExtEntry]) -> bool {
    let exact_key = cache_key_for_path_at_epoch(target_path, req_epoch);
    if exact_key.is_empty() {
        return false;
    }
    if LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire) != req_epoch {
        return false;
    }
    let is_dir = Path::new(target_path).is_dir();
    let bucket_key = type_bucket_key_for_path_at_epoch(target_path, is_dir, req_epoch);
    let bucket_items = templatize_bucket_entries(items, target_path);
    if let Ok(mut guard) = live_ctx_cache().lock() {
        if LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire) != req_epoch {
            return false;
        }
        let now = std::time::Instant::now();
        let insert_one = |g: &mut std::collections::HashMap<String, (std::time::Instant, Vec<ShellExtEntry>)>, k: String, val: Vec<ShellExtEntry>| {
            if g.len() >= LIVE_CTX_MAX_ENTRIES && !g.contains_key(&k) {
                if let Some(oldest_k) = g.iter().min_by_key(|(_, (ts, _))| *ts).map(|(ok, _)| ok.clone()) {
                    g.remove(&oldest_k);
                }
            }
            g.insert(k, (now, val));
        };
        insert_one(&mut guard, exact_key, items.to_vec());
        if !items.is_empty() && !bucket_key.is_empty() {
            insert_one(&mut guard, bucket_key, bucket_items);
        }
        return true;
    }
    false
}

/// Pre-warms common type-buckets (directory + top extensions) once on a low-priority background thread
/// so right-clicking in luma-files opens instantaneously without a loading placeholder.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn prewarm_common_shell_ext_buckets() {
    #[cfg(windows)]
    {
        static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("luma-ext-prewarm".into())
            .spawn(|| {
                let probe_root = std::env::temp_dir().join(format!(
                    "luma_ext_warm_{}",
                    std::process::id()
                ));
                let _ = std::fs::create_dir_all(&probe_root);
                let probe_dir = probe_root.join("folder");
                let _ = std::fs::create_dir_all(&probe_dir);
                let mut targets: Vec<std::path::PathBuf> = vec![probe_dir];
                for ext in ["txt", "zip", "png", "jpg", "pdf", "exe", "rs", "md"] {
                    let f = probe_root.join(format!("probe.{ext}"));
                    if std::fs::write(&f, b"").is_ok() {
                        targets.push(f);
                    }
                }
                let epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
                for tp in &targets {
                    let s = tp.to_string_lossy();
                    if get_cached_live_context_menu_items(&s).is_none() {
                        let items = win_reg::query_live_context_menu_items(&s);
                        if !items.is_empty() {
                            store_live_ctx_cache_for_epoch(&s, epoch, &items);
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&probe_root);
            });
    }
}

#[cfg(windows)]
mod win_reg {
    use super::*;
    use windows::core::{Interface, HSTRING, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT,
        HKEY_CURRENT_USER, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn read_reg_string(hkey: HKEY, value_name: Option<&str>) -> Option<String> {
        let mut vtype = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        let vname = value_name.map(HSTRING::from);
        let vptr = vname
            .as_ref()
            .map(|h| windows::core::PCWSTR(h.as_ptr()))
            .unwrap_or(windows::core::PCWSTR::null());
        unsafe {
            if RegQueryValueExW(hkey, vptr, None, Some(&mut vtype), None, Some(&mut size)).is_err()
                || size < 2
            {
                return None;
            }
            if vtype != REG_SZ && vtype != REG_EXPAND_SZ {
                return None;
            }
            let mut buf = vec![0u16; (size as usize / 2) + 1];
            if RegQueryValueExW(
                hkey,
                vptr,
                None,
                Some(&mut vtype),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut size),
            )
            .is_err()
            {
                return None;
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        }
    }

    fn has_reg_value(hkey: HKEY, value_name: &str) -> bool {
        let vname = HSTRING::from(value_name);
        let mut size = 0u32;
        unsafe {
            RegQueryValueExW(
                hkey,
                windows::core::PCWSTR(vname.as_ptr()),
                None,
                None,
                None,
                Some(&mut size),
            )
            .is_ok()
        }
    }

    fn resolve_indirect_string(raw: &str) -> Option<String> {
        use windows::Win32::UI::Shell::SHLoadIndirectString;
        let src = HSTRING::from(raw);
        let mut buf = [0u16; 260];
        unsafe {
            if SHLoadIndirectString(&src, &mut buf, None).is_ok() {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    fn scan_scope(
        root: HKEY,
        subkey: &str,
        scope: ShellExtScope,
        out: &mut Vec<ShellExtEntry>,
        seen_cmds: &mut HashSet<String>,
    ) {
        let sk = HSTRING::from(subkey);
        let mut hparent = HKEY::default();
        unsafe {
            if RegOpenKeyExW(root, &sk, Some(0), KEY_READ, &mut hparent).is_err() {
                return;
            }
            let mut idx = 0u32;
            let mut name_buf = [0u16; 256];
            loop {
                let mut name_len = name_buf.len() as u32;
                let res = RegEnumKeyExW(
                    hparent,
                    idx,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                );
                if res.is_err() {
                    break;
                }
                idx += 1;
                if idx > 120 {
                    break;
                }
                let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                if is_builtin_or_noisy_verb(&key_name) {
                    continue;
                }
                let verb_path = HSTRING::from(format!("{subkey}\\{key_name}"));
                let mut hverb = HKEY::default();
                if RegOpenKeyExW(root, &verb_path, Some(0), KEY_READ, &mut hverb).is_err() {
                    continue;
                }
                let skip = has_reg_value(hverb, "LegacyDisable")
                    || has_reg_value(hverb, "ProgrammaticAccessOnly")
                    || has_reg_value(hverb, "Extended");
                let raw_lbl = read_reg_string(hverb, Some("MUIVerb"))
                    .or_else(|| read_reg_string(hverb, None))
                    .unwrap_or_else(|| key_name.clone());
                let has_modern_handler = has_reg_value(hverb, "ExplorerCommandHandler")
                    || has_reg_value(hverb, "DelegateExecute")
                    || has_reg_value(hverb, "SubCommands");
                let _ = RegCloseKey(hverb);
                if skip {
                    continue;
                }
                let resolved_lbl = if raw_lbl.starts_with('@') {
                    resolve_indirect_string(&raw_lbl).unwrap_or_default()
                } else {
                    raw_lbl
                };
                let label = clean_menu_label(&resolved_lbl);
                if label.is_empty() || label.chars().count() > 64 {
                    continue;
                }

                let cmd_path = HSTRING::from(format!("{subkey}\\{key_name}\\command"));
                let mut hcmd = HKEY::default();
                let command = if RegOpenKeyExW(root, &cmd_path, Some(0), KEY_READ, &mut hcmd).is_ok() {
                    let cmd_opt = read_reg_string(hcmd, None);
                    let _ = RegCloseKey(hcmd);
                    match cmd_opt {
                        Some(c) => c,
                        None if has_modern_handler => format!("verb:{key_name}"),
                        None => continue,
                    }
                } else if has_modern_handler {
                    format!("verb:{key_name}")
                } else {
                    continue;
                };
                let norm_cmd = command.to_ascii_lowercase();
                if !seen_cmds.insert(norm_cmd) {
                    continue;
                }
                let scope_tag = match scope {
                    ShellExtScope::File => "file",
                    ShellExtScope::Directory => "dir",
                    ShellExtScope::Background => "bg",
                    ShellExtScope::Drive => "drive",
                    ShellExtScope::FileExt => "ext",
                };
                out.push(ShellExtEntry {
                    id: format!("ext:{scope_tag}:{}", key_name.to_ascii_lowercase()),
                    label,
                    command,
                    scope,
                    icon_bgra: None,
                    sub_items: Vec::new(),
                });
            }
            let _ = RegCloseKey(hparent);
        }
    }

    fn is_builtin_shellex_handler(name: &str) -> bool {
        let low = name.trim().to_ascii_lowercase();
        if low.is_empty() {
            return true;
        }
        matches!(
            low.as_str(),
            "open with"
                | "open with encryptionmenu"
                | "workfolders"
                | "sharing"
                | "epp"
                | "offline files"
                | "encryptionmenu"
                | "modernsharing"
                | "pintostartscreen"
                | "copyaspathmenu"
                | "sendto"
                | "library location"
                | "new"
                | "briefcasemenu"
                | "file_sync"
                | "sync"
                | "windows.modernshare"
                | "windows.share"
                | "shellfolder"
        )
    }

    fn scan_shellex_handlers(
        root: HKEY,
        subkey: &str,
        scope: ShellExtScope,
        out: &mut Vec<ShellExtEntry>,
        seen_cmds: &mut HashSet<String>,
    ) {
        let sk = HSTRING::from(subkey);
        let mut hparent = HKEY::default();
        unsafe {
            if RegOpenKeyExW(root, &sk, Some(0), KEY_READ, &mut hparent).is_err() {
                return;
            }
            let mut idx = 0u32;
            let mut name_buf = [0u16; 256];
            loop {
                let mut name_len = name_buf.len() as u32;
                let res = RegEnumKeyExW(
                    hparent,
                    idx,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                );
                if res.is_err() {
                    break;
                }
                idx += 1;
                if idx > 120 {
                    break;
                }
                let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]).trim().to_string();
                if is_builtin_shellex_handler(&key_name) {
                    continue;
                }
                let hpath = HSTRING::from(format!("{subkey}\\{key_name}"));
                let mut hsub = HKEY::default();
                if RegOpenKeyExW(root, &hpath, Some(0), KEY_READ, &mut hsub).is_err() {
                    continue;
                }
                let raw_clsid = read_reg_string(hsub, None).unwrap_or_default();
                let _ = RegCloseKey(hsub);
                let clsid = if raw_clsid.starts_with('{') {
                    raw_clsid
                } else if key_name.starts_with('{') {
                    key_name.clone()
                } else {
                    continue;
                };
                let cmd_key = format!("shellex:{}", clsid.to_ascii_lowercase());
                if !seen_cmds.insert(cmd_key.clone()) {
                    continue;
                }
                let scope_tag = match scope {
                    ShellExtScope::File => "file",
                    ShellExtScope::Directory => "dir",
                    ShellExtScope::Background => "bg",
                    ShellExtScope::Drive => "drive",
                    ShellExtScope::FileExt => "ext",
                };
                let resolved_name = if key_name.starts_with('{') {
                    let clsid_key = HSTRING::from(format!("CLSID\\{clsid}"));
                    let mut hcl = HKEY::default();
                    if RegOpenKeyExW(HKEY_CLASSES_ROOT, &clsid_key, Some(0), KEY_READ, &mut hcl).is_ok() {
                        let nm = read_reg_string(hcl, None).unwrap_or_default();
                        let _ = RegCloseKey(hcl);
                        nm
                    } else {
                        String::new()
                    }
                } else {
                    key_name.clone()
                };
                let label = clean_menu_label(&resolved_name);
                if label.is_empty() {
                    continue;
                }
                out.push(ShellExtEntry {
                    id: format!("shellex:{scope_tag}:{}", key_name.to_ascii_lowercase()),
                    label,
                    command: cmd_key,
                    scope,
                    icon_bgra: None,
                    sub_items: Vec::new(),
                });
            }
            let _ = RegCloseKey(hparent);
        }
    }

    pub fn scan_catalog() -> ShellExtCatalog {
        let mut cat = ShellExtCatalog::default();
        let mut seen_file = HashSet::new();
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\*\\shell", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_scope(HKEY_CLASSES_ROOT, "*\\shell", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "*\\shellex\\ContextMenuHandlers", ShellExtScope::File, &mut cat.file, &mut seen_file);

        let mut seen_dir = HashSet::new();
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\Directory\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_scope(HKEY_CLASSES_ROOT, "Directory\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "Directory\\shellex\\ContextMenuHandlers", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\Folder\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_scope(HKEY_CLASSES_ROOT, "Folder\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "Folder\\shellex\\ContextMenuHandlers", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);

        let mut seen_bg = HashSet::new();
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\Directory\\Background\\shell", ShellExtScope::Background, &mut cat.background, &mut seen_bg);
        scan_scope(HKEY_CLASSES_ROOT, "Directory\\Background\\shell", ShellExtScope::Background, &mut cat.background, &mut seen_bg);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "Directory\\Background\\shellex\\ContextMenuHandlers", ShellExtScope::Background, &mut cat.background, &mut seen_bg);

        // AllFilesystemObjects applies to both files and folders in Windows Shell
        scan_scope(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shell", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_scope(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shellex\\ContextMenuHandlers", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shellex\\ContextMenuHandlers", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);

        let mut seen_drv = HashSet::new();
        scan_scope(HKEY_CLASSES_ROOT, "Drive\\shell", ShellExtScope::Drive, &mut cat.drive, &mut seen_drv);

        cat.send_to = scan_send_to();
        cat
    }

    pub fn scan_verbs_for_extension(ext_no_dot: &str) -> Vec<ShellExtEntry> {
        let ext = ext_no_dot.trim().trim_start_matches('.').to_ascii_lowercase();
        if ext.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let sub = format!("SystemFileAssociations\\.{ext}\\shell");
        scan_scope(HKEY_CLASSES_ROOT, &sub, ShellExtScope::FileExt, &mut out, &mut seen);
        out
    }

    fn open_native_icom_menu_at_cursor(target_path: &str) {
        use std::ffi::c_void;
        use windows::core::{PCSTR, PCWSTR};
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            IContextMenu, IShellFolder, SHBindToParent, SHParseDisplayName, CMF_CANRENAME, CMF_EXPLORE, CMF_ITEMMENU, CMF_NORMAL, CMINVOKECOMMANDINFO,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow, TrackPopupMenuEx,
            TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
        };
        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let com_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let com_ok = com_hr.is_ok();
            if com_hr.is_err() && com_hr.0 != -2147417850_i32 {
                return;
            }
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let mut sfgao = 0u32;
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, Some(&mut sfgao)).is_ok()
                && !pidl.is_null()
            {
                let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_pidl))
                    && !child_pidl.is_null()
                {
                    let apidl = [child_pidl as *const ITEMIDLIST];
                    let owner = GetForegroundWindow();
                    if let Ok(ctx) = folder.GetUIObjectOf::<IContextMenu>(owner, &apidl, None) {
                        if let Ok(hmenu) = CreatePopupMenu() {
                            if ctx.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE | CMF_ITEMMENU | CMF_CANRENAME).is_ok() {
                                let mut pt = POINT::default();
                                let _ = GetCursorPos(&mut pt);
                                let cmd = TrackPopupMenuEx(
                                    hmenu,
                                    (TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD).0,
                                    pt.x,
                                    pt.y,
                                    owner,
                                    None,
                                );
                                if cmd.0 > 0 {
                                    let id = (cmd.0 - 1) as usize;
                                    let ici = CMINVOKECOMMANDINFO {
                                        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                                        hwnd: owner,
                                        lpVerb: PCSTR(id as *const u8),
                                        nShow: SW_SHOWNORMAL.0,
                                        ..Default::default()
                                    };
                                    let _ = ctx.InvokeCommand(&ici);
                                }
                            }
                            let _ = DestroyMenu(hmenu);
                        }
                    }
                }
                CoTaskMemFree(Some(pidl as *const c_void));
            }
            if com_ok {
                CoUninitialize();
            }
        }
    }

    fn is_duplicate_builtin_live_label(clean_label: &str) -> bool {
        let stripped = clean_label
            .split('(')
            .next()
            .unwrap_or(clean_label)
            .trim()
            .to_ascii_lowercase();
        matches!(
            stripped.as_str(),
            "打开"
                | "open"
                | "在新标签页中打开"
                | "open in new tab"
                | "剪切"
                | "cut"
                | "复制"
                | "copy"
                | "粘贴"
                | "paste"
                | "删除"
                | "delete"
                | "重命名"
                | "rename"
                | "属性"
                | "properties"
                | "发送到"
                | "send to"
                | "在终端中打开"
                | "open in terminal"
                | "复制文件地址"
                | "复制路径"
                | "copy as path"
                | "以管理员身份运行"
                | "run as administrator"
                | "打开方式"
                | "open with"
        )
    }

    /// Queries Windows Shell's real `IContextMenu::QueryContextMenu` for `target_path`
    /// and returns EVERY third-party / Shell extension entry with its true localized title
    /// (e.g. `使用 OPPO 互联分享`, `查看文件占用`, `火绒安全软件`, `Open project in ChatGPT`,
    /// `批量重命名`, `使用 Visual Studio 打开`, `获取超级管理员权限`, `7-Zip`, `CRC SHA`, `同步或备份此文件夹`).
    pub fn query_live_context_menu_items(target_path: &str) -> Vec<ShellExtEntry> {
        let req_epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        query_live_context_menu_items_at_epoch(target_path, req_epoch)
    }

    fn query_live_context_menu_items_at_epoch(target_path: &str, req_epoch: u64) -> Vec<ShellExtEntry> {
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            IContextMenu, IShellFolder, SHBindToParent, SHParseDisplayName, CMF_CANRENAME, CMF_EXPLORE, CMF_ITEMMENU, CMF_NORMAL,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW,
            GetMenuStringW, MENUITEMINFOW, MFT_SEPARATOR, MF_BYPOSITION, MIIM_BITMAP, MIIM_FTYPE,
            MIIM_ID, MIIM_STRING, MIIM_SUBMENU,
        };

        let mut out = Vec::new();
        if target_path.is_empty() || target_path.to_ascii_lowercase().starts_with("shell:") {
            return out;
        }
        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut seen_labels = HashSet::new();
        unsafe {
            let com_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let com_ok = com_hr.is_ok();
            if com_hr.is_err() && com_hr.0 != -2147417850_i32 {
                return out;
            }
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let mut sfgao = 0u32;
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, Some(&mut sfgao)).is_ok()
                && !pidl.is_null()
            {
                let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_pidl))
                    && !child_pidl.is_null()
                {
                    let apidl = [child_pidl as *const ITEMIDLIST];
                    let owner = windows::Win32::Foundation::HWND::default();
                    if let Ok(ctx) = folder.GetUIObjectOf::<IContextMenu>(owner, &apidl, None)
                        && let Ok(hmenu) = CreatePopupMenu()
                    {
                        if ctx.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE | CMF_ITEMMENU | CMF_CANRENAME).is_ok() {
                            let count = GetMenuItemCount(Some(hmenu)).max(0) as u32;
                            for pos in 0..count {
                                let mut txt_buf = [0u16; 256];
                                let mut mii = MENUITEMINFOW {
                                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                                    fMask: MIIM_STRING | MIIM_ID | MIIM_SUBMENU | MIIM_FTYPE | MIIM_BITMAP,
                                    dwTypeData: PWSTR(txt_buf.as_mut_ptr()),
                                    cch: (txt_buf.len() - 1) as u32,
                                    ..Default::default()
                                };
                                if GetMenuItemInfoW(hmenu, pos, true, &mut mii).is_ok() {
                                    if (mii.fType.0 & MFT_SEPARATOR.0) != 0 {
                                        continue;
                                    }
                                    let mut len = txt_buf.iter().position(|&c| c == 0).unwrap_or(0);
                                    if len == 0 {
                                        let copied = GetMenuStringW(hmenu, pos, Some(&mut txt_buf), MF_BYPOSITION);
                                        len = (copied as usize).min(txt_buf.len());
                                    }
                                    if len == 0 {
                                        continue;
                                    }
                                    let raw = String::from_utf16_lossy(&txt_buf[..len]);
                                    let clean = clean_menu_label(&raw);
                                    if clean.is_empty() || is_duplicate_builtin_live_label(&clean) {
                                        continue;
                                    }
                                    let norm_lbl = clean.to_ascii_lowercase();
                                    if !seen_labels.insert(norm_lbl.clone()) {
                                        continue;
                                    }
                                    let has_sub = !mii.hSubMenu.0.is_null();
                                    let mut sub_items = Vec::new();
                                    if has_sub {
                                        if let Ok(ctx2) = ctx.cast::<windows::Win32::UI::Shell::IContextMenu2>() {
                                            let _ = ctx2.HandleMenuMsg(
                                                windows::Win32::UI::WindowsAndMessaging::WM_INITMENUPOPUP,
                                                windows::Win32::Foundation::WPARAM(mii.hSubMenu.0 as usize),
                                                windows::Win32::Foundation::LPARAM(pos as isize),
                                            );
                                        }
                                        let sub_cnt = GetMenuItemCount(Some(mii.hSubMenu)).max(0) as u32;
                                        for sp in 0..sub_cnt.min(32) {
                                            let mut stxt = [0u16; 256];
                                            let mut smii = MENUITEMINFOW {
                                                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                                                fMask: MIIM_STRING | MIIM_ID | MIIM_FTYPE,
                                                dwTypeData: PWSTR(stxt.as_mut_ptr()),
                                                cch: (stxt.len() - 1) as u32,
                                                ..Default::default()
                                            };
                                            if GetMenuItemInfoW(mii.hSubMenu, sp, true, &mut smii).is_ok() {
                                                if (smii.fType.0 & MFT_SEPARATOR.0) != 0 {
                                                    continue;
                                                }
                                                let mut slen = stxt.iter().position(|&c| c == 0).unwrap_or(0);
                                                if slen == 0 {
                                                    let copied = GetMenuStringW(mii.hSubMenu, sp, Some(&mut stxt), MF_BYPOSITION);
                                                    slen = (copied as usize).min(stxt.len());
                                                }
                                                if slen == 0 {
                                                    continue;
                                                }
                                                let sclean = clean_menu_label(&String::from_utf16_lossy(&stxt[..slen]));
                                                if !sclean.is_empty() {
                                                    sub_items.push(ShellExtSubItem {
                                                        label: sclean.clone(),
                                                        command: format!("icom_sub:{clean}\t{sclean}"),
                                                    });
                                                }
                                            }
                                        }
                                    }
                                    let display_lbl = if has_sub {
                                        format!("{clean} ▸")
                                    } else {
                                        clean.clone()
                                    };
                                    let icon_bgra = if is_valid_menu_hbitmap_raw(mii.hbmpItem.0 as isize) {
                                        hbitmap_to_premul_bgra(mii.hbmpItem)
                                    } else {
                                        None
                                    }
                                    .or_else(|| fallback_icon_for_live_label(&clean));
                                    out.push(ShellExtEntry {
                                        id: format!("icom:{norm_lbl}"),
                                        label: display_lbl,
                                        command: format!("icom:{}:{clean}", if has_sub { 1 } else { 0 }),
                                        scope: ShellExtScope::FileExt,
                                        icon_bgra,
                                        sub_items,
                                    });
                                }
                            }
                        }
                        let _ = DestroyMenu(hmenu);
                    }
                }
                CoTaskMemFree(Some(pidl as *const c_void));
            }
            query_packaged_explorer_commands_in_com(target_path, &mut seen_labels, &mut out);
            if com_ok {
                CoUninitialize();
            }
        }
        let _ = store_live_ctx_cache_for_epoch(target_path, req_epoch, &out);
        out
    }

    pub(super) fn notify_ctx_waiters(waiters: &[(isize, u32, u64)]) {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

        for &(hwnd_raw, msg_id, sid) in waiters {
            if hwnd_raw != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_raw as *mut c_void)),
                        msg_id,
                        WPARAM(sid as usize),
                        LPARAM(0),
                    );
                }
            }
        }
    }

    pub fn prefetch_live_context_menu_async(
        target_path: String,
        notify_hwnd_raw: isize,
        notify_msg: u32,
        session_id: u64,
    ) {
        use std::sync::atomic::Ordering;

        if target_path.trim().is_empty() {
            return;
        }
        if get_cached_live_context_menu_items(&target_path).is_some() {
            notify_ctx_waiters(&[(notify_hwnd_raw, notify_msg, session_id)]);
            return;
        }
        // Single critical section for epoch read, waiter registration, queue push, and worker spawn decision
        let (should_spawn, overflow_notify, job_key) = {
            let Ok(mut s) = ctx_scheduler().lock() else {
                return;
            };
            let req_epoch = s.epoch;
            let key = cache_key_for_path_at_epoch(&target_path, req_epoch);
            if key.is_empty() {
                return;
            }
            if let Some(existing) = s.waiters.get_mut(&key) {
                if notify_hwnd_raw != 0 {
                    existing.push((notify_hwnd_raw, notify_msg, session_id));
                }
                return;
            }
            if s.queue.len() >= LIVE_CTX_MAX_QUEUE {
                (
                    false,
                    if notify_hwnd_raw != 0 {
                        vec![(notify_hwnd_raw, notify_msg, session_id)]
                    } else {
                        Vec::new()
                    },
                    key,
                )
            } else {
                let mut w = Vec::new();
                if notify_hwnd_raw != 0 {
                    w.push((notify_hwnd_raw, notify_msg, session_id));
                }
                s.waiters.insert(key.clone(), w);
                s.queue.push_back((target_path, key.clone(), req_epoch));
                let spawn = if s.active_workers < LIVE_CTX_MAX_WORKERS {
                    s.active_workers += 1;
                    true
                } else {
                    false
                };
                (spawn, Vec::new(), key)
            }
        };
        if !overflow_notify.is_empty() {
            notify_ctx_waiters(&overflow_notify);
            return;
        }
        if !should_spawn {
            return;
        }
        let spawn_res = std::thread::Builder::new()
            .name("luma-ctx-prefetch".into())
            .spawn(move || {
                loop {
                    // Atomically pop next job OR retire worker under the SAME lock (eliminates retire-race!)
                    let next_job = {
                        let Ok(mut s) = ctx_scheduler().lock() else {
                            break;
                        };
                        if let Some(job) = s.queue.pop_front() {
                            Some(job)
                        } else {
                            s.active_workers = s.active_workers.saturating_sub(1);
                            None
                        }
                    };
                    let Some((tp, jkey, jepoch)) = next_job else {
                        break;
                    };
                    if LIVE_CTX_EPOCH.load(Ordering::Acquire) == jepoch {
                        let _ = query_live_context_menu_items_at_epoch(&tp, jepoch);
                    }
                    let waiters = ctx_scheduler()
                        .lock()
                        .ok()
                        .and_then(|mut s| s.waiters.remove(&jkey))
                        .unwrap_or_default();
                    notify_ctx_waiters(&waiters);
                }
            });
        if spawn_res.is_err() {
            let dropped = if let Ok(mut s) = ctx_scheduler().lock() {
                s.active_workers = s.active_workers.saturating_sub(1);
                if s.active_workers == 0 {
                    s.queue.retain(|(_, k, _)| k != &job_key);
                    s.waiters.remove(&job_key).unwrap_or_default()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            notify_ctx_waiters(&dropped);
        }
    }

    fn premultiply_bgra_menu_icon(pixels: &mut [u8]) {
        let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        let any_rgb = pixels.chunks_exact(4).any(|px| px[0] != 0 || px[1] != 0 || px[2] != 0);
        if !any_alpha && any_rgb {
            for px in pixels.chunks_exact_mut(4) {
                px[3] = 255;
            }
            return;
        }
        for px in pixels.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a == 0 {
                px[0] = 0;
                px[1] = 0;
                px[2] = 0;
            } else if a < 255 {
                // Only premultiply if pixel channels exceed alpha (straight ARGB)
                if px[0] as u32 > a || px[1] as u32 > a || px[2] as u32 > a {
                    px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
                    px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
                    px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
                }
            }
        }
    }

    unsafe fn hbitmap_to_premul_bgra(hbmp: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
        use std::ffi::c_void;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, DeleteDC, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP,
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        };

        let mut bm = BITMAP::default();
        let got_obj = unsafe {
            GetObjectW(
                hbmp.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut BITMAP as *mut c_void),
            )
        };
        if got_obj == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 128 || bm.bmHeight > 128 {
            return None;
        }
        let w = bm.bmWidth as u32;
        let h = bm.bmHeight as u32;
        let screen_dc = unsafe { GetDC(None) };
        let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let lines = unsafe {
            GetDIBits(
                mem_dc,
                hbmp,
                0,
                h,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        unsafe {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
        if lines == 0 || !pixels.iter().any(|&b| b != 0) {
            // Fallback for DDB or DC-selected bitmaps: clone into an independent DIB section
            use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP};
            use windows::Win32::UI::WindowsAndMessaging::{CopyImage, IMAGE_BITMAP, LR_CREATEDIBSECTION};
            if let Ok(cloned) = (unsafe { CopyImage(windows::Win32::Foundation::HANDLE(hbmp.0), IMAGE_BITMAP, w as i32, h as i32, LR_CREATEDIBSECTION) })
                && !cloned.0.is_null()
            {
                let screen_dc2 = unsafe { GetDC(None) };
                let mem_dc2 = unsafe { CreateCompatibleDC(Some(screen_dc2)) };
                let lines2 = unsafe {
                    GetDIBits(
                        mem_dc2,
                        HBITMAP(cloned.0),
                        0,
                        h,
                        Some(pixels.as_mut_ptr() as *mut c_void),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    )
                };
                unsafe {
                    let _ = DeleteDC(mem_dc2);
                    let _ = ReleaseDC(None, screen_dc2);
                    let _ = DeleteObject(HBITMAP(cloned.0).into());
                }
                if lines2 == 0 || !pixels.iter().any(|&b| b != 0) {
                    return None;
                }
            } else {
                return None;
            }
        }
        premultiply_bgra_menu_icon(&mut pixels);
        Some((w, h, pixels))
    }

    unsafe fn hicon_to_premul_bgra(hicon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<(u32, u32, Vec<u8>)> {
        use std::ffi::c_void;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
            SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        };
        use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, DI_NORMAL};

        const SZ: i32 = 24;
        let screen_dc = unsafe { GetDC(None) };
        let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SZ,
                biHeight: -SZ,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(dib) = (unsafe { CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }) else {
            unsafe {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
            }
            return None;
        };
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(dib.into());
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
            }
            return None;
        }
        let byte_len = (SZ * SZ * 4) as usize;
        unsafe {
            std::ptr::write_bytes(bits as *mut u8, 0, byte_len);
            let old = SelectObject(mem_dc, dib.into());
            let _ = DrawIconEx(mem_dc, 0, 0, hicon, SZ, SZ, 0, None, DI_NORMAL);
            let _ = SelectObject(mem_dc, old);
        }
        let mut pixels = vec![0u8; byte_len];
        unsafe {
            std::ptr::copy_nonoverlapping(bits as *const u8, pixels.as_mut_ptr(), byte_len);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
        if !pixels.iter().any(|&b| b != 0) {
            return None;
        }
        premultiply_bgra_menu_icon(&mut pixels);
        Some((SZ as u32, SZ as u32, pixels))
    }

    unsafe fn icon_spec_to_premul_bgra(spec: &str) -> Option<(u32, u32, Vec<u8>)> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::Graphics::Gdi::DeleteObject;
        use windows::Win32::UI::Shell::{
            ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName,
            SIIGBF_BIGGERSIZEOK, SIIGBF_RESIZETOFIT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

        let (path_str, idx) = parse_icon_location_spec(spec);
        if path_str.is_empty() {
            return None;
        }
        let wide: Vec<u16> = path_str.encode_utf16().chain(std::iter::once(0)).collect();
        let lower = path_str.to_ascii_lowercase();
        if lower.ends_with(".png") || lower.ends_with(".ico") || lower.ends_with(".bmp") {
            if let Ok(factory) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(PCWSTR(wide.as_ptr()), None) })
                && let Ok(hbmp) = (unsafe { factory.GetImage(SIZE { cx: 24, cy: 24 }, SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK) })
                && !hbmp.0.is_null()
            {
                let res = unsafe { hbitmap_to_premul_bgra(hbmp) };
                unsafe { let _ = DeleteObject(hbmp.into()); }
                if res.is_some() {
                    return res;
                }
            }
        }
        let mut small = HICON::default();
        let mut large = HICON::default();
        let cnt = unsafe { ExtractIconExW(PCWSTR(wide.as_ptr()), idx, Some(&mut large), Some(&mut small), 1) };
        let res = if cnt > 0 && !small.0.is_null() {
            unsafe { hicon_to_premul_bgra(small) }
        } else if cnt > 0 && !large.0.is_null() {
            unsafe { hicon_to_premul_bgra(large) }
        } else {
            None
        };
        unsafe {
            if !small.0.is_null() {
                let _ = DestroyIcon(small);
            }
            if !large.0.is_null() {
                let _ = DestroyIcon(large);
            }
        }
        res
    }

    #[derive(Clone)]
    struct PackagedVerbInfo {
        item_type: String,
        clsid: String,
        dll_path: Option<PathBuf>,
    }

    fn read_packaged_com_dll_path(pkg_name: &str, clsid_braced: &str) -> Option<String> {
        let sub = format!(r"Software\Classes\PackagedCom\Package\{pkg_name}\Class\{clsid_braced}");
        let sub_w = HSTRING::from(sub.as_str());
        for hive in [HKEY_CURRENT_USER, windows::Win32::System::Registry::HKEY_LOCAL_MACHINE] {
            let mut hk = HKEY::default();
            if unsafe { RegOpenKeyExW(hive, &sub_w, Some(0), KEY_READ, &mut hk) }.is_ok() {
                let val = read_reg_string(hk, Some("DllPath"));
                unsafe { let _ = RegCloseKey(hk); }
                if val.is_some() {
                    return val;
                }
            }
        }
        None
    }

    fn read_all_user_store_manifest_path(pkg_name: &str) -> Option<PathBuf> {
        let sub = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Applications\{pkg_name}");
        let sub_w = HSTRING::from(sub.as_str());
        let mut hk = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
                &sub_w,
                Some(0),
                KEY_READ,
                &mut hk,
            )
        }
        .is_ok()
        {
            let val = read_reg_string(hk, Some("Path"));
            unsafe { let _ = RegCloseKey(hk); }
            if let Some(p) = val {
                let pb = PathBuf::from(p.trim());
                if pb.is_file() {
                    return Some(pb);
                }
            }
        }
        None
    }

    fn discover_packaged_explorer_commands() -> &'static [PackagedVerbInfo] {
        use std::sync::OnceLock;
        static CACHE: OnceLock<Vec<PackagedVerbInfo>> = OnceLock::new();
        CACHE.get_or_init(|| {
            let mut result = Vec::new();
            let mut seen_pair: HashSet<(String, String)> = HashSet::new();
            let mut seen_pkgs: HashSet<String> = HashSet::new();
            let roots = [
                (
                    HKEY_CURRENT_USER,
                    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
                ),
                (
                    HKEY_CLASSES_ROOT,
                    r"Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
                ),
                (
                    windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
                ),
            ];
            for (hive, sub) in roots {
                let sub_w = HSTRING::from(sub);
                let mut pkg_root = HKEY::default();
                let ok = unsafe { RegOpenKeyExW(hive, &sub_w, Some(0), KEY_READ, &mut pkg_root) };
                if ok.is_err() {
                    continue;
                }
                let mut idx = 0u32;
                let mut name_buf = [0u16; 256];
                loop {
                    let mut name_len = name_buf.len() as u32;
                    let er = unsafe {
                        RegEnumKeyExW(
                            pkg_root,
                            idx,
                            Some(PWSTR(name_buf.as_mut_ptr())),
                            &mut name_len,
                            None,
                            None,
                            None,
                            None,
                        )
                    };
                    if er.is_err() {
                        break;
                    }
                    idx += 1;
                    let pkg_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                    let pkg_low = pkg_name.to_ascii_lowercase();
                    if pkg_low.is_empty() || !seen_pkgs.insert(pkg_low) {
                        continue;
                    }
                    let pkg_w = HSTRING::from(pkg_name.as_str());
                    let mut pkg_key = HKEY::default();
                    if unsafe { RegOpenKeyExW(pkg_root, &pkg_w, Some(0), KEY_READ, &mut pkg_key) }.is_err() {
                        continue;
                    }
                    let root_dir = read_reg_string(pkg_key, Some("PackageRootFolder"));
                    unsafe {
                        let _ = RegCloseKey(pkg_key);
                    }
                    let root_pb = root_dir.as_deref().map(|s| PathBuf::from(s.trim()));

                    // Sparse packages (e.g. PowerToys New+) store ExternalLocation in PackageRootFolder,
                    // while their AppxManifest.xml lives in WindowsApps\<pkg_name> or AppxAllUserStore.
                    let mut manifest_candidates: Vec<PathBuf> = Vec::new();
                    if let Some(ref rpb) = root_pb {
                        manifest_candidates.push(rpb.join("AppxManifest.xml"));
                    }
                    manifest_candidates.push(
                        PathBuf::from(r"C:\Program Files\WindowsApps")
                            .join(&pkg_name)
                            .join("AppxManifest.xml"),
                    );
                    if let Some(aus) = read_all_user_store_manifest_path(&pkg_name) {
                        manifest_candidates.push(aus);
                    }

                    let Some((manifest_path, bytes)) = manifest_candidates
                        .into_iter()
                        .find_map(|p| std::fs::read(&p).ok().map(|b| (p, b)))
                    else {
                        continue;
                    };
                    let manifest_dir = manifest_path.parent().map(Path::to_path_buf);
                    let xml = String::from_utf8_lossy(&bytes);
                    let xml_clean = xml.trim_start_matches('\u{feff}');
                    let verbs = parse_appx_context_menu_verbs(xml_clean);
                    if verbs.is_empty() {
                        continue;
                    }
                    let class_dlls = parse_appx_com_class_dlls(xml_clean);
                    for (itype, clsid) in verbs {
                        if !seen_pair.insert((itype.clone(), clsid.clone())) {
                            continue;
                        }
                        let rel_dll = class_dlls
                            .get(&clsid)
                            .cloned()
                            .or_else(|| read_packaged_com_dll_path(&pkg_name, &clsid));
                        let resolved_dll = rel_dll.and_then(|rel| {
                            let rel_p = Path::new(rel.trim());
                            if rel_p.is_absolute() && rel_p.is_file() {
                                return Some(rel_p.to_path_buf());
                            }
                            if let Some(ref rpb) = root_pb {
                                let cand = rpb.join(rel_p);
                                if cand.is_file() {
                                    return Some(cand);
                                }
                            }
                            if let Some(ref mdir) = manifest_dir {
                                let cand = mdir.join(rel_p);
                                if cand.is_file() {
                                    return Some(cand);
                                }
                            }
                            None
                        });
                        result.push(PackagedVerbInfo {
                            item_type: itype,
                            clsid,
                            dll_path: resolved_dll,
                        });
                    }
                }
                unsafe {
                    let _ = RegCloseKey(pkg_root);
                }
            }
            result
        })
    }

    fn fallback_icon_for_live_label(clean_label: &str) -> Option<(u32, u32, Vec<u8>)> {
        use std::sync::OnceLock;
        static HANDLER_ICONS: OnceLock<Vec<(String, String)>> = OnceLock::new();
        let table = HANDLER_ICONS.get_or_init(|| {
            let mut pairs: Vec<(String, String)> = Vec::new();
            let scopes = [
                r"Directory\shellex\ContextMenuHandlers",
                r"*\shellex\ContextMenuHandlers",
                r"Folder\shellex\ContextMenuHandlers",
            ];
            for scope_sub in scopes {
                let sub_w = HSTRING::from(scope_sub);
                let mut root = HKEY::default();
                if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &sub_w, Some(0), KEY_READ, &mut root) }.is_err() {
                    continue;
                }
                let mut idx = 0u32;
                let mut buf = [0u16; 256];
                loop {
                    let mut len = buf.len() as u32;
                    if unsafe {
                        RegEnumKeyExW(
                            root,
                            idx,
                            Some(PWSTR(buf.as_mut_ptr())),
                            &mut len,
                            None,
                            None,
                            None,
                            None,
                        )
                    }
                    .is_err()
                    {
                        break;
                    }
                    idx += 1;
                    let hname = String::from_utf16_lossy(&buf[..len as usize]);
                    let h_w = HSTRING::from(hname.as_str());
                    let mut hk = HKEY::default();
                    if unsafe { RegOpenKeyExW(root, &h_w, Some(0), KEY_READ, &mut hk) }.is_err() {
                        continue;
                    }
                    let clsid = read_reg_string(hk, None).unwrap_or_default();
                    unsafe { let _ = RegCloseKey(hk); }
                    if let Some(norm) = normalize_braced_guid(&clsid) {
                        let inproc_sub = format!(r"CLSID\{norm}\InprocServer32");
                        let inproc_w = HSTRING::from(inproc_sub.as_str());
                        let mut ik = HKEY::default();
                        if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &inproc_w, Some(0), KEY_READ, &mut ik) }.is_ok() {
                            if let Some(dll) = read_reg_string(ik, None) {
                                let dl = dll.trim().trim_matches('"').to_string();
                                if !dl.is_empty() {
                                    pairs.push((hname.to_ascii_lowercase(), dl));
                                }
                            }
                            unsafe { let _ = RegCloseKey(ik); }
                        }
                    }
                }
                unsafe { let _ = RegCloseKey(root); }
            }
            for shell_scope in [r"Directory\shell", r"*\shell", r"Folder\shell"] {
                let sub_w = HSTRING::from(shell_scope);
                let mut root = HKEY::default();
                if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &sub_w, Some(0), KEY_READ, &mut root) }.is_err() {
                    continue;
                }
                let mut idx = 0u32;
                let mut buf = [0u16; 256];
                loop {
                    let mut len = buf.len() as u32;
                    if unsafe {
                        RegEnumKeyExW(
                            root,
                            idx,
                            Some(PWSTR(buf.as_mut_ptr())),
                            &mut len,
                            None,
                            None,
                            None,
                            None,
                        )
                    }
                    .is_err()
                    {
                        break;
                    }
                    idx += 1;
                    let vname = String::from_utf16_lossy(&buf[..len as usize]);
                    let v_w = HSTRING::from(vname.as_str());
                    let mut vk = HKEY::default();
                    if unsafe { RegOpenKeyExW(root, &v_w, Some(0), KEY_READ, &mut vk) }.is_err() {
                        continue;
                    }
                    let icon_val = read_reg_string(vk, Some("Icon"));
                    let mui = read_reg_string(vk, Some("MUIVerb"))
                        .and_then(|m| if m.starts_with('@') { resolve_indirect_string(&m) } else { Some(m) })
                        .or_else(|| read_reg_string(vk, None))
                        .unwrap_or_else(|| vname.clone());
                    unsafe { let _ = RegCloseKey(vk); }
                    if let Some(ic) = icon_val {
                        let clean_mui = clean_menu_label(&mui).to_ascii_lowercase();
                        if !clean_mui.is_empty() && !ic.trim().is_empty() {
                            pairs.push((clean_mui, ic.trim().to_string()));
                        }
                    }
                }
                unsafe { let _ = RegCloseKey(root); }
            }
            pairs
        });

        let low = clean_label.to_ascii_lowercase();
        let needle = if low.contains("7-zip") || low.contains("crc sha") {
            "7-zip"
        } else if low.contains("hex") {
            "hex"
        } else {
            low.as_str()
        };
        for (hname, dll) in table {
            if hname.contains(needle) || needle.contains(hname.as_str()) {
                // For 7-Zip, prefer sibling 7zFM.exe if present because 7-zip.dll has no embedded icon
                let mut candidate = dll.clone();
                if needle == "7-zip" {
                    if let Some(parent) = Path::new(dll).parent() {
                        let fm = parent.join("7zFM.exe");
                        if fm.is_file() {
                            candidate = fm.to_string_lossy().to_string();
                        }
                    }
                }
                if let Some(icon) = unsafe { icon_spec_to_premul_bgra(&candidate) } {
                    return Some(icon);
                }
            }
        }
        None
    }

    unsafe fn activate_explorer_command_from_dll(
        clsid: &windows::core::GUID,
        dll_path: &Path,
    ) -> Option<windows::Win32::UI::Shell::IExplorerCommand> {
        use std::ffi::c_void;
        use std::sync::{Mutex, OnceLock};
        use windows::core::{s, HRESULT, Interface, PCWSTR};
        use windows::Win32::Foundation::{FreeLibrary, HMODULE};
        use windows::Win32::System::Com::IClassFactory;
        use windows::Win32::System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
        };
        use windows::Win32::UI::Shell::IExplorerCommand;

        static LOADED_MODULES: OnceLock<Mutex<std::collections::HashMap<String, usize>>> = OnceLock::new();
        let cache = LOADED_MODULES.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
        let norm_key = dll_path.to_string_lossy().to_ascii_lowercase();

        let (hmod, freshly_loaded) = if let Some(raw) = cache.lock().ok().and_then(|g| g.get(&norm_key).copied()) {
            (HMODULE(raw as *mut c_void), false)
        } else {
            let path_w: Vec<u16> = dll_path
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let loaded = unsafe { LoadLibraryExW(PCWSTR(path_w.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH).ok()? };
            (loaded, true)
        };

        let Some(proc) = (unsafe { GetProcAddress(hmod, s!("DllGetClassObject")) }) else {
            if freshly_loaded {
                unsafe { let _ = FreeLibrary(hmod); }
            }
            return None;
        };
        type DllGetClassObjectFn = unsafe extern "system" fn(
            *const windows::core::GUID,
            *const windows::core::GUID,
            *mut *mut c_void,
        ) -> HRESULT;
        let get_class_obj: DllGetClassObjectFn = unsafe { std::mem::transmute(proc) };
        let mut raw_factory: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { get_class_obj(clsid, &IClassFactory::IID, &mut raw_factory) };
        if hr.is_err() || raw_factory.is_null() {
            if freshly_loaded {
                unsafe { let _ = FreeLibrary(hmod); }
            }
            return None;
        }
        let factory: IClassFactory = unsafe { IClassFactory::from_raw(raw_factory) };
        let Ok(cmd) = (unsafe { factory.CreateInstance::<_, IExplorerCommand>(None) }) else {
            drop(factory);
            if freshly_loaded {
                unsafe { let _ = FreeLibrary(hmod); }
            }
            return None;
        };
        if freshly_loaded {
            let release_dup = if let Ok(mut g) = cache.lock() {
                if g.contains_key(&norm_key) {
                    true
                } else {
                    g.insert(norm_key, hmod.0 as usize);
                    false
                }
            } else {
                false
            };
            if release_dup {
                // Winner already holds the single resident process reference; drop our duplicate load count
                unsafe { let _ = FreeLibrary(hmod); }
            }
        }
        Some(cmd)
    }

    unsafe fn create_explorer_command(
        clsid_braced: &str,
        dll_hint: Option<&Path>,
    ) -> Option<windows::Win32::UI::Shell::IExplorerCommand> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CLSIDFromString, CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER,
        };
        use windows::Win32::UI::Shell::IExplorerCommand;

        let wide: Vec<u16> = clsid_braced.encode_utf16().chain(std::iter::once(0)).collect();
        let clsid = unsafe { CLSIDFromString(PCWSTR(wide.as_ptr())).ok()? };
        if let Ok(cmd) = unsafe { CoCreateInstance::<_, IExplorerCommand>(&clsid, None, CLSCTX_LOCAL_SERVER) } {
            return Some(cmd);
        }
        if let Ok(cmd) = unsafe { CoCreateInstance::<_, IExplorerCommand>(&clsid, None, CLSCTX_INPROC_SERVER) } {
            return Some(cmd);
        }
        let resolved_dll = dll_hint.map(Path::to_path_buf).or_else(|| {
            discover_packaged_explorer_commands()
                .iter()
                .find(|v| v.clsid.eq_ignore_ascii_case(clsid_braced))
                .and_then(|v| v.dll_path.clone())
        });
        if let Some(ref dp) = resolved_dll {
            if let Some(cmd) = unsafe { activate_explorer_command_from_dll(&clsid, dp) } {
                return Some(cmd);
            }
        }
        None
    }

    unsafe fn query_packaged_explorer_commands_in_com(
        target_path: &str,
        seen_labels: &mut HashSet<String>,
        out: &mut Vec<ShellExtEntry>,
    ) {
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
            ECF_HASSUBCOMMANDS, ECS_DISABLED, ECS_HIDDEN,
        };

        let path_obj = Path::new(target_path);
        let is_dir = path_obj.is_dir();
        let is_drive = is_dir && target_path.len() <= 3 && target_path.as_bytes().get(1) == Some(&b':');
        let ext_dot = if !is_dir {
            path_obj
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{}", e.to_ascii_lowercase()))
                .unwrap_or_default()
        } else {
            String::new()
        };

        let mut candidates: Vec<&PackagedVerbInfo> = Vec::new();
        let mut seen_clsid: HashSet<&str> = HashSet::new();
        for info in discover_packaged_explorer_commands() {
            let itype = info.item_type.as_str();
            let matches = if is_dir {
                itype == "directory"
                    || itype == "folder"
                    || itype == "allfilesystemobjects"
                    || itype == r"directory\background"
                    || itype == "*"
                    || (is_drive && itype == "drive")
            } else {
                itype == "*"
                    || itype == "allfilesystemobjects"
                    || (!ext_dot.is_empty() && itype == ext_dot.as_str())
            };
            if matches && seen_clsid.insert(info.clsid.as_str()) {
                candidates.push(info);
            }
        }
        if candidates.is_empty() {
            return;
        }

        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(shell_item) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) }) else {
            return;
        };
        let Ok(item_array) = (unsafe { SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&shell_item) }) else {
            return;
        };

        for info in candidates {
            let clsid_str = info.clsid.as_str();
            let Some(cmd) = (unsafe { create_explorer_command(clsid_str, info.dll_path.as_deref()) }) else {
                continue;
            };
            let state = match unsafe { cmd.GetState(&item_array, true) } {
                Ok(s) => s,
                Err(_) => continue,
            };
            if (state & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                continue;
            }
            let title_pwstr = match unsafe { cmd.GetTitle(&item_array) } {
                Ok(p) if !p.0.is_null() => p,
                _ => match unsafe { cmd.GetTitle(None) } {
                    Ok(p) if !p.0.is_null() => p,
                    _ => continue,
                },
            };
            let raw = unsafe { title_pwstr.to_string().unwrap_or_default() };
            unsafe { CoTaskMemFree(Some(title_pwstr.0 as *const c_void)) };
            let clean = clean_menu_label(&raw);
            if clean.is_empty() || is_duplicate_builtin_live_label(&clean) {
                continue;
            }
            let norm_lbl = clean.to_ascii_lowercase();
            let already_present = !seen_labels.insert(norm_lbl.clone());
            if already_present {
                // Backfill missing icon on existing classic IContextMenu entry from modern IExplorerCommand::GetIcon
                if let Some(existing) = out.iter_mut().find(|e| {
                    e.label.trim_end_matches(" ▸").to_ascii_lowercase() == norm_lbl
                        && e.icon_bgra.is_none()
                }) {
                    if let Ok(icon_p) = unsafe { cmd.GetIcon(&item_array) }.or_else(|_| unsafe { cmd.GetIcon(None) })
                        && !icon_p.0.is_null()
                    {
                        let spec = unsafe { icon_p.to_string().unwrap_or_default() };
                        unsafe { CoTaskMemFree(Some(icon_p.0 as *const c_void)) };
                        existing.icon_bgra = unsafe { icon_spec_to_premul_bgra(&spec) };
                    }
                }
                continue;
            }
            let icon_bgra = match unsafe { cmd.GetIcon(&item_array) }.or_else(|_| unsafe { cmd.GetIcon(None) }) {
                Ok(icon_p) if !icon_p.0.is_null() => {
                    let spec = unsafe { icon_p.to_string().unwrap_or_default() };
                    unsafe { CoTaskMemFree(Some(icon_p.0 as *const c_void)) };
                    unsafe { icon_spec_to_premul_bgra(&spec) }
                }
                _ => None,
            };
            let flags = unsafe { cmd.GetFlags().unwrap_or(0) };
            let mut sub_items = Vec::new();
            let has_sub = if let Ok(sub_enum) = unsafe { cmd.EnumSubCommands() } {
                let mut idx = 0usize;
                loop {
                    let mut fetched = 0u32;
                    let mut one: [Option<windows::Win32::UI::Shell::IExplorerCommand>; 1] = [None];
                    if unsafe { sub_enum.Next(&mut one, Some(&mut fetched)) }.is_err() || fetched == 0 {
                        break;
                    }
                    let Some(sub_cmd) = one[0].take() else {
                        break;
                    };
                    let sf = unsafe { sub_cmd.GetFlags().unwrap_or(0) };
                    if (sf & windows::Win32::UI::Shell::ECF_ISSEPARATOR.0 as u32) != 0 {
                        continue;
                    }
                    let st = unsafe { sub_cmd.GetState(&item_array, true).unwrap_or(0) };
                    if (st & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                        continue;
                    }
                    if let Ok(tp) = unsafe { sub_cmd.GetTitle(&item_array) }
                        && !tp.0.is_null()
                    {
                        let raw_t = unsafe { tp.to_string().unwrap_or_default() };
                        unsafe { CoTaskMemFree(Some(tp.0 as *const c_void)) };
                        let sclean = clean_menu_label(&raw_t);
                        if !sclean.is_empty() {
                            sub_items.push(ShellExtSubItem {
                                label: sclean,
                                command: format!("ecmd_sub:{clsid_str}:{idx}"),
                            });
                            idx += 1;
                        }
                    }
                    if idx >= 24 {
                        break;
                    }
                }
                !sub_items.is_empty() || (flags & ECF_HASSUBCOMMANDS.0 as u32) != 0
            } else {
                (flags & ECF_HASSUBCOMMANDS.0 as u32) != 0
            };
            let display_lbl = if has_sub {
                format!("{clean} ▸")
            } else {
                clean.clone()
            };
            out.push(ShellExtEntry {
                id: format!("ecmd:{clsid_str}"),
                label: display_lbl,
                command: format!("ecmd:{}:{clsid_str}", if has_sub { 1 } else { 0 }),
                scope: ShellExtScope::FileExt,
                icon_bgra,
                sub_items,
            });
        }
    }

    unsafe fn populate_ecmd_submenu(
        parent_menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        enum_cmds: &windows::Win32::UI::Shell::IEnumExplorerCommand,
        item_array: &windows::Win32::UI::Shell::IShellItemArray,
        commands: &mut Vec<windows::Win32::UI::Shell::IExplorerCommand>,
        depth: u32,
    ) {
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            IExplorerCommand, ECF_HASSUBCOMMANDS, ECF_ISSEPARATOR, ECS_DISABLED, ECS_HIDDEN,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, MF_POPUP, MF_SEPARATOR, MF_STRING,
        };

        if depth > 4 {
            return;
        }
        loop {
            let mut slot: [Option<IExplorerCommand>; 1] = [None];
            let mut fetched = 0u32;
            let hr = unsafe { enum_cmds.Next(&mut slot, Some(&mut fetched)) };
            if hr.is_err() || fetched == 0 {
                break;
            }
            let Some(sub) = slot[0].take() else {
                break;
            };
            let flags = unsafe { sub.GetFlags().unwrap_or(0) };
            if (flags & ECF_ISSEPARATOR.0 as u32) != 0 {
                let _ = unsafe { AppendMenuW(parent_menu, MF_SEPARATOR, 0, PCWSTR::null()) };
                continue;
            }
            let state = unsafe { sub.GetState(item_array, true).unwrap_or(0) };
            if (state & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                continue;
            }
            let Ok(title_pwstr) = (unsafe { sub.GetTitle(item_array) }) else {
                continue;
            };
            if title_pwstr.0.is_null() {
                continue;
            }
            let title = unsafe { title_pwstr.to_string().unwrap_or_default() };
            unsafe { CoTaskMemFree(Some(title_pwstr.0 as *const c_void)) };
            let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let has_sub = (flags & ECF_HASSUBCOMMANDS.0 as u32) != 0;
            if has_sub
                && let Ok(child_enum) = (unsafe { sub.EnumSubCommands() })
                && let Ok(child_hmenu) = (unsafe { CreatePopupMenu() })
            {
                unsafe { populate_ecmd_submenu(child_hmenu, &child_enum, item_array, commands, depth + 1) };
                let _ = unsafe {
                    AppendMenuW(
                        parent_menu,
                        MF_POPUP,
                        child_hmenu.0 as usize,
                        PCWSTR(title_w.as_ptr()),
                    )
                };
            } else {
                commands.push(sub);
                let cmd_id = commands.len();
                let _ = unsafe { AppendMenuW(parent_menu, MF_STRING, cmd_id, PCWSTR(title_w.as_ptr())) };
            }
        }
    }

    fn invoke_packaged_explorer_command(target_path: &str, want_sub: bool, clsid_str: &str) {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{
            IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow, TrackPopupMenuEx,
            TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
        };

        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            if let Ok(shell_item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                && let Ok(item_array) = SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&shell_item)
                && let Some(cmd) = create_explorer_command(clsid_str, None)
            {
                if want_sub
                    && let Ok(enum_cmds) = cmd.EnumSubCommands()
                    && let Ok(hmenu) = CreatePopupMenu()
                {
                    let mut sub_cmds = Vec::new();
                    populate_ecmd_submenu(hmenu, &enum_cmds, &item_array, &mut sub_cmds, 0);
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let tmp_owner = create_same_thread_popup_owner();
                    let owner = if !tmp_owner.0.is_null() { tmp_owner } else { GetForegroundWindow() };
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(owner);
                    let chosen = TrackPopupMenuEx(
                        hmenu,
                        (TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD).0,
                        pt.x,
                        pt.y,
                        owner,
                        None,
                    )
                    .0 as usize;
                    if !tmp_owner.0.is_null() {
                        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(tmp_owner);
                    }
                    if chosen >= 1 && chosen <= sub_cmds.len() {
                        let _ = sub_cmds[chosen - 1].Invoke(&item_array, None);
                    }
                    let _ = DestroyMenu(hmenu);
                } else {
                    let _ = cmd.Invoke(&item_array, None);
                }
            }
            if com_ok {
                CoUninitialize();
            }
        }
    }

    fn invoke_live_icom_item(target_path: &str, want_sub: bool, target_label: &str) {
        use std::ffi::c_void;
        use windows::core::{PCSTR, PCWSTR};
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            IContextMenu, IShellFolder, SHBindToParent, SHParseDisplayName, CMF_CANRENAME, CMF_EXPLORE, CMF_ITEMMENU, CMF_NORMAL,
            CMINVOKECOMMANDINFO,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow, GetMenuItemCount,
            GetMenuItemInfoW, TrackPopupMenuEx, MENUITEMINFOW, MIIM_FTYPE, MIIM_ID, MIIM_STRING,
            MIIM_SUBMENU, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
        };
        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let mut sfgao = 0u32;
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, Some(&mut sfgao)).is_ok()
                && !pidl.is_null()
            {
                let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_pidl))
                    && !child_pidl.is_null()
                {
                    let apidl = [child_pidl as *const ITEMIDLIST];
                    let owner = GetForegroundWindow();
                    if let Ok(ctx) = folder.GetUIObjectOf::<IContextMenu>(owner, &apidl, None)
                        && let Ok(hmenu) = CreatePopupMenu()
                    {
                        if ctx.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE | CMF_ITEMMENU | CMF_CANRENAME).is_ok() {
                            let count = GetMenuItemCount(Some(hmenu)).max(0) as u32;
                            for pos in 0..count {
                                let mut txt_buf = [0u16; 256];
                                let mut mii = MENUITEMINFOW {
                                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                                    fMask: MIIM_STRING | MIIM_ID | MIIM_SUBMENU | MIIM_FTYPE,
                                    dwTypeData: PWSTR(txt_buf.as_mut_ptr()),
                                    cch: (txt_buf.len() - 1) as u32,
                                    ..Default::default()
                                };
                                if GetMenuItemInfoW(hmenu, pos, true, &mut mii).is_ok() {
                                    let len = txt_buf.iter().position(|&c| c == 0).unwrap_or(0);
                                    let clean = clean_menu_label(&String::from_utf16_lossy(&txt_buf[..len]));
                                    if clean.eq_ignore_ascii_case(target_label) {
                                        let chosen_cmd: u32 = if want_sub && !mii.hSubMenu.0.is_null() {
                                            if let Ok(ctx2) = ctx.cast::<windows::Win32::UI::Shell::IContextMenu2>() {
                                                let _ = ctx2.HandleMenuMsg(
                                                    windows::Win32::UI::WindowsAndMessaging::WM_INITMENUPOPUP,
                                                    windows::Win32::Foundation::WPARAM(mii.hSubMenu.0 as usize),
                                                    windows::Win32::Foundation::LPARAM(pos as isize),
                                                );
                                            }
                                            let mut pt = POINT::default();
                                            let _ = GetCursorPos(&mut pt);
                                            let tmp_owner = create_same_thread_popup_owner();
                                            let pop_owner = if !tmp_owner.0.is_null() { tmp_owner } else { owner };
                                            let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(pop_owner);
                                            let res = TrackPopupMenuEx(
                                                mii.hSubMenu,
                                                (TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD).0,
                                                pt.x,
                                                pt.y,
                                                pop_owner,
                                                None,
                                            )
                                            .0 as u32;
                                            if !tmp_owner.0.is_null() {
                                                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(tmp_owner);
                                            }
                                            res
                                        } else {
                                            mii.wID
                                        };
                                        if chosen_cmd > 0 {
                                            let id = (chosen_cmd - 1) as usize;
                                            let ici = CMINVOKECOMMANDINFO {
                                                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                                                hwnd: owner,
                                                lpVerb: PCSTR(id as *const u8),
                                                nShow: SW_SHOWNORMAL.0,
                                                ..Default::default()
                                            };
                                            let _ = ctx.InvokeCommand(&ici);
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        let _ = DestroyMenu(hmenu);
                    }
                }
                CoTaskMemFree(Some(pidl as *const c_void));
            }
            if com_ok {
                CoUninitialize();
            }
        }
    }

    fn create_same_thread_popup_owner() -> windows::Win32::Foundation::HWND {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        unsafe { CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        ) }
        .unwrap_or_default()
    }

    fn invoke_packaged_sub_by_index(target_path: &str, clsid_str: &str, target_idx: usize) {
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{
            IExplorerCommand, IShellItem, IShellItemArray, SHCreateItemFromParsingName,
            SHCreateShellItemArrayFromShellItem, ECF_ISSEPARATOR, ECS_DISABLED, ECS_HIDDEN,
        };
        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            if let Ok(shell_item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                && let Ok(item_array) = SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&shell_item)
                && let Some(cmd) = create_explorer_command(clsid_str, None)
                && let Ok(sub_enum) = cmd.EnumSubCommands()
            {
                let mut idx = 0usize;
                loop {
                    let mut fetched = 0u32;
                    let mut one: [Option<IExplorerCommand>; 1] = [None];
                    if sub_enum.Next(&mut one, Some(&mut fetched)).is_err() || fetched == 0 {
                        break;
                    }
                    let Some(sub_cmd) = one[0].take() else {
                        break;
                    };
                    let sf = sub_cmd.GetFlags().unwrap_or(0);
                    if (sf & ECF_ISSEPARATOR.0 as u32) != 0 {
                        continue;
                    }
                    let st = sub_cmd.GetState(&item_array, true).unwrap_or(0);
                    if (st & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                        continue;
                    }
                    if let Ok(tp) = sub_cmd.GetTitle(&item_array)
                        && !tp.0.is_null()
                    {
                        let raw_t = tp.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(tp.0 as *const c_void));
                        if !clean_menu_label(&raw_t).is_empty() {
                            if idx == target_idx {
                                let _ = sub_cmd.Invoke(&item_array, None);
                                break;
                            }
                            idx += 1;
                        }
                    }
                }
            }
            if com_ok {
                CoUninitialize();
            }
        }
    }

    fn invoke_live_icom_sub_item(target_path: &str, parent_label: &str, child_label: &str) {
        use std::ffi::c_void;
        use windows::core::{PCSTR, PCWSTR};
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            IContextMenu, IContextMenu2, IShellFolder, SHBindToParent, SHParseDisplayName,
            CMF_CANRENAME, CMF_EXPLORE, CMF_ITEMMENU, CMF_NORMAL, CMINVOKECOMMANDINFO,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreatePopupMenu, DestroyMenu, GetForegroundWindow, GetMenuItemCount, GetMenuItemInfoW,
            GetMenuStringW, MENUITEMINFOW, MF_BYPOSITION, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID,
            MIIM_STRING, MIIM_SUBMENU, WM_INITMENUPOPUP,
        };
        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let mut sfgao = 0u32;
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, Some(&mut sfgao)).is_ok()
                && !pidl.is_null()
            {
                let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_pidl))
                    && !child_pidl.is_null()
                {
                    let apidl = [child_pidl as *const ITEMIDLIST];
                    let owner = GetForegroundWindow();
                    if let Ok(ctx) = folder.GetUIObjectOf::<IContextMenu>(owner, &apidl, None)
                        && let Ok(hmenu) = CreatePopupMenu()
                    {
                        if ctx.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE | CMF_ITEMMENU | CMF_CANRENAME).is_ok() {
                            let count = GetMenuItemCount(Some(hmenu)).max(0) as u32;
                            'outer: for pos in 0..count {
                                let mut txt_buf = [0u16; 256];
                                let mut mii = MENUITEMINFOW {
                                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                                    fMask: MIIM_STRING | MIIM_ID | MIIM_SUBMENU | MIIM_FTYPE,
                                    dwTypeData: PWSTR(txt_buf.as_mut_ptr()),
                                    cch: (txt_buf.len() - 1) as u32,
                                    ..Default::default()
                                };
                                if GetMenuItemInfoW(hmenu, pos, true, &mut mii).is_ok() && !mii.hSubMenu.0.is_null() {
                                    let len = txt_buf.iter().position(|&c| c == 0).unwrap_or(0);
                                    let clean = clean_menu_label(&String::from_utf16_lossy(&txt_buf[..len]));
                                    if clean.eq_ignore_ascii_case(parent_label) {
                                        if let Ok(ctx2) = ctx.cast::<IContextMenu2>() {
                                            let _ = ctx2.HandleMenuMsg(
                                                WM_INITMENUPOPUP,
                                                windows::Win32::Foundation::WPARAM(mii.hSubMenu.0 as usize),
                                                windows::Win32::Foundation::LPARAM(pos as isize),
                                            );
                                        }
                                        let sc = GetMenuItemCount(Some(mii.hSubMenu)).max(0) as u32;
                                        for sp in 0..sc {
                                            let mut sbuf = [0u16; 256];
                                            let mut smii = MENUITEMINFOW {
                                                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                                                fMask: MIIM_STRING | MIIM_ID | MIIM_FTYPE,
                                                dwTypeData: PWSTR(sbuf.as_mut_ptr()),
                                                cch: (sbuf.len() - 1) as u32,
                                                ..Default::default()
                                            };
                                            if GetMenuItemInfoW(mii.hSubMenu, sp, true, &mut smii).is_ok()
                                                && (smii.fType.0 & MFT_SEPARATOR.0) == 0
                                            {
                                                let mut slen = sbuf.iter().position(|&c| c == 0).unwrap_or(0);
                                                if slen == 0 {
                                                    let copied = GetMenuStringW(mii.hSubMenu, sp, Some(&mut sbuf), MF_BYPOSITION);
                                                    slen = (copied as usize).min(sbuf.len());
                                                }
                                                let sclean = clean_menu_label(&String::from_utf16_lossy(&sbuf[..slen]));
                                                if sclean.eq_ignore_ascii_case(child_label) && smii.wID > 0 {
                                                    let id = (smii.wID - 1) as usize;
                                                    let ici = CMINVOKECOMMANDINFO {
                                                        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                                                        hwnd: owner,
                                                        lpVerb: PCSTR(id as *const u8),
                                                        nShow: SW_SHOWNORMAL.0,
                                                        ..Default::default()
                                                    };
                                                    let _ = ctx.InvokeCommand(&ici);
                                                    break 'outer;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let _ = DestroyMenu(hmenu);
                    }
                }
                CoTaskMemFree(Some(pidl as *const c_void));
            }
            if com_ok {
                CoUninitialize();
            }
        }
    }

    pub fn execute_shell_ext(command_template: &str, target_path: &str) {
        if let Some(rest) = command_template.strip_prefix("ecmd_sub:") {
            let mut parts = rest.rsplitn(2, ':');
            let idx = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            let clsid_str = parts.next().unwrap_or("").to_string();
            let target_owned = target_path.to_string();
            let _ = std::thread::Builder::new()
                .name("luma-ecmd-sub-invoke".into())
                .spawn(move || invoke_packaged_sub_by_index(&target_owned, &clsid_str, idx));
            return;
        }
        if let Some(rest) = command_template.strip_prefix("icom_sub:") {
            if let Some((parent, child)) = rest.split_once('\t') {
                let p_owned = parent.to_string();
                let c_owned = child.to_string();
                let target_owned = target_path.to_string();
                let _ = std::thread::Builder::new()
                    .name("luma-icom-sub-invoke".into())
                    .spawn(move || invoke_live_icom_sub_item(&target_owned, &p_owned, &c_owned));
            }
            return;
        }
        if let Some(rest) = command_template.strip_prefix("ecmd:") {
            let mut parts = rest.splitn(2, ':');
            let want_sub = parts.next() == Some("1");
            let clsid_str = parts.next().unwrap_or("").to_string();
            let target_owned = target_path.to_string();
            let _ = std::thread::Builder::new()
                .name("luma-ecmd-invoke".into())
                .spawn(move || invoke_packaged_explorer_command(&target_owned, want_sub, &clsid_str));
            return;
        }
        if let Some(rest) = command_template.strip_prefix("icom:") {
            let mut parts = rest.splitn(2, ':');
            let want_sub = parts.next() == Some("1");
            let label = parts.next().unwrap_or("").to_string();
            let target_owned = target_path.to_string();
            let _ = std::thread::Builder::new()
                .name("luma-icom-invoke".into())
                .spawn(move || invoke_live_icom_item(&target_owned, want_sub, &label));
            return;
        }
        if let Some(verb) = command_template.strip_prefix("verb:") {
            let verb_w = HSTRING::from(verb);
            let file_w = HSTRING::from(target_path);
            unsafe {
                let _ = ShellExecuteW(None, &verb_w, &file_w, None, None, SW_SHOWNORMAL);
            }
            return;
        }
        if command_template.starts_with("shellex:") {
            let target_owned = target_path.to_string();
            let _ = std::thread::Builder::new()
                .name("luma-shellex-ctx".into())
                .spawn(move || open_native_icom_menu_at_cursor(&target_owned));
            return;
        }
        use std::os::windows::process::CommandExt;
        let expanded = expand_shell_command(command_template, target_path);
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd.exe")
            .args(["/C", "start", ""])
            .raw_arg(&expanded)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    pub fn execute_send_to(send_to_target: &Path, selected_path: &Path) {
        let target_w = HSTRING::from(send_to_target.to_string_lossy().as_ref());
        let param_w = HSTRING::from(format!("\"{}\"", selected_path.to_string_lossy()));
        unsafe {
            let _ = ShellExecuteW(
                None,
                windows::core::w!("open"),
                &target_w,
                &param_w,
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

#[cfg(not(windows))]
mod win_reg {
    use super::*;
    pub fn scan_catalog() -> ShellExtCatalog {
        ShellExtCatalog::default()
    }
    pub fn execute_shell_ext(_command_template: &str, _target_path: &str) {}
    pub fn execute_send_to(_send_to_target: &Path, _selected_path: &Path) {}
    pub fn scan_verbs_for_extension(_ext_no_dot: &str) -> Vec<ShellExtEntry> { Vec::new() }
    pub fn query_live_context_menu_items(_target_path: &str) -> Vec<ShellExtEntry> { Vec::new() }
    pub(super) fn notify_ctx_waiters(_waiters: &[(isize, u32, u64)]) {}
    pub fn prefetch_live_context_menu_async(_target_path: String, _notify_hwnd_raw: isize, _notify_msg: u32, _session_id: u64) {}
}

#[allow(unused_imports)]
pub use win_reg::{execute_send_to, execute_shell_ext, prefetch_live_context_menu_async, query_live_context_menu_items, scan_catalog, scan_verbs_for_extension};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_shell_command_placeholders_cleanly() {
        assert_eq!(
            expand_shell_command(r#""C:\App\code.exe" "%1""#, r"C:\My Docs\a.txt"),
            r#""C:\App\code.exe" "C:\My Docs\a.txt""#
        );
        assert_eq!(
            expand_shell_command(r#"wt.exe -d %V"#, r"C:\Work"),
            r#"wt.exe -d "C:\Work""#
        );
    }

    #[test]
    fn filters_noisy_builtin_verbs() {
        assert!(is_builtin_or_noisy_verb("Open"));
        assert!(is_builtin_or_noisy_verb("printto"));
        assert!(!is_builtin_or_noisy_verb("VSCode"));
        assert!(!is_builtin_or_noisy_verb("git_shell"));
    }

    #[test]
    fn parse_appx_context_menu_verbs_extracts_directory_and_wildcard_clsids() {
        let xml = r#"
        <Package>
          <Applications>
            <Application>
              <Extensions>
                <desktop4:Extension Category="windows.fileExplorerContextMenus">
                  <desktop4:FileExplorerContextMenus>
                    <desktop5:ItemType Type="Directory">
                      <desktop5:Verb Id="OpenProjectInChatGPT" Clsid="1C6DF0C0-192A-4451-BE36-6A59A86A692E" />
                      <desktop5:Verb Id="NewPlus" Clsid="{FF90D477-E32A-4BE8-8CC5-A502A97F5401}" />
                    </desktop5:ItemType>
                    <desktop4:ItemType Type="*">
                      <desktop4:Verb Id="HuorongScan" Clsid="840C5236-4B3F-4320-8CD6-79B8CA95FCC0" />
                    </desktop4:ItemType>
                  </desktop4:FileExplorerContextMenus>
                </desktop4:Extension>
              </Extensions>
            </Application>
          </Applications>
        </Package>
        "#;
        let verbs = parse_appx_context_menu_verbs(xml);
        assert_eq!(verbs.len(), 3);
        assert_eq!(
            verbs[0],
            ("directory".to_string(), "{1C6DF0C0-192A-4451-BE36-6A59A86A692E}".to_string())
        );
        assert_eq!(
            verbs[1],
            ("directory".to_string(), "{FF90D477-E32A-4BE8-8CC5-A502A97F5401}".to_string())
        );
        assert_eq!(
            verbs[2],
            ("*".to_string(), "{840C5236-4B3F-4320-8CD6-79B8CA95FCC0}".to_string())
        );
    }

    #[test]
    fn cache_key_and_icon_spec_parse_cleanly() {
        let k1 = cache_key_for_path(r"C:\dirA\demo.TXT");
        let k2 = cache_key_for_path(r"C:\dirB\demo.txt");
        let k3 = cache_key_for_path(r"\\srv1\shareA\f.txt");
        let k4 = cache_key_for_path(r"\\srv2\shareB\f.txt");
        assert_ne!(k1, k2);
        assert_ne!(k3, k4);
        assert!(k1.ends_with(r"c:\dira\demo.txt"));
        invalidate_live_context_menu_cache();
        let k1_after = cache_key_for_path(r"C:\dirA\demo.TXT");
        assert_ne!(k1, k1_after);
        assert!(!is_valid_menu_hbitmap_raw(0));
        assert!(!is_valid_menu_hbitmap_raw(-1));
        assert!(!is_valid_menu_hbitmap_raw(1));
        assert!(!is_valid_menu_hbitmap_raw(11));
        assert!(is_valid_menu_hbitmap_raw(0x1054c5b_isize));
        assert!(is_valid_menu_hbitmap_raw(-335202817_isize)); // 64-bit sign-extended 0xffffffffec0535ff
        assert_eq!(
            parse_icon_location_spec(r#""C:\Program Files\App\ext.dll",-101"#),
            (r"C:\Program Files\App\ext.dll".to_string(), -101)
        );
        assert_eq!(
            parse_icon_location_spec(r"C:\App\icon.png"),
            (r"C:\App\icon.png".to_string(), 0)
        );
    }

    #[test]
    fn parse_appx_com_class_dlls_extracts_huorong_and_newplus() {
        let xml = r#"
        <Package>
          <Extensions>
            <com:Extension Category="windows.comServer">
              <com:ComServer>
                <com:SurrogateServer DisplayName="NewPlus">
                  <com:Class Id="69824FC6-4660-4A09-9E7C-48DA63C6CC0F" Path="PowerToys.NewPlus.ShellExtension.dll" ThreadingModel="STA" />
                </com:SurrogateServer>
                <com:InProcessServer>
                  <com:Class Id="2411DA87-DA40-22F7-772E-5CBF99D5AA5F" Path="HRContextMenu.dll" />
                </com:InProcessServer>
              </com:ComServer>
            </com:Extension>
          </Extensions>
        </Package>
        "#;
        let map = parse_appx_com_class_dlls(xml);
        assert_eq!(
            map.get("{69824FC6-4660-4A09-9E7C-48DA63C6CC0F}").map(String::as_str),
            Some("PowerToys.NewPlus.ShellExtension.dll")
        );
        assert_eq!(
            map.get("{2411DA87-DA40-22F7-772E-5CBF99D5AA5F}").map(String::as_str),
            Some("HRContextMenu.dll")
        );
    }

    static LIVE_CTX_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn stale_epoch_store_never_pollutes_newer_epoch() {
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let old_epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        invalidate_live_context_menu_cache();
        let entry = ShellExtEntry {
            id: "test:1".into(),
            label: "Stale".into(),
            command: "icom:0:Stale".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: Vec::new(),
        };
        assert!(!store_live_ctx_cache_for_epoch(r"C:\test\stale_probe.luma_stale_epoch_test", old_epoch, &[entry]));
        assert!(get_cached_live_context_menu_items(r"C:\test\stale_probe.luma_stale_epoch_test").is_none());
    }

    #[test]
    fn type_bucket_cache_reuses_extensions_across_distinct_files_of_same_type() {
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let ep = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        assert_eq!(type_bucket_key_for_path_at_epoch(r"C:\a\foo.TXT", false, ep), format!("g{ep}:bucket:ext:.txt"));
        assert_eq!(type_bucket_key_for_path_at_epoch(r"F:\", true, ep), format!("g{ep}:bucket:drive"));
        assert_eq!(type_bucket_key_for_path_at_epoch(r"C:\Users\Docs", true, ep), format!("g{ep}:bucket:dir"));
        let entry = ShellExtEntry {
            id: "ecmd:huorong".into(),
            label: "火绒安全软件 ▸".into(),
            command: "ecmd:1:{1234}".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: vec![ShellExtSubItem {
                label: "使用火绒查杀".into(),
                command: "ecmd_sub:{1234}:0".into(),
            }],
        };
        assert!(store_live_ctx_cache_for_epoch(r"C:\temp\file_one.txt", ep, &[entry.clone()]));
        let hit = get_cached_live_context_menu_items(r"D:\other\file_two.txt").expect("same .txt bucket hits");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].sub_items.len(), 1);
        assert_eq!(hit[0].sub_items[0].label, "使用火绒查杀");

        // Regression test: 7-Zip dynamic submenu `"probe.7z"` must materialize to `"alpha-review.7z"`
        let z7 = ShellExtEntry {
            id: "icom:7-zip".into(),
            label: "7-Zip ▸".into(),
            command: "icom:1:7-Zip".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: vec![ShellExtSubItem {
                label: "添加到 \"probe.7z\"".into(),
                command: "icom_sub:7-Zip\t添加到 \"probe.7z\"".into(),
            }],
        };
        assert!(store_live_ctx_cache_for_epoch(r"C:\temp\probe.txt", ep, &[z7]));
        let hit2 = get_cached_live_context_menu_items(r"F:\work\alpha-review.txt").expect("bucket hit");
        assert_eq!(hit2[0].sub_items[0].label, "添加到 \"alpha-review.7z\"");
        assert_eq!(hit2[0].sub_items[0].command, "icom_sub:7-Zip\t添加到 \"alpha-review.7z\"");
    }
}

#![allow(dead_code)]
//! Controlled Windows Shell Extension & SendTo discovery for Luma Files context menus.
//! Never dumps raw registry clutter: filters out LegacyDisable / ProgrammaticAccessOnly /
//! duplicate / built-in verbs, assigns stable IDs, and respects user opt-in settings.

use serde::{Deserialize, Serialize};
use shell_protocol::menu_policy::MenuPlacement;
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellExtSubItem {
    #[serde(default)]
    pub separator_before: bool,
    pub label: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellExtEntry {
    #[serde(default)]
    pub placement: MenuPlacement,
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
        for e in self.file.iter().chain(self.directory.iter()).chain(self.background.iter()).chain(self.drive.iter()) {
            if seen.insert(e.id.as_str()) {
                out.push(e);
            }
        }
        out
    }
}

pub fn publish_options(scope: &str, items: &[ShellExtEntry]) {
    use shell_protocol::menu_policy::{FILES_INDEX, MenuOption};
    use std::collections::BTreeMap;
    use std::sync::{Mutex, OnceLock};
    if items.is_empty() { return; }
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let Ok(mut seen) = SEEN.get_or_init(Default::default).lock() else { return };
    let mut options = Vec::new();
    for item in items {
        let row = MenuOption::new(scope, &item.label, &item.id);
        options.extend(item.sub_items.iter().map(|s| row.child(&s.label)));
        options.push(row);
    }
    if options.iter().all(|row| seen.contains(&row.id())) { return; }
    let path = crate::config::store_dir().join(FILES_INDEX);
    let ok = crate::config::with_file_lock(&path, || {
        let mut index: BTreeMap<String, MenuOption> = std::fs::read(&path).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for row in &options {
            if index.len() < 2048 && !row.label.is_empty() {
                index.entry(row.id()).or_insert_with(|| row.clone());
            }
        }
        serde_json::to_string(&index).is_ok_and(|json| crate::config::write_json_atomic(&path, &json))
    });
    if ok == Some(true) {
        seen.extend(options.iter().map(MenuOption::id));
    } else {
        tracing::warn!("menu catalog update failed");
    }
}

const FLAG_SEPARATOR: u32 = 0x08;
const FLAG_BEFORE: u32 = 0x20;
const FLAG_AFTER: u32 = 0x40;

fn registry_placement(position: Option<&str>, flags: u32) -> MenuPlacement {
    let anchor = match position.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "top" => "top",
        "bottom" => "bottom",
        _ => "",
    };
    MenuPlacement {
        before: flags & FLAG_BEFORE != 0,
        after: flags & FLAG_AFTER != 0,
        anchor: anchor.into(),
        ..Default::default()
    }
}

// 主菜单按下一条内置命令定位，分隔符与前后可见项绑定。
#[derive(Default)]
struct ClassicOrder {
    first: usize,
    pending: bool,
    builtin_seen: bool,
}

impl ClassicOrder {
    fn anchor(&mut self, entries: &mut [ShellExtEntry], anchor: &str) {
        // 目标类型不同会隐藏内置命令，保留后续相邻命令作备选。
        if anchor!="bottom" {
            for entry in &mut entries[..self.first] {
                let pos=&mut entry.placement;
                if pos.anchor!=anchor && !pos.next_anchors.iter().any(|v|v==anchor) {
                    pos.next_anchors.push(anchor.to_owned());
                }
            }
        }
        for entry in &mut entries[self.first..] {
            entry.placement.anchor = anchor.to_owned();
        }
        if self.pending && entries.len() > self.first {
            entries.last_mut().unwrap().placement.after = true;
        }
        self.pending = false;
        self.builtin_seen = true;
        self.first = entries.len();
    }

    fn take(&mut self, visible: usize) -> MenuPlacement {
        MenuPlacement {
            before: std::mem::take(&mut self.pending) && (self.builtin_seen || visible != 0),
            ..Default::default()
        }
    }

    fn finish(&mut self, entries: &mut [ShellExtEntry]) {
        self.pending = false;
        if self.builtin_seen { self.anchor(entries, "bottom"); }
    }
}

fn builtin_anchor(verb: &str, label: &str) -> Option<&'static str> {
    let verb = verb.trim().to_ascii_lowercase();
    let name = if verb.is_empty() {
        label.split(['(', '（']).next().unwrap_or_default().trim().trim_end_matches(['.', '…']).to_ascii_lowercase()
    } else { verb };
    Some(match name.as_str() {
        "open" | "打开" => "open",
        "openas" | "openwith" | "open with" | "打开方式" => "open_with",
        "sendto" | "send to" | "发送到" => "sendto",
        "copypath" | "copyaspath" | "copy as path" | "复制文件地址" | "复制文件路径" | "复制路径" | "复制为路径" => "copy_path",
        "cut" | "剪切" => "cut",
        "copy" | "复制" => "copy",
        "paste" | "粘贴" => "paste",
        "rename" | "重命名" => "rename",
        "delete" | "删除" => "delete",
        "properties" | "属性" => "properties",
        "pintohome" | "unpinfromhome" | "pin to quick access" | "unpin from quick access"
            | "固定到快速访问" | "从快速访问取消固定" | "从快速访问中取消固定" => "pin_quick",
        "opennewtab" | "open in new tab" | "在新标签页中打开" => "open_new_tab",
        "runas" | "run as administrator" | "以管理员身份运行" => "run_as_admin",
        "openinterminal" | "open in terminal" | "在终端中打开" => "open_in_terminal",
        "compresstozip" | "compress to zip file" | "压缩为 zip 文件" => "zip",
        _ => return None,
    })
}

// 只复用配置标识和来源，不替换实时菜单的执行命令。
fn bind_classic_source(item: &mut ShellExtEntry, found: &[ShellExtEntry]) {
    let [source] = found else { return };
    let Some((base, verb)) = item.command.split_once('\u{1f}') else { return };
    if !base.starts_with("icom:") || verb.is_empty() || source.id.splitn(3, ':').nth(2)
        .is_none_or(|name| !name.eq_ignore_ascii_case(verb))
        || source.label != item.label.trim_end_matches(" ▸")
    { return; }
    item.id.clone_from(&source.id);
    item.scope = source.scope;
    item.placement.app.clone_from(&source.placement.app);
    if !source.placement.anchor.is_empty() {
        item.placement.anchor.clone_from(&source.placement.anchor);
        item.placement.next_anchors.clear();
    }
    item.placement.before |= source.placement.before;
    item.placement.after |= source.placement.after;
}

fn push_child(children: &mut Vec<ShellExtSubItem>, pending: &mut bool, flags: u32, label: String, command: String) {
    children.push(ShellExtSubItem {
        separator_before: !children.is_empty() && (*pending || flags & FLAG_BEFORE != 0),
        label,
        command,
    });
    *pending = flags & FLAG_AFTER != 0;
}

// 筛掉整组时，同一锚点的下个可见项继承一条边界。
fn retain_entries(items: &mut Vec<ShellExtEntry>, mut keep: impl FnMut(&mut ShellExtEntry) -> bool) {
    let mut pending: Option<String> = None;
    let mut len = 0usize;
    for index in 0..items.len() {
        if !keep(&mut items[index]) {
            let place = &items[index].placement;
            if place.before || place.after {
                if len > 0 && items[len - 1].placement.anchor == place.anchor {
                    items[len - 1].placement.after = true;
                } else {
                    pending = Some(place.anchor.clone());
                }
            }
            continue;
        }
        if pending.take().is_some_and(|a| a == items[index].placement.anchor) {
            items[index].placement.before = true;
        }
        items.swap(len, index);
        len += 1;
    }
    items.truncate(len);
}

// 隐藏中文菜单末尾的助记字母，保留原始命令和设置标识。
pub fn display_label(label: &str) -> &str {
    let label = label.trim_end_matches('▸').trim_end();
    if let Some((text, suffix)) = label.strip_suffix(')').and_then(|s| s.rsplit_once('('))
        && suffix.len() == 1 && suffix.as_bytes()[0].is_ascii_uppercase()
        && text.chars().any(|c| ('一'..='鿿').contains(&c)) {
        return text.trim_end();
    }
    label
}

pub fn merge_wallpaper_action(items: &mut Vec<ShellExtEntry>) {
    let mut start = 0;
    for i in 0..items.len() {
        if i != 0 && items[i-1].placement.anchor != items[i].placement.anchor { start = i; }
        if is_wallpaper_action(&items[i]) {
            if items[i].command.starts_with("icom:") {
                for entry in &mut items[start..i] {
                    entry.placement.anchor = "set_wallpaper".into();
                }
            }
            start = i + 1;
        }
    }
    retain_entries(items, |item| !is_wallpaper_action(item));
}

fn is_wallpaper_action(item: &ShellExtEntry) -> bool {
    item.sub_items.is_empty() && item.command.starts_with("icom:0:") &&
        matches!(display_label(&item.label).to_ascii_lowercase().as_str(),
            "设置为桌面背景" | "设为桌面背景" | "set as desktop background")
}

pub fn apply_options(
    cfg: &crate::config::ContextMenuConfig,
    scope: &str,
    items: &mut Vec<ShellExtEntry>,
) {
    retain_entries(items, |item| {
        if item.command.starts_with("shellex:") || !cfg.is_ext_enabled_for(&item.id, &item.label, scope) { return false; }
        if scope == "bg" { return true; }
        if scope == "drive" {
            let label = display_label(&item.label).split(['(', '（']).next().unwrap_or_default().trim();
            if item.command.ends_with("\u{1f}opennewwindow")
                || label.eq_ignore_ascii_case("open in new window") || label == "在新窗口中打开"
            {
                return false;
            }
        }
        if item.id.starts_with("ext:") && item.sub_items.is_empty()
            && !item.command.starts_with("registry:") && !item.command.starts_with("icom:")
        {
            let Ok(encoded) = serde_json::to_string(&(&item.id, &item.label, &item.command)) else { return false; };
            item.command = format!("registry:{encoded}");
        }
        if item.sub_items.is_empty() { return true; }
        let opt = shell_protocol::menu_policy::MenuOption::new(scope, &item.label, &item.id);
        let (mut visible, mut pending) = (false, false);
        item.sub_items.retain_mut(|sub| {
            pending |= sub.separator_before;
            let child = opt.child(&sub.label);
            if cfg.disabled_shell_ext_ids.iter().any(|id| child.matches(id)) { return false; }
            sub.separator_before = visible && pending;
            visible = true;
            pending = false;
            true
        });
        !item.sub_items.is_empty()
    });
}

const CLASSIC_SUB_ITEM_LIMIT: usize = 128;
const CLASSIC_SUB_MAX_DEPTH: u32 = 4;
const MODERN_SUB_ITEM_LIMIT: usize = 64;
const MODERN_SUB_MAX_DEPTH: u32 = 3;
const SUB_LABEL_SEP: &str = " › ";

fn classic_command_verb(command: &str) -> &str {
    command.split_once('\u{1f}').map(|(_, verb)| verb).unwrap_or("")
}

// 经典菜单优先按规范动词去重，缺动词时退回展示名与菜单 ID。
fn classic_dedup_key(label: &str, verb: &str, id: u32) -> String {
    let verb = verb.trim();
    if !verb.is_empty() && !verb.chars().all(|c| c.is_ascii_digit()) {
        format!("verb:{}", verb.to_ascii_lowercase())
    } else {
        format!("label:{}\u{1f}id:{id}", label.trim().to_ascii_lowercase())
    }
}

fn submenu_flat_label(path: &[String]) -> String {
    path.join(SUB_LABEL_SEP)
}

fn parse_classic_sub_command(command: &str) -> Option<(String, Vec<String>, String)> {
    let rest = command.strip_prefix("icom_sub:")?;
    let (base, verb) = match rest.split_once('\u{1f}') {
        Some((base, verb)) => (base, verb.to_owned()),
        None => (rest, String::new()),
    };
    let mut parts = base.split('\t');
    let parent = parts.next()?.to_owned();
    let path: Vec<String> = parts.map(str::to_owned).collect();
    if parent.is_empty() || path.is_empty() || path.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some((parent, path, verb))
}

fn parse_ecmd_sub_index_path(raw: &str) -> Option<Vec<usize>> {
    if raw.is_empty() {
        return None;
    }
    raw.split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                part.parse::<usize>().ok()
            }
        })
        .collect()
}

fn ecmd_sub_index_path_string(path: &[usize]) -> String {
    path.iter().map(usize::to_string).collect::<Vec<_>>().join(".")
}

fn encode_ecmd_sub_command(clsid: &str, path: &[usize], label: &str) -> String {
    format!("ecmd_sub:{clsid}:{}\u{1f}{label}", ecmd_sub_index_path_string(path))
}

fn parse_ecmd_sub_command(command: &str) -> Option<(String, Vec<usize>, String)> {
    let rest = command.strip_prefix("ecmd_sub:")?;
    let (key, label) = rest.split_once('\u{1f}')?;
    let (clsid, raw_path) = key.rsplit_once(':')?;
    if clsid.is_empty() {
        return None;
    }
    Some((clsid.to_owned(), parse_ecmd_sub_index_path(raw_path)?, label.to_owned()))
}

fn builtin_label_key(clean_label: &str) -> String {
    clean_label
        .split(['(', '（'])
        .next()
        .unwrap_or(clean_label)
        .trim()
        .trim_end_matches(['.', '…'])
        .to_ascii_lowercase()
}

fn is_known_builtin_verb(verb: &str) -> bool {
    matches!(
        verb,
        "open"
            | "openas"
            | "openwith"
            | "opennewprocess"
            | "opennewtab"
            | "opennewwindow"
            | "opencontaining"
            | "openinterminal"
            | "cut"
            | "copy"
            | "paste"
            | "delete"
            | "rename"
            | "properties"
            | "sendto"
            | "print"
            | "printto"
            | "runas"
            | "runasuser"
            | "copyaspath"
            | "compresstozip"
            | "pintohome"
            | "pintostartscreen"
            | "share"
            | "windows.share"
            | "windows.modernshare"
            | "explore"
            | "find"
    )
}

fn builtin_label_verbs(label: &str) -> Option<&'static [&'static str]> {
    Some(match label {
        "打开" | "open" => &["open"],
        "在新标签页中打开" | "open in new tab" => &["opennewtab"],
        "剪切" | "cut" => &["cut"],
        "复制" | "copy" => &["copy"],
        "粘贴" | "paste" => &["paste"],
        "删除" | "delete" => &["delete"],
        "重命名" | "rename" => &["rename"],
        "属性" | "properties" => &["properties"],
        "固定到快速访问" | "pin to quick access" => &["pintohome"],
        "从快速访问取消固定" | "从快速访问中取消固定" | "unpin from quick access" => &["unpinfromhome"],
        "发送到" | "send to" => &["sendto"],
        "在终端中打开" | "open in terminal" => &["openinterminal"],
        "复制文件地址" | "复制文件路径" | "复制路径" | "copy as path" => &["copyaspath","copypath"],
        "以管理员身份运行" | "run as administrator" => &["runas", "runasuser"],
        "打开方式" | "open with" | "openas" => &["openas", "openwith"],
        "压缩为 zip 文件" | "compress to zip file" => &["compresstozip"],
        _ => return None,
    })
}

// 只过滤标签确为系统内置且动词为空、内置或属于该内置的动作。
fn is_duplicate_builtin_live_label(clean_label: &str, verb: &str) -> bool {
    let label = builtin_label_key(clean_label);
    let Some(owners) = builtin_label_verbs(&label) else {
        return false;
    };
    let verb = verb.trim().to_ascii_lowercase();
    verb.is_empty()
        || is_known_builtin_verb(&verb)
        || owners.iter().any(|owner| *owner == verb)
}

fn fingerprint_value_matches(
    is_dir: bool,
    actual_is_dir: bool,
    size: u64,
    modified_secs: Option<i64>,
    fingerprint: Option<(u64, i64)>,
) -> bool {
    if is_dir != actual_is_dir {
        return false;
    }
    if is_dir {
        return true;
    }
    let Some((expected_size, expected_mtime)) = fingerprint else {
        return true;
    };
    size == expected_size && modified_secs == Some(expected_mtime)
}

fn verify_selection_fingerprints(
    paths: &[String],
    dirs: &[bool],
    fingerprints: &[(u64, i64)],
) -> bool {
    if paths.len() != dirs.len() {
        return false;
    }
    if !fingerprints.is_empty() && fingerprints.len() != paths.len() {
        return false;
    }
    for (index, (path, is_dir)) in paths.iter().zip(dirs).enumerate() {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);
        if !fingerprint_value_matches(
            *is_dir,
            meta.is_dir(),
            meta.len(),
            modified_secs,
            fingerprints.get(index).copied(),
        ) {
            return false;
        }
    }
    true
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

fn plain_app_label(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 96 && !name.chars().any(char::is_control)
        && !name.starts_with('@') && !name.to_ascii_lowercase().starts_with("ms-resource:")
        && !name.contains(['<','>','\\','/'])
}

fn direct_program(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".exe") && !matches!(lower.as_str(),
        "cmd.exe" | "conhost.exe" | "rundll32.exe" | "explorer.exe" | "dllhost.exe"
        | "powershell.exe" | "pwsh.exe" | "powershell_ise.exe" | "mshta.exe" | "wscript.exe"
        | "cscript.exe" | "regsvr32.exe" | "msiexec.exe" | "openwith.exe" | "control.exe"
        | "runtimebroker.exe" | "applicationframehost.exe" | "taskhostw.exe" | "svchost.exe"
        | "python.exe" | "pythonw.exe" | "py.exe" | "java.exe" | "javaw.exe" | "node.exe"
        | "dotnet.exe" | "bash.exe" | "wsl.exe" | "wt.exe" | "windowsterminal.exe"
        | "mmc.exe" | "msdt.exe" | "msbuild.exe" | "start.exe" | "launchwinapp.exe"
        | "reg.exe" | "msiexec32.exe" | "sh.exe" | "cmd32.exe" | "hh.exe" | "msedge_proxy.exe"
        | "chrome_proxy.exe" | "launcher.exe" | "update.exe" | "setup.exe" | "uninstall.exe")
}

// 只把清单中同一个 Application 下声明的命令归到同一应用。
fn packaged_owners(xml: &str, package: &str) -> std::collections::HashMap<String, (String,String)> {
    let mut owners = std::collections::HashMap::new();
    let mut ambiguous = HashSet::new();
    let mut app: Option<(String,String)> = None;
    let mut in_menu = false;
    let mut rest = xml;
    while let Some((_,tail)) = rest.split_once('<') {
        if let Some(comment) = tail.strip_prefix("!--") {
            let Some((_,next)) = comment.split_once("-->") else { break };
            rest = next;
            continue;
        }
        let Some((tag,next)) = tail.split_once('>') else { break };
        rest = next;
        let tag = tag.trim();
        let close = tag.starts_with('/');
        let local = tag.trim_start_matches('/').split_ascii_whitespace().next().unwrap_or_default()
            .trim_end_matches('/').rsplit(':').next().unwrap_or_default();
        if local.eq_ignore_ascii_case("Application") {
            in_menu = false;
            app = None;
            if !close && !tag.ends_with('/') && let Some(id) = extract_xml_attr_ci(tag, "id")
                && !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c,'.'|'-'|'_'))
            {
                app = Some((format!("appx:{package}!{id}").to_ascii_lowercase(),String::new()));
            }
        } else if local.eq_ignore_ascii_case("VisualElements") && !close {
            if let Some((_, label)) = &mut app && let Some(name) = extract_xml_attr_ci(tag,"displayname")
                && plain_app_label(&name)
            {
                *label = name.replace("&amp;","&");
            }
        } else if local.eq_ignore_ascii_case("FileExplorerContextMenus") {
            in_menu = !close && !tag.ends_with('/');
        } else if in_menu && !close && local.eq_ignore_ascii_case("Verb")
            && let Some(id) = extract_xml_attr_ci(tag,"clsid").and_then(|s| normalize_braced_guid(&s))
        {
            if let Some(owner) = app.as_ref().filter(|(_,label)| !label.is_empty())
                && owners.get(&id).is_none_or(|old| old == owner)
            {
                owners.insert(id, owner.clone());
            } else {
                ambiguous.insert(id);
            }
        }
    }
    owners.retain(|id,_| !ambiguous.contains(id));
    owners
}

fn clean_menu_label(raw: &str) -> String {
    raw.split('\t').next().unwrap_or_default().replace(['&', '\u{1f}'], "").trim().to_string()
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
            | "copypath"
            | "copyaspath"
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
static LAST_MENU_SESSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const LIVE_CTX_MAX_QUEUE: usize = 32;

// Shift+F10 是键盘打开菜单，只有显式 Shift 右键请求扩展动词。
pub fn extended_verbs(modifiers: u8) -> bool {
    modifiers & 3 == 3
}

fn note_menu_session(session: u64) {
    if session != 0 {
        LAST_MENU_SESSION.store(session, std::sync::atomic::Ordering::Release);
    }
}

fn last_menu_session() -> u64 {
    LAST_MENU_SESSION.load(std::sync::atomic::Ordering::Acquire)
}

struct CtxScheduler {
    epoch: u64,
    active_workers: [bool; 2],
    queue: std::collections::VecDeque<SelectionJob>,
    waiters: std::collections::HashMap<String, Vec<(isize, u32, u64)>>,
}

fn ctx_scheduler() -> &'static std::sync::Mutex<CtxScheduler> {
    static SCHED: std::sync::OnceLock<std::sync::Mutex<CtxScheduler>> = std::sync::OnceLock::new();
    SCHED.get_or_init(|| {
        std::sync::Mutex::new(CtxScheduler {
            epoch: 1,
            active_workers: [false; 2],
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
    let s = raw.trim().trim_start_matches('@').trim().trim_matches('"').trim();
    if let Some((left, right)) = s.rsplit_once(',')
        && let Ok(idx) = right.trim().parse::<i32>()
    {
        return (left.trim().trim_start_matches('@').trim().trim_matches('"').to_string(), idx);
    }
    (s.to_string(), 0)
}

/// Distinguishes real Windows GDI HBITMAP handles (including 64-bit sign-extended handles like
/// `0xffffffffec0535ff`) from null and Win32 `HBMMENU_*` pseudo-handles (`-1` and `1..=16`).
pub fn is_valid_menu_hbitmap_raw(raw_ptr: isize) -> bool {
    !(raw_ptr == 0 || raw_ptr == -1 || (1..=16).contains(&raw_ptr))
}

// 背景菜单保留长期缓存，文件选择和类型模板另限时。
pub const LIVE_CTX_TTL_OK_SECS: u64 = u64::MAX / 2;
pub const LIVE_CTX_TTL_EMPTY_SECS: u64 = 3;
const LIVE_CTX_MAX_ENTRIES: usize = 256;

/// Named pipe and single-instance mutex for the on-demand persistent Shell helper.
pub const SHELL_HELPER_PIPE_NAME: &str = r"\\.\pipe\luma-shell-ext-helper-v3";
pub const SHELL_HELPER_MUTEX_NAME: &str = r"Local\LumaShellExtHelperV3";
// 预热和实际点击使用独立进程，各自保持一个 COM STA。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueryLane { Warm, Click }

impl QueryLane {
    fn for_priority(priority: u8) -> Self {
        if priority >= 2 { Self::Click } else { Self::Warm }
    }
    fn pipe(self) -> &'static str {
        match self {
            Self::Click => SHELL_HELPER_PIPE_NAME,
            Self::Warm => r"\\.\pipe\luma-shell-ext-helper-warm-v3",
        }
    }
    fn mutex(self) -> &'static str {
        match self {
            Self::Click => SHELL_HELPER_MUTEX_NAME,
            Self::Warm => r"Local\LumaShellExtHelperWarmV3",
        }
    }
    fn command(self) -> &'static str {
        match self { Self::Click => "serve", Self::Warm => "serve-warm" }
    }
}
/// Helper automatically exits cleanly after 75s idle (within 60-90s window) releasing all COM DLLs.
pub const SHELL_HELPER_IDLE_EXIT_SECS: u64 = 75;
pub const HOVER_PREWARM_DEBOUNCE_MS: u64 = 40;

/// JSON-line IPC request sent to `--shell-helper serve` over the named pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ShellHelperRequest {
    Ping,
    Query { paths: Vec<String>, extended: bool },
    Warmup { paths: Vec<String> },
    Invoke { command: String, target: String },
}

/// JSON-line IPC response returned by `--shell-helper serve`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ShellHelperResponse {
    Pong,
    Classic { items: Vec<ShellExtEntry> },
    Items { items: Vec<ShellExtEntry> },
    Ok,
    Error { message: String },
}

/// Returns the current live context menu cache epoch.
pub fn current_live_ctx_epoch() -> u64 {
    LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire)
}

/// Advances the global epoch and invalidates cached live & static shell extension entries.
pub fn bump_epoch() -> u64 {
    invalidate_live_context_menu_cache();
    current_live_ctx_epoch()
}

/// Object category for Shell extension menu caching (directory / background / drive / file extension).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShellExtCacheCategory {
    Directory,
    Background,
    Drive,
    FileExt(String),
    FileNoExt,
}

/// Returns `true` if a cached live context menu entry is still within its TTL window.
pub fn is_live_ctx_entry_fresh(elapsed_secs: u64, is_empty: bool) -> bool {
    let ttl = if is_empty {
        LIVE_CTX_TTL_EMPTY_SECS
    } else {
        LIVE_CTX_TTL_OK_SECS
    };
    elapsed_secs < ttl
}

/// Computes a category bucket cache key (`drive` / `dir` / `bg` / `ext:.txt` / `file_noext`) scoped by epoch.
pub fn type_bucket_key_for_category_at_epoch(cat: &ShellExtCacheCategory, epoch: u64) -> String {
    match cat {
        ShellExtCacheCategory::Drive => format!("g{epoch}:bucket:drive"),
        ShellExtCacheCategory::Directory => format!("g{epoch}:bucket:dir"),
        ShellExtCacheCategory::Background => format!("g{epoch}:bucket:bg"),
        ShellExtCacheCategory::FileExt(ext) => {
            let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
            if clean.is_empty() {
                format!("g{epoch}:bucket:file_noext")
            } else {
                format!("g{epoch}:bucket:ext:.{clean}")
            }
        }
        ShellExtCacheCategory::FileNoExt => format!("g{epoch}:bucket:file_noext"),
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn normalize_path_component(target_path: &str) -> String {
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
    stripped.to_ascii_lowercase()
}

/// Computes an exact selection cache key.
/// For multi-select (`paths.len() > 1`), uses a dedicated `g{epoch}:multi_exact:...` namespace
/// that NEVER aliases or overwrites any single-file cache entry.
pub fn multi_select_exact_key_at_epoch(paths: &[String], epoch: u64) -> String {
    if paths.is_empty() {
        return String::new();
    }
    if paths.len() == 1 {
        return cache_key_for_path_at_epoch(&paths[0], epoch);
    }
    let mut norm: Vec<String> = paths
        .iter()
        .map(|p| normalize_path_component(p))
        .filter(|p| !p.is_empty())
        .collect();
    if norm.is_empty() {
        return String::new();
    }
    if norm.len() == 1 {
        return format!("g{epoch}:{}", norm[0]);
    }
    norm.sort();
    norm.dedup();
    let joined = norm.join("\0");
    let h = fnv1a_64(joined.as_bytes());
    format!("g{epoch}:multi_exact:{}:{h:016x}", norm.len())
}

/// Computes a category bucket cache key for single- or multi-selection.
/// Multi-select (`paths.len() > 1`) uses distinct `multi:all_dirs` / `multi:ext:.xxx` /
/// `multi:file_noext` / `multi:mixed` keys and NEVER aliases single-file buckets.
pub fn multi_select_bucket_key_at_epoch(
    paths: &[String],
    is_dir_flags: &[bool],
    epoch: u64,
) -> String {
    if paths.is_empty() {
        return String::new();
    }
    if paths.len() == 1 {
        let is_dir = is_dir_flags
            .first()
            .copied()
            .unwrap_or_else(|| Path::new(&paths[0]).is_dir());
        return type_bucket_key_for_path_at_epoch(&paths[0], is_dir, epoch);
    }
    let mut all_dirs = true;
    let mut any_dir = false;
    let mut common_ext: Option<Option<String>> = None;
    let mut ext_mixed = false;
    for (i, p) in paths.iter().enumerate() {
        let is_dir = is_dir_flags
            .get(i)
            .copied()
            .unwrap_or_else(|| Path::new(p).is_dir());
        if is_dir {
            any_dir = true;
        } else {
            all_dirs = false;
            let norm = p.trim().replace('/', "\\");
            let ext = Path::new(&norm)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.trim().to_ascii_lowercase())
                .filter(|e| !e.is_empty());
            match &common_ext {
                None => common_ext = Some(ext),
                Some(prev) if prev == &ext => {}
                Some(_) => ext_mixed = true,
            }
        }
    }
    if all_dirs {
        return format!("g{epoch}:bucket:multi:all_dirs");
    }
    if any_dir || ext_mixed {
        return format!("g{epoch}:bucket:multi:mixed");
    }
    match common_ext.flatten() {
        Some(ext) => format!("g{epoch}:bucket:multi:ext:.{ext}"),
        None => format!("g{epoch}:bucket:multi:file_noext"),
    }
}

/// Evaluates simple registry `AppliesTo` clauses purely in-memory (no COM/AQS DLL loading).
pub fn evaluates_applies_to_match(applies_to: Option<&str>, target_path: &str, is_dir: bool) -> bool {
    let Some(raw) = applies_to else {
        return true;
    };
    let expr = raw.trim();
    if expr.is_empty() {
        return true;
    }
    let lower = expr.to_ascii_lowercase();
    if lower.contains("system.itemtype:=directory") || lower.contains(r#"system.itemtype:="directory""#) {
        return is_dir;
    }
    if let Some(pos) = lower.find("system.fileextension:=") {
        let rest = &lower[pos + "system.fileextension:=".len()..];
        let tok = rest
            .split(|c: char| c.is_ascii_whitespace() || c == ')' || c == ';')
            .next()
            .unwrap_or("")
            .trim_matches('"')
            .trim_start_matches('.');
        if !tok.is_empty() {
            if is_dir {
                return false;
            }
            let ext = Path::new(target_path)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            return ext == tok;
        }
    }
    true
}

/// Pure-registry handler suppression filter (`Blocked` / `SuppressionPolicy` / `ContextMenuOptIn` / WOW64 arch).
pub fn is_shellex_handler_suppressed(
    clsid: &str,
    blocked_clsids: &HashSet<String>,
    suppression_policy: Option<u32>,
    has_context_menu_opt_in: bool,
    has_native_inproc_server: bool,
) -> bool {
    let norm = normalize_braced_guid(clsid).unwrap_or_else(|| clsid.trim().to_ascii_uppercase());
    if blocked_clsids.contains(&norm) {
        return true;
    }
    if suppression_policy.is_some_and(|p| p != 0) {
        return true;
    }
    if has_context_menu_opt_in {
        return true;
    }
    if !has_native_inproc_server {
        return true;
    }
    false
}

/// Pure-logic decision for whether a static registry cache entry must be invalidated on signature change.
pub fn should_invalidate_for_registry_signature(cached_sig: Option<u64>, current_sig: u64) -> bool {
    match cached_sig {
        Some(prev) => prev != current_sig,
        None => false,
    }
}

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
        return type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::Drive, epoch);
    }
    if is_dir {
        return type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::Directory, epoch);
    }
    if let Some(ext) = Path::new(&norm).extension().and_then(|e| e.to_str()) {
        let low = ext.trim().to_ascii_lowercase();
        if !low.is_empty() {
            return type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::FileExt(low), epoch);
        }
    }
    type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::FileNoExt, epoch)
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

/// Returns `true` if the category bucket for `(target_path, is_dir)` is already cached at the current epoch.
pub fn is_bucket_cached_for_path(target_path: &str, is_dir: bool) -> bool {
    let epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    let bucket_key = type_bucket_key_for_path_at_epoch(target_path, is_dir, epoch);
    if bucket_key.is_empty() {
        return false;
    }
    let Ok(guard) = live_ctx_cache().lock() else {
        return false;
    };
    guard
        .get(&bucket_key)
        .is_some_and(|(ts, items)| is_live_ctx_entry_fresh(ts.elapsed().as_secs(), items.is_empty()))
}

/// Returns `true` if the exact path is already cached at the current epoch.
pub fn is_exact_cached_for_path(target_path: &str) -> bool {
    let epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    let paths = [target_path.to_owned()];
    let Ok(cache) = live_ctx_cache().lock() else { return false; };
    [true, false].into_iter().any(|dir| selection_key(&paths, &[dir], epoch)
        .and_then(|key| cache.get(&key)).is_some_and(|(ts, entries)| {
            ts.elapsed().as_secs() < 45 && is_live_ctx_entry_fresh(ts.elapsed().as_secs(), entries.is_empty())
        }))
}

/// Returns cached live context menu entries in O(1) (<0.1ms) if within TTL (exact path first, then type-bucket).
pub fn get_cached_live_context_menu_items(target_path: &str) -> Option<Vec<ShellExtEntry>> {
    let is_dir = Path::new(target_path).is_dir();
    immediate_menu(&[target_path.to_string()], &[is_dir]).0
}

// 精确键保留原始路径、顺序、主项和类型，避免短哈希、多选顺序和大小写碰撞。
fn selection_key(paths: &[String], dirs: &[bool], epoch: u64) -> Option<String> {
    selection_key_with_modifiers(paths, dirs, epoch, 0)
}

fn selection_key_with_modifiers(
    paths: &[String],
    dirs: &[bool],
    epoch: u64,
    modifiers: u8,
) -> Option<String> {
    if paths.len() != dirs.len() || !same_parent(paths) { return None; }
    let mut key = format!("g{epoch}:m{modifiers}:selection:");
    for (path, dir) in paths.iter().zip(dirs) {
        if path.is_empty() || path.contains('\0') || path.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("shell:")) {
            return None;
        }
        key.push(if *dir { 'd' } else { 'f' });
        key.push_str(path);
        key.push('\0');
    }
    Some(key)
}

pub fn same_action(a: &ShellExtEntry, b: &ShellExtEntry) -> bool {
    if let (Some((left,_)),Some((right,_))) = (&a.placement.app,&b.placement.app)
        && left != right { return false; }
    let live = |entry: &ShellExtEntry| entry.command.starts_with("icom:") || entry.command.starts_with("ecmd:");
    (!a.command.is_empty() && a.command == b.command)
        || (!a.id.is_empty() && a.id.eq_ignore_ascii_case(&b.id))
        || (live(a) != live(b) && shell_protocol::menu_policy::clean(&a.label) == shell_protocol::menu_policy::clean(&b.label))
}

fn valid_template(entry: &ShellExtEntry, target: &str) -> bool {
    let leaf = target.rsplit(['\\','/']).next().unwrap_or_default();
    let stem = stem_for_bucket_template(target);
    let safe = |text: &str| !text.contains('\0') && !text.contains(":\\") && !text.contains("\\\\")
        && (leaf.is_empty() || !text.contains(leaf))
        && !stem.as_ref().is_some_and(|s| s.len() >= 3 && text.contains(s) && text != s);
    let has_key = |cmd: &str| cmd.split_once('\u{1f}').is_some_and(|(_, k)| !k.is_empty());
    let live = (entry.command.starts_with("icom:0:") && has_key(&entry.command))
        || (entry.command.starts_with("icom:1:") && !entry.sub_items.is_empty())
        || (entry.command.starts_with("ecmd:") && has_key(&entry.command));
    live && safe(&entry.label) && safe(&entry.command)
        && entry.sub_items.iter().all(|s| safe(&s.label) && safe(&s.command) && has_key(&s.command)
            && (s.command.starts_with("icom_sub:") || s.command.starts_with("ecmd_sub:")))
}

pub fn menu_snapshot(paths: &[String], dirs: &[bool], template: bool, extended: bool) -> (Option<Vec<ShellExtEntry>>, bool) {
    let flags = if extended { 3 } else { 0 };
    let snapshot = cached_selection_for(paths, dirs, template, flags);
    if !snapshot.1 && let Some(key) = selection_key_with_modifiers(paths, dirs, current_live_ctx_epoch(), flags)
        && let Ok(cache) = live_ctx_cache().lock()
        && let Some((ts, items)) = cache.get(&format!("stage:{key}"))
        && ts.elapsed().as_secs() < 6 && snapshot.0.as_ref().is_none_or(|rows|rows.len()<=items.len()) {
        return (Some(items.clone()), false);
    }
    snapshot
}

fn cached_selection_for(paths: &[String], dirs: &[bool], template: bool, modifiers: u8) -> (Option<Vec<ShellExtEntry>>, bool) {
    let epoch = current_live_ctx_epoch();
    let Some(key) = selection_key_with_modifiers(paths, dirs, epoch, modifiers) else { return (None, false) };
    let Ok(mut guard) = live_ctx_cache().lock() else { return (None, false) };
    if current_live_ctx_epoch() != epoch { return (None, false); }
    if let Some((ts, entries)) = guard.get(&key) {
        if ts.elapsed().as_secs() < 45 && is_live_ctx_entry_fresh(ts.elapsed().as_secs(), entries.is_empty()) {
            return (Some(entries.clone()), true);
        }
        guard.remove(&key);
    }
    if !template || modifiers != 0 || paths.len() != 1 || is_drive_root(&paths[0]) || paths[0].to_ascii_lowercase().ends_with(".lnk") {
        return (None, false);
    }
    let bucket = type_bucket_key_for_path_at_epoch(&paths[0], dirs[0], epoch);
    let Some((ts, entries)) = guard.get(&bucket) else { return (None, false); };
    if !is_live_ctx_entry_fresh(ts.elapsed().as_secs(), entries.is_empty()) { guard.remove(&bucket); return (None, false); }
    let items = entries.clone();
    drop(guard);
    let built = materialize_bucket_entries(&items, &paths[0]);
    if current_live_ctx_epoch() != epoch || built.iter().any(|row| row.label.contains(LUMA_STEM_TOKEN)
        || row.command.contains(LUMA_STEM_TOKEN) || row.sub_items.iter().any(|sub| sub.label.contains(LUMA_STEM_TOKEN) || sub.command.contains(LUMA_STEM_TOKEN))) {
        return (None, false);
    }
    ((!built.is_empty()).then_some(built), false)
}

pub fn immediate_menu(paths: &[String], dirs: &[bool]) -> (Option<Vec<ShellExtEntry>>, bool) {
    menu_snapshot(paths, dirs, true, false)
}

pub fn get_cached_live_context_menu_items_for_selection(paths: &[String], dirs: &[bool]) -> Option<Vec<ShellExtEntry>> {
    menu_snapshot(paths, dirs, false, false).0
}

fn insert_cache_bounded(
    guard: &mut std::collections::HashMap<String, (std::time::Instant, Vec<ShellExtEntry>)>,
    key: String,
    val: Vec<ShellExtEntry>,
    now: std::time::Instant,
) {
    if guard.len() >= LIVE_CTX_MAX_ENTRIES && !guard.contains_key(&key) {
        if let Some(oldest_k) = guard.iter().min_by_key(|(_, (ts, _))| *ts).map(|(ok, _)| ok.clone()) {
            guard.remove(&oldest_k);
        }
    }
    guard.insert(key, (now, val));
}

#[cfg(test)]
fn store_live_ctx_cache_for_epoch(target_path: &str, req_epoch: u64, items: &[ShellExtEntry]) -> bool {
    let is_dir = Path::new(target_path).is_dir();
    store_live_ctx_cache_for_selection_at_epoch(&[target_path.to_string()], &[is_dir], req_epoch, items)
}

// 多选只存完整选择，单选另存可重验的展示模板。
#[cfg(test)]
pub fn store_live_ctx_cache_for_selection_at_epoch(
    paths: &[String],
    is_dir_flags: &[bool],
    req_epoch: u64,
    items: &[ShellExtEntry],
) -> bool {
    store_live_ctx_cache_with_modifiers(paths, is_dir_flags, req_epoch, items, 0)
}

fn store_live_ctx_cache_with_modifiers(
    paths: &[String],
    is_dir_flags: &[bool],
    req_epoch: u64,
    items: &[ShellExtEntry],
    modifiers: u8,
) -> bool {
    if paths.is_empty() {
        return false;
    }
    let Some(exact_key) = selection_key_with_modifiers(paths, is_dir_flags, req_epoch, modifiers)
    else {
        return false;
    };
    if current_live_ctx_epoch() != req_epoch { return false; }
    let mut bucket_key = String::new();
    let mut bucket_items = Vec::new();
    if modifiers == 0 && paths.len() == 1 {
        bucket_key = type_bucket_key_for_path_at_epoch(&paths[0], is_dir_flags[0], req_epoch);
        bucket_items = templatize_bucket_entries(items, &paths[0]);
        retain_entries(&mut bucket_items, |entry| valid_template(entry, &paths[0]));
    }
    let exact = items.to_vec();
    if let Ok(mut guard) = live_ctx_cache().lock() {
        if LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire) != req_epoch {
            return false;
        }
        let now = std::time::Instant::now();
        guard.remove(&format!("stage:{exact_key}"));
        insert_cache_bounded(&mut guard, exact_key, exact, now);
        if !bucket_items.is_empty() && !bucket_key.is_empty() {
            insert_cache_bounded(&mut guard, bucket_key, bucket_items, now);
        }
        return true;
    }
    false
}

/// Returns cached background-folder context menu items within the process-lifetime TTL window.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn get_cached_live_background_menu_items(dir_path: &str) -> Option<Vec<ShellExtEntry>> {
    let epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    let bg_key = type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::Background, epoch);
    let mut guard = live_ctx_cache().lock().ok()?;
    if let Some((ts, items)) = guard.get(&bg_key) {
        if is_live_ctx_entry_fresh(ts.elapsed().as_secs(), items.is_empty()) {
            return Some(materialize_bucket_entries(items, dir_path));
        }
        guard.remove(&bg_key);
    }
    None
}

/// Stores background-folder context menu items into the epoch-scoped `bucket:bg` cache.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn store_live_background_ctx_cache_for_epoch(
    dir_path: &str,
    req_epoch: u64,
    items: &[ShellExtEntry],
) -> bool {
    if dir_path.trim().is_empty()
        || LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire) != req_epoch
    {
        return false;
    }
    let bg_key = type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::Background, req_epoch);
    let templ = templatize_bucket_entries(items, dir_path);
    if let Ok(mut guard) = live_ctx_cache().lock() {
        if LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire) != req_epoch {
            return false;
        }
        guard.insert(bg_key, (std::time::Instant::now(), templ));
        return true;
    }
    false
}

/// Action returned to the UI timer loop when the hovered file row changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverPrewarmAction {
    ArmTimer,
    /// Cancel any pending hover dwell timer (cursor left row or moved off list).
    CancelTimer,
    /// Cursor remained on the same row; keep existing dwell timer untouched.
    Keep,
}

/// Strict hover exact-path prewarm debounce + global single-flight coordinator.
/// - Moving to another row or off the row immediately cancels the pending dwell timer and
///   advances `latest_gen`, superseding any in-flight task so stale results are NEVER committed.
/// - Skips redundant prewarms when the category bucket is already cached (unless object-dynamic handlers apply).
#[derive(Debug)]
pub struct HoverPrewarmController {
    pending_target: Option<(String, bool)>,
    pending_since: Option<std::time::Instant>,
    latest_gen: u64,
    in_flight_gen: Option<u64>,
}

impl HoverPrewarmController {
    pub fn new() -> Self {
        Self {
            pending_target: None,
            pending_since: None,
            latest_gen: 0,
            in_flight_gen: None,
        }
    }

    pub fn on_hover(&mut self, target: Option<(String, bool)>, now: std::time::Instant) -> HoverPrewarmAction {
        match (&self.pending_target, &target) {
            (Some((cur_p, cur_d)), Some((new_p, new_d)))
                if cur_d == new_d && cur_p.eq_ignore_ascii_case(new_p) =>
            {
                HoverPrewarmAction::Keep
            }
            (None, None) => HoverPrewarmAction::Keep,
            (_, None) => {
                self.pending_target = None;
                self.pending_since = None;
                self.latest_gen = self.latest_gen.wrapping_add(1).max(1);
                HoverPrewarmAction::CancelTimer
            }
            (_, Some((new_p, new_d))) => {
                self.latest_gen = self.latest_gen.wrapping_add(1).max(1);
                self.pending_target = Some((new_p.clone(), *new_d));
                self.pending_since = Some(now);
                HoverPrewarmAction::ArmTimer
            }
        }
    }

    pub fn cancel(&mut self) -> bool {
        let had_pending = self.pending_target.is_some() || self.in_flight_gen.is_some();
        self.pending_target = None;
        self.pending_since = None;
        if had_pending {
            self.latest_gen = self.latest_gen.wrapping_add(1).max(1);
        }
        had_pending
    }

    pub fn latest_generation(&self) -> u64 {
        self.latest_gen
    }

    pub fn in_flight_generation(&self) -> Option<u64> {
        self.in_flight_gen
    }

    /// Returns `Some((task_gen, path, is_dir))` ONLY if dwell elapsed, not already satisfied by
    /// exact/bucket cache, and global single-flight slot is claimed for `latest_gen`.
    pub fn take_ready_task(
        &mut self,
        now: std::time::Instant,
        bucket_already_cached: bool,
        exact_already_cached: bool,
        has_dynamic_handlers: bool,
    ) -> Option<(u64, String, bool)> {
        let since = self.pending_since?;
        if now.duration_since(since) < std::time::Duration::from_millis(HOVER_PREWARM_DEBOUNCE_MS) {
            return None;
        }
        let (path, is_dir) = self.pending_target.take()?;
        self.pending_since = None;
        if exact_already_cached || (bucket_already_cached && !has_dynamic_handlers) {
            return None;
        }
        let task_gen = self.latest_gen;
        self.in_flight_gen = Some(task_gen);
        Some((task_gen, path, is_dir))
    }

    /// Checks whether an in-flight hover prewarm result is still current and allowed to commit to cache.
    /// Discarded/superseded results return `false` and MUST NOT be written into cache.
    pub fn try_commit_result(&mut self, task_gen: u64) -> bool {
        if self.in_flight_gen == Some(task_gen) {
            self.in_flight_gen = None;
        }
        task_gen != 0 && task_gen == self.latest_gen
    }
}

fn hover_prewarm_controller() -> &'static std::sync::Mutex<HoverPrewarmController> {
    static CTRL: std::sync::OnceLock<std::sync::Mutex<HoverPrewarmController>> = std::sync::OnceLock::new();
    CTRL.get_or_init(|| std::sync::Mutex::new(HoverPrewarmController::new()))
}

pub fn update_hover_prewarm_target(target: Option<(String, bool)>) -> HoverPrewarmAction {
    let Ok(mut ctrl) = hover_prewarm_controller().lock() else {
        return HoverPrewarmAction::CancelTimer;
    };
    ctrl.on_hover(target, std::time::Instant::now())
}

/// Immediately cancels any pending hover prewarm timer and supersedes any in-flight hover prewarm.
pub fn cancel_hover_prewarm() {
    if let Ok(mut ctrl) = hover_prewarm_controller().lock() {
        ctrl.cancel();
    }
}

// 悬停时只检查精确键并提交后台查询。
pub fn fire_hover_prewarm_if_ready() -> bool {
    #[cfg(windows)]
    {
        let task = {
            let Ok(mut ctrl) = hover_prewarm_controller().lock() else {
                return false;
            };
            let Some((path, is_dir)) = ctrl.pending_target.clone() else {
                return false;
            };
            if ctrl.pending_since.is_some_and(|t|t.elapsed().as_millis()<HOVER_PREWARM_DEBOUNCE_MS as u128) {return true;}
            let exact_cached = cached_selection_for(&[path], &[is_dir], false, 0).1;
            ctrl.take_ready_task(std::time::Instant::now(), false, exact_cached, true)
        };
        if let Some((task_gen, path, is_dir)) = task {
            win_reg::dispatch_single_flight_hover_prewarm(task_gen, path, is_dir);
        }
    }
    false
}

pub fn is_drive_root(path: &str) -> bool {
    crate::state::drive_root(Path::new(path)).is_some()
}

pub fn menu_scope(paths: &[String], dirs: &[bool]) -> &'static str {
    if !paths.is_empty() && paths.iter().all(|p| is_drive_root(p)) {
        "drive"
    } else if dirs.iter().all(|&d| d) {
        "dir"
    } else {
        "file"
    }
}

#[derive(Debug)]
struct SelectionJob {
    queued: std::time::Instant,
    paths: Vec<String>,
    dirs: Vec<bool>,
    epoch: u64,
    modifiers: u8,
    key: String,
    priority: u8,
}

impl SelectionJob {
    fn wait_key(&self) -> String {
        if self.priority < 2 { format!("warm:{}", self.key) } else { self.key.clone() }
    }
}

impl CtxScheduler {
    fn claim_lane(&mut self, lane: QueryLane) -> bool {
        if self.active_workers[lane as usize] ||
            !self.queue.iter().any(|job| QueryLane::for_priority(job.priority) == lane) {
            return false;
        }
        self.active_workers[lane as usize] = true;
        true
    }

    fn take_next(&mut self, lane: QueryLane) -> Option<SelectionJob> {
        if let Some(i) = self.queue.iter().position(|j| QueryLane::for_priority(j.priority) == lane) {
            let job = self.queue.remove(i)?;
            if lane == QueryLane::Warm {
                // 预热开始后释放排队占位，前台点击可独立查询同一选区。
                if let Some(waiters) = self.waiters.remove(&job.key) {
                    self.waiters.insert(format!("warm:{}", job.key), waiters);
                }
            }
            return Some(job);
        }
        self.active_workers[lane as usize] = false;
        None
    }

    fn cancel_lane(&mut self, lane: QueryLane) -> Vec<(isize, u32, u64)> {
        let mut cancelled = Vec::new();
        while let Some(job) = self.take_next(lane) {
            cancelled.extend(self.waiters.remove(&job.wait_key()).unwrap_or_default());
        }
        cancelled
    }

    fn queue_selection(&mut self, job: SelectionJob, notify: Option<(isize, u32, u64)>) -> bool {
        if job.epoch != self.epoch { return false; }
        if job.priority < 2 && self.waiters.contains_key(&job.wait_key()) { return true; }
        if let Some(waiters) = self.waiters.get_mut(&job.key) {
            if let Some(target) = notify {
                waiters.retain(|prev| (prev.0, prev.1) != (target.0, target.1));
                waiters.push(target);
            }
            if let Some(pos) = self.queue.iter().position(|entry| entry.key == job.key)
                && self.queue[pos].priority <= job.priority && job.priority != 0
            {
                self.queue.remove(pos);
                let pos = self.queue.iter().position(|entry| entry.priority <= job.priority).unwrap_or(self.queue.len());
                self.queue.insert(pos, job);
            }
            return true;
        }
        if job.priority == 1 {
            self.queue.retain(|entry| {
                if entry.priority != 1 { return true; }
                self.waiters.remove(&entry.key);
                false
            });
        }
        if self.queue.len() >= LIVE_CTX_MAX_QUEUE {
            let Some(i) = self.queue.iter().rposition(|entry| entry.priority <= job.priority && entry.priority < 2) else {
                return false;
            };
            if let Some(old) = self.queue.remove(i) { self.waiters.remove(&old.key); }
        }
        self.waiters.insert(job.key.clone(), notify.into_iter().collect());
        if job.priority == 0 {
            self.queue.push_back(job);
        } else {
            let pos = self.queue.iter().position(|entry| entry.priority <= job.priority).unwrap_or(self.queue.len());
            self.queue.insert(pos, job);
        }
        true
    }
}

#[cfg(windows)]
fn enqueue_selection(paths: Vec<String>, dirs: Vec<bool>, priority: u8, notify: Option<(isize, u32, u64)>, extended: bool) {
    let epoch = current_live_ctx_epoch();
    let modifiers = if extended { 3 } else { 0 };
    let Some(key) = selection_key_with_modifiers(&paths, &dirs, epoch, modifiers) else {
        win_reg::notify_ctx_waiters(notify.as_slice());
        return;
    };
    if cached_selection_for(&paths, &dirs, false, modifiers).0.is_some() {
        win_reg::notify_ctx_waiters(notify.as_slice());
        return;
    }
    let mut state = ctx_scheduler().lock().unwrap_or_else(|e| e.into_inner());
    if !state.queue_selection(SelectionJob { queued: std::time::Instant::now(), paths, dirs, key, priority, epoch, modifiers }, notify) {
        drop(state);
        win_reg::notify_ctx_waiters(notify.as_slice());
        return;
    }
    let lane = QueryLane::for_priority(priority);
    if !state.claim_lane(lane) { return; }
    let worker = if lane == QueryLane::Click { "luma-menu-click" } else { "luma-menu-cache" };
    if std::thread::Builder::new().name(worker.into()).spawn(move || {
        loop {
            let job = {
                let mut state = ctx_scheduler().lock().unwrap_or_else(|e| e.into_inner());
                let Some(job) = state.take_next(lane) else { return; };
                job
            };
            let started = std::time::Instant::now();
            let mut publish = None;
            let extended = extended_verbs(job.modifiers);
            let fetched = win_reg::query_stream(lane, &job.paths, extended, 6000, |items| {
                if job.epoch != current_live_ctx_epoch() { return; }
                tracing::debug!(target: "luma_files::menu", ?lane, count = items.len(),
                    classic_us = started.elapsed().as_micros() as u64, "menu classic ready");
                let portable=if job.paths.len()==1 && !extended {
                    let mut rows=templatize_bucket_entries(&items,&job.paths[0]);
                    retain_entries(&mut rows, |entry|valid_template(entry,&job.paths[0]));
                    rows
                } else {vec![]};
                if let Ok(mut cache) = live_ctx_cache().lock() {
                    let now=std::time::Instant::now();
                    if job.paths.len()==1 && !extended {
                        let key=type_bucket_key_for_path_at_epoch(&job.paths[0],job.dirs[0],job.epoch);
                        if !portable.is_empty() && cache.get(&key).is_none_or(|(_,old)|old.len()<portable.len()) {
                            insert_cache_bounded(&mut cache,key,portable,now);
                        }
                    }
                    let key = format!("stage:{}", job.key);
                    if cache.get(&key).is_none_or(|(_,old)|old.len()<=items.len()) {
                        insert_cache_bounded(&mut cache,key,items,now);
                    }
                }
                let waiting = ctx_scheduler().lock().unwrap_or_else(|e| e.into_inner())
                    .waiters.get(&job.key).cloned().unwrap_or_default();
                win_reg::notify_ctx_waiters(&waiting);
            });
            tracing::debug!(
                target: "luma_files::menu",
                source = "shell-helper",
                lane = ?lane,
                queued_us = started.saturating_duration_since(job.queued).as_micros() as u64,
                query_us = started.elapsed().as_micros() as u64,
                total_us = job.queued.elapsed().as_micros() as u64,
                received = fetched.is_some(),
                extended,
                count = fetched.as_ref().map_or(0, Vec::len),
                "menu query"
            );
            if job.epoch == current_live_ctx_epoch()
                && let Some(items) = fetched
                && store_live_ctx_cache_with_modifiers(
                    &job.paths, &job.dirs, job.epoch, &items, job.modifiers,
                )
            {
                publish = Some(items);
            }
            let waiters = ctx_scheduler().lock().unwrap_or_else(|e| e.into_inner())
                .waiters.remove(&job.wait_key()).unwrap_or_default();
            win_reg::notify_ctx_waiters(&waiters);
            if let Some(items) = publish {
                tracing::debug!(target: "luma_files::menu", priority = job.priority, count = items.len(), elapsed_ms = started.elapsed().as_millis() as u64, "menu cached");
                publish_options(menu_scope(&job.paths, &job.dirs), &items);
            }
        }
    }).is_err() {
        let waiters = state.cancel_lane(lane);
        drop(state);
        win_reg::notify_ctx_waiters(&waiters);
    }
}

fn same_parent(paths: &[String]) -> bool {
    if paths.is_empty() || paths.len() > 64 { return false; }
    if paths.len() == 1 { return true; }
    // 所有卷根的 Shell 父项均为此电脑。
    if paths.iter().any(|p| is_drive_root(p)) {
        let mut drives = HashSet::new();
        return paths.iter().all(|p| is_drive_root(p) && drives.insert(p.as_bytes()[0].to_ascii_uppercase()));
    }
    fn parent(path: &str) -> Option<&str> {
        path.rsplit_once(['\\', '/']).map(|(p, _)| p)
    }
    let Some(root) = parent(&paths[0]) else { return false; };
    let mut seen = HashSet::new();
    paths.iter().all(|path| parent(path) == Some(root) && seen.insert(path))
}

#[cfg(windows)]
fn print_command(command: &str) -> bool {
    let (base, verb) = command.split_once('\u{1f}').unwrap_or((command, ""));
    let Some(label) = base.strip_prefix("icom:0:") else { return false };
    verb.eq_ignore_ascii_case("print") || (verb.is_empty() && matches!(
        label.split(['(', '（']).next().unwrap_or_default().trim().trim_end_matches(['.', '…']).to_ascii_lowercase().as_str(),
        "打印" | "print"
    ))
}

#[cfg(windows)]
fn is_photo_path(path: &str) -> bool {
    std::path::Path::new(path).extension().and_then(|s| s.to_str()).is_some_and(|s| matches!(
        s.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "bmp" | "gif" | "tif" | "tiff" |
        "webp" | "heic" | "heif" | "avif" | "wdp" | "jxr"
    ))
}

// 批量打印先核对选区形态，避免 Shell 只处理首项而静默漏掉其余项目。
#[cfg(windows)]
fn print_refusal(command: &str, paths: &[String]) -> Option<&'static str> {
    if !print_command(command) { return None; }
    if paths.is_empty() { return Some("所选项目已变化，请刷新后重试"); }
    if paths.len() > 64 { return Some("一次最多打印 64 个项目，请分批选择"); }
    if paths.len() > 1 && !same_parent(paths) {
        return Some("不同文件夹中的项目不能一起打印，请分别选择");
    }
    if paths.len() > 1 {
        let any_photo = paths.iter().any(|p| is_photo_path(p));
        let all_photo = paths.iter().all(|p| is_photo_path(p) && std::path::Path::new(p).is_file());
        if any_photo && !all_photo {
            return Some("图片与其他类型混合选择时不支持批量打印，请只选择图片");
        }
    }
    None
}

#[cfg(windows)]
pub fn execute_for_selection(command: &str, paths: &[String], dirs: &[bool], extended: bool, report: impl FnOnce(i32) + Send + 'static) -> Result<(), &'static str> {
    use std::os::windows::process::CommandExt;
    let stale = "菜单项目已失效，请刷新后重试";
    if let Some(reason) = print_refusal(command, paths) {
        tracing::info!(target: "luma_files::menu", reason, count = paths.len(), "menu print refused");
        return Err(reason);
    }
    let epoch = current_live_ctx_epoch();
    if selection_key(paths, dirs, epoch).is_none() { return Err(stale); }
    let classic = command.starts_with("icom:") || command.starts_with("icom_sub:");
    let registry = command.starts_with("registry:");
    let modern = command.starts_with("ecmd:") || command.starts_with("ecmd_sub:");
    if !classic && (paths.len() != 1 || !(registry || modern)) { return Err(stale); }
    let extended = classic && extended;
    let (command, paths, dirs) = (command.to_owned(), paths.to_vec(), dirs.to_vec());
    let print_kind = if print_command(&command) {
        if paths.iter().all(|path| is_photo_path(path)) { Some("print_photo") } else { Some("print_shell") }
    } else { None };
    std::thread::Builder::new().name("luma-menu-invoke".into()).spawn(move || {
        let started = std::time::Instant::now();
        let failed_code = |kind: &'static str, code: i32| {
            tracing::info!(target: "luma_files::menu", category = kind, count = paths.len(), ok = false, code, elapsed_ms = started.elapsed().as_millis() as u64, "print command finished");
        };
        if current_live_ctx_epoch() != epoch || paths.iter().zip(&dirs).any(|(path, dir)|
            std::fs::metadata(path).map_or(true, |meta| meta.is_dir() != *dir))
        { if let Some(kind) = print_kind { failed_code(kind, 2); } report(2); return; }
        let command = if registry {
            let Some(verified) = win_reg::recheck_static(&command, menu_scope(&paths, &dirs)) else {
                tracing::debug!(target: "luma_files::menu", "static verb changed");
                report(2);
                return;
            };
            verified
        } else { command };
        if current_live_ctx_epoch() != epoch { if let Some(kind) = print_kind { failed_code(kind, 2); } report(2); return; }
        if let Some(kind) = print_kind {
            tracing::info!(target: "luma_files::menu", category = kind, count = paths.len(), extended, "print command dispatch");
        }
        if classic || registry {
            let child = std::env::current_exe().and_then(|exe| {
                let mut cmd = std::process::Command::new(exe);
                if extended {
                    cmd.args(["--shell-helper", "selection", "--extended", &command]);
                } else {
                    cmd.args(["--shell-helper", "selection", &command]);
                }
                cmd.args(&paths).creation_flags(0x0800_0000).spawn()
            });
            tracing::debug!(target: "luma_files::menu", ok = child.is_ok(), extended, "menu helper dispatch");
            let code = child.and_then(|mut c| c.wait()).ok().and_then(|s| s.code()).unwrap_or(3);
            if let Some(kind) = print_kind {
                tracing::info!(target: "luma_files::menu", category = kind, count = paths.len(), ok = code == 0, code, elapsed_ms = started.elapsed().as_millis() as u64, "print command finished");
            } else {
                tracing::debug!(target: "luma_files::menu", code, count = paths.len(), elapsed_ms = started.elapsed().as_millis() as u64, "menu helper finished");
            }
            if code != 0 { report(code); }
        } else {
            win_reg::execute_shell_ext(&command, &paths[0]);
        }
    }).map(|_| ()).map_err(|_| stale)
}

#[cfg(windows)]
pub fn request_menu(paths: Vec<String>, dirs: Vec<bool>, hwnd: isize, msg: u32, session: u64, extended: bool) {
    note_menu_session(session);
    tracing::debug!(target: "luma_files::menu", session, count = paths.len(), "files menu request");
    enqueue_selection(paths, dirs, 2, Some((hwnd, msg, session)), extended);
}

#[cfg(windows)]
pub fn prewarm_selection(paths: Vec<String>, dirs: Vec<bool>) {
    enqueue_selection(paths, dirs, 1, None, false);
}

pub fn prewarm_common_shell_ext_buckets() {
    #[cfg(windows)]
    {
        static WARM: std::sync::Once = std::sync::Once::new();
        WARM.call_once(|| { let _ = std::thread::Builder::new().name("luma-menu-early".into()).spawn(win_reg::warm_helper); });
    }
}

pub fn prefetch_directory_shell_ext_async(
    dir_path: String,
    sample_subdir: Option<String>,
    sample_files: Vec<String>,
) {
    #[cfg(windows)]
    {
        if dir_path.trim().is_empty() || dir_path.to_ascii_lowercase().starts_with("shell:") {
            return;
        }
        let _ = std::thread::Builder::new().name("luma-menu-directory".into()).spawn(move || {
        win_reg::sync_registry_signature_epoch(false);
        let epoch = current_live_ctx_epoch();
        let mut types = HashSet::new();
        // 目录切换时清掉尚未开始的旧样本，不影响点击或悬停查询。
        {
            let mut q = ctx_scheduler().lock().unwrap_or_else(|e| e.into_inner());
            let stale:Vec<_>=q.queue.iter().filter(|j|j.priority==0).map(|j|j.key.clone()).collect();
            q.queue.retain(|j|j.priority!=0);
            for key in stale { q.waiters.remove(&key); }
        }
        for path in sample_files {
            if epoch != current_live_ctx_epoch() { return; }
            let bucket = type_bucket_key_for_path_at_epoch(&path, false, epoch);
            if !bucket.is_empty() && types.insert(bucket) && !is_bucket_cached_for_path(&path, false) {
                enqueue_selection(vec![path], vec![false], 0, None, false);
            }
        }
        if let Some(dir) = sample_subdir && !is_bucket_cached_for_path(&dir,true) {
            enqueue_selection(vec![dir],vec![true],0,None,false);
        }
    });
    }
    #[cfg(not(windows))]
    {
        let _ = (dir_path, sample_subdir, sample_files);
    }
}

#[cfg(windows)]
mod win_reg {
    use super::*;
    use windows::core::{Interface, HSTRING, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW,
        RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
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

    fn read_reg_dword(hkey: HKEY, value_name: &str) -> Option<u32> {
        let mut vtype = REG_VALUE_TYPE(0);
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let vname = HSTRING::from(value_name);
        unsafe {
            if RegQueryValueExW(
                hkey,
                windows::core::PCWSTR(vname.as_ptr()),
                None,
                Some(&mut vtype),
                Some((&mut val as *mut u32) as *mut u8),
                Some(&mut size),
            )
            .is_ok()
                && vtype == REG_DWORD
                && size == 4
            {
                Some(val)
            } else {
                None
            }
        }
    }

    fn load_blocked_shell_ext_clsids() -> HashSet<String> {
        let mut blocked = HashSet::new();
        let sub = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked");
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            let mut hkey = HKEY::default();
            unsafe {
                if RegOpenKeyExW(root, &sub, Some(0), KEY_READ, &mut hkey).is_err() {
                    continue;
                }
                let mut idx = 0u32;
                let mut name_buf = [0u16; 128];
                loop {
                    let mut name_len = name_buf.len() as u32;
                    let res = RegEnumValueW(
                        hkey,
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
                    if idx > 512 {
                        break;
                    }
                    let raw = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                    if let Some(norm) = normalize_braced_guid(&raw) {
                        blocked.insert(norm);
                    }
                }
                let _ = RegCloseKey(hkey);
            }
        }
        blocked
    }

    /// Pure-registry check that the CLSID has an `InprocServer32` in the native 64-bit registry view
    /// (filters out 32-bit-only WOW64 handlers without ever calling `CoCreateInstance` or `LoadLibrary`).
    fn clsid_has_native_inproc_server(clsid: &str) -> bool {
        let sub = HSTRING::from(format!("CLSID\\{clsid}\\InprocServer32"));
        let mut hkey = HKEY::default();
        unsafe {
            let flags = KEY_READ | KEY_WOW64_64KEY;
            if RegOpenKeyExW(HKEY_CLASSES_ROOT, &sub, Some(0), flags, &mut hkey).is_ok() {
                let has_dll = read_reg_string(hkey, None).is_some();
                let _ = RegCloseKey(hkey);
                has_dll
            } else {
                false
            }
        }
    }

    fn clsid_suppression_policy(clsid: &str) -> Option<u32> {
        let sub = HSTRING::from(format!("CLSID\\{clsid}"));
        let mut hkey = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CLASSES_ROOT, &sub, Some(0), KEY_READ | KEY_WOW64_64KEY, &mut hkey).is_ok() {
                let pol = read_reg_dword(hkey, "SuppressionPolicy");
                let _ = RegCloseKey(hkey);
                pol
            } else {
                None
            }
        }
    }

    /// Computes a lightweight pure-registry signature hash across Shell `shell` and
    /// `shellex\ContextMenuHandlers` + `Blocked` keys using `RegQueryInfoKeyW` subkey counts and
    /// last-write timestamps (NO `CoCreateInstance`, NO DLL loading).
    pub(super) fn compute_registry_handlers_signature() -> u64 {
        use windows::Win32::Foundation::FILETIME;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |acc: &mut u64, v: u64| {
            *acc ^= v;
            *acc = acc.wrapping_mul(0x0100_0000_01b3);
        };
        let keys: &[(HKEY, &str)] = &[
            (HKEY_CURRENT_USER, r"Software\Classes\*\shell"),
            (HKEY_CLASSES_ROOT, r"*\shell"),
            (HKEY_CLASSES_ROOT, r"*\shellex\ContextMenuHandlers"),
            (HKEY_CURRENT_USER, r"Software\Classes\Directory\shell"),
            (HKEY_CLASSES_ROOT, r"Directory\shell"),
            (HKEY_CLASSES_ROOT, r"Directory\shellex\ContextMenuHandlers"),
            (HKEY_CLASSES_ROOT, r"Directory\Background\shell"),
            (HKEY_CLASSES_ROOT, r"Directory\Background\shellex\ContextMenuHandlers"),
            (HKEY_CLASSES_ROOT, r"Folder\shell"),
            (HKEY_CLASSES_ROOT, r"Folder\shellex\ContextMenuHandlers"),
            (HKEY_CLASSES_ROOT, r"AllFilesystemObjects\shell"),
            (HKEY_CLASSES_ROOT, r"AllFilesystemObjects\shellex\ContextMenuHandlers"),
            (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked"),
            (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked"),
        ];
        for &(root, sub) in keys {
            let sk = HSTRING::from(sub);
            let mut hk = HKEY::default();
            unsafe {
                if RegOpenKeyExW(root, &sk, Some(0), KEY_READ, &mut hk).is_ok() {
                    let mut subkeys = 0u32;
                    let mut values = 0u32;
                    let mut ft = FILETIME::default();
                    let _ = RegQueryInfoKeyW(
                        hk,
                        None,
                        None,
                        None,
                        Some(&mut subkeys),
                        None,
                        None,
                        Some(&mut values),
                        None,
                        None,
                        None,
                        Some(&mut ft),
                    );
                    let _ = RegCloseKey(hk);
                    mix(&mut h, subkeys as u64);
                    mix(&mut h, values as u64);
                    mix(&mut h, ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64));
                } else {
                    mix(&mut h, 0xDEAD_BEEF);
                }
            }
        }
        h
    }

    struct StaticRegistryCache {
        epoch: u64,
        signature: u64,
        last_checked: std::time::Instant,
        catalog: Option<ShellExtCatalog>,
        ext_verbs: std::collections::HashMap<String, Vec<ShellExtEntry>>,
    }

    fn static_reg_cache() -> &'static std::sync::Mutex<StaticRegistryCache> {
        static CACHE: std::sync::OnceLock<std::sync::Mutex<StaticRegistryCache>> = std::sync::OnceLock::new();
        CACHE.get_or_init(|| {
            std::sync::Mutex::new(StaticRegistryCache {
                epoch: 0,
                signature: 0,
                last_checked: std::time::Instant::now(),
                catalog: None,
                ext_verbs: std::collections::HashMap::new(),
            })
        })
    }

    /// Checks whether the registry `ContextMenuHandlers` / `shell` signature changed (e.g. app
    /// install/uninstall). Rate-limited to once every 5s unless `force == true`.
    /// When a change is detected, bumps the global epoch so both static and live caches invalidate.
    pub(super) fn sync_registry_signature_epoch(force: bool) {
        let should_check = {
            let Ok(g) = static_reg_cache().lock() else {
                return;
            };
            force || g.epoch == 0 || g.last_checked.elapsed() >= std::time::Duration::from_secs(5)
        };
        if !should_check {
            return;
        }
        let sig = compute_registry_handlers_signature();
        let changed = if let Ok(mut g) = static_reg_cache().lock() {
            g.last_checked = std::time::Instant::now();
            let prev = if g.epoch == 0 { None } else { Some(g.signature) };
            let diff = should_invalidate_for_registry_signature(prev, sig);
            g.signature = sig;
            if diff {
                g.catalog = None;
                g.ext_verbs.clear();
            } else if g.epoch == 0 {
                g.epoch = current_live_ctx_epoch();
            }
            diff
        } else {
            false
        };
        if changed {
            let new_ep = bump_epoch();
            if let Ok(mut g) = static_reg_cache().lock() {
                g.epoch = new_ep;
            }
        }
    }

    pub(super) fn has_object_dynamic_handlers(target_path: &str, is_dir: bool) -> bool {
        if is_dir {
            return false;
        }
        let ext = Path::new(target_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        // `.lnk` shortcuts may resolve to different target types per file.
        ext == "lnk"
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

    // 重新读取静态动词并要求当前 Shell 菜单也提供对应标题和规范动词。
    pub(super) fn recheck_static(command: &str, kind: &str) -> Option<String> {
        let (id, label, template): (String, String, String) =
            serde_json::from_str(command.strip_prefix("registry:")?).ok()?;
        let (scope, keys): (_, &[&str]) = match kind {
            "drive" => (ShellExtScope::Drive, &[r"Drive\shell"]),
            "dir" => (ShellExtScope::Directory, &[r"Directory\shell", r"Folder\shell", r"AllFilesystemObjects\shell"]),
            "file" => (ShellExtScope::File, &[r"*\shell", r"AllFilesystemObjects\shell"]),
            _ => return None,
        };
        let verb = id.splitn(3, ':').nth(2)?;
        if verb.is_empty() || verb.contains(['\\','/']) || verb.chars().any(char::is_control) { return None; }
        let verb = if verb.eq_ignore_ascii_case(&label) { label.as_str() } else { verb };
        let mut out = Vec::new();
        for key in keys {
            scan_scope_inner(HKEY_CLASSES_ROOT, key, scope, &mut out, &mut HashSet::new(), Some(verb));
        }
        if out.len() != 1 || out[0].id != id || out[0].label != label || out[0].command != template { return None; }
        Some(format!("icom:0:{label}\u{1f}{verb}"))
    }

    fn command_owner(command: &str) -> Option<(String, String)> {
        let exe = expand_env_vars(&extract_exe_from_command(command)?);
        if !command.trim_start().starts_with('"') && exe.contains(char::is_whitespace) { return None; }
        if exe.contains('%') || exe.as_bytes().get(1) != Some(&b':') { return None; }
        let file = Path::new(&exe);
        if !file.is_absolute() || !direct_program(file.file_name()?.to_str()?) { return None; }
        // 仅按相同的绝对程序路径归组，不探测映射驱动器或打开文件。
        if exe[2..].contains([':', '"', '*', '?']) || exe.chars().any(char::is_control)
            || file.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return None;
        }
        let label = file.file_stem()?.to_str()?;
        plain_app_label(label).then(|| (format!("exe:{exe}"), label.to_owned()))
    }

    // 在隔离进程按当前选择范围读取唯一匹配的静态动词。
    fn bind_registered_sources(items: &mut [ShellExtEntry], paths: &[String]) {
        let Some(first) = paths.first() else { return };
        let dir = Path::new(first).is_dir();
        if paths.iter().skip(1).any(|p| Path::new(p).is_dir() != dir) { return; }
        let kind = menu_scope(paths, &[dir]);
        let (scope, keys): (_, &[&str]) = match kind {
            "drive" => (ShellExtScope::Drive, &[r"Drive\shell"]),
            "dir" => (ShellExtScope::Directory, &[r"Directory\shell", r"Folder\shell", r"AllFilesystemObjects\shell"]),
            "file" => (ShellExtScope::File, &[r"*\shell", r"AllFilesystemObjects\shell"]),
            _ => return,
        };
        let ext_key = Path::new(first).extension().and_then(|e| e.to_str())
            .filter(|e| !dir && paths.len() == 1 && !e.is_empty() && !e.contains(['\\','/']))
            .map(|ext| format!(r"SystemFileAssociations\.{ext}\shell"));
        for item in items {
            let Some((_,verb)) = item.command.split_once('\u{1f}') else { continue };
            if !item.command.starts_with("icom:") || verb.is_empty() || verb.len() > 255
                || verb.contains(['\\','/']) || verb.chars().any(char::is_control)
            { continue; }
            let mut found = Vec::new();
            for key in keys {
                scan_scope_inner(HKEY_CLASSES_ROOT, key, scope, &mut found, &mut HashSet::new(), Some(verb));
            }
            if let Some(key) = ext_key.as_deref() {
                scan_scope_inner(HKEY_CLASSES_ROOT, key, ShellExtScope::FileExt, &mut found, &mut HashSet::new(), Some(verb));
            }
            bind_classic_source(item, &found);
        }
    }

    fn scan_scope(
        root: HKEY, subkey: &str, scope: ShellExtScope, out: &mut Vec<ShellExtEntry>, seen_cmds: &mut HashSet<String>,
    ) {
        scan_scope_inner(root, subkey, scope, out, seen_cmds, None)
    }

    fn scan_scope_inner(
        root: HKEY,
        subkey: &str,
        scope: ShellExtScope,
        out: &mut Vec<ShellExtEntry>,
        seen_cmds: &mut HashSet<String>,
        only: Option<&str>,
    ) {
        let sk = HSTRING::from(subkey);
        let mut hparent = HKEY::default();
        unsafe {
            if RegOpenKeyExW(root, &sk, Some(0), KEY_READ, &mut hparent).is_err() {
                return;
            }
            let mut idx = 0u32;
            let mut pending = false;
            let mut name_buf = [0u16; 256];
            loop {
                let key_name = if let Some(verb) = only {
                    if idx != 0 || verb.contains(['\\','/']) { break; }
                    idx += 1;
                    verb.to_owned()
                } else {
                    let mut name_len = name_buf.len() as u32;
                    let res = RegEnumKeyExW(hparent, idx, Some(PWSTR(name_buf.as_mut_ptr())),
                        &mut name_len, None, None, None, None);
                    if res.is_err() || idx >= 120 { break; }
                    idx += 1;
                    String::from_utf16_lossy(&name_buf[..name_len as usize])
                };
                if is_builtin_or_noisy_verb(&key_name) {
                    continue;
                }
                let verb_path = HSTRING::from(format!("{subkey}\\{key_name}"));
                let mut hverb = HKEY::default();
                if RegOpenKeyExW(root, &verb_path, Some(0), KEY_READ, &mut hverb).is_err() {
                    continue;
                }
                let flags = read_reg_dword(hverb, "CommandFlags").unwrap_or_default();
                let mut placement = registry_placement(read_reg_string(hverb, Some("Position")).as_deref(), flags);
                let suppression = read_reg_dword(hverb, "SuppressionPolicy");
                let skip = has_reg_value(hverb, "LegacyDisable")
                    || has_reg_value(hverb, "ProgrammaticAccessOnly")
                    || has_reg_value(hverb, "Extended")
                    || has_reg_value(hverb, "ContextMenuOptIn")
                    || suppression.is_some_and(|p| p != 0);
                let raw_lbl = read_reg_string(hverb, Some("MUIVerb"))
                    .or_else(|| read_reg_string(hverb, None))
                    .unwrap_or_else(|| key_name.clone());
                let mut has_modern_handler = has_reg_value(hverb, "ExplorerCommandHandler")
                    || has_reg_value(hverb, "DelegateExecute")
                    || has_reg_value(hverb, "SubCommands");
                let icon_reg = read_reg_string(hverb, Some("Icon"));
                let has_uac_shield = has_reg_value(hverb, "HasLUAShield");
                let _ = RegCloseKey(hverb);
                if skip { continue; }
                if flags & FLAG_SEPARATOR != 0 {
                    pending = true;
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
                    has_modern_handler |= has_reg_value(hcmd, "DelegateExecute");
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
                if !has_modern_handler {
                    placement.app = command_owner(&command);
                }
                let norm_cmd = command.to_ascii_lowercase();
                if !seen_cmds.insert(norm_cmd) {
                    continue;
                }
                placement.before |= std::mem::take(&mut pending);
                let scope_tag = match scope {
                    ShellExtScope::File => "file",
                    ShellExtScope::Directory => "dir",
                    ShellExtScope::Background => "bg",
                    ShellExtScope::Drive => "drive",
                    ShellExtScope::FileExt => "ext",
                };
                let icon_bgra = if only.is_some() { None } else if let Some(ref spec) = icon_reg {
                    icon_spec_to_premul_bgra(spec)
                } else if has_uac_shield {
                    real_uac_shield_icon_bgra().cloned()
                } else {
                    extract_exe_from_command(&command)
                        .and_then(|exe| icon_spec_to_premul_bgra(&exe))
                };
                out.push(ShellExtEntry {
                    placement,
                    id: format!("ext:{scope_tag}:{}", key_name.to_ascii_lowercase()),
                    label,
                    command,
                    scope,
                    icon_bgra,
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
        blocked: &HashSet<String>,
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
                let handler_suppression = read_reg_dword(hsub, "SuppressionPolicy");
                let has_opt_in = has_reg_value(hsub, "ContextMenuOptIn");
                let _ = RegCloseKey(hsub);
                let clsid = if raw_clsid.starts_with('{') {
                    raw_clsid
                } else if key_name.starts_with('{') {
                    key_name.clone()
                } else {
                    continue;
                };
                let eff_suppression = handler_suppression.or_else(|| clsid_suppression_policy(&clsid));
                let has_native_srv = clsid_has_native_inproc_server(&clsid);
                if is_shellex_handler_suppressed(&clsid, blocked, eff_suppression, has_opt_in, has_native_srv) {
                    continue;
                }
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
                    placement: MenuPlacement::default(),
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
        sync_registry_signature_epoch(false);
        let epoch = current_live_ctx_epoch();
        if let Ok(g) = static_reg_cache().lock()
            && g.epoch == epoch
            && let Some(ref cached) = g.catalog
        {
            return cached.clone();
        }
        let blocked = load_blocked_shell_ext_clsids();
        let mut cat = ShellExtCatalog::default();
        let mut seen_file = HashSet::new();
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\*\\shell", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_scope(HKEY_CLASSES_ROOT, "*\\shell", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "*\\shellex\\ContextMenuHandlers", ShellExtScope::File, &blocked, &mut cat.file, &mut seen_file);

        let mut seen_dir = HashSet::new();
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\Directory\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_scope(HKEY_CLASSES_ROOT, "Directory\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "Directory\\shellex\\ContextMenuHandlers", ShellExtScope::Directory, &blocked, &mut cat.directory, &mut seen_dir);
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\Folder\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_scope(HKEY_CLASSES_ROOT, "Folder\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "Folder\\shellex\\ContextMenuHandlers", ShellExtScope::Directory, &blocked, &mut cat.directory, &mut seen_dir);

        let mut seen_bg = HashSet::new();
        scan_scope(HKEY_CURRENT_USER, "Software\\Classes\\Directory\\Background\\shell", ShellExtScope::Background, &mut cat.background, &mut seen_bg);
        scan_scope(HKEY_CLASSES_ROOT, "Directory\\Background\\shell", ShellExtScope::Background, &mut cat.background, &mut seen_bg);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "Directory\\Background\\shellex\\ContextMenuHandlers", ShellExtScope::Background, &blocked, &mut cat.background, &mut seen_bg);

        // AllFilesystemObjects applies to both files and folders in Windows Shell
        scan_scope(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shell", ShellExtScope::File, &mut cat.file, &mut seen_file);
        scan_scope(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shell", ShellExtScope::Directory, &mut cat.directory, &mut seen_dir);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shellex\\ContextMenuHandlers", ShellExtScope::File, &blocked, &mut cat.file, &mut seen_file);
        scan_shellex_handlers(HKEY_CLASSES_ROOT, "AllFilesystemObjects\\shellex\\ContextMenuHandlers", ShellExtScope::Directory, &blocked, &mut cat.directory, &mut seen_dir);

        let mut seen_drv = HashSet::new();
        scan_scope(HKEY_CLASSES_ROOT, "Drive\\shell", ShellExtScope::Drive, &mut cat.drive, &mut seen_drv);

        cat.send_to = scan_send_to();
        if let Ok(mut g) = static_reg_cache().lock() {
            g.epoch = epoch;
            g.catalog = Some(cat.clone());
        }
        cat
    }

    pub fn scan_verbs_for_extension(ext_no_dot: &str) -> Vec<ShellExtEntry> {
        let ext = ext_no_dot.trim().trim_start_matches('.').to_ascii_lowercase();
        if ext.is_empty() {
            return Vec::new();
        }
        sync_registry_signature_epoch(false);
        let epoch = current_live_ctx_epoch();
        if let Ok(g) = static_reg_cache().lock()
            && g.epoch == epoch
            && let Some(cached) = g.ext_verbs.get(&ext)
        {
            return cached.clone();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let sub = format!("SystemFileAssociations\\.{ext}\\shell");
        scan_scope(HKEY_CLASSES_ROOT, &sub, ShellExtScope::FileExt, &mut out, &mut seen);
        if let Ok(mut g) = static_reg_cache().lock() {
            if g.epoch != epoch {
                g.epoch = epoch;
                g.catalog = None;
                g.ext_verbs.clear();
            }
            g.ext_verbs.insert(ext, out.clone());
        }
        out
    }

    /// Pure-registry static fallback used only if the on-demand helper pipe misses/times out on a cold start.
    pub(super) fn static_registry_fallback_entries_for_selection(
        paths: &[String],
        is_dir_flags: &[bool],
    ) -> Vec<ShellExtEntry> {
        if paths.is_empty() {
            return Vec::new();
        }
        let cat = scan_catalog();
        let all_dirs = is_dir_flags.iter().all(|&d| d);
        let mut out = if menu_scope(paths, is_dir_flags) == "drive" {
            return Vec::new();
        } else if all_dirs {
            cat.directory
        } else {
            cat.file
        };
        if paths.len() == 1 && !all_dirs {
            if let Some(ext) = Path::new(&paths[0]).extension().and_then(|e| e.to_str()) {
                let extra = scan_verbs_for_extension(ext);
                for e in extra {
                    if !out.iter().any(|x| x.command.eq_ignore_ascii_case(&e.command)) {
                        out.push(e);
                    }
                }
            }
        }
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

    /// Queries Windows Shell's real `IContextMenu::QueryContextMenu` for `target_path`
    /// and returns EVERY third-party / Shell extension entry with its true localized title
    /// (e.g. `使用 OPPO 互联分享`, `查看文件占用`, `火绒安全软件`, `Open project in ChatGPT`,
    /// `批量重命名`, `使用 Visual Studio 打开`, `获取超级管理员权限`, `7-Zip`, `CRC SHA`, `同步或备份此文件夹`).
    /// Out-of-process COM isolation: queries third-party Shell extensions in a dedicated
    /// `luma-files --shell-helper query <path>` child process with a strict 2.5s timeout so a
    /// crashing or hanging third-party COM DLL can never crash or freeze `luma-files`.
    pub fn query_live_context_menu_items(target_path: &str) -> Vec<ShellExtEntry> {
        if target_path.is_empty() || target_path.to_ascii_lowercase().starts_with("shell:") {
            return Vec::new();
        }
        let paths = [target_path.to_string()];
        if let Some(res) = query_via_persistent_helper(QueryLane::Click, &paths, false, 2500) {
            return res;
        }
        static_registry_fallback_entries_for_selection(&paths, &[Path::new(target_path).is_dir()])
    }

    pub(crate) fn query_live_context_menu_items_inproc(target_path: &str) -> Vec<ShellExtEntry> {
        visit_selection(&[target_path.to_owned()], None, false).0
    }

    /// Queries COM `IContextMenu` for 1 or more paths on the current STA thread (reusing loaded COM DLLs).
    /// Multi-select (`paths.len() > 1`) binds all children under the shared parent folder via
    /// `IShellFolder::GetUIObjectOf` so Windows Shell returns authentic multi-selection verbs.
    pub(crate) fn query_live_context_menu_items_multi_inproc(paths: &[String]) -> Vec<ShellExtEntry> {
        visit_selection(paths, None, false).0
    }

    unsafe fn read_menu_item(
        menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        pos: u32,
        bitmap: bool,
    ) -> Option<(windows::Win32::UI::WindowsAndMessaging::MENUITEMINFOW, String)> {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let mut buf = [0u16; 512];
        let mut info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING | MIIM_ID | MIIM_SUBMENU | MIIM_FTYPE | MIIM_STATE,
            dwTypeData: PWSTR(buf.as_mut_ptr()),
            cch: (buf.len() - 1) as u32,
            ..Default::default()
        };
        if bitmap {
            info.fMask |= MIIM_BITMAP;
        }
        unsafe { GetMenuItemInfoW(menu, pos, true, &mut info) }.ok()?;
        let mut len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 && info.fType.0 & MFT_SEPARATOR.0 == 0 {
            let copied = unsafe { GetMenuStringW(menu, pos, Some(&mut buf), MF_BYPOSITION) };
            len = (copied as usize).min(buf.len());
        }
        info.dwTypeData = PWSTR::null();
        Some((info, clean_menu_label(&String::from_utf16_lossy(&buf[..len]))))
    }

    unsafe fn init_context_submenu(
        ctx: &windows::Win32::UI::Shell::IContextMenu,
        submenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        pos: u32,
    ) {
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
        use windows::Win32::UI::Shell::{IContextMenu2, IContextMenu3};
        use windows::Win32::UI::WindowsAndMessaging::WM_INITMENUPOPUP;
        if let Ok(ctx3) = ctx.cast::<IContextMenu3>() {
            let mut result = LRESULT(0);
            if unsafe {
                ctx3.HandleMenuMsg2(
                    WM_INITMENUPOPUP,
                    WPARAM(submenu.0 as usize),
                    LPARAM(pos as isize),
                    Some(&mut result),
                )
            }
            .is_ok()
            {
                return;
            }
        }
        if let Ok(ctx2) = ctx.cast::<IContextMenu2>() {
            let _ = unsafe {
                ctx2.HandleMenuMsg(
                    WM_INITMENUPOPUP,
                    WPARAM(submenu.0 as usize),
                    LPARAM(pos as isize),
                )
            };
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn collect_classic_submenu(
        ctx: &windows::Win32::UI::Shell::IContextMenu,
        menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        top_label: &str,
        path: &mut Vec<String>,
        depth: u32,
        seen: &mut HashSet<String>,
        out: &mut Vec<ShellExtSubItem>,
        pending: &mut bool,
        truncated: &mut usize,
        depth_limited: &mut usize,
        disabled_dropped: &mut usize,
    ) {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
        for pos in 0..count {
            let Some((sub, label)) = (unsafe { read_menu_item(menu, pos, false) }) else { continue };
            if sub.fType.0 & MFT_SEPARATOR.0 != 0 {
                *pending = true;
                continue;
            }
            if sub.fState.0 & MFS_DISABLED.0 != 0 || label.is_empty() {
                if sub.fState.0 & MFS_DISABLED.0 != 0 {
                    *disabled_dropped += 1;
                }
                continue;
            }
            let suffix = command_with_verb(ctx, sub.wID, String::new());
            let verb = suffix.trim_start_matches('\u{1f}');
            if !seen.insert(classic_dedup_key(&label, verb, sub.wID)) {
                continue;
            }
            if !sub.hSubMenu.0.is_null() {
                if depth >= CLASSIC_SUB_MAX_DEPTH {
                    *depth_limited += 1;
                    continue;
                }
                path.push(label);
                unsafe { init_context_submenu(ctx, sub.hSubMenu, pos) };
                let mut child_seen = HashSet::new();
                unsafe {
                    collect_classic_submenu(
                        ctx,
                        sub.hSubMenu,
                        top_label,
                        path,
                        depth + 1,
                        &mut child_seen,
                        out,
                        pending,
                        truncated,
                        depth_limited,
                        disabled_dropped,
                    )
                };
                path.pop();
                continue;
            }
            path.push(label);
            let flat_label = submenu_flat_label(path);
            let command = format!("icom_sub:{top_label}\t{}{suffix}", path.join("\t"));
            if out.len() >= CLASSIC_SUB_ITEM_LIMIT {
                *truncated += 1;
            } else {
                push_child(out, pending, 0, flat_label, command);
            }
            path.pop();
        }
    }

    // 仅显式诊断时写入耗时，不记录文件名、动词和扩展标识。
    fn phase(name: &str, start: std::time::Instant, index:u32) {
        if let Some(path)=std::env::var_os("LUMA_MENU_TIMINGS") {
            use std::io::Write;
            if let Ok(mut log)=std::fs::OpenOptions::new().append(true).create(true).open(path) {
                let _=writeln!(log,"{} {} {}",name,index,start.elapsed().as_micros());
            }
        }
    }

    fn collect_classic_menu(
        ctx: &windows::Win32::UI::Shell::IContextMenu,
        menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        seen: &mut HashSet<String>,
        out: &mut Vec<ShellExtEntry>,
        ready: impl FnOnce(&mut Vec<ShellExtEntry>),
    ) {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let started = std::time::Instant::now();
        let mut children = Vec::new();
        let mut order = ClassicOrder::default();
        let mut duplicate_dropped = 0usize;
        let mut disabled_dropped = 0usize;
        let mut sub_truncated = 0usize;
        let mut sub_depth_limited = 0usize;
        let mut sub_total = 0usize;
        let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
        for pos in 0..count {
            let Some((info, clean)) = (unsafe { read_menu_item(menu, pos, true) }) else { continue };
            if info.fType.0 & MFT_SEPARATOR.0 != 0 {
                order.pending = true;
                continue;
            }
            let check=std::time::Instant::now();
            let suffix = command_with_verb(ctx, info.wID, String::new());
            if check.elapsed().as_millis()>2 {phase("verb",check,pos);}
            let verb = suffix.trim_start_matches('\u{1f}');
            if let Some(anchor) = builtin_anchor(verb, &clean) {
                order.anchor(out, anchor);
                continue;
            }
            if info.fState.0 & MFS_DISABLED.0 != 0 || clean.is_empty() {
                if info.fState.0 & MFS_DISABLED.0 != 0 {
                    disabled_dropped += 1;
                }
                continue;
            }
            if is_duplicate_builtin_live_label(&clean, verb) {
                duplicate_dropped += 1;
                continue;
            }
            if !seen.insert(classic_dedup_key(&clean, verb, info.wID)) {
                duplicate_dropped += 1;
                continue;
            }
            let norm = clean.to_ascii_lowercase();
            let has_sub = !info.hSubMenu.0.is_null();
            if has_sub { children.push((out.len(),info.hSubMenu,pos,clean.clone())); }
            let icon_start=std::time::Instant::now();
            let icon_bgra = if is_valid_menu_hbitmap_raw(info.hbmpItem.0 as isize) {
                unsafe { hbitmap_to_premul_bgra(info.hbmpItem) }
            } else { None }.or_else(|| fallback_icon_for_live_label(&clean));
            if icon_start.elapsed().as_millis()>2 {phase("icon",icon_start,pos);}
            out.push(ShellExtEntry {
                placement: order.take(out.len()),
                id: format!("icom:{norm}"),
                label: if has_sub { format!("{clean} ▸") } else { clean.clone() },
                command: format!("icom:{}:{clean}{suffix}", u8::from(has_sub)),
                scope: ShellExtScope::FileExt,
                icon_bgra,
                sub_items: Vec::new(),
            });
        }
        order.finish(out);
        ready(out);
        for (index,child,pos,clean) in children {
            let mut sub_items = Vec::new();
            {
                let sub_start=std::time::Instant::now();
                unsafe { init_context_submenu(ctx, child, pos) };
                let mut pending = false;
                let mut path = Vec::new();
                let mut level_seen = HashSet::new();
                unsafe {
                    collect_classic_submenu(
                        ctx,
                        child,
                        &clean,
                        &mut path,
                        1,
                        &mut level_seen,
                        &mut sub_items,
                        &mut pending,
                        &mut sub_truncated,
                        &mut sub_depth_limited,
                        &mut disabled_dropped,
                    );
                }
                phase("sub",sub_start,pos);
                sub_total += sub_items.len();
                out[index].sub_items = sub_items;
            }
        }
        tracing::debug!(
            target: "luma_files::menu",
            source = "shell-classic",
            session = last_menu_session(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            count,
            visible = out.len(),
            sub_items = sub_total,
            truncated = sub_truncated,
            depth_limited = sub_depth_limited,
            duplicate_dropped,
            disabled_dropped,
            cached = false,
            "classic menu layout"
        );
    }

    pub(super) fn classic_menu_flags(extended: bool) -> u32 {
        use windows::Win32::UI::Shell::{CMF_CANRENAME, CMF_EXPLORE, CMF_EXTENDEDVERBS, CMF_ITEMMENU, CMF_NORMAL};
        let mut flags = CMF_NORMAL | CMF_EXPLORE | CMF_ITEMMENU | CMF_CANRENAME;
        if extended {
            flags |= CMF_EXTENDEDVERBS;
        }
        flags
    }

    pub(super) fn visit_selection(
        paths: &[String],
        command: Option<&str>,
        extended: bool,
    ) -> (Vec<ShellExtEntry>, i32) {
        visit_stream(paths, command, extended, |_| {})
    }

    fn visit_stream(paths: &[String], command: Option<&str>, extended: bool, mut classic: impl FnMut(Vec<ShellExtEntry>)) -> (Vec<ShellExtEntry>, i32) {
        let begin=std::time::Instant::now();
        let mut status = 2;
        if !same_parent(paths) { return (Vec::new(), status); }
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            IContextMenu, IShellFolder, SHBindToParent, SHParseDisplayName,
        };
        use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu};

        let query_flags = classic_menu_flags(extended);
        let mut out = Vec::new();
        let mut seen_labels = HashSet::new();
        unsafe {
            let com_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let com_ok = com_hr.is_ok();
            if com_hr.is_err() && com_hr.0 != -2147417850_i32 {
                return (out, status);
            }
            let mut full_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
            let mut child_pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
            let mut parent_folder: Option<IShellFolder> = None;

            for p in paths {
                if p.is_empty() || p.to_ascii_lowercase().starts_with("shell:") {
                    continue;
                }
                let wide: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
                let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                let mut sfgao = 0u32;
                if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, Some(&mut sfgao)).is_ok()
                    && !pidl.is_null()
                {
                    let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                    if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_pidl))
                        && !child_pidl.is_null()
                    {
                        if parent_folder.is_none() {
                            parent_folder = Some(folder);
                        }
                        full_pidls.push(pidl);
                        child_pidls.push(child_pidl as *const ITEMIDLIST);
                    } else {
                        CoTaskMemFree(Some(pidl as *const c_void));
                    }
                }
            }

            if let Some(folder) = parent_folder
                && child_pidls.len() == paths.len()
            {
                let owner = windows::Win32::Foundation::HWND::default();
                if let Ok(ctx) = folder.GetUIObjectOf::<IContextMenu>(owner, &child_pidls, None)
                    && let Ok(hmenu) = CreatePopupMenu()
                {
                    phase("object",begin,0);
                    if ctx
                        .QueryContextMenu(hmenu, 0, 1, 0x7FFF, query_flags)
                        .is_ok()
                    {
                        if let Some(cmd) = command {
                            status = invoke_verified_menu(&ctx, hmenu, cmd, || {
                                if !photo_selection(paths) { return None; }
                                let data = folder.GetUIObjectOf::<windows::Win32::System::Com::IDataObject>(
                                    owner, &child_pidls, None,
                                );
                                Some(data.and_then(|data| show_photo_printer(&data)))
                            });
                        }
                        if command.is_none() {
                            phase("query",begin,0);
                            collect_classic_menu(&ctx, hmenu, &mut seen_labels, &mut out, |items| {
                                bind_registered_sources(items, paths);
                                let roots:Vec<_> = items.iter().filter(|item| !item.command.starts_with("icom:1:")).cloned().collect();
                                phase("root",begin,0);
                                if !roots.is_empty() { classic(roots); }
                            });
                            phase("walk",begin,0);
                            if paths.len()==1 && out.iter().any(|row|!row.sub_items.is_empty()) {
                                classic(out.clone());
                            }
                        }
                    }
                    let _ = DestroyMenu(hmenu);
                }
            }

            // 打包命令的执行入口只接收单个目标，Shift 只增加经典扩展动词。
            if command.is_none() && paths.len() == 1 && child_pidls.len() == 1 {
                phase("publish",begin,0);
                query_packaged_explorer_commands_in_com(&paths[0], &mut seen_labels, &mut out);
            }
            for pidl in full_pidls {
                CoTaskMemFree(Some(pidl as *const c_void));
            }
            if com_ok {
                CoUninitialize();
            }
        }
        (out, status)
    }

    fn set_current_thread_below_normal() {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }

    fn spawn_persistent_shell_helper_on_demand(lane: QueryLane) {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe)
                .args(["--shell-helper", lane.command()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }

    fn pipe_write_all(
        h: windows::Win32::Foundation::HANDLE,
        data: &[u8],
    ) -> Result<(), ()> {
        use windows::Win32::Storage::FileSystem::WriteFile;
        let mut off = 0usize;
        while off < data.len() {
            let mut written = 0u32;
            unsafe {
                if WriteFile(h, Some(&data[off..]), Some(&mut written), None).is_err() || written == 0 {
                    return Err(());
                }
            }
            off += written as usize;
        }
        Ok(())
    }

    fn pipe_read_line(
        h: windows::Win32::Foundation::HANDLE,
        max_bytes: usize,
    ) -> Result<String, ()> {
        use windows::Win32::Storage::FileSystem::ReadFile;
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            unsafe {
                if ReadFile(h, Some(&mut chunk), Some(&mut read), None).is_err() {
                    if !buf.is_empty() {
                        break;
                    }
                    return Err(());
                }
            }
            if read == 0 {
                break;
            }
            let slice = &chunk[..read as usize];
            if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                buf.extend_from_slice(&slice[..nl]);
                break;
            }
            buf.extend_from_slice(slice);
            if buf.len() >= max_bytes {
                return Err(());
            }
        }
        String::from_utf8(buf).map_err(|_| ())
    }

    // 取消只提交请求。离开作用域前须收完完成通知，才能释放缓冲区或复用事件。
    fn finish_cancelled_pipe_io(
        pipe: windows::Win32::Foundation::HANDLE,
        ov: &windows::Win32::System::IO::OVERLAPPED,
        phase: &'static str,
    ) {
        use windows::Win32::System::IO::{CancelIo, GetOverlappedResult};
        let mut transferred = 0;
        unsafe {
            let requested = CancelIo(pipe).is_ok();
            let completed = GetOverlappedResult(pipe, ov, &mut transferred, true).is_ok();
            tracing::debug!(target: "luma_files::shell_helper", phase, requested, completed, "管道请求已收尾");
        }
    }

    fn pipe_write_all_overlapped(
        h: windows::Win32::Foundation::HANDLE,
        ev: windows::Win32::Foundation::HANDLE,
        data: &[u8],
        timeout_ms: u32,
    ) -> Result<(), ()> {
        use windows::Win32::Foundation::{GetLastError, ERROR_IO_PENDING, WAIT_OBJECT_0};
        use windows::Win32::Storage::FileSystem::WriteFile;
        use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{ResetEvent, WaitForSingleObject};

        let mut off = 0usize;
        while off < data.len() {
            unsafe {
                let _ = ResetEvent(ev);
                let mut ov = OVERLAPPED {
                    hEvent: ev,
                    ..Default::default()
                };
                let mut written = 0u32;
                let res = WriteFile(h, Some(&data[off..]), Some(&mut written), Some(&mut ov));
                if res.is_err() {
                    if GetLastError() != ERROR_IO_PENDING {
                        return Err(());
                    }
                    if WaitForSingleObject(ev, timeout_ms) != WAIT_OBJECT_0 {
                        finish_cancelled_pipe_io(h, &ov, "write");
                        return Err(());
                    }
                    if GetOverlappedResult(h, &ov, &mut written, false).is_err() {
                        return Err(());
                    }
                }
                if written == 0 {
                    return Err(());
                }
                off += written as usize;
            }
        }
        Ok(())
    }

    fn pipe_read_line_overlapped(
        h: windows::Win32::Foundation::HANDLE,
        ev: windows::Win32::Foundation::HANDLE,
        max_bytes: usize,
        timeout_ms: u32,
    ) -> Result<String, ()> {
        use windows::Win32::Foundation::{GetLastError, ERROR_IO_PENDING, WAIT_OBJECT_0};
        use windows::Win32::Storage::FileSystem::ReadFile;
        use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{ResetEvent, WaitForSingleObject};

        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            unsafe {
                let _ = ResetEvent(ev);
                let mut ov = OVERLAPPED {
                    hEvent: ev,
                    ..Default::default()
                };
                let res = ReadFile(h, Some(&mut chunk), Some(&mut read), Some(&mut ov));
                if res.is_err() {
                    let err = GetLastError();
                    if err != ERROR_IO_PENDING {
                        if !buf.is_empty() {
                            break;
                        }
                        return Err(());
                    }
                    if WaitForSingleObject(ev, timeout_ms) != WAIT_OBJECT_0 {
                        finish_cancelled_pipe_io(h, &ov, "read");
                        return Err(());
                    }
                    if GetOverlappedResult(h, &ov, &mut read, false).is_err() {
                        if !buf.is_empty() {
                            break;
                        }
                        return Err(());
                    }
                }
            }
            if read == 0 {
                break;
            }
            let slice = &chunk[..read as usize];
            if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                buf.extend_from_slice(&slice[..nl]);
                break;
            }
            buf.extend_from_slice(slice);
            if buf.len() >= max_bytes {
                return Err(());
            }
        }
        String::from_utf8(buf).map_err(|_| ())
    }

    fn exchange_with_persistent_helper(
        lane: QueryLane,
        req: &ShellHelperRequest,
        timeout_ms: u64,
        mut on_classic: impl FnMut(Vec<ShellExtEntry>),
    ) -> Option<ShellHelperResponse> {
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, INVALID_HANDLE_VALUE,
        };
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
        };
        use windows::Win32::System::Pipes::WaitNamedPipeW;

        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let req_clone = req.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("luma-shell-pipe-req".into())
            .spawn(move || {
                let pipe_w = HSTRING::from(lane.pipe());
                let mut spawned = false;
                let handle = loop {
                    if Instant::now() >= deadline {
                        return;
                    }
                    let res = unsafe {
                        CreateFileW(
                            &pipe_w,
                            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                            FILE_SHARE_NONE,
                            None,
                            OPEN_EXISTING,
                            Default::default(),
                            None,
                        )
                    };
                    match res {
                        Ok(h) if h != INVALID_HANDLE_VALUE => break h,
                        _ => {
                            let err = unsafe { GetLastError() };
                            if err == ERROR_FILE_NOT_FOUND && !spawned {
                                spawned = true;
                                spawn_persistent_shell_helper_on_demand(lane);
                                std::thread::sleep(Duration::from_millis(15));
                            } else if err == ERROR_PIPE_BUSY {
                                let rem = deadline
                                    .saturating_duration_since(Instant::now())
                                    .as_millis()
                                    .clamp(10, 100) as u32;
                                unsafe {
                                    let _ = WaitNamedPipeW(&pipe_w, rem);
                                }
                            } else {
                                std::thread::sleep(Duration::from_millis(12));
                            }
                        }
                    }
                };

                let resp = serde_json::to_string(&req_clone)
                    .ok()
                    .and_then(|mut line| {
                        line.push('\n');
                        pipe_write_all(handle, line.as_bytes()).ok()?;
                        loop {
                            let reply = pipe_read_line(handle, 8 * 1024 * 1024).ok()?;
                            let part = serde_json::from_str::<ShellHelperResponse>(reply.trim()).ok()?;
                            if !matches!(part, ShellHelperResponse::Classic { .. }) { return Some(part); }
                            tx.send(part).ok()?;
                        }
                    });
                unsafe {
                    let _ = CloseHandle(handle);
                }
                if let Some(r) = resp {
                    let _ = tx.send(r);
                }
            });

        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()? {
                ShellHelperResponse::Classic { items } => on_classic(items),
                result => return Some(result),
            }
        }
    }

    /// Queries the on-demand persistent named-pipe helper with a strict bounded timeout.
    /// Spawns `--shell-helper serve` on first use; returns `None` cleanly on pipe failure or timeout.
    pub(super) fn query_via_persistent_helper(
        lane: QueryLane,
        paths: &[String],
        extended: bool,
        timeout_ms: u64,
    ) -> Option<Vec<ShellExtEntry>> {
        query_stream(lane, paths, extended, timeout_ms, |_| {})
    }

    pub(super) fn query_stream(lane: QueryLane, paths: &[String], extended: bool, timeout_ms: u64,
        on_classic: impl FnMut(Vec<ShellExtEntry>)) -> Option<Vec<ShellExtEntry>> {
        if paths.is_empty() { return Some(vec![]); }
        match exchange_with_persistent_helper(
            lane,
            &ShellHelperRequest::Query {
                paths: paths.to_vec(), extended,
            },
            timeout_ms, on_classic,
        ) {
            Some(ShellHelperResponse::Items { items }) => Some(items),
            _ => None,
        }
    }

    /// Runs the single-instance on-demand persistent Shell helper (`--shell-helper serve`).
    /// - Each query lane owns its pipe, mutex and worker process.
    /// - Reuses a dedicated single COM STA thread so loaded COM DLLs stay warm across requests.
    /// - Automatically exits cleanly after `SHELL_HELPER_IDLE_EXIT_SECS` (75s) of idle time,
    ///   uninitializing COM and returning all memory to zero.
    pub(super) fn run_shell_helper_server(lane: QueryLane) -> i32 {
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_IO_PENDING,
            ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
        };
        use windows::Win32::Storage::FileSystem::{
            FlushFileBuffers, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
        };
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
            PIPE_TYPE_BYTE, PIPE_WAIT,
        };
        use windows::Win32::System::Threading::{
            CreateEventW, CreateMutexW, ResetEvent, WaitForSingleObject,
        };

        if lane == QueryLane::Warm { set_current_thread_below_normal(); }
        let mutex_w = HSTRING::from(lane.mutex());
        let Ok(mh) = (unsafe { CreateMutexW(None, false, &mutex_w) }) else {
            return 1;
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(mh);
            }
            return 0;
        }

        // 后台读包清单，首个右键不承担冷扫描。
        let _ = std::thread::Builder::new().name("luma-menu-manifests".into()).spawn(|| {
            set_current_thread_below_normal();
            let _ = discover_packaged_explorer_commands();
        });
        // Dedicated single COM STA worker thread so COM handlers stay warm in one apartment.
        type StaJob = (ShellHelperRequest, std::sync::mpsc::SyncSender<ShellHelperResponse>);
        let (sta_tx, sta_rx) = std::sync::mpsc::channel::<StaJob>();
        let sta_thread = std::thread::Builder::new()
            .name("luma-shell-helper-sta".into())
            .spawn(move || {
                if lane == QueryLane::Warm { set_current_thread_below_normal(); }
                let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
                while let Ok((req, reply)) = sta_rx.recv() {
                    let resp = match req {
                        ShellHelperRequest::Ping => ShellHelperResponse::Pong,
                        ShellHelperRequest::Query { paths, extended } => {
                            let items = visit_stream(&paths, None, extended, |items| {
                                let _ = reply.send(ShellHelperResponse::Classic { items });
                            }).0;
                            ShellHelperResponse::Items { items }
                        }
                        ShellHelperRequest::Warmup { paths } => {
                            if paths.is_empty() {
                                let _ = scan_catalog();
                            } else {
                                let _ = query_live_context_menu_items_multi_inproc(&paths);
                            }
                            ShellHelperResponse::Ok
                        }
                        ShellHelperRequest::Invoke { command, target } => {
                            execute_shell_ext_inproc_sync(&command, &target);
                            ShellHelperResponse::Ok
                        }
                    };
                    let _ = reply.send(resp);
                }
                if com_ok {
                    unsafe {
                        CoUninitialize();
                    }
                }
            })
            .ok();

        let pipe_w = HSTRING::from(lane.pipe());
        let idle_limit = Duration::from_secs(SHELL_HELPER_IDLE_EXIT_SECS);
        let mut last_activity = Instant::now();
        let ev = unsafe { CreateEventW(None, true, false, None) };
        if let Ok(ev_handle) = ev {
            loop {
                let elapsed = last_activity.elapsed();
                if elapsed >= idle_limit {
                    break;
                }
                let pipe = unsafe {
                    CreateNamedPipeW(
                        &pipe_w,
                        PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        8,
                        65536,
                        65536,
                        0,
                        None,
                    )
                };
                if pipe == INVALID_HANDLE_VALUE {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                unsafe {
                    let _ = ResetEvent(ev_handle);
                }
                let mut ov = OVERLAPPED {
                    hEvent: ev_handle,
                    ..Default::default()
                };
                let connected = match unsafe { ConnectNamedPipe(pipe, Some(&mut ov)) } {
                    Ok(()) => true,
                    Err(_) => {
                        let err = unsafe { GetLastError() };
                        if err == ERROR_PIPE_CONNECTED {
                            true
                        } else if err == ERROR_IO_PENDING {
                            let rem_ms = idle_limit
                                .saturating_sub(last_activity.elapsed())
                                .as_millis()
                                .clamp(100, 60_000) as u32;
                            let w = unsafe { WaitForSingleObject(ev_handle, rem_ms) };
                            if w == WAIT_OBJECT_0 {
                                let mut transferred = 0;
                                unsafe { GetOverlappedResult(pipe, &ov, &mut transferred, false).is_ok() }
                            } else {
                                finish_cancelled_pipe_io(pipe, &ov, "connect");
                                if w == WAIT_TIMEOUT && last_activity.elapsed() >= idle_limit {
                                    unsafe {
                                        let _ = CloseHandle(pipe);
                                    }
                                    break;
                                }
                                false
                            }
                        } else {
                            false
                        }
                    }
                };

                if connected {
                    if let Ok(line) = pipe_read_line_overlapped(pipe, ev_handle, 1024 * 1024, 2000) {
                        let resp = match serde_json::from_str::<ShellHelperRequest>(line.trim()) {
                            Ok(req) => {
                                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                                if sta_tx.send((req, rtx)).is_ok() {
                                    let mut result = rrx.recv_timeout(Duration::from_millis(4000));
                                    while let Ok(part @ ShellHelperResponse::Classic { .. }) = &result {
                                        if let Ok(mut line) = serde_json::to_vec(part) {
                                            line.push(b'\n');
                                            let _ = pipe_write_all_overlapped(pipe, ev_handle, &line, 2000);
                                            // 字节管道的两帧不能在一次读取中合并。
                                            unsafe { let _ = FlushFileBuffers(pipe); }
                                        }
                                        result = rrx.recv_timeout(Duration::from_millis(4000));
                                    }
                                    result.unwrap_or_else(|_| {
                                        ShellHelperResponse::Error {
                                            message: "helper STA query timeout".into(),
                                        }
                                    })
                                } else {
                                    ShellHelperResponse::Error {
                                        message: "helper STA unavailable".into(),
                                    }
                                }
                            }
                            Err(e) => ShellHelperResponse::Error {
                                message: format!("invalid request: {e}"),
                            },
                        };
                        if let Ok(mut out) = serde_json::to_string(&resp) {
                            out.push('\n');
                            let _ = pipe_write_all_overlapped(pipe, ev_handle, out.as_bytes(), 2000);
                            unsafe {
                                let _ = FlushFileBuffers(pipe);
                            }
                        }
                    }
                    last_activity = Instant::now();
                    unsafe {
                        let _ = DisconnectNamedPipe(pipe);
                    }
                }
                unsafe {
                    let _ = CloseHandle(pipe);
                }
            }
            unsafe {
                let _ = CloseHandle(ev_handle);
            }
        }

        drop(sta_tx);
        if let Some(t) = sta_thread {
            let _ = t.join();
        }
        unsafe {
            let _ = CloseHandle(mh);
        }
        0
    }

    /// Global single-flight hover prewarm worker running at `THREAD_PRIORITY_BELOW_NORMAL`.
    /// Discarded/superseded results are NEVER written into the cache.
    pub(super) fn dispatch_single_flight_hover_prewarm(task_gen: u64, path: String, is_dir: bool) {
        let current = hover_prewarm_controller().lock().is_ok_and(|mut ctrl| ctrl.try_commit_result(task_gen));
        if current { prewarm_selection(vec![path], vec![is_dir]); }
    }

    pub(super) fn warm_helper() {
        let _ = exchange_with_persistent_helper(QueryLane::Click, &ShellHelperRequest::Ping, 2500, |_| {});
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

    pub fn prefetch_live_context_menu_async(target_path: String, hwnd: isize, msg: u32, session: u64) {
        let _ = std::thread::Builder::new().name("luma-menu-probe".into()).spawn(move || {
            let dir = Path::new(&target_path).is_dir();
            let notify = (hwnd != 0).then_some((hwnd, msg, session));
            enqueue_selection(vec![target_path], vec![dir], if notify.is_some() { 2 } else { 0 }, notify, false);
        });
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
        let byte_len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        let screen_dc = unsafe { GetDC(None) };
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        if mem_dc.is_invalid() {
            unsafe {
                let _ = ReleaseDC(None, screen_dc);
            }
            return None;
        }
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
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(byte_len).ok()?;
        pixels.resize(byte_len, 0);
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


    fn expand_env_vars(raw: &str) -> String {
        use windows::core::PCWSTR;
        use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
        if !raw.contains('%') {
            return raw.to_string();
        }
        let src: Vec<u16> = raw.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buf = vec![0u16; 512];
        let n = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf)) };
        if n > 0 && (n as usize) <= buf.len() {
            String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])
        } else {
            raw.to_string()
        }
    }

    fn extract_exe_from_command(cmd: &str) -> Option<String> {
        let s = cmd.trim();
        if s.is_empty() || s.starts_with("verb:") {
            return None;
        }
        let token = if let Some(rest) = s.strip_prefix('"') {
            rest.split('"').next()?
        } else {
            s.split_whitespace().next()?
        };
        let low = token.to_ascii_lowercase();
        if low.ends_with(".exe") || low.ends_with(".dll") || low.ends_with(".ico") {
            Some(token.to_string())
        } else {
            None
        }
    }

    pub fn warm_menu_icons() {
        let _ = real_uac_shield_icon_bgra();
        let _ = real_terminal_icon_bgra();
    }
    pub fn cached_menu_icon(shield: bool) -> Option<&'static (u32, u32, Vec<u8>)> {
        (if shield { &SHIELD } else { &TERMINAL }).get().and_then(Option::as_ref)
    }

    static SHIELD: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
    pub fn real_uac_shield_icon_bgra() -> Option<&'static (u32, u32, Vec<u8>)> {
        SHIELD.get_or_init(|| {
            use windows::Win32::UI::Shell::{
                SHGetStockIconInfo, SHGSI_ICON, SHGSI_SMALLICON, SHSTOCKICONINFO, SIID_SHIELD,
            };
            use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
            let mut sii = SHSTOCKICONINFO {
                cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            if unsafe { SHGetStockIconInfo(SIID_SHIELD, SHGSI_ICON | SHGSI_SMALLICON, &mut sii) }.is_ok()
                && !sii.hIcon.0.is_null()
            {
                let res = unsafe { hicon_to_premul_bgra(sii.hIcon) };
                unsafe { let _ = DestroyIcon(sii.hIcon); }
                res
            } else {
                None
            }
        }).as_ref()
    }

    /// Loads the real installed Windows Terminal (`wt.exe`) icon (or `powershell.exe` / `cmd.exe` fallback) once from Windows.
    static TERMINAL: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
    pub fn real_terminal_icon_bgra() -> Option<&'static (u32, u32, Vec<u8>)> {
        TERMINAL.get_or_init(|| {
            let candidates = [
                r"%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe",
                r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe",
                r"%SystemRoot%\System32\cmd.exe",
            ];
            for cand in candidates {
                let expanded = expand_env_vars(cand);
                if std::path::Path::new(&expanded).exists()
                    && let Some(bgra) = unsafe { icon_spec_to_premul_bgra(&expanded) }
                {
                    return Some(bgra);
                }
            }
            None
        }).as_ref()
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

        let (raw_path, idx) = parse_icon_location_spec(spec);
        if raw_path.is_empty() {
            return None;
        }
        let path_str = expand_env_vars(&raw_path);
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
        let mut res = if cnt > 0 && !small.0.is_null() {
            unsafe { hicon_to_premul_bgra(small) }
        } else if cnt > 0 && !large.0.is_null() {
            unsafe { hicon_to_premul_bgra(large) }
        } else {
            None
        };
        if res.is_none() {
            use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
            let mut sfi = SHFILEINFOW::default();
            let ok = unsafe {
                SHGetFileInfoW(
                    PCWSTR(wide.as_ptr()),
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                    Some(&mut sfi),
                    std::mem::size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | SHGFI_SMALLICON,
                )
            };
            if ok != 0 && !sfi.hIcon.0.is_null() {
                res = unsafe { hicon_to_premul_bgra(sfi.hIcon) };
                unsafe { let _ = DestroyIcon(sfi.hIcon); }
            }
        }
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
        app: Option<(String,String)>,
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
                    let owners = packaged_owners(xml_clean, &pkg_name);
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
                            app: owners.get(&clsid).cloned(),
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

    #[allow(clippy::too_many_arguments)]
    unsafe fn collect_ecmd_subcommands(
        enum_cmds: &windows::Win32::UI::Shell::IEnumExplorerCommand,
        clsid: &str,
        item_array: &windows::Win32::UI::Shell::IShellItemArray,
        labels: &mut Vec<String>,
        indices: &mut Vec<usize>,
        depth: u32,
        out: &mut Vec<ShellExtSubItem>,
        pending: &mut bool,
        truncated: &mut usize,
        depth_limited: &mut usize,
        disabled_dropped: &mut usize,
    ) {
        use std::ffi::c_void;
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            ECF_HASSUBCOMMANDS, ECS_DISABLED, ECS_HIDDEN, IExplorerCommand,
        };
        let mut ordinal = 0usize;
        loop {
            let mut fetched = 0u32;
            let mut slot: [Option<IExplorerCommand>; 1] = [None];
            if (unsafe { enum_cmds.Next(&mut slot, Some(&mut fetched)) }).is_err() || fetched == 0 {
                break;
            }
            let Some(sub_cmd) = slot[0].take() else { break; };
            let this = ordinal;
            ordinal += 1;
            let sf = unsafe { sub_cmd.GetFlags().unwrap_or(0) };
            if sf & FLAG_SEPARATOR != 0 {
                *pending = true;
                continue;
            }
            let Ok(st) = (unsafe { sub_cmd.GetState(item_array, true) }) else { continue };
            if (st & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                *disabled_dropped += 1;
                *pending |= sf & (FLAG_BEFORE | FLAG_AFTER) != 0;
                continue;
            }
            let title = match unsafe { sub_cmd.GetTitle(item_array) } {
                Ok(p) if !p.0.is_null() => p,
                _ => match unsafe { sub_cmd.GetTitle(None) } {
                    Ok(p) if !p.0.is_null() => p,
                    _ => continue,
                },
            };
            let raw = unsafe { title.to_string().unwrap_or_default() };
            unsafe { CoTaskMemFree(Some(title.0 as *const c_void)) };
            let clean = clean_menu_label(&raw);
            if clean.is_empty() { continue; }
            labels.push(clean.clone());
            indices.push(this);
            let has_sub = (sf & ECF_HASSUBCOMMANDS.0 as u32) != 0;
            let mut descend = false;
            if has_sub {
                if depth >= MODERN_SUB_MAX_DEPTH {
                    *depth_limited += 1;
                    descend = true;
                } else if let Ok(child_enum) = unsafe { sub_cmd.EnumSubCommands() } {
                    descend = true;
                    unsafe {
                        collect_ecmd_subcommands(
                            &child_enum, clsid, item_array, labels, indices, depth + 1, out, pending,
                            truncated, depth_limited, disabled_dropped,
                        )
                    };
                }
            }
            if !descend {
                if out.len() >= MODERN_SUB_ITEM_LIMIT {
                    *truncated += 1;
                } else {
                    let label = submenu_flat_label(labels);
                    let command = encode_ecmd_sub_command(clsid, indices, &clean);
                    push_child(out, pending, sf, label, command);
                }
            }
            labels.pop();
            indices.pop();
            if descend {
                *pending = sf & FLAG_AFTER != 0;
            }
        }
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
        let started = std::time::Instant::now();
        let mut modern_truncated = 0usize;
        let mut modern_depth_limited = 0usize;
        let mut modern_disabled = 0usize;
        let mut modern_duplicates = 0usize;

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

        let mut pending = false;
        let candidate_count = candidates.len();
        for info in candidates {
            let clsid_str = info.clsid.as_str();
            let Some(cmd) = (unsafe { create_explorer_command(clsid_str, info.dll_path.as_deref()) }) else {
                continue;
            };
            let flags = unsafe { cmd.GetFlags().unwrap_or(0) };
            if flags & FLAG_SEPARATOR != 0 {
                pending = true;
                continue;
            }
            let state = match unsafe { cmd.GetState(&item_array, true) } {
                Ok(s) => s,
                Err(_) => continue,
            };
            if (state & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                pending |= flags & (FLAG_BEFORE | FLAG_AFTER) != 0;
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
            if clean.is_empty() || is_duplicate_builtin_live_label(&clean, "") {
                continue;
            }
            let norm_lbl = clean.to_ascii_lowercase();
            // 现代命令按 CLSID 身份去重，同名但不同处理程序的动作各自保留。
            let already_present = !seen_labels.insert(format!("ecmd:{clsid_str}"));
            if already_present {
                modern_duplicates += 1;
                if let Some(existing) = out.iter_mut().find(|e| {
                    e.id == format!("ecmd:{clsid_str}") && e.icon_bgra.is_none()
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
            let _ = norm_lbl;
            let icon_bgra = match unsafe { cmd.GetIcon(&item_array) }.or_else(|_| unsafe { cmd.GetIcon(None) }) {
                Ok(icon_p) if !icon_p.0.is_null() => {
                    let spec = unsafe { icon_p.to_string().unwrap_or_default() };
                    unsafe { CoTaskMemFree(Some(icon_p.0 as *const c_void)) };
                    unsafe { icon_spec_to_premul_bgra(&spec) }
                }
                _ => None,
            };
            let mut placement = registry_placement(None, flags);
            placement.before |= std::mem::take(&mut pending);
            placement.app = info.app.clone();
            let mut sub_items = Vec::new();
            let mut sub_pending = false;
            if let Ok(sub_enum) = unsafe { cmd.EnumSubCommands() } {
                let mut labels = Vec::new();
                let mut indices = Vec::new();
                unsafe {
                    collect_ecmd_subcommands(
                        &sub_enum, clsid_str, &item_array, &mut labels, &mut indices, 1,
                        &mut sub_items, &mut sub_pending, &mut modern_truncated,
                        &mut modern_depth_limited, &mut modern_disabled,
                    )
                };
            }
            let has_sub = !sub_items.is_empty() || (flags & ECF_HASSUBCOMMANDS.0 as u32) != 0;
            let display_lbl = if has_sub {
                format!("{clean} ▸")
            } else {
                clean.clone()
            };
            out.push(ShellExtEntry {
                placement,
                id: format!("ecmd:{clsid_str}"),
                label: display_lbl,
                command: format!("ecmd:{}:{clsid_str}\u{1f}{clean}", if has_sub { 1 } else { 0 }),
                scope: ShellExtScope::FileExt,
                icon_bgra,
                sub_items,
            });
        }
        tracing::debug!(
            target: "luma_files::menu",
            source = "shell-modern",
            session = last_menu_session(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            candidates = candidate_count,
            visible = out.len(),
            truncated = modern_truncated,
            depth_limited = modern_depth_limited,
            disabled_dropped = modern_disabled,
            duplicate_dropped = modern_duplicates,
            cached = false,
            "modern menu layout"
        );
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
        let (mut pending, mut visible) = (false, false);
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
                pending = true;
                continue;
            }
            let Ok(state) = (unsafe { sub.GetState(item_array, true) }) else { continue };
            if (state & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 {
                pending |= flags & (FLAG_BEFORE | FLAG_AFTER) != 0;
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
            if title.trim().is_empty() { continue; }
            if visible && (pending || flags & FLAG_BEFORE != 0) {
                let _ = unsafe { AppendMenuW(parent_menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            pending = flags & FLAG_AFTER != 0;
            visible = true;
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

    fn invoke_packaged_explorer_command(target_path: &str, want_sub: bool, clsid_str: &str, title: &str) {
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
                && cmd.GetState(&item_array, true).is_ok_and(|s| {
                    use windows::Win32::UI::Shell::{ECS_HIDDEN, ECS_DISABLED};
                    s & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32) == 0
                })
                && let Ok(name) = cmd.GetTitle(&item_array).or_else(|_| cmd.GetTitle(None))
                && !name.0.is_null()
                && {
                    let label = name.to_string().unwrap_or_default();
                    windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
                    clean_menu_label(&label) == title
                }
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
                } else if !want_sub {
                    let _ = cmd.Invoke(&item_array, None);
                }
            }
            if com_ok {
                CoUninitialize();
            }
        }
    }

    fn command_with_verb(ctx: &windows::Win32::UI::Shell::IContextMenu, id: u32, mut command: String) -> String {
        use windows::Win32::UI::Shell::GCS_VERBW;
        if !(1..=0x7fff).contains(&id) { return command; }
        let mut verb = [0u16; 512];
        let result = unsafe { ctx.GetCommandString((id - 1) as usize, GCS_VERBW, None,
            windows::core::PSTR(verb.as_mut_ptr().cast()), verb.len() as u32) };
        if result.is_ok()
            && let Some(n) = verb.iter().position(|v| *v == 0)
            && n > 0 && n < verb.len() - 1
            && let Ok(text) = String::from_utf16(&verb[..n])
            && !text.chars().any(char::is_control)
        {
            command.push('\u{1f}');
            command.push_str(&text);
        }
        command
    }

    fn photo_selection(paths: &[String]) -> bool {
        !paths.is_empty() && paths.iter().all(|p| {
            let path = std::path::Path::new(p);
            path.extension().and_then(|s| s.to_str()).is_some_and(|s| matches!(
                s.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "bmp" | "gif" | "tif" | "tiff" |
                "webp" | "heic" | "heif" | "avif" | "wdp" | "jxr"
            )) && path.is_file()
        })
    }

    // 将整组选中的图片交给 Windows 图片打印向导。
    fn show_photo_printer(data: &windows::Win32::System::Com::IDataObject) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINTL;
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, IDropTarget};
        use windows::Win32::System::SystemServices::MK_LBUTTON;
        const WIZARD: windows::core::GUID = windows::core::GUID::from_u128(0x60fd46de_f830_4894_a628_6fa81bc0190d);
        unsafe {
            let wizard: IDropTarget = CoCreateInstance(&WIZARD, None, CLSCTX_INPROC_SERVER)?;
            let mut effect = DROPEFFECT_LINK | DROPEFFECT_MOVE | DROPEFFECT_COPY;
            wizard.DragEnter(data, MK_LBUTTON, POINTL::default(), &mut effect)?;
            wizard.Drop(data, MK_LBUTTON, POINTL::default(), &mut effect)?;
            wait_for_photo_window()
        }
    }

    // 为异步创建的向导保留助手进程和 STA 消息循环。
    fn wait_for_photo_window() -> windows::core::Result<()> {
        use windows::Win32::Foundation::{HWND, LPARAM, ERROR_TIMEOUT};
        use windows::Win32::UI::WindowsAndMessaging::*;
        use std::time::{Instant, Duration};
        unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == std::process::id() && IsWindowVisible(hwnd).as_bool() {
                    *(param.0 as *mut bool) = true;
                }
            }
            true.into()
        }
        let start = Instant::now();
        let mut seen = false;
        let mut last = start;
        loop {
            let mut visible = false;
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT { return Ok(()); }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                EnumWindows(Some(visit), LPARAM(&mut visible as *mut bool as isize))?;
            }
            if visible {
                seen = true;
                last = Instant::now();
            } else if seen && last.elapsed() >= Duration::from_millis(400) {
                return Ok(());
            } else if !seen && start.elapsed() >= Duration::from_secs(12) {
                return Err(windows::core::Error::from_hresult(ERROR_TIMEOUT.to_hresult()));
            }
            unsafe { let _ = MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT); }
        }
    }

    // 同一份实时 Shell 菜单上检查唯一标题、规范动词、层次和命令状态后再调用。
    fn invoke_verified_menu(
        ctx: &windows::Win32::UI::Shell::IContextMenu,
        menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        command: &str,
        photos: impl FnOnce() -> Option<windows::core::Result<()>>,
    ) -> i32 {
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::Win32::UI::Shell::CMINVOKECOMMANDINFO;
        use windows::Win32::Foundation::POINT;
        use windows::core::PCSTR;
        let base = command.split('\u{1f}').next().unwrap_or_default();
        let mut sub_path: Vec<&str> = Vec::new();
        let (parent, wants_popup) = if let Some(parent) = base.strip_prefix("icom:0:") {
            (parent, false)
        } else if let Some(parent) = base.strip_prefix("icom:1:") {
            (parent, true)
        } else if let Some(rest) = base.strip_prefix("icom_sub:") {
            let mut parts = rest.split('\t');
            let Some(parent) = parts.next().filter(|s| !s.is_empty()) else { return 2; };
            sub_path.extend(parts.filter(|s| !s.is_empty()));
            if sub_path.is_empty() { return 2; }
            (parent, true)
        } else { return 2; };
        let find = |menu: HMENU, name: &str, branch: bool| -> Option<(u32, u32, HMENU)> {
            let mut found = None;
            for pos in 0..unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32 {
                let (info, label) = unsafe { read_menu_item(menu, pos, false) }?;
                // 7-Zip 同一层有同名的普通命令和带格式选择的子菜单。
                if label != name || branch == info.hSubMenu.0.is_null() { continue; }
                if found.is_some() || info.fState.0 & MFS_DISABLED.0 != 0 || info.fType.0 & MFT_SEPARATOR.0 != 0 {
                    return None;
                }
                found = Some((pos, info.wID, info.hSubMenu));
            }
            found
        };
        let Some((mut pos, mut id, mut popup)) = find(menu, parent, wants_popup) else { return 2; };
        if wants_popup == popup.0.is_null() { return 2; }
        unsafe {
            let owner = GetForegroundWindow();
            if wants_popup {
                init_context_submenu(ctx, popup, pos);
                if !sub_path.is_empty() {
                    for (depth_index, child) in sub_path.iter().enumerate() {
                        let Some((child_pos, child_id, nested)) = find(popup, child, depth_index + 1 < sub_path.len()) else { return 2; };
                        if depth_index + 1 == sub_path.len() {
                            if !nested.0.is_null() { return 2; }
                            id = child_id;
                        } else {
                            if nested.0.is_null() { return 2; }
                            pos = child_pos;
                            popup = nested;
                            init_context_submenu(ctx, popup, pos);
                        }
                    }
                } else {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let popup_owner = create_same_thread_popup_owner();
                    if popup_owner.0.is_null() { return 2; }
                    let _ = SetForegroundWindow(popup_owner);
                    id = TrackPopupMenuEx(popup, (TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD).0,
                        pt.x, pt.y, popup_owner, None).0 as u32;
                    let _ = DestroyWindow(popup_owner);
                }
            }
            if !(1..=0x7fff).contains(&id) { return 2; }
            if !sub_path.is_empty() || !wants_popup {
                if !command_with_verb(ctx, id, base.to_owned()).eq_ignore_ascii_case(command) { return 2; }
            }
            if super::print_command(command) && let Some(result) = photos() {
                return result.map_or_else(|err| err.code().0, |_| 0);
            }
            let invoke = CMINVOKECOMMANDINFO {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                fMask: if super::print_command(command) { windows::Win32::UI::Shell::SEE_MASK_NOASYNC } else { 0 },
                hwnd: owner,
                lpVerb: PCSTR((id - 1) as usize as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            ctx.InvokeCommand(&invoke).map_or_else(|err| err.code().0, |_| 0)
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

    // 沿索引路径逐层重新核对可用状态与标题，再调用叶子现代命令。
    unsafe fn resolve_ecmd_sub_path(
        enum_cmds: &windows::Win32::UI::Shell::IEnumExplorerCommand,
        item_array: &windows::Win32::UI::Shell::IShellItemArray,
        path: &[usize],
        title: &str,
    ) -> Option<windows::Win32::UI::Shell::IExplorerCommand> {
        use std::ffi::c_void;
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{IExplorerCommand, ECF_ISSEPARATOR, ECS_DISABLED, ECS_HIDDEN};
        let Some((&want, rest)) = path.split_first() else { return None };
        let mut ordinal = 0usize;
        loop {
            let mut fetched = 0u32;
            let mut one: [Option<IExplorerCommand>; 1] = [None];
            if unsafe { enum_cmds.Next(&mut one, Some(&mut fetched)) }.is_err() || fetched == 0 {
                return None;
            }
            let Some(sub_cmd) = one[0].take() else { return None };
            let this = ordinal;
            ordinal += 1;
            if this != want { continue; }
            let sf = unsafe { sub_cmd.GetFlags().unwrap_or(0) };
            if (sf & ECF_ISSEPARATOR.0 as u32) != 0 { return None; }
            let st = unsafe { sub_cmd.GetState(item_array, true) }.ok()?;
            if (st & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32)) != 0 { return None; }
            let tp = unsafe { sub_cmd.GetTitle(item_array) }
                .or_else(|_| unsafe { sub_cmd.GetTitle(None) })
                .ok()?;
            if tp.0.is_null() { return None; }
            let raw = unsafe { tp.to_string().unwrap_or_default() };
            unsafe { CoTaskMemFree(Some(tp.0 as *const c_void)) };
            let clean = clean_menu_label(&raw);
            if clean.is_empty() { return None; }
            if rest.is_empty() {
                return (clean == title).then_some(sub_cmd);
            }
            let child_enum = unsafe { sub_cmd.EnumSubCommands() }.ok()?;
            return unsafe { resolve_ecmd_sub_path(&child_enum, item_array, rest, title) };
        }
    }

    fn invoke_packaged_sub_path(target_path: &str, clsid_str: &str, path: &[usize], title: &str) -> i32 {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{
            IShellItem, IShellItemArray, SHCreateItemFromParsingName,
            SHCreateShellItemArrayFromShellItem, ECS_DISABLED, ECS_HIDDEN,
        };
        let wide: Vec<u16> = target_path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut code = 2;
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            if let Ok(shell_item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                && let Ok(item_array) = SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&shell_item)
                && let Some(cmd) = create_explorer_command(clsid_str, None)
                && cmd.GetState(&item_array, true).is_ok_and(|s| s & (ECS_HIDDEN.0 as u32 | ECS_DISABLED.0 as u32) == 0)
                && let Ok(sub_enum) = cmd.EnumSubCommands()
                && let Some(leaf) = resolve_ecmd_sub_path(&sub_enum, &item_array, path, title)
            {
                code = leaf.Invoke(&item_array, None).map_or_else(|err| err.code().0, |_| 0);
            }
            if com_ok {
                CoUninitialize();
            }
        }
        code
    }

    fn is_isolated_com_command(command_template: &str) -> bool {
        command_template.starts_with("ecmd_sub:")
            || command_template.starts_with("icom_sub:")
            || command_template.starts_with("ecmd:")
            || command_template.starts_with("icom:")
            || command_template.starts_with("shellex:")
    }

    pub fn execute_shell_ext(command_template: &str, target_path: &str) {
        if is_isolated_com_command(command_template) {
            use std::os::windows::process::CommandExt;
            use std::process::{Command, Stdio};
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            if let Ok(exe) = std::env::current_exe()
                && Command::new(exe)
                    .args(["--shell-helper", "invoke", command_template, target_path])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .is_ok()
            {
                return;
            }
        }
        execute_shell_ext_inproc(command_template, target_path, false);
    }

    pub(crate) fn execute_shell_ext_inproc_sync(command_template: &str, target_path: &str) {
        execute_shell_ext_inproc(command_template, target_path, true);
    }

    fn execute_shell_ext_inproc(command_template: &str, target_path: &str, sync: bool) {
        let run_or_spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            if sync {
                f();
            } else {
                let _ = std::thread::Builder::new().name(name.into()).spawn(f);
            }
        };
        if let Some((clsid, path, label)) = parse_ecmd_sub_command(command_template) {
            let (target, title) = (target_path.to_owned(), label);
            run_or_spawn("luma-ecmd-sub-invoke", Box::new(move || {
                let code = invoke_packaged_sub_path(&target, &clsid, &path, &title);
                tracing::debug!(target: "luma_files::menu", source = "shell-modern", code, session = last_menu_session(), "modern sub invoke");
            }));
            return;
        }
        if command_template.starts_with("icom_sub:") || command_template.starts_with("icom:") {
            let cmd = command_template.to_owned();
            let target = target_path.to_owned();
            run_or_spawn("luma-icom-invoke", Box::new(move || { visit_selection(&[target], Some(&cmd), false); }));
            return;
        }
        if let Some(rest) = command_template.strip_prefix("ecmd:") {
            let mut parts = rest.splitn(2, ':');
            let want_sub = parts.next() == Some("1");
            let Some((clsid, label)) = parts.next().and_then(|v| v.split_once('\u{1f}')) else { return; };
            let (target, clsid, title) = (target_path.to_owned(), clsid.to_owned(), label.to_owned());
            run_or_spawn("luma-ecmd-invoke", Box::new(move || invoke_packaged_explorer_command(&target, want_sub, &clsid, &title)));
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
            run_or_spawn("luma-shellex-ctx", Box::new(move || open_native_icom_menu_at_cursor(&target_owned)));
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

    // 调用文件类型的标准 printto 动词，把目标打印机作为参数交给已注册处理程序。
    pub fn execute_printto(file: &Path, printer: &str, request: u64, index: usize) -> i32 {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{
            SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
        };
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
        let started = std::time::Instant::now();
        let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let file_w = HSTRING::from(file.to_string_lossy().as_ref());
        let printer_clean = printer.trim().replace('"', "");
        let param_w = HSTRING::from(format!("\"{printer_clean}\""));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
            lpVerb: windows::core::w!("printto"),
            lpFile: PCWSTR(file_w.as_ptr()),
            lpParameters: PCWSTR(param_w.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        tracing::debug!(target: "luma_files::menu", request, index, "printto dispatch");
        let code = unsafe { ShellExecuteExW(&mut info) }.map_or_else(|err| err.code().0, |_| 0);
        tracing::debug!(target: "luma_files::menu", request, index, code, "printto returned");
        if com_ok {
            unsafe { CoUninitialize() };
        }
        tracing::info!(
            target: "luma_files::menu",
            request,
            index,
            category = "printto",
            count = 1,
            ok = code == 0,
            code,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "printto invoke"
        );
        code
    }
}

#[cfg(not(windows))]
mod win_reg {
    pub fn real_uac_shield_icon_bgra() -> Option<&'static (u32, u32, Vec<u8>)> { None }
    pub fn real_terminal_icon_bgra() -> Option<&'static (u32, u32, Vec<u8>)> { None }
    use super::*;
    pub fn scan_catalog() -> ShellExtCatalog {
        ShellExtCatalog::default()
    }
    pub fn execute_shell_ext(_command_template: &str, _target_path: &str) {}
    pub(crate) fn execute_shell_ext_inproc_sync(_command_template: &str, _target_path: &str) {}
    pub(crate) fn query_live_context_menu_items_inproc(_target_path: &str) -> Vec<ShellExtEntry> { Vec::new() }
    pub fn execute_send_to(_send_to_target: &Path, _selected_path: &Path) {}
    pub fn execute_printto(_file: &Path, _printer: &str, _request: u64, _index: usize) -> i32 { -1 }
    pub fn scan_verbs_for_extension(_ext_no_dot: &str) -> Vec<ShellExtEntry> { Vec::new() }
    pub fn query_live_context_menu_items(_target_path: &str) -> Vec<ShellExtEntry> { Vec::new() }
    pub(super) fn notify_ctx_waiters(_waiters: &[(isize, u32, u64)]) {}
    pub fn prefetch_live_context_menu_async(_target_path: String, _notify_hwnd_raw: isize, _notify_msg: u32, _session_id: u64) {}
    pub(super) fn run_shell_helper_server(_lane: QueryLane) -> i32 { 0 }
}

#[cfg(windows)]
pub use win_reg::{cached_menu_icon, warm_menu_icons};
#[allow(unused_imports)]
pub use win_reg::{execute_printto, execute_send_to, execute_shell_ext, prefetch_live_context_menu_async, query_live_context_menu_items, scan_catalog, scan_verbs_for_extension};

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
        assert_eq!(builtin_anchor("CopyPath", "复制文件路径"), Some("copy_path"));
        assert!(is_duplicate_builtin_live_label("复制文件路径", "copypath"));
        assert!(is_duplicate_builtin_live_label("复制文件路径", "copyaspath"));
        assert!(!is_duplicate_builtin_live_label("复制文件路径", "custom.tool.path"));
        assert_eq!(builtin_anchor("pintohome", "固定到快速访问"), Some("pin_quick"));
        assert_eq!(builtin_anchor("", "Unpin from Quick access"), Some("pin_quick"));
        assert_eq!(builtin_anchor("vendor.pin", "固定到快速访问"), None);
        assert!(is_duplicate_builtin_live_label("固定到快速访问", ""));
        assert!(!is_duplicate_builtin_live_label("固定到快速访问", "vendor.pin"));
        assert!(is_builtin_or_noisy_verb("CopyPath"));
        assert!(is_builtin_or_noisy_verb("CopyAsPath"));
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
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

    pub(super) static LIVE_CTX_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn stale_epoch_store_never_pollutes_newer_epoch() {
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let old_epoch = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        invalidate_live_context_menu_cache();
        let entry = ShellExtEntry {
            placement: MenuPlacement::default(),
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
    fn exact_menu_never_rebinds_unverified_commands_or_partial_selections() {
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let ep = current_live_ctx_epoch();
        let a = String::from(r"C:\test\One.txt");
        let b = String::from(r"C:\test\Two.txt");
        let paths = [a.clone(), b.clone()];
        let row = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "icom:check".into(), label: "Check".into(), command: "icom:0:Check".into(),
            scope: ShellExtScope::FileExt, icon_bgra: None, sub_items: vec![],
        };
        assert!(store_live_ctx_cache_for_selection_at_epoch(&paths[..1], &[false], ep, &[row.clone()]));
        assert!(immediate_menu(&paths[..1], &[false]).1);
        assert!(immediate_menu(&paths[1..], &[false]).0.is_none());
        assert!(immediate_menu(&[a.to_lowercase()], &[false]).0.is_none());
        assert!(immediate_menu(&paths[..1], &[true]).0.is_none());
        assert!(selection_key(&paths, &[false], ep).is_none());
        assert!(selection_key(&[a.clone(), a.clone()], &[false; 2], ep).is_none());
        assert!(selection_key(&[a.clone(), r"D:\other\Two.txt".into()], &[false; 2], ep).is_none());
        assert!(store_live_ctx_cache_for_selection_at_epoch(&paths, &[false; 2], ep, &[row]));
        assert!(immediate_menu(&paths, &[false; 2]).1);
        assert!(immediate_menu(&[b, a], &[false; 2]).0.is_none());
        invalidate_live_context_menu_cache();
        assert!(immediate_menu(&paths, &[false; 2]).0.is_none());
    }

    #[test]
    fn menu_scheduler_separates_warm_and_click_backlogs() {
        use QueryLane::{Click, Warm};
        assert_ne!(Click.pipe(), Warm.pipe());
        assert_ne!(Click.mutex(), Warm.mutex());
        let mut q = CtxScheduler {
            epoch: 9, active_workers: [false; 2], queue: Default::default(), waiters: Default::default(),
        };
        let job = |key: &str, priority| SelectionJob {
            queued: std::time::Instant::now(), key: key.into(), epoch: 9, priority,
            paths: vec![key.into()], dirs: vec![false], modifiers: 0,
        };
        assert!(q.queue_selection(job("slow", 0), None));
        assert!(q.claim_lane(Warm));
        let slow = q.take_next(Warm).unwrap();
        assert!(q.queue_selection(job("slow", 2), Some((1, 2, 3))));
        assert!(q.claim_lane(Click));
        assert_eq!(q.take_next(Click).unwrap().key, "slow");
        assert!(q.take_next(Click).is_none());
        assert!(q.waiters[&slow.wait_key()].is_empty());
        assert!(q.queue_selection(job("next", 1), None));
        assert!(q.queue_selection(job("click", 2), Some((4, 5, 6))));
        assert!(q.claim_lane(Click));
        assert!(!q.claim_lane(Click));
        assert_eq!(q.take_next(Click).unwrap().key, "click");
        assert!(q.take_next(Click).is_none());
        assert!(q.queue_selection(job("fail", 2), Some((7, 8, 9))));
        assert!(q.claim_lane(Click));
        assert_eq!(q.cancel_lane(Click), vec![(7, 8, 9)]);
        assert_eq!(q.waiters[&slow.key], vec![(1, 2, 3)]);
        assert_eq!(q.take_next(Warm).unwrap().key, "next");
        assert!(q.take_next(Warm).is_none());
        assert_eq!(q.active_workers, [false; 2]);
    }

    #[test]
    fn menu_stream_stages_do_not_claim_exact_hits() {
        let sample=std::env::var("LUMA_MENU_SAMPLE_REPLY").ok();
        let items=if let Some(file)=sample {
            let resp:ShellHelperResponse=serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            let ShellHelperResponse::Items{items}=resp else { panic!("incomplete response") };
            items
        } else {
            vec![ShellExtEntry {placement:MenuPlacement::default(), id:"icom:demo".into(),label:"Demo".into(),
                command:"icom:0:Demo\u{1f}demo".into(),scope:ShellExtScope::FileExt,icon_bgra:None,sub_items:vec![]}]
        };
        let epoch=current_live_ctx_epoch();
        let paths=vec![r"F:\fixtures\overview.png".to_owned()];
        let key=selection_key(&paths,&[false],epoch).unwrap();
        let mut cache=live_ctx_cache().lock().unwrap();
        insert_cache_bounded(&mut cache,format!("stage:{key}"),items.clone(),std::time::Instant::now());
        drop(cache);
        let (partial,exact)=menu_snapshot(&paths,&[false],false,false);
        assert!(!exact && partial.is_some());
        assert!(menu_snapshot(&paths,&[false],false,true).0.is_none());
        assert!(store_live_ctx_cache_for_selection_at_epoch(&paths,&[false],epoch,&items));
        let other=[r"F:\fixtures\neighbor.png".to_string()];
        let start=std::time::Instant::now();
        let (template,hit)=menu_snapshot(&other,&[false],true,false);
        let elapsed=start.elapsed().as_micros();
        assert!(!hit);
        let rows=template.unwrap();
        let t=std::time::Instant::now();
        let (exact,hit)=menu_snapshot(&paths,&[false],true,false);
        let exact_us=t.elapsed().as_micros();
        assert!(hit);
        assert_eq!(exact.unwrap().len(),items.len());
        eprintln!("snapshot exact_us={exact_us} template_us={elapsed} total={} reusable={} print_in_template={}",items.len(),rows.len(),rows.iter().any(|r|print_command(&r.command)));
        invalidate_live_context_menu_cache();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires both helper processes on the isolated menu guest"]
    fn guest_menu_click_bypasses_blocked_warm_pipe() {
        assert_eq!(std::env::var("LUMA_MENU_LAB").as_deref(), Ok("lane77"));
        let sample = std::env::var("LUMA_MENU_SAMPLE").unwrap();
        let warm = vec![format!(r"{sample}\a_shift.e2bshift")];
        let click = vec![format!(r"{sample}\b25.e2bp25")];
        let hold = std::fs::OpenOptions::new().read(true).write(true)
            .open(QueryLane::Warm.pipe()).unwrap();
        enqueue_selection(warm.clone(), vec![false], 0, None, false);
        let start = std::time::Instant::now();
        let scheduler = || ctx_scheduler().lock().unwrap();
        while start.elapsed().as_millis() < 500 && !scheduler().queue.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(scheduler().active_workers[QueryLane::Warm as usize]);
        enqueue_selection(click.clone(), vec![false], 2, None, false);
        while start.elapsed().as_millis() < 1500 {
            if let Some(items) = cached_selection_for(&click, &[false], false, 0).0 {
                assert!(items.len() >= 25);
                assert!(cached_selection_for(&warm, &[false], false, 0).0.is_none());
                eprintln!("click_ms={} items={} warm_pending=true", start.elapsed().as_millis(), items.len());
                drop(hold);
                while start.elapsed().as_millis() < 3000 {
                    if cached_selection_for(&warm, &[false], false, 0).0.is_some() { return; }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                panic!("warm lane did not recover");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("click stalled behind warm request");
    }

    #[test]
    fn menu_scheduler_merges_waiters_prioritizes_click_and_drops_old_hover() {
        let mut queue = CtxScheduler {
            epoch: 9, active_workers: [false; 2], queue: Default::default(), waiters: Default::default(),
        };
        let job = |key: &str, priority| SelectionJob {
            queued: std::time::Instant::now(), key: key.into(), epoch: 9, priority, paths: vec![key.into()], dirs: vec![false],
            modifiers: 0,
        };
        assert!(queue.queue_selection(job("sample", 0), None));
        assert!(queue.queue_selection(job("click", 0), None));
        assert!(queue.queue_selection(job("click", 2), Some((5, 1, 2))));
        assert!(queue.queue_selection(job("hover", 1), None));
        assert!(queue.queue_selection(job("new", 1), None));
        assert!(queue.queue_selection(job("new", 1), None));
        assert_eq!(queue.queue.len(), 3);
        assert_eq!(queue.queue.pop_front().unwrap().key, "click");
        assert_eq!(queue.queue[0].key, "new");
        assert!(!queue.waiters.contains_key("hover"));
        assert!(queue.queue_selection(job("click", 2), Some((5, 1, 3))));
        assert_eq!(queue.waiters["click"], vec![(5, 1, 3)]);
        assert_eq!(queue.queue.len(), 2);
    }

    #[test]
    fn menu_static_identity_and_handler_placeholders() {
        let row = |id: &str, command: &str| ShellExtEntry {
            placement: MenuPlacement::default(),
            id: id.into(), label: "Scan".into(), command: command.into(),
            scope: ShellExtScope::File, icon_bgra: None, sub_items: vec![],
        };
        let mut items = vec![row("ext:file:a", "run-a"), row("ext:file:b", "run-b"), row("handler", "shellex:abc")];
        apply_options(&Default::default(), "file", &mut items);
        assert_eq!(items.len(), 2);
        assert!(!same_action(&items[0], &items[1]));
        assert!(items.iter().all(|entry| entry.command.starts_with("registry:")));
        assert!(same_action(&items[0], &row("icom:scan", "icom:0:Scan\u{1f}scan")));
        assert_eq!(clean_menu_label("&Scan\tAlt+S"), "Scan");
    }

    #[test]
    fn menu_hot_path_1000_hits_and_switches() {
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let epoch = current_live_ctx_epoch();
        let items: Vec<_> = (0..12).map(|n| ShellExtEntry {
            placement: MenuPlacement::default(),
            id: format!("icom:app{n}"), label: format!("App{n} ▸"),
            command: format!("icom:1:App{n}"), scope: ShellExtScope::FileExt,
            icon_bgra: Some((16, 16, vec![4; 1024])),
            sub_items: vec![ShellExtSubItem { separator_before: false, label: "Open".into(), command: format!("icom_sub:App{n}\tOpen\u{1f}open") }],
        }).collect();
        let dirs = [true];
        let origin = [String::from(r"C:\test\one")];
        let other = [String::from(r"C:\test\two")];
        assert!(store_live_ctx_cache_for_selection_at_epoch(&origin, &dirs, epoch, &items));
        let mut cfg = crate::config::ContextMenuConfig::default();
        cfg.disabled_shell_ext_ids.push("ext:dir:app3".into());
        let mut times = Vec::with_capacity(1000);
        for i in 0..1000 {
            let paths = if i % 2 == 0 { &origin } else { &other };
            let start = std::time::Instant::now();
            let (hit, exact) = immediate_menu(paths, &dirs);
            assert_eq!(exact, i % 2 == 0);
            let mut hit = hit.unwrap();
            apply_options(&cfg, menu_scope(paths, &dirs), &mut hit);
            times.push(start.elapsed().as_nanos());
            assert_eq!(hit.len(), 11);
            assert!(hit.iter().all(|e| e.id != "icom:app3"));
        }
        times.sort_unstable();
        println!("MENU_HITS={} exact=500 bucket=500 mean_ns={} p95_ns={} max_ns={}",
            times.len(), times.iter().sum::<u128>()/1000, times[949], times[999]);
        assert_eq!(immediate_menu(&other, &dirs).0.unwrap().len(), 12);
        assert!(get_cached_live_context_menu_items_for_selection(&other, &dirs).is_none());
        invalidate_live_context_menu_cache();
        assert!(get_cached_live_context_menu_items_for_selection(&origin, &dirs).is_none());
    }

    #[test]
    fn menu_cache_does_not_substitute_plain_results_for_shift() {
        assert!(!extended_verbs(0));
        assert!(!extended_verbs(1));
        assert!(extended_verbs(3));
        let _guard = LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let ep = current_live_ctx_epoch();
        let a = [r"C:\lab\sample_one.testmenu".to_string()];
        let b = [r"C:\lab\sample_two.testmenu".to_string()];
        let row = |name: &str| ShellExtEntry {
            label: name.into(), command: format!("icom:0:1\u{1f}{name}"),
            placement: MenuPlacement::default(), id: format!("icom:{name}"),
            scope: ShellExtScope::FileExt, icon_bgra: None, sub_items: Vec::new(),
        };
        assert!(store_live_ctx_cache_with_modifiers(&a, &[false], ep, &[row("Normal")], 0));
        assert!(cached_selection_for(&b, &[false], true, 0).0.is_some());
        assert!(cached_selection_for(&a, &[false], true, 3).0.is_none());
        assert!(store_live_ctx_cache_with_modifiers(&a, &[false], ep, &[row("Extended")], 3));
        assert_eq!(cached_selection_for(&a, &[false], false, 3).0.unwrap()[0].label, "Extended");
        assert_eq!(cached_selection_for(&a, &[false], false, 0).0.unwrap()[0].label, "Normal");
        assert_eq!(cached_selection_for(&b, &[false], true, 0).0.unwrap()[0].label, "Normal");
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
            placement: MenuPlacement::default(),
            id: "ecmd:huorong".into(),
            label: "火绒安全软件 ▸".into(),
            command: "ecmd:1:{1234}\u{1f}火绒安全软件".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: vec![ShellExtSubItem {
                separator_before: false,
                label: "使用火绒查杀".into(),
                command: "ecmd_sub:{1234}:0\u{1f}使用火绒查杀".into(),
            }],
        };
        assert!(store_live_ctx_cache_for_epoch(r"C:\temp\file_one.txt", ep, &[entry.clone()]));
        let hit = get_cached_live_context_menu_items(r"D:\other\file_two.txt").expect("same .txt bucket hits");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].sub_items.len(), 1);
        assert_eq!(hit[0].sub_items[0].label, "使用火绒查杀");

        // Regression test: 7-Zip dynamic submenu `"probe.7z"` must materialize to `"alpha-review.7z"`
        let z7 = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "icom:7-zip".into(),
            label: "7-Zip ▸".into(),
            command: "icom:1:7-Zip".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: vec![ShellExtSubItem {
                separator_before: false,
                label: "添加到 \"probe.7z\"".into(),
                command: "icom_sub:7-Zip\t添加到 \"probe.7z\"\u{1f}zip".into(),
            }],
        };
        assert!(store_live_ctx_cache_for_epoch(r"C:\temp\probe.txt", ep, &[z7]));
        let hit2 = get_cached_live_context_menu_items(r"F:\work\alpha-review.txt").expect("bucket hit");
        assert_eq!(hit2[0].sub_items[0].label, "添加到 \"alpha-review.7z\"");
        assert_eq!(hit2[0].sub_items[0].command, "icom_sub:7-Zip\t添加到 \"alpha-review.7z\"\u{1f}zip");
    }
}

/// CLI entry point for `--shell-helper` out-of-process COM isolation.
/// Returns `Some(exit_code)` if this process was launched as a shell helper.
pub fn try_run_shell_helper_cli() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--shell-helper") {
        return None;
    }
    match args.next().as_deref() {
        Some("serve") => Some(win_reg::run_shell_helper_server(QueryLane::Click)),
        Some("serve-warm") => Some(win_reg::run_shell_helper_server(QueryLane::Warm)),
        #[cfg(windows)]
        Some("selection") => {
            let mut extended = false;
            let mut command = args.next();
            if command.as_deref() == Some("--extended") {
                extended = true;
                command = args.next();
            }
            let Some(command) = command else { return Some(2); };
            let paths = args.collect::<Vec<_>>();
            if !same_parent(&paths) { return Some(2); }
            Some(win_reg::visit_selection(&paths, Some(&command), extended).1)
        }
        Some("query") => {
            let target = args.next().unwrap_or_default();
            let entries = win_reg::query_live_context_menu_items_inproc(&target);
            let _ = serde_json::to_writer(std::io::stdout().lock(), &entries);
            Some(0)
        }
        Some("invoke") => {
            let cmd = args.next().unwrap_or_default();
            let target = args.next().unwrap_or_default();
            win_reg::execute_shell_ext_inproc_sync(&cmd, &target);
            Some(0)
        }
        Some("warmup") => {
            // Touch registry catalog & COM subsystem in helper process so subsequent queries are warm.
            let _ = win_reg::scan_catalog();
            Some(0)
        }
        _ => Some(2),
    }
}

#[cfg(test)]
mod r251_shell_helper_tests {
    use super::*;

    #[test]
    fn d17_category_bucket_keys_and_process_lifetime_ttl() {
        let _guard = super::tests::LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(LIVE_CTX_TTL_OK_SECS >= u64::MAX / 2);
        // Process-lifetime TTL: MUST NOT expire at 60s, 61s, or 24h!
        assert!(is_live_ctx_entry_fresh(0, false));
        assert!(is_live_ctx_entry_fresh(60, false));
        assert!(is_live_ctx_entry_fresh(61, false));
        assert!(is_live_ctx_entry_fresh(86_400, false));
        // Empty fallback entries still expire quickly so transient misses recover.
        assert!(is_live_ctx_entry_fresh(2, true));
        assert!(!is_live_ctx_entry_fresh(3, true));

        assert_eq!(
            type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::Directory, 7),
            "g7:bucket:dir"
        );
        assert_eq!(
            type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::Background, 7),
            "g7:bucket:bg"
        );
        assert_eq!(
            type_bucket_key_for_category_at_epoch(&ShellExtCacheCategory::FileExt(".RS".into()), 7),
            "g7:bucket:ext:.rs"
        );

        // Process-lifetime entry invalidates cleanly ONLY on bump_epoch().
        let ep1 = bump_epoch();
        let entry = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "ext:process-life".into(),
            label: "7-Zip".into(),
            command: "icom:1:7-Zip".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: Vec::new(),
        };
        let p = vec![r"C:\work\persist_test.rs".to_string()];
        assert!(store_live_ctx_cache_for_selection_at_epoch(&p, &[false], ep1, &[entry]));
        assert!(get_cached_live_context_menu_items_for_selection(&p, &[false]).is_some());
        let ep2 = bump_epoch();
        assert_ne!(ep1, ep2);
        assert!(get_cached_live_context_menu_items_for_selection(&p, &[false]).is_none());
    }

    #[test]
    fn r265_multi_select_vs_single_select_key_separation() {
        let _guard = super::tests::LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ep = bump_epoch();
        let single_rs = vec![r"C:\src\main.rs".to_string()];
        let multi_rs = vec![r"C:\src\main.rs".to_string(), r"C:\src\lib.rs".to_string()];
        let multi_dirs = vec![r"C:\src\a".to_string(), r"C:\src\b".to_string()];
        let multi_mixed = vec![r"C:\src\main.rs".to_string(), r"C:\src\README.md".to_string()];
        let multi_dir_file = vec![r"C:\src\a".to_string(), r"C:\src\main.rs".to_string()];

        assert_eq!(
            multi_select_bucket_key_at_epoch(&single_rs, &[false], ep),
            format!("g{ep}:bucket:ext:.rs")
        );
        assert_eq!(
            multi_select_bucket_key_at_epoch(&multi_rs, &[false, false], ep),
            format!("g{ep}:bucket:multi:ext:.rs")
        );
        assert_eq!(
            multi_select_bucket_key_at_epoch(&multi_dirs, &[true, true], ep),
            format!("g{ep}:bucket:multi:all_dirs")
        );
        assert_eq!(
            multi_select_bucket_key_at_epoch(&multi_mixed, &[false, false], ep),
            format!("g{ep}:bucket:multi:mixed")
        );
        assert_eq!(
            multi_select_bucket_key_at_epoch(&multi_dir_file, &[true, false], ep),
            format!("g{ep}:bucket:multi:mixed")
        );

        let single_exact = multi_select_exact_key_at_epoch(&single_rs, ep);
        let multi_exact = multi_select_exact_key_at_epoch(&multi_rs, ep);
        assert_ne!(single_exact, multi_exact);
        assert!(multi_exact.starts_with(&format!("g{ep}:multi_exact:2:")));

        let single_entry = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "ext:single".into(),
            label: "Single Only".into(),
            command: "icom:0:Single Only".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: Vec::new(),
        };
        let multi_entry = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "ext:multi".into(),
            label: "Multi Zip".into(),
            command: "icom:0:Multi Zip".into(),
            scope: ShellExtScope::FileExt,
            icon_bgra: None,
            sub_items: Vec::new(),
        };

        assert!(store_live_ctx_cache_for_selection_at_epoch(&single_rs, &[false], ep, &[single_entry.clone()]));
        // Multi-select MUST NOT reuse single-file cache!
        assert!(get_cached_live_context_menu_items_for_selection(&multi_rs, &[false, false]).is_none());

        // Storing multi-select MUST NOT overwrite single-file cache!
        assert!(store_live_ctx_cache_for_selection_at_epoch(&multi_rs, &[false, false], ep, &[multi_entry.clone()]));
        let hit_single = get_cached_live_context_menu_items_for_selection(&single_rs, &[false]).expect("single still cached");
        assert_eq!(hit_single.len(), 1);
        assert_eq!(hit_single[0].id, "ext:single");

        let hit_multi = get_cached_live_context_menu_items_for_selection(&multi_rs, &[false, false]).expect("multi cached");
        assert_eq!(hit_multi.len(), 1);
        assert_eq!(hit_multi[0].id, "ext:multi");
    }

    #[test]
    fn r265_hover_debounce_cancellation_and_single_flight_stale_discard() {
        use std::time::{Duration, Instant};

        let mut ctrl = HoverPrewarmController::new();
        let t0 = Instant::now();

        assert_eq!(
            ctrl.on_hover(Some((r"C:\dir\a.txt".into(), false)), t0),
            HoverPrewarmAction::ArmTimer
        );
        assert!(ctrl.take_ready_task(t0 + Duration::from_millis(HOVER_PREWARM_DEBOUNCE_MS - 1), false, false, false).is_none());
        // Cursor moves to next row at 120ms -> cancels previous dwell timer and resets dwell clock.
        assert_eq!(
            ctrl.on_hover(Some((r"C:\dir\b.txt".into(), false)), t0 + Duration::from_millis(120)),
            HoverPrewarmAction::ArmTimer
        );
        assert!(ctrl.take_ready_task(t0 + Duration::from_millis(120 + HOVER_PREWARM_DEBOUNCE_MS - 1), false, false, false).is_none());
        // Cursor leaves row -> immediate cancel.
        assert_eq!(
            ctrl.on_hover(None, t0 + Duration::from_millis(300)),
            HoverPrewarmAction::CancelTimer
        );
        assert!(ctrl.take_ready_task(t0 + Duration::from_millis(600), false, false, false).is_none());

        // 2. Bucket already cached -> skip redundant prewarm when no object-dynamic handlers apply.
        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(
            ctrl.on_hover(Some((r"C:\dir\c.txt".into(), false)), t1),
            HoverPrewarmAction::ArmTimer
        );
        assert!(
            ctrl.take_ready_task(t1 + Duration::from_millis(260), true, false, false)
                .is_none(),
            "already-cached bucket should skip redundant hover prewarm"
        );

        // 3. Global single-flight & stale-result discard:
        //    Before gen_a finishes, user hovers e.bin -> supersedes gen_a!
        //    When gen_a finishes, try_commit_result(gen_a) MUST return false (discarded, never cached).
        let t2 = t0 + Duration::from_secs(2);
        assert_eq!(
            ctrl.on_hover(Some((r"C:\dir\d.bin".into(), false)), t2),
            HoverPrewarmAction::ArmTimer
        );
        let (gen_a, path_a, _) = ctrl
            .take_ready_task(t2 + Duration::from_millis(250), false, false, false)
            .expect("d.bin ready after dwell");
        assert_eq!(path_a, r"C:\dir\d.bin");
        assert_eq!(ctrl.in_flight_generation(), Some(gen_a));

        // User moves cursor to e.bin while gen_a is still in flight.
        assert_eq!(
            ctrl.on_hover(Some((r"C:\dir\e.bin".into(), false)), t2 + Duration::from_millis(300)),
            HoverPrewarmAction::ArmTimer
        );
        // Stale gen_a completes -> MUST be discarded!
        assert!(
            !ctrl.try_commit_result(gen_a),
            "superseded in-flight hover result must NOT be committed to cache"
        );

        let (gen_b, path_b, _) = ctrl
            .take_ready_task(t2 + Duration::from_millis(550), false, false, false)
            .expect("e.bin ready after dwell");
        assert_eq!(path_b, r"C:\dir\e.bin");
        assert_ne!(gen_a, gen_b);
        assert!(ctrl.try_commit_result(gen_b));
        assert_eq!(ctrl.in_flight_generation(), None);
    }

    #[test]
    fn r265_registry_filters_and_helper_protocol_roundtrip() {
        let mut blocked = HashSet::new();
        blocked.insert("{11111111-2222-3333-4444-555555555555}".to_string());
        assert!(is_shellex_handler_suppressed(
            "{11111111-2222-3333-4444-555555555555}",
            &blocked,
            None,
            false,
            true
        ));
        assert!(is_shellex_handler_suppressed(
            "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}",
            &blocked,
            Some(1),
            false,
            true
        ));
        assert!(is_shellex_handler_suppressed(
            "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}",
            &blocked,
            None,
            true,
            true
        ));
        assert!(is_shellex_handler_suppressed(
            "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}",
            &blocked,
            None,
            false,
            false
        ));
        assert!(!is_shellex_handler_suppressed(
            "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}",
            &blocked,
            Some(0),
            false,
            true
        ));
        assert!(evaluates_applies_to_match(Some("System.FileExtension:=.txt"), r"C:\a.txt", false));
        assert!(!evaluates_applies_to_match(Some("System.FileExtension:=.txt"), r"C:\a.rs", false));
        assert!(should_invalidate_for_registry_signature(Some(42), 43));
        assert!(!should_invalidate_for_registry_signature(Some(42), 42));

        let req = ShellHelperRequest::Query {
            extended: true,
            paths: vec![r"C:\a.rs".into(), r"C:\b.rs".into()],
        };
        let req_json = serde_json::to_string(&req).expect("serialize req");
        let req_back: ShellHelperRequest = serde_json::from_str(&req_json).expect("deserialize req");
        assert_eq!(req_back, req);

        let resp = ShellHelperResponse::Pong;
        let resp_json = serde_json::to_string(&resp).expect("serialize resp");
        let resp_back: ShellHelperResponse = serde_json::from_str(&resp_json).expect("deserialize resp");
        assert_eq!(resp_back, resp);
    }

    #[test]
    fn d17_background_category_cache_reuses_and_materializes_folder_stem() {
        let _guard = super::tests::LIVE_CTX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_live_context_menu_cache();
        let ep = LIVE_CTX_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        let git_entry = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "ext:git-bash".into(),
            label: "Git Bash Here".into(),
            command: "icom:1:Git Bash Here".into(),
            scope: ShellExtScope::Background,
            icon_bgra: None,
            sub_items: vec![ShellExtSubItem {
                separator_before: false,
                label: "添加到 \"folder.7z\"".into(),
                command: "icom_sub:7-Zip\t添加到 \"folder.7z\"".into(),
            }],
        };
        assert!(store_live_background_ctx_cache_for_epoch(
            "C:/temp/folder",
            ep,
            &[git_entry]
        ));
        let hit = get_cached_live_background_menu_items("D:/projects/my-repo")
            .expect("background bucket hit");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].label, "Git Bash Here");
        assert_eq!(hit[0].sub_items[0].label, "添加到 \"my-repo.7z\"");
    }

    #[test]
    fn r251_shell_ext_entry_json_roundtrip() {
        let entry = ShellExtEntry {
            placement: MenuPlacement::default(),
            id: "ext:7zip".into(),
            label: "7-Zip".into(),
            command: "icom:1:7-Zip".into(),
            scope: ShellExtScope::File,
            icon_bgra: Some((2, 2, vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255])),
            sub_items: vec![ShellExtSubItem {
                separator_before: false,
                label: "添加到压缩包".into(),
                command: "icom_sub:7-Zip\t添加到压缩包".into(),
            }],
        };
        let json = serde_json::to_vec(&entry).expect("serialize");
        let back: ShellExtEntry = serde_json::from_slice(&json).expect("deserialize");
        assert_eq!(back, entry);
    }
}

#[test]
fn disabled_child_cannot_escape_parent_filter_or_change_cache() {
    use shell_protocol::menu_policy::child_key;
    let mut cfg = crate::config::ContextMenuConfig::default();
    cfg.disabled_shell_ext_ids.push(child_key("file", "7-Zip", "Pack"));
    let raw = vec![ShellExtEntry {
        placement: MenuPlacement::default(),
        id: "icom:7-zip".into(), label: "7-Zip ▸".into(),
        command: "icom:1:7-Zip".into(), scope: ShellExtScope::FileExt,
        icon_bgra: None,
        sub_items: vec![ShellExtSubItem { separator_before: false, label: "Pack".into(), command: "pack".into() }],
    }];
    let mut display = raw.clone();
    apply_options(&cfg, "file", &mut display);
    assert!(display.is_empty());
    let mut display = raw.clone();
    apply_options(&cfg, "dir", &mut display);
    assert_eq!(raw, display);
    cfg.disabled_shell_ext_ids.push("EXT:DIR:7-Zip".into());
    apply_options(&cfg, "dir", &mut display);
    assert!(display.is_empty());
    cfg.load_shell_extensions = false;
    let mut display = raw.clone();
    apply_options(&cfg, "bg", &mut display);
    assert!(display.is_empty());
}

#[cfg(test)]
mod menu_placement_tests {
    use super::*;
    use shell_protocol::menu_policy::MenuOption;

    fn entry() -> ShellExtEntry {
        serde_json::from_value(serde_json::json!({
            "id":"icom:editor", "label":"Editor", "command":"icom:0:Editor\u{1f}editItem",
            "scope":"FileExt", "icon_bgra":null, "sub_items":[]
        })).unwrap()
    }

    #[test]
    fn classic_order_uses_next_builtin_without_outer_separators() {
        let mut order = ClassicOrder::default();
        let mut entries = vec![entry()];
        order.pending = true;
        entries[0].placement = order.take(0);
        order.pending = true;
        order.anchor(&mut entries, builtin_anchor("OpenAs", "localized").unwrap());
        assert_eq!(entries[0].placement.anchor, "open_with");
        assert!(!entries[0].placement.before && entries[0].placement.after);
        order.pending = true;
        entries.push(ShellExtEntry { placement: order.take(1), ..entry() });
        order.pending = true;
        order.finish(&mut entries);
        assert_eq!(entries[1].placement.anchor, "bottom");
        assert!(entries[1].placement.before && !entries[1].placement.after);
        assert_eq!(builtin_anchor("", "复制(&C)"), Some("copy"));
        assert_eq!(builtin_anchor("private", "Copy"), None);
        assert_eq!(builtin_anchor("share", "Share"), None);
    }

    #[test]
    fn static_and_classic_share_configuration_but_keep_live_execution() {
        let mut live = entry();
        assert_eq!(live.placement, MenuPlacement::default());
        let mut reg = ShellExtEntry {
            id: "ext:file:edititem".into(), command: "editor.exe".into(),
            placement: registry_placement(Some("Top"), FLAG_BEFORE | FLAG_AFTER),
            ..entry()
        };
        reg.placement.app = Some(("exe:editor".into(),"Editor".into()));
        bind_classic_source(&mut live, &[reg.clone(),reg.clone()]);
        assert_eq!(live.id, "icom:editor");
        bind_classic_source(&mut live, &[ShellExtEntry {id:"ext:file:other".into(), ..reg.clone()}]);
        assert_eq!(live.id, "icom:editor");
        bind_classic_source(&mut live, std::slice::from_ref(&reg));
        assert_eq!(live.id, reg.id);
        assert_eq!(live.placement,reg.placement);
        assert_eq!(live.placement.anchor,"top");
        assert!(live.placement.before && live.placement.after);
        let mut cfg = crate::config::ContextMenuConfig::default();
        let mut rows = vec![live, reg.clone()];
        apply_options(&cfg,"file",&mut rows);
        assert_eq!(rows[0].command,entry().command);
        assert!(rows[1].command.starts_with("registry:"));
        cfg.disabled_shell_ext_ids.push(MenuOption::new("file",&reg.label,&reg.id).id());
        apply_options(&cfg,"file",&mut rows);
        assert!(rows.is_empty());
        let mut bg = vec![reg, ShellExtEntry { command:"shellex:test".into(), ..entry() }];
        apply_options(&cfg,"bg",&mut bg);
        assert_eq!(bg[0].command, "editor.exe");
        assert_eq!(bg.len(), 1);
    }

    #[test]
    fn drive_roots_share_computer_but_not_directory_parent() {
        let drives = vec![r"C:\".to_string(), "F:/".to_string()];
        assert_eq!(menu_scope(&drives, &[true, true]), "drive");
        assert!(selection_key(&drives, &[true, true], 1).is_some());
        assert!(!same_parent(&[r"C:\".into(), "c:/".into()]));
        assert!(!same_parent(&[r"C:\".into(), r"C:\child".into()]));
        assert!(!same_parent(&[r"C:\a".into(), r"F:\b".into()]));
        assert_eq!(menu_scope(&[r"C:\child".into()], &[true]), "dir");
    }

    #[test]
    fn child_boundaries_survive_hidden_entries_and_templates() {
        let mut row = entry();
        let mut pending = true;
        for (name,flags) in [("One",FLAG_BEFORE),("Two",FLAG_BEFORE),("Three",FLAG_AFTER),("Four",0)] {
            push_child(&mut row.sub_items,&mut pending,flags,name.into(),name.into());
        }
        let old: ShellExtSubItem = serde_json::from_str(r#"{"label":"One","command":"one"}"#).unwrap();
        assert!(!old.separator_before);
        assert!(!row.sub_items[0].separator_before);
        row.placement = registry_placement(Some("Bottom"), FLAG_AFTER);
        let template = templatize_bucket_entries(&[row.clone()], r"C:\test\foo.txt");
        let mut shown = materialize_bucket_entries(&template,r"C:\test\bar.txt");
        let mut cfg = crate::config::ContextMenuConfig::default();
        let opt = MenuOption::new("file",&row.label,&row.id);
        cfg.disabled_shell_ext_ids.push(opt.child("Two").id());
        apply_options(&cfg,"file",&mut shown);
        assert_eq!(shown[0].placement,row.placement);
        assert_eq!(shown[0].sub_items.iter().map(|child| (child.label.as_str(),child.separator_before))
            .collect::<Vec<_>>(),[("One",false),("Three",true),("Four",true)]);
        assert_eq!(template[0].sub_items.len(),4);
        cfg.disabled_shell_ext_ids.push(opt.child("One").id());
        apply_options(&cfg,"file",&mut shown);
        assert!(!shown[0].sub_items[0].separator_before);
    }

    #[test]
    fn application_identity_requires_unique_manifest_and_rejects_proxies() {
        for name in ["rundll32.exe","Cmd.exe","pwsh.exe","explorer.exe","dllhost.exe","x.dll"] {
            assert!(!direct_program(name));
        }
        let app = r#"<Application Id="A"><uap:VisualElements DisplayName="My editor"/>
          <uap:FileExplorerContextMenus><uap:ItemType Type="*">
          <uap:Verb Clsid="1C6DF0C0-192A-4451-BE36-6A59A86A692E"/>
          </uap:ItemType></uap:FileExplorerContextMenus></Application>"#;
        let map = packaged_owners(app,"Pkg");
        assert_eq!(map["{1C6DF0C0-192A-4451-BE36-6A59A86A692E}"],("appx:pkg!a".into(),"My editor".into()));
        let both = format!("{app}{}",app.replace("Id=\"A\"","Id=\"B\""));
        assert!(packaged_owners(&both,"Pkg").is_empty());
        assert!(packaged_owners(&app.replace("My editor","ms-resource:AppName"),"Pkg").is_empty());
    }
}

#[cfg(all(test, windows))]
#[test]
fn only_verified_print_actions_request_sync() {
    assert!(!is_duplicate_builtin_live_label("打印", "print"));
    assert!(!is_duplicate_builtin_live_label("打印图片", "printto"));
    assert!(is_duplicate_builtin_live_label("复制", "copy"));
    assert!(print_command("icom:0:打印(P)"));
    assert!(print_command("icom:0:Custom\u{1f}PrInT"));
    assert!(!print_command("icom:0:打印\u{1f}edit"));
    assert!(!print_command("icom:0:printto"));
    assert!(!print_command("icom:1:打印"));
}

#[cfg(all(test, windows))]
mod b4_print_policy_tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("luma-b4-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn classic_flags_add_extended_verbs_only_when_requested() {
        use windows::Win32::UI::Shell::CMF_EXTENDEDVERBS;
        assert_eq!(win_reg::classic_menu_flags(false) & CMF_EXTENDEDVERBS, 0);
        assert_ne!(win_reg::classic_menu_flags(true) & CMF_EXTENDEDVERBS, 0);
        assert_ne!(win_reg::classic_menu_flags(false) & windows::Win32::UI::Shell::CMF_EXPLORE, 0);
    }

    #[test]
    fn photo_multi_print_guards_mixed_cross_dir_and_overflow() {
        let dir = temp_dir("photo");
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        for name in ["a.png", "b.jpg", "c.txt", "d.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let photo = "icom:0:打印(P)\u{1f}print";
        let one = vec![dir.join("a.png").to_string_lossy().into_owned()];
        let two = vec![
            dir.join("a.png").to_string_lossy().into_owned(),
            dir.join("b.jpg").to_string_lossy().into_owned(),
        ];
        assert_eq!(print_refusal(photo, &one), None);
        assert_eq!(print_refusal(photo, &two), None);
        let mixed = vec![
            dir.join("a.png").to_string_lossy().into_owned(),
            dir.join("b.jpg").to_string_lossy().into_owned(),
            dir.join("c.txt").to_string_lossy().into_owned(),
        ];
        assert!(print_refusal(photo, &mixed).is_some());
        let crossed = vec![
            dir.join("a.png").to_string_lossy().into_owned(),
            other.join("b.jpg").to_string_lossy().into_owned(),
        ];
        assert!(print_refusal(photo, &crossed).is_some());
        let many: Vec<String> = (0..65)
            .map(|i| dir.join(format!("p{i}.png")).to_string_lossy().into_owned())
            .collect();
        assert!(print_refusal(photo, &many).is_some());
        let texts = vec![
            dir.join("c.txt").to_string_lossy().into_owned(),
            dir.join("d.txt").to_string_lossy().into_owned(),
        ];
        assert_eq!(print_refusal("icom:0:Print\u{1f}print", &texts), None);
        assert_eq!(print_refusal("icom:0:Edit\u{1f}edit", &many), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

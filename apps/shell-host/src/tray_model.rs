use super::{canonical_tray_item_key as key, tray_item_matches_exposed_key as matches};
use crate::tray_system;
use gpu_raw::TOPBAR_TRAY_MAX_VISIBLE;
use shell_protocol::TrayItemWire as Item;

pub fn rank_default(items:&[Item],usage:&std::collections::HashMap<String,u32>)->Vec<u64>{
    let mut ranked:Vec<_>=items.iter().collect();
    ranked.sort_by_cached_key(|item|std::cmp::Reverse((usage.get(&key(item)).copied().unwrap_or(0),item.promoted)));
    ranked.truncate(3);
    items.iter().filter(|i|ranked.iter().any(|v|v.id==i.id)).map(|i|i.id).collect()
}

pub fn split(items: &[Item], system: Vec<Item>, saved: &[String]) -> (Vec<Item>, Vec<Item>) {
    let mut exposed = Vec::new();
    let mut folded = Vec::new();
    let mut configured = Vec::new();
    for it in system {
        if saved
            .iter()
            .any(|k| matches(&it, k) || tray_system::hidden(&it) == Some(k.as_str()))
        {
            configured.push(it);
        } else {
            exposed.push(it);
        }
    }
    let mut selected = Vec::new();
    for (i, item) in items.iter().chain(configured.iter()).enumerate() {
        let slot = if saved.is_empty() {
            (i < 3).then_some(i)
        } else {
            saved.iter().position(|s| matches(item, s))
        };
        if let Some(slot) = slot {
            selected.push((slot, item.clone()))
        } else {
            folded.push(item.clone());
        }
    }
    selected.sort_by_key(|(slot, _)| *slot);
    exposed.extend(selected.into_iter().map(|(_, item)| item));
    if exposed.len() > TOPBAR_TRAY_MAX_VISIBLE {
        folded.splice(0..0, exposed.split_off(TOPBAR_TRAY_MAX_VISIBLE));
    }
    (exposed, folded)
}

// 将运行中的旧文件名键展开为独立图标，保留未运行程序的偏好。
#[cfg(test)]
pub fn placement(
    saved: &[String],
    visible: &[Item],
    hidden: &[Item],
    item: &Item,
    pin: Option<usize>,
) -> Vec<String> {
    let mut out = Vec::new();
    for it in visible.iter().filter(|it| it.id != item.id) {
        let k = key(it);
        if !out.contains(&k) {
            out.push(k);
        }
    }
    if let Some(i) = pin {
        out.insert(i.min(out.len()), key(item));
    }
    for k in saved {
        if k == "__none__" || tray_system::hidden(item) == Some(k.as_str()) {
            continue;
        }
        let mut found = false;
        for it in visible.iter().chain(hidden).filter(|it| matches(it, k)) {
            found = true;
            let stable = key(it);
            if it.id != item.id && !out.contains(&stable) {
                out.push(stable);
            }
        }
        if !found && !out.contains(k) {
            out.push(k.clone());
        }
    }
    if pin.is_none()
        && let Some(marker) = tray_system::hidden(item)
    {
        out.push(marker.into());
    }
    if out.is_empty() {
        out.push("__none__".into());
    }
    out
}

use gpu_raw::TopbarModuleVisual as Module;
use luma_ui::tray_drag::{ModuleGlyph, Target};
use std::collections::HashMap;

const MODULE_ID: u64 = 0x4c55_4d41_5442_0000;
const MODULES: &[&str] = &["live_activity", "usb", "network", "bluetooth", "volume", "ime",
    "ime_mode", "pen", "touch_kb", "control_center", "notif", "clock", "show_desktop",
    "monitor", "mic", "snip"];
const ORDER: &str = "@luma-layout:";
const FOLD: &str = "@luma-fold:";

// 体验模式仅接收托盘可见性和四个监控开关。
pub fn trial_display(cfg: &mut shell_protocol::ShellConfig, data: &[u8]) -> bool {
    const DISPLAY: &[&str] = &["touch_kb", "pen", "usb", "ime", "bluetooth", "network", "volume", "monitor"];
    let Ok(serde_json::Value::Object(raw)) = serde_json::from_slice(data) else { return false; };
    let mut metrics = [cfg.monitor_on_topbar, cfg.monitor_show_cpu, cfg.monitor_show_ram, cfg.monitor_show_net];
    for (i, key) in ["monitor_on_topbar", "monitor_show_cpu", "monitor_show_ram", "monitor_show_net"].iter().enumerate() {
        if let Some(v) = raw.get(*key) {
            let Some(on) = v.as_bool() else { return false; };
            metrics[i] = on;
        }
    }
    if let Some(value) = raw.get("topbar_modules") {
        let Some(list) = value.as_array() else { return false };
        if list.len() > MODULES.len() + 1 { return false; }
        let mut shown = std::collections::HashSet::new();
        for entry in list {
            let Some(id) = entry.as_str() else { return false; };
            if !(id == "tray" || MODULES.contains(&id)) || !shown.insert(id) { return false; }
        }
        let defaults = shell_protocol::default_topbar_modules();
        cfg.topbar_modules.retain(|id| !DISPLAY.contains(&id.as_str()) || shown.contains(id.as_str()));
        for (i, id) in defaults.iter().enumerate() {
            if DISPLAY.contains(&id.as_str()) && shown.contains(id.as_str()) && !cfg.topbar_modules.contains(id) {
                let at = defaults[i + 1..].iter()
                    .find_map(|next| cfg.topbar_modules.iter().position(|item| item == next)).unwrap_or(cfg.topbar_modules.len());
                cfg.topbar_modules.insert(at, id.clone());
            }
        }
    }
    [cfg.monitor_on_topbar, cfg.monitor_show_cpu, cfg.monitor_show_ram, cfg.monitor_show_net] = metrics;
    true
}

fn module_key(id: &str) -> &str {
    match id { "wifi" | "network_dual" | "ethernet" => "network", _ => id }
}

// 网络形态与动态数字不参与位置标识。
pub fn as_item(m: &Module) -> Option<Item> {
    let name = module_key(&m.id);
    let idx = MODULES.iter().position(|&id| id == name)?;
    Some(Item {
        id: MODULE_ID + idx as u64, exe_path: format!("@luma-module:{name}"),
        tooltip: m.label.clone(), pid: 0, owner_hwnd: 0, icon_hash: m.active.then_some(1),
        promoted: m.badge_count != 0, automation_id: m.id.clone(),
    })
}

pub fn module_id(it: &Item) -> Option<&str> {
    let name = *MODULES.get(usize::try_from(it.id.checked_sub(MODULE_ID)?).ok()?)?;
    (it.pid == 0 && it.owner_hwnd == 0
        && it.exe_path.strip_prefix("@luma-module:") == Some(name)
        && module_key(&it.automation_id) == name).then_some(it.automation_id.as_str())
}

pub fn module_glyph(it: &Item) -> Option<ModuleGlyph> {
    Some(ModuleGlyph { id: module_id(it)?.into(), active: it.icon_hash.is_some(), badge: it.promoted })
}

pub struct Mixed {
    pub bar: Vec<Item>,
    pub drawer: Vec<Item>,
    pub modules: Vec<Module>,
}

impl Mixed {
    pub fn exposed(&self) -> Vec<Item> {
        self.bar.iter().filter(|it| module_id(it).is_none()).cloned().collect()
    }

    pub fn source(&self, from_drawer: bool, item: &Item) -> Option<usize> {
        let src = if from_drawer { &self.drawer } else { &self.bar };
        src.iter().position(|it| it.id == item.id && key(it) == key(item))
    }

    // 插入边界按移动前的可见槽计算，抽屉的空格已扣除被拖项。
    pub fn moved(&self, saved: &[String], config: &[String], item: &Item, from_drawer: bool,
                 target: Target, gap: Option<usize>) -> Option<(Vec<String>, usize)> {
        let idx = self.source(from_drawer, item)?;
        let mut bar: Vec<_> = self.bar.iter().map(key).collect();
        let mut drawer: Vec<_> = self.drawer.iter().map(key).collect();
        let moving = if from_drawer { drawer.remove(idx) } else { bar.remove(idx) };
        let slot = match target {
            Target::Pin(i) if i <= self.bar.len() => {
                let pos = i - usize::from(!from_drawer && i > idx);
                bar.insert(pos, moving);
                pos
            }
            Target::Fold if config.iter().any(|s| s == "tray") => {
                let pos = gap.unwrap_or(drawer.len()).min(drawer.len());
                drawer.insert(pos, moving);
                pos
            }
            _ => return None,
        };
        let mut out = vec![format!("{ORDER}{}", config.join(","))];
        // 保留离线应用与临时消失的硬件在各自区域中的位置。
        let mut old_bar = 0;
        let mut old_drawer = 0;
        for k in saved {
            if k.starts_with(ORDER) || k == "__none__" { continue; }
            let folded = k.strip_prefix(FOLD);
            let name = folded.unwrap_or(k);
            let (dest, rank) = if folded.is_some() { (&mut drawer, &mut old_drawer) } else { (&mut bar, &mut old_bar) };
            if !self.bar.iter().chain(&self.drawer).any(|it| matches(it, name) || tray_system::hidden(it) == Some(name))
                && !dest.iter().any(|v| v == name)
            {
                dest.insert((*rank).min(dest.len()), name.to_owned());
            }
            *rank += 1;
        }
        out.extend(bar);
        out.extend(drawer.into_iter().map(|s| format!("{FOLD}{s}")));
        Some((out, slot))
    }
}

// 以开始按钮、间距和最小 Dock 走廊计算可用宽度。
pub fn bar_budget(width: f32, bottom: bool) -> f32 {
    if bottom {
        let dock = (width * 0.40).clamp(240., 560.);
        (width - 96. - dock).max(220.)
    } else {
        (width - 128.).max(220.)
    }
}

// 构造同一份条目顺序供绘制、点击、拖动和偏好提交使用。
pub fn mixed(raw: Vec<Module>, items: &[Item], system: Vec<Item>, saved: &[String],
             config: &[String], max_width: f32) -> Mixed {
    let has_tray = raw.iter().any(|m| m.id == "tray");
    let signature = saved.first().and_then(|s| s.strip_prefix(ORDER));
    let custom = signature.is_some();
    let mut prefs = HashMap::new();
    if custom {
        for (rank, s) in saved.iter().enumerate().skip(1) {
            prefs.insert(s.strip_prefix(FOLD).unwrap_or(s.as_str()), (s.starts_with(FOLD), rank));
        }
    }
    let pref = |it: &Item| prefs.get(key(it).as_str()).copied();
    let (mut exposed, mut drawer) = if !has_tray {
        (Vec::new(), Vec::new())
    } else if !custom {
        split(items, system, saved)
    } else {
        let (mut bar, mut hidden) = (Vec::new(), Vec::new());
        for item in system.into_iter().chain(items.iter().cloned()) {
            let fold = pref(&item).map(|v| v.0).unwrap_or_else(|| {
                tray_system::hidden(&item).is_none_or(|marker| prefs.contains_key(marker))
            });
            if fold { hidden.push(item); } else { bar.push(item); }
        }
        bar.sort_by_cached_key(|it| pref(it).map_or(usize::MAX, |p| p.1));
        (bar, hidden)
    };
    let mut rows = Vec::new();
    let mut placeholder = None;
    for m in raw {
        if m.id == "tray" {
            placeholder = Some(m.clone());
            for it in exposed.drain(..) {
                rows.push((it, Module { width_dip: gpu_raw::TOPBAR_TRAY_SLOT_W_DIP, ..m.clone() }));
            }
        } else if let Some(it) = as_item(&m) {
            if has_tray && pref(&it).is_some_and(|v| v.0) {
                drawer.push(it);
            } else {
                rows.push((it, m));
            }
        }
    }
    if signature.is_some_and(|s| s == config.join(",")) {
        let mut ranked: Vec<_> = rows.iter().enumerate().filter_map(|(idx, (it, _))| pref(it).map(|p| (idx, p.1))).collect();
        let order: Vec<_> = ranked.iter().map(|p| p.0).collect();
        ranked.sort_by_key(|p| p.1);
        let originals = rows.clone();
        for (dst, (src, _)) in order.into_iter().zip(ranked) { rows[dst] = originals[src].clone(); }
    }
    let mut width: f32 = rows.iter().map(|(_, m)| m.width_dip + if m.id == "tray" { 3. } else { 4. }).sum();
    // 优先保留监控读数，其他托盘应用按原顺序折叠。
    let fixed: f32 = rows.iter().filter(|(_, m)| !matches!(m.id.as_str(), "tray" | "monitor"))
        .map(|(_, m)| m.width_dip + 4.).sum();
    let reserve = if !drawer.is_empty() || rows.iter().any(|(_, m)| m.id == "tray") { 28. } else { 0. };
    if let Some((_, meter)) = rows.iter_mut().find(|(_, m)| m.id == "monitor") {
        let adjusted = luma_ui::monitor::fit_readout(meter.width_dip, max_width - fixed - reserve - 12.);
        width += adjusted - meter.width_dip;
        meter.width_dip = adjusted;
    }
    while width + 8. + if drawer.is_empty() { 0. } else { 28. } > max_width {
        let Some(i) = rows.iter().rposition(|(_, m)| m.id == "tray") else { break };
        let (it, m) = rows.remove(i);
        width -= m.width_dip + 3.;
        drawer.insert(0, it);
    }
    if custom { drawer.sort_by_cached_key(|it| pref(it).map_or(usize::MAX, |p| p.1)); }
    let (bar, mut modules): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    if !modules.iter().any(|m| m.id == "tray") && let Some(m) = placeholder {
        modules.push(m);
    }
    Mixed { bar, drawer, modules }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn modules() -> Vec<Module> {
        ["tray", "wifi", "volume"].map(|id| Module { id: id.into(), width_dip: if id=="tray" {0.} else {26.},
            label: String::new(), active: false, badge_count: 0 }).to_vec()
    }

    #[test]
    fn trial_display_rejects_unknown_or_partial_mutations_and_keeps_takeover_guard() {
        let initial = crate::desktop_effects::trial_config();
        let mut actual = initial.clone();
        let input = br#"{"monitor_show_net":false,"topbar_modules":["pen","tray","monitor"],
            "takeover_taskbar":false,"takeover_desktop":true,"takeover_win_i":true,
            "takeover_file_manager":true,"topbar_bottom":false,"enable_input_log":true,
            "exposed_tray_apps":["untrusted"],"pinned_controls":["snip"]}"#;
        assert!(trial_display(&mut actual, input));
        let mut expected = initial;
        expected.monitor_show_net = false;
        expected.topbar_modules.retain(|s| !matches!(s.as_str(), "touch_kb" | "usb" | "ime" | "bluetooth" | "network" | "volume"));
        assert_eq!(actual, expected);
        for invalid in [r#"{"monitor_show_net":true,"topbar_modules":["pen","pen"]}"#,
            r#"{"monitor_show_net":true,"topbar_modules":["unknown"]}"#,
            r#"{"monitor_show_net":"yes","topbar_modules":[]}"#] {
            assert!(!trial_display(&mut actual, invalid.as_bytes()));
            assert_eq!(actual, expected);
        }
        assert!(trial_display(&mut actual, br#"{"topbar_modules":["pen","touch_kb","monitor"]}"#));
        assert!(actual.topbar_modules.iter().any(|id| id == "touch_kb"));
        assert!(actual.topbar_modules.iter().any(|id| id == "tray"));
    }

    #[test]
    fn monitor_readout_preserves_its_click_slot_across_budget_changes() {
        let config = ["tray", "network", "volume", "monitor"].map(str::to_owned);
        let mut raw = modules();
        raw.push(Module { id: "monitor".into(), label: "CPU 42%".into(), width_dip: 257., active: false, badge_count: 0 });
        for (budget, expected) in [(800., 257.), (220., 116.), (160., 26.)] {
            let m = mixed(raw.clone(), &[], vec![], &[], &config, budget);
            let slot = m.modules.iter().position(|v| v.id == "monitor").unwrap();
            assert_eq!(module_id(&m.bar[slot]), Some("monitor"));
            assert_eq!(m.modules[slot].width_dip, expected);
        }
    }

    #[test]
    fn tray_mixed_reorders_apps_modules_drawer_and_preserves_network_identity() {
        let config = ["tray", "network", "volume"].map(str::to_owned);
        let apps = (1..=6).map(app).collect::<Vec<_>>();
        let build = |saved: &[String]| mixed(modules(), &apps, vec![], saved, &config, 900.);
        let m = build(&[]);
        let pos=m.bar.iter().position(|it|module_id(it)==Some("wifi")).unwrap();
        let (saved, _) = m.moved(&[], &config, &apps[0], false, Target::Pin(pos+1), None).unwrap();
        let m = build(&saved);
        assert_eq!(m.bar[pos].id, 1);
        assert_eq!(module_id(&m.bar[pos-1]), Some("wifi"));
        let (saved, _) = m.moved(&saved, &config, &m.bar[pos-1], false, Target::Fold, Some(1)).unwrap();
        let m = build(&saved);
        assert_eq!(module_id(&m.drawer[1]), Some("wifi"));
        let (saved, _) = m.moved(&saved, &config, &m.drawer[1], true, Target::Fold, Some(0)).unwrap();
        let m = build(&saved);
        assert_eq!(module_id(&m.drawer[0]), Some("wifi"));
        let (saved, _) = m.moved(&saved, &config, &m.drawer[0], true, Target::Pin(2), None).unwrap();
        let mut raw = modules();
        raw[1].id = "network_dual".into();
        let m = mixed(raw, &apps, vec![], &saved, &config, 900.);
        assert_eq!(module_id(&m.bar[2]), Some("network_dual"));
        assert_eq!(m.bar.len()+m.drawer.len(), 8);
        assert!(m.moved(&saved, &config, &apps[0], false, Target::Outside, None).is_none());
    }

    #[test]
    fn tray_mixed_drawer_app_fits_between_system_modules_at_996() {
        let config = ["tray", "network", "volume"].map(str::to_owned);
        let mut raw = modules();
        raw[1].width_dip = 170.;
        raw[2].width_dip = 190.;
        let apps = vec![app(1)];
        let saved = vec!["__none__".to_string()];
        let layout = |s: &[String]| mixed(raw.clone(), &apps, vec![], s, &config, bar_budget(996., true));
        let m = layout(&saved);
        let (saved, _) = m.moved(&saved, &config, &m.drawer[0], true, Target::Pin(1), None).unwrap();
        let m = layout(&saved);
        assert_eq!(m.source(false, &apps[0]), Some(1));
        assert!(m.drawer.is_empty());
    }

    #[test]
    fn tray_mixed_offline_and_return_keeps_position_across_other_moves() {
        let config = ["tray", "network", "volume"].map(str::to_owned);
        let apps = (1..=5).map(app).collect::<Vec<_>>();
        let m = mixed(modules(), &apps, vec![], &[], &config, 900.);
        let (saved, _) = m.moved(&[], &config, &apps[0], false, Target::Pin(m.bar.len()), None).unwrap();
        let m = mixed(modules(), &apps[1..], vec![], &saved, &config, 900.);
        let (saved, _) = m.moved(&saved, &config, &apps[2], false, Target::Pin(0), None).unwrap();
        let m = mixed(modules(), &apps, vec![], &saved, &config, 900.);
        assert_eq!(m.bar.last().unwrap().id, 1);
        assert_eq!(m.bar[0].id, 3);
        assert!(m.moved(&saved, &config, &apps[4], false, Target::Pin(0), None).is_none());
    }

    fn app(i: u64) -> Item {
        Item {
            id: i,
            tooltip: format!("Task {i}"),
            exe_path: r"C:\app\meter.exe".into(),
            pid: 20,
            icon_hash: Some(i),
            promoted: true,
            automation_id: format!("live:1234:{i}"),
            owner_hwnd: 0x1234,
        }
    }
    #[test]
    fn default_rank_keeps_visible_order_and_promotes_used_apps(){
        let apps=(1..=6).map(app).collect::<Vec<_>>();
        let usage=std::collections::HashMap::from([(key(&apps[5]),8),(key(&apps[3]),4)]);
        assert_eq!(rank_default(&apps,&usage),[1,4,6]);
    }
    #[test]
    fn tray_drag_persists_both_directions_and_last_fold() {
        let items: Vec<_> = (1..=5).map(app).collect();
        let (bar, ov) = split(&items, vec![], &[]);
        let folded = placement(&[], &bar, &ov, &bar[0], None);
        let (bar, ov) = split(&items, vec![], &folded);
        assert_eq!(bar.len(), 2);
        assert_eq!(ov[0].id, 1);
        let inserted = placement(&folded, &bar, &ov, &ov[0], Some(1));
        assert_eq!(split(&items, vec![], &inserted).0[1].id, 1);
        let empty = placement(&[], &items[..1], &[], &items[0], None);
        assert_eq!(empty, ["__none__"]);
        assert!(split(&items, vec![], &empty).0.is_empty());
    }

    #[test]
    fn tray_drag_migrates_legacy_preserves_other_apps_and_handles_full_bar() {
        let items: Vec<_> = (0..10).map(app).collect();
        let old = vec!["meter.exe".to_string(), "offline.exe".to_string()];
        let (bar, ov) = split(&items, vec![], &old);
        let saved = placement(&old, &bar, &ov, &bar[0], None);
        assert!(saved.contains(&old[1]));
        assert!(!saved.contains(&old[0]));
        let (bar, ov) = split(&items, vec![], &saved);
        assert_eq!(bar.len(), 8);
        assert!(ov.iter().any(|i| i.id == 0));
        let pinned = placement(&saved, &bar, &ov, &items[0], Some(2));
        assert_eq!(split(&items, vec![], &pinned).0[2].id, 0);
    }
}

// 将带符号的客户区坐标转换为事件发生时的屏幕位置。
pub fn event_point(origin: (i32, i32), pos: isize) -> (i32, i32) {
    (origin.0 + pos as i16 as i32, origin.1 + (pos >> 16) as i16 as i32)
}

#[test]
fn tray_release_uses_queued_position_across_negative_monitors() {
    let start = (-1000, -50);
    let mut grab = luma_ui::tray_drag::Grab::new(start, start, luma_ui::RectF::new(0., 0., 20., 20.), 1.);
    assert!(!grab.track(event_point(start, 0x0001_fffe)));
    assert_eq!(event_point(start, -65536), (-1000, -51));
    assert!(grab.track(event_point(start, 0x0002_0008)));
}

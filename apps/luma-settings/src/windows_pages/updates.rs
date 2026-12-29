use crate::media::Control;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW,
    RegOpenKeyExW,
};
use windows::core::{PCWSTR, w};

#[link(name = "wevtapi")]
unsafe extern "system" {
    fn EvtQuery(session: isize, channel: PCWSTR, query: PCWSTR, flags: u32) -> isize;
    fn EvtClose(handle: isize) -> i32;
    fn EvtNext(
        query: isize,
        count: u32,
        event: *mut isize,
        timeout: u32,
        flags: u32,
        returned: *mut u32,
    ) -> i32;
    fn EvtRender(
        context: isize,
        event: isize,
        flags: u32,
        bytes: u32,
        buffer: *mut u16,
        used: *mut u32,
        properties: *mut u32,
    ) -> i32;
}

struct Event(isize);
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            EvtClose(self.0);
        }
    }
}

fn parse(xml: &str) -> Option<(&'static str, String, String)> {
    let result = match xml.split_once("<EventID>")?.1.split_once('<')?.0 {
        "19" => "安装成功",
        "20" => "安装失败",
        _ => return None,
    };
    let time = xml
        .split_once("SystemTime=")?
        .1
        .get(1..17)?
        .replace('T', " ");
    let field = xml
        .split_once("Name='updateTitle'")
        .or_else(|| xml.split_once("Name=\"updateTitle\""))?;
    let title = field.1.split_once('>')?.1.split_once("</Data>")?.0.trim();
    if title.is_empty() {
        return None;
    }
    Some((
        result,
        time,
        title
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    ))
}

// 只读本机系统事件，按新到旧取最近十二次安装结果。
fn recent() -> Result<Vec<Control>, &'static str> {
    let query = w!(
        "*[System[Provider[@Name='Microsoft-Windows-WindowsUpdateClient'] and (EventID=19 or EventID=20)]]"
    );
    let events = unsafe { EvtQuery(0, w!("System"), query, 1 | 512) };
    if events == 0 {
        return Err("无法读取系统事件日志");
    }
    let events = Event(events);
    let mut rows = Vec::new();
    let mut buffer = vec![0u16; 16384];
    for _ in 0..12 {
        let mut handle = 0;
        let mut count = 0;
        if unsafe { EvtNext(events.0, 1, &mut handle, 100, 0, &mut count) } == 0 {
            if rows.is_empty() && std::io::Error::last_os_error().raw_os_error() != Some(259) {
                return Err("本机更新事件读取未完成");
            }
            break;
        }
        if count != 1 || handle == 0 {
            break;
        }
        let event = Event(handle);
        let mut used = 0;
        let mut props = 0;
        if unsafe {
            EvtRender(
                0,
                event.0,
                1,
                (buffer.len() * 2) as u32,
                buffer.as_mut_ptr(),
                &mut used,
                &mut props,
            )
        } == 0
        {
            continue;
        }
        let xml = String::from_utf16_lossy(&buffer[..used as usize / 2]);
        if let Some((result, date, title)) = parse(&xml) {
            rows.push(Control::info(
                &format!("sys/history/{}", rows.len()),
                &title,
                &format!("{result}  ·  {date} UTC"),
            ));
        }
    }
    Ok(rows)
}
fn hours(name: PCWSTR) -> Option<u32> {
    let mut hour = 0u32;
    let mut bytes = 4;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\WindowsUpdate\\UX\\Settings"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut hour).cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .ok()?;
    (hour < 24).then_some(hour)
}
fn reboot() -> &'static str {
    let mut key = HKEY::default();
    let path = w!(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired"
    );
    match unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, Some(0), KEY_QUERY_VALUE, &mut key) }.0 {
        0 => {
            let _ = unsafe { RegCloseKey(key) };
            "Windows 更新已标记需要重启"
        }
        2 | 3 => "未发现 Windows 更新的重启标记",
        _ => "无法读取 Windows 更新的重启标记",
    }
}


use std::sync::{Mutex, OnceLock};

#[derive(Clone, Default)]
struct ComUpdateState {
    started: Option<std::time::Instant>,
    summary: Option<String>,
    items: Vec<(String, bool)>,
}

fn com_state() -> &'static Mutex<ComUpdateState> {
    static STATE: OnceLock<Mutex<ComUpdateState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ComUpdateState::default()))
}

fn run_com_update_search() -> Result<(i32, Vec<(String, bool)>), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::System::UpdateAgent::{IUpdateSession, UpdateSession};
    use windows::core::BSTR;

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _guard = ComGuard(hr.is_ok());
    let session: IUpdateSession =
        unsafe { CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("无法创建 Windows Update COM 会话 (0x{:08X})", e.code().0 as u32))?;
    let searcher = unsafe { session.CreateUpdateSearcher() }
        .map_err(|e| format!("无法初始化更新搜索器 (0x{:08X})", e.code().0 as u32))?;
    let criteria = BSTR::from("IsInstalled=0 and IsHidden=0");
    let result = unsafe { searcher.Search(&criteria) }
        .map_err(|e| format!("更新检查失败 (0x{:08X})", e.code().0 as u32))?;
    let code = unsafe { result.ResultCode() }.map_err(|_| "无法确认更新检查结果".to_string())?;
    if code != windows::Win32::System::UpdateAgent::orcSucceeded {
        return Err(format!("更新检查未完整完成（状态 {}），请重试", code.0));
    }
    let updates = unsafe { result.Updates() }
        .map_err(|e| format!("无法读取更新列表 (0x{:08X})", e.code().0 as u32))?;
    let count = unsafe { updates.Count() }.map_err(|_| "无法读取更新数量".to_string())?.max(0);
    let mut found = Vec::new();
    for i in 0..count.min(20) {
        if let Ok(item) = unsafe { updates.get_Item(i) } {
            let title = unsafe { item.Title() }
                .map(|b| b.to_string())
                .unwrap_or_else(|_| format!("Windows 更新 #{}", i + 1));
            let optional = unsafe { item.AutoSelectOnWebSites() }
                .map(|b| !b.as_bool())
                .unwrap_or(false);
            found.push((title, optional));
        }
    }
    Ok((count, found))
}

pub(crate) const CHECK: &str = "sys/update/com_check";

pub(crate) fn trigger_com_check() -> Result<(), String> {
    let mut st = com_state().lock().unwrap_or_else(|e| e.into_inner());
    if st.started.is_some() { return Ok(()); }
    std::thread::Builder::new().name("luma-wu-com".into()).spawn(|| {
        let result = std::panic::catch_unwind(run_com_update_search)
            .unwrap_or_else(|_| Err("检查中断，请重试".into()));
        let mut st = com_state().lock().unwrap_or_else(|e| e.into_inner());
        st.started = None;
        st.summary = Some(match result {
            Ok((total, items)) => {
                st.items = items;
                if total == 0 { "未发现待安装更新".into() }
                else if total as usize > st.items.len() {
                    format!("发现 {total} 项更新，列出其中 {} 项", st.items.len())
                } else { format!("发现 {total} 项可用更新") }
            }
            Err(msg) => msg,
        });
    }).map_err(|_| "无法启动更新检查，请重试".to_string())?;
    st.started = Some(std::time::Instant::now());
    st.items.clear();
    Ok(())
}

fn check_rows(st: &ComUpdateState) -> Vec<Control> {
    let mut rows = vec![if let Some(start) = st.started {
        Control::info(CHECK, "正在检查 Windows 更新", &format!("已用 {} 秒  ·  可以离开此页，检查将在后台继续", start.elapsed().as_secs()))
    } else {
        Control::adjust(CHECK, "Windows 更新", st.summary.as_deref()
            .unwrap_or("查找可用更新，不会自动下载或安装"), Ok(0), 1, 1)
    }];
    for (idx, (title, optional)) in st.items.iter().enumerate() {
        rows.push(Control::info(&format!("sys/update/item_{idx}"), title,
            if *optional { "可选更新" } else { "可用更新" }));
    }
    rows
}

// 只合并内存中的检查结果，不在界面线程重新查询注册表和事件日志。
pub(crate) fn merge_check(rows: &mut Vec<Control>) -> bool {
    let st = com_state().lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(pos) = rows.iter().position(|c| c.id == CHECK) {
        let end = pos + 1 + rows[pos+1..].iter().take_while(|c| c.id.starts_with("sys/update/item_")).count();
        rows.splice(pos..end, check_rows(&st));
    }
    st.started.is_some()
}

pub(super) fn append(rows: &mut Vec<Control>) {
    let st = com_state().lock().unwrap_or_else(|e| e.into_inner()).clone();
    rows.extend(check_rows(&st));
    rows.push(Control::info("sys/update/reboot", "重启状态", reboot()));
    if let (Some(start), Some(end)) = (hours(w!("ActiveHoursStart")), hours(w!("ActiveHoursEnd"))) {
        rows.push(Control::info(
            "sys/update/hours",
            "使用时段",
            &format!("{start:02}:00 至 {end:02}:00  ·  Windows 更新记录的时段"),
        ));
    }
    let mut history =
        recent().unwrap_or_else(|e| vec![Control::info("sys/history/error", "本机更新事件", e)]);
    if history.is_empty() {
        history.push(Control::info(
            "sys/history/empty",
            "本机更新事件",
            "未找到可显示的安装记录",
        ));
    }
    rows.push(Control::info(
        "sys/update/latest",
        "最近安装事件",
        &history[0].detail,
    ));
    rows.push(Control::info(
        "sys/update/source",
        "数据来源",
        "安装记录来自本机 Windows 更新日志，可能包含应用更新。",
    ));
    rows.append(&mut history);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_progress_has_no_action_and_finishes_with_results() {
        let mut state = ComUpdateState::default();
        assert_eq!(check_rows(&state)[0].max, 1);
        state.started = Some(std::time::Instant::now());
        let pending = check_rows(&state);
        assert_eq!(pending[0].max, pending[0].min);
        state.started = None;
        state.items.push(("sample".into(), true));
        let done = check_rows(&state);
        assert_eq!(done.len(), 2);
        assert_eq!(done[1].detail, "可选更新");
    }
    #[test]
    fn event_titles_and_results() {
        let xml = r#"<EventID>19</EventID><TimeCreated SystemTime='2026-12-15T11:32:00Z'/><Data Name='updateTitle'>A &amp; B</Data>"#;
        assert_eq!(
            parse(xml),
            Some(("安装成功", "2026-12-15 11:32".into(), "A & B".into()))
        );
        assert_eq!(parse(&xml.replace("19", "20")).unwrap().0, "安装失败");
        assert!(parse(&xml.replace("19", "43")).is_none());
        assert!(parse("").is_none());
    }
}

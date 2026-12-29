//! 打包应用激活反馈。仅处理由本进程发起、已校验的应用标识。
use platform_win32::WindowsNotificationItem;
use std::sync::{
    Mutex,
    atomic::{AtomicIsize, AtomicU64, Ordering},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::PostMessageW,
};
static MAILBOX: AtomicIsize = AtomicIsize::new(0);
static SERIAL: AtomicU64 = AtomicU64::new(1);
static RESULTS: Mutex<Vec<Outcome>> = Mutex::new(Vec::new());
const LIMIT: usize = 8;
pub(crate) struct Outcome {
    pub id: String,
    pub error: Option<u32>,
}

pub(crate) fn bind(hwnd: isize) {
    MAILBOX.store(hwnd, Ordering::Release);
}

fn put(queue: &mut Vec<Outcome>, event: Outcome) {
    queue.retain(|prev| !prev.id.eq_ignore_ascii_case(&event.id));
    if queue.len() >= LIMIT {
        queue.remove(0);
    }
    queue.push(event);
}

pub(crate) fn report(path: &str, error: Option<u32>) {
    let Some(id) = platform_win32::apps_index::packaged_id(path) else {
        return;
    };
    let raw = MAILBOX.load(Ordering::Acquire);
    if raw == 0 {
        return;
    }
    if let Ok(mut list) = RESULTS.lock() {
        put(
            &mut list,
            Outcome {
                id: id.into(),
                error,
            },
        );
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(raw as *mut _)),
            platform_win32::WM_SHELL_WAKE_IMMEDIATE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub(crate) fn drain() -> Vec<Outcome> {
    RESULTS
        .lock()
        .map(|mut list| std::mem::take(&mut *list))
        .unwrap_or_default()
}

pub(crate) fn is_settings(id: &str) -> bool {
    id.eq_ignore_ascii_case(
        "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
    )
}

pub(crate) fn actions() -> Vec<String> {
    vec!["重试".into(), "打开 Luma 设置".into()]
}

pub(crate) fn retry_path(
    cards: &[WindowsNotificationItem],
    id: u64,
    version: u64,
    source: &str,
) -> Option<String> {
    let card = cards.iter().find(|n| {
        n.id == id && n.content_hash == version && n.source_id.eq_ignore_ascii_case(source)
    })?;
    let path = format!(r"shell:AppsFolder\{}", card.source_id);
    platform_win32::apps_index::packaged_id(&path)?;
    Some(path)
}

fn reason(hr: u32) -> &'static str {
    match hr {
        0x87B20C15 => "当前桌面未能激活应用",
        0x80070005 => "系统拒绝访问",
        0x80270254 | 0x80070490 | 0x80070002 | 0x80040154 => "未找到应用注册信息",
        0x80270257 => "应用管理服务尚未运行",
        0x80040904 => "应用未能恢复原窗口，请关闭旧窗口后重试",
        0x800703E5 => "Windows 仍在处理上次请求，请稍后再试",
        0x800700AA => "系统启动请求繁忙，请稍后重试",
        0x800705B4 => "窗口服务未及时响应，请稍后重试",
        0x8027025A => "应用启动超时，请稍后检查",
        0x8027025B => "系统未能执行应用",
        0x8027025C | 0x8027025D => "应用许可证不可用",
        0x800704C7 => "系统取消了启动",
        0x80070422 => "所需的系统服务已禁用",
        0x800706BA => "系统启动服务暂不可用",
        _ => "Windows 未能启动应用",
    }
}

fn activation_reason(hr: u32, host: platform_win32::takeover::AppHost) -> &'static str {
    use platform_win32::takeover::AppHost;
    match (hr, host) {
        (0x800705B4, AppHost::Unresponsive) => "应用兼容服务暂未响应，请稍后重试",
        (0x87B20C15 | 0x80270257, AppHost::Unsupported) => "当前 Windows 版本未适配完全接管的应用兼容服务",
        (0x87B20C15 | 0x80270257, AppHost::Stopped) => "应用兼容服务未运行，请查看桌面接管设置",
        _ => reason(hr),
    }
}

pub(crate) fn apply(
    cards: &mut Vec<WindowsNotificationItem>,
    event: Outcome,
    name: Option<&str>,
) -> Option<WindowsNotificationItem> {
    cards.retain(|item| !item.source_id.eq_ignore_ascii_case(&event.id));
    let hr = event.error?;
    let key = 0xFFF1_0000_0000_0000 | SERIAL.fetch_add(1, Ordering::Relaxed);
    let family = event.id.split_once('!').map_or("", |p| p.0);
    let fallback = family.rsplit_once('_').map_or(family, |p| p.0);
    let title = name.filter(|s| !s.trim().is_empty()).unwrap_or(fallback);
    let detail = activation_reason(hr, crate::uwp_session::status());
    let body = if is_settings(&event.id) {
        format!("{detail}（0x{hr:08X}）")
    } else {
        format!("{detail}（0x{hr:08X}）\n点击重试")
    };
    let item = WindowsNotificationItem {
        id: key,
        content_hash: key,
        arrival_time: 0,
        app_name: "Luma 桌面".into(),
        title: format!("未能打开 {title}"),
        body,
        source_id: event.id,
        launch_uri: None,
    };
    cards.insert(0, item.clone());
    cards.truncate(LIMIT);
    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result(n: usize, hr: Option<u32>) -> Outcome {
        Outcome {
            id: format!("Demo{n}_123!App"),
            error: hr,
        }
    }
    #[test]
    fn retry_requires_current_local_card() {
        let mut cards = Vec::new();
        let n = apply(&mut cards, result(1, Some(0x800705B4)), None).unwrap();
        assert_eq!(
            retry_path(&cards, n.id, n.content_hash, &n.source_id).as_deref(),
            Some(r"shell:AppsFolder\Demo1_123!App")
        );
        assert!(retry_path(&cards, n.id, n.content_hash, "other").is_none());
        assert!(retry_path(&cards, n.id + 1, n.content_hash, &n.source_id).is_none());
        assert!(retry_path(&cards, n.id, n.content_hash + 1, &n.source_id).is_none());
        apply(&mut cards, result(1, None), None);
        assert!(retry_path(&cards, n.id, n.content_hash, &n.source_id).is_none());
    }
    #[test]
    fn host_errors_do_not_mask_registration_or_permission_errors() {
        use platform_win32::takeover::AppHost;
        for hr in [0x80070005, 0x80040154, 0x800705B4] {
            assert_eq!(activation_reason(hr, AppHost::Unsupported), reason(hr));
        }
        assert!(activation_reason(0x87B20C15, AppHost::Unsupported).contains("未适配"));
        assert!(activation_reason(0x800705B4, AppHost::Unresponsive).contains("暂未响应"));
        assert_eq!(activation_reason(0x80070005, AppHost::Unresponsive), reason(0x80070005));
        assert_eq!(activation_reason(0x87B20C15, AppHost::Ready), reason(0x87B20C15));
    }
    #[test]
    fn settings_only() {
        let name =
            "Windows.ImmersiveControlPanel_cw5n1h2txyewy!Microsoft.Windows.ImmersiveControlPanel";
        assert!(is_settings(name));
        assert!(!is_settings(&format!("{name}.fake")));
        assert!(!is_settings("Microsoft.WindowsStore_8wekyb3d8bbwe!App"));
    }
    #[test]
    fn last_result_only() {
        let mut q = vec![];
        for n in 0..10 {
            put(&mut q, result(n, Some(0x80070005)))
        }
        put(&mut q, result(7, None));
        assert_eq!(q.len(), 8);
        assert!(q.last().unwrap().error.is_none());
        assert!(!q.iter().any(|v| v.id == "Demo0_123!App"));
    }
    #[test]
    fn retry_target_and_success() {
        let mut cards = vec![];
        let first = apply(&mut cards, result(0, Some(0x87B20C15)), Some("测试应用")).unwrap();
        assert!(first.title.contains("测试应用") && first.body.contains("0x87B20C15"));
        let next = apply(&mut cards, result(0, Some(0x80070005)), None).unwrap();
        assert_eq!(cards.len(), 1);
        assert_ne!(first.id, next.id);
        assert!(next.body.contains("拒绝访问"));
        apply(&mut cards, result(0, None), None);
        assert!(cards.is_empty());
    }
}

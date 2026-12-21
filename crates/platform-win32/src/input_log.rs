use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_ENABLED: AtomicBool = AtomicBool::new(true);
static LOG_TX: OnceLock<SyncSender<String>> = OnceLock::new();

const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

pub fn input_log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("LumaShell").join("shell-input.log")
}

pub fn set_input_log_enabled(enabled: bool) {
    let env_off = std::env::var("LUMA_INPUT_LOG")
        .ok()
        .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false"));
    LOG_ENABLED.store(enabled && !env_off, Ordering::Release);
}

pub fn is_input_log_enabled() -> bool {
    LOG_ENABLED.load(Ordering::Acquire)
}

fn ensure_logger() -> &'static SyncSender<String> {
    LOG_TX.get_or_init(|| {
        let env_off = std::env::var("LUMA_INPUT_LOG")
            .ok()
            .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false"));
        if env_off {
            LOG_ENABLED.store(false, Ordering::Release);
        }
        let (tx, rx) = mpsc::sync_channel::<String>(2048);
        let _ = std::thread::Builder::new()
            .name("luma-input-log".to_string())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                    };
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                let path = input_log_path();
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let mut file: Option<File> = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .ok();
                let mut written_bytes: u64 =
                    file.as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len()).unwrap_or(0);

                while let Ok(first) = rx.recv() {
                    let mut batch = String::with_capacity(1024);
                    batch.push_str(&first);
                    batch.push('\n');
                    while let Ok(more) = rx.try_recv() {
                        batch.push_str(&more);
                        batch.push('\n');
                        if batch.len() >= 32 * 1024 {
                            break;
                        }
                    }
                    if written_bytes > MAX_LOG_BYTES {
                        drop(file.take());
                        let backup = path.with_extension("log.1");
                        let _ = std::fs::rename(&path, backup);
                        file = OpenOptions::new()
                            .create(true)
                            .write(true)
                            .truncate(true)
                            .open(&path)
                            .ok();
                        written_bytes = 0;
                    }
                    if let Some(ref mut f) = file {
                        let bytes = batch.as_bytes();
                        if f.write_all(bytes).is_ok() {
                            written_bytes = written_bytes.saturating_add(bytes.len() as u64);
                            let _ = f.flush();
                        }
                    }
                }
            });
        tx
    })
}

/// Non-blocking, lock-free-path diagnostic log write for input hooks, timers, watchdog, and frame stalls.
/// Never blocks the caller (drops excess messages if the 2048-slot channel is full).
pub fn log_input_event(category: &str, detail: &str) {
    if !is_input_log_enabled() {
        return;
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();
    let line = format!("{ms} [pid={pid}] [{category}] {detail}");
    let _ = ensure_logger().try_send(line);
}

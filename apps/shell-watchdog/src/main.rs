//! Independent, lightweight crash & deadlock watchdog (`shell-watchdog`).
//! - Receives an inheritable host process HANDLE (`--host-handle`) — never a raw un-duplicated handle.
//! - Registers the global emergency escape hotkey (`Ctrl + Alt + Q`) inside the watchdog process
//!   so it stays responsive even when `shell-host` UI thread deadlocks.
//! - Runs a low-frequency (5s) deadlock check via `IsHungAppWindow` + `SendMessageTimeoutW`.
//! - Restores `OriginalShellState` idempotently in Hybrid mode, or launches `explorer.exe` in Pure mode.

#![cfg_attr(all(windows, not(test), not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod heartbeat;
#[cfg(any(windows, test))]
mod session;
#[cfg(windows)]
mod session_win;

use platform_win32::{RecoveryStore, log_input_event};
use shell_protocol::ShellHostMode;
use std::path::PathBuf;

#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
struct WatchdogArgs {
    host_handle: usize,
    ready_event: usize,
    host_hwnd: isize,
    mode: ShellHostMode,
    recovery_path: PathBuf,
}

fn parse_args() -> WatchdogArgs {
    let mut args = std::env::args().skip(1);
    let mut host_handle = 0usize;
    let mut ready_event = 0usize;
    let mut host_hwnd = 0isize;
    let mut mode = ShellHostMode::Hybrid;
    let mut recovery_path = RecoveryStore::default_path();

    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--ready-event" => {
                ready_event = args.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            "--host-handle" => {
                if let Some(v) = args.next() {
                    host_handle = v.parse().unwrap_or(0);
                }
            }
            "--host-hwnd" => {
                if let Some(v) = args.next() {
                    host_hwnd = v.parse().unwrap_or(0);
                }
            }
            "--mode" => {
                if let Some(v) = args.next() {
                    mode = if v == "pure" {
                        ShellHostMode::ExperimentalPure
                    } else {
                        ShellHostMode::Hybrid
                    };
                }
            }
            "--recovery-file" => {
                if let Some(v) = args.next() {
                    recovery_path = PathBuf::from(v);
                }
            }
            _ => {}
        }
    }

    WatchdogArgs {
        host_handle,
        ready_event,
        host_hwnd,
        mode,
        recovery_path,
    }
}

#[cfg(windows)]
fn run_watchdog(cfg: WatchdogArgs) {
    use heartbeat::{Heartbeat, PROBE_MS, timeout_evidence};
    use std::ffi::c_void;
    use std::time::Instant;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
    use windows::Win32::Foundation::{ERROR_SUCCESS, GetLastError, SetLastError, WAIT_FAILED};
    use windows::Win32::System::Threading::{
        GetProcessId, SetEvent, TerminateProcess, WaitForSingleObject,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsHungAppWindow, MSG, MsgWaitForMultipleObjects, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT, SMTO_NORMAL, SendMessageTimeoutW, WM_HOTKEY, WM_NULL,
    };

    const EMERGENCY_HOTKEY_ID: i32 = 1;
    const VK_Q: u32 = 0x51;

    let store = RecoveryStore::new(&cfg.recovery_path);
    let host_handle = HANDLE(cfg.host_handle as *mut c_void);

    unsafe {
        let host_pid = GetProcessId(host_handle);
        if host_pid == 0 || host_pid == std::process::id() {
            tracing::error!("Invalid host process handle");
            return;
        }
        if let Err(e) = RegisterHotKey(
            None,
            EMERGENCY_HOTKEY_ID,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_Q,
        ) {
            tracing::warn!("Watchdog failed to register Ctrl+Alt+Q hotkey: {e:?}");
            // 紧急退出键不可用时不发送就绪信号，保留系统桌面。
            if cfg.ready_event != 0 {
                log_input_event("watchdog", "emergency_hotkey_unavailable");
                let _ = CloseHandle(HANDLE(cfg.ready_event as *mut c_void));
                let _ = CloseHandle(host_handle);
                return;
            }
        }

        if cfg.ready_event != 0 {
            let ready = HANDLE(cfg.ready_event as *mut c_void);
            let mut owner = 0;
            let hwnd = HWND(cfg.host_hwnd as *mut c_void);
            let matched =
                GetWindowThreadProcessId(hwnd, Some(&mut owner)) != 0 && owner == host_pid;
            if matched { platform_win32::top_strip::listen(hwnd); }
            let signaled = matched && SetEvent(ready).is_ok();
            let _ = CloseHandle(ready);
            if !signaled {
                let _ = UnregisterHotKey(None, EMERGENCY_HOTKEY_ID);
                let _ = CloseHandle(host_handle);
                return;
            }
            log_input_event("watchdog", "guard_ready");
        }

        let mut emergency_triggered = false;
        let mut monitor = Heartbeat::new(Instant::now());
        let mut strip = platform_win32::top_strip::Lease::default();

        loop {
            let handles = [host_handle];
            let wait_res = MsgWaitForMultipleObjects(
                Some(&handles),
                false,
                monitor.wait_ms(Instant::now()),
                QS_ALLINPUT,
            );
            if wait_res == WAIT_FAILED {
                tracing::error!("Watchdog wait failed: {:?}", GetLastError());
                let _ = UnregisterHotKey(None, EMERGENCY_HOTKEY_ID);
                let _ = CloseHandle(host_handle);
                return;
            }
            if wait_res == WAIT_OBJECT_0 {
                tracing::info!("shell-host exited; checking recovery state");
                break;
            }

            // Drain any pending WM_HOTKEY messages.
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == platform_win32::top_strip::UPDATE {
                    strip.sync(HWND(cfg.host_hwnd as *mut c_void), host_pid);
                }
                if msg.message == WM_HOTKEY && msg.wParam.0 == EMERGENCY_HOTKEY_ID as usize {
                    tracing::warn!("Emergency Ctrl+Alt+Q triggered in watchdog! Terminating host.");
                    emergency_triggered = true;
                    if !host_handle.0.is_null() {
                        if let Err(e) = TerminateProcess(host_handle, session::HOTKEY_EXIT) {
                            tracing::error!("TerminateProcess(emergency) failed: {e}");
                        }
                        let w = WaitForSingleObject(host_handle, 2_000);
                        tracing::info!("WaitForSingleObject(emergency) returned {:?}", w);
                    }
                    break;
                }
            }
            if emergency_triggered {
                break;
            }

            if cfg.host_hwnd == 0 || monitor.wait_ms(Instant::now()) > 0 {
                if cfg.host_hwnd == 0 {
                    monitor.record(Instant::now(), false);
                }
                continue;
            }
            let hwnd = HWND(cfg.host_hwnd as *mut c_void);
            let mut owner = 0;
            let tid = GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if tid == 0 || owner != host_pid {
                monitor.record(Instant::now(), false);
                continue;
            }
            let hung_api = IsHungAppWindow(hwnd).as_bool();
            let start = Instant::now();
            SetLastError(ERROR_SUCCESS);
            let failed = SendMessageTimeoutW(
                hwnd,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                PROBE_MS,
                None,
            )
            .0 == 0;
            let error = if failed { GetLastError().0 } else { 0 };
            let now = Instant::now();
            let elapsed = now.duration_since(start);
            let timed_out = timeout_evidence(hung_api, failed, error, elapsed);
            let state = if timed_out {
                "hung"
            } else if failed {
                "inconclusive"
            } else if monitor.failures() > 0 {
                "recovered"
            } else {
                "ok"
            };
            let terminate = monitor.record(now, timed_out);
            log_input_event(
                "watchdog",
                &format!(
                    "heartbeat_{state} hung_api={hung_api} timeout_failed={failed} probe_ms={} error={error} tid={tid} consecutive={} stalled_ms={}",
                    elapsed.as_millis(),
                    monitor.failures(),
                    monitor.stalled_ms(now)
                ),
            );
            if terminate
                && GetWindowThreadProcessId(hwnd, Some(&mut owner)) == tid
                && owner == host_pid
                && IsHungAppWindow(hwnd).as_bool()
            {
                log_input_event("watchdog", "sustained_timeout_terminating_host");
                if let Err(e) = TerminateProcess(host_handle, 2) {
                    tracing::error!("TerminateProcess(deadlock) failed: {e}");
                }
                if WaitForSingleObject(host_handle, 2_000) == WAIT_OBJECT_0 {
                    break;
                }
                monitor = Heartbeat::new(Instant::now());
            }
        }

        let _ = UnregisterHotKey(None, EMERGENCY_HOTKEY_ID);
        if !host_handle.0.is_null() {
            let _ = CloseHandle(host_handle);
        }
    }

    // If recovery_state.json still exists, host did NOT exit cleanly -> perform lossless recovery.
    // Never clear the recovery snapshot until AFTER the final delayed restoration pass finishes!
    match store.load_scoped() {
        Ok(Some(snap)) => {
            tracing::warn!("Unclean host exit detected; executing lossless idempotent recovery");
            let restored_ok = match cfg.mode {
                ShellHostMode::Hybrid => {
                    let ok1 = platform_win32::win32_impl::restore_scoped(&snap);
                    std::thread::sleep(std::time::Duration::from_millis(320));
                    let ok2 = platform_win32::win32_impl::restore_scoped(&snap);
                    ok1 && ok2
                }
                ShellHostMode::ExperimentalPure => {
                    let recovered = session_win::fallback() == 0;
                    let ok1 = platform_win32::win32_impl::restore_scoped(&snap);
                    std::thread::sleep(std::time::Duration::from_millis(450));
                    let ok2 = platform_win32::win32_impl::restore_scoped(&snap);
                    recovered && ok1 && ok2
                }
            };
            if restored_ok {
                if let Err(e) = store.clear() {
                    tracing::error!("Failed to clear recovery snapshot after restoration: {e}");
                }
            } else {
                tracing::error!(
                    "Restoration reported errors; keeping recovery snapshot on disk for retry"
                );
            }
        }
        Ok(None) => {
            tracing::info!("shell-host exited cleanly; no recovery needed");
        }
        Err(e) => {
            tracing::error!("Failed to read recovery snapshot (preserving file on disk): {e}");
        }
    }
}

#[cfg(not(windows))]
fn run_watchdog(cfg: WatchdogArgs) {
    println!("shell-watchdog is Windows-only. Parsed args: {cfg:?}");
}

fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    #[cfg(windows)]
    if let Some(code) = session_win::dispatch() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if let Err(e) = platform_win32::win32_impl::verify_or_enable_dpi_awareness() {
        tracing::warn!("TopStrip DPI awareness unavailable {e:?}");
    }
    let cfg = parse_args();
    run_watchdog(cfg);
}

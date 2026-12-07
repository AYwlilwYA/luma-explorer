//! Independent, lightweight crash & deadlock watchdog (`shell-watchdog`).
//! - Receives an inheritable host process HANDLE (`--host-handle`) — never a raw un-duplicated handle.
//! - Registers the global emergency escape hotkey (`Ctrl + Alt + Q`) inside the watchdog process
//!   so it stays responsive even when `shell-host` UI thread deadlocks.
//! - Runs a low-frequency (5s) deadlock check via `IsHungAppWindow` + `SendMessageTimeoutW`.
//! - Restores `OriginalShellState` idempotently in Hybrid mode, or launches `explorer.exe` in Pure mode.

use platform_win32::RecoveryStore;
use shell_protocol::ShellHostMode;
use std::path::PathBuf;

#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
struct WatchdogArgs {
    host_handle: usize,
    host_hwnd: isize,
    mode: ShellHostMode,
    recovery_path: PathBuf,
}

fn parse_args() -> WatchdogArgs {
    let mut args = std::env::args().skip(1);
    let mut host_handle = 0usize;
    let mut host_hwnd = 0isize;
    let mut mode = ShellHostMode::Hybrid;
    let mut recovery_path = RecoveryStore::default_path();

    while let Some(flag) = args.next() {
        match flag.as_str() {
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
        host_hwnd,
        mode,
        recovery_path,
    }
}

#[cfg(windows)]
fn run_watchdog(cfg: WatchdogArgs) {
    use std::ffi::c_void;
    use std::process::Command;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
    use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        IsHungAppWindow, IsWindow, MsgWaitForMultipleObjects, PeekMessageW, SendMessageTimeoutW,
        MSG, PM_REMOVE, QS_ALLINPUT, SMTO_ABORTIFHUNG, WM_HOTKEY, WM_NULL,
    };

    const EMERGENCY_HOTKEY_ID: i32 = 1;
    const VK_Q: u32 = 0x51;
    const HUNG_CHECK_INTERVAL_MS: u32 = 5_000;

    let store = RecoveryStore::new(&cfg.recovery_path);
    let host_handle = HANDLE(cfg.host_handle as *mut c_void);

    unsafe {
        if let Err(e) = RegisterHotKey(None, EMERGENCY_HOTKEY_ID, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_Q) {
            tracing::warn!("Watchdog failed to register Ctrl+Alt+Q hotkey: {e:?}");
        }

        let mut emergency_triggered = false;
        let mut hung_strikes = 0u32;

        loop {
            let handles = [host_handle];
            let wait_res = if !host_handle.0.is_null() {
                MsgWaitForMultipleObjects(Some(&handles), false, HUNG_CHECK_INTERVAL_MS, QS_ALLINPUT)
            } else {
                MsgWaitForMultipleObjects(None, false, HUNG_CHECK_INTERVAL_MS, QS_ALLINPUT)
            };

            if !host_handle.0.is_null() && wait_res == WAIT_OBJECT_0 {
                tracing::info!("shell-host exited; checking recovery state");
                break;
            }

            // Drain any pending WM_HOTKEY messages.
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_HOTKEY && msg.wParam.0 == EMERGENCY_HOTKEY_ID as usize {
                    tracing::warn!("Emergency Ctrl+Alt+Q triggered in watchdog! Terminating host.");
                    emergency_triggered = true;
                    if !host_handle.0.is_null() {
                        if let Err(e) = TerminateProcess(host_handle, 1) {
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

            // Low-frequency deadlock detection (every 5s).
            if cfg.host_hwnd != 0 {
                let hwnd = HWND(cfg.host_hwnd as *mut c_void);
                if !IsWindow(Some(hwnd)).as_bool() {
                    hung_strikes = 0;
                    continue;
                }
                let mut res = 0usize;
                let hung_api = IsHungAppWindow(hwnd).as_bool();
                let timeout_failed = SendMessageTimeoutW(
                    hwnd,
                    WM_NULL,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    2_000,
                    Some(&mut res),
                )
                .0 == 0;
                if hung_api && timeout_failed {
                    hung_strikes += 1;
                    tracing::warn!("shell-host appears deadlocked (strike {hung_strikes}/2)");
                    if hung_strikes >= 2 {
                        tracing::error!("Confirmed host deadlock; terminating and restoring desktop");
                        if !host_handle.0.is_null() {
                            if let Err(e) = TerminateProcess(host_handle, 2) {
                                tracing::error!("TerminateProcess(deadlock) failed: {e}");
                            }
                            let w = WaitForSingleObject(host_handle, 2_000);
                            tracing::info!("WaitForSingleObject(deadlock) returned {:?}", w);
                        }
                        break;
                    }
                } else {
                    hung_strikes = 0;
                }
            }
        }

        let _ = UnregisterHotKey(None, EMERGENCY_HOTKEY_ID);
        if !host_handle.0.is_null() {
            let _ = CloseHandle(host_handle);
        }
    }

    // If recovery_state.json still exists, host did NOT exit cleanly -> perform lossless recovery.
    // Never clear the recovery snapshot until AFTER the final delayed restoration pass finishes!
    match store.load() {
        Ok(Some(snap)) => {
            tracing::warn!("Unclean host exit detected; executing lossless idempotent recovery");
            let restored_ok = match cfg.mode {
                ShellHostMode::Hybrid => {
                    let ok1 = platform_win32::restore_original_shell_state(&snap);
                    std::thread::sleep(std::time::Duration::from_millis(320));
                    let ok2 = platform_win32::restore_original_shell_state(&snap);
                    ok1 && ok2
                }
                ShellHostMode::ExperimentalPure => {
                    // Stage 2 fallback: launch explorer.exe so user is never trapped on a black screen.
                    if let Err(e) = Command::new("explorer.exe").spawn() {
                        tracing::error!("Failed to spawn explorer.exe during recovery: {e}");
                    }
                    let ok1 = platform_win32::restore_original_shell_state(&snap);
                    std::thread::sleep(std::time::Duration::from_millis(450));
                    let ok2 = platform_win32::restore_original_shell_state(&snap);
                    ok1 && ok2
                }
            };
            if restored_ok {
                if let Err(e) = store.clear() {
                    tracing::error!("Failed to clear recovery snapshot after restoration: {e}");
                }
            } else {
                tracing::error!("Restoration reported errors; keeping recovery snapshot on disk for retry");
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
    let cfg = parse_args();
    run_watchdog(cfg);
}

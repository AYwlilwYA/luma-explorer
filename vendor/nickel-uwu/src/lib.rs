//! 仅在独立桌面子进程中运行。启动前校验系统版本和桌面所有权。
#![cfg(windows)]
mod auto_present;
mod controller;
mod fallback_band1;
mod presentation_callbacks;
mod shell_window;
mod symbols;
mod wrapper_inspect;
use windows::Win32::{System::Com::*, UI::HiDpi::*, UI::WindowsAndMessaging::*};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub fn run(ready: impl FnOnce(), stop: impl Fn() -> bool) -> Result<(), String> {
    if stop() || !unsafe { GetShellWindow() }.is_invalid() {
        return Err("busy".into());
    }
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
        .map_err(|_| "dpi")?;
    symbols::prepare()?;
    let mut presenter = auto_present::AutoPresent::new();
    let shell = shell_window::ShellWindowGuard::register().ok_or("shell_window")?;
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .map_err(|_| "com")?;
    let _apartment = Apartment;
    let _desktop = fallback_band1::FallbackBandRedirect::install().map_err(|_| "desktop")?;
    let _controller = controller::start_immersive_shell_controller(false, false, true)
        .map_err(|_| "controller")?;
    let timer = unsafe { SetTimer(Some(shell.window), 0x71, 250, None) };
    if timer == 0 {
        return Err("timer".into());
    }
    let mut first_pump = Some(ready);
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.hwnd == shell.window && msg.message == WM_TIMER && msg.wParam.0 == timer {
            if stop() || unsafe { GetShellWindow() } != shell.window {
                break;
            }
            presenter.tick();
            // 控制器返回时消息队列可能还没开始处理内容窗口。
            if let Some(publish) = first_pump.take() {
                if stop() || unsafe { GetShellWindow() } != shell.window {
                    break;
                }
                publish();
            }
        } else {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    unsafe {
        let _ = KillTimer(Some(shell.window), timer);
    }
    Ok(())
}

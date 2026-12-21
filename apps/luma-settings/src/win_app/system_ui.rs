use std::time::Duration;
use windows::{
    Win32::{
        Foundation::CloseHandle,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Shell::ShellExecuteW,
            WindowsAndMessaging::{FindWindowW, IsIconic, IsWindowVisible, SW_SHOWNORMAL},
        },
    },
    core::{BSTR, PCWSTR, PWSTR, w},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SystemUi {
    Native(super::NativeTarget),
    AddDevice,
    Devices,
}

impl SystemUi {
    fn uri(self) -> PCWSTR {
        match self {
            Self::Native(t) => t.uri(),
            Self::AddDevice | Self::Devices => w!("ms-settings:bluetooth"),
        }
    }
    pub(super) fn open(self) -> Result<(), String> {
        let target = match self {
            Self::Native(t) => Some(t),
            _ => None,
        };
        if target.is_some_and(|t| t.try_classic()) {
            return Ok(());
        }
        let instance =
            unsafe { ShellExecuteW(None, w!("open"), self.uri(), None, None, SW_SHOWNORMAL) };
        if instance.0 as isize <= 32 {
            return Err("无法打开 Windows 设置，请检查系统设置应用".into());
        }
        if matches!(self, Self::AddDevice) {
            std::thread::Builder::new()
                .name("luma-settings-system-ui".into())
                .spawn(move || {
                    if !self.reveal() {
                        eprintln!("luma-settings: {self:?} 仅打开系统页面，未识别到可用的展开控件");
                    }
                })
                .map_err(|_| "请在 Windows 设置中手动展开此项")?;
        }
        Ok(())
    }
    fn reveal(self) -> bool {
        unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return false;
            }
            let result = (|| {
                let Ok(ui): windows::core::Result<IUIAutomation> =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                else {
                    return false;
                };
                for delay in [380, 220, 280, 340, 420, 520, 600, 720] {
                    std::thread::sleep(Duration::from_millis(delay));
                    let Ok(hwnd) = FindWindowW(w!("ApplicationFrameWindow"), w!("设置")) else {
                        continue;
                    };
                    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                        continue;
                    }
                    let Ok(root) = ui.ElementFromHandle(hwnd) else {
                        continue;
                    };
                    if let Ok(control) = self.control(&ui, &root) {
                        if !trusted(&control) {
                            continue;
                        }
                        return match self {
                            Self::AddDevice => control
                                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(
                                    UIA_InvokePatternId,
                                )
                                .is_ok_and(|p| p.Invoke().is_ok()),
                            _ => false,
                        };
                    }
                }
                false
            })();
            CoUninitialize();
            result
        }
    }
    fn control(
        self,
        ui: &IUIAutomation,
        root: &IUIAutomationElement,
    ) -> windows::core::Result<IUIAutomationElement> {
        unsafe {
            let prop =
                |id, value: &str| ui.CreatePropertyCondition(id, &VARIANT::from(BSTR::from(value)));
            let find = |parent: &IUIAutomationElement, prop1, prop2| {
                parent.FindFirst(
                    TreeScope_Descendants,
                    &ui.CreateAndCondition(&prop1, &prop2)?,
                )
            };
            match self {
                Self::AddDevice => find(
                    root,
                    prop(
                        UIA_AutomationIdPropertyId,
                        "SystemSettings_Device_Discovery_Button",
                    )?,
                    prop(UIA_NamePropertyId, "添加设备")?,
                ),
                _ => unreachable!(),
            }
        }
    }
}

fn trusted(control: &IUIAutomationElement) -> bool {
    unsafe {
        if control.CurrentIsOffscreen().is_ok_and(|b| !b.as_bool())
            && control.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
            && let Ok(pid) = control.CurrentProcessId()
            && let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32)
        {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let result = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(handle);
            if result.is_ok()
                && let Ok(windir) = std::env::var("SystemRoot")
            {
                let actual = String::from_utf16_lossy(&buf[..len as usize]);
                return actual.eq_ignore_ascii_case(&format!(
                    r"{windir}\ImmersiveControlPanel\SystemSettings.exe"
                ));
            }
        }
        false
    }
}

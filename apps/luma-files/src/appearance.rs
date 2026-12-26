use shell_protocol::ThemeMode;
use std::sync::atomic::{AtomicBool, Ordering};
static DARK: AtomicBool = AtomicBool::new(true);

pub fn palette() -> luma_ui::LumaPalette {
    luma_ui::LumaPalette::for_dark_mode(DARK.load(Ordering::Relaxed))
}

fn resolve(mode: ThemeMode, light: bool) -> bool {
    mode == ThemeMode::Dark || (mode == ThemeMode::System && !light)
}

pub fn reload() {
    let Some(dir) = std::env::var_os("APPDATA") else {
        return;
    };
    let path = std::path::PathBuf::from(dir).join("LumaShell/config.json");
    let mode = match std::fs::read(path) {
        Ok(raw) => {
            let Ok(json) = serde_json::from_slice::<serde_json::Value>(&raw) else {
                return;
            };
            serde_json::from_value(json["theme_mode"].clone()).unwrap_or_default()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ThemeMode::default(),
        Err(_) => return,
    };
    DARK.store(
        resolve(mode, mode == ThemeMode::System && system_light()),
        Ordering::Relaxed,
    );
}

#[test]
fn explicit_mode_overrides_system() {
    for light in [true, false] {
        assert_eq!(resolve(ThemeMode::System, light), !light);
        assert!(!resolve(ThemeMode::Light, light));
        assert!(resolve(ThemeMode::Dark, light));
    }
}

fn system_light() -> bool {
    use windows::Win32::System::Registry::*;
    use windows::core::w;
    for key in [w!("SystemUsesLightTheme"), w!("AppsUseLightTheme")] {
        let mut value = 0u32;
        let mut len = 4;
        if unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                key,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut len),
            )
        }
        .is_ok()
        {
            return value != 0;
        }
    }
    false
}

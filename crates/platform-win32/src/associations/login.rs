use super::{Registry, UserKey, Value, string_value, wide};
use std::path::Path;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "LumaDesktop";

fn command(base: &Path) -> Result<String, String> {
    let exe = base.join("shell-host.exe");
    let path = exe.to_str().ok_or("桌面路径无法编码")?;
    if !exe.is_absolute() || path.contains('"') || path.chars().any(char::is_control) {
        return Err("桌面路径无效".into());
    }
    Ok(format!(r#""{path}" --desktop-session --after-explorer"#))
}

pub(crate) fn registered(base: &Path) -> Result<bool, String> {
    Ok(UserKey(wide).get(RUN, NAME)? == string_value(&command(base)?))
}

fn write(db: &mut impl Registry, base: &Path, enabled: bool) -> Result<(), String> {
    let line = command(base)?;
    let expected = string_value(&line);
    let current = db.get(RUN, NAME)?;
    if current.is_some() && current != expected {
        if enabled {
            return Err("登录启动项已由其他安装管理，保留原值".into());
        }
        return Ok(());
    }
    if enabled && line.encode_utf16().count() > 260 {
        return Err("安装路径过长，无法添加登录启动项".into());
    }
    let wanted: Option<Value> = if enabled { expected } else { None };
    if current != wanted {
        db.set(RUN, NAME, wanted.as_ref())?;
        if db.get(RUN, NAME)? != wanted {
            return Err("登录启动项未通过回读，请刷新重试".into());
        }
    }
    Ok(())
}

pub(crate) fn set(base: &Path, enabled: bool) -> Result<(), String> {
    if enabled {
        for name in ["shell-host.exe", "tray-bridge.exe", "shell-watchdog.exe"] {
            if !base.join(name).is_file() {
                return Err(format!("缺少 {name}"));
            }
        }
    }
    let result = write(&mut UserKey(wide), base, enabled);
    crate::log_input_event(
        "takeover",
        &format!("hybrid_login enabled={enabled} verified={}", result.is_ok()),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake(Option<Value>, bool);
    impl Registry for Fake {
        fn get(&self, k: &str, v: &str) -> Result<Option<Value>, String> {
            assert_eq!((k, v), (RUN, NAME));
            Ok(self.0.clone())
        }
        fn set(&mut self, _: &str, _: &str, value: Option<&Value>) -> Result<(), String> {
            if !self.1 {
                self.0 = value.cloned();
            }
            Ok(())
        }
    }
    #[test]
    fn login_is_quoted_owned_and_reversible() {
        let a = Path::new(r"C:\Program Files\Luma 桌面");
        let b = Path::new(r"D:\Other");
        assert_eq!(
            command(a).unwrap(),
            r#""C:\Program Files\Luma 桌面\shell-host.exe" --desktop-session --after-explorer"#
        );
        let mut db = Fake::default();
        for _ in 0..2 {
            write(&mut db, a, true).unwrap();
        }
        assert!(write(&mut db, b, true).is_err());
        write(&mut db, b, false).unwrap();
        assert_eq!(db.0, string_value(&command(a).unwrap()));
        for _ in 0..2 {
            write(&mut db, a, false).unwrap();
        }
        assert!(db.0.is_none());
        db.1 = true;
        assert!(write(&mut db, a, true).is_err());
        assert!(write(&mut db, &a.join("长".repeat(240)), true).is_err());
    }
}

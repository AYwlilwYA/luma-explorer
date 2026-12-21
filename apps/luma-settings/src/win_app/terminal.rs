use super::{Action, Page, Row, Widget};
use luma_ui::terminal_fonts;
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::*,
};

const FONT_CHANGED: u32 = WM_APP + 0x44a;

fn path() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("LumaShell").join("terminal-v5.json"))
        .ok_or_else(|| "无法找到本机个人设置目录".into())
}

fn valid_family(name: &str) -> bool {
    name.encode_utf16().count() <= 128 && !name.chars().any(char::is_control)
}

fn decode(data: &[u8]) -> Result<Value, String> {
    let invalid = "终端配置无效，已保留原文件";
    let value: Value = serde_json::from_slice(data).map_err(|_| invalid)?;
    let obj = value.as_object().ok_or(invalid)?;
    if obj
        .get("font")
        .is_some_and(|v| !v.as_u64().is_some_and(|n| (10..=34).contains(&n)))
        || obj
            .get("scheme")
            .is_some_and(|v| !matches!(v.as_u64(), Some(0..=16)))
        || obj
            .get("history")
            .is_some_and(|v| !matches!(v.as_u64(), Some(0 | 128..=6000)))
        || obj
            .get("font_family")
            .is_some_and(|v| !v.as_str().is_some_and(valid_family))
        || ["blink", "bright_bold", "default_cmd", "confirm_paste"]
            .iter()
            .any(|k| obj.get(*k).is_some_and(|v| !v.is_boolean()))
    {
        return Err(invalid.into());
    }
    Ok(value)
}

fn read(p: &Path) -> Result<Value, String> {
    for source in [p.to_owned(), p.with_file_name("terminal-v4.json")] {
        match fs::symlink_metadata(&source) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() && meta.len() <= 65536 => {
                return decode(&fs::read(source).map_err(|_| "无法读取终端设置")?);
            }
            _ => return Err("终端设置无法读取或超出大小限制".into()),
        }
    }
    Ok(serde_json::json!({}))
}

fn persist(p: &Path, name: &str) -> Result<(), String> {
    let dir = p.parent().ok_or("设置目录不可用")?;
    fs::create_dir_all(dir).map_err(|_| "无法创建设置目录")?;
    let _guard = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(windows::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(p.with_extension("lock"))
        .map_err(|_| "终端设置正被占用或不可写，请重试")?;
    let mut data = read(p)?;
    data["font_family"] = Value::String(name.into());
    let encoded = serde_json::to_vec(&data).map_err(|_| "无法编码终端配置")?;
    if encoded.len() > 65536 {
        return Err("终端配置超出大小限制".into());
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = p.with_extension(format!("{}.{nonce}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|_| "无法创建临时文件")?;
    let written = f.write_all(&encoded).and_then(|_| f.sync_all());
    drop(f);
    written
        .and_then(|_| fs::rename(&tmp, p))
        .map_err(|_| "未保存，原设置仍有效".into())
}

unsafe extern "system" fn notify(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut class) };
    if n > 0
        && class[..n as usize]
            .iter()
            .copied()
            .eq("LumaTerminalWindow".encode_utf16())
    {
        let _ = unsafe { PostMessageW(Some(hwnd), FONT_CHANGED, WPARAM(0), LPARAM(0)) };
    }
    windows::core::BOOL(1)
}

pub(super) fn save(name: &str) -> Result<String, String> {
    if !valid_family(name)
        || (!name.is_empty() && !terminal_fonts::families().iter().any(|n| n == name))
    {
        return Err("该字体不可用，请重新选择".into());
    }
    persist(&path()?, name)?;
    let _ = unsafe { EnumWindows(Some(notify), LPARAM(0)) };
    Ok(format!(
        "已保存终端字体 · {}",
        terminal_fonts::resolve(name)
    ))
}

pub(super) fn rows() -> Vec<Row> {
    let tab = Page::Terminal.section();
    let data = match path().and_then(|p| read(&p)) {
        Ok(data) => data,
        Err(e) => return vec![Row::new(tab, "无法更改终端字体", e, Widget::Warning)],
    };
    let current = data["font_family"].as_str().unwrap_or_default();
    let effective = terminal_fonts::resolve(current);
    let hint = if current.is_empty() {
        "自动选择".to_owned()
    } else if !current.eq_ignore_ascii_case(&effective) {
        format!("找不到 {current}，已回退到可用字体")
    } else {
        "可在终端设置的「文字与光标」页预览".to_owned()
    };
    let mut out = vec![Row::new(
        tab,
        format!("当前字体 · {effective}"),
        hint,
        Widget::Info,
    )];
    let auto = terminal_fonts::resolve("");
    for name in std::iter::once(String::new()).chain(
        terminal_fonts::families()
            .into_iter()
            .filter(|n| !n.is_empty() && valid_family(n)),
    ) {
        let active = current.eq_ignore_ascii_case(&name);
        let (title, detail) = if name.is_empty() {
            ("自动选择".to_owned(), format!("默认使用 {auto}"))
        } else {
            (name.clone(), "等宽字体".to_owned())
        };
        let widget = if active {
            Widget::Info
        } else {
            Widget::Button("使用", Action::Terminal(name))
        };
        out.push(Row::new(
            tab,
            title,
            if active {
                format!("已选用 · {detail}")
            } else {
                detail
            },
            widget,
        ))
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_invalid_terminal_settings() {
        for bad in [
            "null",
            "[]",
            r#"{"font":35}"#,
            r#"{"scheme":17}"#,
            r#"{"blink":null}"#,
            r#"{"history":12}"#,
            r#"{"font_family":"a\u0000b"}"#,
        ] {
            assert!(decode(bad.as_bytes()).is_err());
        }
    }
    #[test]
    fn font_update_migrates_without_losing_unrelated_keys() {
        let dir = std::env::temp_dir().join(format!(
            "luma-font-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("terminal-v4.json");
        let current = dir.join("terminal-v5.json");
        let bytes = br#"{"font":18,"blink":false,"other":{"x":[1,2]}}"#;
        fs::write(&old, bytes).unwrap();
        persist(&current, "Consolas").unwrap();
        let mut expected = decode(bytes).unwrap();
        expected["font_family"] = Value::from("Consolas");
        assert_eq!(read(&current).unwrap(), expected);
        assert_eq!(fs::read(&old).unwrap(), bytes);
        persist(&current, "").unwrap();
        assert_eq!(read(&current).unwrap()["font_family"], "");
        fs::write(&current, b"broken").unwrap();
        assert!(persist(&current, "").is_err());
        assert_eq!(fs::read(&current).unwrap(), b"broken");
    }
}

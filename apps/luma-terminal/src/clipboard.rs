use crate::session::Shell;
use windows::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*},
    UI::Shell::{DragQueryFileW, HDROP},
};
use windows::core::w;

const UNICODE_TEXT: u32 = 13;
const FILE_DROP: u32 = 15;
const CF_BITMAP_FMT: u32 = 2;
const CF_DIB_FMT: u32 = 8;
const CF_DIBV5_FMT: u32 = 17;

/// Maximum clipboard text size accepted for terminal paste (aligned with `bridge::INPUT_LIMIT`).
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
const MAX_TEXT_UTF16_UNITS: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadResult {
    Text(String),
    ImageOnly,
    Empty,
    TooLarge,
    Unavailable,
    InvalidFiles,
}

struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

unsafe fn has_image_format() -> bool {
    unsafe {
        if IsClipboardFormatAvailable(CF_DIB_FMT).is_ok()
            || IsClipboardFormatAvailable(CF_DIBV5_FMT).is_ok()
            || IsClipboardFormatAvailable(CF_BITMAP_FMT).is_ok()
        {
            return true;
        }
        let png = RegisterClipboardFormatW(w!("PNG"));
        png != 0 && IsClipboardFormatAvailable(png).is_ok()
    }
}

impl ReadResult {
    pub fn into_text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

pub fn read(hwnd: HWND) -> Option<String> {
    let _guard = open_for_read(hwnd)?;
    read_text(UNICODE_TEXT).into_text()
}

fn open_for_read(hwnd: HWND) -> Option<Open> {
    for attempt in 0..=3 {
        if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
            if attempt > 0 {
                tracing::debug!(attempt, "clipboard_open_retry");
            }
            return Some(Open);
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(4 << attempt));
        }
    }
    tracing::debug!("clipboard_busy");
    None
}

fn read_text(format: u32) -> ReadResult {
    unsafe {
        let Ok(handle) = GetClipboardData(format) else {
            return ReadResult::Empty;
        };
        let mem = HGLOBAL(handle.0);
        let count = (GlobalSize(mem) / 2).min(MAX_TEXT_UTF16_UNITS + 1);
        if count == 0 {
            return ReadResult::Empty;
        }
        let ptr = GlobalLock(mem).cast::<u16>();
        if ptr.is_null() {
            return ReadResult::Unavailable;
        }
        let data = std::slice::from_raw_parts(ptr, count);
        let len = data.iter().position(|&n| n == 0).unwrap_or(count);
        if len == 0 {
            let _ = GlobalUnlock(mem);
            return ReadResult::Empty;
        }
        if len > MAX_TEXT_UTF16_UNITS {
            let _ = GlobalUnlock(mem);
            return ReadResult::TooLarge;
        }
        let text = String::from_utf16_lossy(&data[..len]);
        let _ = GlobalUnlock(mem);
        if text.len() > MAX_TEXT_BYTES {
            return ReadResult::TooLarge;
        }
        ReadResult::Text(text)
    }
}

fn append_path(text: &mut String, path: &str, shell: Shell) -> Result<(), ReadResult> {
    if path.is_empty() || path.contains('"') || path.chars().any(char::is_control) {
        return Err(ReadResult::InvalidFiles);
    }
    if !text.is_empty() {
        text.push(' ');
    }
    let plain = path
        .chars()
        .all(|c| c.is_alphanumeric() || r":\/._-".contains(c));
    if plain {
        text.push_str(path);
    } else if shell == Shell::PowerShell {
        text.push('\'');
        for ch in path.chars() {
            if matches!(ch, '\'' | '‘' | '’' | '‚' | '‛') {
                text.push(ch);
            }
            text.push(ch);
        }
        text.push('\'');
    } else {
        text.push('"');
        text.push_str(path);
        text.push('"');
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(ReadResult::TooLarge);
    }
    Ok(())
}

fn read_drop(drop: HDROP, shell: Shell) -> ReadResult {
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        if count > 0 {
            let mut text = String::new();
            let mut buf = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(drop, i, None) as usize;
                if len == 0 {
                    return ReadResult::InvalidFiles;
                }
                if len > MAX_TEXT_BYTES - text.len() {
                    return ReadResult::TooLarge;
                }
                buf.resize(len + 1, 0);
                if DragQueryFileW(drop, i, Some(&mut buf)) as usize != len {
                    return ReadResult::InvalidFiles;
                }
                let Ok(path) = String::from_utf16(&buf[..len]) else {
                    return ReadResult::InvalidFiles;
                };
                if let Err(err) = append_path(&mut text, &path, shell) {
                    return err;
                }
            }
            return ReadResult::Text(text);
        }
        ReadResult::Empty
    }
}

fn read_files(shell: Shell) -> ReadResult {
    unsafe {
        if let Ok(handle) = GetClipboardData(FILE_DROP) {
            // 剪贴板持有 HDROP，读取结束由 CloseClipboard 释放访问权。
            let result = read_drop(HDROP(handle.0), shell);
            if result != ReadResult::Empty {
                tracing::debug!("clipboard_hdrop");
                return result;
            }
        }
        let format = RegisterClipboardFormatW(w!("FileNameW"));
        if format != 0 {
            match read_text(format) {
                ReadResult::Text(path) => {
                    let mut text = String::new();
                    if let Err(err) = append_path(&mut text, &path, shell) {
                        return err;
                    }
                    tracing::debug!("clipboard_filename_w");
                    return ReadResult::Text(text);
                }
                ReadResult::Empty => {}
                other => return other,
            }
        }
        if has_image_format() {
            ReadResult::ImageOnly
        } else {
            ReadResult::Empty
        }
    }
}

pub fn read_detailed(hwnd: HWND, shell: Shell) -> ReadResult {
    let Some(_guard) = open_for_read(hwnd) else {
        return ReadResult::Unavailable;
    };
    match read_text(UNICODE_TEXT) {
        ReadResult::Empty => read_files(shell),
        other => other,
    }
}

pub fn copy(hwnd: HWND, text: &str) -> bool {
    unsafe {
        if text.is_empty() || OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _guard = Open;
        let data: Vec<_> = text
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
            .encode_utf16()
            .chain([0])
            .collect();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) else {
            return false;
        };
        let ptr = GlobalLock(mem).cast::<u16>();
        if !ptr.is_null() {
            ptr.copy_from_nonoverlapping(data.as_ptr(), data.len());
            let _ = GlobalUnlock(mem);
            if EmptyClipboard().is_ok()
                && SetClipboardData(UNICODE_TEXT, Some(HANDLE(mem.0))).is_ok()
            {
                return true;
            }
        }
        let _ = GlobalFree(Some(mem));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_drop_reads_unicode_multi_selection_without_using_clipboard() {
        let mut data = vec![20u16, 0, 0, 0, 0, 0, 0, 0, 1, 0];
        data.extend("C:\\甲.txt\0D:\\a & b\\🦀.txt\0\0".encode_utf16());
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2).unwrap();
            let ptr = GlobalLock(mem).cast::<u16>();
            assert!(!ptr.is_null());
            ptr.copy_from_nonoverlapping(data.as_ptr(), data.len());
            let _ = GlobalUnlock(mem);
            let ps = read_drop(HDROP(mem.0), Shell::PowerShell);
            let cmd = read_drop(HDROP(mem.0), Shell::Cmd);
            let _ = GlobalFree(Some(mem));
            assert_eq!(ps, ReadResult::Text(r"C:\甲.txt 'D:\a & b\🦀.txt'".into()));
            assert_eq!(
                cmd,
                ReadResult::Text(r#"C:\甲.txt "D:\a & b\🦀.txt""#.into())
            );
        }
    }

    #[test]
    fn file_paths_keep_order_and_quote_literal_shell_characters() {
        let mut text = String::new();
        append_path(&mut text, r"\\server\share\file.txt", Shell::PowerShell).unwrap();
        append_path(&mut text, r"D:\O'Brien\$test.txt", Shell::PowerShell).unwrap();
        assert_eq!(text, r"\\server\share\file.txt 'D:\O''Brien\$test.txt'");
        assert_eq!(
            crate::terminal::paste_bytes(&text, true),
            format!("\x1b[200~{text}\x1b[201~").as_bytes()
        );
    }

    #[test]
    fn file_paths_reject_invalid_or_oversized_payloads() {
        for path in ["", "C:\\a\rb", "C:\\a\nb", "C:\\a\"b", "C:\\a\x1bb"] {
            assert_eq!(
                append_path(&mut String::new(), path, Shell::Cmd),
                Err(ReadResult::InvalidFiles)
            );
        }
        let mut text = "x".repeat(MAX_TEXT_BYTES - 2);
        assert_eq!(
            append_path(&mut text, "abc", Shell::Cmd),
            Err(ReadResult::TooLarge)
        );
    }
}

use windows::Win32::Graphics::Printing::*;
use windows::core::{PCWSTR, PWSTR};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printer {
    pub name: String,
    pub default: bool,
    pub jobs: u32,
    pub problem: bool,
}

fn current() -> Option<String> {
    let mut len = 0;
    unsafe {
        let _ = GetDefaultPrinterW(None, &mut len);
        if !(2..=32768).contains(&len) {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if !GetDefaultPrinterW(Some(PWSTR(buf.as_mut_ptr())), &mut len).as_bool() {
            return None;
        }
        String::from_utf16(&buf[..buf.iter().position(|&v| v == 0)?]).ok()
    }
}

fn problem(status: u32) -> bool {
    status
        & (PRINTER_STATUS_ERROR
            | PRINTER_STATUS_PAPER_JAM
            | PRINTER_STATUS_PAPER_OUT
            | PRINTER_STATUS_OFFLINE
            | PRINTER_STATUS_USER_INTERVENTION
            | PRINTER_STATUS_NO_TONER
            | PRINTER_STATUS_DOOR_OPEN
            | PRINTER_STATUS_NOT_AVAILABLE)
        != 0
}

pub fn list() -> Result<Vec<Printer>, String> {
    let mut needed = 0;
    let mut count = 0;
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    unsafe {
        let first = EnumPrintersW(flags, PCWSTR::null(), 2, None, &mut needed, &mut count);
        if first.is_ok() && count == 0 {
            return Ok(vec![]);
        }
        for _ in 0..3 {
            if needed == 0 || needed > 64 * 1024 * 1024 {
                break;
            }
            let mut buf = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
            let bytes = std::slice::from_raw_parts_mut(
                buf.as_mut_ptr().cast::<u8>(),
                buf.len() * size_of::<usize>(),
            );
            if EnumPrintersW(
                flags,
                PCWSTR::null(),
                2,
                Some(bytes),
                &mut needed,
                &mut count,
            )
            .is_err()
            {
                if needed as usize > bytes.len() {
                    continue;
                }
                break;
            }
            if count as usize > bytes.len() / size_of::<PRINTER_INFO_2W>() {
                break;
            }
            let active = current();
            let mut rows = Vec::new();
            for p in
                std::slice::from_raw_parts(buf.as_ptr().cast::<PRINTER_INFO_2W>(), count as usize)
            {
                if p.pPrinterName.is_null() {
                    continue;
                }
                let name = p
                    .pPrinterName
                    .to_string()
                    .map_err(|_| "无法读取打印机名称")?;
                if !name.trim().is_empty() {
                    rows.push(Printer {
                        default: active.as_deref() == Some(name.as_str()),
                        name,
                        jobs: p.cJobs,
                        problem: problem(p.Status),
                    });
                }
            }
            rows.sort_by(|a, b| b.default.cmp(&a.default).then(a.name.cmp(&b.name)));
            return Ok(rows);
        }
    }
    Err("无法读取打印队列，请检查打印服务后刷新".into())
}

pub fn set_default(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('\0') || !list()?.iter().any(|p| p.name == name) {
        return Err("打印机已不可用，请刷新".into());
    }
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    if !unsafe { SetDefaultPrinterW(PCWSTR(wide.as_ptr())) }.as_bool()
        || current().as_deref() != Some(name)
    {
        return Err("系统没有确认默认打印机，请刷新".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_and_printing_are_not_errors() {
        assert!(!problem(0));
        assert!(!problem(PRINTER_STATUS_PRINTING));
        assert!(problem(PRINTER_STATUS_PRINTING | PRINTER_STATUS_PAPER_JAM));
        assert!(set_default("").is_err());
    }
    #[test]
    fn guest_spooler_snapshot() {
        if std::env::var_os("LUMA_WORKSPACE_FIXTURE").is_some() {
            let rows = list().unwrap();
            assert!(rows.iter().filter(|p| p.default).count() <= 1);
        }
    }
}

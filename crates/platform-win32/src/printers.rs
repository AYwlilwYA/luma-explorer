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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PrintJob {
    pub id: u32,
    pub document: String,
    pub owner: String,
    pub pages: u32,
    pub printed: u32,
    status: u32,
    submitted: [u16; 7],
    machine: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueCommand {
    Pause,
    Resume,
    Cancel,
}

impl PrintJob {
    pub fn paused(&self) -> bool {
        self.status & JOB_STATUS_PAUSED != 0
    }
    pub fn finished(&self) -> bool {
        self.status
            & (JOB_STATUS_COMPLETE | JOB_STATUS_DELETED | JOB_STATUS_DELETING | JOB_STATUS_PRINTED)
            != 0
    }
    pub fn same_job(&self, other: &Self) -> bool {
        self.id == other.id
            && self.submitted == other.submitted
            && self.owner == other.owner
            && self.document == other.document
            && self.machine == other.machine
    }
    pub fn state(&self) -> &'static str {
        for (mask, text) in [
            (JOB_STATUS_DELETING | JOB_STATUS_DELETED, "正在移除"),
            (JOB_STATUS_PRINTED | JOB_STATUS_COMPLETE, "已完成"),
            (JOB_STATUS_PAUSED, "已暂停"),
            (JOB_STATUS_PAPEROUT, "缺纸"),
            (JOB_STATUS_OFFLINE, "打印机离线"),
            (
                JOB_STATUS_ERROR | JOB_STATUS_BLOCKED_DEVQ | JOB_STATUS_USER_INTERVENTION,
                "需要处理",
            ),
            (JOB_STATUS_PRINTING, "正在打印"),
            (
                JOB_STATUS_SPOOLING | JOB_STATUS_RENDERING_LOCALLY,
                "正在准备",
            ),
        ] {
            if self.status & mask != 0 {
                return text;
            }
        }
        "排队中"
    }

    unsafe fn read(j: &JOB_INFO_1W) -> Self {
        let text = |v: PWSTR| {
            if v.is_null() {
                String::new()
            } else {
                unsafe { v.to_string().unwrap_or_default() }
            }
        };
        let t = j.Submitted;
        Self {
            id: j.JobId,
            document: text(j.pDocument),
            owner: text(j.pUserName),
            machine: text(j.pMachineName),
            pages: j.TotalPages,
            printed: j.PagesPrinted,
            status: j.Status,
            submitted: [
                t.wYear,
                t.wMonth,
                t.wDay,
                t.wHour,
                t.wMinute,
                t.wSecond,
                t.wMilliseconds,
            ],
        }
    }
}

struct Queue(PRINTER_HANDLE);
impl Drop for Queue {
    fn drop(&mut self) {
        unsafe {
            let _ = ClosePrinter(self.0);
        }
    }
}

impl Queue {
    fn open(name: &str) -> Result<Self, String> {
        if name.trim().is_empty() || name.contains('\0') {
            return Err("打印机名称无效".into());
        }
        let name = windows::core::HSTRING::from(name);
        let mut handle = PRINTER_HANDLE::default();
        unsafe { OpenPrinterW(&name, &mut handle, None) }
            .map_err(|e| format!("无法打开打印队列 · {}", e.message()))?;
        Ok(Self(handle))
    }
    fn jobs(&self, id: Option<u32>) -> Result<Vec<PrintJob>, String> {
        let mut needed = 0;
        let mut buffer = Vec::<usize>::new();
        for _ in 0..4 {
            let mut count = 0;
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(
                    buffer.as_mut_ptr().cast::<u8>(),
                    buffer.len() * size_of::<usize>(),
                )
            };
            let len = bytes.len();
            let out = if len == 0 { None } else { Some(bytes) };
            let result = unsafe {
                if let Some(id) = id {
                    count = 1;
                    GetJobW(self.0, id, 1, out, &mut needed).ok()
                } else {
                    EnumJobsW(self.0, 0, u32::MAX, 1, out, &mut needed, &mut count)
                }
            };
            if let Err(e) = result {
                if needed as usize <= len || needed > 32 * 1024 * 1024 {
                    return Err(format!("无法读取打印任务 · {}", e.message()));
                }
                buffer.resize((needed as usize).div_ceil(size_of::<usize>()), 0);
                continue;
            }
            if count == 0 {
                return Ok(vec![]);
            }
            if count as usize > len / size_of::<JOB_INFO_1W>() {
                break;
            }
            let rows = unsafe {
                std::slice::from_raw_parts(buffer.as_ptr().cast::<JOB_INFO_1W>(), count as usize)
            };
            return Ok(rows.iter().map(|j| unsafe { PrintJob::read(j) }).collect());
        }
        Err("队列变化过快，请刷新后重试".into())
    }
}

pub fn queue_jobs(name: &str) -> Result<Vec<PrintJob>, String> {
    Queue::open(name)?.jobs(None)
}
pub fn manage_job(name: &str, expected: &PrintJob, command: QueueCommand) -> Result<(), String> {
    let q = Queue::open(name)?;
    let live = q.jobs(Some(expected.id))?.pop().ok_or("任务已离开队列")?;
    if !live.same_job(expected) || live.finished() {
        return Err("打印任务已变化，请刷新后重试".into());
    }
    let code = match command {
        QueueCommand::Pause if !live.paused() => JOB_CONTROL_PAUSE,
        QueueCommand::Resume if live.paused() => JOB_CONTROL_RESUME,
        QueueCommand::Cancel => JOB_CONTROL_DELETE,
        _ => return Ok(()),
    };
    unsafe { SetJobW(q.0, live.id, 0, None, code).ok() }
        .map_err(|e| format!("操作未完成 · {}", e.message()))
}

#[test]
fn print_queue_tracks_identity_and_state() {
    let mut raw = JOB_INFO_1W::default();
    raw.JobId = 15;
    let original = unsafe { PrintJob::read(&raw) };
    raw.Status = JOB_STATUS_PAUSED;
    let paused = unsafe { PrintJob::read(&raw) };
    assert!(paused.same_job(&original) && paused.paused());
    raw.Submitted.wSecond = 1;
    raw.Status = JOB_STATUS_COMPLETE;
    let changed = unsafe { PrintJob::read(&raw) };
    assert!(changed.finished() && !changed.same_job(&paused));
    assert!(queue_jobs("").is_err());
}

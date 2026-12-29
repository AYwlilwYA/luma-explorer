use super::*;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HRESULT, Ref, implement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortableOutcome {
    Done,
    Skipped,
    Cancelled,
    Failed(u32),
    Unknown,
}

#[derive(Default)]
struct Receipt {
    complete: bool,
    problem: Option<PortableOutcome>,
}

impl Receipt {
    fn record(&mut self, hr: HRESULT) {
        use PortableOutcome::*;
        let outcome = match hr {
            HRESULT(0) => {
                self.complete = true;
                return;
            }
            COPYENGINE_S_USER_IGNORED => Skipped,
            COPYENGINE_E_USER_CANCELLED | COPYENGINE_E_CANCELLED | HRESULT(-2147023673) => {
                Cancelled
            }
            value if value.is_err() => Failed(value.0 as u32),
            _ => Unknown,
        };
        // 子项跳过或失败时，目录末尾的成功回调不能掩盖它。
        if self.problem.is_none() || matches!(outcome, Failed(_)) {
            self.problem = Some(outcome);
        }
    }
    fn outcome(&self) -> PortableOutcome {
        self.problem.unwrap_or(if self.complete {
            PortableOutcome::Done
        } else {
            PortableOutcome::Unknown
        })
    }
}

#[implement(IFileOperationProgressSink)]
struct Sink(Arc<Mutex<Receipt>>, Arc<AtomicBool>, Option<(Arc<AtomicUsize>, usize)>);

impl Sink {
    fn proceed(&self) -> windows_core::Result<()> {
        if !self.1.load(Ordering::Acquire) {
            // 子目录回调共享顶层来源序号，不能当作又完成了一个项目。
            if let Some((current, ordinal)) = &self.2 { current.store(*ordinal, Ordering::Release); }
            return Ok(());
        }
        if let Ok(mut receipt) = self.0.lock() { receipt.record(COPYENGINE_E_USER_CANCELLED); }
        Err(windows_core::Error::from_hresult(COPYENGINE_E_USER_CANCELLED))
    }
}

#[allow(non_snake_case, unused_variables)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, hrresult: HRESULT) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
        hrrename: HRESULT,
        psinewlycreated: Ref<'_, IShellItem>,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        psidestinationfolder: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        psidestinationfolder: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
        hrmove: HRESULT,
        psinewlycreated: Ref<'_, IShellItem>,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        psidestinationfolder: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
    ) -> windows_core::Result<()> {
        self.proceed()
    }
    fn PostCopyItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        psidestinationfolder: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
        hrcopy: HRESULT,
        psinewlycreated: Ref<'_, IShellItem>,
    ) -> windows_core::Result<()> {
        if let Ok(mut r) = self.0.lock() {
            r.record(hrcopy);
        }
        Ok(())
    }
    fn PreDeleteItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
    ) -> windows_core::Result<()> {
        self.proceed()
    }
    fn PostDeleteItem(
        &self,
        dwflags: u32,
        psiitem: Ref<'_, IShellItem>,
        hrdelete: HRESULT,
        psinewlycreated: Ref<'_, IShellItem>,
    ) -> windows_core::Result<()> {
        if let Ok(mut r) = self.0.lock() {
            r.record(hrdelete);
        }
        Ok(())
    }
    fn PreNewItem(
        &self,
        dwflags: u32,
        psidestinationfolder: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        dwflags: u32,
        psidestinationfolder: Ref<'_, IShellItem>,
        psznewname: &PCWSTR,
        psztemplatename: &PCWSTR,
        dwfileattributes: u32,
        hrnew: HRESULT,
        psinewitem: Ref<'_, IShellItem>,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, iworktotal: u32, iworksofar: u32) -> windows_core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows_core::Result<()> {
        Ok(())
    }
}

/// 设备删除无回收站，由调用者确认。拒绝本地删除及本地间复制。
pub fn portable_results(
    items: &[ShellLocation],
    dest: Option<&ShellLocation>,
    owner: HWND,
) -> Result<Vec<PortableOutcome>, Error> {
    Ok(portable_batch(items, dest, owner)?.items)
}

#[derive(Debug)]
pub struct PortableBatch {
    pub items: Vec<PortableOutcome>,
    pub interruption: Option<PortableOutcome>,
}

impl PortableBatch {
    fn finish(
        mut items: Vec<PortableOutcome>,
        error: Option<HRESULT>,
        aborted: Option<bool>,
    ) -> Self {
        use PortableOutcome::*;
        // 整批中断不代表每一项都失败，也不能据此推断未回报的文件没有落盘。
        let interruption = match error {
            Some(COPYENGINE_E_USER_CANCELLED | COPYENGINE_E_CANCELLED | HRESULT(-2147023673)) => {
                Some(Cancelled)
            }
            Some(hr) => Some(Failed(hr.0 as u32)),
            None if items.contains(&Cancelled) => Some(Cancelled),
            None if aborted != Some(false) => Some(Unknown),
            None => None,
        };
        if interruption.is_some() && items.iter().all(|r| *r == Done) {
            items.fill(Unknown);
        }
        Self {
            items,
            interruption,
        }
    }
}

pub fn portable_batch(
    items: &[ShellLocation],
    dest: Option<&ShellLocation>,
    owner: HWND,
) -> Result<PortableBatch, Error> {
    portable_batch_cancellable(items, dest, owner, Arc::new(AtomicBool::new(false)))
}

pub fn portable_batch_cancellable(
    items: &[ShellLocation],
    dest: Option<&ShellLocation>,
    owner: HWND,
    cancel: Arc<AtomicBool>,
) -> Result<PortableBatch, Error> {
    prepare_portable_batch(items, dest, owner, cancel).map_err(|err| match err {
        PreparationError::Source(_, e) | PreparationError::Destination(e) | PreparationError::Batch(e) => e,
    })
}

// 仅报告 PerformOperations 前的失败。执行后的部分成功由逐项回执表示。
#[derive(Debug)]
pub enum PreparationError {
    Source(usize, Error),
    Destination(Error),
    Batch(Error),
}

impl From<Error> for PreparationError {
    fn from(error: Error) -> Self { Self::Batch(error) }
}

pub fn prepare_portable_batch(
    items: &[ShellLocation],
    dest: Option<&ShellLocation>,
    owner: HWND,
    cancel: Arc<AtomicBool>,
) -> Result<PortableBatch, PreparationError> {
    prepare_portable_batch_tracked(items, dest, owner, cancel, None)
}

pub fn prepare_portable_batch_tracked(
    items: &[ShellLocation],
    dest: Option<&ShellLocation>,
    owner: HWND,
    cancel: Arc<AtomicBool>,
    current: Option<Arc<AtomicUsize>>,
) -> Result<PortableBatch, PreparationError> {
    if items.is_empty()
        || items.iter().any(|src| match src {
            ShellLocation::Item(_) => false,
            ShellLocation::Path(_) => !matches!(dest, Some(ShellLocation::Item(_))),
            _ => true,
        })
        || matches!(dest, Some(ShellLocation::Root(_)))
    {
        return Err(Error::InvalidInput.into());
    }
    if cancel.load(Ordering::Acquire) { return Err(Error::Cancelled.into()); }
    let _sta = Sta::enter()?;
    let folder = dest.map(item_at).transpose().map_err(PreparationError::Destination)?;
    if let (Some(ShellLocation::Item(_)), Some(to)) = (dest, &folder) {
        let info = describe(to).map_err(PreparationError::Destination)?;
        if !info.is_directory || info.file_system_path.is_some() {
            return Err(PreparationError::Destination(Error::NotDirectory));
        }
    }
    let sources = items
        .iter()
        .enumerate()
        .map(|(index, src)| {
            if cancel.load(Ordering::Acquire) { return Err(Error::Cancelled.into()); }
            let at_source = |e| PreparationError::Source(index, e);
            let item = item_at(src).map_err(at_source)?;
            if matches!(src, ShellLocation::Item(_)) && describe(&item).map_err(at_source)?.file_system_path.is_some()
            {
                return Err(at_source(Error::InvalidInput));
            }
            Ok(item)
        })
        .collect::<Result<Vec<_>, PreparationError>>()?;
    execute(&sources, folder.as_ref(), owner, FOFX_EARLYFAILURE, cancel, current)
}

fn execute(
    items: &[IShellItem],
    folder: Option<&IShellItem>,
    owner: HWND,
    flags: FILEOPERATION_FLAGS,
    cancel: Arc<AtomicBool>,
    current: Option<Arc<AtomicUsize>>,
) -> Result<PortableBatch, PreparationError> {
    let op: IFileOperation =
        unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER) }
            .map_err(browse_error)?;
    let mut results = Vec::with_capacity(items.len());
    unsafe {
        if !owner.0.is_null() {
            op.SetOwnerWindow(owner).map_err(browse_error)?;
        }
        op.SetOperationFlags(flags).map_err(browse_error)?;
        for (index, item) in items.iter().enumerate() {
            if cancel.load(Ordering::Acquire) { return Err(Error::Cancelled.into()); }
            let slot = Arc::new(Mutex::new(Receipt::default()));
            let sink: IFileOperationProgressSink = Sink(slot.clone(), cancel.clone(), current.clone().map(|v| (v, index + 1))).into();
            if let Some(to) = folder {
                op.CopyItem(item, to, PCWSTR::null(), &sink)
                    .map_err(|e| PreparationError::Source(index, browse_error(e)))?;
            } else {
                op.DeleteItem(item, &sink).map_err(|e| PreparationError::Source(index, browse_error(e)))?;
            }
            results.push((slot, sink));
        }
        // 即使整批被取消，也保留 Windows 已明确回报的逐项结果。
        if cancel.load(Ordering::Acquire) { return Err(Error::Cancelled.into()); }
        let result = op.PerformOperations();
        let aborted = op.GetAnyOperationsAborted();
        let outcomes = results
            .iter()
            .map(|(slot, _)| {
                slot.lock()
                    .map(|r| r.outcome())
                    .unwrap_or(PortableOutcome::Unknown)
            })
            .collect::<Vec<_>>();
        Ok(PortableBatch::finish(
            outcomes,
            result.err().map(|e| e.code()),
            aborted.ok().map(|v| v.as_bool()),
        ))
    }
}

pub fn portable_operation(
    items: &[ShellLocation],
    dest: Option<&ShellLocation>,
    owner: HWND,
) -> Result<(), Error> {
    let batch = portable_batch(items, dest, owner)?;
    let outcomes = batch.items;
    if batch.interruption == Some(PortableOutcome::Cancelled)
        || outcomes.contains(&PortableOutcome::Cancelled)
    {
        return Err(Error::Cancelled);
    }
    if outcomes.iter().any(|r| *r != PortableOutcome::Done) {
        return Err(Error::OutcomeUnknown);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_ordinal_tracks_top_level_only() {
        let position = Arc::new(AtomicUsize::new(0));
        let flag = Arc::new(AtomicBool::new(false));
        let sink = |n| Sink(Default::default(), flag.clone(), Some((position.clone(), n)));
        let first = sink(1);
        first.proceed().unwrap();
        first.proceed().unwrap();
        assert_eq!(position.load(Ordering::Acquire), 1);
        flag.store(true, Ordering::Release);
        assert!(sink(2).proceed().is_err());
        assert_eq!(position.load(Ordering::Acquire), 1);
    }
    #[test]
    fn cancellation_only_stops_new_work_and_preserves_prior_errors() {
        let flag = Arc::new(AtomicBool::new(false));
        let receipt = Arc::new(Mutex::new(Receipt::default()));
        let sink = Sink(receipt.clone(), flag.clone(), None);
        assert!(sink.proceed().is_ok());
        flag.store(true, Ordering::Release);
        assert_eq!(sink.proceed().unwrap_err().code(), COPYENGINE_E_USER_CANCELLED);
        assert_eq!(receipt.lock().unwrap().outcome(), PortableOutcome::Cancelled);
        receipt.lock().unwrap().record(HRESULT::from_win32(5));
        assert!(sink.proceed().is_err());
        assert_eq!(receipt.lock().unwrap().outcome(), PortableOutcome::Failed(0x80070005));
    }

    #[test]
    fn interrupted_batch_preserves_partial_evidence() {
        use PortableOutcome::*;
        let items = vec![Done, Unknown, Skipped];
        let b = PortableBatch::finish(items.clone(), Some(HRESULT::from_win32(1167)), Some(true));
        assert_eq!(b.interruption, Some(Failed(0x8007048f)));
        assert_eq!(b.items, items);
        let b = PortableBatch::finish(items.clone(), Some(COPYENGINE_E_USER_CANCELLED), None);
        assert_eq!(b.interruption, Some(Cancelled));
        assert_eq!(b.items, items);
        for aborted in [None, Some(true)] {
            let b = PortableBatch::finish(vec![Done], None, aborted);
            assert_eq!(b.interruption, Some(Unknown));
            assert_eq!(b.items, [Unknown]);
        }
    }

    #[test]
    fn receipt_preserves_skips_and_partial_failures() {
        let mut r = Receipt::default();
        assert_eq!(r.outcome(), PortableOutcome::Unknown);
        r.record(COPYENGINE_S_USER_IGNORED);
        r.record(HRESULT(0));
        assert_eq!(r.outcome(), PortableOutcome::Skipped);
        r.record(HRESULT::from_win32(5));
        r.record(HRESULT(0));
        assert_eq!(r.outcome(), PortableOutcome::Failed(0x80070005));
        let local = [ShellLocation::Path("sample.txt".into())];
        assert!(portable_results(&local, None, HWND::default()).is_err());
    }

    #[test]
    #[ignore = "隔离客机，实际 Shell 复制回调"]
    fn portable_shell_receipts() {
        let _sta = Sta::enter().unwrap();
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("shell-copy");
        let dest = root.join("out");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&dest).unwrap();
        let folder = item_at(&ShellLocation::Path(dest.clone())).unwrap();
        let mut items = Vec::new();
        for name in ["one.txt", "二 号.txt"] {
            let path = root.join(name);
            std::fs::write(&path, name).unwrap();
            items.push(item_at(&ShellLocation::Path(path)).unwrap());
        }
        let current = Arc::new(AtomicUsize::new(0));
        let results = execute(
            &items,
            Some(&folder),
            HWND::default(),
            FOF_NO_UI | FOFX_EARLYFAILURE,
            Arc::new(AtomicBool::new(false)),
            Some(current.clone()),
        )
        .unwrap();
        assert_eq!(current.load(Ordering::Acquire), 2);
        assert_eq!(results.interruption, None);
        assert_eq!(results.items, vec![PortableOutcome::Done; 2]);
        for name in ["one.txt", "二 号.txt"] {
            assert_eq!(std::fs::read_to_string(dest.join(name)).unwrap(), name);
        }

        // 入队后取消第二项，真实 Shell 在执行前回调，第一项应保留。
        let stopped = root.join("stop");
        std::fs::create_dir(&stopped).unwrap();
        let to = item_at(&ShellLocation::Path(stopped.clone())).unwrap();
        let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let slot = Arc::new(Mutex::new(Receipt::default()));
        let sink: IFileOperationProgressSink = Sink(slot.clone(), cancel.clone(), None).into();
        unsafe {
            op.SetOperationFlags(FOF_NO_UI | FOFX_EARLYFAILURE).unwrap();
            op.CopyItem(&items[0], &to, PCWSTR::null(), None).unwrap();
            op.CopyItem(&items[1], &to, PCWSTR::null(), &sink).unwrap();
            cancel.store(true, Ordering::Release);
            let _ = op.PerformOperations();
        }
        assert_eq!(slot.lock().unwrap().outcome(), PortableOutcome::Cancelled);
        assert_eq!(std::fs::read_to_string(stopped.join("one.txt")).unwrap(), "one.txt");
        assert!(!stopped.join("二 号.txt").exists());

        // 第二项独占，核对先前完成项未被整批错误覆盖。
        use std::os::windows::fs::OpenOptionsExt;
        let partial = root.join("partial");
        std::fs::create_dir(&partial).unwrap();
        let folder = item_at(&ShellLocation::Path(partial.clone())).unwrap();
        let _lock = std::fs::File::options()
            .read(true)
            .share_mode(0)
            .open(root.join("二 号.txt"))
            .unwrap();
        let current = Arc::new(AtomicUsize::new(0));
        let results = execute(
            &items,
            Some(&folder),
            HWND::default(),
            FOF_NO_UI | FOFX_EARLYFAILURE,
            Arc::new(AtomicBool::new(false)),
            Some(current.clone()),
        )
        .unwrap();
        println!("partial={results:?}");
        assert_eq!(
            std::fs::read_to_string(partial.join("one.txt")).unwrap(),
            "one.txt"
        );
        assert_eq!(results.items[0], PortableOutcome::Done);
        assert_ne!(results.items[1], PortableOutcome::Done);
    }
}

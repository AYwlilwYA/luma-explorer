// 发送方只在接收方完成全部窗格恢复后关闭未变更的原标签。
const TIMER_TAB_DELIVERY: usize = 0x6d42;
struct OutgoingTab {
    tab: u64,
    original: crate::MergeTabPayload,
    started: Instant,
    answer: std::sync::mpsc::Receiver<Result<(), &'static str>>,
}
struct IncomingTab {
    tab: u64,
    id: u128,
    started: Instant,
    pending: [Option<u64>; 2],
}
impl IncomingTab {
    fn restored(&mut self, side: PaneId, request: u64) -> bool {
        let index = usize::from(side == PaneId::Right);
        if self.pending[index] != Some(request) {
            return false;
        }
        self.pending[index] = None;
        self.pending == [None, None]
    }
}
fn restore_delivery(ctx: &mut AppContext, ti: usize, side: PaneId) {
    let tab = &mut ctx.state.tabs[ti];
    let p = tab.pane_mut(side);
    let Some((req, _)) = p.handoff.as_ref() else {
        return;
    };
    let req = *req;
    let success = p.active_request_id == req && p.error_message.is_none();
    crate::handoff::Snapshot::restore(p);
    ctx.incoming.retain_mut(|t| {
        if t.started.elapsed().as_secs()>=15 {return false}
        if t.tab!=tab.id {return true}
        if !success {return false}
        if !t.restored(side,req) {return true}
        crate::handoff::receipt::confirm(t.id);
        tracing::debug!(target:"luma_files::handoff",elapsed_ms=t.started.elapsed().as_millis() as u64,"confirmed");
        false
    });
}
fn deliver(
    sender: isize,
    target: Option<isize>,
    mut payload: crate::MergeTabPayload,
    pos: (i32, i32),
) -> Result<(), &'static str> {
    use std::io::Write;
    use windows::Win32::UI::WindowsAndMessaging::{
        SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW,
    };
    let (event, id) = crate::handoff::receipt::Receipt::new().map_err(|_| "无法建立交接通道")?;
    payload.receipt = Some(id);
    let bytes = serde_json::to_vec(&payload).map_err(|_| "无法打包标签状态")?;
    if bytes.len() > crate::handoff::LIMIT {
        return Err("标签状态超过 8 MiB");
    }
    if let Some(target) = target {
        let cds = COPYDATASTRUCT {
            dwData: crate::LUMA_FILES_MERGE_TAB_MAGIC,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr() as *mut _,
        };
        let mut accepted = 0;
        let sent = unsafe {
            SendMessageTimeoutW(
                HWND(target as *mut _),
                WM_COPYDATA,
                WPARAM(sender as usize),
                LPARAM(&cds as *const _ as isize),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                2500,
                Some(&mut accepted),
            )
        };
        if sent.0 == 0 || accepted == 0 {
            return Err("目标窗口未接收标签");
        }
    } else {
        let mut cmd =
            std::process::Command::new(std::env::current_exe().map_err(|_| "找不到文件管理器")?);
        cmd.arg("--open")
            .arg(&payload.left_path)
            .arg("--pos")
            .arg(format!("{},{}", pos.0, pos.1));
        if payload.dual_pane {
            cmd.arg("--dual").arg(&payload.right_path);
        }
        let mut child = cmd
            .arg("--tab-stdin")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|_| "无法打开新窗口")?;
        if !child
            .stdin
            .take()
            .is_some_and(|mut pipe| pipe.write_all(&bytes).is_ok())
        {
            return Err("新窗口未收到标签");
        }
    }
    if event.wait() {
        Ok(())
    } else {
        Err("目标窗口未确认恢复")
    }
}
fn begin_delivery(
    hwnd: HWND,
    source: Option<u64>,
    payload: crate::MergeTabPayload,
    cursor: POINT,
    target: Option<(HWND, RECT)>,
) {
    APP.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(ctx) = guard.as_mut() else { return };
        if ctx.outgoing.is_some() {
            set_toast(ctx, "正在移交标签，请稍候");
            return;
        }
        let tab = source.unwrap_or_else(|| ctx.state.current_tab().id);
        let (tx, answer) = std::sync::mpsc::channel();
        let mut outgoing = payload.clone();
        let peer = target.map(|(w, r)| {
            outgoing.insert_ratio_x = Some(crate::compute_tab_bar_insert_ratio(
                cursor.x, r.left, r.right,
            ));
            w.0 as isize
        });
        let (work, _) = monitor_work_and_dpi_at(cursor);
        let pos = (
            (cursor.x - 180).clamp(work.left, (work.right - 1260).max(work.left)),
            (cursor.y - 20).clamp(work.top, (work.bottom - 800).max(work.top)),
        );
        let sender = hwnd.0 as isize;
        if unsafe { SetTimer(Some(hwnd), TIMER_TAB_DELIVERY, 32, None) } == 0 {
            set_toast(ctx, "无法监测交接，已保留原标签");
            return;
        }
        if std::thread::Builder::new()
            .name("luma-tab-delivery".into())
            .spawn(move || {
                let _ = tx.send(deliver(sender, peer, outgoing, pos));
            })
            .is_err()
        {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_TAB_DELIVERY);
            }
            set_toast(ctx, "无法启动交接，已保留原标签");
            return;
        }
        ctx.outgoing = Some(OutgoingTab {
            tab,
            started: Instant::now(),
            original: payload,
            answer,
        });
    });
}
fn poll_delivery(hwnd: HWND) {
    use std::sync::mpsc::TryRecvError;
    APP.with(|cell|{
        let Ok(mut guard)=cell.try_borrow_mut() else{return};
        let Some(ctx)=guard.as_mut() else{return};
        let Some(job)=ctx.outgoing.as_ref() else{return};
        let result=match job.answer.try_recv(){
            Ok(value)=>value,
            Err(TryRecvError::Empty) if job.started.elapsed().as_secs()<18=>return,
            Err(_)=>Err("交接超时或中断"),
        };
        unsafe{let _=KillTimer(Some(hwnd),TIMER_TAB_DELIVERY);}
        let Some(job)=ctx.outgoing.take() else{return};
        tracing::debug!(target:"luma_files::handoff",ok=result.is_ok(),elapsed_ms=job.started.elapsed().as_millis() as u64,"delivery");
        let Some(i)=ctx.state.tabs.iter().position(|t|t.id==job.tab) else{return};
        if let Err(reason)=result {set_toast(ctx,format!("{reason}，已保留原标签"));return}
        if build_merge_tab_payload(&ctx.state,i,None).as_ref()!=Some(&job.original) || ctx.engine.has_active_transfer() {
            set_toast(ctx,"已在目标窗口打开，原标签仍在使用，已保留");return
        }
        if ctx.state.tabs.len()==1 {
            unsafe{let _=PostMessageW(Some(hwnd),WM_CLOSE,WPARAM(0),LPARAM(0));}
        }else{
            ctx.engine.send(WorkerCmd::CloseTab{tab_id:job.tab});
            cancel_size_requests(ctx);
            ctx.state.close_tab(i);
            ctx.state.breadcrumb_scroll_x=f32::INFINITY;
            ensure_active_tab_visible(ctx);
            sync_preview_for_active_tab(ctx);
        }
    });
    repaint(hwnd);
}
#[cfg(test)]
#[test]
fn delivery_waits_for_both_generations() {
    let mut pending = IncomingTab {
        tab: 1,
        id: 1,
        started: Instant::now(),
        pending: [Some(2), Some(3)],
    };
    assert!(!pending.restored(PaneId::Left, 1));
    assert!(!pending.restored(PaneId::Right, 3));
    assert!(!pending.restored(PaneId::Right, 3));
    assert!(pending.restored(PaneId::Left, 2));
}

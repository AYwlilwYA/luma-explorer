//! 按窗口识别触摸，复用客户区既有控件动作。
use std::{cell::{Cell, RefCell}, collections::HashMap, time::{Duration, Instant}};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::{
            KeyboardAndMouse::{GetCapture, ReleaseCapture},
            Pointer::{GetPointerInfo, POINTER_FLAG_CANCELED, POINTER_FLAG_PRIMARY, POINTER_INFO},
        },
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Tap,
    Scroll,
    Context,
    Drag,
    Horizontal,
    // 抬手时核对业务目标。
    Target(u64),
    ContextTarget(u64),
    // 仅同一文件允许双点和长按。
    File(u64),
    FileSurface(bool),
    FileCell(u64, bool),
}

const TIMER: usize = 0x4c54_6363;
const SLOP: f32 = 8.;
const HOLD: Duration = Duration::from_millis(550);
type Point = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Output {
    None,
    Tap,
    Double,
    Context,
    Scroll(f32),
    Zoom(i16),
    Start,
    StartMove,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase { Pending, Pan, Drag, Rejected }

#[derive(Clone, Copy)]
struct Contact {
    id: u32,
    mode: Mode,
    origin: Point,
    last: Point,
    scale: f32,
    phase: Phase,
    began: Instant,
    moved: Instant,
}

#[derive(Default)]
struct Gesture {
    pinch: Option<([(u32,Point);2],f32)>,
    ids: Vec<u32>,
    retired: Vec<u32>,
    finger: Option<Contact>,
    tap: Option<(u64, Point, Instant)>,
    velocity: f32,
    coast: Option<Instant>,
    anchor: Point,
    steps: f32,
    accepted: Option<Instant>,
}

fn distance(a: Point, b: Point, scale: f32) -> (f32, f32) {
    ((a.0 as f32 - b.0 as f32) / scale, (a.1 as f32 - b.1 as f32) / scale)
}

impl Gesture {
    fn cancel(&mut self) -> Output {
        self.pinch=None;
        let drag = self.finger.take().is_some_and(|f| f.phase == Phase::Drag);
        self.velocity = 0.;
        self.coast = None;
        self.steps = 0.;
        self.tap = None;
        if drag { Output::Cancel } else { Output::None }
    }

    fn retire(&mut self) -> Output {
        if !self.ids.is_empty() {
            self.retired = std::mem::take(&mut self.ids);
        }
        self.cancel()
    }

    fn begin(&mut self, id: u32, mode: Mode, p: Point, scale: f32, now: Instant, primary: bool) -> Output {
        self.retired.retain(|&i| i != id);
        if !self.ids.contains(&id) { self.ids.push(id); }
        let pane=|m|match m {Mode::FileCell(_,side)|Mode::FileSurface(side)=>Some(side),_=>None};
        if self.ids.len()==2 && let Some(f)=self.finger && f.phase!=Phase::Drag
            && pane(mode).is_some() && pane(mode)==pane(f.mode) {
            self.cancel();
            let (x,y)=distance(p,f.last,1.);
            self.pinch=Some(([(f.id,f.last),(id,p)],x.hypot(y).max(24.*scale)));
            return Output::None;
        }
        if self.ids.len() != 1 || !primary || self.finger.is_some() { return self.cancel(); }
        let stopping = self.coast.take().is_some() && self.velocity.abs() > 90.;
        self.velocity = 0.;
        self.steps = 0.;
        self.anchor = p;
        let phase = if mode == Mode::Drag { Phase::Drag } else if stopping { Phase::Pan } else { Phase::Pending };
        self.finger = Some(Contact { id, mode, origin: p, last: p, scale, phase, began: now, moved: now });
        if phase == Phase::Drag { Output::Start } else { Output::None }
    }

    fn update(&mut self, id: u32, p: Point, now: Instant, end: bool, mode: Mode, animate: bool) -> Output {
        if end { self.ids.retain(|&i| i != id); }
        if let Some((points,base))=&mut self.pinch {
            if end {self.pinch=None;return Output::None;}
            if let Some(pt)=points.iter_mut().find(|pt|pt.0==id){pt.1=p;}
            let (x,y)=distance(points[0].1,points[1].1,1.);
            let span=x.hypot(y);
            if span>=16. && (span>=*base*1.32 || span<=*base/1.32) {
                let step=if span>*base {120}else{-120};
                *base=span;
                return Output::Zoom(step);
            }
            return Output::None;
        }
        let Some(mut f) = self.finger.filter(|f| f.id == id) else { return Output::None };
        let (x, y) = distance(p, f.origin, f.scale);
        let mut started = false;
        if f.phase == Phase::Pending && x.hypot(y) >= SLOP {
            self.tap = None;
            f.phase = if !end && ((f.mode == Mode::Horizontal && x.abs() > y.abs()) ||
                (matches!(f.mode,Mode::FileSurface(_)) && now.saturating_duration_since(f.began)>=Duration::from_millis(330))) {
                started = true;
                Phase::Drag
            } else if f.mode != Mode::Tap && y.abs() >= x.abs() {
                Phase::Pan
            } else {
                Phase::Rejected
            };
        }
        let output = match f.phase {
            Phase::Pending if end => {
                let previous = self.tap.take();
                let elapsed = now.saturating_duration_since(f.began);
                if matches!(f.mode, Mode::Target(_) | Mode::ContextTarget(_) | Mode::File(_) | Mode::FileCell(..) | Mode::FileSurface(_)) && f.mode != mode {
                    Output::None
                } else if elapsed >= HOLD && matches!(f.mode, Mode::Context | Mode::ContextTarget(_) | Mode::File(_) | Mode::FileCell(..) | Mode::FileSurface(_)) {
                    Output::Context
                } else if let Mode::File(key) | Mode::FileCell(key,_) = f.mode {
                    if previous.is_some_and(|(k, at, t)| {
                        let (dx, dy) = distance(at, p, f.scale);
                        k == key && dx.hypot(dy) <= 14. && now.saturating_duration_since(t) <= Duration::from_millis(450)
                    }) {
                        Output::Double
                    } else {
                        self.tap = Some((key, p, now));
                        Output::Tap
                    }
                } else { Output::Tap }
            }
            Phase::Drag if end => Output::End,
            Phase::Drag if started => Output::StartMove,
            Phase::Drag => Output::Move,
            Phase::Pan => {
                let dy = distance(p, f.last, f.scale).1;
                let dt = now.saturating_duration_since(f.moved).as_secs_f32();
                if dt > 0.090 { self.velocity = 0.; }
                if dy != 0. {
                    let rate = (dy / dt.max(0.008)).clamp(-2300., 2300.);
                    if rate.signum() != self.velocity.signum() { self.velocity = 0.; }
                    self.velocity = self.velocity * 0.45 + rate * 0.55;
                    f.last = p;
                    f.moved = now;
                }
                if end && animate && self.velocity.abs() > 70. {
                    self.coast = Some(now);
                }
                if dy == 0. { Output::None } else { Output::Scroll(dy) }
            }
            _ => Output::None,
        };
        self.finger = (!end).then_some(f);
        output
    }

    fn tick(&mut self, now: Instant, animate: bool) -> Output {
        let Some(t) = self.coast else { return Output::None };
        let dt = now.saturating_duration_since(t).as_secs_f32();
        if !animate || dt > 0.12 || self.velocity.abs() < 18. {
            self.coast = None;
            return Output::None;
        }
        self.coast = Some(now);
        let old = self.velocity;
        self.velocity *= (-7.8 * dt).exp();
        Output::Scroll((old - self.velocity) / 7.8)
    }
}

#[derive(Clone, Copy)]
struct Local { window: usize, point: Point, scroll: Option<f32>, message: u32 }

thread_local! {
    static GESTURES: RefCell<HashMap<usize, Gesture>> = RefCell::new(HashMap::new());
    static LOCAL: Cell<Option<Local>> = const { Cell::new(None) };
}

fn local(hwnd: HWND) -> Option<Local> {
    LOCAL.get().filter(|l| l.window == hwnd.0 as usize)
}

pub fn client_point(hwnd: HWND) -> Option<Point> { local(hwnd).map(|l| l.point) }
pub fn scroll_dip(hwnd: HWND) -> Option<f32> { local(hwnd)?.scroll }

pub fn stop_scroll(hwnd: HWND) {
    GESTURES.with_borrow_mut(|all| {
        if let Some(g) = all.get_mut(&(hwnd.0 as usize)) {
            g.coast = None;
            g.velocity = 0.;
        }
    });
    unsafe { let _ = KillTimer(Some(hwnd), TIMER); }
}

// 按行滚动保留不足一行的余量。
pub fn scroll_lines(hwnd: HWND, line_dip: f32) -> Option<i32> {
    let delta = scroll_dip(hwnd)?;
    GESTURES.with_borrow_mut(|all| {
        let g = all.get_mut(&(hwnd.0 as usize))?;
        g.steps += delta / line_dip.max(1.);
        let lines = g.steps.trunc() as i32;
        g.steps -= lines as f32;
        Some(lines)
    })
}

fn read_point(hwnd: HWND, wp: WPARAM) -> Option<(Point, u32, f32)> {
    unsafe {
        let mut info = POINTER_INFO::default();
        GetPointerInfo(wp.0 as u16 as u32, &mut info).ok()?;
        if info.pointerType != PT_TOUCH || !ScreenToClient(hwnd, &mut info.ptPixelLocation).as_bool() {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi == 0 { 1. } else { dpi as f32 / 96. };
        Some(((info.ptPixelLocation.x, info.ptPixelLocation.y), info.pointerFlags.0, scale))
    }
}

pub fn target_key(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

pub fn down_dip(hwnd: HWND, msg: u32, wp: WPARAM) -> Option<(f32, f32)> {
    if msg != WM_POINTERDOWN { return None; }
    let (p, _, scale) = read_point(hwnd, wp)?;
    Some(distance(p, (0, 0), scale))
}

pub fn target_point(hwnd: HWND, msg: u32, wp: WPARAM) -> Option<(Point, f32)> {
    if !matches!(msg, WM_POINTERDOWN | WM_POINTERUP) { return None; }
    read_point(hwnd, wp).map(|(p, _, scale)| (p, scale))
}

fn packed(p: Point) -> LPARAM {
    LPARAM((p.0 as u16 as usize | ((p.1 as u16 as usize) << 16)) as isize)
}

fn promoted_touch(extra: usize) -> bool { extra & 0xffff_ff80 == 0xff51_5780 }

fn emit(hwnd: HWND, out: Output, anchor: Point, point: Point) {
    let send = |message, buttons: usize, p: Point, scroll: Option<f32>| unsafe {
        if !IsWindow(Some(hwnd)).as_bool() { return; }
        let mut at = windows::Win32::Foundation::POINT { x: p.0, y: p.1 };
        if scroll.is_some() && !windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut at).as_bool() { return; }
        let old = LOCAL.replace(Some(Local { window: hwnd.0 as usize, point: p, scroll, message }));
        SendMessageW(hwnd, message, Some(WPARAM(buttons)), Some(packed((at.x, at.y))));
        LOCAL.set(old);
    };
    match out {
        Output::None => {}
        Output::Zoom(delta) => send(WM_MOUSEWHEEL, ((delta as u16 as usize)<<16)|8,anchor,Some(0.)),
        Output::Scroll(dy) => {
            let delta = (dy / 0.55).round().clamp(-32767., 32767.) as i16;
            send(WM_MOUSEWHEEL, (delta as u16 as usize) << 16, anchor, Some(dy));
        }
        Output::Cancel => unsafe {
            send(WM_CANCELMODE, 0, (0, 0), None);
            if GetCapture() == hwnd { let _ = ReleaseCapture(); }
        }
        Output::Start | Output::StartMove => {
            send(WM_LBUTTONDOWN, 1, anchor, None);
            if out == Output::StartMove { send(WM_MOUSEMOVE, 1, point, None); }
        }
        Output::Move => send(WM_MOUSEMOVE, 1, point, None),
        Output::End => send(WM_LBUTTONUP, 0, point, None),
        Output::Tap | Output::Double | Output::Context => {
            let (down, up, button) = match out {
                Output::Context => (WM_RBUTTONDOWN, WM_RBUTTONUP, 2),
                Output::Double => (WM_LBUTTONDBLCLK, WM_LBUTTONUP, 1),
                _ => (WM_LBUTTONDOWN, WM_LBUTTONUP, 1),
            };
            send(down, button, point, None);
            send(up, 0, point, None);
        }
    }
}

// 在借用窗口业务状态之前调用，只有已接管的触摸序列会返回处理结果。
pub fn handle(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM, mode: Mode) -> Option<LRESULT> {
    let key = hwnd.0 as usize;
    if (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&msg) {
        if local(hwnd).is_some_and(|l| l.message == msg) { return None; }
        let owned = GESTURES.with_borrow(|all| all.get(&key).is_some_and(|g|
            !g.ids.is_empty() || g.accepted.is_some_and(|at| at.elapsed() < Duration::from_millis(450))));
        if owned && promoted_touch(unsafe { GetMessageExtraInfo() }.0 as usize) { return Some(LRESULT(0)); }
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL | WM_MBUTTONDOWN)
            && GESTURES.with_borrow(|all| all.contains_key(&key))
        {
            stop_scroll(hwnd);
            GESTURES.with_borrow_mut(|all| { if let Some(g) = all.get_mut(&key) { g.tap = None; } });
        }
        return None;
    }
    if matches!(msg, WM_CANCELMODE | WM_KILLFOCUS | WM_DPICHANGED | WM_DESTROY | WM_NCDESTROY
        | WM_DISPLAYCHANGE | WM_CAPTURECHANGED | WM_KEYDOWN)
        || (msg == WM_SHOWWINDOW && wp.0 == 0)
        || (msg == WM_ACTIVATE && wp.0 as u16 == 0)
    {
        let state = GESTURES.with_borrow_mut(|all| {
            if matches!(msg, WM_DESTROY | WM_NCDESTROY) {
                return all.remove(&key).map(|g| (g.coast.is_some(), Output::None));
            }
            let g = all.get_mut(&key)?;
            if msg == WM_CAPTURECHANGED && !g.finger.is_some_and(|f| f.phase == Phase::Drag) {
                return None;
            }
            Some((g.coast.is_some(), g.retire()))
        });
        if let Some((running, out)) = state {
            if running { unsafe { let _ = KillTimer(Some(hwnd), TIMER); } }
            if !matches!(msg, WM_CANCELMODE | WM_CAPTURECHANGED) {
                emit(hwnd, out, (0, 0), (0, 0));
            }
        }
        return None;
    }
    let animate = || crate::effective_motion_level() == 2;
    if msg == WM_TIMER && wp.0 == TIMER {
        let (out, anchor, running) = GESTURES.with_borrow_mut(|all| {
            let Some(g) = all.get_mut(&key) else { return (Output::None, (0, 0), false) };
            (g.tick(Instant::now(), animate()), g.anchor, g.coast.is_some())
        });
        if !running { unsafe { let _ = KillTimer(Some(hwnd), TIMER); } }
        emit(hwnd, out, anchor, anchor);
        return Some(LRESULT(0));
    }
    if !matches!(msg, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED) {
        return None;
    }
    let id = wp.0 as u16 as u32;
    let down = msg == WM_POINTERDOWN;
    if !down {
        let (active, canceled) = GESTURES.with_borrow_mut(|all| {
            let Some(g) = all.get_mut(&key) else { return (false, false) };
            let retired = g.retired.contains(&id);
            if retired && msg != WM_POINTERUPDATE { g.retired.retain(|&i| i != id); }
            (g.ids.contains(&id), retired)
        });
        if !active { return canceled.then_some(LRESULT(0)); }
    }
    let sample = read_point(hwnd, wp);
    if down && sample.is_none() { return None; }
    let (point, flags, scale) = sample.unwrap_or(((0, 0), POINTER_FLAG_CANCELED.0, 1.));
    let canceled = flags & POINTER_FLAG_CANCELED.0 != 0 || msg == WM_POINTERCAPTURECHANGED;
    let now = Instant::now();
    if down {
        let mut others = Vec::new();
        GESTURES.with_borrow_mut(|all| {
            for (&other, g) in all.iter_mut() {
                if other != key && (g.finger.is_some() || g.coast.is_some()) {
                    others.push((other, g.cancel()));
                }
            }
        });
        for (other, out) in others {
            let target = HWND(other as *mut _);
            unsafe { let _ = KillTimer(Some(target), TIMER); }
            emit(target, out, (0, 0), (0, 0));
        }
    }
    let (out, anchor, timer, was_running) = GESTURES.with_borrow_mut(|all| {
        let g = all.entry(key).or_default();
        let was_running = g.coast.is_some();
        g.accepted = Some(now);
        let out = if canceled {
            g.ids.retain(|&i| i != id);
            g.cancel()
        } else if down {
            g.begin(id, mode, point, scale, now, flags & POINTER_FLAG_PRIMARY.0 != 0)
        } else {
            g.update(id, point, now, msg == WM_POINTERUP, mode, animate())
        };
        (out, g.anchor, g.coast.is_some(), was_running)
    });
    if timer && !was_running {
        if unsafe { SetTimer(Some(hwnd), TIMER, 16, None) } == 0 { stop_scroll(hwnd); }
    } else if !timer && was_running {
        unsafe { let _ = KillTimer(Some(hwnd), TIMER); }
    }
    emit(hwnd, out, anchor, point);
    Some(LRESULT(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_contact_is_consumed_once_and_pen_signature_passes() {
        let t = Instant::now();
        let mut g = Gesture::default();
        assert_eq!(g.begin(41, Mode::Scroll, (4, 7), 1., t, true), Output::None);
        assert_eq!(g.update(42, (4, 7), t, true, Mode::Scroll, true), Output::None);
        assert_eq!(g.update(41, (5, 7), t, true, Mode::Scroll, true), Output::Tap);
        assert_eq!(g.update(41, (5, 7), t, true, Mode::Scroll, true), Output::None);
        assert!(promoted_touch(0xff51_5789));
        assert!(!promoted_touch(0xff51_5709));
        assert!(!promoted_touch(0));
    }

    #[test]
    fn files_zoom_and_hold_drag_are_exclusive() {
        let mut g=Gesture::default();
        let now=Instant::now();
        let mode=Mode::FileSurface(false);
        g.begin(1,mode,(0,0),1.,now,true);
        g.begin(2,Mode::FileCell(3,false),(100,0),1.,now,false);
        for (x,output) in [(122,Output::None),(140,Output::Zoom(120)),(100,Output::Zoom(-120))] {
            assert_eq!(g.update(2,(x,0),now,false,Mode::Scroll,true),output);
        }
        for id in [1,2]{assert_eq!(g.update(id,(0,0),now,true,mode,true),Output::None);}
        g.begin(1,mode,(0,0),1.,now,true);
        let later=now+Duration::from_millis(400);
        assert_eq!(g.update(1,(15,30),later,false,mode,true),Output::StartMove);
        assert_eq!(g.update(1,(15,30),later,true,mode,true),Output::End);
        g.begin(1,mode,(0,0),1.,later,true);
        g.begin(2,Mode::FileSurface(true),(100,0),1.,later,false);
        assert_eq!(g.update(2,(170,0),later,false,mode,true),Output::None);
    }

    #[test]
    fn touch_long_press_and_double_require_stable_target() {
        let mut g = Gesture::default();
        let f = Mode::File(72);
        let p = (3, 4);
        let mut t = Instant::now();
        g.begin(1, f, p, 1., t, true);
        t += HOLD;
        assert_eq!(g.update(1, p, t, true, f, true), Output::Context);
        for (mode, expected) in [(f, Output::Tap), (f, Output::Double), (Mode::File(8), Output::None)] {
            t += Duration::from_millis(40);
            g.begin(1, f, p, 1., t, true);
            assert_eq!(g.update(1, p, t, true, mode, true), expected);
        }
        g.begin(1, Mode::Target(2), p, 1., t, true);
        assert_eq!(g.update(1, p, t, true, Mode::Target(3), true), Output::None);
    }

    #[test]
    fn touch_pan_is_dpi_correct_and_stops_on_next_contact() {
        let mut g = Gesture::default();
        let t = Instant::now();
        let mode = Mode::Scroll;
        g.begin(3, mode, (-30, -15), 1.5, t, true);
        let at = |ms| t + Duration::from_millis(ms);
        assert_eq!(g.update(3, (-29, -30), at(17), false, mode, true), Output::Scroll(-10.));
        assert_eq!(g.update(3, (-28, -30), at(20), true, mode, true), Output::None);
        let Output::Scroll(a) = g.tick(at(36), true) else { panic!() };
        let Output::Scroll(b) = g.tick(at(52), true) else { panic!() };
        assert!(a < b && b < 0.);
        g.begin(4, mode, (2, 2), 1., at(53), true);
        assert_eq!(g.tick(at(60), true), Output::None);
        assert_eq!(g.update(4, (2, 2), at(62), true, mode, true), Output::None);
        assert_eq!(packed((-1, -2)).0 as u32, 0xfffe_ffff);
    }

    #[test]
    fn touch_drag_cancel_and_second_finger_never_click() {
        let mut g = Gesture::default();
        let t = Instant::now();
        let p = (9, 9);
        assert_eq!(g.begin(1, Mode::Drag, p, 1., t, true), Output::Start);
        assert_eq!(g.begin(2, Mode::Drag, p, 1., t, false), Output::Cancel);
        for id in [2, 1] { assert_eq!(g.update(id, p, t, true, Mode::Drag, true), Output::None); }
        assert!(g.ids.is_empty());
        g.begin(3, Mode::Horizontal, p, 1., t, true);
        assert_eq!(g.update(3, (30, 11), t, false, Mode::Horizontal, true), Output::StartMove);
        assert_eq!(g.retire(), Output::Cancel);
        assert!(g.retired.contains(&3));
        assert_eq!(g.update(3, (30, 11), t, true, Mode::Horizontal, true), Output::None);
    }

    #[test]
    fn touch_reduced_motion_and_abandoned_swipe_have_no_coast() {
        let t = Instant::now();
        let mut g = Gesture::default();
        g.begin(1, Mode::Context, (0, 0), 1., t, true);
        assert_eq!(g.update(1, (0, 16), t + HOLD, true, Mode::Context, false), Output::Scroll(16.));
        assert_eq!(g.tick(t + HOLD, true), Output::None);
        g.begin(2, Mode::Context, (0, 0), 1., t + HOLD, true);
        assert_eq!(g.update(2, (27, 2), t + HOLD, true, Mode::Context, true), Output::None);
        g.begin(3, Mode::Tap, (0, 0), 1., t + HOLD, true);
        assert_eq!(g.update(3, (1, 32), t + HOLD, true, Mode::Tap, true), Output::None);
    }
}

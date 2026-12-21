use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use windows::{
    Win32::{Foundation::*, System::DataExchange::COPYDATASTRUCT, UI::WindowsAndMessaging::*},
    core::BOOL,
};

pub const REQUEST_ID: u32 = WM_APP + 0x449;
pub const MAGIC: usize = 0x4C544D34;
pub const LIMIT: usize = 16384;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub enum Action {
    Window {
        cmd: Option<bool>,
        cwd: PathBuf,
    },
    New {
        cmd: Option<bool>,
        cwd: Option<PathBuf>,
    },
    Close,
    ClosePane,
    Focus(usize),
    Cycle(bool),
    Split(bool),
    Rename(String),
    Settings,
    SwitchUi(String),
}
#[derive(Debug, PartialEq)]
enum Operation {
    Window(Option<bool>, PathBuf),
    Existing(u32, Action),
    Help,
}
const HELP: &str = "Luma 终端命令行\n  luma new-window [--cmd | --powershell] [--cwd 路径]\n  luma new-tab [--cmd | --powershell] [--cwd 路径]\n  luma close-tab | close-pane | next-tab | prev-tab\n  luma focus-tab 序号（从 1 开始）\n  luma rename-tab 标题\n  luma split-pane [--horizontal | --vertical]\n  luma settings\n  luma switch-ui 版本名   |   luma rollback-ui\n  luma -w 宿主PID 操作\n终端内默认定位当前窗口。-w 0 选择最前面的 Luma 窗口。关闭活动会话须在窗口内确认一次。";
pub fn valid_version(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn parse(mut args: Vec<String>, inherited: u32) -> Result<Operation, &'static str> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "-h" | "--help") {
        return Ok(Operation::Help);
    }
    let mut target = inherited;
    if matches!(args[0].as_str(), "-w" | "--window") {
        if args.len() < 3 {
            return Err("需要窗口编号及操作");
        }
        target = args[1].parse().map_err(|_| "窗口编号无效")?;
        args.drain(0..2);
    }
    let verb = args.remove(0);
    let action = match verb.as_str() {
        "new-window" | "nw" | "new-tab" | "nt" => {
            let mut cmd = None;
            let mut cwd = None;
            let mut iter = args.into_iter();
            while let Some(a) = iter.next() {
                match a.as_str() {
                    "--cmd" | "--powershell" if cmd.is_none() => cmd = Some(a == "--cmd"),
                    "--cwd" | "-d" if cwd.is_none() => {
                        let d = PathBuf::from(iter.next().ok_or("需要目录参数")?);
                        if !d.is_dir() {
                            return Err("工作目录不存在");
                        }
                        cwd = Some(std::path::absolute(d).map_err(|_| "工作目录无效")?);
                    }
                    _ => return Err("不支持的参数或重复指定了 Shell"),
                }
            }
            if matches!(verb.as_str(), "nw" | "new-window") {
                let cwd = match cwd {
                    Some(dir) => dir,
                    None => std::env::current_dir().map_err(|_| "当前目录不可用")?,
                };
                if inherited != 0 || target != 0 {
                    return Ok(Operation::Existing(target, Action::Window { cmd, cwd }));
                }
                return Ok(Operation::Window(cmd, cwd));
            }
            Action::New { cmd, cwd }
        }
        "close-tab" | "ct" if args.is_empty() => Action::Close,
        "close-pane" if args.is_empty() => Action::ClosePane,
        "next-tab" if args.is_empty() => Action::Cycle(true),
        "prev-tab" if args.is_empty() => Action::Cycle(false),
        "settings" if args.is_empty() => Action::Settings,
        "focus-tab" | "ft" if args.len() == 1 => Action::Focus(
            args[0]
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .ok_or("标签序号从 1 开始")?,
        ),
        "split-pane" | "sp" => match args.first().map(String::as_str) {
            Some("--horizontal" | "-H") if args.len() == 1 => Action::Split(true),
            None | Some("--vertical" | "-V") if args.len() <= 1 => Action::Split(false),
            _ => return Err("请选择 --horizontal 或 --vertical"),
        },
        "switch-ui" if args.len() == 1 && valid_version(&args[0]) => {
            Action::SwitchUi(args.remove(0))
        }
        "rollback-ui" if args.is_empty() => Action::SwitchUi(String::new()),
        "rename-tab" if !args.is_empty() => {
            let name = args.join(" ");
            if name.chars().count() > 64 || name.chars().any(char::is_control) {
                return Err("标题应为 64 字符以内的单行文字");
            }
            Action::Rename(name)
        }
        _ => return Err("命令或参数不正确，运行 luma --help 查看用法"),
    };
    Ok(Operation::Existing(target, action))
}
struct Find {
    pid: u32,
    hwnd: Option<HWND>,
}
unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let find = &mut *(data.0 as *mut Find);
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf) as usize;
        if !buf[..n]
            .iter()
            .copied()
            .eq("LumaTerminalWindow".encode_utf16())
        {
            return BOOL(1);
        }
        let mut id = 0usize;
        if SendMessageTimeoutW(
            hwnd,
            REQUEST_ID,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            400,
            Some(&mut id),
        )
        .0 != 0
            && id != 0
            && (find.pid == 0 || id == find.pid as usize)
        {
            find.hwnd = Some(hwnd);
            return BOOL(0);
        }
    }
    BOOL(1)
}
fn deliver(pid: u32, a: Action) -> Result<(), &'static str> {
    let mut find = Find { pid, hwnd: None };
    unsafe {
        let _ = EnumWindows(
            Some(find_window),
            LPARAM(std::ptr::from_mut(&mut find) as isize),
        );
        let hwnd = find
            .hwnd
            .ok_or("没有找到目标 Luma 窗口，先执行 luma new-window")?;
        let mut bytes = serde_json::to_vec(&a).map_err(|_| "无法编码操作")?;
        if bytes.len() > LIMIT {
            return Err("参数过长");
        }
        let data = COPYDATASTRUCT {
            dwData: MAGIC,
            cbData: bytes.len() as u32,
            lpData: bytes.as_mut_ptr().cast(),
        };
        let mut answer = 0;
        if SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(std::ptr::from_ref(&data) as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            2500,
            Some(&mut answer),
        )
        .0 == 0
        {
            return Err("窗口未响应，操作结果待核对");
        }
        match answer {
            1 => Ok(()),
            2 => {
                println!("请在终端窗口确认关闭。");
                Ok(())
            }
            _ => Err("当前有未完成的对话框或目标标签不可用"),
        }
    }
}
pub fn launch_window(cmd: Option<bool>, cwd: &std::path::Path) -> std::io::Result<()> {
    launch_window_at(cmd, cwd, None)
}
pub fn launch_window_at(
    cmd: Option<bool>,
    cwd: &std::path::Path,
    pos: Option<(i32, i32)>,
) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe()?.with_file_name("luma-terminal.exe");
    let mut child = Command::new(exe);
    if let Some(use_cmd) = cmd {
        child.arg(if use_cmd { "--cmd" } else { "--powershell" });
    }
    if let Some((x, y)) = pos {
        child.arg("--pos").arg(format!("{x},{y}"));
    }
    child
        .arg("--cwd")
        .arg(cwd)
        .env_remove("LUMA_WINDOW_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}
pub fn run(args: Vec<String>) -> i32 {
    let id = std::env::var("LUMA_WINDOW_ID")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let result = match parse(args, id) {
        Ok(Operation::Help) => {
            println!("{HELP}");
            return 0;
        }
        Ok(Operation::Window(cmd, cwd)) => {
            launch_window(cmd, &cwd).map_err(|_| "无法启动同目录终端")
        }
        Ok(Operation::Existing(pid, a)) => deliver(pid, a),
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn op(s: &str) -> Result<Operation, &'static str> {
        parse(s.split_whitespace().map(str::to_owned).collect(), 42)
    }
    #[test]
    fn switch_uses_version_names_only() {
        assert_eq!(
            op("switch-ui v8"),
            Ok(Operation::Existing(42, Action::SwitchUi("v8".into())))
        );
        assert_eq!(
            op("rollback-ui"),
            Ok(Operation::Existing(42, Action::SwitchUi(String::new())))
        );
        for arg in [
            "switch-ui ..",
            "switch-ui D:/other",
            "switch-ui",
            "switch-ui v8 -x",
        ] {
            assert!(op(arg).is_err());
        }
    }
    #[test]
    fn closing_never_accepts_a_bypass() {
        assert_eq!(op("ct"), Ok(Operation::Existing(42, Action::Close)));
        for s in [
            "ct --force",
            "close-pane --yes",
            "close-tab -f",
            "focus-tab 0",
            "new-tab --cmd --powershell",
            "sp -H -V",
        ] {
            assert!(op(s).is_err())
        }
    }
    #[test]
    fn targets_and_names() {
        assert_eq!(
            op("-w 12 ft 3"),
            Ok(Operation::Existing(12, Action::Focus(2)))
        );
        assert_eq!(
            op("rename-tab 编译 输出"),
            Ok(Operation::Existing(42, Action::Rename("编译 输出".into())))
        );
    }
    #[test]
    fn nested_windows_are_launched_by_the_view() {
        let cwd = std::env::current_dir().unwrap();
        for (args, id) in [("nw --cmd", 42), ("-w 0 new-window --cmd", 0)] {
            assert_eq!(
                op(args),
                Ok(Operation::Existing(
                    id,
                    Action::Window {
                        cmd: Some(true),
                        cwd: cwd.clone()
                    }
                ))
            );
        }
        assert_eq!(
            parse(vec!["nw".into()], 0),
            Ok(Operation::Window(None, cwd))
        );
    }
}

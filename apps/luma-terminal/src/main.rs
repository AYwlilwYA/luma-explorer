#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod bridge;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod commands;
#[cfg_attr(not(windows), allow(dead_code))]
mod merge;
#[cfg(windows)]
mod delegation;
#[cfg(windows)]
mod palette;
#[cfg(windows)]
mod prefs;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod terminal;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod watch;

#[cfg(not(windows))]
fn main() {
    eprintln!("Luma 终端需要 Windows。");
}

#[cfg(windows)]
fn main() {
    use session::{COLORS, Colors, Shell};
    let _ = tracing_subscriber::fmt()
        .with_env_filter({
            let level = std::env::var("LUMA_TERMINAL_LOG")
                .ok()
                .and_then(|s| s.parse::<tracing::level_filters::LevelFilter>().ok())
                .unwrap_or(tracing::level_filters::LevelFilter::OFF);
            tracing_subscriber::EnvFilter::new(format!("off,luma_terminal={level}"))
        })
        .with_writer(std::io::stderr)
        .try_init();
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "--terminal-handoff") {
        if let Err(e) = delegation::serve(args.skip(1)) {
            tracing::error!(error=%e,"系统控制台接入失败");
            std::process::exit(1);
        }
        return;
    }
    if let Some(first) = args.peek()
        && let Some(v) = first.to_str()
        && (!v.starts_with('-') || matches!(v, "-w" | "--window" | "--help" | "-h"))
    {
        std::process::exit(commands::run(
            args.map(|s| s.to_string_lossy().into_owned()).collect(),
        ))
    }
    let mut view = false;
    let mut cwd = std::env::current_dir().unwrap_or_default();
    let mut shell = if prefs::Prefs::load().default_cmd {
        Shell::Cmd
    } else {
        Shell::PowerShell
    };
    let mut colors = Colors::Auto;
    let mut pos: Option<(i32, i32)> = None;
    while let Some(arg) = args.next() {
        if arg == "--luma-view" {
            view = true;
        } else if arg == "--cwd" {
            let Some(path) = args.next() else {
                std::process::exit(2)
            };
            cwd = path.into();
        } else if arg == "--pos" {
            let Some(val) = args.next() else {
                std::process::exit(2)
            };
            if let Some(s) = val.to_str()
                && let Some((xs, ys)) = s.split_once(',')
                && let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>())
            {
                pos = Some((x, y));
            }
        } else if arg == "--powershell" {
            shell = Shell::PowerShell;
        } else if arg == "--cmd" {
            shell = Shell::Cmd;
        } else if arg == "--force-color" {
            colors = Colors::Always;
        } else if arg == "--no-color" {
            colors = Colors::Never;
        } else if arg == "--self-test" {
            let _ = COLORS.set(colors);
            for kind in [Shell::Cmd, Shell::PowerShell] {
                if let Err(error) = session::probe(kind, std::env::temp_dir()) {
                    eprintln!("{} {error}", kind.title());
                    std::process::exit(1);
                }
                eprintln!("{} PTY OK", kind.title());
            }
            return;
        } else {
            std::process::exit(2);
        }
    }
    let _ = COLORS.set(colors);
    tracing::debug!(?colors, ?shell, "终端颜色策略");
    if !view {
        if let Err(e) = bridge::serve(cwd) {
            tracing::error!(error=%e,"会话宿主异常退出");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = bridge::connect() {
        tracing::error!(error=%e,"无法连接会话宿主");
        std::process::exit(1);
    }
    if let Err(e) = ui::run(shell, cwd, pos) {
        tracing::error!(error=%e, "窗口初始化失败");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod grid_tests {
    #[test]
    fn split_truncating_wide_cells_allows_redraw() {
        for width in [10u16, 57, 73, 117] {
            let mut p = vt100::Parser::new(24, 118, 500);
            let row = format!("{}中", "a".repeat(usize::from(width - 1)));
            p.process(row.as_bytes());
            assert!(p.screen().cell(0, width - 1).unwrap().is_wide());
            p.screen_mut().set_size(24, width);
            p.process(format!("\x1b[1;{width}HX").as_bytes());
            assert_eq!(p.screen().cell(0, width - 1).unwrap().contents(), "X");
            p.screen_mut().set_size(24, 118);
            p.process(b"\x1b[2J");
        }
    }

    #[test]
    fn intact_wide_cells_survive_resize() {
        let mut p = vt100::Parser::new(24, 118, 500);
        p.process("中文".as_bytes());
        p.screen_mut().set_size(12, 57);
        assert!(p.screen().cell(0, 2).unwrap().is_wide());
        assert!(p.screen().cell(0, 3).unwrap().is_wide_continuation());
    }

    #[test]
    fn history_preserves_blank_tail_and_style() {
        let mut p = vt100::Parser::new(2, 118, 6000);
        p.process("中文\x1b[44m \x1b[0m\r\n\r\nend".as_bytes());
        p.screen_mut().set_scrollback(16);
        assert_eq!(
            p.screen().cell(0, 4).unwrap().bgcolor(),
            vt100::Color::Idx(4)
        );
        assert_eq!(
            p.screen().cell(0, 117).unwrap().bgcolor(),
            vt100::Color::Default
        );
        assert!(p.screen().cell(0, 118).is_none());
        assert!(p.screen().contents().starts_with("中文"));
        assert!(!p.screen().contents_formatted().is_empty());
        assert!(p.screen().contents_diff(p.screen()).is_empty());
    }
}

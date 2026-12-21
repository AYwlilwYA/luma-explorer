#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod gpu_pdh;
#[cfg(windows)]
mod inspect;
#[cfg(any(windows, test))]
mod model;
#[cfg(windows)]
mod sample;
#[cfg(windows)]
mod services;
#[cfg(windows)]
mod shortcut;
#[cfg(any(windows, test))]
mod tree;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    if std::env::args_os().skip(1).eq([std::ffi::OsString::from("--shortcut")]) {
        std::process::exit(shortcut::run());
    }
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .try_init();
    window::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("任务管理器仅支持 Windows。")
}

#[cfg(windows)]
#[path = "../commands.rs"]
mod commands;
#[cfg(windows)]
fn main() {
    std::process::exit(commands::run(
        std::env::args_os()
            .skip(1)
            .map(|s| s.to_string_lossy().into_owned())
            .collect(),
    ));
}
#[cfg(not(windows))]
fn main() {
    eprintln!("需要 Windows。")
}

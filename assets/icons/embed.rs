use std::{env, fs, path::{Path, PathBuf}, process::Command};

#[allow(dead_code)]
#[path = "../../crates/luma-ui/src/terminal_emblem.rs"]
mod terminal_emblem;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/embed.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../crates/luma-ui/src/terminal_emblem.rs");
    println!("cargo:rerun-if-env-changed=RC_EXE");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }

    let rc = find_rc().expect("缺少 Windows SDK rc.exe，请安装 SDK 或指定 RC_EXE");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let package = env::var("CARGO_PKG_NAME").unwrap();
    let mut bins = vec![package.as_str()];
    match package.as_str() {
        "shell-host" => bins.extend(["Luma-Setup", "luma-snip"]),
        "luma-terminal" => bins.push("luma"),
        _ => {}
    }
    for bin in bins {
        let ico = manifest.join("../../assets/icons").join(format!("{bin}.ico"));
        println!("cargo:rerun-if-changed={}", ico.display());
        let bytes = if bin == "luma-terminal" {
            terminal_emblem::ico_bytes()
        } else {
            fs::read(&ico).unwrap_or_else(|e| panic!("无法读取 {bin}.ico：{e}"))
        };
        let valid = bytes.starts_with(&[0, 0, 1, 0]) && bytes.len() >= 38;
        assert!(valid, "{bin}.ico 缺少有效图标目录");
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        assert!(count >= 2 && bytes.len() >= 6 + count * 16, "{bin}.ico 缺少多尺寸图标");
        fs::write(out.join(format!("{bin}.ico")), bytes).expect("写入图标构建目录");
        let script = format!("{bin}.rc");
        let input = manifest.join(&script);
        if input.is_file() {
            println!("cargo:rerun-if-changed={}", input.display());
            fs::copy(input, out.join(&script)).expect("复制应用资源清单");
        } else {
            fs::write(out.join(&script), format!("1 ICON \"{bin}.ico\"\r\n")).expect("生成图标资源清单");
        }
        let result = format!("{bin}.res");
        let status = Command::new(&rc).current_dir(&out)
            .arg("/nologo").arg(format!("/fo{result}")).arg(&script)
            .status().unwrap_or_else(|e| panic!("无法运行 rc.exe：{e}"));
        assert!(status.success(), "未能编译 {bin} 的图标资源");
        println!("cargo:rustc-link-arg-bin={bin}={}", out.join(result).display());
    }
}

fn find_rc() -> Option<PathBuf> {
    if let Some(exe) = env::var_os("RC_EXE") {
        return fs::canonicalize(exe).ok().filter(|p| p.is_file());
    }
    let host = env::var("HOST").unwrap_or_default();
    let arch = if host.starts_with("aarch64") { "arm64" } else if host.starts_with("i686") { "x86" } else { "x64" };
    let default = Path::new(r"C:\Program Files (x86)\Windows Kits\10").to_owned();
    for base in [env::var_os("WindowsSdkDir").map(PathBuf::from), Some(default)].into_iter().flatten() {
        let Ok(versions) = fs::read_dir(base.join("bin")) else { continue };
        let best = versions.flatten().filter_map(|entry| {
            let version = entry.file_name().to_str()?.split('.')
                .map(str::parse::<u32>).collect::<Result<Vec<_>, _>>().ok()?;
            let exe = entry.path().join(arch).join("rc.exe");
            exe.is_file().then_some((version, exe))
        }).max_by_key(|(version, _)| version.clone());
        if let Some((_, exe)) = best { return Some(exe); }
    }
    env::split_paths(&env::var_os("PATH")?).filter(|path| path.is_absolute())
        .map(|dir| dir.join("rc.exe")).find(|exe| exe.is_file())
}

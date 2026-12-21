//! Background local project/workspace scanner for one-click Project Jump
//! (Terminal / VS Code / Explorer).

use shell_core::ProjectEntry;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_PROJECTS: usize = 64;

fn detect_project_marker(dir: &Path) -> Option<&'static str> {
    if dir.join("Cargo.toml").is_file() {
        return Some("Rust");
    }
    if dir.join("package.json").is_file() {
        return Some("Node");
    }
    if dir.join("pyproject.toml").is_file() || dir.join("requirements.txt").is_file() {
        return Some("Python");
    }
    if dir.join("go.mod").is_file() {
        return Some("Go");
    }
    if dir.join("CMakeLists.txt").is_file() {
        return Some("C/C++");
    }
    if dir.join(".git").exists() {
        return Some("Git");
    }
    None
}

fn should_skip_dir(name: &str) -> bool {
    matches!(
        name,
        "node_modules"
            | "target"
            | ".git"
            | ".hg"
            | ".svn"
            | "dist"
            | "build"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".cache"
            | "AppData"
            | "Windows"
            | "Program Files"
            | "Program Files (x86)"
            | "$Recycle.Bin"
    )
}

/// Scans `root` up to `max_depth` for project directories containing standard project markers.
pub fn scan_directory_for_projects(
    root: &Path,
    out: &mut Vec<ProjectEntry>,
    seen: &mut HashSet<String>,
    depth: usize,
    max_depth: usize,
) {
    if out.len() >= MAX_PROJECTS || depth > max_depth || !root.is_dir() {
        return;
    }

    if depth > 0
        && let Some(marker) = detect_project_marker(root)
    {
        let path_str = root.to_string_lossy().to_string();
        let key = path_str.to_lowercase();
        if seen.insert(key) {
            let name = root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path_str)
                .to_string();
            out.push(ProjectEntry::new(name, path_str, marker));
        }
        // Don't recurse deep into sub-crates once a project root is found.
        return;
    }

    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_PROJECTS {
            break;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || should_skip_dir(name) {
            continue;
        }
        scan_directory_for_projects(&path, out, seen, depth + 1, max_depth);
    }
}

/// Discovers local developer workspaces from `MY_SHELL_PROJECT_DIRS`,
/// `%APPDATA%\my-shell\projects.txt`, current executable ancestor, and common dev folders.
pub fn scan_default_projects() -> Vec<ProjectEntry> {
    let mut roots: Vec<PathBuf> = Vec::new();

    if let Ok(custom) = std::env::var("MY_SHELL_PROJECT_DIRS") {
        for part in custom.split(';') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                roots.push(PathBuf::from(trimmed));
            }
        }
    }

    if let Some(ad) = std::env::var_os("APPDATA") {
        let cfg = PathBuf::from(ad).join("my-shell").join("projects.txt");
        if let Ok(content) = fs::read_to_string(cfg) {
            for line in content.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    roots.push(PathBuf::from(trimmed));
                }
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        if let Some(parent) = cwd.parent() {
            roots.push(parent.to_path_buf());
        } else {
            roots.push(cwd);
        }
    }

    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(profile);
        for sub in ["Projects", "Code", "Workspace", "source\\repos", "Desktop"] {
            roots.push(home.join(sub));
        }
    }

    for drive_root in ["D:\\Projects", "E:\\Projects", "F:\\PC", "F:\\Projects"] {
        roots.push(PathBuf::from(drive_root));
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        if out.len() >= MAX_PROJECTS {
            break;
        }
        if root.is_dir() {
            scan_directory_for_projects(&root, &mut out, &mut seen, 0, 3);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_rust_and_node_projects_and_skips_target() {
        let root = std::env::temp_dir().join(format!("my_shell_proj_test_{}", std::process::id()));
        let rust_proj = root.join("my-shell");
        let node_proj = root.join("web-app");
        let ignored = root.join("node_modules").join("fake-pkg");

        fs::create_dir_all(&rust_proj).unwrap();
        fs::create_dir_all(&node_proj).unwrap();
        fs::create_dir_all(&ignored).unwrap();
        fs::write(rust_proj.join("Cargo.toml"), b"[package]\nname='x'\n").unwrap();
        fs::write(node_proj.join("package.json"), b"{}").unwrap();
        fs::write(ignored.join("package.json"), b"{}").unwrap();

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        scan_directory_for_projects(&root, &mut out, &mut seen, 0, 3);

        let names: Vec<(&str, &str)> = out
            .iter()
            .map(|p| (p.name.as_str(), p.marker.as_str()))
            .collect();
        assert!(names.contains(&("my-shell", "Rust")));
        assert!(names.contains(&("web-app", "Node")));
        assert!(!names.iter().any(|(n, _)| *n == "fake-pkg"));
        assert_eq!(out.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }
}

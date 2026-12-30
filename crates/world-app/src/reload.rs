//! The "Recharger" button: rebuilds the program and starts it again, on the same port and in the same window.
//!
//! Windows does not let a build replace a running program: in the project folder, the program runs from a copy
//! in `target/run`.

use crate::window;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Given to the program that takes over, followed by the port.
const RESUME: &str = "--reprendre=";

pub fn resumed_port() -> Option<u16> {
    std::env::args().find_map(|a| a.strip_prefix(RESUME)?.parse().ok())
}

/// The project folder, for a program in `target/<folder>` of it.
fn root_of(exe: &Path, folder: &str) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let target = dir.parent()?;
    let root = target.parent()?;
    (dir.ends_with(folder) && target.ends_with("target") && root.join("Cargo.toml").exists()).then(|| root.to_path_buf())
}

/// Copies the program to `target/run` under a new name, and removes the copies no longer running.
fn stage(built: &Path, root: &Path) -> std::io::Result<PathBuf> {
    let dir = root.join("target/run");
    fs::create_dir_all(&dir)?;
    for old in fs::read_dir(&dir)?.flatten() {
        let _ = fs::remove_file(old.path());
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let copy = dir.join(format!("world-app-{stamp}.exe"));
    fs::copy(built, &copy)?;
    Ok(copy)
}

/// Started from `target/release`, hands over to a copy so that the build stays free to replace it.
pub fn leave_build_folder() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(root) = root_of(&exe, "release") else { return };
    let Ok(copy) = stage(&exe, &root) else { return };
    if Command::new(copy).args(std::env::args_os().skip(1)).current_dir(&root).spawn().is_ok() {
        std::process::exit(0);
    }
}

fn newer(path: &Path, than: SystemTime) -> bool {
    if path.is_dir() {
        return fs::read_dir(path).into_iter().flatten().flatten().any(|e| newer(&e.path(), than));
    }
    path.metadata().and_then(|m| m.modified()).is_ok_and(|t| t > than)
}

/// Builds and starts the new program if the code changed since this one was built. `true`: this one must end.
/// The files of the page do not count: they are read again at each request.
pub fn restart_if_changed(port: u16) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let Some(root) = root_of(&exe, "run").or_else(|| root_of(&exe, "release")) else {
        return Ok(false);
    };
    let built = exe.metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    if !["crates", "Cargo.toml", "Cargo.lock", ".cargo"].iter().any(|p| newer(&root.join(p), built)) {
        return Ok(false);
    }
    if root_of(&exe, "run").is_none() {
        return Err("Le code a changé, mais ce programme tourne depuis target\\release : relancez-le à la main.".into());
    }
    build(&root)?;
    let copy = stage(&root.join("target/release/world-app.exe"), &root).map_err(|e| e.to_string())?;
    let mut args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with(RESUME)).collect();
    args.push(format!("{RESUME}{port}"));
    // Not `Command`: the next program would hold the connections of this one open, and the page would wait on them.
    if !window::start_detached(&copy, &args.join(" "), &root) {
        return Err("Le nouveau programme n'a pas pu être lancé.".into());
    }
    Ok(true)
}

fn build(root: &Path) -> Result<(), String> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    let cargo = Some(home.join(".cargo/bin/cargo.exe")).filter(|p| p.exists()).unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["build", "--release", "-p", "world-app"]).current_dir(root);
    // The linker of the project, as in `Lancer_WorldForge.bat`.
    let mingw = home.join(".llvm-mingw/bin");
    if mingw.exists() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = std::env::join_paths(std::iter::once(mingw).chain(std::env::split_paths(&path))) {
            command.env("PATH", path);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let done = command.output().map_err(|e| format!("cargo introuvable : {e}"))?;
    if done.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&done.stderr);
    let first = text.lines().position(|l| l.starts_with("error")).unwrap_or(0);
    Err(text.lines().skip(first).take(25).collect::<Vec<_>>().join("\n"))
}

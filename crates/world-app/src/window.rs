//! Own window of the program: the page shown without tabs nor address bar by the Chromium of the machine.
//!
//! Started plainly, the program opens that window and ends with it. With `WORLDFORGE_PORT` or `--serveur` it is a
//! plain server. `--fenetre` asks for the window even with `WORLDFORGE_PORT`.

use crate::reload;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tiny_http::{Header, Request, Response, Server};

const DEFAULT_PORT: u16 = 8088;
/// Ports tried in turn. A second start finds there the window of the first.
const PORTS: u16 = 10;

/// Shown while the first world is computed, replaced by the real page as soon as the server answers.
const LOADING_PAGE: &str = r##"<!DOCTYPE html>
<html lang="fr">
<head>
<meta charset="UTF-8" />
<meta name="google" content="notranslate" />
<title>WorldForge</title>
<style>
  body { margin: 0; height: 100vh; display: flex; flex-direction: column; align-items: center;
    justify-content: center; gap: 22px; background: #0b0f18; color: #8fa1bc;
    font: 15px "Segoe UI", system-ui, sans-serif; }
  div { width: 72px; height: 72px; border-radius: 50%;
    background: radial-gradient(circle at 30% 30%, #7dd3fc, #0284c7 60%, #0b2a45);
    animation: pulse 1.6s ease-in-out infinite alternate; }
  @keyframes pulse { from { opacity: 0.55; } to { opacity: 1; } }
</style>
</head>
<body>
<div></div>
<span id="text">Génération de la planète…</span>
<script>
  let failures = 0;
  async function check() {
    try {
      const res = await fetch("/api/state", { cache: "no-store" });
      if (res.ok) return location.reload();
      failures = 0;
    } catch {
      if (++failures === 10) document.getElementById("text").textContent = "WorldForge s'est arrêté.";
    }
    setTimeout(check, 150);
  }
  check();
</script>
</body>
</html>
"##;

/// Set once the first world is there: later panics only concern one request.
static STARTED: AtomicBool = AtomicBool::new(false);

/// The window, already on screen, and the listener that makes it wait.
pub struct Opening {
    port: u16,
    server: Arc<Server>,
    waiting: JoinHandle<()>,
}

impl Opening {
    /// Hands over the listener once there is a world to show.
    pub fn ready(self) -> (u16, Arc<Server>) {
        self.server.unblock();
        let _ = self.waiting.join();
        STARTED.store(true, Ordering::Relaxed);
        (self.port, self.server)
    }
}

/// To call first. Opens the window, or returns `None` for a plain server.
pub fn start() -> Option<Opening> {
    let asked = |name: &str| std::env::args().skip(1).any(|a| a == name);
    let port = std::env::var("WORLDFORGE_PORT").ok();
    let windowed = asked("--fenetre") || (port.is_none() && !asked("--serveur"));
    if !windowed {
        sys::attach_console();
    }
    show_panics(windowed);
    if !windowed {
        return None;
    }
    // After "Recharger", the window is already there.
    let resumed = reload::resumed_port();
    if resumed.is_none() {
        reload::leave_build_folder();
    }

    let first = port.and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
    let listener = match resumed {
        Some(port) => Some(rebind(port)),
        None => listen(first),
    };
    let Some(listener) = listener else {
        std::process::exit(0);
    };
    let port = listener.local_addr().expect("listening address").port();
    let server = Arc::new(Server::from_listener(listener, None).expect("server"));
    let waiting = {
        let server = Arc::clone(&server);
        thread::spawn(move || {
            while let Ok(req) = server.recv() {
                answer_waiting(req);
            }
        })
    };
    thread::spawn(move || {
        match resumed {
            Some(_) => wait_window_closed(),
            None => live_with_window(port),
        }
        std::process::exit(0);
    });
    Some(Opening { port, server, waiting })
}

/// The port of the program being replaced, free once that one has ended.
pub fn rebind(port: u16) -> TcpListener {
    let start = Instant::now();
    loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => return listener,
            Err(e) if start.elapsed() > Duration::from_secs(15) => panic!("Port {port} indisponible : {e}"),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Starts a program that inherits no handle of this one.
pub fn start_detached(exe: &Path, args: &str, dir: &Path) -> bool {
    sys::start_detached(exe, args, dir)
}

/// Returns when the window opened by an earlier program is closed.
fn wait_window_closed() {
    let profiles: Vec<PathBuf> = installed_browsers().iter().map(|exe| profile_of(exe)).collect();
    let mut free_since = Instant::now();
    while free_since.elapsed() < Duration::from_secs(2) {
        if profiles.iter().any(|p| in_use(p)) {
            free_since = Instant::now();
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// Takes the first free port, unless a WorldForge is met before: a window is then opened on it.
fn listen(first: u16) -> Option<TcpListener> {
    for port in first..=first.saturating_add(PORTS - 1) {
        if let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            return Some(listener);
        }
        if is_worldforge(port) {
            if open(port).is_none() {
                sys::open_in_default_browser(&url(port));
            }
            return None;
        }
    }
    Some(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap_or_else(|e| panic!("Aucun port disponible : {e}")))
}

fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

fn is_worldforge(port: u16) -> bool {
    let ask = || -> std::io::Result<Vec<u8>> {
        let timeout = Duration::from_secs(1);
        let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        write!(stream, "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")?;
        // The title is at the top of the page.
        let mut head = Vec::new();
        let mut part = [0; 1024];
        while head.len() < 4096 {
            match stream.read(&mut part) {
                Ok(n) if n > 0 => head.extend_from_slice(&part[..n]),
                _ => break,
            }
        }
        Ok(head)
    };
    ask().is_ok_and(|head| String::from_utf8_lossy(&head).contains("<title>WorldForge"))
}

fn answer_waiting(req: Request) {
    let page = matches!(req.url(), "/" | "/index.html");
    let header = |name: &str, value: &str| Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap();
    let resp = Response::from_string(if page { LOADING_PAGE } else { "" })
        .with_status_code(if page { 200 } else { 503 })
        .with_header(header("Content-Type", "text/html; charset=utf-8"))
        .with_header(header("Cache-Control", "no-store"));
    let _ = req.respond(resp);
}

/// Returns when the window is closed.
fn live_with_window(port: u16) {
    match open(port) {
        Some(browser) => browser.wait_closed(),
        None => {
            sys::open_in_default_browser(&url(port));
            sys::message(
                "WorldForge est ouvert dans votre navigateur.\n\nCliquez sur OK pour l'arrêter.",
                false,
            );
        }
    }
}

struct Browser {
    process: Child,
    profile: PathBuf,
}

impl Browser {
    /// The process started is not always the one that shows the window: with a profile already in use, or when
    /// started as administrator, it hands over to another and ends. What tells is the lock on the profile.
    fn wait_closed(mut self) {
        let _ = self.process.wait();
        // Time for another process to take the lock.
        let mut free_since = Instant::now();
        while free_since.elapsed() < Duration::from_secs(2) {
            if in_use(&self.profile) {
                free_since = Instant::now();
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
}

/// Chromium keeps this file open, not shared for deletion, as long as it uses the profile.
fn in_use(profile: &Path) -> bool {
    match std::fs::remove_file(profile.join("lockfile")) {
        Ok(()) => false,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Edge, on every Windows 11, then Chrome.
fn installed_browsers() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for exe in [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe"] {
        for root in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(path) = std::env::var_os(root).map(|r| Path::new(&r).join(exe)).filter(|p| p.exists()) {
                found.push(path);
            }
        }
    }
    found
}

fn profile_of(exe: &Path) -> PathBuf {
    let data = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("WorldForge");
    // Two browsers cannot share a profile.
    data.join(exe.file_stem().unwrap_or_default())
}

/// Opens a window on the server of that port with the first browser that accepts.
fn open(port: u16) -> Option<Browser> {
    for exe in installed_browsers() {
        let profile = profile_of(&exe);
        let mut user_data = std::ffi::OsString::from("--user-data-dir=");
        user_data.push(&profile);
        // Given each time: the browser does not find again the place it saves for an address with dots.
        let (w, h) = sys::screen_size();
        let started = Command::new(&exe)
            .arg(format!("--app={}", url(port)))
            .arg(user_data)
            .arg(format!("--window-size={},{}", w * 9 / 10, h * 9 / 10))
            .arg(format!("--window-position={},{}", w / 20, h / 25))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--hide-crash-restore-bubble",
                // Otherwise Edge offers to translate the page.
                "--lang=fr",
                "--disable-features=Translate",
                "--disable-sync",
                "--disable-extensions",
                "--disable-component-update",
                // Nothing may outlive the window.
                "--disable-background-mode",
                "--force_high_performance_gpu",
                "--disable-background-timer-throttling",
                "--disable-renderer-backgrounding",
            ])
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(process) = started {
            return Some(Browser { process, profile });
        }
    }
    None
}

/// Without a console, a program that cannot start would vanish without a word.
fn show_panics(windowed: bool) {
    if !windowed && sys::has_stderr() {
        return;
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        // One message is enough, and the end of the program would close it.
        static SHOWN: AtomicBool = AtomicBool::new(false);
        if !STARTED.load(Ordering::Relaxed) && !SHOWN.swap(true, Ordering::Relaxed) {
            let payload = info.payload();
            let text = payload.downcast_ref::<String>().map(String::as_str);
            let text = text.or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or("erreur inconnue");
            let place = info.location().map(|l| format!("\n\n({l})")).unwrap_or_default();
            sys::message(&format!("WorldForge n'a pas pu démarrer.\n\n{text}{place}"), true);
            std::process::exit(1);
        }
    }));
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(which: u32) -> Handle;
        fn SetStdHandle(which: u32, handle: Handle) -> i32;
        fn GetFileType(handle: Handle) -> u32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            creation: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
    }
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(owner: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            owner: Handle,
            verb: *const u16,
            file: *const u16,
            args: *const u16,
            dir: *const u16,
            show: i32,
        ) -> Handle;
    }

    const STD_OUTPUT: u32 = -11i32 as u32;
    const STD_ERROR: u32 = -12i32 as u32;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Whether something reads that output: a console, a file or a pipe.
    fn is_open(which: u32) -> bool {
        const FILE_TYPE_UNKNOWN: u32 = 0;
        // SAFETY: plain Win32 calls, which accept any handle.
        unsafe { GetFileType(GetStdHandle(which)) != FILE_TYPE_UNKNOWN }
    }

    pub fn has_stderr() -> bool {
        is_open(STD_ERROR)
    }

    /// Writes to the console of the parent, if any, what is not already redirected.
    pub fn attach_console() {
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        const GENERIC_READ_WRITE: u32 = 0xC000_0000;
        const FILE_SHARE_READ_WRITE: u32 = 3;
        const OPEN_EXISTING: u32 = 3;
        // SAFETY: plain Win32 calls. The handles saved belong to this process, which never closes them.
        unsafe {
            let redirected = [STD_OUTPUT, STD_ERROR].map(|which| (which, is_open(which), GetStdHandle(which)));
            if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                return;
            }
            for (which, redirected, handle) in redirected {
                if redirected {
                    SetStdHandle(which, handle);
                } else if !is_open(which) {
                    let name = wide("CONOUT$");
                    let console = CreateFileW(
                        name.as_ptr(),
                        GENERIC_READ_WRITE,
                        FILE_SHARE_READ_WRITE,
                        null(),
                        OPEN_EXISTING,
                        0,
                        null_mut(),
                    );
                    SetStdHandle(which, console);
                }
            }
        }
    }

    /// Returns once the user has closed the message.
    pub fn message(text: &str, error: bool) {
        const MB_ICONERROR: u32 = 0x10;
        const MB_ICONINFORMATION: u32 = 0x40;
        const MB_SETFOREGROUND: u32 = 0x1_0000;
        let kind = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
        // SAFETY: both texts end with a zero and outlive the call.
        unsafe {
            MessageBoxW(null_mut(), wide(text).as_ptr(), wide("WorldForge").as_ptr(), kind | MB_SETFOREGROUND);
        }
    }

    /// Main screen, in the scaled pixels that browsers expect.
    pub fn screen_size() -> (i32, i32) {
        // SAFETY: plain Win32 calls. They scale the size for a program that does not declare that it handles it.
        unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) }
    }

    pub fn start_detached(exe: &std::path::Path, args: &str, dir: &std::path::Path) -> bool {
        use std::os::windows::ffi::OsStrExt;
        const SW_SHOWNORMAL: i32 = 1;
        let path = |p: &std::path::Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
        // SAFETY: all texts end with a zero and outlive the call.
        let done = unsafe {
            ShellExecuteW(
                null_mut(),
                wide("open").as_ptr(),
                path(exe).as_ptr(),
                wide(args).as_ptr(),
                path(dir).as_ptr(),
                SW_SHOWNORMAL,
            )
        };
        // Values up to 32 are error codes.
        done as usize > 32
    }

    pub fn open_in_default_browser(url: &str) {
        const SW_SHOWNORMAL: i32 = 1;
        // SAFETY: all texts end with a zero and outlive the call.
        unsafe {
            ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL);
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn attach_console() {}

    pub fn has_stderr() -> bool {
        true
    }

    pub fn message(text: &str, _error: bool) {
        eprintln!("{text}");
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    pub fn screen_size() -> (i32, i32) {
        (1600, 1000)
    }

    pub fn start_detached(exe: &std::path::Path, args: &str, dir: &std::path::Path) -> bool {
        std::process::Command::new(exe).args(args.split(' ')).current_dir(dir).spawn().is_ok()
    }

    pub fn open_in_default_browser(url: &str) {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

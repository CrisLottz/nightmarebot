//! The settings window. `wayfinder.exe --settings` opens it in a process of its own, so it holds
//! no memory while it is closed and cannot hold the app up.
//!
//! The page (`settings.html`) runs in WebView2, which comes with Windows 11. It asks this side
//! for the settings and sends them back through `http://wf.localhost/api/…`, a scheme WebView2
//! hands to this process: nothing listens on the network. With the glass look, the window has
//! Windows' acrylic backdrop and the page is transparent over it.

use std::borrow::Cow;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, CreateSolidBrush, GetMonitorInfoW, GetStockObject, HBRUSH,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    IDC_ARROW, LoadCursorW, MINMAXINFO, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
    SW_RESTORE, SW_SHOW, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow, TranslateMessage,
    WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_GETMINMAXINFO, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};
use wry::http::{Request, Response, header::CONTENT_TYPE};
use wry::raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use wry::{NewWindowResponse, Theme, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

use crate::config::{CaptionStyle, Config, State, data_dir, default_path};
use crate::logged;
use crate::settings;
use crate::setup;

const CLASS: PCWSTR = w!("WayfinderSettings");
const PAGE: &str = include_str!("settings.html");
/// The window's size, in pixels at 100 % scaling, and the least it may be made.
const SIZE: (i32, i32) = (1040, 740);
const LEAST: (i32, i32) = (760, 520);
/// The pink of the icon and the rings.
const ACCENT: [u8; 4] = [255, 61, 127, 255];
/// The classic look's background, as the page draws it: rgb(24, 24, 30).
const CLASSIC: COLORREF = COLORREF(0x001E_1818);
/// How long a restart waits for the running app to close.
const QUIT_WAIT: Duration = Duration::from_secs(20);

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The restart under way after a save, on a thread of its own so the page does not wait for it.
static RESTART: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static SCALE: AtomicIsize = AtomicIsize::new(100);

/// Opens the window, or brings the open one to the front, and returns when it is closed.
/// `section` is the part shown first (`preferences`, `templates`…).
pub fn run(config_path: PathBuf, section: Option<String>) -> Result<()> {
    unsafe {
        if let Ok(open) = FindWindowW(CLASS, None)
            && !open.is_invalid()
        {
            let _ = ShowWindow(open, SW_RESTORE);
            let _ = SetForegroundWindow(open);
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let glass = State::load().caption_style == CaptionStyle::Glass;
    let config = Config::load(&config_path).unwrap_or_default();
    let title = crate::strings::interface(&config.ui_language).settings_title;
    let hwnd = create(&format!("{} — {title}", config.name), glass)?;
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);

    let mut context = WebContext::new(Some(data_dir()?.join("webview")));
    let url = format!(
        "http://wf.localhost/index.html{}",
        section.map(|s| format!("#{s}")).unwrap_or_default()
    );
    let path = config_path.clone();
    let background = if glass {
        (0, 0, 0, 0)
    } else {
        (24, 24, 30, 255)
    };
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_custom_protocol("wf".into(), move |_, request| respond(&path, &request))
        .with_url(url)
        .with_transparent(glass)
        .with_background_color(background)
        .with_devtools(cfg!(debug_assertions))
        .with_default_context_menus(cfg!(debug_assertions))
        .with_browser_accelerator_keys(false)
        .with_theme(Theme::Dark)
        // The page never leaves itself, and opens nothing.
        .with_navigation_handler(|url| url.starts_with("http://wf.localhost/"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(&Parent(hwnd))
        .context(
            "WebView2 did not start: it comes with Windows 11, and on Windows 10 it is the \
             \"Microsoft Edge WebView2 Runtime\"",
        )?;
    info!("settings window open");
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    drop(webview);
    info!("settings window closed");
    // Closed right after Save: this process ends only once Wayfinder has been started again.
    let restart = RESTART.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(restart) = restart {
        let _ = restart.join();
    }
    Ok(())
}

/// The window as `wry` takes it.
struct Parent(HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        let handle = RawWindowHandle::Win32(Win32WindowHandle::new(raw));
        // The window outlives the webview: it is destroyed only after the loop ends.
        Ok(unsafe { WindowHandle::borrow_raw(handle) })
    }
}

/// A window in the middle of the monitor under the pointer, dark, with the acrylic backdrop
/// for the glass look.
fn create(title: &str, glass: bool) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        // The program's logo, as on the desktop and in the taskbar; the drawn ring without it.
        let (icon, small) = match (crate::icon::program(true), crate::icon::program(false)) {
            (Some(big), Some(small)) => (big, small),
            _ => {
                let drawn = crate::icon::make(ACCENT)?;
                (drawn, drawn)
            }
        };
        let background = if glass {
            HBRUSH(GetStockObject(BLACK_BRUSH).0)
        } else {
            CreateSolidBrush(CLASSIC)
        };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hIcon: icon,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: background,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            bail!("could not register the settings window's class");
        }
        let mut pointer = POINT::default();
        let _ = GetCursorPos(&mut pointer);
        let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut _y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        let scale = dpi as i32 * 100 / 96;
        SCALE.store(scale as isize, Ordering::Relaxed);
        let work = info.rcWork;
        let width = (SIZE.0 * scale / 100).min(work.right - work.left - 32);
        let height = (SIZE.1 * scale / 100).min(work.bottom - work.top - 32);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            work.left + (work.right - work.left - width) / 2,
            work.top + (work.bottom - work.top - height) / 2,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let dark = BOOL::from(true);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        );
        if glass {
            let backdrop = DWMSBT_TRANSIENTWINDOW;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const backdrop).cast(),
                size_of_val(&backdrop) as u32,
            );
            // The backdrop shows through the whole window, under the transparent page.
            let all = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &all);
        }
        Ok(hwnd)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            let scale = SCALE.load(Ordering::Relaxed) as i32;
            let info = lparam.0 as *mut MINMAXINFO;
            if let Some(info) = unsafe { info.as_mut() } {
                info.ptMinTrackSize.x = LEAST.0 * scale / 100;
                info.ptMinTrackSize.y = LEAST.1 * scale / 100;
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// What the page asks for. Errors go back as `{"error": "…"}`, for the page to show.
fn respond(config_path: &Path, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path();
    if request.method() == "GET" && (path == "/" || path == "/index.html") {
        return reply(200, "text/html; charset=utf-8", PAGE.as_bytes().to_vec());
    }
    let body = request.body();
    let result = match (request.method().as_str(), path) {
        ("GET", "/api/snapshot") => settings::snapshot(config_path),
        ("POST", "/api/refresh") => {
            parse(body).and_then(|changes| settings::refresh(config_path, &changes))
        }
        ("POST", "/api/save") => save(config_path, body),
        ("POST", "/api/template/save") => parse::<Template>(body).and_then(|t| {
            settings::save_template(&t.name, &t.config, &t.state)?;
            Ok(json!({ "templates": settings::template_names() }))
        }),
        ("POST", "/api/template/load") => parse::<Template>(body)
            .and_then(|t| settings::load_template(&t.name, &t.config, &t.state)),
        ("POST", "/api/defaults") => {
            parse::<Filled>(body).and_then(|t| settings::defaults(&t.config, &t.state))
        }
        ("POST", "/api/template/delete") => parse::<Named>(body).and_then(|t| {
            settings::delete_template(&t.name)?;
            Ok(json!({ "templates": settings::template_names() }))
        }),
        ("POST", "/api/open") => parse::<Named>(body).and_then(|t| open(config_path, &t.name)),
        ("GET", "/api/setup") => setup_plan(config_path),
        ("GET", "/api/setup/progress") => Ok(json!(job())),
        ("POST", "/api/setup/start") => {
            parse::<Ids>(body).and_then(|t| setup_start(config_path, t.ids))
        }
        ("POST", "/api/setup/cancel") => {
            CANCEL.store(true, Ordering::Relaxed);
            Ok(json!({}))
        }
        ("POST", "/api/close") => {
            unsafe {
                let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Ok(json!({}))
        }
        _ => {
            return reply(404, "text/plain", b"not found".to_vec());
        }
    };
    match result {
        Ok(value) => reply(200, "application/json", value.to_string().into_bytes()),
        Err(e) => {
            // What cannot be read of what was typed there is quoted.
            warn!("settings: {}", logged::unquoted(&format!("{e:#}")));
            let error = json!({ "error": format!("{e:#}") });
            reply(400, "application/json", error.to_string().into_bytes())
        }
    }
}

fn reply(status: u16, kind: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, kind)
        .header("Cache-Control", "no-store")
        .body(Cow::Owned(body))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}

fn parse<T: for<'a> Deserialize<'a>>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).context("the page sent something that could not be read")
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Ids {
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct Template {
    name: String,
    config: Value,
    state: Value,
}

/// What the page shows, to be filled with other values.
#[derive(Deserialize)]
struct Filled {
    config: Value,
    state: Value,
}

/// Saves, then tells the running app: it starts again when a setting it reads only at start
/// changed, and otherwise reads the settings again.
fn save(config_path: &Path, body: &[u8]) -> Result<Value> {
    let changes: settings::Changes = parse(body)?;
    let saved = settings::save(config_path, &changes)?;
    let running = unsafe { FindWindowW(w!("WayfinderTray"), None) }
        .ok()
        .filter(|h| !h.is_invalid());
    let restart = saved.restart && running.is_some();
    info!(
        "settings saved{}",
        if restart {
            "; Wayfinder starts again"
        } else {
            ""
        }
    );
    if restart {
        let mut under_way = RESTART.lock().unwrap_or_else(|e| e.into_inner());
        // Saved again while the app closes: the one it starts reads these settings too.
        if under_way.as_ref().is_none_or(JoinHandle::is_finished) {
            let path = config_path.to_path_buf();
            *under_way = Some(std::thread::spawn(move || {
                if let Err(e) = start_again(&path) {
                    warn!("could not start Wayfinder again: {e:#}");
                }
            }));
        }
    } else if let Some(app) = running {
        unsafe {
            let _ = PostMessageW(
                Some(app),
                crate::app::WM_SETTINGS,
                WPARAM(usize::from(saved.caption)),
                LPARAM(0),
            );
        }
    }
    Ok(json!({ "restart": restart }))
}

/// Closes the running app as its menu's Quit does, waits until it has ended, and starts it again.
fn start_again(config_path: &Path) -> Result<()> {
    crate::app::quit_and_wait(QUIT_WAIT)?;
    let mut command = std::process::Command::new(std::env::current_exe()?);
    if default_path().ok().as_deref() != Some(config_path) {
        command.arg("--config").arg(config_path);
    }
    command.spawn()?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The first-run setup (see `setup`): downloads run on a thread of this window, and the page asks
// how far they are.

/// How the setup's downloads are going.
#[derive(Debug, Clone, Default, Serialize)]
struct Job {
    running: bool,
    /// The download under way, and its bytes.
    current: Option<String>,
    done: u64,
    total: u64,
    /// The downloads ready, by id.
    finished: Vec<String>,
    /// Why it stopped (not `error`: the page reads an `error` as the request failing).
    failed: Option<String>,
    /// Stopped by the user; what was downloaded stays for next time.
    cancelled: bool,
    /// The settings were written with what was downloaded.
    written: bool,
}

static JOB: LazyLock<Mutex<Job>> = LazyLock::new(|| Mutex::new(Job::default()));
static CANCEL: AtomicBool = AtomicBool::new(false);

fn job() -> Job {
    JOB.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_job(change: impl FnOnce(&mut Job)) {
    change(&mut JOB.lock().unwrap_or_else(|e| e.into_inner()));
}

/// What this PC needs, for the page.
fn setup_plan(config_path: &Path) -> Result<Value> {
    let config = Config::load(config_path)?;
    let plan = setup::plan(&config, &setup::gpus());
    Ok(json!({
        "gpu": plan.gpu,
        "local_fits": plan.local_fits,
        "items": plan.items,
        "job": job(),
    }))
}

/// Starts the downloads named, one after the other; at the end the settings get their paths and
/// the running app reads them again.
fn setup_start(config_path: &Path, ids: Vec<String>) -> Result<Value> {
    let downloads: Vec<&'static setup::Download> = ids
        .iter()
        .map(|id| setup::by_id(id).with_context(|| format!("there is no download {id:?}")))
        .collect::<Result<_>>()?;
    {
        let mut job = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if job.running {
            bail!("the downloads are already running");
        }
        *job = Job {
            running: true,
            ..Job::default()
        };
    }
    CANCEL.store(false, Ordering::Relaxed);
    let path = config_path.to_path_buf();
    std::thread::spawn(move || {
        let result = (|| -> Result<()> {
            let mut got = Vec::new();
            for d in downloads {
                set_job(|j| {
                    j.current = Some(d.id.to_string());
                    j.done = 0;
                    j.total = d.size;
                });
                let progress = |done: u64, total: u64| {
                    set_job(|j| {
                        j.done = done;
                        j.total = total;
                    })
                };
                let file = setup::fetch(d, &progress, &CANCEL)?;
                got.push((d.part, file));
                set_job(|j| j.finished.push(d.id.to_string()));
            }
            let config = Config::load(&path)?;
            settings::write_config(&path, &setup::with_paths(&config, &got))?;
            set_job(|j| j.written = true);
            tell_app();
            Ok(())
        })();
        let cancelled = result.is_err() && CANCEL.load(Ordering::Relaxed);
        match &result {
            Err(_) if cancelled => info!("setup: cancelled"),
            Err(e) => warn!("setup: {e:#}"),
            Ok(()) => {}
        }
        set_job(|j| {
            j.running = false;
            j.current = None;
            j.cancelled = cancelled;
            j.failed = result
                .err()
                .filter(|_| !cancelled)
                .map(|e| format!("{e:#}"));
        });
    });
    Ok(json!(job()))
}

/// Tells the running app that the settings changed, so it reads them again.
fn tell_app() {
    if let Some(app) = unsafe { FindWindowW(w!("WayfinderTray"), None) }
        .ok()
        .filter(|h| !h.is_invalid())
    {
        unsafe {
            let _ = PostMessageW(Some(app), crate::app::WM_SETTINGS, WPARAM(0), LPARAM(0));
        }
    }
}

/// Opens the settings file or the logs' folder in their own programs.
fn open(config_path: &Path, what: &str) -> Result<Value> {
    let target = match what {
        "config" => config_path.to_path_buf(),
        "logs" => data_dir()?.join("logs"),
        "folder" => config_path
            .parent()
            .context("the settings file has no folder")?
            .to_path_buf(),
        _ => bail!("nothing to open called {what}"),
    };
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
    Ok(json!({}))
}

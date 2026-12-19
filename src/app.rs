//! The resident app: an icon in the taskbar's hidden icons and a global hotkey.
//!
//! Two threads:
//! - **main**: a hidden window that owns the tray icon, the menu, the hotkey and, only while a
//!   request runs, a low-level keyboard hook that catches Esc;
//! - **worker**: the requests themselves (microphone, model servers, overlay). It also unloads
//!   the models after `idle_unload_minutes` without use.
//!
//! The worker reports its phase through an atomic and a window message; the main thread sets
//! the cancel flags the worker checks.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use anyhow::{Result, bail};
use log::{error, info, warn};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT,
    WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, HC_ACTION, HHOOK,
    HICON, HMENU, KBDLLHOOKSTRUCT, KillTimer, LLKHF_INJECTED, LLMHF_INJECTED, MB_ICONINFORMATION,
    MB_OK, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MSLLHOOKSTRUCT,
    MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SW_SHOWNORMAL, SetForegroundWindow, SetTimer, SetWindowsHookExW, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
    WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::config::{self, Config, State, data_dir};
use crate::overlay::{self, Overlay, Remote};
use crate::strings::{self, Strings};
use crate::uia::{self, ForegroundWindow};
use crate::voice::{Assistant, CLICK_WINDOW, Flags, Outcome, Phase};
use crate::{autostart, icon};

const WM_TRAY: u32 = WM_APP + 1;
const WM_PHASE: u32 = WM_APP + 2;
const WM_ESCAPE: u32 = WM_APP + 3;
/// From the worker: an answer is waiting for the user's click.
const WM_WATCH: u32 = WM_APP + 4;
/// From the mouse hook: a physical click, at (wparam, lparam).
const WM_CLICKED: u32 = WM_APP + 5;
const WATCH_TIMER: usize = 1;
const HOTKEY_ID: i32 = 1;

const ID_UNLOAD: usize = 1;
const ID_CONFIG: usize = 2;
const ID_LOGS: usize = 3;
const ID_AUTOSTART: usize = 4;
const ID_QUIT: usize = 5;
const ID_LESSONS: usize = 6;
const ID_MODEL: usize = 100;

/// The hidden window, as a raw handle the worker and the hook can post to.
static MAIN: AtomicIsize = AtomicIsize::new(0);
static PHASE: AtomicU8 = AtomicU8::new(Phase::Idle as u8);
/// Whether a model is in memory, for the menu's "free the memory" item.
static LOADED: AtomicBool = AtomicBool::new(false);
static HOOK: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);
/// The hook swallowed an Esc press, so it swallows its release as well.
static ESC_DOWN: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

enum Job {
    Ask(ForegroundWindow),
    /// The user's physical click after an answer.
    Click(i32, i32),
    Reload,
    Unload,
    Quit,
}

/// What the main thread keeps. Borrowed briefly: the tray menu runs a nested message loop that
/// calls the window procedure again.
struct App {
    hwnd: HWND,
    jobs: Sender<Job>,
    flags: Arc<Flags>,
    overlay: Option<Remote>,
    config_path: PathBuf,
    icons: [HICON; 3],
    tip: String,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|app| app.borrow_mut().as_mut().map(f))
}

fn main_hwnd() -> HWND {
    HWND(MAIN.load(Ordering::Relaxed) as *mut _)
}

fn phase() -> Phase {
    Phase::from_u8(PHASE.load(Ordering::Relaxed))
}

pub fn run(config_path: PathBuf) -> Result<()> {
    // One Wayfinder per user session.
    let _instance = unsafe { CreateMutexW(None, true, w!("Local\\Wayfinder.Resident"))? };
    let first = unsafe { GetLastError() } != ERROR_ALREADY_EXISTS;

    let loaded = Config::load(&config_path);
    let config = loaded.as_ref().cloned().unwrap_or_default();
    let ui = strings::interface(&config.ui_language);
    if !first {
        message_box(ui.already_running);
        return Ok(());
    }

    let hwnd = create_window()?;
    MAIN.store(hwnd.0 as isize, Ordering::Relaxed);
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );

    let (jobs, rx) = channel();
    let flags = Arc::new(Flags::default());
    let (remote_tx, remote_rx) = channel();
    let worker = {
        let flags = flags.clone();
        let path = config_path.clone();
        let config = config.clone();
        std::thread::Builder::new()
            .name("worker".into())
            .spawn(move || work(path, config, rx, flags, remote_tx))?
    };
    let overlay = remote_rx.recv().unwrap_or(None);

    let icons = [
        icon::make(icon::IDLE)?,
        icon::make(icon::LISTENING)?,
        icon::make(icon::THINKING)?,
    ];
    let tip = tooltip(&config);
    APP.with(|app| {
        *app.borrow_mut() = Some(App {
            hwnd,
            jobs,
            flags,
            overlay,
            config_path: config_path.clone(),
            icons,
            tip,
        })
    });
    add_tray_icon();

    match config::parse_hotkey(&config.hotkey) {
        Ok((modifiers, key)) => {
            let registered = unsafe {
                RegisterHotKey(
                    Some(hwnd),
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(modifiers) | MOD_NOREPEAT,
                    key,
                )
            };
            if registered.is_err() {
                balloon(
                    &config.name,
                    &format!("{} {}", ui.hotkey_taken, config.hotkey),
                );
            } else {
                info!("ready: {} starts a request", config.hotkey);
            }
        }
        Err(e) => balloon(&config.name, &format!("{}: {e:#}", ui.config_problem)),
    }
    if let Err(e) = &loaded {
        balloon(&config.name, &format!("{}: {e:#}", ui.config_problem));
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    set_hook(false);
    // The worker stops the model servers; it may be waiting on one for a moment.
    let (done_tx, done_rx) = channel();
    std::thread::spawn(move || {
        let _ = worker.join();
        let _ = done_tx.send(());
    });
    if done_rx.recv_timeout(Duration::from_secs(5)).is_err() {
        warn!("the worker did not stop in time; the job object closes the servers");
    }
    info!("bye");
    Ok(())
}

/// Asks the Wayfinder already running in this session to close, as its menu's Quit does.
pub fn quit_running() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("WayfinderTray"), None) {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn create_window() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("WayfinderTray");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            bail!("could not register the tray window class");
        }
        Ok(CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            w!("Wayfinder"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => on_hotkey(),
        WM_TRAY => {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                show_menu(hwnd);
            }
        }
        WM_PHASE => on_phase(),
        WM_ESCAPE => on_escape(),
        WM_WATCH => watch_clicks(true),
        WM_CLICKED => {
            watch_clicks(false);
            let (x, y) = (wparam.0 as i32, lparam.0 as i32);
            with_app(|app| app.jobs.send(Job::Click(x, y)));
        }
        WM_TIMER if wparam.0 == WATCH_TIMER => watch_clicks(false),
        // `taskkill` without /F, or another program asking Wayfinder to close.
        WM_CLOSE => quit(),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => add_tray_icon(),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

fn on_hotkey() {
    match phase() {
        Phase::Idle => {
            let window = match uia::foreground_window() {
                Ok(w) => w,
                Err(e) => {
                    warn!("no window to work on: {e:#}");
                    return;
                }
            };
            if window.hwnd == MAIN.load(Ordering::Relaxed) {
                return; // our own hidden window, right after the menu
            }
            // A click from here on is not about the previous answer.
            watch_clicks(false);
            PHASE.store(Phase::Listening as u8, Ordering::Relaxed);
            with_app(|app| {
                app.flags.reset();
                let _ = app.jobs.send(Job::Ask(window));
            });
            on_phase();
        }
        // The hotkey again: the request is complete.
        Phase::Listening => {
            with_app(|app| app.flags.stop_listening.store(true, Ordering::Relaxed));
        }
        Phase::Thinking => {}
    }
}

/// The icon follows the phase, and Esc is caught only while a request runs.
fn on_phase() {
    let phase = phase();
    set_hook(phase != Phase::Idle);
    with_app(|app| {
        let icon = app.icons[phase as usize];
        modify_icon(app.hwnd, icon, &app.tip);
    });
}

fn on_escape() {
    if phase() == Phase::Idle {
        return;
    }
    info!("Esc: request cancelled");
    with_app(|app| {
        app.flags.cancel.store(true, Ordering::Relaxed);
        if let Some(overlay) = &app.overlay {
            overlay.hide();
        }
    });
}

fn set_hook(on: bool) {
    let current = HOOK.load(Ordering::Relaxed);
    unsafe {
        if on && current == 0 {
            let module = GetModuleHandleW(None).ok();
            match SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(keyboard_hook),
                module.map(Into::into),
                0,
            ) {
                Ok(hook) => HOOK.store(hook.0 as isize, Ordering::Relaxed),
                Err(e) => warn!("Esc will not cancel: {e}"),
            }
        } else if !on && current != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(current as *mut _));
            HOOK.store(0, Ordering::Relaxed);
            ESC_DOWN.store(false, Ordering::Relaxed);
        }
    }
}

/// While an answer waits for feedback, the next physical left click is reported to the worker;
/// the hook is removed after that click or after `CLICK_WINDOW`.
fn watch_clicks(on: bool) {
    let hwnd = main_hwnd();
    let current = MOUSE_HOOK.load(Ordering::Relaxed);
    unsafe {
        if on && current == 0 {
            let module = GetModuleHandleW(None).ok();
            match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module.map(Into::into), 0) {
                Ok(hook) => {
                    MOUSE_HOOK.store(hook.0 as isize, Ordering::Relaxed);
                    SetTimer(
                        Some(hwnd),
                        WATCH_TIMER,
                        CLICK_WINDOW.as_millis() as u32,
                        None,
                    );
                }
                Err(e) => warn!("clicks will not teach: {e}"),
            }
        } else if !on && current != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(current as *mut _));
            MOUSE_HOOK.store(0, Ordering::Relaxed);
            let _ = KillTimer(Some(hwnd), WATCH_TIMER);
        }
    }
}

/// Reports a physical left click. Clicks sent by programs (Wayfinder's own included) are not
/// feedback and pass unseen.
unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam.0 as u32 == WM_LBUTTONDOWN {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if info.flags & LLMHF_INJECTED == 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(main_hwnd()),
                    WM_CLICKED,
                    WPARAM(info.pt.x as isize as usize),
                    LPARAM(info.pt.y as isize),
                );
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Swallows a physical Esc while a request runs and tells the main window. Keys sent by programs
/// (including Wayfinder's own) pass through.
unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let physical = (info.flags & LLKHF_INJECTED).0 == 0;
        if info.vkCode == VK_ESCAPE.0 as u32 && physical {
            let message = wparam.0 as u32;
            if message == WM_KEYDOWN || message == WM_SYSKEYDOWN {
                if !ESC_DOWN.swap(true, Ordering::Relaxed) {
                    unsafe {
                        let _ = PostMessageW(Some(main_hwnd()), WM_ESCAPE, WPARAM(0), LPARAM(0));
                    }
                }
                return LRESULT(1);
            }
            if (message == WM_KEYUP || message == WM_SYSKEYUP)
                && ESC_DOWN.swap(false, Ordering::Relaxed)
            {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn show_menu(hwnd: HWND) {
    let Some(config_path) = with_app(|app| app.config_path.clone()) else {
        return;
    };
    let config = Config::load(&config_path).unwrap_or_default();
    let ui = strings::interface(&config.ui_language);
    let choices = config.model_choices();
    let current = State::load().model_index(&choices);
    let autostart_on = autostart::is_enabled();

    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Ok(models) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            return;
        };
        let item = |m: HMENU, flags, id: usize, text: &str| {
            let _ = AppendMenuW(m, flags, id, &HSTRING::from(text));
        };
        item(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            &format!("{} — {}", config.name, config.hotkey),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        for (i, choice) in choices.iter().enumerate() {
            let check = if i == current {
                MF_CHECKED
            } else {
                Default::default()
            };
            item(models, MF_STRING | check, ID_MODEL + i, &choice.name);
        }
        item(menu, MF_POPUP, models.0 as usize, ui.model);
        let loaded = if LOADED.load(Ordering::Relaxed) {
            Default::default()
        } else {
            MF_GRAYED
        };
        item(menu, MF_STRING | loaded, ID_UNLOAD, ui.unload);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        item(menu, MF_STRING, ID_CONFIG, ui.open_config);
        item(menu, MF_STRING, ID_LOGS, ui.open_logs);
        item(menu, MF_STRING, ID_LESSONS, ui.open_lessons);
        let check = if autostart_on {
            MF_CHECKED
        } else {
            Default::default()
        };
        item(menu, MF_STRING | check, ID_AUTOSTART, ui.autostart);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        item(menu, MF_STRING, ID_QUIT, ui.quit);

        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu does not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu); // and the submenu with it
        chosen.0 as usize
    };

    match chosen {
        0 => {}
        ID_UNLOAD => {
            with_app(|app| app.jobs.send(Job::Unload));
        }
        ID_CONFIG => open(&config_path),
        ID_LOGS => {
            if let Ok(dir) = data_dir() {
                let logs = dir.join("logs");
                let _ = std::fs::create_dir_all(&logs);
                open(&logs);
            }
        }
        ID_LESSONS => {
            if let Ok(path) = crate::lessons::Lessons::path() {
                if !path.exists() {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::write(&path, "[]\n");
                }
                open(&path);
            }
        }
        ID_AUTOSTART => {
            if let Err(e) = autostart::set(!autostart_on) {
                warn!("start with Windows: {e:#}");
            }
        }
        ID_QUIT => quit(),
        id if id >= ID_MODEL && id - ID_MODEL < choices.len() => {
            let choice = &choices[id - ID_MODEL];
            let state = State {
                model: choice.name.clone(),
            };
            if let Err(e) = state.save() {
                warn!("could not save the chosen model: {e:#}");
            }
            info!("model chosen: {}", choice.name);
            let mut tip_config = config.clone();
            tip_config.models = vec![choice.clone()];
            with_app(|app| {
                app.tip = tooltip(&tip_config);
                modify_icon(app.hwnd, app.icons[phase() as usize], &app.tip);
                let _ = app.jobs.send(Job::Reload);
            });
        }
        _ => {}
    }
}

fn quit() {
    with_app(|app| {
        app.flags.cancel.store(true, Ordering::Relaxed);
        let _ = app.jobs.send(Job::Quit);
        let data = tray_data(app.hwnd);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyWindow(app.hwnd);
        }
    });
}

/// "Wayfinder — Ctrl+Alt+Space" and the model in use.
fn tooltip(config: &Config) -> String {
    let choices = config.model_choices();
    let model = &choices[State::load().model_index(&choices)].name;
    format!("{} — {}\n{model}", config.name, config.hotkey)
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn copy_wide(dst: &mut [u16], text: &str) {
    let wide: Vec<u16> = text.encode_utf16().take(dst.len() - 1).collect();
    dst[..wide.len()].copy_from_slice(&wide);
    dst[wide.len()] = 0;
}

fn add_tray_icon() {
    with_app(|app| {
        let mut data = tray_data(app.hwnd);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = app.icons[phase() as usize];
        copy_wide(&mut data.szTip, &app.tip);
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                warn!("could not add the tray icon");
            }
        }
    });
}

fn modify_icon(hwnd: HWND, icon: HICON, tip: &str) {
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_ICON | NIF_TIP;
    data.hIcon = icon;
    copy_wide(&mut data.szTip, tip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

/// A Windows notification from the tray icon.
fn balloon(title: &str, text: &str) {
    warn!("{text}");
    let mut data = tray_data(main_hwnd());
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_WARNING;
    copy_wide(&mut data.szInfoTitle, title);
    copy_wide(&mut data.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

fn message_box(text: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Wayfinder"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// Opens a file or folder with its usual program; a settings file with no program for `.toml`
/// opens in Notepad.
pub fn open(path: &Path) {
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(path.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        let _ = std::process::Command::new("notepad.exe").arg(path).spawn();
    }
}

fn post_phase(phase: Phase) {
    PHASE.store(phase as u8, Ordering::Relaxed);
    unsafe {
        let _ = PostMessageW(Some(main_hwnd()), WM_PHASE, WPARAM(0), LPARAM(0));
    }
}

/// The worker thread: runs requests one at a time and unloads idle models.
fn work(
    config_path: PathBuf,
    config: Config,
    jobs: Receiver<Job>,
    flags: Arc<Flags>,
    remote: Sender<Option<Remote>>,
) {
    let overlay = match Overlay::start(overlay::Options {
        point_seconds: config.point_seconds,
        visible_to_capture: false,
    }) {
        Ok(o) => Some(o),
        Err(e) => {
            error!("no overlay: {e:#}");
            None
        }
    };
    let _ = remote.send(overlay.as_ref().map(Overlay::remote));
    let mut assistant = Assistant::new(config_path, config, overlay);
    assistant.resident = true;

    loop {
        let job = match jobs.recv_timeout(Duration::from_secs(20)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                assistant.servers.unload_if_idle();
                let ui = strings::interface(&assistant.config.ui_language);
                if let Err(e) = assistant.journal.digest_if_idle(ui) {
                    warn!("journal digest: {e:#}");
                }
                LOADED.store(assistant.servers.any_running(), Ordering::Relaxed);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match job {
            Job::Ask(window) => {
                ask(&mut assistant, window, &flags);
                if assistant.awaiting_click() {
                    unsafe {
                        let _ = PostMessageW(Some(main_hwnd()), WM_WATCH, WPARAM(0), LPARAM(0));
                    }
                }
            }
            Job::Click(x, y) => assistant.clicked(x, y),
            Job::Reload => {
                if let Err(e) = assistant.reload() {
                    warn!("settings: {e:#}");
                }
            }
            Job::Unload => assistant.servers.unload(),
            Job::Quit => break,
        }
        LOADED.store(assistant.servers.any_running(), Ordering::Relaxed);
    }
    let ui = strings::interface(&assistant.config.ui_language);
    if let Err(e) = assistant.journal.digest(ui) {
        warn!("journal digest: {e:#}");
    }
    assistant.servers.unload();
}

fn ask(assistant: &mut Assistant, window: ForegroundWindow, flags: &Flags) {
    if let Err(e) = assistant.reload() {
        let ui: &Strings = strings::interface(&assistant.config.ui_language);
        if let Some(o) = assistant.overlay() {
            o.status(
                overlay::Status::Error,
                &format!("{}: {e:#}", ui.config_problem),
                Some(window.rect),
            );
        }
        post_phase(Phase::Idle);
        return;
    }
    match assistant.ask(window, flags, &post_phase) {
        Ok(Outcome::Answered {
            request,
            reply,
            place,
            took,
            ..
        }) => info!(
            "\"{request}\" → {place} in {} ms: {reply}",
            took.as_millis()
        ),
        Ok(other) => info!("request ended: {other:?}"),
        Err(e) => error!("request failed: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_to_fit_and_ends_with_nul() {
        let mut tip = [1u16; 8];
        copy_wide(&mut tip, "Wayfinder — Ctrl+Alt+Space");
        assert_eq!(String::from_utf16_lossy(&tip[..7]), "Wayfind");
        assert_eq!(tip[7], 0);
    }
}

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

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::{error, info, warn};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HWND,
    LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    GetWindowThreadProcessId, HC_ACTION, HHOOK, HICON, HMENU, KBDLLHOOKSTRUCT, KillTimer,
    LLKHF_INJECTED, LLMHF_INJECTED, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG,
    MSLLHOOKSTRUCT, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SW_SHOWNORMAL, SetForegroundWindow, SetTimer, SetWindowsHookExW, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NULL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WM_WTSSESSION_CHANGE,
    WM_XBUTTONDOWN, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::agent::{Confirmation, Gate};
use crate::claude::Spend;
use crate::config::{self, CaptionSize, CaptionStyle, Config, Pace, State, data_dir};
use crate::occupied::By;
use crate::overlay::{self, Overlay, Remote};
use crate::strings::{self, Strings};
use crate::uia::{self, ForegroundWindow, Rect};
use crate::voice::{Assistant, CLICK_WINDOW, Flags, Mode, Phase};
use crate::{act, autostart, guest, icon, logged, tts, updates, wake};

const WM_TRAY: u32 = WM_APP + 1;
const WM_PHASE: u32 = WM_APP + 2;
const WM_ESCAPE: u32 = WM_APP + 3;
/// From the worker: an answer is waiting for the user's click.
const WM_WATCH: u32 = WM_APP + 4;
/// From the mouse hook: a physical click, at (wparam, lparam).
const WM_CLICKED: u32 = WM_APP + 5;
const WATCH_TIMER: usize = 1;
/// From the worker: watch the user's input for "do it" (wparam 1) or stop (0).
const WM_GATE: u32 = WM_APP + 6;
/// From the input hooks: the user took over during "do it".
const WM_PAUSE: u32 = WM_APP + 7;
/// From the input hooks: the user's answer to a risky step (wparam 1 yes, 2 no).
const WM_CONFIRM: u32 = WM_APP + 8;
/// The wake-word listener heard a name (wparam: which).
const WM_WAKE: u32 = WM_APP + 9;
/// The wake-word listener stopped (wparam 1), or cannot listen yet and keeps trying (0); the
/// reason is in `WAKE_ERROR`.
const WM_WAKE_FAILED: u32 = WM_APP + 10;
/// Shift tapped alone during a task: listen for more.
const WM_INTERJECT: u32 = WM_APP + 11;
/// From the keyboard hook: Shift went down alone during a task (a hold, if it stays down).
const WM_SHIFT_DOWN: u32 = WM_APP + 12;
/// From the keyboard hook: a held Shift was let go.
const WM_SHIFT_UP: u32 = WM_APP + 13;
/// The settings window saved (see `settings_window`); `wparam` is 1 when the caption's look
/// changed.
pub const WM_SETTINGS: u32 = WM_APP + 14;
const SHIFT_TIMER: usize = 2;
/// Shift down this long, alone: held, not tapped.
const SHIFT_HOLD_MS: u32 = 450;
/// While an answer is said after its request ended: looks whether it is done, to give Esc back.
const VOICE_TIMER: usize = 8;
const VOICE_CHECK_MS: u32 = 250;
const DO_HOTKEY_ID: i32 = 2;

/// What the "do it" gate watches for: nothing, input that pauses the run, or the user's own
/// action on a risky step.
const GATE_OFF: u8 = 0;
const GATE_RUN: u8 = 1;
const GATE_CONFIRM: u8 = 2;
/// A physical mouse movement farther than this from where the run started pauses it.
const TAKE_OVER_PIXELS: i64 = 100;
const HOTKEY_ID: i32 = 1;

const ID_UNLOAD: usize = 1;
const ID_CONFIG: usize = 2;
const ID_LOGS: usize = 3;
const ID_AUTOSTART: usize = 4;
const ID_QUIT: usize = 5;
const ID_LESSONS: usize = 6;
const ID_WAKE: usize = 7;
const ID_SPEAK: usize = 8;
const ID_OBEY: usize = 9;
const ID_PREFERENCES: usize = 10;
const ID_FORGET: usize = 11;
const ID_CLEAR: usize = 12;
const ID_THINK: usize = 13;
const ID_FINISH: usize = 14;
const ID_WAKE_MEDIA: usize = 15;
const ID_WAKE_OCCUPIED: usize = 16;
const ID_UPDATE: usize = 17;
/// "Language you speak": detect it, Spanish, English.
const ID_SPEECH: usize = 20;
const SPEECH_CHOICES: [&str; 2] = ["es", "en"];
/// "Voice": the voices of `tts::VOICES`, by their index.
const ID_VOICE: usize = 60;
/// "Speed of the steps": deliberate, balanced, fast.
const ID_PACE: usize = 30;
const ID_CAPTION_STYLE: usize = 40;
const ID_CAPTION_SIZE: usize = 50;
const ID_MODEL: usize = 100;

/// The hidden window, as a raw handle the worker and the hook can post to.
static MAIN: AtomicIsize = AtomicIsize::new(0);
static PHASE: AtomicU8 = AtomicU8::new(Phase::Idle as u8);
/// Whether a model is in memory, for the menu's "free the memory" item.
static LOADED: AtomicBool = AtomicBool::new(false);
static HOOK: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);
static GATE_HOOK: AtomicIsize = AtomicIsize::new(0);
static GATE: AtomicU8 = AtomicU8::new(GATE_OFF);
static PAUSE_SENT: AtomicBool = AtomicBool::new(false);
/// The name or a hotkey while a request was being thought about: once it is cut short, a new one
/// starts, with the sound from then on. 0: none; else its mode (see `listen_again`).
static RELISTEN: AtomicU8 = AtomicU8::new(0);
const RELISTEN_TEACH: u8 = 1;
const RELISTEN_DO: u8 = 2;
/// Shift is down, alone so far (no other key since it went down), and since when.
static SHIFT_DOWN: AtomicBool = AtomicBool::new(false);
static SHIFT_ALONE: AtomicBool = AtomicBool::new(false);
static SHIFT_SINCE: AtomicU32 = AtomicU32::new(0);
/// Shift is being held to talk (push to talk).
static SHIFT_HELD: AtomicBool = AtomicBool::new(false);
/// A tap, not a hold: Shift up within this many milliseconds.
const SHIFT_TAP_MS: u32 = 700;
static ORIGIN_X: AtomicI32 = AtomicI32::new(0);
static ORIGIN_Y: AtomicI32 = AtomicI32::new(0);
/// The risky step's control, which the user's own click confirms; no rectangle: a key confirms.
static CONFIRM_HAS_RECT: AtomicBool = AtomicBool::new(false);
static CONFIRM_RECT: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
static CONFIRM_KEY: AtomicU32 = AtomicU32::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

enum Job {
    Ask(ForegroundWindow, Mode),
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
    icons: [HICON; 4],
    tip: String,
    wake: Arc<wake::Shared>,
    listener: Option<wake::Listener>,
}

static WAKE_ERROR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Windows calls the keyboard hook on the thread that set it, this one.
    static ESC: Cell<Esc> = const { Cell::new(Esc::NEW) };
    static LOCK: Cell<Lock> = const { Cell::new(Lock { locked: false, listened: false }) };
}

/// Whether the PC is locked. Nobody is in front of it then: a voice in the room must not have
/// Wayfinder read the screen or use a window behind the lock screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lock {
    locked: bool,
    /// The name was being listened for when it was locked.
    listened: bool,
}

/// What Wayfinder does when the PC is locked or unlocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnLock {
    Nothing,
    /// Drops the request that runs and lets go of the microphone.
    Stop,
    /// Listens for the name again.
    Listen,
}

impl Lock {
    /// `event` is what `WM_WTSSESSION_CHANGE` says; `listening`, whether the name is listened for
    /// now.
    fn change(&mut self, event: u32, listening: bool) -> OnLock {
        match event {
            WTS_SESSION_LOCK if !self.locked => {
                *self = Lock {
                    locked: true,
                    listened: listening,
                };
                OnLock::Stop
            }
            WTS_SESSION_UNLOCK if self.locked => {
                self.locked = false;
                if self.listened {
                    OnLock::Listen
                } else {
                    OnLock::Nothing
                }
            }
            _ => OnLock::Nothing,
        }
    }
}

/// The Esc key as the keyboard hook sees it. The first press of a request cancels it, and so does
/// one that cuts an answer still being said after its request ended. That press is taken from the
/// app in front, with its repeats and its release. After it the key is the app's again, even if the
/// request takes a moment to end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Esc {
    /// A press that was taken is still down.
    down: bool,
    /// The request that runs was already cancelled with it.
    spent: bool,
    /// When it was last pressed or repeated, in Windows' milliseconds.
    at: u32,
}

/// What the hook does with an Esc key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscKey {
    /// Takes it, and what Wayfinder is doing or saying stops.
    Cancel,
    Take,
    Pass,
}

/// A key held down repeats at least this often: the longest delay Windows offers is a second.
const ESC_REPEAT_MS: u32 = 1100;

impl Esc {
    const NEW: Esc = Esc {
        down: false,
        spent: false,
        at: 0,
    };

    /// Whether the press that was taken is still down. A release that never came (the PC was
    /// locked meanwhile) does not count as held from then on.
    fn is_held(&self, now: u32) -> bool {
        self.down && now.wrapping_sub(self.at) <= ESC_REPEAT_MS
    }

    fn key(&mut self, pressed: bool, time: u32, phase: Phase, speaking: bool) -> EscKey {
        if !pressed {
            return if std::mem::take(&mut self.down) {
                EscKey::Take
            } else {
                EscKey::Pass
            };
        }
        if self.is_held(time) {
            self.at = time;
            return EscKey::Take;
        }
        // With no request, it is Wayfinder's only while an answer is said.
        let ours = match phase {
            Phase::Idle => speaking,
            _ => !self.spent,
        };
        self.down = ours;
        self.at = time;
        if !ours {
            return EscKey::Pass;
        }
        self.spent = true;
        EscKey::Cancel
    }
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
    let instance = unsafe { CreateMutexW(None, true, w!("Local\\Wayfinder.Resident"))? };
    let first = unsafe { GetLastError() } != ERROR_ALREADY_EXISTS;
    if !first {
        // Started again while it runs, as when its shortcut on the desktop or the taskbar is
        // clicked: open the settings window, as clicking an app that is already open does. The
        // mutex is let go first: held by the settings window, it would make the next start
        // after Wayfinder quits think it still runs.
        unsafe {
            let _ = CloseHandle(instance);
        }
        info!("Wayfinder already runs: the settings window opens");
        return crate::settings_window::run(config_path, None);
    }

    let loaded = Config::load(&config_path);
    let config = loaded.as_ref().cloned().unwrap_or_default();
    let ui = strings::interface(&config.ui_language);

    let hwnd = create_window()?;
    MAIN.store(hwnd.0 as isize, Ordering::Relaxed);
    if let Err(e) = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } {
        warn!("the name will also be heard while the PC is locked: {e}");
    }
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );

    let (jobs, rx) = channel();
    let flags = Arc::new(Flags::default());
    let wake = Arc::new(wake::Shared::default());
    let (remote_tx, remote_rx) = channel();
    let worker = {
        let flags = flags.clone();
        let path = config_path.clone();
        let config = config.clone();
        let wake = wake.clone();
        std::thread::Builder::new()
            .name("worker".into())
            .spawn(move || work(path, config, rx, flags, wake, remote_tx))?
    };
    let overlay = remote_rx.recv().unwrap_or(None);

    let ringer = overlay.clone();
    let path = config_path.clone();
    std::thread::Builder::new()
        .name("timers".into())
        .spawn(move || crate::timers::watch(ringer, &path))?;
    let path = config_path.clone();
    std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || updates::watch(&path, &|version| tell_of_the_update(version, &path)))?;

    let icons = [
        icon::make(icon::IDLE)?,
        icon::make(icon::LISTENING)?,
        icon::make(icon::THINKING)?,
        icon::make(icon::DOING)?,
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
            wake,
            listener: None,
        })
    });
    add_tray_icon();
    // A volume left down when Wayfinder was closed in the middle of a request.
    std::thread::spawn(crate::quieter::put_back);
    std::thread::spawn(crate::talk::warm_up);
    // The first run, or a path gone: the settings window opens on what this PC needs.
    if loaded.is_ok() && crate::setup::is_needed(&config) {
        info!("something Wayfinder needs is missing: the setup opens");
        open_settings(Some("setup"));
    }
    if config.wake.enabled && !State::load().wake_off {
        start_wake(&config);
    }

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
    if !config.do_hotkey.trim().is_empty() {
        match config::parse_hotkey(&config.do_hotkey) {
            Ok((modifiers, key)) => {
                let registered = unsafe {
                    RegisterHotKey(
                        Some(hwnd),
                        DO_HOTKEY_ID,
                        HOT_KEY_MODIFIERS(modifiers) | MOD_NOREPEAT,
                        key,
                    )
                };
                if registered.is_err() {
                    balloon(
                        &config.name,
                        &format!("{} {}", ui.hotkey_taken, config.do_hotkey),
                    );
                } else {
                    info!("ready: {} does a task", config.do_hotkey);
                }
            }
            Err(e) => balloon(&config.name, &format!("{}: {e:#}", ui.config_problem)),
        }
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
    set_gate_hook(false);
    if let Some(listener) = with_app(|app| app.listener.take()).flatten() {
        listener.stop();
    }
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

/// Closes the Wayfinder running in this session, if there is one, and waits until its process has
/// ended. Its window goes first, but it holds the one-per-session mutex while it stops its
/// servers: a Wayfinder started before the end of that would take it for one still running, open
/// the settings window and exit.
pub fn quit_and_wait(limit: Duration) -> Result<()> {
    let Ok(hwnd) = (unsafe { FindWindowW(w!("WayfinderTray"), None) }) else {
        return Ok(());
    };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // Opened before it is asked to close: afterwards its number could be another program's.
    let running = Running::open(pid)?;
    quit_running();
    if !running.ended_within(limit) {
        bail!("Wayfinder did not close within {} s", limit.as_secs());
    }
    Ok(())
}

/// Another process, to wait for its end.
struct Running(HANDLE);

impl Running {
    fn open(pid: u32) -> Result<Self> {
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
            .context("the running Wayfinder cannot be waited for")?;
        Ok(Self(handle))
    }

    fn ended_within(&self, limit: Duration) -> bool {
        let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        unsafe { WaitForSingleObject(self.0, limit) == WAIT_OBJECT_0 }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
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
        WM_HOTKEY => on_hotkey(if wparam.0 as i32 == DO_HOTKEY_ID {
            Mode::Do
        } else {
            Mode::Teach
        }),
        WM_GATE => set_gate_hook(wparam.0 == 1),
        WM_PAUSE => {
            if phase() == Phase::Doing {
                info!("the user took over: paused");
                with_app(|app| {
                    app.flags.paused.store(true, Ordering::Relaxed);
                });
            }
        }
        WM_CONFIRM => {
            with_app(|app| app.flags.confirm.store(wparam.0 as u8, Ordering::Relaxed));
        }
        WM_INTERJECT => {
            if phase() == Phase::Doing {
                info!("Shift: listening");
                talk_during_task();
            } else {
                info!("Shift: no task is running to talk to");
            }
        }
        WM_SHIFT_DOWN => unsafe {
            let _ = SetTimer(Some(hwnd), SHIFT_TIMER, SHIFT_HOLD_MS, None);
        },
        WM_TIMER if wparam.0 == SHIFT_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), SHIFT_TIMER);
            }
            if SHIFT_DOWN.load(Ordering::Relaxed)
                && SHIFT_ALONE.load(Ordering::Relaxed)
                && phase() == Phase::Doing
            {
                SHIFT_HELD.store(true, Ordering::Relaxed);
                info!("Shift held: listening until it is let go");
                with_app(|app| app.flags.holding.store(true, Ordering::Relaxed));
                talk_during_task();
            }
        }
        WM_SETTINGS => on_settings_saved(wparam.0 != 0),
        WM_SHIFT_UP => {
            info!("Shift let go");
            with_app(|app| {
                app.flags.holding.store(false, Ordering::Relaxed);
                app.flags.stop_listening.store(true, Ordering::Relaxed);
            });
        }
        WM_WAKE => on_wake(),
        WM_WAKE_FAILED => {
            let ended = wparam.0 == 1;
            if ended {
                with_app(|app| app.listener.take());
            }
            let reason = WAKE_ERROR.lock().unwrap().clone();
            if let Some(path) = with_app(|app| app.config_path.clone()) {
                let config = Config::load(&path).unwrap_or_default();
                let ui = strings::interface(&config.ui_language);
                let what = if ended {
                    ui.wake_failed
                } else {
                    ui.wake_waiting
                };
                balloon(&config.name, &format!("{what}: {reason}"));
            }
        }
        WM_TRAY => {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                show_menu(hwnd);
            }
        }
        WM_PHASE => on_phase(),
        WM_ESCAPE => on_escape(),
        WM_WTSSESSION_CHANGE => on_session_change(wparam.0 as u32),
        WM_WATCH => watch_clicks(true),
        WM_CLICKED => {
            watch_clicks(false);
            let (x, y) = (wparam.0 as i32, lparam.0 as i32);
            with_app(|app| app.jobs.send(Job::Click(x, y)));
        }
        WM_TIMER if wparam.0 == WATCH_TIMER => watch_clicks(false),
        WM_TIMER if wparam.0 == VOICE_TIMER => watch_escape(),
        // `taskkill` without /F, or another program asking Wayfinder to close.
        WM_CLOSE => quit(),
        WM_DESTROY => unsafe {
            let _ = WTSUnRegisterSessionNotification(hwnd);
            PostQuitMessage(0)
        },
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => add_tray_icon(),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

/// The PC was locked or unlocked (see `Lock`).
fn on_session_change(event: u32) {
    let listening = with_app(|app| app.listener.is_some()).unwrap_or(false);
    let mut lock = LOCK.get();
    let what = lock.change(event, listening);
    LOCK.set(lock);
    match what {
        OnLock::Stop => {
            info!("the PC was locked: nothing is done or listened for until it is unlocked");
            drop_request();
            watch_clicks(false);
            // Waits until it has let go of the microphone and of the sound it kept. One that was
            // still trying to open it does not try again.
            if let Some(listener) = with_app(|app| app.listener.take()).flatten() {
                listener.stop();
            }
        }
        OnLock::Listen => {
            info!("the PC was unlocked: listening for the name again");
            if let Some(path) = with_app(|app| app.config_path.clone()) {
                start_wake(&Config::load(&path).unwrap_or_default());
            }
        }
        OnLock::Nothing => {}
    }
}

/// Starts a request about the foreground window; false when there is no window to work on.
fn start_request(mode: Mode) -> bool {
    if LOCK.get().locked {
        return false; // a name heard just before
    }
    let window = match uia::foreground_window() {
        Ok(w) => w,
        Err(e) => {
            warn!("no window to work on: {e:#}");
            return false;
        }
    };
    if window.hwnd == MAIN.load(Ordering::Relaxed) {
        return false; // our own hidden window, right after the menu
    }
    // A click from here on is not about the previous answer.
    watch_clicks(false);
    PHASE.store(Phase::Listening as u8, Ordering::Relaxed);
    ESC.set(Esc {
        spent: false,
        ..ESC.get()
    });
    with_app(|app| {
        app.flags.reset();
        let _ = app.jobs.send(Job::Ask(window, mode));
    });
    on_phase();
    true
}

/// A name was heard. When nothing is going on (or an answer is being said) it starts a request.
/// During a task it is Shift: what is said next goes to the task, which keeps its thread ("que
/// sea otra en lugar de esa" changes only that); during a pause it is a new request, or "go
/// on". While it thinks about a request, that one is cut short and it listens again.
fn on_wake() {
    let heard = match phase() {
        Phase::Idle => start_request(Mode::Teach),
        Phase::Doing if is_cancelled() => {
            listen_again(Mode::Teach);
            true
        }
        Phase::Doing => {
            let paused = with_app(|app| app.flags.paused.load(Ordering::Relaxed)).unwrap_or(false);
            if paused {
                talk_after_pause();
            } else {
                info!("the name during the task: listening");
                talk_during_task();
            }
            true
        }
        Phase::Thinking => {
            listen_again(Mode::Teach);
            true
        }
        Phase::Listening => false,
    };
    if !heard {
        with_app(|app| app.wake.close_tap());
    }
}

/// Whether the request that runs was cancelled and is only about to end.
fn is_cancelled() -> bool {
    with_app(|app| app.flags.cancel.load(Ordering::Relaxed)).unwrap_or(false)
}

/// The name or a hotkey while a request is being thought about: that one is cut short, and a new
/// one starts as soon as it has ended.
fn listen_again(mode: Mode) {
    info!("called while thinking: that request is cut short, listening again");
    tts::stop();
    let next = match mode {
        Mode::Teach => RELISTEN_TEACH,
        Mode::Do => RELISTEN_DO,
    };
    RELISTEN.store(next, Ordering::Relaxed);
    with_app(|app| {
        app.wake.want_tap();
        // One already dropped with Esc is not kept for the next request to refer to.
        if !app.flags.cancel.load(Ordering::Relaxed) {
            app.flags.cut.store(true, Ordering::Relaxed);
        }
        app.flags.cancel.store(true, Ordering::Relaxed);
    });
}

/// Shift, or the name, during a running task: the task listens, and what is said is added to it
/// ("para" stops it). Whatever Wayfinder is saying stops: the user has the turn, and the
/// microphone would hear both.
fn talk_during_task() {
    tts::stop();
    with_app(|app| {
        app.wake.want_tap();
        app.flags.interject.store(true, Ordering::Relaxed);
    });
}

/// The name or the hotkey during a paused task: the task listens, and what is said replaces it,
/// unless it is "go on" ("sigue") or "stop".
fn talk_after_pause() {
    info!("listening during the pause: a new request, or \"go on\"");
    tts::stop();
    remember_origin();
    with_app(|app| {
        app.wake.want_tap();
        app.flags.restart.store(true, Ordering::Relaxed);
        app.flags.interject.store(true, Ordering::Relaxed);
    });
}

fn start_wake(config: &Config) {
    let Some(shared) = with_app(|app| app.wake.clone()) else {
        return;
    };
    let started = wake::Listener::start(
        config,
        shared,
        |word| unsafe {
            let _ = PostMessageW(Some(main_hwnd()), WM_WAKE, WPARAM(word), LPARAM(0));
        },
        |reason, ended| {
            *WAKE_ERROR.lock().unwrap() = reason;
            let ended = WPARAM(usize::from(ended));
            unsafe {
                let _ = PostMessageW(Some(main_hwnd()), WM_WAKE_FAILED, ended, LPARAM(0));
            }
        },
    );
    match started {
        Ok((listener, _)) => {
            with_app(|app| app.listener = Some(listener));
        }
        Err(e) => {
            let ui = strings::interface(&config.ui_language);
            balloon(&config.name, &format!("{}: {e:#}", ui.wake_failed));
        }
    }
}

fn on_hotkey(mode: Mode) {
    match phase() {
        Phase::Idle => {
            start_request(mode);
        }
        // The hotkey again: the request is complete.
        Phase::Listening => {
            with_app(|app| app.flags.stop_listening.store(true, Ordering::Relaxed));
        }
        // Not what was wanted, or taking too long: the same as the name.
        Phase::Thinking => listen_again(mode),
        Phase::Doing if is_cancelled() => listen_again(mode),
        // While doing a task, the hotkey pauses it; during a pause it listens, as the name does.
        Phase::Doing => {
            let paused = with_app(|app| app.flags.paused.load(Ordering::Relaxed)).unwrap_or(false);
            if paused {
                talk_after_pause();
            } else {
                PAUSE_SENT.store(true, Ordering::Relaxed);
                info!("paused by the hotkey");
                with_app(|app| {
                    app.flags.paused.store(true, Ordering::Relaxed);
                });
            }
        }
    }
}

/// The "do it" gate, as the worker sees it.
struct AppGate;

impl Gate for AppGate {
    fn watch(&self, on: bool) {
        if on {
            remember_origin();
            GATE.store(GATE_RUN, Ordering::Relaxed);
        } else {
            GATE.store(GATE_OFF, Ordering::Relaxed);
        }
        unsafe {
            let _ = PostMessageW(Some(main_hwnd()), WM_GATE, WPARAM(on as usize), LPARAM(0));
        }
    }

    fn confirm(&self, flags: &Flags, rect: Option<Rect>, key: Option<u16>) -> Confirmation {
        flags.confirm.store(0, Ordering::Relaxed);
        CONFIRM_HAS_RECT.store(rect.is_some(), Ordering::Relaxed);
        if let Some(r) = rect {
            for (slot, value) in CONFIRM_RECT.iter().zip([r.left, r.top, r.right, r.bottom]) {
                slot.store(value, Ordering::Relaxed);
            }
        }
        CONFIRM_KEY.store(u32::from(key.unwrap_or(0)), Ordering::Relaxed);
        GATE.store(GATE_CONFIRM, Ordering::Relaxed);
        let since = Instant::now();
        let answer = loop {
            match flags.confirm.load(Ordering::Relaxed) {
                1 => break Confirmation::Done,
                2 => break Confirmation::No,
                _ => {}
            }
            if flags.cancel.load(Ordering::Relaxed) {
                break Confirmation::No;
            }
            if flags.interject.load(Ordering::Relaxed) {
                break Confirmation::Talk;
            }
            if since.elapsed() > CONFIRM_LIMIT {
                break Confirmation::TimedOut;
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        remember_origin();
        GATE.store(GATE_RUN, Ordering::Relaxed);
        answer
    }
}

/// How long a risky step waits for the user.
pub(crate) const CONFIRM_LIMIT: Duration = Duration::from_secs(60);

/// Where the pointer is now: moving it farther than `TAKE_OVER_PIXELS` from here pauses the run.
fn remember_origin() {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    ORIGIN_X.store(point.x, Ordering::Relaxed);
    ORIGIN_Y.store(point.y, Ordering::Relaxed);
    PAUSE_SENT.store(false, Ordering::Relaxed);
}

fn set_gate_hook(on: bool) {
    let current = GATE_HOOK.load(Ordering::Relaxed);
    unsafe {
        if on && current == 0 {
            let module = GetModuleHandleW(None).ok();
            match SetWindowsHookExW(
                WH_MOUSE_LL,
                Some(gate_mouse_hook),
                module.map(Into::into),
                0,
            ) {
                Ok(hook) => GATE_HOOK.store(hook.0 as isize, Ordering::Relaxed),
                Err(e) => warn!("the mouse will not pause tasks: {e}"),
            }
        } else if !on && current != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(current as *mut _));
            GATE_HOOK.store(0, Ordering::Relaxed);
        }
    }
}

fn post(message: u32, wparam: usize) {
    unsafe {
        let _ = PostMessageW(Some(main_hwnd()), message, WPARAM(wparam), LPARAM(0));
    }
}

/// The user taking over: a physical click, wheel, or a real movement of the mouse pauses a task.
/// On a risky step, the user's own left click on the control confirms it (and goes through to
/// the app); any other click is a no. Input sent by programs is never seen as the user's.
unsafe extern "system" fn gate_mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let message = wparam.0 as u32;
        let button = matches!(
            message,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        );
        if info.flags & LLMHF_INJECTED != 0 {
            // Wayfinder's own fallback click moved the pointer: measure the user's moves from there.
            if message == WM_MOUSEMOVE {
                ORIGIN_X.store(info.pt.x, Ordering::Relaxed);
                ORIGIN_Y.store(info.pt.y, Ordering::Relaxed);
            }
        } else {
            // Shift held through a click or the wheel was not a tap.
            if button || matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
                SHIFT_ALONE.store(false, Ordering::Relaxed);
            }
            match GATE.load(Ordering::Relaxed) {
                GATE_RUN => {
                    let moved = message == WM_MOUSEMOVE && {
                        let dx = i64::from(info.pt.x - ORIGIN_X.load(Ordering::Relaxed));
                        let dy = i64::from(info.pt.y - ORIGIN_Y.load(Ordering::Relaxed));
                        dx * dx + dy * dy > TAKE_OVER_PIXELS * TAKE_OVER_PIXELS
                    };
                    let wheel = matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
                    if (button || wheel || moved) && !PAUSE_SENT.swap(true, Ordering::Relaxed) {
                        post(WM_PAUSE, 0);
                    }
                }
                GATE_CONFIRM if button => {
                    let r = &CONFIRM_RECT;
                    let inside = CONFIRM_HAS_RECT.load(Ordering::Relaxed)
                        && info.pt.x >= r[0].load(Ordering::Relaxed)
                        && info.pt.y >= r[1].load(Ordering::Relaxed)
                        && info.pt.x <= r[2].load(Ordering::Relaxed)
                        && info.pt.y <= r[3].load(Ordering::Relaxed);
                    let yes = message == WM_LBUTTONDOWN && inside;
                    post(WM_CONFIRM, if yes { 1 } else { 2 });
                }
                _ => {}
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Who sent a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyFrom {
    Keyboard,
    /// A program that is not Wayfinder: one that remaps the keyboard, the on-screen keyboard, a
    /// remote desktop. What the user does goes through it, so it counts as theirs, except to
    /// confirm a risky step.
    Program,
    /// Wayfinder itself (see `act::OWN_INPUT`).
    Wayfinder,
}

fn key_from(injected: bool, mark: usize) -> KeyFrom {
    match (injected, mark) {
        (true, act::OWN_INPUT) => KeyFrom::Wayfinder,
        (true, _) => KeyFrom::Program,
        (false, _) => KeyFrom::Keyboard,
    }
}

/// What a key is to a risky step that waits for `wanted` (0: for a click): that key confirms it
/// and any other is a no. The right key from a program is neither: only the user's own hand on
/// the keyboard confirms.
fn key_confirms(vk: u32, wanted: u32, from: KeyFrom) -> Option<bool> {
    let right = wanted != 0 && vk == wanted;
    match from {
        KeyFrom::Program if right => None,
        _ => Some(right),
    }
}

/// Shift pressed and let go alone, quickly, while a task runs: the user has something to say.
/// Shift with another key (a capital letter, Shift+click) is not a tap.
fn shift_tap(vk: u32, message: u32, time: u32) {
    let is_shift = matches!(vk, 0x10 | 0xA0 | 0xA1);
    let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
    if !is_shift {
        if down {
            SHIFT_ALONE.store(false, Ordering::Relaxed);
        }
        return;
    }
    // While a task runs, and while it waits for the user to confirm a risky step.
    let gate = GATE.load(Ordering::Relaxed);
    let in_task = gate == GATE_RUN || gate == GATE_CONFIRM;
    if down {
        // Held keys repeat: only the first press counts.
        if !SHIFT_DOWN.swap(true, Ordering::Relaxed) {
            SHIFT_ALONE.store(true, Ordering::Relaxed);
            SHIFT_SINCE.store(time, Ordering::Relaxed);
            if in_task {
                post(WM_SHIFT_DOWN, 0);
            }
        }
        return;
    }
    SHIFT_DOWN.store(false, Ordering::Relaxed);
    // Let go after holding it to talk: what was said is complete.
    if SHIFT_HELD.swap(false, Ordering::Relaxed) {
        SHIFT_ALONE.store(false, Ordering::Relaxed);
        post(WM_SHIFT_UP, 0);
        return;
    }
    let quick = time.wrapping_sub(SHIFT_SINCE.load(Ordering::Relaxed)) <= SHIFT_TAP_MS;
    if SHIFT_ALONE.swap(false, Ordering::Relaxed) && quick && in_task {
        post(WM_INTERJECT, 0);
    }
}

/// A key of the user's during "do it": a key on its own pauses the task (a shortcut with Ctrl, Alt
/// or Win does not, so the hotkeys work); on a risky step it answers it (see `key_confirms`).
fn gate_key(vk: u32, from: KeyFrom) {
    const MODIFIERS: [u16; 9] = [0x10, 0x11, 0x12, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5];
    if MODIFIERS.contains(&(vk as u16)) || vk == 0x5B || vk == 0x5C {
        return;
    }
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
    match GATE.load(Ordering::Relaxed) {
        GATE_RUN => {
            let shortcut = down(0x11) || down(0x12) || down(0x5B) || down(0x5C);
            if !shortcut && !PAUSE_SENT.swap(true, Ordering::Relaxed) {
                post(WM_PAUSE, 0);
            }
        }
        GATE_CONFIRM => {
            let wanted = CONFIRM_KEY.load(Ordering::Relaxed);
            if let Some(yes) = key_confirms(vk, wanted, from) {
                post(WM_CONFIRM, if yes { 1 } else { 2 });
            }
        }
        _ => {}
    }
}

/// Watches the keyboard while a request runs, while its answer is still being said, which goes on
/// after the request ended, and until the Esc that stopped something is let go: held down, it
/// repeats. The rest of the time no key goes through Wayfinder.
fn watch_escape() {
    let phase = phase();
    let held = ESC.get().is_held(unsafe { GetTickCount() });
    let watch = phase != Phase::Idle || tts::speaking() || held;
    set_hook(watch);
    let hwnd = Some(main_hwnd());
    unsafe {
        if phase == Phase::Idle && watch {
            SetTimer(hwnd, VOICE_TIMER, VOICE_CHECK_MS, None);
        } else {
            let _ = KillTimer(hwnd, VOICE_TIMER);
        }
    }
}

/// The icon follows the phase, and so does who gets Esc.
fn on_phase() {
    let phase = phase();
    watch_escape();
    with_app(|app| {
        app.wake.set_busy(phase != Phase::Idle);
        app.wake.set_recording(phase == Phase::Listening);
    });
    if phase == Phase::Idle {
        let mode = match RELISTEN.swap(0, Ordering::Relaxed) {
            RELISTEN_TEACH => Some(Mode::Teach),
            RELISTEN_DO => Some(Mode::Do),
            _ => None,
        };
        if let Some(mode) = mode
            && start_request(mode)
        {
            return;
        }
    }
    with_app(|app| {
        let icon = app.icons[phase as usize];
        modify_icon(app.hwnd, icon, &app.tip);
    });
}

fn on_escape() {
    if phase() == Phase::Idle {
        info!("Esc: the voice is cut short");
    } else {
        info!("Esc: request cancelled");
    }
    drop_request();
}

/// Cancels the request that runs, if any, says no more of an answer and clears the screen.
fn drop_request() {
    tts::stop();
    RELISTEN.store(0, Ordering::Relaxed);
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
            // What was seen before the hook was last taken off is no longer so.
            SHIFT_DOWN.store(GetAsyncKeyState(0x10) < 0, Ordering::Relaxed);
            SHIFT_ALONE.store(false, Ordering::Relaxed);
            SHIFT_HELD.store(false, Ordering::Relaxed);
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

/// Takes the Esc that is Wayfinder's (see `Esc`) and tells the main window. Wayfinder's own keys pass
/// through unseen; those of other programs count as the user's (see `KeyFrom`).
unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let from = key_from((info.flags & LLKHF_INJECTED).0 != 0, info.dwExtraInfo);
        let users = from != KeyFrom::Wayfinder;
        let message = wparam.0 as u32;
        if users
            && info.vkCode != VK_ESCAPE.0 as u32
            && (message == WM_KEYDOWN || message == WM_SYSKEYDOWN)
        {
            gate_key(info.vkCode, from);
        }
        if users {
            shift_tap(info.vkCode, message, info.time);
        }
        if info.vkCode == VK_ESCAPE.0 as u32 && users {
            let pressed = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
            let mut esc = ESC.get();
            let what = esc.key(pressed, info.time, phase(), tts::speaking());
            ESC.set(esc);
            if what == EscKey::Cancel {
                post(WM_ESCAPE, 0);
            }
            if what != EscKey::Pass {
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
    let listening = with_app(|app| app.listener.is_some()).unwrap_or(false);

    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Ok(models) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            return;
        };
        let Ok(languages) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            let _ = DestroyMenu(models);
            return;
        };
        let Ok(paces) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            let _ = DestroyMenu(models);
            let _ = DestroyMenu(languages);
            return;
        };
        let Ok(captions) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            let _ = DestroyMenu(models);
            let _ = DestroyMenu(languages);
            let _ = DestroyMenu(paces);
            return;
        };
        let Ok(voices) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            let _ = DestroyMenu(models);
            let _ = DestroyMenu(languages);
            let _ = DestroyMenu(paces);
            let _ = DestroyMenu(captions);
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
        if config.has_paid_model()
            && let Ok(spend) = Spend::load()
        {
            let text = spend.fill_in(ui.cost_this_month, config.claude.monthly_limit_usd);
            item(menu, MF_STRING | MF_GRAYED, 0, &text);
        }
        let state = State::load();
        let language = state.language(&config.ui_language);
        for (i, code) in SPEECH_CHOICES.iter().enumerate() {
            let check = if language.code() == *code {
                MF_CHECKED
            } else {
                Default::default()
            };
            let label = if *code == "es" { "Español" } else { "English" };
            item(languages, MF_STRING | check, ID_SPEECH + i, label);
        }
        item(menu, MF_POPUP, languages.0 as usize, ui.speech_language);
        if config.voice.speak {
            let current = tts::voice_for(language, &config.voice, &state).1;
            let mut online = false;
            for (i, voice) in tts::VOICES.iter().enumerate() {
                if voice.lang != language {
                    continue;
                }
                if voice.online && !online {
                    online = true;
                    let _ = AppendMenuW(voices, MF_SEPARATOR, 0, PCWSTR::null());
                }
                let check = if current == voice.id {
                    MF_CHECKED
                } else {
                    Default::default()
                };
                let gender = if voice.female { ui.female } else { ui.male };
                let label = if voice.online {
                    format!("{} — {gender}, {}", voice.name, ui.online)
                } else {
                    format!("{} — {gender}", voice.name)
                };
                item(voices, MF_STRING | check, ID_VOICE + i, &label);
            }
            item(menu, MF_POPUP, voices.0 as usize, ui.voice);
        } else {
            let _ = DestroyMenu(voices);
        }
        let pace = State::load().pace;
        for (i, choice) in Pace::ALL.iter().enumerate() {
            let check = if pace == *choice {
                MF_CHECKED
            } else {
                Default::default()
            };
            item(paces, MF_STRING | check, ID_PACE + i, ui.paces[i]);
        }
        item(menu, MF_POPUP, paces.0 as usize, ui.action_speed);
        let state = State::load();
        for (i, style) in CaptionStyle::ALL.iter().enumerate() {
            let check = if state.caption_style == *style {
                MF_CHECKED
            } else {
                Default::default()
            };
            item(
                captions,
                MF_STRING | check,
                ID_CAPTION_STYLE + i,
                ui.caption_styles[i],
            );
        }
        let _ = AppendMenuW(captions, MF_SEPARATOR, 0, PCWSTR::null());
        for (i, size) in CaptionSize::ALL.iter().enumerate() {
            let check = if state.caption_size == *size {
                MF_CHECKED
            } else {
                Default::default()
            };
            item(
                captions,
                MF_STRING | check,
                ID_CAPTION_SIZE + i,
                ui.caption_sizes[i],
            );
        }
        item(menu, MF_POPUP, captions.0 as usize, ui.caption);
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
        item(menu, MF_STRING, ID_PREFERENCES, ui.open_preferences);
        item(menu, MF_STRING, ID_FORGET, ui.forget_preferences);
        item(menu, MF_STRING, ID_CLEAR, ui.clear_drawings);
        if config.wake.enabled {
            let check = if listening {
                MF_CHECKED
            } else {
                Default::default()
            };
            let names: Vec<String> = config
                .wake
                .words
                .iter()
                .map(|w| format!("“{}”", wake::display_name(w)))
                .collect();
            item(
                menu,
                MF_STRING | check,
                ID_WAKE,
                &format!("{} {}", ui.listen_for, names.join(" / ")),
            );
            if listening {
                let check = if State::load().wake_media_off {
                    Default::default()
                } else {
                    MF_CHECKED
                };
                item(menu, MF_STRING | check, ID_WAKE_MEDIA, ui.wake_during_media);
                let check = if State::load().wake_when_occupied {
                    MF_CHECKED
                } else {
                    Default::default()
                };
                item(
                    menu,
                    MF_STRING | check,
                    ID_WAKE_OCCUPIED,
                    ui.wake_when_occupied,
                );
                let why = wake::let_go().map(|why| match why {
                    wake::LetGo::Media => ui.let_go_media.to_string(),
                    wake::LetGo::Occupied(By::Microphone(app)) => {
                        ui.let_go_microphone.replace("{app}", &app)
                    }
                    wake::LetGo::Occupied(By::Game(app)) => ui.let_go_game.replace("{app}", &app),
                });
                if let Some(why) = why {
                    item(menu, MF_STRING | MF_GRAYED, 0, &why);
                }
            }
        }
        if config.voice.speak {
            let check = if State::load().speak_off {
                Default::default()
            } else {
                MF_CHECKED
            };
            item(menu, MF_STRING | check, ID_SPEAK, ui.speak_answers);
        }
        let check = if State::load().obey_off {
            Default::default()
        } else {
            MF_CHECKED
        };
        item(menu, MF_STRING | check, ID_OBEY, ui.obey);
        // Only when the settings let the model think at all.
        if config.do_thinking {
            let check = if State::load().quick_steps {
                Default::default()
            } else {
                MF_CHECKED
            };
            item(menu, MF_STRING | check, ID_THINK, ui.think_steps);
        }
        let check = if State::load().finish_unchecked {
            MF_CHECKED
        } else {
            Default::default()
        };
        item(menu, MF_STRING | check, ID_FINISH, ui.finish_unchecked);
        let check = if autostart_on {
            MF_CHECKED
        } else {
            Default::default()
        };
        item(menu, MF_STRING | check, ID_AUTOSTART, ui.autostart);
        if config.check_updates
            && let Some(new) = updates::newer()
        {
            let text = ui.update.replace("{version}", &new.version);
            item(menu, MF_STRING, ID_UPDATE, &text);
        }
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
        ID_CONFIG => open_settings(None),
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
        ID_PREFERENCES => open_settings(Some("preferences")),
        ID_FORGET => match crate::preferences::forget() {
            Ok(()) => info!("the preferences were emptied from the menu"),
            Err(e) => warn!("could not empty the preferences: {e:#}"),
        },
        ID_CLEAR => {
            with_app(|app| {
                if let Some(overlay) = &app.overlay {
                    overlay.hide();
                }
            });
        }
        ID_AUTOSTART => {
            if let Err(e) = autostart::set(!autostart_on) {
                warn!("start with Windows: {e:#}");
            }
        }
        ID_WAKE => {
            if listening {
                if let Some(listener) = with_app(|app| app.listener.take()).flatten() {
                    listener.stop();
                }
                info!("wake word off");
            } else {
                start_wake(&config);
            }
            let state = State {
                wake_off: listening,
                ..State::load()
            };
            if let Err(e) = state.save() {
                warn!("could not save the wake word's state: {e:#}");
            }
        }
        ID_WAKE_MEDIA => {
            // The listener reads it every few seconds: nothing to restart.
            let state = State::load();
            let wake_media_off = !state.wake_media_off;
            info!(
                "listening for the name while media plays: {}",
                if wake_media_off { "off" } else { "on" }
            );
            if let Err(e) = (State {
                wake_media_off,
                ..state
            })
            .save()
            {
                warn!("could not save the menu's state: {e:#}");
            }
        }
        ID_UPDATE => {
            if let Some(new) = updates::newer() {
                install_update(new, &config);
            }
        }
        ID_WAKE_OCCUPIED => {
            // Read by the listener every few seconds, as the one above.
            let state = State::load();
            let wake_when_occupied = !state.wake_when_occupied;
            info!(
                "listening for the name in calls and games: {}",
                if wake_when_occupied { "on" } else { "off" }
            );
            if let Err(e) = (State {
                wake_when_occupied,
                ..state
            })
            .save()
            {
                warn!("could not save the menu's state: {e:#}");
            }
        }
        ID_SPEAK => {
            let state = State::load();
            let speak_off = !state.speak_off;
            if speak_off {
                tts::stop();
            }
            info!("spoken answers {}", if speak_off { "off" } else { "on" });
            if let Err(e) = (State { speak_off, ..state }).save() {
                warn!("could not save the voice's state: {e:#}");
            }
        }
        ID_THINK => {
            let state = State::load();
            let quick_steps = !state.quick_steps;
            info!(
                "thinking before each step: {}",
                if quick_steps { "off" } else { "on" }
            );
            if let Err(e) = (State {
                quick_steps,
                ..state
            })
            .save()
            {
                warn!("could not save the menu's state: {e:#}");
            }
        }
        ID_FINISH => {
            let state = State::load();
            let finish_unchecked = !state.finish_unchecked;
            info!(
                "finishing without checking the result: {}",
                if finish_unchecked { "on" } else { "off" }
            );
            if let Err(e) = (State {
                finish_unchecked,
                ..state
            })
            .save()
            {
                warn!("could not save the menu's state: {e:#}");
            }
        }
        ID_OBEY => {
            let state = State::load();
            let obey_off = !state.obey_off;
            info!(
                "doing what is asked without \"do it\": {}",
                if obey_off { "off" } else { "on" }
            );
            if let Err(e) = (State { obey_off, ..state }).save() {
                warn!("could not save the menu's state: {e:#}");
            }
        }
        ID_QUIT => quit(),
        id if (ID_VOICE..ID_VOICE + tts::VOICES.len()).contains(&id) => {
            let voice = &tts::VOICES[id - ID_VOICE];
            info!("voice for {:?}: {}", voice.lang, voice.id);
            let mut state = State::load();
            match voice.lang {
                crate::brain::Language::Spanish => state.voice_es = voice.id.to_string(),
                crate::brain::Language::English => state.voice_en = voice.id.to_string(),
            }
            if let Err(e) = state.save() {
                warn!("could not save the voice: {e:#}");
            }
        }
        id if (ID_SPEECH..ID_SPEECH + SPEECH_CHOICES.len()).contains(&id) => {
            let code = SPEECH_CHOICES[id - ID_SPEECH];
            info!("language: {code} (menu, listening, replies and voice)");
            let state = State {
                speech_language: code.to_string(),
                ..State::load()
            };
            if let Err(e) = state.save() {
                warn!("could not save the spoken language: {e:#}");
            }
        }
        id if (ID_CAPTION_STYLE..ID_CAPTION_STYLE + CaptionStyle::ALL.len()).contains(&id)
            || (ID_CAPTION_SIZE..ID_CAPTION_SIZE + CaptionSize::ALL.len()).contains(&id) =>
        {
            let mut state = State::load();
            if id >= ID_CAPTION_SIZE {
                state.caption_size = CaptionSize::ALL[id - ID_CAPTION_SIZE];
            } else {
                state.caption_style = CaptionStyle::ALL[id - ID_CAPTION_STYLE];
            }
            info!(
                "caption: {:?}, {:?}",
                state.caption_style, state.caption_size
            );
            if let Err(e) = state.save() {
                warn!("could not save the caption's look: {e:#}");
            }
            let caption = overlay::Caption {
                style: state.caption_style,
                size: state.caption_size,
            };
            if let Some(remote) = with_app(|app| app.overlay.clone()).flatten() {
                remote.caption(caption, ui.caption_sample);
            }
        }
        id if (ID_PACE..ID_PACE + Pace::ALL.len()).contains(&id) => {
            let pace = Pace::ALL[id - ID_PACE];
            info!("speed of the steps: {pace:?}");
            if let Err(e) = (State {
                pace,
                ..State::load()
            })
            .save()
            {
                warn!("could not save the speed of the steps: {e:#}");
            }
        }
        id if id >= ID_MODEL && id - ID_MODEL < choices.len() => {
            let choice = &choices[id - ID_MODEL];
            let state = State {
                model: choice.name.clone(),
                ..State::load()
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
/// Opens the settings window (`wayfinder.exe --settings`), at `section` when given.
fn open_settings(section: Option<&str>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut command = std::process::Command::new(exe);
    command.arg("--settings");
    if let Some(section) = section {
        command.arg(section);
    }
    if let Some(path) = with_app(|app| app.config_path.clone()) {
        command.arg("--config").arg(path);
    }
    if let Err(e) = command.spawn() {
        warn!("could not open the settings window: {e:#}");
    }
}

/// The settings window saved. The next request reads the settings again anyway; the icon's
/// tip, the model and the caption's look change now.
fn on_settings_saved(caption: bool) {
    let Some(path) = with_app(|app| app.config_path.clone()) else {
        return;
    };
    let config = Config::load(&path).unwrap_or_default();
    info!("the settings window saved");
    with_app(|app| {
        app.tip = tooltip(&config);
        modify_icon(app.hwnd, app.icons[phase() as usize], &app.tip);
        let _ = app.jobs.send(Job::Reload);
    });
    if caption {
        let state = State::load();
        let ui = strings::interface(&config.ui_language);
        if let Some(remote) = with_app(|app| app.overlay.clone()).flatten() {
            let look = overlay::Caption {
                style: state.caption_style,
                size: state.caption_size,
            };
            remote.caption(look, ui.caption_sample);
        }
    }
}

/// Downloads and installs the version picked in the menu, on a thread of its own.
fn install_update(new: updates::Release, config: &Config) {
    let ui = strings::interface(&config.ui_language);
    let name = config.name.clone();
    std::thread::spawn(move || {
        let text = ui.update_downloading.replace("{version}", &new.version);
        balloon(&name, &text);
        if let Err(e) = updates::install(&new) {
            balloon(&name, &ui.update_failed.replace("{why}", &format!("{e:#}")));
        }
    });
}

/// Tells the user, once, that a version is out.
fn tell_of_the_update(version: &str, config_path: &Path) {
    let config = Config::load(config_path).unwrap_or_default();
    let ui = strings::interface(&config.ui_language);
    balloon(&config.name, &ui.update_out.replace("{version}", version));
}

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
    wake: Arc<wake::Shared>,
    remote: Sender<Option<Remote>>,
) {
    let state = State::load();
    let overlay = match Overlay::start(overlay::Options {
        point_seconds: config.point_seconds,
        visible_to_capture: false,
        accent: overlay::parse_color(&config.accent),
        caption: overlay::Caption {
            style: state.caption_style,
            size: state.caption_size,
        },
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
    assistant.gate = Arc::new(AppGate);
    assistant.wake = Some(wake);
    // The guest agents in VMs connect here; read when a VM's window is in front.
    if assistant.config.vm.enabled {
        match guest::Hub::start(guest::loopback()) {
            Ok(hub) => assistant.vms = Some(Arc::new(hub)),
            Err(e) => warn!("VMs are off: {e:#}"),
        }
    }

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
            Job::Ask(window, mode) => {
                ask(&mut assistant, window, &flags, mode);
                tell_of_the_cost(&assistant.config);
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

/// Tells the user, once a month, that the paid models are near the month's limit.
fn tell_of_the_cost(config: &Config) {
    if !config.has_paid_model() {
        return;
    }
    let limit = config.claude.monthly_limit_usd;
    let Ok(spend) = Spend::load() else { return };
    let state = State::load();
    if !spend.is_near(limit) || state.cost_told == spend.month {
        return;
    }
    let ui = strings::interface(&config.ui_language);
    balloon(&config.name, &spend.fill_in(ui.cost_near_limit, limit));
    if let Err(e) = (State {
        cost_told: spend.month,
        ..state
    })
    .save()
    {
        warn!("could not save that the cost was told: {e:#}");
    }
}

fn ask(assistant: &mut Assistant, window: ForegroundWindow, flags: &Flags, mode: Mode) {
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
    match assistant.ask(window, flags, &post_phase, mode) {
        Ok(outcome) => info!("{}", outcome.for_log()),
        Err(e) => error!("request failed: {}", logged::unquoted(&format!("{e:#}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_waited_for_until_it_has_ended() {
        // Windows' ping waits a second between one answer and the next: a process that lasts.
        let start = |answers: &str| {
            std::process::Command::new("ping")
                .args(["-n", answers, "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut long = start("30");
        let running = Running::open(long.id()).unwrap();
        assert!(!running.ended_within(Duration::from_millis(100)));
        long.kill().unwrap();
        assert!(running.ended_within(Duration::from_secs(10)));
        long.wait().unwrap();

        let mut short = start("2");
        let running = Running::open(short.id()).unwrap();
        assert!(running.ended_within(Duration::from_secs(20)));
        assert!(matches!(short.try_wait(), Ok(Some(_))), "it had ended");
    }

    #[test]
    fn only_wayfinders_own_keys_are_not_the_users() {
        assert_eq!(key_from(false, 0), KeyFrom::Keyboard);
        assert_eq!(key_from(true, act::OWN_INPUT), KeyFrom::Wayfinder);
        // A program that remaps the keyboard sends the keys itself, with a mark of its own or none.
        assert_eq!(key_from(true, 0), KeyFrom::Program);
        assert_eq!(key_from(true, 0x110), KeyFrom::Program);
    }

    #[test]
    fn a_risky_step_is_confirmed_only_from_the_keyboard() {
        let enter = 0x0D;
        assert_eq!(key_confirms(enter, enter, KeyFrom::Keyboard), Some(true));
        assert_eq!(key_confirms(enter, enter, KeyFrom::Program), None);
        // Any other key is a no, whoever sends it.
        assert_eq!(key_confirms(0x41, enter, KeyFrom::Keyboard), Some(false));
        assert_eq!(key_confirms(0x41, enter, KeyFrom::Program), Some(false));
        // It waits for a click: no key confirms it.
        assert_eq!(key_confirms(enter, 0, KeyFrom::Keyboard), Some(false));
    }

    #[test]
    fn a_locked_pc_does_not_listen_and_an_unlocked_one_does_as_before() {
        use windows::Win32::UI::WindowsAndMessaging::WTS_REMOTE_DISCONNECT;
        let mut lock = Lock {
            locked: false,
            listened: false,
        };
        assert_eq!(lock.change(WTS_SESSION_LOCK, true), OnLock::Stop);
        assert!(lock.locked);
        // Said twice, or another change of the session (a remote desktop that disconnects).
        assert_eq!(lock.change(WTS_SESSION_LOCK, false), OnLock::Nothing);
        assert_eq!(lock.change(WTS_REMOTE_DISCONNECT, false), OnLock::Nothing);
        assert!(lock.locked);
        assert_eq!(lock.change(WTS_SESSION_UNLOCK, false), OnLock::Listen);
        assert!(!lock.locked);
        // With the wake word off, a request is dropped all the same and nothing listens after.
        assert_eq!(lock.change(WTS_SESSION_LOCK, false), OnLock::Stop);
        assert_eq!(lock.change(WTS_SESSION_UNLOCK, false), OnLock::Nothing);
        assert!(!lock.locked);
    }

    #[test]
    fn esc_cancels_once_and_is_then_the_apps() {
        let mut esc = Esc::NEW;
        let mut key = |pressed, time| esc.key(pressed, time, Phase::Thinking, false);
        assert_eq!(key(true, 1000), EscKey::Cancel);
        // Held down: its repeats and its release belong to the press that cancelled.
        assert_eq!(key(true, 1500), EscKey::Take);
        assert_eq!(key(true, 1530), EscKey::Take);
        assert_eq!(key(false, 1600), EscKey::Take);
        // The request has not ended yet: the second Esc reaches the app in front, whole.
        assert_eq!(key(true, 1700), EscKey::Pass);
        assert_eq!(key(true, 2200), EscKey::Pass);
        assert_eq!(key(false, 2300), EscKey::Pass);
        // A new request can be cancelled again.
        esc.spent = false;
        assert_eq!(esc.key(true, 9000, Phase::Doing, false), EscKey::Cancel);
    }

    #[test]
    fn esc_cuts_an_answer_said_after_its_request_ended() {
        // Whatever Esc did to the request before it.
        for spent in [false, true] {
            let mut esc = Esc { spent, ..Esc::NEW };
            assert_eq!(esc.key(true, 1000, Phase::Idle, true), EscKey::Cancel);
            // Held down: the voice has stopped, and the app does not get the rest of the press.
            assert_eq!(esc.key(true, 1500, Phase::Idle, false), EscKey::Take);
            assert_eq!(esc.key(false, 1600, Phase::Idle, false), EscKey::Take);
            // The second one is the app's.
            assert_eq!(esc.key(true, 1700, Phase::Idle, false), EscKey::Pass);
            assert_eq!(esc.key(false, 1800, Phase::Idle, false), EscKey::Pass);
        }
    }

    #[test]
    fn an_esc_whose_release_was_lost_does_not_take_the_next_ones() {
        let mut esc = Esc::NEW;
        let mut key = |pressed, time| esc.key(pressed, time, Phase::Thinking, false);
        assert_eq!(key(true, u32::MAX - 10), EscKey::Cancel);
        // Windows' clock goes around: still a repeat of the same press.
        assert_eq!(key(true, 400), EscKey::Take);
        assert_eq!(key(true, 60_000), EscKey::Pass);
        assert_eq!(key(false, 60_100), EscKey::Pass);
        // Nor does it keep the hook.
        let held = Esc {
            down: true,
            at: 400,
            ..Esc::NEW
        };
        assert!(held.is_held(1000));
        assert!(!held.is_held(60_000));
        assert!(!Esc::NEW.is_held(1000));
    }

    #[test]
    fn long_text_is_cut_to_fit_and_ends_with_nul() {
        let mut tip = [1u16; 8];
        copy_wide(&mut tip, "Wayfinder — Ctrl+Alt+Space");
        assert_eq!(String::from_utf16_lossy(&tip[..7]), "Wayfind");
        assert_eq!(tip[7], 0);
    }
}

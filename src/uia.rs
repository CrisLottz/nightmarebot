//! What is on screen, read from Windows UI Automation (the accessibility tree).
//!
//! Apps describe their buttons, fields, links and menus to screen readers through UI Automation:
//! each element has a name, a type and its exact rectangle on screen. Reading that tree is fast and
//! exact, so the model can pick "element 12" instead of guessing pixels from a screenshot.
//!
//! The whole subtree of the foreground window comes back in **one** cross-process call
//! (`ElementFromHandleBuildCache` with a cache request for the subtree): asking for each property of
//! each element separately would mean thousands of calls into the other app.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, UNICODE_STRING};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Ole::SafeArrayDestroy;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BSTR};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTreeWalker, IUIAutomationValuePattern, TreeScope_Subtree,
    UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_NamePropertyId, UIA_TextPatternId, UIA_ValuePatternId, UIA_ValueValuePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW,
    GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible,
    WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WindowFromPoint,
};
use windows::core::{BOOL, Interface, PWSTR};

/// A rectangle in physical screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }
    pub fn center(&self) -> (i32, i32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
    /// The part of it inside `area` (empty when they do not meet).
    pub fn within(&self, area: &Rect) -> Rect {
        Rect {
            left: self.left.max(area.left),
            top: self.top.max(area.top),
            right: self.right.min(area.right),
            bottom: self.bottom.min(area.bottom),
        }
    }
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

/// The foreground window: what the user is looking at.
#[derive(Debug, Clone)]
pub struct ForegroundWindow {
    pub hwnd: isize,
    pub title: String,
    /// The process file name, such as `Obsidian.exe`.
    pub process: String,
    /// The app's own process: the same as `process`, except for Store apps, whose top window
    /// belongs to `ApplicationFrameHost.exe` (`CalculatorApp.exe` for the Calculator).
    pub app: String,
    pub rect: Rect,
    /// For a window inside a VM: the guest agent that reads it, and the VM's window on this PC.
    /// Its `hwnd` is then the guest's, and `rect` is on this PC's screen.
    pub vm: Option<Box<crate::guest::Vm>>,
}

impl ForegroundWindow {
    /// The (title, process) pairs that settings such as `blocked_windows` and `[journal] private`
    /// match: the window's own, and the VM window's for a window inside a VM.
    pub fn names(&self) -> Vec<(&str, &str)> {
        let mut names = vec![
            (self.title.as_str(), self.process.as_str()),
            (self.title.as_str(), self.app.as_str()),
        ];
        if let Some(vm) = &self.vm {
            names.push((vm.host_title.as_str(), vm.host_process.as_str()));
        }
        names
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiElement {
    /// Number shown to the model; the model answers with it.
    pub id: usize,
    /// Its name on one line, cut when it is long: what the model and the user are shown.
    pub name: String,
    /// The name exactly as the app gives it, when `name` is not (cut, or put on one line).
    pub full_name: Option<String>,
    pub kind: &'static str,
    pub rect: Rect,
}

impl UiElement {
    /// The whole name, as the app gives it: the one to find the control by.
    pub fn whole_name(&self) -> &str {
        self.full_name.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub window: ForegroundWindow,
    pub elements: Vec<UiElement>,
    /// The text in its text boxes and documents, by element id (passwords never).
    pub values: Vec<(usize, String)>,
    /// The text boxes and documents, by element id, whose text could not be read, or not to its
    /// end: what they hold is not known, so nothing may replace it.
    pub unread: Vec<usize>,
    /// Elements in the tree before filtering.
    pub total: usize,
    pub took_ms: u128,
}

/// An element as read from the tree, before filtering.
#[derive(Debug, Clone)]
pub struct RawElement {
    pub name: String,
    /// The text of a text box or a document; empty for other controls and passwords.
    pub value: String,
    /// It is a text box or a document, and `value` is not all it holds.
    pub unread: bool,
    pub control_type: i32,
    pub rect: Rect,
    pub offscreen: bool,
}

pub fn foreground_window() -> Result<ForegroundWindow> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        anyhow::bail!("there is no foreground window");
    }
    describe(hwnd)
}

/// The first visible top-level window whose title contains `needle` (ignoring case).
pub fn find_window(needle: &str) -> Result<ForegroundWindow> {
    struct Search {
        needle: String,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(data.0 as *mut Search);
            if IsWindowVisible(hwnd).as_bool() {
                let mut buf = [0u16; 512];
                let len = GetWindowTextW(hwnd, &mut buf);
                let title = String::from_utf16_lossy(&buf[..len.max(0) as usize]).to_lowercase();
                if !title.is_empty() && title.contains(&search.needle) {
                    search.found = Some(hwnd);
                    return BOOL(0); // stop
                }
            }
            BOOL(1)
        }
    }
    let mut search = Search {
        needle: needle.to_lowercase(),
        found: None,
    };
    unsafe {
        // EnumWindows reports an "error" when the callback stops it early; the result is in `found`.
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    match search.found {
        Some(hwnd) => describe(hwnd),
        None => anyhow::bail!("no visible window has {needle:?} in its title"),
    }
}

/// The top-level windows a user can switch to, front first: those the taskbar and Alt+Tab show
/// (visible, with a title, not owned by another window, not a tool window, not hidden by the
/// shell), without Wayfinder's own and the desktop's. At most `max`.
pub fn open_windows(max: usize) -> Vec<ForegroundWindow> {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let found = &mut *(data.0 as *mut Vec<HWND>);
            if is_switchable(hwnd) {
                found.push(hwnd);
            }
            BOOL(1)
        }
    }
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut Vec<HWND> as isize));
    }
    found
        .into_iter()
        .filter_map(|hwnd| describe(hwnd).ok())
        .filter(|w| !w.title.trim().is_empty() && !w.app.to_lowercase().starts_with("wayfinder"))
        .take(max)
        .collect()
}

/// A window that shows on screen, whatever it is.
#[derive(Debug, Clone)]
pub struct Shown {
    pub window: ForegroundWindow,
    /// Nothing behind it shows through, as far as Windows tells: a layered window may be
    /// transparent, and so may a small one that Windows keeps no picture of.
    pub covers: bool,
    /// Clicks and looks go through it: an overlay, like Wayfinder's own.
    pub see_through: bool,
}

/// Every top-level window that shows on screen, front first: besides those of `open_windows`,
/// dialogs, tool windows, menus and windows without a title, which a picture of the screen shows
/// just the same.
pub fn shown_windows() -> Vec<Shown> {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let found = &mut *(data.0 as *mut Vec<HWND>);
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() && !is_cloaked(hwnd) {
                found.push(hwnd);
            }
            BOOL(1)
        }
    }
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut Vec<HWND> as isize));
    }
    found
        .into_iter()
        .filter_map(|hwnd| {
            let window = describe(hwnd).ok().filter(|w| !w.rect.is_empty())?;
            let style = WINDOW_EX_STYLE(unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32);
            Some(Shown {
                window,
                covers: covers(style, unsafe { is_switchable(hwnd) }),
                see_through: style.contains(WS_EX_TRANSPARENT),
            })
        })
        .collect()
}

/// Whether a window with this extended style hides what is behind it. One that Windows keeps no
/// picture of (`WS_EX_NOREDIRECTIONBITMAP`) draws itself, all of it or not: an app's window does,
/// a helper window may be there and show nothing.
fn covers(style: WINDOW_EX_STYLE, switchable: bool) -> bool {
    !style.contains(WS_EX_LAYERED)
        && !style.contains(WS_EX_TRANSPARENT)
        && (switchable || !style.contains(WS_EX_NOREDIRECTIONBITMAP))
}

/// The windows that own a window of this PC, the nearest first: a dialog's title says little of
/// whose it is, and its owner's title and process tell.
pub fn owners(window: &ForegroundWindow) -> Vec<ForegroundWindow> {
    /// Longer than any chain of dialogs.
    const MOST: usize = 8;
    let mut found = Vec::new();
    if window.vm.is_some() {
        return found; // its handle is the VM's
    }
    let mut hwnd = HWND(window.hwnd as *mut _);
    while found.len() < MOST
        && let Ok(owner) = unsafe { GetWindow(hwnd, GW_OWNER) }
        && !owner.is_invalid()
    {
        hwnd = owner;
        if let Ok(owner) = describe(owner) {
            found.push(owner);
        } else {
            break;
        }
    }
    found
}

/// Shell windows that are always "open" but are not something to switch to.
const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

unsafe fn is_switchable(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return false;
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        if is_cloaked(hwnd) {
            return false;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class);
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        !SHELL_CLASSES.contains(&class.as_str())
    }
}

/// A cloaked window is drawn by no one: a Store app suspended in the background, a window on
/// another virtual desktop.
unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

/// A top-level window of this PC by its handle.
pub fn window(hwnd: isize) -> Result<ForegroundWindow> {
    if !is_window(hwnd) {
        anyhow::bail!("the window is gone");
    }
    describe(HWND(hwnd as *mut _))
}

fn describe(hwnd: HWND) -> Result<ForegroundWindow> {
    unsafe {
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        let title = String::from_utf16_lossy(&buf[..len.max(0) as usize]);

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = process_name(pid).unwrap_or_default();
        let app = if process.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
            hosted_app(hwnd, pid).unwrap_or_else(|| process.clone())
        } else {
            process.clone()
        };

        let mut rect = RECT::default();
        // The extended frame bounds exclude the invisible resize border and shadow.
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(hwnd, &mut rect)?;
        }
        Ok(ForegroundWindow {
            hwnd: hwnd.0 as isize,
            title,
            process,
            app,
            rect: rect.into(),
            vm: None,
        })
    }
}

/// Whether a window still exists.
pub fn is_window(hwnd: isize) -> bool {
    unsafe { IsWindow(Some(HWND(hwnd as *mut _))).as_bool() }
}

/// Where a window is now, without its invisible resize border.
pub fn window_rect(hwnd: isize) -> Option<Rect> {
    let hwnd = HWND(hwnd as *mut _);
    let mut rect = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(hwnd, &mut rect).ok()?;
        }
    }
    Some(rect.into())
}

/// The process of a Store app inside an `ApplicationFrameHost` window: the first child window
/// that belongs to another process.
fn hosted_app(frame: HWND, frame_pid: u32) -> Option<String> {
    struct Search {
        frame_pid: u32,
        found: u32,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != 0 && pid != search.frame_pid {
            search.found = pid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut search = Search {
        frame_pid,
        found: 0,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(frame),
            Some(each),
            LPARAM(&mut search as *mut Search as isize),
        );
    }
    (search.found != 0)
        .then(|| process_name(search.found).ok())
        .flatten()
}

pub(crate) fn process_name(pid: u32) -> Result<String> {
    let path = process_path(pid)?;
    Ok(path.rsplit('\\').next().unwrap_or(&path).to_string())
}

/// The program a process runs, with its folder.
pub(crate) fn process_path(pid: u32) -> Result<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        result?;
        Ok(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

/// The command line of a process, when Windows lets it be read.
pub(crate) fn command_line(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        // A UNICODE_STRING, then the text it points at.
        let mut buf = vec![0usize; 8192];
        let mut size = 0u32;
        let status = NtQueryInformationProcess(
            handle,
            ProcessCommandLineInformation,
            buf.as_mut_ptr() as *mut _,
            size_of_val(buf.as_slice()) as u32,
            &mut size,
        );
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if status.is_err() {
            return None;
        }
        let line = &*(buf.as_ptr() as *const UNICODE_STRING);
        if line.Buffer.is_null() {
            return None;
        }
        let text = std::slice::from_raw_parts(line.Buffer.0, line.Length as usize / 2);
        Some(String::from_utf16_lossy(text))
    }
}

/// The process a window belongs to.
pub(crate) fn process_id(hwnd: isize) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid
}

/// How long an app may take to give a control of its window, and then to answer about it, when
/// Wayfinder reads it (Windows waits 2 and 20 seconds). A window that takes longer is read
/// control by control.
const READ_LIMIT: Duration = Duration::from_secs(5);
/// The same when Wayfinder uses a control: nothing else is tried if it cannot be found.
pub(crate) const USE_LIMIT: Duration = Duration::from_secs(10);
const CONNECTION_LIMIT_MS: u32 = 2000;

/// A UI Automation client that stops waiting for an app after `limit`, so a window that does not
/// answer does not keep the request, and the user, waiting.
pub(crate) fn automation(limit: Duration) -> Result<IUIAutomation> {
    unsafe {
        // Returns S_FALSE when this thread already joined the multithreaded apartment: both are fine.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .context("creating the UI Automation client")?;
        let _ = automation.SetConnectionTimeout(CONNECTION_LIMIT_MS);
        let _ = automation.SetTransactionTimeout(limit.as_millis() as u32);
        Ok(automation.cast()?)
    }
}

/// Fails for a window that stopped answering Windows itself (the one that gets "not responding"
/// in its title): each question about it would wait until its limit.
pub(crate) fn check_responding(hwnd: isize) -> Result<()> {
    if unsafe { IsHungAppWindow(HWND(hwnd as *mut _)) }.as_bool() {
        anyhow::bail!("the window is not responding");
    }
    Ok(())
}

/// Reads the accessibility tree of a window. Call it from a thread that is not running a window
/// message loop of Wayfinder's own (UI Automation may call back into the window's thread).
pub fn snapshot(mut window: ForegroundWindow, max_elements: usize) -> Result<UiSnapshot> {
    let started = Instant::now();
    check_responding(window.hwnd)?;
    let raw = unsafe { read_tree(HWND(window.hwnd as *mut _)) }?;
    let total = raw.len();
    let texts: Vec<RawElement> = raw
        .iter()
        .filter(|e| e.unread || !e.value.trim().is_empty())
        .cloned()
        .collect();
    let elements = select_elements(raw, &window.rect, &window.title, max_elements);
    // The title once the controls were read: a browser may have gone to another page meanwhile.
    if let Ok(now) = describe(HWND(window.hwnd as *mut _)) {
        window.title = now.title;
    }
    // Each text back to its element as listed (same kind and place; the name may be shortened).
    let (mut values, mut unread) = (Vec::new(), Vec::new());
    for text in texts {
        let Some(e) = elements.iter().find(|e| {
            e.rect == text.rect
                && e.kind == kind_name(text.control_type)
                && e.whole_name() == text.name
        }) else {
            continue;
        };
        if text.unread {
            unread.push(e.id);
        }
        if !text.value.trim().is_empty() {
            values.push((e.id, text.value));
        }
    }
    Ok(UiSnapshot {
        window,
        elements,
        values,
        unread,
        total,
        took_ms: started.elapsed().as_millis(),
    })
}

unsafe fn read_tree(hwnd: HWND) -> Result<Vec<RawElement>> {
    unsafe {
        let automation = automation(READ_LIMIT)?;
        let request = automation.CreateCacheRequest()?;
        for property in [
            UIA_NamePropertyId,
            UIA_ControlTypePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsEnabledPropertyId,
            UIA_ValueValuePropertyId,
            UIA_IsValuePatternAvailablePropertyId,
            UIA_IsPasswordPropertyId,
        ] {
            request.AddProperty(property)?;
        }
        request.SetTreeScope(TreeScope_Subtree)?;
        request.SetTreeFilter(&automation.ControlViewCondition()?)?;
        // A window that failed a moment ago most likely fails again, after seconds of trying: it is
        // read control by control from the start.
        let window = hwnd.0 as isize;
        if live_only().contains(window, Instant::now()) {
            return read_tree_live(&automation, hwnd);
        }
        let root = match automation.ElementFromHandleBuildCache(hwnd, &request) {
            Ok(root) => {
                live_only().forget(window);
                root
            }
            // Some apps (web views among them) send a tree UI Automation cannot read in one go
            // ("Malformed Cacheresponse"): it is read control by control instead.
            Err(e) => {
                check_responding(window)?;
                let wait = live_only().add(window, Instant::now());
                log::info!(
                    "the tree could not be read in one go ({e}); reading it control by control \
                     for {} s",
                    wait.as_secs()
                );
                return read_tree_live(&automation, hwnd);
            }
        };

        let mut out = Vec::new();
        walk(&root, 0, &mut out)?;
        Ok(out)
    }
}

/// The windows whose tree could not be read in one go.
static LIVE_ONLY: Mutex<LiveOnly> = Mutex::new(LiveOnly(Vec::new()));

fn live_only() -> std::sync::MutexGuard<'static, LiveOnly> {
    LIVE_ONLY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Windows read control by control for a while, newest last. One error may be a passing one (the
/// app was starting, or busy), so the fast way is tried again: after `RETRY_FIRST`, and after
/// twice as long each time it fails, up to `RETRY_LONGEST`, since each try costs seconds.
struct LiveOnly(Vec<Failed>);

struct Failed {
    window: isize,
    at: Instant,
    /// How long until the fast way is tried again.
    wait: Duration,
}

const LIVE_ONLY_MAX: usize = 32;
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_LONGEST: Duration = Duration::from_secs(600);

impl LiveOnly {
    /// Whether a window is to be read control by control now.
    fn contains(&self, window: isize, now: Instant) -> bool {
        self.0
            .iter()
            .any(|f| f.window == window && now.duration_since(f.at) < f.wait)
    }

    /// The fast way failed: returns how long it is not tried again.
    fn add(&mut self, window: isize, now: Instant) -> Duration {
        let before = self.0.iter().position(|f| f.window == window);
        let wait = match before.map(|i| self.0.remove(i)) {
            Some(failed) => (failed.wait * 2).min(RETRY_LONGEST),
            None => RETRY_FIRST,
        };
        if self.0.len() >= LIVE_ONLY_MAX {
            self.0.remove(0);
        }
        self.0.push(Failed {
            window,
            at: now,
            wait,
        });
        wait
    }

    /// The fast way worked.
    fn forget(&mut self, window: isize) {
        self.0.retain(|f| f.window != window);
    }
}

/// What was read of a text field: its text, and whether it holds more than that (`RawElement`).
type FieldText = (String, bool);

/// The text a field gave, cut to `VALUE_CHARS`; `None` when it does not give any. A web view's
/// document holds its address, which says nothing of what is in the page.
fn field_text(control_type: i32, text: Option<String>) -> FieldText {
    let Some(text) = text else {
        return (String::new(), true);
    };
    let address = control_type == 50030
        && (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(char::is_whitespace);
    if address {
        return (String::new(), true);
    }
    match text.char_indices().nth(VALUE_CHARS) {
        Some((end, _)) => (text[..end].to_string(), true),
        None => (text, false),
    }
}

/// The text of a string property, or `None` for a value of another type.
fn string_of(value: &VARIANT) -> Option<String> {
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_BSTR).then(|| String::from_utf16_lossy(&inner.Anonymous.bstrVal))
    }
}

/// Whether a control is one whose text is read: a text box or a document
/// (UIA_EditControlTypeId and UIA_DocumentControlTypeId).
fn holds_text(control_type: i32) -> bool {
    matches!(control_type, 50004 | 50030)
}

/// The text a text box or a document holds, never a password's.
unsafe fn cached_text(element: &IUIAutomationElement, control_type: i32) -> FieldText {
    if !holds_text(control_type) {
        return FieldText::default();
    }
    unsafe {
        if element.CachedIsPassword().is_ok_and(|p| p.as_bool()) {
            return FieldText::default();
        }
        // Asked for the text of a control that does not give it, Windows answers "": that is not
        // an empty field.
        let gives_it = element
            .GetCachedPropertyValue(UIA_IsValuePatternAvailablePropertyId)
            .is_ok_and(|v| is_true(&v));
        let text = gives_it
            .then(|| {
                element
                    .GetCachedPropertyValue(UIA_ValueValuePropertyId)
                    .ok()
            })
            .flatten();
        field_text(control_type, text.as_ref().and_then(string_of))
    }
}

fn is_true(value: &VARIANT) -> bool {
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        inner.vt == VT_BOOL && inner.Anonymous.boolVal.as_bool()
    }
}

/// How many controls, and how long, a tree read control by control may take.
const LIVE_LIMIT: usize = 1500;
const LIVE_TIME: Duration = Duration::from_millis(2500);

/// Reads the tree without a cache, one control at a time: slower, for windows whose tree cannot
/// be read in one go.
///
/// Such a tree can hold itself: a web view's page lists the page again inside it, dozens of
/// times (33,000 controls for 400 real ones). A control already read (the same runtime id) is
/// skipped with all it holds, so the real tree is read whole, and quickly.
unsafe fn read_tree_live(automation: &IUIAutomation, hwnd: HWND) -> Result<Vec<RawElement>> {
    unsafe {
        let root = automation
            .ElementFromHandle(hwnd)
            .context("reading the window's accessibility tree")?;
        let walker = automation.ControlViewWalker()?;
        let started = Instant::now();
        let mut walk = LiveWalk {
            walker,
            started,
            seen: HashSet::new(),
            repeats: 0,
            out: Vec::new(),
        };
        walk.visit(&root, 0);
        let cut = walk.out.len() >= LIVE_LIMIT || started.elapsed() >= LIVE_TIME;
        log::info!(
            "read {} controls one by one in {} ms{}{}",
            walk.out.len(),
            started.elapsed().as_millis(),
            if walk.repeats > 0 {
                format!(" ({} repeated parts of the tree skipped)", walk.repeats)
            } else {
                String::new()
            },
            if cut { " (cut short)" } else { "" }
        );
        Ok(walk.out)
    }
}

/// A tree read control by control.
struct LiveWalk {
    walker: IUIAutomationTreeWalker,
    started: Instant,
    /// The runtime ids read so far.
    seen: HashSet<Vec<i32>>,
    repeats: usize,
    out: Vec<RawElement>,
}

impl LiveWalk {
    fn full(&self) -> bool {
        self.out.len() >= LIVE_LIMIT || self.started.elapsed() >= LIVE_TIME
    }

    unsafe fn visit(&mut self, element: &IUIAutomationElement, depth: usize) {
        unsafe {
            if let Some(id) = runtime_id(element)
                && !self.seen.insert(id)
            {
                self.repeats += 1;
                return;
            }
            let control_type = element.CurrentControlType().map(|t| t.0).unwrap_or(0);
            let (value, unread) = current_text(element, control_type);
            self.out.push(RawElement {
                name: element
                    .CurrentName()
                    .map(|b| String::from_utf16_lossy(&b))
                    .unwrap_or_default(),
                value,
                unread,
                control_type,
                rect: element
                    .CurrentBoundingRectangle()
                    .map(Rect::from)
                    .unwrap_or_default(),
                offscreen: element
                    .CurrentIsOffscreen()
                    .map(|b| b.as_bool())
                    .unwrap_or(false),
            });
            if depth > 60 || self.full() {
                return;
            }
            let mut child = self.walker.GetFirstChildElement(element).ok();
            while let Some(c) = child {
                self.visit(&c, depth + 1);
                if self.full() {
                    return;
                }
                child = self.walker.GetNextSiblingElement(&c).ok();
            }
        }
    }
}

/// The element's runtime id: the same control has the same one wherever it is reached from.
unsafe fn runtime_id(element: &IUIAutomationElement) -> Option<Vec<i32>> {
    unsafe {
        let array = element.GetRuntimeId().ok()?;
        if array.is_null() {
            return None;
        }
        let a = &*array;
        let id = (a.cDims == 1 && !a.pvData.is_null()).then(|| {
            std::slice::from_raw_parts(a.pvData as *const i32, a.rgsabound[0].cElements as usize)
                .to_vec()
        });
        let _ = SafeArrayDestroy(array);
        id.filter(|id| !id.is_empty())
    }
}

/// `cached_text`, read live.
unsafe fn current_text(element: &IUIAutomationElement, control_type: i32) -> FieldText {
    if !holds_text(control_type) {
        return FieldText::default();
    }
    unsafe {
        if element.CurrentIsPassword().is_ok_and(|p| p.as_bool()) {
            return FieldText::default();
        }
        let gives_it = element
            .GetCurrentPropertyValue(UIA_IsValuePatternAvailablePropertyId)
            .is_ok_and(|v| is_true(&v));
        let text = gives_it
            .then(|| {
                element
                    .GetCurrentPropertyValue(UIA_ValueValuePropertyId)
                    .ok()
            })
            .flatten();
        field_text(control_type, text.as_ref().and_then(string_of))
    }
}

/// The most of a text box's or document's text that is read.
const VALUE_CHARS: usize = 20_000;

unsafe fn walk(
    element: &IUIAutomationElement,
    depth: usize,
    out: &mut Vec<RawElement>,
) -> Result<()> {
    unsafe {
        let control_type = element.CachedControlType().map(|t| t.0).unwrap_or(0);
        let (value, unread) = cached_text(element, control_type);
        out.push(RawElement {
            name: element
                .CachedName()
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default(),
            value,
            unread,
            control_type,
            rect: element
                .CachedBoundingRectangle()
                .map(Rect::from)
                .unwrap_or_default(),
            offscreen: element
                .CachedIsOffscreen()
                .map(|b| b.as_bool())
                .unwrap_or(false),
        });
        // Deep trees are rare and almost never useful; this also guards against cycles.
        if depth > 60 {
            return Ok(());
        }
        let Ok(children) = element.GetCachedChildren() else {
            return Ok(());
        };
        for i in 0..children.Length().unwrap_or(0) {
            if let Ok(child) = children.GetElement(i) {
                walk(&child, depth + 1, out)?;
            }
        }
        Ok(())
    }
}

/// Whether the keyboard focus is in a text box or a document (where Delete deletes text).
pub fn focus_is_text() -> bool {
    // UIA_EditControlTypeId and UIA_DocumentControlTypeId.
    const EDIT: i32 = 50004;
    const DOCUMENT: i32 = 50030;
    unsafe {
        let Ok(automation) = automation(READ_LIMIT) else {
            return false;
        };
        automation
            .GetFocusedElement()
            .and_then(|e| e.CurrentControlType())
            .is_ok_and(|t| t.0 == EDIT || t.0 == DOCUMENT)
    }
}

/// Whether what is typed now goes into a text: a box or a document that can be written in. A web
/// page is a document too, one that takes letters for shortcuts.
pub fn focus_takes_text() -> bool {
    // UIA_ComboBoxControlTypeId, UIA_EditControlTypeId and UIA_DocumentControlTypeId.
    const KINDS: [i32; 3] = [50003, 50004, 50030];
    unsafe {
        let Ok(focused) =
            automation(READ_LIMIT).and_then(|a| a.GetFocusedElement().map_err(anyhow::Error::from))
        else {
            return false;
        };
        let known = focused
            .CurrentControlType()
            .is_ok_and(|t| KINDS.contains(&t.0));
        let read_only = focused
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|v| v.CurrentIsReadOnly())
            .is_ok_and(|r| r.as_bool());
        known && !read_only
    }
}

/// Whether what is typed now goes into a password field; `None` when Windows does not say which
/// control has the keyboard focus, or what it is.
pub fn focus_is_password() -> Option<bool> {
    unsafe {
        let element = automation(READ_LIMIT).ok()?.GetFocusedElement().ok()?;
        element.CurrentIsPassword().ok().map(|p| p.as_bool())
    }
}

/// The control that has the keyboard focus, as a list element (numbered 0): its kind and its
/// name, or what Windows calls its kind when it has no name ("search box" in some apps).
pub fn focused_element() -> Option<UiElement> {
    unsafe {
        let element = automation(READ_LIMIT).ok()?.GetFocusedElement().ok()?;
        let kind = kind_name(element.CurrentControlType().ok()?.0);
        let mut name = element
            .CurrentName()
            .map(|b| String::from_utf16_lossy(&b))
            .unwrap_or_default();
        if name.trim().is_empty() {
            name = element
                .CurrentLocalizedControlType()
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default();
        }
        let rect = element
            .CurrentBoundingRectangle()
            .map(|r| Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
            .unwrap_or_default();
        Some(UiElement {
            id: 0,
            name,
            full_name: None,
            kind,
            rect,
        })
    }
}

/// The text selected in the control that has the keyboard focus, or in the page or document
/// around it: at most `max` characters, and whether there was more. `None` when nothing is, when
/// the control does not say, or in a password field.
pub fn selected_text(max: usize) -> Option<(String, bool)> {
    unsafe {
        let automation = automation(READ_LIMIT).ok()?;
        let mut element = automation.GetFocusedElement().ok()?;
        if element.CurrentIsPassword().is_ok_and(|p| p.as_bool()) {
            return None;
        }
        let around = automation.ControlViewWalker().ok()?;
        for _ in 0..SELECTION_DEPTH {
            if let Some(found) = selection_of(&element, max) {
                return Some(found);
            }
            element = around.GetParentElement(&element).ok()?;
        }
        None
    }
}

/// How many controls around the focused one may be the one that knows of the selection.
const SELECTION_DEPTH: usize = 12;

fn selection_of(element: &IUIAutomationElement, max: usize) -> Option<(String, bool)> {
    unsafe {
        let text: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let ranges = text.GetSelection().ok()?;
        let mut parts = Vec::new();
        for i in 0..ranges.Length().ok()? {
            let part = ranges.GetElement(i).and_then(|r| r.GetText(max as i32 + 1));
            parts.push(String::from_utf16_lossy(&part.ok()?));
        }
        let whole = parts.join("\n").replace("\r\n", "\n").replace('\r', "\n");
        let more = whole.chars().count() > max;
        let cut: String = whole.chars().take(max).collect();
        let cut = cut.trim().to_string();
        (!cut.is_empty()).then_some((cut, more))
    }
}

/// The element under a screen point, and the top-level window it belongs to (as a raw handle).
pub fn element_at(x: i32, y: i32) -> Result<(RawElement, isize)> {
    unsafe {
        let point = POINT { x, y };
        let element = automation(READ_LIMIT)?
            .ElementFromPoint(point)
            .context("reading the element under the pointer")?;
        let raw = RawElement {
            value: String::new(),
            unread: false,
            name: element
                .CurrentName()
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default(),
            control_type: element.CurrentControlType().map(|t| t.0).unwrap_or(0),
            rect: element
                .CurrentBoundingRectangle()
                .map(Rect::from)
                .unwrap_or_default(),
            offscreen: false,
        };
        let root = GetAncestor(WindowFromPoint(point), GA_ROOT);
        Ok((raw, root.0 as isize))
    }
}

/// Whether an element of this type is something a user acts on (a button, a tab, a field…).
pub fn is_control(control_type: i32) -> bool {
    is_interactive(control_type)
}

/// UI Automation control type ids (UIA_*ControlTypeId) and the short names shown to the model.
/// The control type id of a kind name; the reverse of `kind_name`.
pub fn control_type_id(kind: &str) -> i32 {
    (50000..=50040)
        .find(|id| kind_name(*id) == kind)
        .unwrap_or(0)
}

pub fn kind_name(control_type: i32) -> &'static str {
    match control_type {
        50000 => "button",
        50001 => "calendar",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "edit",
        50005 => "link",
        50006 => "image",
        50007 => "listitem",
        50008 => "list",
        50009 => "menu",
        50010 => "menubar",
        50011 => "menuitem",
        50012 => "progressbar",
        50013 => "radio",
        50014 => "scrollbar",
        50015 => "slider",
        50016 => "spinner",
        50017 => "statusbar",
        50018 => "tablist",
        50019 => "tab",
        50020 => "text",
        50021 => "toolbar",
        50022 => "tooltip",
        50023 => "tree",
        50024 => "treeitem",
        50025 => "custom",
        50026 => "group",
        50027 => "thumb",
        50028 => "grid",
        50029 => "row",
        50030 => "document",
        50031 => "splitbutton",
        50032 => "window",
        50033 => "pane",
        50034 => "header",
        50035 => "headeritem",
        50036 => "table",
        50037 => "titlebar",
        50038 => "separator",
        50039 => "zoom",
        50040 => "appbar",
        _ => "other",
    }
}

/// Elements a user can act on: the model always sees these first.
fn is_interactive(control_type: i32) -> bool {
    matches!(
        control_type,
        50000
            | 50002
            | 50003
            | 50004
            | 50005
            | 50007
            | 50011
            | 50013
            | 50015
            | 50016
            | 50019
            | 50024
            | 50031
            | 50035
    )
}

/// Keeps the elements worth showing to the model: visible, inside the window, and either
/// interactive or named. Interactive ones come first when the list must be cut; the order of the
/// tree (roughly top to bottom) is kept.
/// `room` of `items`: half from the start, half from the end.
fn both_ends(items: &[usize], room: usize) -> impl Iterator<Item = usize> + '_ {
    let room = room.min(items.len());
    let tail = room / 2;
    let head = room - tail;
    items[..head]
        .iter()
        .chain(&items[items.len() - tail..])
        .copied()
}

pub fn select_elements(
    raw: Vec<RawElement>,
    window: &Rect,
    title: &str,
    max: usize,
) -> Vec<UiElement> {
    let mut seen = std::collections::HashSet::new();
    let title = title.trim().to_lowercase();
    let visible: Vec<RawElement> = raw
        .into_iter()
        .filter(|e| !e.offscreen && !e.rect.is_empty() && e.rect.intersects(window))
        .filter(|e| is_interactive(e.control_type) || !e.name.trim().is_empty())
        // The title bar's text repeats the window title, which the prompt already gives; as an
        // element it only distracts a small model (measured: it was picked instead of a menu).
        .filter(|e| is_interactive(e.control_type) || e.name.trim().to_lowercase() != title)
        // Containers whose only content is their name add nothing.
        .filter(|e| !matches!(e.control_type, 50026 | 50032 | 50033 | 50037))
        .filter(|e| seen.insert((e.name.clone(), e.control_type, e.rect.left, e.rect.top)))
        .collect();

    // Controls come first, then text. When there are too many, both ends of the window are kept:
    // its top (menus, headings) and its bottom (the newest messages of a chat, its text box and
    // Send button), and the middle is left out.
    let keep: Vec<bool> = if visible.len() <= max {
        vec![true; visible.len()]
    } else {
        let (interactive, text): (Vec<usize>, Vec<usize>) =
            (0..visible.len()).partition(|&i| is_interactive(visible[i].control_type));
        let room_for_interactive = max.min(interactive.len());
        let room_for_text = max - room_for_interactive;
        let mut keep = vec![false; visible.len()];
        for i in
            both_ends(&interactive, room_for_interactive).chain(both_ends(&text, room_for_text))
        {
            keep[i] = true;
        }
        keep
    };

    visible
        .into_iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .enumerate()
        .map(|(i, (e, _))| {
            let name = shorten(&e.name, NAME_CHARS);
            UiElement {
                id: i + 1,
                full_name: (name != e.name).then_some(e.name),
                name,
                kind: kind_name(e.control_type),
                rect: e.rect,
            }
        })
        .collect()
}

/// The most of a control's name that goes in a list.
const NAME_CHARS: usize = 80;

/// A text on one line, with "…" when it is cut.
fn shorten(text: &str, max_chars: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let mut cut: String = flat.chars().take(max_chars - 1).collect();
        cut.push('…');
        cut
    }
}

impl UiSnapshot {
    /// One line per element for the model. Positions are the element's center in thousandths of
    /// the window (0–1000 on each axis), which tells the model where things are without pixels.
    pub fn to_prompt(&self) -> String {
        let w = &self.window.rect;
        let mut out = String::new();
        for e in &self.elements {
            let (cx, cy) = e.rect.center();
            let x = ((cx - w.left) as i64 * 1000 / w.width().max(1) as i64).clamp(0, 1000);
            let y = ((cy - w.top) as i64 * 1000 / w.height().max(1) as i64).clamp(0, 1000);
            if e.name.is_empty() {
                out.push_str(&format!("[{}] {} at ({x},{y})\n", e.id, e.kind));
            } else {
                out.push_str(&format!(
                    "[{}] {} \"{}\" at ({x},{y})\n",
                    e.id, e.kind, e.name
                ));
            }
        }
        out
    }

    pub fn element(&self, id: usize) -> Option<&UiElement> {
        self.elements.iter().find(|e| e.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str, control_type: i32, rect: (i32, i32, i32, i32)) -> RawElement {
        RawElement {
            value: String::new(),
            unread: false,
            name: name.into(),
            control_type,
            rect: Rect {
                left: rect.0,
                top: rect.1,
                right: rect.2,
                bottom: rect.3,
            },
            offscreen: false,
        }
    }

    #[test]
    fn a_window_that_failed_once_is_read_the_fast_way_again_later() {
        let mut slow = LiveOnly(Vec::new());
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        assert!(!slow.contains(7, start));
        assert_eq!(slow.add(7, start), RETRY_FIRST);
        assert!(slow.contains(7, after(29)));
        assert!(!slow.contains(8, after(29)), "another window");
        assert!(!slow.contains(7, after(30)), "tried again");
        // It fails again: longer, and never longer than the limit.
        assert_eq!(slow.add(7, after(30)), RETRY_FIRST * 2);
        assert!(slow.contains(7, after(80)));
        assert!(!slow.contains(7, after(90)));
        for _ in 0..10 {
            assert!(slow.add(7, after(90)) <= RETRY_LONGEST);
        }
        assert_eq!(slow.add(7, after(90)), RETRY_LONGEST);
        // It works: nothing is left of it.
        slow.forget(7);
        assert!(!slow.contains(7, after(90)));
        assert_eq!(slow.add(7, after(90)), RETRY_FIRST);
    }

    #[test]
    fn only_the_last_windows_that_failed_are_kept() {
        let mut slow = LiveOnly(Vec::new());
        let now = Instant::now();
        for window in 0..100 {
            slow.add(window, now);
        }
        assert_eq!(slow.0.len(), LIVE_ONLY_MAX);
        assert!(slow.contains(99, now) && !slow.contains(0, now));
    }

    #[test]
    fn a_client_stops_waiting_for_an_app_after_the_limit() {
        let automation = automation(READ_LIMIT).unwrap();
        let limits: IUIAutomation2 = automation.cast().unwrap();
        let limit = unsafe { limits.TransactionTimeout() }.unwrap();
        assert_eq!(u128::from(limit), READ_LIMIT.as_millis());
        let limit = unsafe { limits.ConnectionTimeout() }.unwrap();
        assert_eq!(limit, CONNECTION_LIMIT_MS);
    }

    #[test]
    fn a_processs_command_line_can_be_read() {
        // This test's own process.
        let line = command_line(std::process::id()).unwrap();
        assert!(line.to_lowercase().contains("wayfinder"), "{line}");
        assert_eq!(command_line(0), None);
    }

    #[test]
    fn only_a_solid_window_covers_what_is_behind_it() {
        assert!(covers(WINDOW_EX_STYLE(0), true));
        assert!(covers(WS_EX_TOOLWINDOW, false));
        assert!(!covers(WS_EX_LAYERED, true));
        assert!(!covers(WS_EX_LAYERED | WS_EX_TRANSPARENT, false));
        // Drawn by the app itself: its main window is there, a helper window may show nothing.
        assert!(covers(WS_EX_NOREDIRECTIONBITMAP, true));
        assert!(!covers(WS_EX_NOREDIRECTIONBITMAP, false));
    }

    const WINDOW: Rect = Rect {
        left: 0,
        top: 0,
        right: 1000,
        bottom: 800,
    };

    #[test]
    fn hidden_empty_and_outside_elements_are_dropped() {
        let mut hidden = raw("Hidden", 50000, (10, 10, 50, 30));
        hidden.offscreen = true;
        let elements = select_elements(
            vec![
                raw("Save", 50000, (10, 10, 60, 30)),
                hidden,
                raw("Zero", 50000, (10, 10, 10, 30)),
                raw("Far away", 50000, (2000, 10, 2050, 30)),
                raw("", 50020, (10, 40, 60, 60)),
                raw("Main window", 50032, (0, 0, 1000, 800)),
            ],
            &WINDOW,
            "Notes",
            100,
        );
        let names: Vec<&str> = elements.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Save"]);
        assert_eq!(elements[0].id, 1);
    }

    #[test]
    fn unnamed_buttons_stay_because_they_are_interactive() {
        let elements =
            select_elements(vec![raw("", 50000, (10, 10, 40, 40))], &WINDOW, "Notes", 10);
        assert_eq!(elements.len(), 1);
        assert_eq!(elements[0].kind, "button");
    }

    #[test]
    fn interactive_elements_win_when_the_list_is_cut() {
        let mut input = Vec::new();
        for i in 0..5 {
            input.push(raw(
                &format!("Paragraph {i}"),
                50020,
                (0, i * 20, 500, i * 20 + 15),
            ));
        }
        input.push(raw("Settings", 50000, (900, 10, 940, 40)));
        let elements = select_elements(input, &WINDOW, "Notes", 3);
        assert_eq!(elements.len(), 3);
        assert!(elements.iter().any(|e| e.name == "Settings"));
        // Tree order is kept: the two paragraphs that fit come before the button.
        assert_eq!(elements.last().unwrap().name, "Settings");
        assert_eq!(elements.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn a_long_chat_keeps_its_newest_messages_and_its_text_box() {
        let mut input = vec![raw("Search", 50004, (0, 0, 300, 20))];
        for i in 0..40 {
            input.push(raw(
                &format!("Message {i}"),
                50020,
                (0, 30 + i * 10, 500, 38 + i * 10),
            ));
        }
        input.push(raw("Type a message", 50004, (0, 460, 450, 480)));
        input.push(raw("Send", 50000, (460, 460, 490, 480)));
        let names: Vec<String> = select_elements(input, &WINDOW, "Chat", 9)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            [
                "Search",
                "Message 0",
                "Message 1",
                "Message 2",
                "Message 37",
                "Message 38",
                "Message 39",
                "Type a message",
                "Send"
            ]
        );
    }

    #[test]
    fn web_addresses_are_not_texts() {
        let read = |control_type, text: &str| field_text(control_type, Some(text.into()));
        // The page behind the address was not read.
        assert_eq!(
            read(50030, "https://example.com/?a=1"),
            (String::new(), true)
        );
        assert_eq!(
            read(50004, "https://example.com"),
            ("https://example.com".to_string(), false)
        );
        assert_eq!(
            read(50030, "Hello there"),
            ("Hello there".to_string(), false)
        );
    }

    #[test]
    fn a_text_not_read_whole_is_marked() {
        // An empty field is known to be empty; one that gives no text is not known at all.
        assert_eq!(field_text(50004, Some(String::new())), Default::default());
        assert_eq!(field_text(50030, None), (String::new(), true));
        let (text, unread) = field_text(50030, Some("ñ".repeat(VALUE_CHARS + 1)));
        assert_eq!((text.chars().count(), unread), (VALUE_CHARS, true));
        let (text, unread) = field_text(50030, Some("ñ".repeat(VALUE_CHARS)));
        assert_eq!((text.chars().count(), unread), (VALUE_CHARS, false));
    }

    #[test]
    fn duplicates_are_listed_once() {
        let elements = select_elements(
            vec![
                raw("OK", 50000, (10, 10, 60, 30)),
                raw("OK", 50000, (10, 10, 60, 30)),
            ],
            &WINDOW,
            "Notes",
            10,
        );
        assert_eq!(elements.len(), 1);
    }

    #[test]
    fn title_bar_text_that_repeats_the_title_is_dropped() {
        let elements = select_elements(
            vec![
                raw("Calculator", 50020, (10, 0, 90, 20)),
                raw("Calculator", 50000, (100, 0, 190, 20)),
                raw("Display is 0", 50020, (10, 40, 300, 80)),
            ],
            &WINDOW,
            "Calculator",
            10,
        );
        let kinds: Vec<&str> = elements.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["button", "text"]);
    }

    #[test]
    fn long_names_are_flattened_and_cut() {
        assert_eq!(shorten("a\n  b\tc", 80), "a b c");
        let long = "x".repeat(100);
        assert_eq!(shorten(&long, 10).chars().count(), 10);
        assert!(shorten(&long, 10).ends_with('…'));
    }

    #[test]
    fn a_control_keeps_the_whole_name_it_is_found_by() {
        let long = format!(
            "Move the selected items {}and delete them",
            "again ".repeat(15)
        );
        let elements = select_elements(
            vec![
                raw("Save", 50000, (0, 0, 80, 20)),
                raw(&long, 50000, (0, 30, 80, 50)),
                raw(" Two\nlines ", 50000, (0, 60, 80, 80)),
            ],
            &WINDOW,
            "",
            10,
        );
        // Shown short, and as it is for Windows, which looks controls up by their exact name.
        assert_eq!(elements[0].full_name, None);
        assert_eq!(elements[0].whole_name(), "Save");
        assert_eq!(elements[1].name.chars().count(), NAME_CHARS);
        assert!(elements[1].name.ends_with('…'));
        assert_eq!(elements[1].whole_name(), long);
        assert_eq!(elements[2].name, "Two lines");
        assert_eq!(elements[2].whole_name(), " Two\nlines ");
    }

    #[test]
    fn the_prompt_uses_thousandths_of_the_window() {
        let snapshot = UiSnapshot {
            values: Vec::new(),
            unread: Vec::new(),
            window: ForegroundWindow {
                hwnd: 0,
                title: "App".into(),
                process: "app.exe".into(),
                app: "app.exe".into(),
                rect: Rect {
                    left: 100,
                    top: 100,
                    right: 1100,
                    bottom: 600,
                },
                vm: None,
            },
            elements: vec![UiElement {
                id: 1,
                name: "Settings".into(),
                full_name: None,
                kind: "button",
                rect: Rect {
                    left: 1000,
                    top: 100,
                    right: 1100,
                    bottom: 150,
                },
            }],
            total: 1,
            took_ms: 0,
        };
        assert_eq!(
            snapshot.to_prompt(),
            "[1] button \"Settings\" at (950,50)\n"
        );
    }

    /// Reads the selection of a text box of its own, never shown.
    #[test]
    #[ignore = "needs Windows' UI Automation: `cargo test -- --ignored a_selection_is_read`"]
    fn a_selection_is_read() {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, SendMessageW,
            WINDOW_EX_STYLE, WINDOW_STYLE, WM_QUIT, WS_OVERLAPPEDWINDOW,
        };
        use windows::core::w;
        const EM_SETSEL: u32 = 0x00B1;
        let (tx, rx) = std::sync::mpsc::channel();
        let pump = std::thread::spawn(move || unsafe {
            const ES_MULTILINE: u32 = 4;
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!("one two three four"),
                WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | ES_MULTILINE),
                0,
                0,
                300,
                200,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            tx.send((edit.0 as isize, GetCurrentThreadId())).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        });
        let (hwnd, thread) = rx.recv().unwrap();
        unsafe {
            let edit = HWND(hwnd as *mut _);
            let element = automation(READ_LIMIT)
                .unwrap()
                .ElementFromHandle(edit)
                .unwrap();
            assert_eq!(selection_of(&element, 100), None, "nothing is selected");
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(4)), Some(LPARAM(13)));
            let read = selection_of(&element, 100);
            assert_eq!(read, Some(("two three".into(), false)));
            assert_eq!(selection_of(&element, 3), Some(("two".into(), true)));
            PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)).unwrap();
        }
        pump.join().unwrap();
    }
}

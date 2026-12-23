//! Tabs and the window in front by voice, at once and without the model: "next tab", "abre una
//! pestaña nueva", "minimiza", "ponla a la izquierda", "go back".
//!
//! - **What was asked** comes from the words alone ([`parse`]), and all of them have to belong to
//!   it: "open a new tab and look for the weather" is not one and goes to the model.
//! - **Tabs and pages** are the app's own shortcuts, only in apps whose shortcuts are known
//!   (browsers, File Explorer, Windows Terminal). In any other the model does it, as before.
//! - **The window** is moved through Windows, without keys. One inside a VM is left to the model.
//! - Closing is not here: it is asked about first (see `agent`).

use anyhow::{Result, bail};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongW, GetWindowRect, IsIconic, IsZoomed, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WINDOW_STYLE,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
};

use crate::uia::{ForegroundWindow, Rect};
use crate::{act, apps, media, screen};

/// What is asked of the window in front. The order is that of `Strings::window_done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewTab,
    NextTab,
    PreviousTab,
    ReopenTab,
    Back,
    Forward,
    Reload,
    Minimize,
    Maximize,
    Restore,
    Left,
    Right,
}

/// Words that say nothing of what is asked.
const FILLERS: &[&str] = &[
    "please", "pls", "por", "favor", "porfa", "porfavor", "can", "could", "you", "puedes",
    "podrias", "hey", "oye", "ok", "okay", "now", "ahora", "a", "an", "al", "un", "una", "to",
    "this", "esta", "este", "my", "mi", "me", "de", "del", "for", "just",
];
const OPEN: &[&str] = &["open", "abre", "abreme", "abrir", "abras", "abrirme"];
/// Verbs of going from one tab to another.
const GO: &[&str] = &[
    "go", "switch", "change", "move", "ve", "vete", "cambia", "cambiate", "cambiar", "pasa",
    "pasate", "pasar", "muevete", "ir",
];

const NEW_TAB: &[&str] = &[
    "new tab",
    "another tab",
    "nueva pestana",
    "pestana nueva",
    "otra pestana",
];
const NEXT_TAB: &[&str] = &[
    "next tab",
    "siguiente pestana",
    "pestana siguiente",
    "proxima pestana",
];
const PREVIOUS_TAB: &[&str] = &["previous tab", "anterior pestana", "pestana anterior"];
const REOPEN_TAB: &[&str] = &[
    "reopen tab",
    "reopen closed tab",
    "reopen last tab",
    "reopen last closed tab",
    "open last closed tab",
    "reabre pestana",
    "reabre ultima pestana",
    "reabre pestana cerrada",
    "reabre ultima pestana cerrada",
    "abre ultima pestana cerrada",
    "vuelve abrir pestana",
    "vuelve abrir ultima pestana",
];
const BACK: &[&str] = &[
    "go back",
    "go back one page",
    "go back previous page",
    "ve atras",
    "ve hacia atras",
    "vuelve atras",
    "regresa atras",
    "vuelve pagina anterior",
    "regresa pagina anterior",
];
const FORWARD: &[&str] = &[
    "go forward",
    "go forward one page",
    "ve adelante",
    "ve hacia adelante",
];
const RELOAD: &[&str] = &[
    "reload",
    "reload page",
    "refresh",
    "refresh page",
    "recarga",
    "recarga pagina",
    "refresca",
    "refresca pagina",
    "actualiza pagina",
];
const MINIMIZE: &[&str] = &[
    "minimize",
    "minimize it",
    "minimize window",
    "minimiza",
    "minimizala",
    "minimizalo",
    "minimiza ventana",
];
const MAXIMIZE: &[&str] = &[
    "maximize",
    "maximize it",
    "maximize window",
    "maximiza",
    "maximizala",
    "maximizalo",
    "maximiza ventana",
];
const RESTORE: &[&str] = &[
    "restore window",
    "unmaximize",
    "unmaximize window",
    "restaura ventana",
    "restaurala",
];
/// "Put the window on the left", "mueve la ventana a la derecha": a side, and only these words.
/// "Put it on the right" and "ponlo" may be a text or a picture, so they need the window named;
/// "la" is the window.
const PLACE: &[&str] = &[
    "put", "move", "snap", "it", "window", "on", "side", "half", "pon", "ponla", "mueve",
    "muevela", "manda", "mandala", "ventana", "en", "hacia", "lado", "mitad",
];
const THE_WINDOW: &[&str] = &["window", "snap", "ventana", "ponla", "muevela", "mandala"];

/// What `text` asks of the window in front, if that is all it asks.
pub fn parse(text: &str) -> Option<Command> {
    let plain = apps::plain(text).replace('ñ', "n");
    let words: Vec<&str> = plain
        .split_whitespace()
        .filter(|w| !FILLERS.contains(w))
        .collect();
    let said = words.join(" ");
    let is = |list: &[&str]| list.contains(&said.as_str());
    let (verb, rest) = words.split_first()?;
    let rest = rest.join(" ");
    let after =
        |verbs: &[&str], list: &[&str]| verbs.contains(verb) && list.contains(&rest.as_str());
    for (command, list) in [
        (Command::ReopenTab, REOPEN_TAB),
        (Command::Back, BACK),
        (Command::Forward, FORWARD),
        (Command::Reload, RELOAD),
        (Command::Minimize, MINIMIZE),
        (Command::Maximize, MAXIMIZE),
        (Command::Restore, RESTORE),
        (Command::NewTab, NEW_TAB),
    ] {
        if is(list) {
            return Some(command);
        }
    }
    if after(OPEN, NEW_TAB) || after(OPEN, &["tab", "pestana"]) {
        return Some(Command::NewTab);
    }
    if is(NEXT_TAB) || after(GO, NEXT_TAB) || after(GO, &["tab", "tabs", "pestana"]) {
        return Some(Command::NextTab);
    }
    if is(PREVIOUS_TAB) || after(GO, PREVIOUS_TAB) {
        return Some(Command::PreviousTab);
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let (left, right) = (has(&["left", "izquierda"]), has(&["right", "derecha"]));
    let only = words
        .iter()
        .all(|w| PLACE.contains(w) || matches!(*w, "left" | "right" | "izquierda" | "derecha"));
    if left != right && only && has(THE_WINDOW) {
        return Some(if left { Command::Left } else { Command::Right });
    }
    None
}

/// The app's own shortcut for a command about tabs or pages, when it is known.
fn shortcut(command: Command, window: &ForegroundWindow) -> Option<&'static str> {
    let app = window.app.to_lowercase();
    let browser = media::BROWSER_EXES.contains(&app.as_str());
    let explorer =
        app == "explorer.exe" && !matches!(window.title.as_str(), "" | "Program Manager");
    let terminal = app == "windowsterminal.exe";
    Some(match command {
        Command::NewTab if browser || explorer => "ctrl+t",
        Command::NewTab if terminal => "ctrl+shift+t",
        Command::NextTab if browser || explorer || terminal => "ctrl+tab",
        Command::PreviousTab if browser || explorer || terminal => "ctrl+shift+tab",
        Command::ReopenTab if browser => "ctrl+shift+t",
        Command::Back if browser || explorer => "alt+left",
        Command::Forward if browser || explorer => "alt+right",
        Command::Reload if browser || explorer => "f5",
        _ => return None,
    })
}

/// Does `command` in the window in front. `false`: this app has no known way, so the model takes
/// it.
pub fn run(command: Command, window: &ForegroundWindow) -> Result<bool> {
    if let Some(key) = shortcut(command, window) {
        let Some(keys) = act::shortcut(key) else {
            bail!("{key} is not a key Wayfinder presses");
        };
        screen::press(window, key, &keys)?;
        return Ok(true);
    }
    if window.vm.is_some() {
        return Ok(false);
    }
    let hwnd = HWND(window.hwnd as *mut _);
    let style = WINDOW_STYLE(unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32);
    let (can, show) = match command {
        Command::Minimize => (WS_MINIMIZEBOX, SW_MINIMIZE),
        Command::Maximize => (WS_MAXIMIZEBOX, SW_MAXIMIZE),
        Command::Restore => (WS_MAXIMIZEBOX, SW_RESTORE),
        Command::Left | Command::Right => (WS_THICKFRAME, SW_RESTORE),
        _ => return Ok(false),
    };
    // A dialog, or a window of a fixed size.
    if !style.contains(can) {
        return Ok(false);
    }
    unsafe {
        let _ = ShowWindow(hwnd, show);
        // Windows does not let a program that runs as administrator be moved from here.
        let done = match command {
            Command::Minimize => IsIconic(hwnd).as_bool(),
            Command::Maximize => IsZoomed(hwnd).as_bool(),
            _ => !IsZoomed(hwnd).as_bool(),
        };
        if !done {
            return Ok(false);
        }
        if matches!(command, Command::Left | Command::Right) {
            fill_half(hwnd, command == Command::Left)?;
        }
    }
    Ok(true)
}

/// Gives a window half of its monitor, without the taskbar.
unsafe fn fill_half(hwnd: HWND, left: bool) -> Result<()> {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            bail!("Windows does not say where the screen is");
        }
        // A window is a little larger than what is seen of it: its edges are invisible.
        let (mut whole, mut seen) = (RECT::default(), RECT::default());
        GetWindowRect(hwnd, &mut whole)?;
        let size = size_of::<RECT>() as u32;
        let frame = &mut seen as *mut RECT as *mut _;
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, frame, size).is_err() {
            seen = whole;
        }
        let half = half(info.rcWork.into(), left);
        let x = half.left - (seen.left - whole.left);
        let y = half.top - (seen.top - whole.top);
        let right = half.right + (whole.right - seen.right);
        let bottom = half.bottom + (whole.bottom - seen.bottom);
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            right - x,
            bottom - y,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    Ok(())
}

fn half(area: Rect, left: bool) -> Rect {
    let middle = area.left + area.width() / 2;
    if left {
        Rect {
            right: middle,
            ..area
        }
    } else {
        Rect {
            left: middle,
            ..area
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_known_by_their_words() {
        for (command, said) in [
            (
                Command::NewTab,
                &[
                    "Open a new tab.",
                    "abre una pestaña nueva",
                    "Nueva pestaña",
                    "can you open another tab, please?",
                    "abre otra pestaña",
                ][..],
            ),
            (
                Command::NextTab,
                &[
                    "Next tab",
                    "go to the next tab",
                    "ve a la siguiente pestaña",
                    "cambia de pestaña",
                    "switch tabs",
                ],
            ),
            (
                Command::PreviousTab,
                &[
                    "previous tab",
                    "pasa a la pestaña anterior",
                    "go to the previous tab",
                ],
            ),
            (
                Command::ReopenTab,
                &[
                    "reopen the last closed tab",
                    "vuelve a abrir la pestaña",
                    "reabre la última pestaña",
                ],
            ),
            (
                Command::Back,
                &["go back", "Vuelve atrás.", "regresa a la página anterior"],
            ),
            (Command::Forward, &["go forward", "ve hacia adelante"]),
            (
                Command::Reload,
                &["reload the page", "recarga la página", "refresh"],
            ),
            (
                Command::Minimize,
                &[
                    "minimize",
                    "Minimízala",
                    "minimiza esta ventana",
                    "minimize this window",
                ],
            ),
            (Command::Maximize, &["maximiza la ventana", "maximize it"]),
            (
                Command::Restore,
                &["restaura la ventana", "restore the window"],
            ),
            (
                Command::Left,
                &[
                    "ponla a la izquierda",
                    "put this window on the left side",
                    "snap left",
                ],
            ),
            (
                Command::Right,
                &[
                    "mueve la ventana hacia la derecha",
                    "move the window to the right",
                ],
            ),
        ] {
            for text in said {
                assert_eq!(parse(text), Some(command), "{text}");
            }
        }
    }

    #[test]
    fn anything_more_goes_to_the_model() {
        for text in [
            "",
            "tab",
            "pestaña",
            "open a new tab and look for the weather",
            "abre una pestaña nueva en Chrome",
            "how do I open a new tab?",
            "close the tab",
            "cierra la pestaña",
            "next page",
            "siguiente página",
            "go back 10 seconds",
            "vuelve a Spotify",
            "put it on the right",
            "ponlo a la derecha",
            "minimiza Spotify",
            "adelante",
            "restaura el archivo",
            "put the window on the left or the right",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_known_apps_get_a_shortcut() {
        let window = |app: &str, title: &str| ForegroundWindow {
            hwnd: 1,
            title: title.into(),
            process: app.into(),
            app: app.into(),
            rect: Rect::default(),
            vm: None,
        };
        let key = |command, app| shortcut(command, &window(app, "Something"));
        assert_eq!(key(Command::NewTab, "Chrome.exe"), Some("ctrl+t"));
        assert_eq!(
            key(Command::NewTab, "WindowsTerminal.exe"),
            Some("ctrl+shift+t")
        );
        assert_eq!(key(Command::Back, "explorer.exe"), Some("alt+left"));
        assert_eq!(key(Command::Back, "WindowsTerminal.exe"), None);
        assert_eq!(key(Command::NewTab, "editor.exe"), None);
        let desktop = window("explorer.exe", "Program Manager");
        assert_eq!(shortcut(Command::NewTab, &desktop), None);
        for key in [
            "ctrl+t",
            "ctrl+shift+t",
            "ctrl+tab",
            "ctrl+shift+tab",
            "alt+left",
            "alt+right",
            "f5",
        ] {
            let keys = act::shortcut(key).unwrap();
            assert!(!crate::agent::is_risky_shortcut(&keys), "{key}");
        }
    }

    #[test]
    fn a_half_is_half_of_the_work_area() {
        let area = Rect {
            left: -1920,
            top: 0,
            right: -1,
            bottom: 1032,
        };
        let (l, r) = (half(area, true), half(area, false));
        assert_eq!((l.left, l.right, r.right), (-1920, r.left, -1));
        assert!(l.width().abs_diff(r.width()) <= 1 && l.height() == 1032);
    }

    /// Moves a window of its own: `cargo test -- --ignored a_window_goes_where_it_is_told`.
    #[test]
    #[ignore = "shows a window for a moment"]
    fn a_window_goes_where_it_is_told() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
        };
        use windows::core::w;
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("A test window"),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                500,
                400,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let window = ForegroundWindow {
                hwnd: hwnd.0 as isize,
                title: "A test window".into(),
                process: "editor.exe".into(),
                app: "editor.exe".into(),
                rect: Rect::default(),
                vm: None,
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
            let seen = || {
                let mut r = RECT::default();
                let to = &mut r as *mut RECT as *mut _;
                DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, to, 16).unwrap();
                r
            };
            assert!(run(Command::Maximize, &window).unwrap() && IsZoomed(hwnd).as_bool());
            for left in [true, false] {
                let side = if left { Command::Left } else { Command::Right };
                assert!(run(side, &window).unwrap());
                let (is, wanted) = (seen(), half(info.rcWork.into(), left));
                println!("{side:?}: {is:?}, wanted {wanted:?}");
                assert!((is.left - wanted.left).abs() <= 1 && (is.right - wanted.right).abs() <= 1);
                assert!((is.top - wanted.top).abs() <= 1 && (is.bottom - wanted.bottom).abs() <= 1);
            }
            assert!(run(Command::Minimize, &window).unwrap() && IsIconic(hwnd).as_bool());
            // A tab in an app whose shortcuts are not known.
            assert!(!run(Command::NewTab, &window).unwrap());
            let _ = DestroyWindow(hwnd);
        }
    }
}

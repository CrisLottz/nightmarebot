//! One way to read and use a window, whether it is on this PC or inside a VM.
//!
//! "Teach me" and "do it" call these; a window of this PC goes to UI Automation directly (`uia`,
//! `act`, `capture`), and a window inside a VM goes to the guest agent there (`guest`), with its
//! rectangles already on this PC's screen.

use std::sync::atomic::AtomicBool;

use anyhow::Result;

use crate::cancel::unless_cancelled;
use crate::uia::{self, ForegroundWindow, UiElement, UiSnapshot};
use crate::{act, capture, guest};

/// The window's controls, and in its `window` the title it had once they were read.
pub fn snapshot(window: &ForegroundWindow, max: usize) -> Result<UiSnapshot> {
    match &window.vm {
        Some(vm) => guest::snapshot(window, vm, max),
        None => uia::snapshot(window.clone(), max),
    }
}

/// A picture of the window, as PNG, no side longer than `max_side`.
pub fn picture(window: &ForegroundWindow, max_side: u32) -> Result<Vec<u8>> {
    match &window.vm {
        Some(vm) => guest::picture(window, vm, max_side),
        None => capture::capture_window(window)?.fit(max_side).to_png(),
    }
}

/// Why a window must not be looked at, if it must not (`blocked_windows`, and the private windows
/// when the model is in the cloud).
pub type Blocked<'a> = &'a dyn Fn(&ForegroundWindow) -> Option<String>;

/// The window came to be one that must not be looked at: why. What was read of it is dropped.
#[derive(Debug)]
pub struct OffLimits(pub String);

impl std::fmt::Display for OffLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OffLimits {}

/// `snapshot`, unless the window is off limits. A browser keeps its window from one page to the
/// next, so its title is read again, and checked, right before and right after; `window` is left
/// as it is now. A slow window can take seconds: it is left as soon as `cancel` is set, and what
/// was being read of it is dropped.
pub fn read(
    window: &mut ForegroundWindow,
    max: usize,
    blocked: Blocked,
    cancel: &AtomicBool,
) -> Result<UiSnapshot> {
    check(window, blocked)?;
    let asked = window.clone();
    let read = unless_cancelled(cancel, move || snapshot(&asked, max))?;
    window.title.clone_from(&read.window.title);
    match blocked(window) {
        Some(why) => Err(OffLimits(why).into()),
        None => Ok(read),
    }
}

/// `picture`, unless the window is off limits, checked as `read` does.
pub fn read_picture(
    window: &mut ForegroundWindow,
    max_side: u32,
    blocked: Blocked,
) -> Result<Vec<u8>> {
    check(window, blocked)?;
    let png = picture(window, max_side)?;
    check(window, blocked)?;
    Ok(png)
}

/// Reads the window's title and place again; an error when it is off limits by now.
pub fn check(window: &mut ForegroundWindow, blocked: Blocked) -> Result<()> {
    if let Some(now) = current(window) {
        *window = now;
    }
    match blocked(window) {
        Some(why) => Err(OffLimits(why).into()),
        None => Ok(()),
    }
}

/// Uses a control the way a click would, or types `text` into it; says how, for the log.
pub fn use_element(
    window: &ForegroundWindow,
    element: &uia::UiElement,
    text: Option<&str>,
) -> Result<String> {
    if let Some(vm) = &window.vm {
        return guest::use_element(window, vm, element, text);
    }
    let control = act::find(window.hwnd, element)?;
    let used = match text {
        Some(text) => act::set_text(window.hwnd, &control, element, text)?,
        None => act::activate(window.hwnd, &control)?,
    };
    Ok(format!("{used:?}"))
}

/// Writes `text` at the end of what a text field holds, leaving the rest as it is; says how, for
/// the log.
pub fn add_text(window: &ForegroundWindow, element: &UiElement, text: &str) -> Result<String> {
    if let Some(vm) = &window.vm {
        return guest::add_text(window, vm, element, text);
    }
    let control = act::find(window.hwnd, element)?;
    Ok(format!(
        "{:?}",
        act::add_text(window.hwnd, &control, element, text)?
    ))
}

/// Presses a key in the window, which must be in front.
pub fn press(window: &ForegroundWindow, key: &str, shortcut: &act::Shortcut) -> Result<()> {
    if let Some(vm) = &window.vm {
        return guest::press(window, vm, key);
    }
    if uia::foreground_window().map(|w| w.hwnd).ok() != Some(window.hwnd) {
        anyhow::bail!("bring the window to the front so I can press {key} in it");
    }
    act::press_shortcut(shortcut)
}

/// Types `text` on the keyboard into the window, which must be in front (keys of a calculation,
/// a name to search).
pub fn keys(window: &ForegroundWindow, text: &str) -> Result<()> {
    if let Some(vm) = &window.vm {
        return guest::keys(window, vm, text);
    }
    if uia::foreground_window().map(|w| w.hwnd).ok() != Some(window.hwnd) {
        anyhow::bail!("bring the window to the front so I can type in it");
    }
    act::type_keys(text)
}

/// Scrolls a page down or up, in `element` or the window's main area (see `act::scroll`), inside
/// a VM by its agent. Says how, for the log.
pub fn scroll(
    window: &ForegroundWindow,
    element: Option<&UiElement>,
    down: bool,
) -> Result<String> {
    if let Some(vm) = &window.vm {
        return guest::scroll(window, vm, element, down).map(|how| format!("{how} in the VM"));
    }
    let control = match element {
        Some(e) => Some(act::find(window.hwnd, e)?),
        None => None,
    };
    Ok(act::scroll(window.hwnd, control.as_ref(), down)?.to_string())
}

/// Drags `from` onto `to`, both in `window`, with the real mouse: the window is brought to the
/// front first, since the pointer acts on what is on top. Inside a VM, with the VM's own mouse.
pub fn drag(window: &ForegroundWindow, from: &UiElement, to: &UiElement) -> Result<()> {
    if let Some(vm) = &window.vm {
        return guest::drag(window, vm, from, to);
    }
    if !act::bring_to_front(window.hwnd) {
        anyhow::bail!("the window did not come to the front to drag in it");
    }
    act::drag(window.hwnd, from.rect.center(), to.rect.center())
}

/// Clicks a spot of the window with the real mouse (a step chosen from a screenshot): the window
/// is brought to the front first, and nothing may cover the spot. Inside a VM, with the VM's own
/// mouse.
pub fn click_at(window: &ForegroundWindow, x: i32, y: i32) -> Result<()> {
    if let Some(vm) = &window.vm {
        return guest::click_at(window, vm, x, y);
    }
    if !act::bring_to_front(window.hwnd) {
        anyhow::bail!("the window did not come to the front to click in it");
    }
    act::click_at(window.hwnd, x, y)
}

/// The front window now, in the same place: this PC's, or the VM's for a window inside it.
pub fn front(window: &ForegroundWindow) -> Option<ForegroundWindow> {
    match &window.vm {
        Some(vm) => guest::front_again(vm).ok(),
        None => uia::foreground_window().ok(),
    }
}

/// The window as it is now (where it is, and its title), or `None` when it is gone.
pub fn current(window: &ForegroundWindow) -> Option<ForegroundWindow> {
    match &window.vm {
        Some(vm) => guest::current(window, vm),
        None => {
            if !uia::is_window(window.hwnd) {
                return None;
            }
            Some(uia::window(window.hwnd).unwrap_or_else(|_| window.clone()))
        }
    }
}

/// The control under a point of this PC's screen, inside `vm` when given: (name, kind, is a
/// control, its top-level window).
pub fn element_at(vm: Option<&guest::Vm>, x: i32, y: i32) -> Result<(String, String, bool, isize)> {
    match vm {
        Some(vm) => guest::element_at(vm, x, y),
        None => {
            let (element, root) = uia::element_at(x, y)?;
            Ok((
                element.name,
                uia::kind_name(element.control_type).to_string(),
                uia::is_control(element.control_type),
                root,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, SetWindowTextW, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use windows::core::w;

    #[test]
    fn a_tab_that_goes_to_a_blocked_page_is_not_read() {
        // A window that no screen shows, with the title of a page.
        let tab = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Weather - Browser"),
                WINDOW_STYLE(0),
                0,
                0,
                100,
                100,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .unwrap();
        let mut window = uia::window(tab.0 as isize).unwrap();
        let blocked = |w: &ForegroundWindow| w.title.contains("Bank").then(|| "blocked".into());
        assert!(check(&mut window, &blocked).is_ok());
        // The same window goes to another page.
        unsafe { SetWindowTextW(tab, w!("My Bank - Browser")) }.unwrap();
        let why = |e: anyhow::Error| e.downcast_ref::<OffLimits>().map(|o| o.0.clone());
        let before = window.clone();
        let go_on = AtomicBool::new(false);
        let read = read(&mut window, 80, &blocked, &go_on).err().unwrap();
        assert_eq!(why(read).as_deref(), Some("blocked"));
        assert_eq!(window.title, "My Bank - Browser");
        let mut window = before;
        let picture = read_picture(&mut window, 800, &blocked).err().unwrap();
        assert_eq!(why(picture).as_deref(), Some("blocked"));
        let _ = unsafe { DestroyWindow(tab) };
    }
}

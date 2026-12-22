//! One way to read and use a window, whether it is on this PC or inside a VM.
//!
//! "Teach me" and "do it" call these; a window of this PC goes to UI Automation directly (`uia`,
//! `act`, `capture`), and a window inside a VM goes to the guest agent there (`guest`), with its
//! rectangles already on this PC's screen.

use anyhow::Result;

use crate::uia::{self, ForegroundWindow, UiElement, UiSnapshot};
use crate::{act, capture, guest};

/// The window's controls.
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
        Some(text) => act::set_text(window.hwnd, &control, text)?,
        None => act::activate(window.hwnd, &control)?,
    };
    Ok(format!("{used:?}"))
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
    if window.vm.is_some() {
        anyhow::bail!("typing keys into a window inside a VM is not supported yet");
    }
    if uia::foreground_window().map(|w| w.hwnd).ok() != Some(window.hwnd) {
        anyhow::bail!("bring the window to the front so I can type in it");
    }
    act::type_keys(text)
}

/// Scrolls a page down or up, in `element` or the window's main area (see `act::scroll`); inside
/// a VM, with Page Down / Page Up. Says how, for the log.
pub fn scroll(
    window: &ForegroundWindow,
    element: Option<&UiElement>,
    down: bool,
) -> Result<String> {
    if let Some(vm) = &window.vm {
        guest::press(window, vm, if down { "PageDown" } else { "PageUp" })?;
        return Ok("Page Down / Page Up in the VM".into());
    }
    let control = match element {
        Some(e) => Some(act::find(window.hwnd, e)?),
        None => None,
    };
    Ok(act::scroll(window.hwnd, control.as_ref(), down)?.to_string())
}

/// Drags `from` onto `to`, both in `window`, with the real mouse: the window is brought to the
/// front first, since the pointer acts on what is on top. Not inside a VM yet.
pub fn drag(window: &ForegroundWindow, from: &UiElement, to: &UiElement) -> Result<()> {
    if window.vm.is_some() {
        anyhow::bail!("dragging inside a VM is not done yet");
    }
    if !act::bring_to_front(window.hwnd) {
        anyhow::bail!("the window did not come to the front to drag in it");
    }
    act::drag(window.hwnd, from.rect.center(), to.rect.center())
}

/// Clicks a spot of the window with the real mouse (a step chosen from a screenshot): the window
/// is brought to the front first, and nothing may cover the spot. Not inside a VM yet.
pub fn click_at(window: &ForegroundWindow, x: i32, y: i32) -> Result<()> {
    if window.vm.is_some() {
        anyhow::bail!("clicking a spot of a screenshot inside a VM is not done yet");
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

/// The window as it is now (where it is), or `None` when it is gone.
pub fn current(window: &ForegroundWindow) -> Option<ForegroundWindow> {
    match &window.vm {
        Some(vm) => guest::current(window, vm),
        None => {
            if !uia::is_window(window.hwnd) {
                return None;
            }
            let mut now = window.clone();
            now.rect = uia::window_rect(window.hwnd).unwrap_or(window.rect);
            Some(now)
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

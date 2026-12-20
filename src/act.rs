//! Acting on a window: what "do it" uses to click and type.
//!
//! Controls are used through UI Automation first (Invoke, SelectionItem, Toggle, ExpandCollapse,
//! Value): that needs no mouse, works on a window that is not in front, and cannot land on the
//! wrong thing if a window moves. Only when a control offers none of those is a real click sent,
//! and only when nothing covers the control's centre.
//!
//! Everything sent from here is marked by Windows as injected, which is how the safety gate tells
//! Wayfinder's input from the user's.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, ExpandCollapseState_Collapsed, ExpandCollapseState_PartiallyExpanded,
    IUIAutomation, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationInvokePattern, IUIAutomationLegacyIAccessiblePattern, IUIAutomationScrollPattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    ScrollAmount_LargeDecrement, ScrollAmount_LargeIncrement, ScrollAmount_NoAmount,
    TreeScope_Descendants, TreeScope_Subtree, UIA_ControlTypePropertyId,
    UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_IsScrollPatternAvailablePropertyId,
    UIA_LegacyIAccessiblePatternId, UIA_NamePropertyId, UIA_ScrollPatternId,
    UIA_SelectionItemPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_INSERT,
    VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindowThreadProcessId, IsIconic, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE, SetForegroundWindow, ShowWindow,
    SwitchToThisWindow, WindowFromPoint,
};
use windows::core::BSTR;

use crate::uia::{Rect, UiElement, control_type_id};

/// How a control was used, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Used {
    Invoke,
    Select,
    Toggle,
    Expand,
    Collapse,
    DefaultAction,
    SetValue,
    Click,
    Typed,
}

fn automation() -> Result<IUIAutomation> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            .context("creating the UI Automation client")
    }
}

/// The live control behind an element of a snapshot: same kind and name, closest to where it was.
pub fn find(window: isize, element: &UiElement) -> Result<IUIAutomationElement> {
    unsafe {
        let automation = automation()?;
        let root = automation
            .ElementFromHandle(HWND(window as *mut _))
            .context("the window is gone")?;
        let kind = automation.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(control_type_id(element.kind)),
        )?;
        let condition = if element.name.is_empty() {
            kind
        } else {
            let name = automation.CreatePropertyCondition(
                UIA_NamePropertyId,
                &VARIANT::from(BSTR::from(element.name.as_str())),
            )?;
            automation.CreateAndCondition(&kind, &name)?
        };
        let found = root.FindAll(TreeScope_Descendants, &condition)?;
        let (cx, cy) = element.rect.center();
        let mut best: Option<(i64, IUIAutomationElement)> = None;
        for i in 0..found.Length().unwrap_or(0) {
            let Ok(candidate) = found.GetElement(i) else {
                continue;
            };
            let rect = candidate
                .CurrentBoundingRectangle()
                .map(Rect::from)
                .unwrap_or_default();
            let (x, y) = rect.center();
            let distance = (i64::from(x - cx)).pow(2) + (i64::from(y - cy)).pow(2);
            if best.as_ref().is_none_or(|(d, _)| distance < *d) {
                best = Some((distance, candidate));
            }
        }
        best.map(|(_, e)| e).ok_or_else(|| {
            anyhow::Error::new(Gone(format!(
                "{} \"{}\" is no longer there",
                element.kind, element.name
            )))
        })
    }
}

/// A control that was in the window when it was read, and is not when it is used: the window
/// changed in between (results still loading, a list redrawn). Reading it again may find it.
#[derive(Debug)]
pub struct Gone(pub String);

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Gone {}

/// Brings a top-level window to the front, restoring it when it is minimized. Windows lets a
/// program in the background take the front only in some cases, so the usual ways are tried in
/// turn: asking, then asking joined to the input of the window in front, then the switch Alt+Tab
/// makes. None of them sends input, so the user's mouse and keyboard are left alone.
pub fn bring_to_front(window: isize) -> bool {
    unsafe {
        let hwnd = HWND(window as *mut _);
        let in_front = || GetForegroundWindow() == hwnd;
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd).as_bool() && in_front() {
            return true;
        }
        let front = GetForegroundWindow();
        let front_thread = GetWindowThreadProcessId(front, None);
        let this_thread = GetCurrentThreadId();
        let joined = front_thread != 0
            && front_thread != this_thread
            && AttachThreadInput(this_thread, front_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if joined {
            let _ = AttachThreadInput(this_thread, front_thread, false);
        }
        if in_front() {
            return true;
        }
        SwitchToThisWindow(hwnd, true);
        in_front()
    }
}

/// Scrolls a page down or up: in `control` (or the nearest container of it that scrolls), or else
/// in the window's largest area that scrolls. Through UI Automation's scroll pattern, so the
/// mouse does not move; a window without one gets Page Down / Page Up, when it is in front.
/// Says how, for the log.
pub fn scroll(
    window: isize,
    control: Option<&IUIAutomationElement>,
    down: bool,
) -> Result<&'static str> {
    unsafe {
        let automation = automation()?;
        let target = match control {
            Some(c) => scrollable_around(&automation, c),
            None => largest_scrollable(&automation, window)?,
        };
        let amount = if down {
            ScrollAmount_LargeIncrement
        } else {
            ScrollAmount_LargeDecrement
        };
        if let Some(p) = target
            && p.Scroll(ScrollAmount_NoAmount, amount).is_ok()
        {
            return Ok("the scroll pattern");
        }
        if GetForegroundWindow().0 as isize != window {
            bail!("bring the window to the front so I can scroll in it");
        }
        press(if down { VK_NEXT } else { VK_PRIOR })?;
        Ok("Page Down / Page Up")
    }
}

/// The element's scroll pattern, when it scrolls up and down.
unsafe fn vertical(element: &IUIAutomationElement) -> Option<IUIAutomationScrollPattern> {
    unsafe {
        let p = element
            .GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
            .ok()?;
        p.CurrentVerticallyScrollable().ok()?.as_bool().then_some(p)
    }
}

/// The control itself or the nearest of its containers that scrolls up and down.
unsafe fn scrollable_around(
    automation: &IUIAutomation,
    control: &IUIAutomationElement,
) -> Option<IUIAutomationScrollPattern> {
    unsafe {
        let walker = automation.ControlViewWalker().ok()?;
        let mut element = control.clone();
        for _ in 0..12 {
            if let Some(p) = vertical(&element) {
                return Some(p);
            }
            element = walker.GetParentElement(&element).ok()?;
        }
        None
    }
}

/// The window's largest area that scrolls up and down: the page, the list, the document.
unsafe fn largest_scrollable(
    automation: &IUIAutomation,
    window: isize,
) -> Result<Option<IUIAutomationScrollPattern>> {
    unsafe {
        let root = automation
            .ElementFromHandle(HWND(window as *mut _))
            .context("the window is gone")?;
        let condition = automation.CreatePropertyCondition(
            UIA_IsScrollPatternAvailablePropertyId,
            &VARIANT::from(true),
        )?;
        let found = root.FindAll(TreeScope_Subtree, &condition)?;
        let mut best: Option<(i64, IUIAutomationScrollPattern)> = None;
        for i in 0..found.Length().unwrap_or(0) {
            let Ok(element) = found.GetElement(i) else {
                continue;
            };
            let Some(p) = vertical(&element) else {
                continue;
            };
            let r = element
                .CurrentBoundingRectangle()
                .map(Rect::from)
                .unwrap_or_default();
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            if best.as_ref().is_none_or(|(a, _)| area > *a) {
                best = Some((area, p));
            }
        }
        Ok(best.map(|(_, p)| p))
    }
}

/// Whether a control is a password field: Wayfinder never types into one.
pub fn is_password(control: &IUIAutomationElement) -> bool {
    unsafe { control.CurrentIsPassword().map(|b| b.as_bool()) }.unwrap_or(false)
}

/// Uses a control the way a click would: invoke a button, select a tab or list item, toggle a
/// checkbox, open a menu. Falls back to a real click at its centre.
pub fn activate(window: isize, control: &IUIAutomationElement) -> Result<Used> {
    unsafe {
        if let Ok(p) =
            control.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            && p.Invoke().is_ok()
        {
            return Ok(Used::Invoke);
        }
        if let Ok(p) = control
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            && p.Select().is_ok()
        {
            return Ok(Used::Select);
        }
        if let Ok(p) =
            control.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            && p.Toggle().is_ok()
        {
            return Ok(Used::Toggle);
        }
        if let Ok(p) = control
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            let state = p.CurrentExpandCollapseState().unwrap_or_default();
            let collapsed = state == ExpandCollapseState_Collapsed
                || state == ExpandCollapseState_PartiallyExpanded;
            if collapsed && p.Expand().is_ok() {
                return Ok(Used::Expand);
            }
            if !collapsed && p.Collapse().is_ok() {
                return Ok(Used::Collapse);
            }
        }
        if let Ok(p) = control.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        ) && !p
            .CurrentDefaultAction()
            .map(|a| a.is_empty())
            .unwrap_or(true)
            && p.DoDefaultAction().is_ok()
        {
            return Ok(Used::DefaultAction);
        }
        let rect = control
            .CurrentBoundingRectangle()
            .map(Rect::from)
            .unwrap_or_default();
        let (x, y) = rect.center();
        click_at(window, x, y)?;
        Ok(Used::Click)
    }
}

/// Puts `text` into an edit control, replacing what is there.
pub fn set_text(window: isize, control: &IUIAutomationElement, text: &str) -> Result<Used> {
    if is_password(control) {
        bail!("that is a password field; Wayfinder never types into one");
    }
    unsafe {
        // In a web page or a web-view app the page's own editor never hears of a text put in
        // through UI Automation: the box shows it, but Send sends what the editor had (a draft,
        // or nothing). There the text is typed, as a person would.
        let web = control
            .CurrentFrameworkId()
            .is_ok_and(|f| String::from_utf16_lossy(&f) == "Chrome");
        if !web
            && let Ok(p) =
                control.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            && !p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true)
            && p.SetValue(&BSTR::from(text)).is_ok()
        {
            return Ok(Used::SetValue);
        }
        // No Value pattern, or a web page: focus the control and type, after selecting what is
        // there. A web page's field gets the caret from a click, the way a person gives it (the
        // click also makes its window the one in front); other fields from UI Automation.
        let rect = control
            .CurrentBoundingRectangle()
            .map(Rect::from)
            .unwrap_or_default();
        let clicked = web && !rect.is_empty() && {
            let (x, y) = rect.center();
            click_at(window, x, y).is_ok()
        };
        if !clicked {
            control
                .SetFocus()
                .context("the field does not take the focus")?;
        }
        std::thread::sleep(FOCUS_SETTLE);
        // Keys go to the window with the keyboard focus, so that is what is checked.
        if !has_focus(window) {
            log::info!(
                "before typing, another window is in front ({}); bringing this one forward",
                front_label(window)
            );
            bring_to_front(window);
            let _ = control.SetFocus();
            std::thread::sleep(FOCUS_SETTLE);
        }
        if !has_focus(window) {
            log::info!("still in front: {}", front_label(window));
            bail!("the window has to be in front to type into it");
        }
    }
    send(&[key(VIRTUAL_KEY(0x11), false), key(VIRTUAL_KEY(0x41), false)])?; // Ctrl+A
    send(&[key(VIRTUAL_KEY(0x41), true), key(VIRTUAL_KEY(0x11), true)])?;
    type_text(text)?;
    Ok(Used::Typed)
}

/// Whether `window` has the keyboard: it is the window in front.
fn has_focus(window: isize) -> bool {
    unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT).0 as isize == window }
}

/// How long a field takes to show the caret after a click or a focus.
const FOCUS_SETTLE: Duration = Duration::from_millis(150);

/// The window in front, for the log: its class, and whether it is the same app as `window` (no
/// title: it may be private).
fn front_label(window: isize) -> String {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return "none".into();
        }
        let mut class = [0u16; 128];
        let n = GetClassNameW(front, &mut class).max(0) as usize;
        let pid = |h: HWND| {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            pid
        };
        let same = pid(front) == pid(HWND(window as *mut _));
        format!(
            "class \"{}\", {} app",
            String::from_utf16_lossy(&class[..n]),
            if same { "the same" } else { "another" }
        )
    }
}

/// Whether the point shows `window` (nothing else on top of it there).
fn covers(window: isize, x: i32, y: i32) -> bool {
    unsafe {
        let hit = WindowFromPoint(POINT { x, y });
        GetAncestor(hit, GA_ROOT).0 as isize == window
    }
}

/// A real left click at a screen point of `window`, only if the window is what is there.
pub fn click_at(window: isize, x: i32, y: i32) -> Result<()> {
    if !covers(window, x, y) {
        bail!("something covers that spot; bring the window to the front and ask again");
    }
    send(&[
        mouse_at(x, y, MOUSEEVENTF_MOVE),
        mouse_at(x, y, MOUSEEVENTF_LEFTDOWN),
        mouse_at(x, y, MOUSEEVENTF_LEFTUP),
    ])
}

/// Moves of a drag, after the press and before the release.
const DRAG_MOVES: i32 = 16;

/// A real drag with the left button from one screen point of `window` to another, only if the
/// window is what is at both. The button goes down, the pointer moves there in small steps (apps
/// start a drag only once it has moved a little), the button comes up, and the pointer goes back
/// where it was.
pub fn drag(window: isize, from: (i32, i32), to: (i32, i32)) -> Result<()> {
    if !covers(window, from.0, from.1) || !covers(window, to.0, to.1) {
        bail!("something covers that spot; bring the window to the front and ask again");
    }
    let mut before = POINT::default();
    let had = unsafe { GetCursorPos(&mut before) }.is_ok();
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    let result = (|| -> Result<()> {
        send(&[mouse_at(from.0, from.1, MOUSEEVENTF_MOVE)])?;
        pause(40);
        send(&[mouse_at(from.0, from.1, MOUSEEVENTF_LEFTDOWN)])?;
        pause(80);
        for i in 1..=DRAG_MOVES {
            let (x, y) = between(from, to, i, DRAG_MOVES);
            send(&[mouse_at(x, y, MOUSEEVENTF_MOVE)])?;
            pause(16);
        }
        pause(120);
        send(&[mouse_at(to.0, to.1, MOUSEEVENTF_LEFTUP)])
    })();
    if result.is_err() {
        // Never leave the button down.
        let _ = send(&[mouse_at(to.0, to.1, MOUSEEVENTF_LEFTUP)]);
    }
    if had {
        pause(60);
        // As input like the rest (not `SetCursorPos`), so the hook that pauses a task on the
        // user's own input knows it for Wayfinder's.
        let _ = send(&[mouse_at(before.x, before.y, MOUSEEVENTF_MOVE)]);
    }
    result
}

/// The `i`th of `n` points on the way from `from` to `to`.
fn between(from: (i32, i32), to: (i32, i32), i: i32, n: i32) -> (i32, i32) {
    (
        from.0 + (to.0 - from.0) * i / n,
        from.1 + (to.1 - from.1) * i / n,
    )
}

/// A mouse event at a screen point, in the absolute coordinates `SendInput` takes.
fn mouse_at(x: i32, y: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        )
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: ((x - vx) as i64 * 65535 / (vw - 1) as i64) as i32,
                dy: ((y - vy) as i64 * 65535 / (vh - 1) as i64) as i32,
                dwFlags: MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | flags,
                ..Default::default()
            },
        },
    }
}

/// The keys "do it" may press, by the names the model uses.
pub fn key_named(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name.trim().to_lowercase().as_str() {
        "enter" | "return" => VK_RETURN,
        "tab" => VK_TAB,
        "escape" | "esc" => VK_ESCAPE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "pageup" | "page up" => VK_PRIOR,
        "pagedown" | "page down" => VK_NEXT,
        "home" => VK_HOME,
        "end" => VK_END,
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" | "del" | "supr" => VK_DELETE,
        "insert" => VK_INSERT,
        other => {
            // F1 to F12.
            let n: u16 = other.strip_prefix('f')?.parse().ok()?;
            if !(1..=12).contains(&n) {
                return None;
            }
            VIRTUAL_KEY(0x70 + n - 1)
        }
    })
}

/// A key and the modifiers held while it is pressed: `ctrl+t`, `alt+left`, `F2`, `Enter`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub modifiers: Vec<VIRTUAL_KEY>,
    pub key: VIRTUAL_KEY,
}

impl Shortcut {
    pub fn has(&self, modifier: VIRTUAL_KEY) -> bool {
        self.modifiers.contains(&modifier)
    }

    /// Ctrl, Alt or Shift held, or a function key: something only a shortcut does.
    pub fn is_combination(&self) -> bool {
        !self.modifiers.is_empty()
    }
}

/// The key or shortcut named `name` ("Enter", "ctrl+t", "ctrl+shift+n", "alt+left", "F2") when
/// "do it" may press it. A letter or a digit needs Ctrl or Alt (alone it is typing, which "type"
/// does), and the Windows key is never pressed: Win+R alone would run any command.
pub fn shortcut(name: &str) -> Option<Shortcut> {
    let lower = name.trim().to_lowercase();
    let parts: Vec<&str> = lower.split('+').map(str::trim).collect();
    let (last, held) = parts.split_last()?;
    let mut modifiers = Vec::new();
    for m in held {
        let vk = match *m {
            "ctrl" | "control" | "ctl" => VK_CONTROL,
            "shift" => VK_SHIFT,
            "alt" => VK_MENU,
            _ => return None,
        };
        if !modifiers.contains(&vk) {
            modifiers.push(vk);
        }
    }
    let key = match key_named(last) {
        Some(vk) => vk,
        None => {
            let mut chars = last.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None)
                    if c.is_ascii_alphanumeric()
                        && (modifiers.contains(&VK_CONTROL) || modifiers.contains(&VK_MENU)) =>
                {
                    VIRTUAL_KEY(c.to_ascii_uppercase() as u16)
                }
                _ => return None,
            }
        }
    };
    Some(Shortcut { modifiers, key })
}

/// Presses a shortcut: its modifiers down, the key, then the modifiers up in reverse.
pub fn press_shortcut(shortcut: &Shortcut) -> Result<()> {
    let mut inputs: Vec<INPUT> = shortcut.modifiers.iter().map(|m| key(*m, false)).collect();
    inputs.push(key(shortcut.key, false));
    inputs.push(key(shortcut.key, true));
    inputs.extend(shortcut.modifiers.iter().rev().map(|m| key(*m, true)));
    send(&inputs)
}

pub fn press(vk: VIRTUAL_KEY) -> Result<()> {
    send(&[key(vk, false), key(vk, true)])
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    }
}

/// Types text on the keyboard as a person would, into the window in front.
pub fn type_keys(text: &str) -> Result<()> {
    type_text(text)
}

/// Types text as Unicode characters, whatever the keyboard layout.
fn type_text(text: &str) -> Result<()> {
    let mut inputs = Vec::new();
    for unit in text.encode_utf16() {
        for up in [false, true] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wScan: unit,
                        dwFlags: if up {
                            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                        } else {
                            KEYEVENTF_UNICODE
                        },
                        ..Default::default()
                    },
                },
            });
        }
    }
    send(&inputs)
}

fn send(inputs: &[INPUT]) -> Result<()> {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        bail!("Windows blocked the input (a window of an administrator app is in front?)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_keys_can_be_pressed() {
        assert_eq!(key_named("Enter"), Some(VK_RETURN));
        assert_eq!(key_named(" page down "), Some(VK_NEXT));
        assert_eq!(key_named("Delete"), Some(VK_DELETE));
        assert_eq!(key_named("F4"), Some(VIRTUAL_KEY(0x73)));
        assert_eq!(key_named("F13"), None);
        assert_eq!(key_named("q"), None);
    }

    #[test]
    fn shortcuts_are_read_and_the_windows_key_refused() {
        let t = shortcut("Ctrl+T").unwrap();
        assert_eq!(t.modifiers, [VK_CONTROL]);
        assert_eq!(t.key, VIRTUAL_KEY(b'T' as u16));
        let n = shortcut(" ctrl + shift + n ").unwrap();
        assert_eq!(n.modifiers, [VK_CONTROL, VK_SHIFT]);
        assert_eq!(shortcut("alt+left").unwrap().key, VK_LEFT);
        assert_eq!(shortcut("enter").unwrap().modifiers, []);
        assert_eq!(shortcut("F2").unwrap().key, VIRTUAL_KEY(0x71));
        assert!(shortcut("win+r").is_none());
        assert!(shortcut("t").is_none(), "a letter alone is typing");
        assert!(shortcut("shift+t").is_none(), "so is a capital letter");
        assert!(shortcut("ctrl+").is_none());
        assert!(shortcut("ctrl+tab").is_some());
    }
}

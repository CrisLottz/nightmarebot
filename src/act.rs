//! Acting on a window: what "do it" uses to click and type.
//!
//! Controls are used through UI Automation first (Invoke, SelectionItem, Toggle, ExpandCollapse,
//! Value): that needs no mouse, works on a window that is not in front, and cannot land on the
//! wrong thing if a window moves. Only when a control offers none of those is a real click sent,
//! and only when nothing covers the control's centre.
//!
//! Everything sent from here is marked by Windows as injected, and carries Wayfinder's own mark
//! (`OWN_INPUT`): that is how the safety gate tells Wayfinder's input from the user's, even when
//! the user's keys come through a program that remaps them.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Collapsed, ExpandCollapseState_PartiallyExpanded, IUIAutomation,
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationScrollPattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    ScrollAmount_LargeDecrement, ScrollAmount_LargeIncrement, ScrollAmount_NoAmount,
    TreeScope_Descendants, TreeScope_Subtree, UIA_ControlTypePropertyId, UIA_E_TIMEOUT,
    UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_IsScrollPatternAvailablePropertyId,
    UIA_LegacyIAccessiblePatternId, UIA_NamePropertyId, UIA_ScrollPatternId,
    UIA_SelectionItemPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_INSERT,
    VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, ES_MULTILINE, ES_READONLY, GA_ROOT, GWL_STYLE, GetAncestor, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongW, GetWindowThreadProcessId,
    IsIconic, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SMTO_ABORTIFHUNG, SW_RESTORE, SendMessageTimeoutW, SetForegroundWindow, ShowWindow,
    SwitchToThisWindow, WM_GETTEXTLENGTH, WindowFromPoint,
};
use windows::core::{BSTR, HRESULT};

use crate::uia::{Rect, USE_LIMIT, UiElement, automation, check_responding, control_type_id};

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
    /// Text put at the end of a field by a message to it, with no keys.
    Added,
    Click,
    Typed,
}

/// Whether a control took what it was asked to do. No answer in time counts: the control has the
/// request and is busy with it (a button that opens a dialog may answer when the dialog closes),
/// and asking in another way would be a second click.
fn took(asked: windows::core::Result<()>) -> bool {
    match asked {
        Ok(()) => true,
        Err(e) => e.code() == HRESULT(UIA_E_TIMEOUT as i32),
    }
}

/// The live control behind an element of a snapshot: same kind and name, closest to where it was.
pub fn find(window: isize, element: &UiElement) -> Result<IUIAutomationElement> {
    check_responding(window)?;
    unsafe {
        let automation = automation(USE_LIMIT)?;
        let root = automation
            .ElementFromHandle(HWND(window as *mut _))
            .context("the window is gone")?;
        let kind = automation.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(control_type_id(element.kind)),
        )?;
        let condition = if element.whole_name().is_empty() {
            kind
        } else {
            let name = automation.CreatePropertyCondition(
                UIA_NamePropertyId,
                &VARIANT::from(BSTR::from(element.whole_name())),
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

/// A step that cannot be done the way it was asked, though another one may do: the model is told
/// why, and chooses again.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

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
        let automation = automation(USE_LIMIT)?;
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
            && took(p.Scroll(ScrollAmount_NoAmount, amount))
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
            && took(p.Invoke())
        {
            return Ok(Used::Invoke);
        }
        if let Ok(p) = control
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            && took(p.Select())
        {
            return Ok(Used::Select);
        }
        if let Ok(p) =
            control.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            && took(p.Toggle())
        {
            return Ok(Used::Toggle);
        }
        if let Ok(p) = control
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            let state = p.CurrentExpandCollapseState().unwrap_or_default();
            let collapsed = state == ExpandCollapseState_Collapsed
                || state == ExpandCollapseState_PartiallyExpanded;
            if collapsed && took(p.Expand()) {
                return Ok(Used::Expand);
            }
            if !collapsed && took(p.Collapse()) {
                return Ok(Used::Collapse);
            }
        }
        if let Ok(p) = control.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        ) && !p
            .CurrentDefaultAction()
            .map(|a| a.is_empty())
            .unwrap_or(true)
            && took(p.DoDefaultAction())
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
pub fn set_text(
    window: isize,
    control: &IUIAutomationElement,
    element: &UiElement,
    text: &str,
) -> Result<Used> {
    if is_password(control) {
        bail!(NO_PASSWORDS);
    }
    let web = framework(control) == WEB;
    // In a web page or a web-view app the page's own editor never hears of a text put in
    // through UI Automation: the box shows it, but Send sends what the editor had (a draft,
    // or nothing). There the text is typed, as a person would.
    if !web
        && let Some(p) = writable_value(control)
        && took(unsafe { p.SetValue(&BSTR::from(text)) })
    {
        return Ok(Used::SetValue);
    }
    // No Value pattern, or a web page: focus the control and type, after selecting what is there.
    let line_break = typed_line_break(control, element, text)?;
    focus_to_type(window, control, web)?;
    send(&[key(VIRTUAL_KEY(0x11), false), key(VIRTUAL_KEY(0x41), false)])?; // Ctrl+A
    send(&[key(VIRTUAL_KEY(0x41), true), key(VIRTUAL_KEY(0x11), true)])?;
    type_lines(text, line_break)?;
    Ok(Used::Typed)
}

/// Puts `text` at the end of what a text field holds, whatever that is, leaving it as it is.
pub fn add_text(
    window: isize,
    control: &IUIAutomationElement,
    element: &UiElement,
    text: &str,
) -> Result<Used> {
    if is_password(control) {
        bail!(NO_PASSWORDS);
    }
    let web = framework(control) == WEB;
    // Windows' own text boxes and rich text boxes (Notepad's too) take it as a message: no keys,
    // no formatting lost, and Ctrl+Z takes it back.
    let own = unsafe { control.CurrentNativeWindowHandle() }.unwrap_or_default();
    if !web && append(own, text) {
        return Ok(Used::Added);
    }
    // Another plain text box (not a document, which may be formatted) takes its whole text.
    if !web
        && element.kind == "edit"
        && let Some(p) = writable_value(control)
        && let Ok(now) = unsafe { p.CurrentValue() }
        && let whole = format!("{}{text}", String::from_utf16_lossy(&now))
        && took(unsafe { p.SetValue(&BSTR::from(whole)) })
    {
        return Ok(Used::SetValue);
    }
    let line_break = typed_line_break(control, element, text)?;
    focus_to_type(window, control, web)?;
    press_named(TEXT_END)?;
    type_lines(text, line_break)?;
    Ok(Used::Typed)
}

/// Why nothing is typed into a password field.
pub const NO_PASSWORDS: &str = "that is a password field; Wayfinder never types into one";

/// What UI Automation calls the framework of web pages and web-view apps.
const WEB: &str = "Chrome";
/// The key that goes to the end of a text.
pub const TEXT_END: &str = "ctrl+end";
/// The key that breaks a line without sending: chats send with Enter, and break with this.
pub const SOFT_BREAK: &str = "shift+enter";

/// How a line break is typed in a field, or `None` when it cannot be without sending or
/// submitting what is there: only a document, or a web field that says it takes several lines,
/// has them, and even there Enter alone may send.
fn line_break(framework: &str, kind: &str, multiline: bool) -> Option<&'static str> {
    let takes_lines = if framework == WEB {
        multiline
    } else {
        kind == "document"
    };
    takes_lines.then_some(SOFT_BREAK)
}

/// `line_break` for the control `text` is about to be typed into; an error when the text needs
/// one and the control takes none.
fn typed_line_break(
    control: &IUIAutomationElement,
    element: &UiElement,
    text: &str,
) -> Result<Option<&'static str>> {
    let multiline = unsafe { control.CurrentAriaProperties() }
        .is_ok_and(|p| String::from_utf16_lossy(&p).contains("multiline=true"));
    let line_break = line_break(&framework(control), element.kind, multiline);
    if line_break.is_none() && has_line_break(text) {
        return Err(one_line(element.kind, &element.name));
    }
    Ok(line_break)
}

/// Types a text into the field that has the keyboard, with `line_break` between its lines: a new
/// line typed as a character would be Enter, which sends the first line alone in a chat.
fn type_lines(text: &str, line_break: Option<&str>) -> Result<()> {
    for (i, line) in lines(text).enumerate() {
        if let Some(name) = line_break
            && i > 0
        {
            press_named(name)?;
        }
        type_text(line)?;
    }
    Ok(())
}

pub fn has_line_break(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

/// The lines of a text, whichever way they are broken.
pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.trim_end_matches('\r'))
}

/// Why a text of several lines is not typed into a field.
pub fn one_line(kind: &str, name: &str) -> anyhow::Error {
    anyhow::Error::new(Refused(format!(
        "{kind} \"{name}\" may take one line only, and a new line there could send it: write the \
         text in one line"
    )))
}

fn framework(control: &IUIAutomationElement) -> String {
    unsafe { control.CurrentFrameworkId() }
        .map(|f| String::from_utf16_lossy(&f))
        .unwrap_or_default()
}

/// The control's Value pattern, when it can be written.
fn writable_value(control: &IUIAutomationElement) -> Option<IUIAutomationValuePattern> {
    unsafe {
        let p = control
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()?;
        (!p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true)).then_some(p)
    }
}

/// Puts `text` at the end of one of Windows' own text boxes (`Edit`, `RICHEDIT50W`, Notepad's
/// `RichEditD2DPT`, a .NET form's), with the messages every one of them takes. False when the
/// window is not one, does not answer, or has no more text than before (it is full), and for
/// several lines in a box of one, which would keep the first only. One that takes the text and
/// then answers late counts as done, as in `took`: another way would add it twice.
fn append(own: HWND, text: &str) -> bool {
    unsafe {
        if own.is_invalid() {
            return false;
        }
        let mut class = [0u16; 128];
        let n = GetClassNameW(own, &mut class).max(0) as usize;
        let edits = String::from_utf16_lossy(&class[..n])
            .to_lowercase()
            .contains("edit");
        let style = GetWindowLongW(own, GWL_STYLE);
        if !edits || style & ES_READONLY != 0 || (style & ES_MULTILINE == 0 && has_line_break(text))
        {
            return false;
        }
        let ask = |message: u32, w: usize, l: isize| {
            let mut answer = 0usize;
            let done = SendMessageTimeoutW(
                own,
                message,
                WPARAM(w),
                LPARAM(l),
                SMTO_ABORTIFHUNG,
                2000,
                Some(&mut answer),
            );
            (done.0 != 0).then_some(answer)
        };
        let Some(end) = ask(WM_GETTEXTLENGTH, 0, 0) else {
            return false;
        };
        let text: Vec<u16> = lines(text)
            .collect::<Vec<_>>()
            .join("\r\n")
            .encode_utf16()
            .chain([0])
            .collect();
        ask(EM_SETSEL, end, end as isize).is_some()
            && (ask(EM_REPLACESEL, 1, text.as_ptr() as isize).is_none()
                || ask(WM_GETTEXTLENGTH, 0, 0).is_none_or(|now| now > end))
    }
}

/// Gives a field the keyboard, to type into it. A web page's field gets the caret from a click,
/// the way a person gives it (the click also makes its window the one in front); other fields
/// from UI Automation.
fn focus_to_type(window: isize, control: &IUIAutomationElement, web: bool) -> Result<()> {
    unsafe {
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
    Ok(())
}

/// Whether `window` has the keyboard: it is the window in front.
fn has_focus(window: isize) -> bool {
    unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT).0 as isize == window }
}

/// How long a field takes to show the caret after a click or a focus.
pub const FOCUS_SETTLE: Duration = Duration::from_millis(150);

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

/// What Wayfinder's input carries in `dwExtraInfo`, for its own hooks: "WFND".
pub const OWN_INPUT: usize = 0x5746_4E44;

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
                dwExtraInfo: OWN_INPUT,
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

/// Presses a shortcut by its name, one of this module's own.
fn press_named(name: &str) -> Result<()> {
    press_shortcut(&shortcut(name).with_context(|| format!("no key is called {name}"))?)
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
                dwExtraInfo: OWN_INPUT,
                ..Default::default()
            },
        },
    }
}

/// Types text on the keyboard as a person would, into whatever has the keyboard focus, with the
/// guards `set_text` has for a field it is given.
pub fn type_keys(text: &str) -> Result<()> {
    let focus = crate::uia::focus_is_password().or_else(|| {
        // Between one window and the next Windows names no focus for a moment.
        std::thread::sleep(FOCUS_SETTLE);
        crate::uia::focus_is_password()
    });
    may_type_keys(focus, text)?;
    type_text(text)
}

/// Whether `text` may be typed where the keyboard focus is; `focus` says whether that is a
/// password field, when Windows can tell.
fn may_type_keys(focus: Option<bool>, text: &str) -> Result<()> {
    if has_line_break(text) {
        bail!(Refused(
            "a new line in keys is Enter, which can send: press it as its own step".into()
        ));
    }
    match focus {
        Some(false) => Ok(()),
        Some(true) => bail!(NO_PASSWORDS),
        None => bail!(Refused(
            "Windows does not say which control has the keyboard: click the field first".into()
        )),
    }
}

/// Whether a text field is named as one for a password: for a VM, whose agent may be of a
/// version that does not look at the field the keyboard is in.
pub fn names_a_password(kind: &str, name: &str) -> bool {
    let name = crate::apps::plain(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    matches!(kind, "edit" | "document")
        && words.iter().enumerate().any(|(i, w)| match *w {
            "password" | "passcode" | "passphrase" | "contraseña" | "pin" => true,
            // Not "palabra clave", a keyword.
            "clave" => i == 0 || !matches!(words[i - 1], "palabra" | "palabras"),
            _ => false,
        })
}

/// Types text as Unicode characters, whatever the keyboard layout.
fn type_text(text: &str) -> Result<()> {
    send(&typed(text))
}

/// The key events that type a text.
fn typed(text: &str) -> Vec<INPUT> {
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
                        dwExtraInfo: OWN_INPUT,
                        ..Default::default()
                    },
                },
            });
        }
    }
    inputs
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
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, ES_AUTOHSCROLL, ES_AUTOVSCROLL, GetWindowTextW,
        HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use windows::core::{HSTRING, w};

    /// A text box of Windows' own that no screen shows, holding `text`.
    fn text_box(style: i32, text: &str) -> HWND {
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                &HSTRING::from(text),
                WINDOW_STYLE(style as u32),
                0,
                0,
                100,
                100,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap()
        }
    }

    #[test]
    fn text_added_leaves_the_rest_as_it_was() {
        // Longer than what the model is ever shown of a field.
        let long = "- a line of notes\r\n".repeat(400);
        let note = text_box(ES_MULTILINE | ES_AUTOVSCROLL, &long);
        assert!(append(note, "- buy milk\n- eggs"));
        let mut now = vec![0u16; long.len() + 100];
        let n = unsafe { GetWindowTextW(note, &mut now) } as usize;
        let now = String::from_utf16_lossy(&now[..n]);
        assert_eq!(
            now.strip_prefix(&long),
            Some("- buy milk\r\n- eggs"),
            "{n} characters"
        );
        let locked = text_box(ES_AUTOHSCROLL | ES_READONLY, "fixed");
        assert!(!append(locked, "more"), "it takes no text");
        let subject = text_box(ES_AUTOHSCROLL, "Notes");
        assert!(
            !append(subject, " for today\nand tomorrow"),
            "one line only"
        );
        assert!(append(subject, " for today"));
        let full = text_box(ES_MULTILINE, &long);
        assert!(!append(full, "more"), "without room it says it did nothing");
        assert!(!append(HWND::default(), "more"), "no window of its own");
        for window in [note, locked, subject, full] {
            let _ = unsafe { DestroyWindow(window) };
        }
    }

    #[test]
    fn keys_are_never_typed_into_a_password_field() {
        assert!(may_type_keys(Some(false), "12*8=").is_ok());
        let why = |focus, text| may_type_keys(focus, text).unwrap_err();
        assert_eq!(why(Some(true), "hunter2").to_string(), NO_PASSWORDS);
        // Told to the model, which can go another way: nothing was typed.
        assert!(why(None, "hello").downcast_ref::<Refused>().is_some());
        assert!(
            why(Some(false), "hello\nthere")
                .downcast_ref::<Refused>()
                .is_some()
        );
    }

    #[test]
    fn a_password_field_is_known_by_its_name() {
        for name in [
            "Password",
            "Contraseña:",
            "Enter your PIN",
            "Clave de acceso",
        ] {
            assert!(names_a_password("edit", name), "{name}");
        }
        for name in ["Palabras clave", "Pinned note", "User name", ""] {
            assert!(!names_a_password("edit", name), "{name}");
        }
        assert!(!names_a_password("button", "Show password"));
    }

    #[test]
    fn a_line_break_is_typed_only_where_it_cannot_send() {
        assert_eq!(line_break(WEB, "edit", true), Some(SOFT_BREAK));
        assert_eq!(line_break(WEB, "edit", false), None);
        assert_eq!(line_break("WPF", "document", false), Some(SOFT_BREAK));
        assert_eq!(line_break("WPF", "edit", false), None);
        assert!(shortcut(SOFT_BREAK).is_some() && shortcut(TEXT_END).is_some());
        assert_eq!(
            lines("a\r\nb\n\nc").collect::<Vec<_>>(),
            ["a", "b", "", "c"]
        );
    }

    #[test]
    fn a_control_that_answers_late_is_not_used_again_in_another_way() {
        let failed = |code: u32| Err(windows::core::Error::from(HRESULT(code as i32)));
        assert!(took(Ok(())));
        assert!(took(failed(UIA_E_TIMEOUT)));
        assert!(!took(failed(0x8000_4001))); // E_NOTIMPL: the next way is tried
    }

    #[test]
    fn everything_sent_carries_wayfinders_mark() {
        let keys = [key(VK_RETURN, false), key(VK_RETURN, true)];
        for input in keys.iter().chain(&typed("ñ1")) {
            assert_eq!(input.r#type, INPUT_KEYBOARD);
            assert_eq!(unsafe { input.Anonymous.ki }.dwExtraInfo, OWN_INPUT);
        }
        assert_eq!(typed("ñ1").len(), 4);
        let click = mouse_at(10, 10, MOUSEEVENTF_LEFTDOWN);
        assert_eq!(unsafe { click.Anonymous.mi }.dwExtraInfo, OWN_INPUT);
    }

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

//! What Wayfinder draws on screen:
//!
//! - a **ring** around what it points at, pulsing for a moment so the eye finds it, with a short
//!   label next to it;
//! - a **status pill** under the window it is working on: "Listening…", "Thinking…", the answer.
//!
//! Both are layered windows: transparent per pixel, always on top, never focused and click-through
//! (`WS_EX_TRANSPARENT`), so they never get in the way of the mouse. They are also excluded from
//! screen capture (`WDA_EXCLUDEFROMCAPTURE`): Wayfinder's own screenshots, screen recordings
//! and screen sharing see the screen without them, so the model never reads its own ring back as
//! part of an app.
//!
//! The windows live on their own thread with its own message loop. Other threads send commands
//! through a channel and wake that thread with a thread message.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    HTTRANSPARENT, HWND_TOPMOST, KillTimer, MSG, PostThreadMessageW, RegisterClassExW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowDisplayAffinity,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WM_APP,
    WM_NCHITTEST, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::text::{Fonts, Pen, Weight};
use crate::uia::Rect;

const ACCENT: [u8; 4] = [255, 61, 127, 255];
const RING_SHADOW: [u8; 4] = [0, 0, 0, 110];
const RING_TINT: [u8; 4] = [255, 61, 127, 26];
const PANEL: [u8; 4] = [18, 18, 24, 236];
const PANEL_EDGE: [u8; 4] = [255, 255, 255, 34];
const TEXT: [u8; 4] = [255, 255, 255, 245];

/// How long the ring pulses after it appears, and the length of one pulse.
const PULSE_SECONDS: f32 = 1.8;
const PULSE_PERIOD: f32 = 0.6;
const FRAME_MS: u32 = 33;
/// The most drawings on screen at once (a tour, or answers kept side by side).
const MAX_MARKS: usize = 6;
/// How long kept drawings stay, unless cleared first.
const PINNED_SECONDS: f32 = 120.0;
/// How long Wayfinder's cursor stays where it arrived, unless it moves on.
const CURSOR_REST: Duration = Duration::from_millis(2500);

/// What the ring goes around.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    /// An element's rectangle, from the accessibility tree.
    Area(Rect),
    /// A point, from the model looking at a screenshot.
    Spot { x: i32, y: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Listening,
    Loading,
    Thinking,
    Answer,
    Error,
    /// "Do it" is carrying out a step.
    Acting,
    /// Waiting for the user: a risky step to do themselves, or a pause.
    Confirm,
}

impl Status {
    fn color(self, accent: [u8; 4]) -> [u8; 4] {
        match self {
            Status::Listening | Status::Error => [255, 77, 77, 255],
            Status::Loading => [138, 160, 255, 255],
            Status::Thinking => [255, 176, 32, 255],
            Status::Answer => accent,
            Status::Acting => [64, 200, 170, 255],
            Status::Confirm => [255, 120, 40, 255],
        }
    }
    fn animated(self) -> bool {
        matches!(
            self,
            Status::Listening | Status::Loading | Status::Thinking | Status::Acting
        )
    }
}

pub struct Options {
    /// How long the ring stays on screen.
    pub point_seconds: f32,
    /// Lets screenshots and screen recordings see the overlay: only for recording demos.
    pub visible_to_capture: bool,
    /// The color of the rings, labels and answers (the `accent` setting), instead of the default.
    pub accent: Option<[u8; 3]>,
}

/// A color written as `#RRGGBB` (or `RRGGBB`).
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

enum Command {
    Point {
        mark: Mark,
        label: String,
        /// Added next to the drawings already shown, numbered, instead of replacing them.
        keep: bool,
    },
    /// Takes the drawings off the screen, leaving the status pill.
    Clear,
    Glide {
        x: i32,
        y: i32,
        over: Duration,
    },
    Status {
        status: Status,
        text: String,
        anchor: Option<Rect>,
    },
    Hide,
    QuitWhenIdle,
    Quit,
}

pub struct Overlay {
    tx: Sender<Command>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Overlay {
    pub fn start(options: Options) -> Result<Self> {
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let thread =
            std::thread::Builder::new()
                .name("overlay".into())
                .spawn(move || match Ui::new(&options) {
                    Ok(mut ui) => {
                        let _ = ready_tx.send(Ok(unsafe { GetCurrentThreadId() }));
                        ui.run(&rx);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                })?;
        let thread_id = ready_rx
            .recv()
            .context("the overlay thread did not start")??;
        Ok(Self {
            tx,
            thread_id,
            thread: Some(thread),
        })
    }

    /// Draws the ring around `mark`, with `label` next to it. It replaces any drawing shown.
    pub fn point(&self, mark: Mark, label: &str) {
        self.send(Command::Point {
            mark,
            label: label.to_string(),
            keep: false,
        });
    }

    /// Adds a numbered ring around `mark`, next to the drawings already shown (up to six; the
    /// oldest goes first). They stay two minutes, or until cleared.
    pub fn mark(&self, mark: Mark, label: &str) {
        self.send(Command::Point {
            mark,
            label: label.to_string(),
            keep: true,
        });
    }

    /// Moves Wayfinder's own cursor to `(x, y)` (screen pixels) over `over`, from where it is,
    /// or from the mouse pointer when it is not shown: what a task is about to use, seen coming.
    /// It is only drawn: the real pointer does not move.
    pub fn glide(&self, x: i32, y: i32, over: Duration) {
        self.send(Command::Glide { x, y, over });
    }

    /// Takes every drawing off the screen ("clear the drawings").
    pub fn clear_marks(&self) {
        self.send(Command::Clear);
    }

    /// Shows the status pill under `anchor` (the window being worked on), or at the bottom of the
    /// screen. Listening, Loading and Thinking stay until replaced; Answer and Error hide by
    /// themselves after a time that grows with the text.
    pub fn status(&self, status: Status, text: &str, anchor: Option<Rect>) {
        self.send(Command::Status {
            status,
            text: text.to_string(),
            anchor,
        });
    }

    /// Takes everything off the screen.
    pub fn hide(&self) {
        self.send(Command::Hide);
    }

    /// A handle another thread can use to take everything off the screen (Esc, while the thread
    /// that owns the overlay is waiting for the model).
    pub fn remote(&self) -> Remote {
        Remote {
            tx: self.tx.clone(),
            thread_id: self.thread_id,
        }
    }

    /// Waits until nothing is left on screen, then closes the overlay.
    pub fn finish(mut self) {
        self.send(Command::QuitWhenIdle);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn send(&self, command: Command) {
        if self.tx.send(command).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[derive(Clone)]
pub struct Remote {
    tx: Sender<Command>,
    thread_id: u32,
}

impl Remote {
    pub fn hide(&self) {
        if self.tx.send(Command::Hide).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.send(Command::Quit);
            let _ = thread.join();
        }
    }
}

struct PointState {
    mark: Mark,
    label: String,
    since: Instant,
    until: Instant,
    settled: bool,
    /// Which of the ring layers draws it.
    layer: usize,
    /// Its number, for drawings kept side by side.
    number: Option<usize>,
}

struct PillState {
    status: Status,
    text: String,
    anchor: Option<Rect>,
    since: Instant,
    until: Option<Instant>,
}

struct Ui {
    fonts: Fonts,
    point_seconds: f32,
    accent: [u8; 4],
    rings: Vec<Layer>,
    pill: Layer,
    points: Vec<PointState>,
    /// The number the next kept drawing gets.
    next_number: usize,
    pill_state: Option<PillState>,
    cursor: Layer,
    cursor_state: Option<CursorState>,
    timer: usize,
    quit_when_idle: bool,
}

/// Wayfinder's cursor on its way from `from` to `to`, both screen pixels.
struct CursorState {
    from: (f32, f32),
    to: (f32, f32),
    since: Instant,
    over: Duration,
    /// Where it was last drawn.
    at: (f32, f32),
    arrived: bool,
    until: Instant,
}

impl CursorState {
    /// Where it is now: eased in and out along the way.
    fn now(&self) -> (f32, f32) {
        let t = if self.over.is_zero() {
            1.0
        } else {
            (self.since.elapsed().as_secs_f32() / self.over.as_secs_f32()).min(1.0)
        };
        let e = ease(t);
        (
            self.from.0 + (self.to.0 - self.from.0) * e,
            self.from.1 + (self.to.1 - self.from.1) * e,
        )
    }
}

/// Smooth start and stop over `t` from 0 to 1.
fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

struct Layer {
    hwnd: HWND,
    visible: bool,
}

impl Layer {
    fn present(&mut self, pixmap: &Pixmap, left: i32, top: i32) {
        if let Err(e) = present(self.hwnd, pixmap, left, top) {
            log::warn!("overlay: {e:#}");
            return;
        }
        if !self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
            self.visible = true;
        }
    }

    fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }
}

impl Ui {
    fn new(options: &Options) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = w!("WayfinderOverlay");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                bail!("could not register the overlay window class");
            }
            let make = || -> Result<Layer> {
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE,
                    class,
                    w!("Wayfinder"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )?;
                if !options.visible_to_capture
                    && let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
                {
                    log::warn!("the overlay could not be hidden from screen capture: {e}");
                }
                Ok(Layer {
                    hwnd,
                    visible: false,
                })
            };
            let mut rings = Vec::with_capacity(MAX_MARKS);
            for _ in 0..MAX_MARKS {
                rings.push(make()?);
            }
            let accent = options
                .accent
                .map(|[r, g, b]| [r, g, b, 255])
                .unwrap_or(ACCENT);
            Ok(Self {
                fonts: Fonts::load(),
                point_seconds: options.point_seconds.max(1.0),
                accent,
                rings,
                pill: make()?,
                points: Vec::new(),
                next_number: 1,
                pill_state: None,
                cursor: make()?,
                cursor_state: None,
                timer: 0,
                quit_when_idle: false,
            })
        }
    }

    fn run(&mut self, rx: &Receiver<Command>) {
        let mut msg = MSG::default();
        loop {
            if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
                return;
            }
            if msg.hwnd.is_invalid() {
                match msg.message {
                    WM_APP => {
                        while let Ok(command) = rx.try_recv() {
                            if !self.apply(command) {
                                return;
                            }
                        }
                    }
                    WM_TIMER => self.tick(),
                    _ => {}
                }
                if self.quit_when_idle
                    && self.points.is_empty()
                    && self.pill_state.is_none()
                    && self.cursor_state.is_none()
                {
                    return;
                }
            }
            unsafe {
                DispatchMessageW(&msg);
            }
        }
    }

    fn apply(&mut self, command: Command) -> bool {
        let now = Instant::now();
        match command {
            Command::Point { mark, label, keep } => {
                if !keep {
                    self.clear_points();
                }
                // A free layer, or the oldest drawing's.
                let layer = match (0..MAX_MARKS).find(|l| self.points.iter().all(|p| p.layer != *l))
                {
                    Some(l) => l,
                    None => {
                        let oldest = self.points.remove(0);
                        self.rings[oldest.layer].hide();
                        oldest.layer
                    }
                };
                let (number, seconds) = if keep {
                    self.next_number += 1;
                    (Some(self.next_number - 1), PINNED_SECONDS)
                } else {
                    (None, self.point_seconds)
                };
                self.points.push(PointState {
                    mark,
                    label,
                    since: now,
                    until: now + Duration::from_secs_f32(seconds),
                    settled: false,
                    layer,
                    number,
                });
                self.draw_point(self.points.len() - 1);
            }
            Command::Clear => {
                self.clear_points();
                self.hide_cursor();
            }
            Command::Glide { x, y, over } => {
                let from = match &self.cursor_state {
                    Some(c) => c.at,
                    None => {
                        let mut p = POINT::default();
                        match unsafe { GetCursorPos(&mut p) } {
                            Ok(()) => (p.x as f32, p.y as f32),
                            Err(_) => (x as f32, y as f32),
                        }
                    }
                };
                self.cursor_state = Some(CursorState {
                    from,
                    to: (x as f32, y as f32),
                    since: now,
                    over,
                    at: from,
                    arrived: false,
                    until: now + over + CURSOR_REST,
                });
                self.draw_cursor();
            }
            Command::Status {
                status,
                text,
                anchor,
            } => {
                let until = (!status.animated()).then(|| now + reading_time(&text));
                self.pill_state = Some(PillState {
                    status,
                    text,
                    anchor,
                    since: now,
                    until,
                });
                self.draw_pill();
            }
            Command::Hide => {
                self.clear_points();
                self.hide_cursor();
                self.pill_state = None;
                self.pill.hide();
            }
            Command::QuitWhenIdle => self.quit_when_idle = true,
            Command::Quit => return false,
        }
        self.update_timer();
        true
    }

    fn hide_cursor(&mut self) {
        self.cursor_state = None;
        self.cursor.hide();
    }

    /// Draws Wayfinder's cursor where it is now: an arrow in the accent color, its tip on the spot.
    fn draw_cursor(&mut self) {
        let Some(state) = &mut self.cursor_state else {
            return;
        };
        let (x, y) = state.now();
        state.at = (x, y);
        state.arrived = state.since.elapsed() >= state.over;
        let spot = Rect {
            left: x as i32,
            top: y as i32,
            right: x as i32 + 1,
            bottom: y as i32 + 1,
        };
        let s = monitor_for(&spot).scale * 1.25;
        let size = (30.0 * s).ceil() as u32;
        let Some(mut pixmap) = Pixmap::new(size, size) else {
            return;
        };
        let pad = 3.0 * s;
        let mut pb = PathBuilder::new();
        let shape = [
            (0.0, 0.0),
            (0.0, 17.0),
            (4.5, 13.0),
            (7.5, 20.0),
            (10.5, 18.8),
            (7.5, 12.2),
            (13.0, 12.2),
        ];
        for (i, (px, py)) in shape.iter().enumerate() {
            let (px, py) = (pad + px * s, pad + py * s);
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        pb.close();
        if let Some(path) = pb.finish() {
            stroke(&mut pixmap, &path, RING_SHADOW, 4.0 * s);
            fill(&mut pixmap, &path, self.accent);
            stroke(&mut pixmap, &path, TEXT, 1.4 * s);
        }
        let (left, top) = ((x - pad).round() as i32, (y - pad).round() as i32);
        self.cursor.present(&pixmap, left, top);
    }

    fn clear_points(&mut self) {
        for p in self.points.drain(..) {
            self.rings[p.layer].hide();
        }
        self.next_number = 1;
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if let Some(c) = &self.cursor_state {
            if now >= c.until {
                self.hide_cursor();
            } else if !c.arrived {
                self.draw_cursor();
            }
        }
        let mut i = 0;
        while i < self.points.len() {
            let point = &mut self.points[i];
            if now >= point.until {
                let gone = self.points.remove(i);
                self.rings[gone.layer].hide();
                continue;
            }
            if !point.settled {
                // Pulse frames, then one last frame at rest.
                point.settled = point.since.elapsed().as_secs_f32() >= PULSE_SECONDS;
                self.draw_point(i);
            }
            i += 1;
        }
        if self.points.is_empty() {
            self.next_number = 1;
        }
        if let Some(pill) = &self.pill_state {
            if pill.until.is_some_and(|until| now >= until) {
                self.pill_state = None;
                self.pill.hide();
            } else if pill.status.animated() {
                self.draw_pill();
            }
        }
        self.update_timer();
    }

    /// Frames run only while something is on screen.
    fn update_timer(&mut self) {
        let busy =
            !self.points.is_empty() || self.pill_state.is_some() || self.cursor_state.is_some();
        unsafe {
            if busy && self.timer == 0 {
                self.timer = SetTimer(None, 0, FRAME_MS, None);
            } else if !busy && self.timer != 0 {
                let _ = KillTimer(None, self.timer);
                self.timer = 0;
            }
        }
    }

    fn draw_point(&mut self, index: usize) {
        let Some(point) = self.points.get(index) else {
            return;
        };
        let accent = self.accent;
        let target = point.mark;
        let around = match target {
            Mark::Area(r) => r,
            Mark::Spot { x, y } => Rect {
                left: x - 1,
                top: y - 1,
                right: x + 1,
                bottom: y + 1,
            },
        };
        let monitor = monitor_for(&around);
        let s = monitor.scale;
        let target = match target {
            Mark::Area(r) => r,
            Mark::Spot { x, y } => {
                let r = (14.0 * s) as i32;
                Rect {
                    left: x - r,
                    top: y - r,
                    right: x + r,
                    bottom: y + r,
                }
            }
        };
        let pad = (6.0 * s) as i32;
        let ring = Rect {
            left: target.left - pad,
            top: target.top - pad,
            right: target.right + pad,
            bottom: target.bottom + pad,
        };
        let radius = match point.mark {
            Mark::Area(_) => 8.0 * s,
            Mark::Spot { .. } => ring.width() as f32 / 2.0,
        };

        let label_px = 16.0 * s;
        let lines = self
            .fonts
            .wrap(&point.label, Weight::Semibold, label_px, 300.0 * s, 2);
        let line_h = self.fonts.line_height(Weight::Semibold, label_px);
        let (pad_x, pad_y) = (12.0 * s, 6.0 * s);
        let text_w = lines
            .iter()
            .map(|l| self.fonts.width(l, Weight::Semibold, label_px))
            .fold(0.0, f32::max);
        let has_label = !lines.is_empty() && self.fonts.has_text();
        let label_size = (
            (text_w + 2.0 * pad_x).ceil() as i32,
            (lines.len() as f32 * line_h + 2.0 * pad_y).ceil() as i32,
        );
        let label = place_label(&ring, label_size, &monitor.work, (8.0 * s) as i32);

        let grow = 16.0 * s;
        let margin = (grow + 6.0 * s).ceil() as i32;
        let mut bounds = Rect {
            left: ring.left - margin,
            top: ring.top - margin,
            right: ring.right + margin,
            bottom: ring.bottom + margin,
        };
        if has_label {
            bounds = union(&bounds, &label);
        }
        let Some(mut pixmap) = Pixmap::new(bounds.width() as u32, bounds.height() as u32) else {
            return;
        };
        let (ox, oy) = (bounds.left as f32, bounds.top as f32);
        let (rx, ry, rw, rh) = (
            ring.left as f32 - ox,
            ring.top as f32 - oy,
            ring.width() as f32,
            ring.height() as f32,
        );

        let t = point.since.elapsed().as_secs_f32();
        if t < PULSE_SECONDS {
            let phase = (t / PULSE_PERIOD).fract();
            let g = phase * grow;
            let alpha = ((1.0 - phase) * 235.0) as u8;
            if let Some(path) = rounded(rx - g, ry - g, rw + 2.0 * g, rh + 2.0 * g, radius + g) {
                stroke(
                    &mut pixmap,
                    &path,
                    [accent[0], accent[1], accent[2], alpha],
                    3.0 * s,
                );
            }
        }
        if let Some(path) = rounded(rx, ry, rw, rh, radius) {
            fill(
                &mut pixmap,
                &path,
                [accent[0], accent[1], accent[2], RING_TINT[3]],
            );
            stroke(&mut pixmap, &path, RING_SHADOW, 7.0 * s);
            stroke(&mut pixmap, &path, accent, 3.0 * s);
        }
        // Drawings kept side by side are numbered, on the ring's top-left corner.
        if let Some(n) = point.number
            && self.fonts.has_text()
        {
            let r = 11.0 * s;
            if let Some(path) = rounded(rx - r, ry - r, 2.0 * r, 2.0 * r, r) {
                fill(&mut pixmap, &path, accent);
                stroke(&mut pixmap, &path, RING_SHADOW, 1.5 * s);
            }
            let text = n.to_string();
            let px = 13.0 * s;
            let w = self.fonts.width(&text, Weight::Semibold, px);
            let ascent = self.fonts.ascent(Weight::Semibold, px);
            let pen = Pen {
                weight: Weight::Semibold,
                px,
                rgba: TEXT,
            };
            self.fonts.draw(
                &mut pixmap,
                &text,
                &pen,
                rx - w / 2.0,
                ry + ascent / 2.0 - 1.0 * s,
            );
        }

        if has_label {
            let (lx, ly) = (label.left as f32 - ox, label.top as f32 - oy);
            if let Some(path) =
                rounded(lx, ly, label.width() as f32, label.height() as f32, 7.0 * s)
            {
                fill(&mut pixmap, &path, PANEL);
                stroke(&mut pixmap, &path, accent, 1.5 * s);
            }
            let ascent = self.fonts.ascent(Weight::Semibold, label_px);
            for (i, line) in lines.iter().enumerate() {
                let baseline = ly + pad_y + ascent + i as f32 * line_h;
                let pen = Pen {
                    weight: Weight::Semibold,
                    px: label_px,
                    rgba: TEXT,
                };
                self.fonts
                    .draw(&mut pixmap, line, &pen, lx + pad_x, baseline);
            }
        }
        let layer = point.layer;
        self.rings[layer].present(&pixmap, bounds.left, bounds.top);
    }

    fn draw_pill(&mut self) {
        let Some(pill) = &self.pill_state else { return };
        let monitor = monitor_for(&pill.anchor.unwrap_or(Rect {
            left: 0,
            top: 0,
            right: 1,
            bottom: 1,
        }));
        let s = monitor.scale;
        let px = 15.0 * s;
        let line_h = self.fonts.line_height(Weight::Regular, px);
        let lines = self
            .fonts
            .wrap(&pill.text, Weight::Regular, px, 560.0 * s, 8);
        let text_w = lines
            .iter()
            .map(|l| self.fonts.width(l, Weight::Regular, px))
            .fold(0.0, f32::max);
        let (pad_x, pad_y, dot, gap) = (16.0 * s, 10.0 * s, 10.0 * s, 10.0 * s);
        let text_h = (lines.len().max(1) as f32 * line_h).max(dot);
        let size = (
            (pad_x + dot + gap + text_w + pad_x).ceil() as i32,
            (text_h + 2.0 * pad_y).ceil() as i32,
        );
        let place = place_pill(size, pill.anchor.as_ref(), &monitor.work, (10.0 * s) as i32);
        let Some(mut pixmap) = Pixmap::new(size.0 as u32, size.1 as u32) else {
            return;
        };
        let (w, h) = (size.0 as f32, size.1 as f32);
        if let Some(path) = rounded(0.5, 0.5, w - 1.0, h - 1.0, (h / 2.0).min(20.0 * s)) {
            fill(&mut pixmap, &path, PANEL);
            stroke(&mut pixmap, &path, PANEL_EDGE, 1.0 * s);
        }
        let mut color = pill.status.color(self.accent);
        if pill.status.animated() {
            let t = pill.since.elapsed().as_secs_f32();
            let wave = 0.5 + 0.5 * (t * std::f32::consts::TAU / 1.1).sin();
            color[3] = (255.0 * (0.35 + 0.65 * wave)) as u8;
        }
        let dot_cy = pad_y + line_h / 2.0;
        if let Some(path) = PathBuilder::from_circle(pad_x + dot / 2.0, dot_cy, dot / 2.0) {
            fill(&mut pixmap, &path, color);
        }
        let ascent = self.fonts.ascent(Weight::Regular, px);
        for (i, line) in lines.iter().enumerate() {
            let baseline = pad_y + ascent + i as f32 * line_h;
            let pen = Pen {
                weight: Weight::Regular,
                px,
                rgba: TEXT,
            };
            self.fonts
                .draw(&mut pixmap, line, &pen, pad_x + dot + gap, baseline);
        }
        self.pill.present(&pixmap, place.left, place.top);
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        unsafe {
            if self.timer != 0 {
                let _ = KillTimer(None, self.timer);
            }
            for ring in &self.rings {
                let _ = DestroyWindow(ring.hwnd);
            }
            let _ = DestroyWindow(self.cursor.hwnd);
            let _ = DestroyWindow(self.pill.hwnd);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// How long an answer stays on screen: enough to read it.
fn reading_time(text: &str) -> Duration {
    Duration::from_secs_f32((2.5 + text.chars().count() as f32 * 0.06).clamp(4.0, 15.0))
}

struct Monitor {
    work: Rect,
    scale: f32,
}

/// The work area (the screen minus the taskbar) and the scale of the monitor showing `rect`.
fn monitor_for(rect: &Rect) -> Monitor {
    unsafe {
        let r = RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
        let monitor = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        Monitor {
            work: info.rcWork.into(),
            scale: dpi_x.max(96) as f32 / 96.0,
        }
    }
}

fn union(a: &Rect, b: &Rect) -> Rect {
    Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// The label goes under the ring, aligned to its left edge; above it when there is no room
/// below; inside its top edge when there is room for neither. It always stays on the monitor.
pub fn place_label(ring: &Rect, (w, h): (i32, i32), work: &Rect, gap: i32) -> Rect {
    let edge = 4;
    let x = ring.left.min(work.right - w - edge).max(work.left + edge);
    let below = ring.bottom + gap;
    let above = ring.top - gap - h;
    let y = if below + h <= work.bottom - edge {
        below
    } else if above >= work.top + edge {
        above
    } else {
        (ring.top + gap).clamp(
            work.top + edge,
            (work.bottom - h - edge).max(work.top + edge),
        )
    };
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// The pill goes centred under the window it is about; inside the window's bottom edge when the
/// window reaches the bottom of the screen; at the bottom of the screen when there is no window.
pub fn place_pill((w, h): (i32, i32), anchor: Option<&Rect>, work: &Rect, gap: i32) -> Rect {
    let edge = 4;
    let (cx, y) = match anchor {
        Some(a) if !a.is_empty() => {
            let below = a.bottom + gap;
            let y = if below + h <= work.bottom - edge {
                below
            } else {
                a.bottom - gap - h
            };
            ((a.left + a.right) / 2, y)
        }
        _ => ((work.left + work.right) / 2, work.bottom - h - 3 * gap),
    };
    let x = (cx - w / 2)
        .min(work.right - w - edge)
        .max(work.left + edge);
    let y = y.min(work.bottom - h - edge).max(work.top + edge);
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let k = 0.552_284_8 * r; // control-point distance for a quarter circle
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn paint(rgba: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    paint
}

fn fill(pixmap: &mut Pixmap, path: &Path, rgba: [u8; 4]) {
    pixmap.fill_path(
        path,
        &paint(rgba),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn stroke(pixmap: &mut Pixmap, path: &Path, rgba: [u8; 4], width: f32) {
    let stroke = Stroke {
        width,
        ..Default::default()
    };
    pixmap.stroke_path(path, &paint(rgba), &stroke, Transform::identity(), None);
}

/// Puts a premultiplied RGBA pixmap on a layered window at (left, top).
fn present(hwnd: HWND, pixmap: &Pixmap, left: i32, top: i32) -> Result<()> {
    let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // rows top to bottom
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let result = (|| -> Result<()> {
            let bitmap = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .context("CreateDIBSection")?;
            let previous = SelectObject(memory, bitmap.into());
            // Windows wants premultiplied BGRA; tiny-skia gives premultiplied RGBA.
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(pixmap.data().as_chunks::<4>().0)
            {
                *d = [s[2], s[1], s[0], s[3]];
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let updated = UpdateLayeredWindow(
                hwnd,
                Some(screen),
                Some(&POINT { x: left, y: top }),
                Some(&SIZE { cx: w, cy: h }),
                Some(memory),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            updated.context("UpdateLayeredWindow")
        })();
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_eases_from_start_to_end() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((ease(0.5) - 0.5).abs() < 1e-6);
        assert!(ease(0.1) < 0.1 && ease(0.9) > 0.9, "slow at both ends");
        let c = CursorState {
            from: (0.0, 0.0),
            to: (100.0, 50.0),
            since: Instant::now(),
            over: Duration::ZERO,
            at: (0.0, 0.0),
            arrived: false,
            until: Instant::now(),
        };
        assert_eq!(c.now(), (100.0, 50.0), "no time: it jumps");
    }

    #[test]
    fn colors_are_read_as_hex() {
        assert_eq!(parse_color("#FF3D7F"), Some([255, 61, 127]));
        assert_eq!(parse_color("40c8aa"), Some([64, 200, 170]));
        assert_eq!(parse_color(""), None);
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#GG0000"), None);
    }

    const WORK: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    #[test]
    fn the_label_goes_under_the_ring_or_above_it_near_the_bottom() {
        let ring = Rect {
            left: 100,
            top: 100,
            right: 200,
            bottom: 140,
        };
        assert_eq!(
            place_label(&ring, (120, 30), &WORK, 8),
            Rect {
                left: 100,
                top: 148,
                right: 220,
                bottom: 178
            }
        );
        let low = Rect {
            left: 100,
            top: 990,
            right: 200,
            bottom: 1030,
        };
        assert_eq!(place_label(&low, (120, 30), &WORK, 8).bottom, 982);
    }

    #[test]
    fn the_label_stays_on_the_monitor_at_the_right_edge() {
        let ring = Rect {
            left: 1880,
            top: 100,
            right: 1915,
            bottom: 130,
        };
        let label = place_label(&ring, (200, 30), &WORK, 8);
        assert_eq!(label.right, 1916);
    }

    #[test]
    fn the_pill_goes_under_the_window_or_inside_it_at_the_bottom() {
        let window = Rect {
            left: 200,
            top: 100,
            right: 800,
            bottom: 700,
        };
        let pill = place_pill((300, 40), Some(&window), &WORK, 10);
        assert_eq!(
            pill,
            Rect {
                left: 350,
                top: 710,
                right: 650,
                bottom: 750
            }
        );
        let tall = Rect {
            left: 200,
            top: 0,
            right: 800,
            bottom: 1040,
        };
        assert_eq!(place_pill((300, 40), Some(&tall), &WORK, 10).bottom, 1030);
        let none = place_pill((300, 40), None, &WORK, 10);
        assert_eq!((none.left, none.bottom), (810, 1010));
    }

    #[test]
    fn answers_stay_long_enough_to_read() {
        assert_eq!(reading_time("Ok"), Duration::from_secs(4));
        assert_eq!(reading_time(&"x".repeat(1000)), Duration::from_secs(15));
    }
}

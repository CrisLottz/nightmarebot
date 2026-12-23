//! Wayfinder: a local voice agent for the Windows desktop.
//!
//! Two programs share this library:
//! - `wayfinder.exe`, the resident app: tray icon, hotkey, voice ([`app`]);
//! - `wayfinder-cli.exe`, the same pipeline driven from a terminal, for testing and measuring;
//! - `wayfinder-guest.exe`, which runs inside a Hyper-V VM so Wayfinder can read and use the VM's
//!   windows ([`guest`]).

pub mod act;
pub mod agent;
pub mod app;
pub mod apps;
pub mod audio;
pub mod autostart;
pub mod brain;
pub mod cancel;
pub mod capture;
pub mod claude;
pub mod clipboard;
pub mod clock;
pub mod config;
pub mod conversation;
pub mod endpoint;
pub mod glass;
pub mod guest;
pub mod icon;
pub mod install;
pub mod intent;
pub mod journal;
pub mod lessons;
pub mod local_http;
pub mod logged;
pub mod media;
pub mod occupied;
pub mod overlay;
pub mod preferences;
pub mod quieter;
pub mod routines;
pub mod screen;
pub mod servers;
pub mod settings;
pub mod settings_window;
pub mod setup;
pub mod speech;
pub mod strings;
#[cfg(test)]
mod stub;
pub mod talk;
pub mod teach;
pub mod text;
pub mod timers;
pub mod tts;
pub mod uia;
pub mod updates;
pub mod voice;
pub mod wake;
pub mod window_commands;

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Physical pixels everywhere: UI Automation rectangles, screenshots and the overlay agree.
pub fn dpi_aware() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

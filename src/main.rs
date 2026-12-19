//! `wayfinder.exe`: the resident app. No console window; it logs to
//! `%LOCALAPPDATA%\wayfinder\logs\wayfinder.log`.
//!
//! `wayfinder.exe --quit` closes the running one, as its menu's Quit does;
//! `wayfinder.exe --config <path>` uses another settings file.

#![windows_subsystem = "windows"]

use std::fs::{File, OpenOptions};
use std::io::Write;

use wayfinder::config;

/// Past this size the log starts again, keeping the previous one as `wayfinder.old.log`.
const LOG_LIMIT: u64 = 2 * 1024 * 1024;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--quit") {
        wayfinder::app::quit_running();
        return;
    }
    let log = open_log();
    let mut logger =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    logger.format_timestamp_millis();
    if let Some(file) = log {
        logger.target(env_logger::Target::Pipe(Box::new(file)));
    }
    logger.init();
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));
    wayfinder::dpi_aware();

    let mut args = std::env::args().skip(1);
    let config_path = match (args.next().as_deref(), args.next()) {
        (Some("--config"), Some(path)) => Ok(path.into()),
        _ => config::default_path(),
    };
    let result = config_path.and_then(wayfinder::app::run);
    if let Err(e) = result {
        log::error!("{e:#}");
        let text = windows::core::HSTRING::from(format!("{e:#}"));
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                None,
                &text,
                windows::core::w!("Wayfinder"),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}

fn open_log() -> Option<File> {
    let dir = config::data_dir().ok()?.join("logs");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("wayfinder.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(&path, dir.join("wayfinder.old.log"));
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let _ = writeln!(file);
    Some(file)
}

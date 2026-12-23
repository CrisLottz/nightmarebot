//! `wayfinder-guest.exe`: runs inside a Hyper-V VM, in the signed-in user's session, so Wayfinder
//! on the host can read and use the VM's windows (see `wayfinder::guest`). It has no window; it
//! logs to `%LOCALAPPDATA%\wayfinder\logs\guest.log`.
//!
//! - `wayfinder-guest.exe`: connects to Wayfinder on the host and answers it; while the host's
//!   Wayfinder is not there, it tries again every second.
//! - `--install`: copies itself to `%LOCALAPPDATA%\wayfinder\guest\`, has Windows start it at
//!   sign-in for this user (no administrator needed), and starts it. `--uninstall` undoes that.
//! - `--quit`: closes the running one.
//! - `--loopback`: connects to Wayfinder on this same PC, for testing.

#![windows_subsystem = "windows"]

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MessageBoxW};
use windows::core::{HSTRING, w};

use wayfinder::{autostart, config, guest};

/// The value under the user's `Run` key.
const AUTOSTART: &str = "Wayfinder guest";
const LOG_LIMIT: u64 = 1024 * 1024;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let result = match arg.as_str() {
        "--quit" => {
            quit_running();
            Ok(())
        }
        "--install" => install(),
        "--uninstall" => uninstall(),
        "" | "--loopback" => {
            run(arg == "--loopback");
            Ok(())
        }
        other => Err(anyhow::anyhow!(
            "unknown option {other:?}: use --install, --uninstall, --quit or nothing"
        )),
    };
    if let Err(e) = result {
        message(&format!("{e:#}"), true);
        std::process::exit(1);
    }
}

fn run(loopback: bool) {
    // One agent per user session.
    let Ok(_instance) = (unsafe { CreateMutexW(None, true, w!("Local\\Wayfinder.Guest")) }) else {
        return;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    let mut logger =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    logger.format_timestamp_millis();
    if let Some(file) = open_log() {
        logger.target(env_logger::Target::Pipe(Box::new(file)));
    }
    logger.init();
    std::panic::set_hook(Box::new(|info| {
        log::error!("{}", wayfinder::logged::panic(info))
    }));
    wayfinder::dpi_aware();

    // `--quit` (or `--install` of a newer copy) sets this event.
    if let Ok(event) = unsafe { CreateEventW(None, true, false, w!("Local\\Wayfinder.GuestQuit")) }
    {
        let event = event.0 as isize;
        std::thread::spawn(move || {
            unsafe {
                WaitForSingleObject(
                    windows::Win32::Foundation::HANDLE(event as *mut _),
                    INFINITE,
                );
            }
            log::info!("asked to quit");
            std::process::exit(0);
        });
    }
    log::info!("Wayfinder guest agent {}", env!("CARGO_PKG_VERSION"));
    guest::serve(loopback, &|wait| {
        std::thread::sleep(wait);
        false
    });
}

fn quit_running() {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\Wayfinder.GuestQuit")) {
            let _ = SetEvent(event);
        }
    }
}

fn installed_path() -> Result<PathBuf> {
    Ok(config::data_dir()?
        .join("guest")
        .join("wayfinder-guest.exe"))
}

fn install() -> Result<()> {
    let target = installed_path()?;
    let here = std::env::current_exe()?;
    if !same_file(&here, &target) {
        quit_running();
        std::thread::sleep(Duration::from_millis(500));
        std::fs::create_dir_all(target.parent().expect("a folder"))?;
        std::fs::copy(&here, &target)
            .with_context(|| format!("copying to {}", target.display()))?;
    }
    autostart::set_named(AUTOSTART, Some(format!("\"{}\"", target.display())))?;
    std::process::Command::new(&target)
        .spawn()
        .with_context(|| format!("starting {}", target.display()))?;
    message(
        &format!(
            "The Wayfinder guest agent is installed in {} and starts when you sign in. It is \
             running now.",
            target.display()
        ),
        false,
    );
    Ok(())
}

fn uninstall() -> Result<()> {
    quit_running();
    autostart::set_named(AUTOSTART, None)?;
    std::thread::sleep(Duration::from_millis(500));
    let target = installed_path()?;
    if target.exists() && !same_file(&std::env::current_exe()?, &target) {
        std::fs::remove_file(&target).with_context(|| format!("removing {}", target.display()))?;
    }
    message("The Wayfinder guest agent is removed.", false);
    Ok(())
}

fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn message(text: &str, error: bool) {
    let text = HSTRING::from(text);
    unsafe {
        MessageBoxW(
            None,
            &text,
            w!("Wayfinder guest agent"),
            if error {
                MB_ICONERROR
            } else {
                MB_ICONINFORMATION
            },
        );
    }
}

fn open_log() -> Option<File> {
    let dir = config::data_dir().ok()?.join("logs");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("guest.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(&path, dir.join("guest.old.log"));
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let _ = writeln!(file);
    Some(file)
}

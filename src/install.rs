//! `wayfinder.exe --install`: copies the programs to `%LOCALAPPDATA%\wayfinder\app\`, puts a
//! Wayfinder shortcut on the desktop and in the Start menu, and starts it, so it opens with a
//! click and no terminal. Run again, it updates the copy: the running Wayfinder is closed first.
//!
//! `--uninstall` takes the shortcuts and the start at sign-in away and closes Wayfinder. The
//! programs stay in that folder, and what Wayfinder keeps (settings, lessons, journal) stays too.
//!
//! Pinning to the taskbar is left to a right-click on the shortcut: Windows gives programs no
//! way to pin themselves.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::info;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::core::{GUID, HSTRING, Interface, w};

/// The programs copied; one missing beside this one (a build of only the app) is skipped.
const PROGRAMS: [&str; 3] = ["wayfinder.exe", "wayfinder-cli.exe", "wayfinder-guest.exe"];
const SHORTCUT: &str = "Wayfinder.lnk";
/// How long the running Wayfinder, and Windows' hold on its file, get to let go.
const LET_GO: Duration = Duration::from_secs(15);

/// Where `--install` puts the programs.
pub fn app_dir() -> Result<PathBuf> {
    Ok(crate::config::data_dir()?.join("app"))
}

/// Copies the programs (unless they already run from there), makes the shortcuts, points the
/// start at sign-in at the copy if it was on, and starts Wayfinder. Returns the folder.
pub fn install() -> Result<PathBuf> {
    let here = std::env::current_exe()?;
    let from = here.parent().context("the program has no folder")?;
    let dir = app_dir()?;
    let exe = dir.join("wayfinder.exe");
    if !same_folder(from, &dir) {
        crate::app::quit_running();
        wait_until_closed()?;
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        for name in PROGRAMS {
            let source = from.join(name);
            if source.exists() {
                copy(&source, &dir.join(name))?;
            }
        }
        info!("installed in {}", dir.display());
    }
    unsafe {
        // Already initialised on this thread in another mode is fine for these objects.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    for folder in [&FOLDERID_Desktop, &FOLDERID_Programs] {
        let link = known_folder(folder)?.join(SHORTCUT);
        shortcut(&link, &exe, &dir)?;
        info!("shortcut: {}", link.display());
    }
    // "Start with Windows" was on for another copy (the build folder): it now starts this one.
    if crate::autostart::stored().is_some() {
        crate::autostart::set_named("Wayfinder", Some(format!("\"{}\"", exe.display())))?;
    }
    if !running() {
        std::process::Command::new(&exe)
            .current_dir(&dir)
            .spawn()
            .with_context(|| format!("starting {}", exe.display()))?;
    }
    Ok(dir)
}

/// Removes the shortcuts and the start at sign-in, and closes Wayfinder.
pub fn uninstall() -> Result<()> {
    for folder in [&FOLDERID_Desktop, &FOLDERID_Programs] {
        let link = known_folder(folder)?.join(SHORTCUT);
        if link.exists() {
            std::fs::remove_file(&link).with_context(|| format!("removing {}", link.display()))?;
            info!("removed {}", link.display());
        }
    }
    crate::autostart::set_named("Wayfinder", None)?;
    crate::app::quit_running();
    Ok(())
}

fn running() -> bool {
    unsafe { FindWindowW(w!("WayfinderTray"), None) }.is_ok_and(|h| !h.is_invalid())
}

fn wait_until_closed() -> Result<()> {
    let since = Instant::now();
    while running() {
        if since.elapsed() > LET_GO {
            bail!("Wayfinder did not close within {} s", LET_GO.as_secs());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Copies a program, trying again while Windows still holds the file of one that just closed.
fn copy(from: &Path, to: &Path) -> Result<()> {
    let since = Instant::now();
    loop {
        match std::fs::copy(from, to) {
            Ok(_) => return Ok(()),
            Err(e) if since.elapsed() < LET_GO => {
                log::debug!("{} is busy ({e}), trying again", to.display());
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => {
                return Err(e).with_context(|| {
                    format!(
                        "copying to {} (is Wayfinder's settings window still open?)",
                        to.display()
                    )
                });
            }
        }
    }
}

/// Whether two folders are the same one, as Windows compares paths (case aside).
fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

/// A shell folder (the desktop, the Start menu's programs), wherever the user has moved it.
fn known_folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(PathBuf::from(text?))
    }
}

/// A shortcut at `link` that starts `target` in `dir`, with the program's own icon.
fn shortcut(link: &Path, target: &Path, dir: &Path) -> Result<()> {
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(target.as_os_str()))?;
        shell.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        shell.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        shell.SetDescription(w!("Wayfinder: points at and does what you ask on screen"))?;
        let file: IPersistFile = shell.cast()?;
        file.Save(&HSTRING::from(link.as_os_str()), true)
            .with_context(|| format!("saving {}", link.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_the_same_whatever_the_case_of_its_letters() {
        let dir = std::env::temp_dir();
        let upper = PathBuf::from(dir.to_string_lossy().to_uppercase());
        assert!(same_folder(&dir, &upper));
        assert!(!same_folder(&dir, &dir.join("wayfinder-no-such-folder")));
    }
}

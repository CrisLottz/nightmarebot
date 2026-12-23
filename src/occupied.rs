//! When the wake word lets the microphone go by itself: another app uses it (a call, a
//! recording), or a game fills the screen.
//!
//! - Another app's use is what Windows' mixer says: a recording session that is active now, on
//!   any microphone. Wayfinder's own does not count.
//! - A game is a window over its whole screen, in front, whose program Windows' Game Bar keeps in
//!   its list of games, or that lives in a Steam library. A film or a browser in full screen is
//!   not one: "pause" is for those.

use anyhow::{Context, Result};
use windows::Win32::Foundation::{ERROR_SUCCESS, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};
use windows::core::{Interface, PCWSTR, PWSTR, w};

use crate::uia;

/// Where Windows' Game Bar keeps the games it knows, one key each.
const GAMES: PCWSTR = w!("System\\GameConfigStore\\Children");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    /// The program that uses the microphone.
    Microphone(String),
    /// The game that fills the screen.
    Game(String),
}

/// What the microphone has to be let go for now, if anything.
pub fn now() -> Option<By> {
    let using = apps_on_the_microphone().unwrap_or_else(|e| {
        log::debug!("which apps use the microphone: {e:#}");
        Vec::new()
    });
    using
        .into_iter()
        .next()
        .map(By::Microphone)
        .or_else(|| game_in_front().map(By::Game))
}

/// The other programs with a recording session active now.
fn apps_on_the_microphone() -> Result<Vec<String>> {
    let mut apps = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .context("opening Windows' audio devices")?;
        let microphones = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..microphones.GetCount()? {
            // One that goes away meanwhile is not used by anyone.
            let Ok(sessions) = microphones
                .Item(i)
                .and_then(|m| m.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                .and_then(|m| m.GetSessionEnumerator())
            else {
                continue;
            };
            for j in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions
                    .GetSession(j)
                    .and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                let active = session
                    .GetState()
                    .is_ok_and(|s| s == AudioSessionStateActive);
                let Ok(pid) = session.GetProcessId() else {
                    continue;
                };
                if active && pid != 0 && pid != std::process::id() {
                    apps.push(uia::process_name(pid).unwrap_or_else(|_| "?".into()));
                }
            }
        }
    }
    Ok(apps)
}

/// The game in front, when it fills its screen.
fn game_in_front() -> Option<String> {
    let path = unsafe {
        let window = GetForegroundWindow();
        let mut rect = RECT::default();
        GetWindowRect(window, &mut rect).ok()?;
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut screen).as_bool() || !covers(&rect, &screen.rcMonitor) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        uia::process_path(pid).ok()?
    };
    is_game(&path, known_games).then(|| path.rsplit('\\').next().unwrap_or(&path).to_string())
}

fn covers(window: &RECT, screen: &RECT) -> bool {
    window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom
}

/// Whether the program at `path` is a game; the list is only read when its folder does not say.
fn is_game(path: &str, known: impl FnOnce() -> Vec<String>) -> bool {
    let program = path.rsplit('\\').next().unwrap_or(path).to_lowercase();
    // The Game Bar takes a browser for a game after a game played in it.
    if crate::media::BROWSER_EXES.contains(&program.as_str()) {
        return false;
    }
    path.to_lowercase().contains("\\steamapps\\common\\")
        || known().iter().any(|g| g.eq_ignore_ascii_case(path))
}

/// The programs Windows' Game Bar knows as games.
fn known_games() -> Vec<String> {
    let mut games = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, GAMES, Some(0), KEY_READ, &mut key) != ERROR_SUCCESS {
            return games;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let name_at = PWSTR(name.as_mut_ptr());
            if RegEnumKeyExW(key, i, Some(name_at), &mut len, None, None, None, None)
                != ERROR_SUCCESS
            {
                break;
            }
            let mut path = [0u16; 1024];
            let mut bytes = size_of_val(&path) as u32;
            let found = RegGetValueW(
                key,
                PCWSTR(name.as_ptr()),
                w!("MatchedExeFullPath"),
                RRF_RT_REG_SZ,
                None,
                Some(path.as_mut_ptr().cast()),
                Some(&mut bytes),
            );
            if found == ERROR_SUCCESS {
                let len = path.iter().position(|c| *c == 0).unwrap_or(path.len());
                games.push(String::from_utf16_lossy(&path[..len]));
            }
        }
        let _ = RegCloseKey(key);
    }
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_is_told_from_any_other_program() {
        let known = || vec![r"D:\Games\Quest\quest.exe".to_string()];
        assert!(is_game(r"d:\games\quest\Quest.exe", known));
        assert!(is_game(
            r"E:\SteamLibrary\steamapps\common\Race\race.exe",
            Vec::new
        ));
        assert!(!is_game(r"C:\Apps\player.exe", known));
        let browser = r"C:\Apps\chrome.exe";
        assert!(!is_game(browser, || vec![browser.to_string()]));
    }

    #[test]
    fn a_window_fills_the_screen_or_not() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = rect(1920, 0, 3840, 1080);
        assert!(covers(&screen, &screen));
        assert!(covers(&rect(1912, -8, 3848, 1088), &screen));
        assert!(
            !covers(&rect(1920, 0, 3840, 1040), &screen),
            "the taskbar shows"
        );
    }

    /// Reads only; prints how many, never which.
    #[test]
    #[ignore = "asks this PC: `cargo test -- --ignored this_pc_says --nocapture`"]
    fn this_pc_says_who_uses_the_microphone() {
        let apps = apps_on_the_microphone().unwrap();
        println!(
            "{} app(s) on a microphone, {} games known",
            apps.len(),
            known_games().len()
        );
    }
}

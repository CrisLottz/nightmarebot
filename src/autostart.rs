//! "Start with Windows": a value under the current user's `Run` key, so no admin rights are
//! needed and nothing is installed.

use anyhow::Result;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("Wayfinder");

/// The command Windows runs at sign-in: this program, quoted.
pub fn command() -> Result<String> {
    Ok(format!("\"{}\"", std::env::current_exe()?.display()))
}

/// Whether Windows starts this very program at sign-in.
pub fn is_enabled() -> bool {
    stored().is_some_and(|stored| command().is_ok_and(|c| stored.eq_ignore_ascii_case(&c)))
}

/// The command Windows runs at sign-in for Wayfinder, whichever copy it starts.
pub fn stored() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut bytes = (buf.len() * 2) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut bytes),
        )
    };
    if found.is_err() {
        return None;
    }
    let len = (bytes as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

pub fn set(enabled: bool) -> Result<()> {
    set_named("Wayfinder", if enabled { Some(command()?) } else { None })
}

/// Has Windows run `command` at sign-in under the value `name`, or no longer (`None`).
pub fn set_named(name: &str, command: Option<String>) -> Result<()> {
    let name = HSTRING::from(name);
    unsafe {
        match command {
            Some(command) => {
                let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    &name,
                    REG_SZ.0,
                    Some(wide.as_ptr() as *const _),
                    (wide.len() * 2) as u32,
                )
                .ok()?;
            }
            None => {
                let removed = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name);
                if removed.is_err() && removed.0 != 2 {
                    // 2: the value was not there, which is what was wanted.
                    removed.ok()?;
                }
            }
        }
    }
    Ok(())
}

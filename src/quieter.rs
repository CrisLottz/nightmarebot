//! What plays, turned down while the user talks and back up after: fewer lyrics in the
//! transcript, and a voice that stands out.
//!
//! - It changes each app's own volume in Windows' mixer, not Windows' volume, and only of apps
//!   that sound at that moment. Wayfinder's own sounds are left alone.
//! - Windows remembers an app's volume, so one left low would stay low for good. What was turned
//!   down is written to `lowered.json` first, and anything still there (Wayfinder was closed in
//!   the middle, or the headset went away) is put back the next time, or when Wayfinder starts.
//! - A volume the user moved meanwhile is theirs: it is not put back.

use std::path::PathBuf;

use anyhow::{Context, Result};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::Interface;

use crate::config;

/// How much of its volume an app keeps: about 14 dB less.
const KEPT: f32 = 0.2;
/// Volumes closer than this are the same one.
const SAME: f32 = 0.01;

/// An app turned down: its volume before, and the one it was given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Lowered {
    /// How Windows names the app's sound; the same each time the app runs.
    app: String,
    before: f32,
    given: f32,
}

impl Lowered {
    /// The volume to put back, or `None` when it was moved meanwhile.
    fn back_from(&self, now: f32) -> Option<f32> {
        ((now - self.given).abs() < SAME).then_some(self.before)
    }
}

/// An app's sound in the mixer.
struct Sound {
    app: String,
    active: bool,
    ours: bool,
    volume: ISimpleAudioVolume,
}

/// Holds what plays down until it goes away.
pub struct Quieter(bool);

impl Quieter {
    /// Turns down what plays now.
    pub fn while_listening() -> Self {
        match lower() {
            Ok(n) => {
                if n > 0 {
                    info!("{n} app(s) turned down while listening");
                }
                Self(n > 0)
            }
            Err(e) => {
                warn!("could not turn down what plays: {e:#}");
                Self(true)
            }
        }
    }
}

impl Drop for Quieter {
    fn drop(&mut self) {
        if self.0 {
            put_back();
        }
    }
}

/// Puts back every volume that was left down.
pub fn put_back() {
    if let Err(e) = try_put_back() {
        warn!("could not turn what plays back up: {e:#}");
    }
}

fn lower() -> Result<usize> {
    try_put_back()?;
    // What is still down belongs to apps that were not there to be put back.
    let still_down = left_down()?;
    let mut lowered = still_down.clone();
    let mut to_lower = Vec::new();
    for sound in sounds()? {
        let now = unsafe { sound.volume.GetMasterVolume()? };
        let known = still_down.iter().any(|l| l.app == sound.app);
        if !sound.active || sound.ours || known || now < SAME {
            continue;
        }
        let given = now * KEPT;
        to_lower.push((sound.volume, given));
        lowered.push(Lowered {
            app: sound.app,
            before: now,
            given,
        });
    }
    if to_lower.is_empty() {
        return Ok(0);
    }
    write(&lowered)?;
    for (volume, given) in &to_lower {
        unsafe { volume.SetMasterVolume(*given, std::ptr::null())? };
    }
    Ok(to_lower.len())
}

fn try_put_back() -> Result<()> {
    let lowered = left_down()?;
    if lowered.is_empty() {
        return Ok(());
    }
    let sounds = sounds()?;
    let mut missing = Vec::new();
    for one in lowered {
        let mut found = false;
        for sound in sounds.iter().filter(|s| s.app == one.app) {
            found = true;
            unsafe {
                if let Some(before) = one.back_from(sound.volume.GetMasterVolume()?) {
                    sound.volume.SetMasterVolume(before, std::ptr::null())?;
                }
            }
        }
        // The app is closed, or its headset is gone: when it is back.
        if !found {
            missing.push(one);
        }
    }
    write(&missing)
}

fn sounds() -> Result<Vec<Sound>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .context("opening Windows' audio devices")?;
        // Nothing to hear it with: nothing sounds.
        let Ok(device) = devices.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
            return Ok(Vec::new());
        };
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        let mut sounds = Vec::new();
        for i in 0..list.GetCount()? {
            let Ok(control) = list
                .GetSession(i)
                .and_then(|c| c.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            let Ok(name) = control.GetSessionIdentifier() else {
                continue;
            };
            let app = name.to_string();
            CoTaskMemFree(Some(name.as_ptr() as *const _));
            let Ok(app) = app else { continue };
            sounds.push(Sound {
                app,
                active: control.GetState()? == AudioSessionStateActive,
                ours: control
                    .GetProcessId()
                    .is_ok_and(|p| p == std::process::id()),
                volume: control.cast()?,
            });
        }
        Ok(sounds)
    }
}

fn file() -> Result<PathBuf> {
    Ok(config::data_dir()?.join("lowered.json"))
}

fn left_down() -> Result<Vec<Lowered>> {
    match std::fs::read_to_string(file()?) {
        // One that cannot be read says nothing worth keeping.
        Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn write(lowered: &[Lowered]) -> Result<()> {
    let file = file()?;
    if lowered.is_empty() {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    config::replace_file(&file, serde_json::to_string(lowered)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_the_user_moved_is_theirs() {
        let one = Lowered {
            app: "player".into(),
            before: 0.8,
            given: 0.16,
        };
        assert_eq!(one.back_from(0.16), Some(0.8));
        assert_eq!(one.back_from(0.165), Some(0.8));
        assert_eq!(one.back_from(0.5), None);
    }

    /// Turns down what plays on this PC for a second: `cargo test -- --ignored --nocapture
    /// what_plays_goes_down_and_back_up`, with something playing.
    #[test]
    #[ignore = "changes the volume of this PC's apps for a second"]
    fn what_plays_goes_down_and_back_up() {
        let volumes = || -> Vec<(bool, f32)> {
            let all = sounds().unwrap();
            all.iter()
                .map(|s| (s.active, unsafe { s.volume.GetMasterVolume().unwrap() }))
                .collect()
        };
        let before = volumes();
        assert!(before.iter().any(|(active, _)| *active), "nothing plays");
        let quieter = Quieter::while_listening();
        let during = volumes();
        println!("before {before:?}\nduring {during:?}");
        for (b, d) in before.iter().zip(&during) {
            let expected = if b.0 { b.1 * KEPT } else { b.1 };
            assert!((d.1 - expected).abs() < SAME);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        drop(quieter);
        assert_eq!(before, volumes());
        assert!(left_down().unwrap().is_empty());
    }
}

//! Spoken replies: the answer is said out loud as well as shown.
//!
//! Two voices (`[voice] engine`):
//!
//! - `windows`: the voices installed in Windows (Settings → Time & language → Speech), through
//!   WinRT's `SpeechSynthesizer`. Nothing to set up and fast (about 40 ms for a sentence); how
//!   natural it sounds depends on the voices installed, and a language with no voice stays
//!   silent.
//! - `kokoro`: Kokoro-82M (Apache 2.0), a small neural voice that sounds far more natural, in
//!   English and Spanish among others. `kokoro_server.py` runs it with a Python that has
//!   kokoro-onnx; it starts and stops with the model servers, on the CPU at low priority (about
//!   1.5 s for a sentence with 2 threads) or on the GPU when onnxruntime-directml is installed.
//!
//! A thread of its own makes and plays the sound, so the next request never waits for it; a newer
//! reply replaces one not yet said, and a new request stops the one being said. The sound plays
//! from memory with `PlaySound`.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::{info, warn};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Storage::Streams::DataReader;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, PCWSTR};

use crate::brain::Language;
use crate::config::{self, VoiceConfig};

/// The Kokoro server's script, written next to the data on first use.
pub const KOKORO_SCRIPT: &str = include_str!("../tts/kokoro_server.py");
/// How long the first reply may wait for the Kokoro model to load.
const KOKORO_LOAD: Duration = Duration::from_secs(30);

/// Where the Kokoro server's script is kept; written (again) when it differs from this build's.
pub fn kokoro_script() -> Result<PathBuf> {
    let dir = config::data_dir()?.join("tts");
    let path = dir.join("kokoro_server.py");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(KOKORO_SCRIPT) {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&path, KOKORO_SCRIPT)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(path)
}

// ---------------------------------------------------------------------------------------------
// Playing

/// The sound playing now: `PlaySound` reads it from memory while it plays.
static PLAYING: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Plays a WAV file held in memory, without waiting for it to end.
pub fn play(wav: Vec<u8>) {
    let mut playing = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
        *playing = wav;
        let _ = PlaySoundW(
            PCWSTR(playing.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

/// Plays a WAV file held in memory and returns when it ends.
pub fn play_and_wait(wav: &[u8]) {
    stop();
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(wav.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_NODEFAULT,
        );
    }
}

/// Stops what is being said.
pub fn stop() {
    let _playing = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
    }
}

// ---------------------------------------------------------------------------------------------
// Making the sound

/// The voices installed in Windows: (name, language).
pub fn windows_voices() -> Result<Vec<(String, String)>> {
    let mut voices = Vec::new();
    for voice in SpeechSynthesizer::AllVoices()? {
        voices.push((
            voice.DisplayName()?.to_string_lossy(),
            voice.Language()?.to_string_lossy(),
        ));
    }
    Ok(voices)
}

/// A Windows voice for the language: the first whose name contains `wanted`, or the first for the
/// language.
fn windows_voice(
    lang: Language,
    wanted: &str,
) -> Result<Option<windows::Media::SpeechSynthesis::VoiceInformation>> {
    let prefix = match lang {
        Language::English => "en",
        Language::Spanish => "es",
    };
    let wanted = wanted.to_lowercase();
    let mut first = None;
    for voice in SpeechSynthesizer::AllVoices()? {
        let tag = voice.Language()?.to_string_lossy().to_lowercase();
        if !tag.starts_with(prefix) {
            continue;
        }
        let name = voice.DisplayName()?.to_string_lossy().to_lowercase();
        if !wanted.is_empty() && name.contains(&wanted) {
            return Ok(Some(voice));
        }
        if first.is_none() {
            first = Some(voice);
        }
    }
    Ok(first)
}

/// The sentence in a Windows voice, as WAV; `None` when Windows has no voice for the language.
pub fn windows_wav(text: &str, lang: Language, voice: &str, speed: f32) -> Result<Option<Vec<u8>>> {
    let Some(voice) = windows_voice(lang, voice)? else {
        return Ok(None);
    };
    let synth = SpeechSynthesizer::new()?;
    synth.SetVoice(&voice)?;
    synth
        .Options()?
        .SetSpeakingRate(f64::from(speed.clamp(0.5, 3.0)))?;
    let stream = synth
        .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
        .join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut wav = vec![0u8; size as usize];
    reader.ReadBytes(&mut wav)?;
    Ok(Some(wav))
}

/// Kokoro's voice for the language when the settings name none.
pub fn kokoro_default(lang: Language) -> &'static str {
    match lang {
        Language::English => "af_heart",
        Language::Spanish => "ef_dora",
    }
}

/// The sentence from the Kokoro server, as WAV. Waits for the server to load the first time.
pub fn kokoro_wav(
    base_url: &str,
    text: &str,
    lang: Language,
    voice: &str,
    speed: f32,
) -> Result<Vec<u8>> {
    let since = Instant::now();
    loop {
        match ureq::get(&format!("{base_url}/health")).call() {
            Ok(_) => break,
            Err(_) if since.elapsed() < KOKORO_LOAD => {
                std::thread::sleep(Duration::from_millis(200))
            }
            Err(e) => bail!("the Kokoro voice did not start: {e}"),
        }
    }
    let voice = if voice.is_empty() {
        kokoro_default(lang)
    } else {
        voice
    };
    let body = serde_json::json!({
        "text": text,
        "voice": voice,
        "lang": match lang {
            Language::English => "en-us",
            Language::Spanish => "es",
        },
        "speed": speed.clamp(0.5, 2.0),
    });
    let mut reply = ureq::post(&format!("{base_url}/speak"))
        .send_json(&body)
        .context("the Kokoro voice")?;
    Ok(reply.body_mut().read_to_vec()?)
}

// ---------------------------------------------------------------------------------------------
// The speaking thread

enum Say {
    Text {
        text: String,
        lang: Language,
        settings: VoiceConfig,
        kokoro_url: String,
    },
}

/// Says replies on a thread of its own.
pub struct Speaker {
    tx: Sender<Say>,
}

impl Default for Speaker {
    fn default() -> Self {
        Self::new()
    }
}

impl Speaker {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || speak_replies(rx));
        Self { tx }
    }

    /// Says `text` once it is made, unless a newer reply comes first.
    pub fn say(&self, text: &str, lang: Language, settings: &VoiceConfig, kokoro_url: String) {
        let text = speakable(text);
        if text.is_empty() {
            return;
        }
        let _ = self.tx.send(Say::Text {
            text,
            lang,
            settings: settings.clone(),
            kokoro_url,
        });
    }
}

fn speak_replies(rx: Receiver<Say>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut warned = false;
    while let Ok(mut next) = rx.recv() {
        // Only the latest reply is worth saying.
        while let Ok(newer) = rx.try_recv() {
            next = newer;
        }
        let Say::Text {
            text,
            lang,
            settings,
            kokoro_url,
        } = next;
        let started = Instant::now();
        let wav = if settings.engine.eq_ignore_ascii_case("kokoro") {
            let voice = match lang {
                Language::English => &settings.english,
                Language::Spanish => &settings.spanish,
            };
            kokoro_wav(&kokoro_url, &text, lang, voice, settings.speed).map(Some)
        } else {
            let voice = match lang {
                Language::English => &settings.english,
                Language::Spanish => &settings.spanish,
            };
            windows_wav(&text, lang, voice, settings.speed)
        };
        match wav {
            Ok(Some(wav)) => {
                info!("reply voiced in {} ms", started.elapsed().as_millis());
                play(wav);
            }
            Ok(None) => {
                if !warned {
                    warn!(
                        "Windows has no {lang:?} voice to say the reply with: add one in Settings → \
                         Time & language → Speech, or use the Kokoro voice"
                    );
                    warned = true;
                }
            }
            Err(e) => warn!("could not say the reply: {e:#}"),
        }
    }
}

/// The reply as it should sound: the quotes around control names and the symbols a voice would
/// spell out are left out.
pub fn speakable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '«' | '»' | '“' | '”' | '"' | '*' | '_' | '`' => {}
            '→' => out.push_str(", "),
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_arrows_are_not_read_out() {
        assert_eq!(
            speakable("Usa «Historial» → a la derecha."),
            "Usa Historial , a la derecha."
        );
        assert_eq!(speakable("Use \"History\"."), "Use History.");
        assert_eq!(speakable("  "), "");
    }

    #[test]
    fn the_kokoro_script_is_built_in() {
        assert!(KOKORO_SCRIPT.contains("/speak"));
        assert!(KOKORO_SCRIPT.contains("127.0.0.1"));
    }
}

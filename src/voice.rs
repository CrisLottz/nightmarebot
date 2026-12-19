//! One request, from the hotkey to the ring on screen:
//!
//! 1. The window in front is the one the request is about. Blocked windows stop here.
//! 2. Both model servers start loading, while the microphone records the request.
//! 3. The recording ends a moment after the user stops talking (or on the hotkey again).
//! 4. Whisper writes it down and says which language it was.
//! 5. The model finds what the request needs, and the overlay points at it.
//!
//! Esc cancels at any point: it sets `Flags::cancel`, which every wait here checks.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use log::info;

use crate::audio::{self, Recorder, Vad, Voice};
use crate::brain::{Brain, Language, guess_language};
use crate::config::{Config, ModelChoice, State};
use crate::overlay::{Overlay, Status};
use crate::servers::Servers;
use crate::speech;
use crate::strings;
use crate::teach::{self, Sight};
use crate::uia::{ForegroundWindow, Rect};

/// Silence after speech that ends the request.
const END_SILENCE: Duration = Duration::from_millis(900);
/// With no speech at all for this long, there is no request.
const NO_SPEECH: Duration = Duration::from_secs(6);
/// Audio kept before the moment speech was detected, so the first syllable is not cut.
const LEAD_IN_SECONDS: f32 = 0.3;

/// Set from other threads while a request runs.
#[derive(Default)]
pub struct Flags {
    /// Esc: drop the request and take everything off the screen.
    pub cancel: AtomicBool,
    /// The hotkey again while listening: the request is complete, stop recording now.
    pub stop_listening: AtomicBool,
}

impl Flags {
    pub fn reset(&self) {
        self.cancel.store(false, Ordering::Relaxed);
        self.stop_listening.store(false, Ordering::Relaxed);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// What a request is doing, for the tray icon and for Esc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Idle = 0,
    Listening = 1,
    Thinking = 2,
}

impl Phase {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Phase::Listening,
            2 => Phase::Thinking,
            _ => Phase::Idle,
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    Answered {
        request: String,
        language: Language,
        reply: String,
        label: String,
        /// Where, in words, for the log.
        place: String,
        took: Duration,
    },
    NothingHeard,
    Cancelled,
    Blocked,
}

/// The settings, the model servers and the overlay, kept between requests.
pub struct Assistant {
    config_path: PathBuf,
    pub config: Config,
    pub model: ModelChoice,
    pub servers: Servers,
    /// How the model reads the window; `Screenshot` only for measuring.
    pub sight: Sight,
    overlay: Option<Overlay>,
}

/// The model picked in the tray menu, or the first one.
pub fn chosen_model(config: &Config) -> ModelChoice {
    let choices = config.model_choices();
    let index = State::load().model_index(&choices);
    choices[index].clone()
}

impl Assistant {
    pub fn new(config_path: PathBuf, config: Config, overlay: Option<Overlay>) -> Self {
        let model = chosen_model(&config);
        let servers = Servers::new(&config, &model);
        Self {
            config_path,
            config,
            model,
            servers,
            sight: Sight::Auto,
            overlay,
        }
    }

    pub fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }

    /// Reads the settings and the chosen model again, so edits apply without a restart. A server
    /// whose program or arguments changed restarts on the next request.
    pub fn reload(&mut self) -> Result<()> {
        let config = Config::load(&self.config_path)?;
        let model = chosen_model(&config);
        if model != self.model {
            info!("model: {}", model.name);
        }
        self.servers.reconfigure(&config, &model);
        self.config = config;
        self.model = model;
        Ok(())
    }

    /// Takes everything off the screen when the overlay has nothing more to show.
    pub fn take_overlay(&mut self) -> Option<Overlay> {
        self.overlay.take()
    }

    /// A spoken request about `window`. Errors are shown on screen as well as returned.
    pub fn ask(
        &mut self,
        window: ForegroundWindow,
        flags: &Flags,
        phase: &dyn Fn(Phase),
    ) -> Result<Outcome> {
        let anchor = Some(window.rect);
        let result = self.ask_inner(window, flags, phase);
        phase(Phase::Idle);
        self.finish(result, flags, anchor)
    }

    /// A typed request about `window`.
    pub fn answer(
        &mut self,
        request: &str,
        window: ForegroundWindow,
        flags: &Flags,
    ) -> Result<Outcome> {
        let anchor = Some(window.rect);
        let result = if self.blocked(&window) {
            Ok(Outcome::Blocked)
        } else {
            self.start_servers()
                .and_then(|_| self.point(request, guess_language(request), window, flags))
        };
        self.finish(result, flags, anchor)
    }

    fn finish(
        &mut self,
        result: Result<Outcome>,
        flags: &Flags,
        anchor: Option<Rect>,
    ) -> Result<Outcome> {
        let ui = strings::interface(&self.config.ui_language);
        match &result {
            Ok(Outcome::Cancelled) => self.hide(),
            Ok(Outcome::Blocked) => self.show(Status::Error, ui.blocked, anchor),
            Ok(Outcome::NothingHeard) => self.show(Status::Error, ui.not_heard, anchor),
            Ok(Outcome::Answered { .. }) => {}
            Err(e) if !flags.cancelled() => self.show(Status::Error, &format!("{e:#}"), anchor),
            Err(_) => self.hide(),
        }
        result
    }

    fn ask_inner(
        &mut self,
        window: ForegroundWindow,
        flags: &Flags,
        phase: &dyn Fn(Phase),
    ) -> Result<Outcome> {
        if self.blocked(&window) {
            return Ok(Outcome::Blocked);
        }
        let anchor = Some(window.rect);
        let ui = strings::interface(&self.config.ui_language);
        phase(Phase::Listening);
        self.show(Status::Listening, ui.listening, anchor);
        self.start_servers()?;

        let started = Instant::now();
        let Some(audio) = self.listen(flags)? else {
            return Ok(if flags.cancelled() {
                Outcome::Cancelled
            } else {
                Outcome::NothingHeard
            });
        };
        info!(
            "recorded {:.1} s of speech in {:.1} s",
            audio.len() as f32 / audio::RATE as f32,
            started.elapsed().as_secs_f32()
        );

        phase(Phase::Thinking);
        self.show(Status::Thinking, &format!("{}…", ui.thinking), anchor);
        if !self.servers.whisper.wait_ready(&flags.cancel)? {
            return Ok(Outcome::Cancelled);
        }
        let heard = speech::transcribe(
            &self.servers.whisper.base_url(),
            &audio::wav(&audio),
            &self.config.whisper.vocabulary,
        )?;
        info!(
            "heard ({}) in {} ms: {}",
            heard.language,
            heard.took.as_millis(),
            heard.text
        );
        if flags.cancelled() {
            return Ok(Outcome::Cancelled);
        }
        if speech::is_noise(&heard.text) {
            return Ok(Outcome::NothingHeard);
        }
        let lang =
            Language::from_whisper(&heard.language).unwrap_or_else(|| guess_language(&heard.text));
        self.point(&heard.text, lang, window, flags)
    }

    /// Finds what `request` needs in `window` and points at it.
    fn point(
        &mut self,
        request: &str,
        lang: Language,
        window: ForegroundWindow,
        flags: &Flags,
    ) -> Result<Outcome> {
        let anchor = Some(window.rect);
        let say = strings::for_language(lang);
        if !self.servers.llama.is_ready() {
            self.show(
                Status::Loading,
                &format!("{}: {request}", say.loading),
                anchor,
            );
            if !self.servers.llama.wait_ready(&flags.cancel)? {
                return Ok(Outcome::Cancelled);
            }
        }
        self.show(
            Status::Thinking,
            &format!("{}: {request}", say.thinking),
            anchor,
        );
        let started = Instant::now();
        let brain = Brain::new(self.servers.llama.base_url(), &self.config.name);
        let found = teach::find(&brain, &self.config, request, lang, window, self.sight);
        self.servers.touch();
        let found = found?;
        if flags.cancelled() {
            return Ok(Outcome::Cancelled);
        }
        if let Some(o) = &self.overlay {
            if let Some(mark) = found.mark {
                o.point(mark, &found.answer.label);
            }
            o.status(Status::Answer, &found.answer.reply, anchor);
        }
        Ok(Outcome::Answered {
            request: request.to_string(),
            language: lang,
            reply: found.answer.reply,
            label: found.answer.label,
            place: found.place,
            took: started.elapsed(),
        })
    }

    fn blocked(&self, window: &ForegroundWindow) -> bool {
        self.config.is_blocked(&window.title, &window.process)
    }

    /// Starts both servers without waiting for them; checks the paths first when they are not
    /// running yet.
    fn start_servers(&mut self) -> Result<()> {
        if !self.servers.llama.is_running() || !self.servers.whisper.is_running() {
            self.config.check_paths(&self.model)?;
        }
        self.servers.whisper.start()?;
        self.servers.llama.start()?;
        self.servers.touch();
        Ok(())
    }

    /// Records until the request is over. `None`: cancelled, or nothing was said.
    fn listen(&self, flags: &Flags) -> Result<Option<Vec<f32>>> {
        let mut recorder = Recorder::start(&self.config.microphone)?;
        let rate = recorder.rate();
        let mut vad = Vad::new(rate, END_SILENCE);
        let mut recorded = Vec::with_capacity(rate as usize * 8);
        let max = Duration::from_secs(self.config.max_listen_seconds.max(2));
        let started = Instant::now();
        let mut stopped_by_hand = false;
        loop {
            std::thread::sleep(Duration::from_millis(40));
            let chunk = recorder.drain();
            recorded.extend_from_slice(&chunk);
            let voice = vad.feed(&chunk);
            if flags.cancelled() {
                return Ok(None);
            }
            if flags.stop_listening.load(Ordering::Relaxed) {
                stopped_by_hand = true;
                break;
            }
            match voice {
                Voice::Done => break,
                Voice::Waiting if started.elapsed() > NO_SPEECH => return Ok(None),
                _ if started.elapsed() > max => break,
                _ => {}
            }
        }
        drop(recorder); // the microphone is closed from here on
        let start = match vad.speech_start() {
            Some(start) => start,
            // Ended by hand before the detector heard speech: let Whisper judge all of it.
            None if stopped_by_hand => 0,
            None => return Ok(None),
        };
        let from = start
            .saturating_sub((rate as f32 * LEAD_IN_SECONDS) as usize)
            .min(recorded.len());
        Ok(Some(audio::to_16k(&recorded[from..], rate)))
    }

    fn show(&self, status: Status, text: &str, anchor: Option<Rect>) {
        if let Some(o) = &self.overlay {
            o.status(status, text, anchor);
        }
    }

    fn hide(&self) {
        if let Some(o) = &self.overlay {
            o.hide();
        }
    }
}

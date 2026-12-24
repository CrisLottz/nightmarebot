//! The time, timers and locking the PC, without the model: "¿qué hora es?", "avísame en 10
//! minutos", "remind me in half an hour to check the oven", "lock the PC".
//!
//! - All the words have to belong to the request, as with the media ones: "what time is it in
//!   Madrid?" goes to the model.
//! - Timers are kept in `timers.json` with the moment they end, so they outlive a restart and a
//!   PC that slept: one that ended meanwhile rings as soon as Wayfinder is there.
//! - [`watch`] rings them from a thread of its own, during a task too.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use windows::Win32::System::Shutdown::LockWorkStation;

use crate::brain::Language;
use crate::clock::Stamp;
use crate::config::{self, Config, State};
use crate::overlay::{Remote, Status};
use crate::{apps, intent, strings, tts};

const SECOND: u64 = 1;
const MINUTE: u64 = 60;
const HOUR: u64 = 3600;
/// The longest a timer may be: past it, it is a calendar's work.
const LONGEST: u64 = 24 * HOUR;
/// How often the timers are looked at.
const TICK: Duration = Duration::from_millis(500);
/// A timer rings this many times before it is said.
const RINGS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Time,
    Date,
    Lock,
    /// Tell the user after this long, and what of, in their words.
    Set {
        after: Duration,
        what: Option<String>,
    },
    /// How much is left.
    Left,
    /// How much is left until this, in plain words: a timer's, or something Wayfinder does not
    /// know of.
    LeftUntil(String),
    Cancel,
}

const TIME: &[&str] = &[
    "what time is it",
    "what s time",
    "whats time",
    "what is time",
    "tell me time",
    "do you know what time it is",
    "que hora es",
    "que horas son",
    "que hora tienes",
    "dime hora",
    "dime que hora es",
    "sabes que hora es",
];
const DATE: &[&str] = &[
    "what day is it",
    "what day is it today",
    "what day is today",
    "what date is it",
    "what s date",
    "what is date",
    "what s today s date",
    "what is today s date",
    "que dia es",
    "que dia es hoy",
    "que dia estamos",
    "que fecha es",
    "que fecha es hoy",
    "dime fecha",
];
const CANCEL: &[&str] = &[
    "cancel", "stop", "remove", "delete", "cancela", "quita", "borra", "elimina",
];
const LOCK: &[&str] = &["lock", "bloquea", "bloqueame"];
const THE_PC: &[&str] = &[
    "pc",
    "computer",
    "screen",
    "laptop",
    "computadora",
    "compu",
    "pantalla",
    "equipo",
    "ordenador",
    "lap",
];
const TIMER: &[&str] = &[
    "timer",
    "timers",
    "alarm",
    "alarms",
    "reminder",
    "reminders",
    "temporizador",
    "temporizadores",
    "alarma",
    "alarmas",
    "recordatorio",
    "recordatorios",
];
/// Words between the ones that count.
const SMALL: &[&str] = &[
    "my", "this", "mi", "mis", "esta", "este", "all", "todos", "todas", "los", "las",
];
const LEFT: &[&str] = &[
    "how much time is left",
    "how much is left",
    "how long is left",
    "how much time is left on timer",
    "how much is left on timer",
    "how long is left on timer",
    "cuanto falta",
    "cuanto tiempo falta",
    "cuanto queda",
    "cuanto tiempo queda",
    "cuanto falta para temporizador",
    "cuanto falta para alarma",
    "cuanto le falta al temporizador",
    "cuanto le queda al temporizador",
];
/// Starts that ask how much is left until something, which comes next.
const LEFT_UNTIL: &[&str] = &[
    "how long until",
    "how much time until",
    "how much longer until",
    "how long is left until",
    "how long is left to",
    "how long is left for",
    "how much time is left until",
    "how much time is left to",
    "how much time is left for",
    "cuanto falta para",
    "cuanto me falta para",
    "cuanto tiempo falta para",
    "cuanto tiempo me falta para",
    "cuanto queda para",
    "cuanto tiempo queda para",
];
/// Starts that ask for a timer; how long comes next.
const SET: &[&str] = &[
    "set a timer for",
    "set timer for",
    "set me a timer for",
    "start a timer for",
    "put a timer for",
    "timer for",
    "set an alarm in",
    "tell me in",
    "let me know in",
    "notify me in",
    "alert me in",
    "remind me in",
    "wake me up in",
    "wake me in",
    "avisame en",
    "avisame dentro de",
    "avisa en",
    "dime en",
    "recuerdame en",
    "recuerdame dentro de",
    "despiertame en",
    "despiertame dentro de",
    "pon un temporizador de",
    "ponme un temporizador de",
    "pon temporizador de",
    "pon un temporizador para dentro de",
    "pon un timer de",
    "ponme un timer de",
    "temporizador de",
    "pon una alarma en",
    "pon una alarma dentro de",
    "pon una alarma para dentro de",
    "ponme una alarma en",
    "ponme una alarma dentro de",
];
/// Starts that say first what of; how long comes at the end.
const REMIND: &[&str] = &[
    "remind me to",
    "remind me that",
    "recuerdame que",
    "recuerdame",
];

/// What `text` asks for, if that is all it asks.
pub fn parse(text: &str) -> Option<Command> {
    let said = intent::said(text);
    let is = |list: &[&str]| list.contains(&said.as_str());
    if is(TIME) {
        return Some(Command::Time);
    }
    if is(DATE) {
        return Some(Command::Date);
    }
    if is(LEFT) {
        return Some(Command::Left);
    }
    if let Some(what) = LEFT_UNTIL
        .iter()
        .find_map(|l| said.strip_prefix(l).and_then(|rest| rest.strip_prefix(' ')))
    {
        return Some(Command::LeftUntil(what.to_string()));
    }
    let words: Vec<&str> = said
        .split_whitespace()
        .filter(|w| !SMALL.contains(w))
        .collect();
    match words.as_slice() {
        [verb, noun] if LOCK.contains(verb) && THE_PC.contains(noun) => return Some(Command::Lock),
        [verb, noun] if CANCEL.contains(verb) && TIMER.contains(noun) => {
            return Some(Command::Cancel);
        }
        _ => {}
    }
    set(text)
}

/// "Avísame en 10 minutos", "remind me to check the oven in ten minutes", "a 10 minute timer".
fn set(text: &str) -> Option<Command> {
    // Each plain word with the place, in the text as said, of the word it comes from: what to
    // remind of is told back in the user's own words.
    let original: Vec<&str> = text.split_whitespace().collect();
    let mut plain: Vec<(String, usize)> = Vec::new();
    for (at, word) in original.iter().enumerate() {
        for w in apps::plain(word).split_whitespace() {
            plain.push((w.replace('ñ', "n"), at));
        }
    }
    let words: Vec<&str> = plain.iter().map(|(w, _)| w.as_str()).collect();
    let skipped = intent::fillers_before(&words);
    let ends = intent::fillers_after(&words[skipped..]);
    let words = &words[skipped..words.len() - ends];
    let place = |i: usize| plain[skipped + i].1;
    let start = |starts: &[&str]| {
        starts
            .iter()
            .map(|s| s.split(' ').collect::<Vec<_>>())
            .filter(|s| words.starts_with(s))
            .map(|s| s.len())
            .max()
    };
    let what = |from: usize, to: usize| {
        let what = original[from..to].join(" ");
        let what = what.trim_matches(|c: char| !c.is_alphanumeric());
        (!what.is_empty()).then(|| what.to_string())
    };
    let made = |seconds: u64, what: Option<String>| {
        (seconds <= LONGEST).then(|| Command::Set {
            after: Duration::from_secs(seconds),
            what,
        })
    };

    if let Some(from) = start(SET) {
        let (seconds, used) = how_long(&words[from..])?;
        let rest = from + used;
        return match words.get(rest) {
            None => made(seconds, None),
            Some(&("to" | "that" | "que" | "de" | "para" | "about" | "sobre"))
                if rest + 1 < words.len() =>
            {
                let end = place(words.len() - 1) + 1;
                made(seconds, what(place(rest) + 1, end))
            }
            Some(_) => None,
        };
    }
    if let Some(from) = start(REMIND) {
        // The last "in…" that is only a time: "remind me to put the cake in the oven in an hour".
        for at in (from + 1..words.len()).rev() {
            let used = match &words[at..] {
                ["in" | "en", ..] => 1,
                ["dentro", "de", ..] => 2,
                _ => continue,
            };
            let time = &words[at + used..];
            if let Some((seconds, n)) = how_long(time)
                && n == time.len()
            {
                return made(seconds, what(place(from - 1) + 1, place(at)));
            }
        }
        return None;
    }
    // "Set a 10 minute timer", "10 minute timer".
    let (last, rest) = words.split_last()?;
    if !TIMER.contains(last) {
        return None;
    }
    let from = [["set", "a"], ["start", "a"], ["put", "a"], ["set", "me"]]
        .iter()
        .find(|s| rest.starts_with(*s))
        .map_or(0, |s| s.len());
    let (seconds, used) = how_long(&rest[from..])?;
    (from + used == rest.len()).then(|| made(seconds, None))?
}

/// How long `words` begin by saying, in seconds, and how many of them say it.
fn how_long(words: &[&str]) -> Option<(u64, usize)> {
    match words {
        ["half", "an" | "a", "hour", ..] => return Some((HOUR / 2, 3)),
        ["half", "hour", ..] | ["media", "hora", ..] => return Some((HOUR / 2, 2)),
        ["half", "a", "minute", ..] => return Some((MINUTE / 2, 3)),
        ["medio", "minuto", ..] => return Some((MINUTE / 2, 2)),
        _ => {}
    }
    let (mut total, mut used, mut last) = (0u64, 0, u64::MAX);
    loop {
        let rest = &words[used..];
        let joined = usize::from(used > 0 && matches!(rest.first(), Some(&("and" | "y"))));
        let next = &rest[joined..];
        if joined == 1 {
            // "An hour and a half", "una hora y media", "hora y cuarto".
            let part = match next {
                ["a", "half", ..] => Some((last / 2, 2)),
                ["half" | "media" | "medio", ..] => Some((last / 2, 1)),
                ["a", "quarter", ..] => Some((last / 4, 2)),
                ["cuarto", ..] => Some((last / 4, 1)),
                _ => None,
            };
            if let Some((seconds, n)) = part {
                return Some((total + seconds, used + 1 + n));
            }
        }
        let Some((n, taken)) = number(next) else {
            break;
        };
        let Some(unit) = next.get(taken).and_then(|w| unit(w)) else {
            break;
        };
        if unit >= last {
            break;
        }
        total = total.checked_add(n.checked_mul(unit)?)?;
        used += joined + taken + 1;
        last = unit;
    }
    (total > 0).then_some((total, used))
}

fn unit(word: &str) -> Option<u64> {
    Some(match word {
        "second" | "seconds" | "sec" | "secs" | "segundo" | "segundos" | "seg" => SECOND,
        "minute" | "minutes" | "min" | "mins" | "minuto" | "minutos" => MINUTE,
        "hour" | "hours" | "hr" | "hrs" | "hora" | "horas" => HOUR,
        _ => return None,
    })
}

/// A whole number in digits or words, and how many words it takes: "10", "twenty five",
/// "treinta y cinco".
fn number(words: &[&str]) -> Option<(u64, usize)> {
    let first = words.first()?;
    if first.chars().all(|c| c.is_ascii_digit()) {
        return Some((first.parse().ok()?, 1));
    }
    let n = named(first)?;
    if n >= 20 && n % 10 == 0 {
        let (next, taken) = match &words[1..] {
            ["y", next, ..] => (next, 3),
            [next, ..] => (next, 2),
            _ => return Some((n, 1)),
        };
        if let Some(one) = named(next).filter(|o| (1..10).contains(o) && *next != "a") {
            return Some((n + one, taken));
        }
    }
    Some((n, 1))
}

fn named(word: &str) -> Option<u64> {
    Some(match word {
        "a" | "an" | "one" | "un" | "una" | "uno" => 1,
        "two" | "dos" => 2,
        "three" | "tres" => 3,
        "four" | "cuatro" => 4,
        "five" | "cinco" => 5,
        "six" | "seis" => 6,
        "seven" | "siete" => 7,
        "eight" | "ocho" => 8,
        "nine" | "nueve" => 9,
        "ten" | "diez" => 10,
        "eleven" | "once" => 11,
        "twelve" | "doce" => 12,
        "fifteen" | "quince" => 15,
        "twenty" | "veinte" => 20,
        "veinticinco" => 25,
        "thirty" | "treinta" => 30,
        "forty" | "cuarenta" => 40,
        "fifty" | "cincuenta" => 50,
        "sixty" | "sesenta" => 60,
        "ninety" | "noventa" => 90,
        _ => return None,
    })
}

/// "1 hora y 30 minutos", as it is said.
pub fn in_words(time: Duration, lang: Language) -> String {
    let seconds = time.as_secs().max(1);
    let es = lang == Language::Spanish;
    let names = if es {
        ["hora", "minuto", "segundo"]
    } else {
        ["hour", "minute", "second"]
    };
    // Over ten minutes the seconds say nothing.
    let seconds = if seconds > 10 * MINUTE {
        seconds.div_ceil(MINUTE) * MINUTE
    } else {
        seconds
    };
    let parts: Vec<String> = [seconds / HOUR, seconds % HOUR / MINUTE, seconds % MINUTE]
        .iter()
        .zip(names)
        .filter(|(n, _)| **n > 0)
        .map(|(n, name)| format!("{n} {name}{}", if *n == 1 { "" } else { "s" }))
        .collect();
    match parts.split_last() {
        Some((last, before)) if !before.is_empty() => {
            let and = if es { "y" } else { "and" };
            format!("{} {and} {last}", before.join(", "))
        }
        _ => parts.concat(),
    }
}

/// "Son las 3:05 de la tarde", "It's 3:05 PM".
pub fn time_in_words(now: Stamp, lang: Language) -> String {
    let hour = match now.hour % 12 {
        0 => 12,
        h => h,
    };
    let time = format!("{hour}:{:02}", now.minute);
    match lang {
        Language::Spanish => {
            let part = match now.hour {
                0..=4 => "de la madrugada",
                5..=11 => "de la mañana",
                12..=18 => "de la tarde",
                _ => "de la noche",
            };
            let verb = if hour == 1 { "Es la" } else { "Son las" };
            format!("{verb} {time} {part}")
        }
        Language::English => {
            format!("It's {time} {}", if now.hour < 12 { "AM" } else { "PM" })
        }
    }
}

/// "Hoy es miércoles 23 de diciembre de 2026".
pub fn date_in_words(now: Stamp, lang: Language) -> String {
    const DAYS: [[&str; 2]; 7] = [
        ["domingo", "Sunday"],
        ["lunes", "Monday"],
        ["martes", "Tuesday"],
        ["miércoles", "Wednesday"],
        ["jueves", "Thursday"],
        ["viernes", "Friday"],
        ["sábado", "Saturday"],
    ];
    const MONTHS: [[&str; 2]; 12] = [
        ["enero", "January"],
        ["febrero", "February"],
        ["marzo", "March"],
        ["abril", "April"],
        ["mayo", "May"],
        ["junio", "June"],
        ["julio", "July"],
        ["agosto", "August"],
        ["septiembre", "September"],
        ["octubre", "October"],
        ["noviembre", "November"],
        ["diciembre", "December"],
    ];
    // Sakamoto's method: the day of the week from the date.
    let (m, d) = (usize::from(now.month.clamp(1, 12)), usize::from(now.day));
    let y = usize::from(now.year) - usize::from(m < 3);
    let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][m - 1];
    let weekday = (y + y / 4 - y / 100 + y / 400 + shift + d) % 7;
    match lang {
        Language::Spanish => format!(
            "Hoy es {} {d} de {} de {}",
            DAYS[weekday][0],
            MONTHS[m - 1][0],
            now.year
        ),
        Language::English => format!(
            "Today is {}, {} {d}, {}",
            DAYS[weekday][1],
            MONTHS[m - 1][1],
            now.year
        ),
    }
}

pub fn lock() -> Result<()> {
    unsafe { LockWorkStation() }.context("locking the PC")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Timer {
    /// When it ends, in milliseconds since 1970: the clock's time goes on while the PC sleeps.
    ends: u64,
    what: Option<String>,
    spanish: bool,
}

/// The timers in a file, one user of it at a time.
struct Timers(PathBuf);

/// Held while the file is read and written.
static IN_USE: Mutex<()> = Mutex::new(());
/// The Kokoro server when the last timer was set, to ring with the voice picked.
static KOKORO: Mutex<Option<tts::Kokoro>> = Mutex::new(None);

impl Timers {
    fn open() -> Result<Self> {
        Ok(Self(config::data_dir()?.join("timers.json")))
    }

    fn load(&self) -> Result<Vec<Timer>> {
        match std::fs::read_to_string(&self.0) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("{} is not readable", self.0.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// Changes the list, and gives back what `change` does.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Timer>) -> T) -> Result<T> {
        let _held = IN_USE.lock().unwrap_or_else(|e| e.into_inner());
        let mut timers = self.load()?;
        let before = timers.clone();
        let out = change(&mut timers);
        if timers != before {
            if let Some(dir) = self.0.parent() {
                std::fs::create_dir_all(dir)?;
            }
            config::replace_file(&self.0, serde_json::to_string(&timers)?)?;
        }
        Ok(out)
    }

    /// Takes out the ones that ended.
    fn due(&self, now: u64) -> Result<Vec<Timer>> {
        self.change(|timers| timers.extract_if(.., |t| t.ends <= now).collect())
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Sets a timer.
pub fn add(
    after: Duration,
    what: Option<String>,
    lang: Language,
    kokoro: Option<tts::Kokoro>,
) -> Result<()> {
    if after.is_zero() {
        bail!("a timer needs a time");
    }
    *KOKORO.lock().unwrap_or_else(|e| e.into_inner()) = kokoro;
    Timers::open()?.change(|timers| {
        timers.push(Timer {
            ends: now() + after.as_millis() as u64,
            what,
            spanish: lang == Language::Spanish,
        });
    })
}

/// How much is left of each timer, the next one first, and what it is of.
pub fn left() -> Result<Vec<(Duration, Option<String>)>> {
    let mut timers = Timers::open()?.change(|timers| timers.clone())?;
    timers.sort_by_key(|t| t.ends);
    let now = now();
    Ok(timers
        .into_iter()
        .map(|t| (Duration::from_millis(t.ends.saturating_sub(now)), t.what))
        .collect())
}

/// Whether a timer for `what` is the one asked about as `asked`: every word that counts is one of
/// its own, however the verb ends ("tome agua" and "tomar agua").
pub fn is_about(asked: &str, what: &str) -> bool {
    const LITTLE: &[&str] = &[
        "que", "tenga", "tengo", "los", "las", "una", "uno", "del", "for", "have", "need",
        "should", "can", "and", "suene", "rings", "ring", "ends",
    ];
    let words = |text: &str| -> Vec<Vec<char>> {
        apps::plain(text)
            .split_whitespace()
            .filter(|w| w.chars().count() > 2 && !LITTLE.contains(w) && !SMALL.contains(w))
            .filter(|w| !TIMER.contains(w))
            .map(|w| w.chars().collect())
            .collect()
    };
    let what = words(what);
    let asked = words(asked);
    !asked.is_empty()
        && asked.iter().all(|a| {
            what.iter().any(|w| {
                let shorter = a.len().min(w.len());
                let start = shorter.saturating_sub(2).max(3);
                a[..start] == w[..start] && a.len().abs_diff(w.len()) <= 4
            })
        })
}

/// Takes every timer out; how many there were.
pub fn cancel() -> Result<usize> {
    Timers::open()?.change(|timers| std::mem::take(timers).len())
}

/// Rings the timers as they end, for as long as Wayfinder runs.
pub fn watch(remote: Option<Remote>, config_path: &Path) {
    let speaker = tts::Speaker::new();
    let mut told = false;
    loop {
        match Timers::open().and_then(|t| t.due(now())) {
            Ok(due) => due
                .iter()
                .for_each(|t| ring(t, remote.as_ref(), &speaker, config_path)),
            // Said once: it would come back twice a second.
            Err(e) if !told => {
                told = true;
                warn!("timers: {e:#}");
            }
            Err(_) => {}
        }
        std::thread::sleep(TICK);
    }
}

fn ring(timer: &Timer, remote: Option<&Remote>, speaker: &tts::Speaker, config_path: &Path) {
    let lang = if timer.spanish {
        Language::Spanish
    } else {
        Language::English
    };
    let say = strings::for_language(lang);
    let text = match &timer.what {
        Some(what) => say.timer_reminder.replace("{what}", what),
        None => say.timer_over.to_string(),
    };
    info!("a timer ends");
    if let Some(remote) = remote {
        remote.status(Status::Answer, &text, None);
    }
    for _ in 0..RINGS {
        tts::play_and_wait(&tts::turn_tone());
        std::thread::sleep(Duration::from_millis(250));
    }
    let config = Config::load(config_path).unwrap_or_default();
    let state = State::load();
    if config.voice.speak && !state.speak_off {
        let (settings, voice) = tts::voice_for(lang, &config.voice, &state);
        let kokoro = KOKORO.lock().unwrap_or_else(|e| e.into_inner()).clone();
        speaker.say(&text, lang, &settings, voice, kokoro, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str) -> Option<(u64, Option<String>)> {
        match parse(text) {
            Some(Command::Set { after, what }) => Some((after.as_secs(), what)),
            _ => None,
        }
    }

    #[test]
    fn a_timer_is_known_by_its_words() {
        for (said, seconds) in [
            ("Avísame en 10 minutos.", 600),
            ("oye, avísame dentro de media hora por favor", 1800),
            ("Set a timer for twenty five minutes", 1500),
            ("pon un temporizador de treinta y cinco segundos", 35),
            ("Remind me in an hour and a half", 5400),
            ("despiértame en una hora y media", 5400),
            ("tell me in 1 hour and 20 minutes", 4800),
            ("ponme una alarma en 1 hora 15 minutos", 4500),
            ("set a 10 minute timer", 600),
            ("Temporizador de una hora y cuarto", 4500),
        ] {
            assert_eq!(set(said), Some((seconds, None)), "{said}");
        }
        for (said, seconds, what) in [
            (
                "Recuérdame en 10 minutos que saque la ropa",
                600,
                "saque la ropa",
            ),
            (
                "Recuérdame sacar la ropa en diez minutos.",
                600,
                "sacar la ropa",
            ),
            ("remind me in 5 minutes to call Ana", 300, "call Ana"),
            (
                "Remind me to put the cake in the oven in half an hour",
                1800,
                "put the cake in the oven",
            ),
        ] {
            assert_eq!(set(said), Some((seconds, Some(what.into()))), "{said}");
        }
        for other in [
            "avísame",
            "avísame cuando termine la descarga",
            "avísame en 10 minutos y abre Spotify",
            "remind me to call Ana",
            "recuérdame llamar a Ana en la tarde",
            "remind me in 3 days to pay",
            "avísame en 40 horas",
            "avísame en 1.5 minutos",
            "set a timer",
            "timer",
            "open the timer",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn the_rest_is_known_by_its_words() {
        for (command, said) in [
            (
                Command::Time,
                &[
                    "What time is it?",
                    "¿Qué hora es?",
                    "dime la hora",
                    "What's the time?",
                ][..],
            ),
            (Command::Date, &["¿qué día es hoy?", "What's today's date?"]),
            (
                Command::Lock,
                &[
                    "Lock the PC",
                    "bloquea la compu",
                    "lock my computer please",
                    "bloquea esta pantalla",
                ],
            ),
            (
                Command::Cancel,
                &[
                    "cancel the timer",
                    "cancela todos los temporizadores",
                    "quita la alarma",
                ],
            ),
            (Command::Left, &["¿cuánto falta?", "how much time is left?"]),
        ] {
            for text in said {
                assert_eq!(parse(text), Some(command.clone()), "{text}");
            }
        }
        for other in [
            "what time is it in Madrid?",
            "¿a qué hora es la reunión?",
            "lock the door",
            "lock the file",
            "bloquea a Ana",
            "how do I lock the PC?",
            "cancel",
            "cancel the download",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn a_timer_is_asked_about_by_what_it_is_for() {
        let until = |text: &str| match parse(text) {
            Some(Command::LeftUntil(what)) => what,
            other => panic!("{text}: {other:?}"),
        };
        for (asked, what) in [
            ("¿Cuánto falta para que tome agua?", "tomar agua"),
            ("¿cuánto tiempo falta para tomar agua?", "tome agua"),
            ("How long until I drink water?", "drink water"),
            (
                "¿cuánto falta para que saque la ropa?",
                "saque la ropa de la secadora",
            ),
            ("how much time is left to call Ana?", "call Ana"),
        ] {
            assert!(is_about(&until(asked), what), "{asked}");
        }
        for asked in [
            "¿cuánto falta para que termine la descarga?",
            "¿cuánto falta para Navidad?",
            "¿cuánto falta para que tome la medicina?",
            "how long until the meeting?",
        ] {
            assert!(!is_about(&until(asked), "tomar agua"), "{asked}");
        }
        // The timer itself, with no word of its own.
        assert_eq!(parse("¿cuánto falta para la alarma?"), Some(Command::Left));
    }

    #[test]
    fn times_are_said_as_people_do() {
        let es = |s| in_words(Duration::from_secs(s), Language::Spanish);
        assert_eq!(es(5400), "1 hora y 30 minutos");
        assert_eq!(es(61), "1 minuto y 1 segundo");
        assert_eq!(es(1799), "30 minutos");
        assert_eq!(in_words(Duration::ZERO, Language::English), "1 second");
        let at = |hour, minute| Stamp {
            year: 2026,
            month: 12,
            day: 23,
            hour,
            minute,
            second: 0,
        };
        let (en, es) = (Language::English, Language::Spanish);
        assert_eq!(time_in_words(at(13, 5), es), "Es la 1:05 de la tarde");
        assert_eq!(time_in_words(at(0, 0), es), "Son las 12:00 de la madrugada");
        assert_eq!(time_in_words(at(12, 30), en), "It's 12:30 PM");
        assert_eq!(
            date_in_words(at(0, 0), es),
            "Hoy es miércoles 23 de diciembre de 2026"
        );
        let leap = Stamp {
            year: 2028,
            month: 2,
            day: 29,
            ..at(0, 0)
        };
        assert_eq!(
            date_in_words(leap, en),
            "Today is Tuesday, February 29, 2028"
        );
    }

    #[test]
    fn a_timer_is_kept_until_it_ends() {
        let dir = std::env::temp_dir().join(format!("wayfinder-timers-{}", std::process::id()));
        let timers = Timers(dir.join("timers.json"));
        let timer = |ends| Timer {
            ends,
            what: Some("x".into()),
            spanish: true,
        };
        timers
            .change(|t| t.extend([timer(100), timer(300)]))
            .unwrap();
        assert_eq!(timers.due(50).unwrap(), []);
        // One that ended while Wayfinder was closed is there the next time, once.
        assert_eq!(timers.due(250).unwrap(), [timer(100)]);
        assert_eq!(timers.due(250).unwrap(), []);
        assert_eq!(timers.load().unwrap(), [timer(300)]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

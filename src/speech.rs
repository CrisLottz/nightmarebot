//! Speech to text with `whisper-server`: one WAV in, the text and its language out.
//!
//! Whisper always listens for the language picked in the menu: it never guesses. A short prompt
//! in that language, with the words of everyday requests and the `vocabulary` setting (app names,
//! people, projects), nudges it towards those spellings.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::audio;
use crate::brain::Language;

#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub text: String,
    /// The language Whisper detected, as it names it: "spanish", "english"…
    pub language: String,
    /// Nothing was said, by Whisper's own estimate or by how little sound there was: the text is
    /// then likely one of the lines Whisper makes up (see `is_noise`).
    pub silent: bool,
    pub took: Duration,
}

#[derive(Deserialize)]
struct VerboseJson {
    text: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    /// How sure Whisper is that nothing was said, from 0 to 1. Not every server sends it.
    #[serde(default)]
    no_speech_prob: Option<f32>,
}

impl VerboseJson {
    /// How sure Whisper is that nothing was said in the whole recording: one stretch of speech is
    /// enough for something to have been said.
    fn no_speech(&self) -> Option<f32> {
        self.segments
            .iter()
            .filter_map(|s| s.no_speech_prob)
            .reduce(f32::min)
    }
}

/// From here on, Whisper's `no_speech_prob` means silence: the limit Whisper itself uses.
const NO_SPEECH: f32 = 0.6;
/// The least time a word takes to say, however fast: less sound than this for each word of a
/// transcript, and nobody said it.
const PER_WORD: Duration = Duration::from_millis(80);

/// Whisper's prompt for each language: requests of the kind Wayfinder hears, so their words (and
/// the language) come out right over a poor microphone. Whisper reads it as the text just before
/// what it hears, so its end weighs most on how a request begins: it ends with a request that
/// opens something, the most common start, and the stop word comes first. Ending with "Para."
/// made a request that began with "Abre…" come out as "Para…". The players and their slang ("eskipea")
/// are a list, not a request. On silence Whisper writes the prompt back (see `echoes`).
fn prompt(lang: Language, vocabulary: &[String]) -> String {
    let mut prompt = match lang {
        Language::Spanish => {
            "Para. Abre la calculadora y saca la raíz cuadrada de 144. Escribe una lista. \
             Spotify y YouTube Music: eskipea, pausa, volumen. Abre la configuración de \
             Bluetooth, el bloc de notas y el explorador de archivos."
        }
        Language::English => {
            "Stop. Open the calculator and work out the square root of 144. Write a list. \
             Spotify and YouTube Music: skip, pause, volume. Open Bluetooth settings, Notepad \
             and File Explorer."
        }
    }
    .to_string();
    if !vocabulary.is_empty() {
        prompt.push(' ');
        prompt.push_str(&vocabulary.join(", "));
        prompt.push('.');
    }
    prompt
}

/// The words of a text, to compare: lower case, without marks.
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Whether Whisper only wrote back (part of) its prompt, which it does on silence. The prompt is
/// made of requests people do say, so its words alone are not an echo: they are one when nothing
/// was said (`silent`), or when nobody would say them like that (see `is_one_request`).
fn echoes(text: &str, prompt: &str, silent: bool) -> bool {
    let said = words(text);
    said.len() >= 3
        && words(prompt).join(" ").contains(&said.join(" "))
        && (silent || !is_one_request(&said, prompt))
}

/// Whether `said`, found in the prompt, is the start of one of its requests or of the things
/// listed in it ("abre la calculadora", "saca la raíz cuadrada de 144", "el bloc de notas", an
/// entry of the vocabulary). An echo runs over several of them, or starts or is cut in the
/// middle of one.
fn is_one_request(said: &[String], prompt: &str) -> bool {
    prompt.split(['.', ':', ',']).any(|piece| {
        let piece = words(piece);
        (0..piece.len())
            .filter(|&at| at == 0 || matches!(piece[at - 1].as_str(), "y" | "and"))
            .any(|at| piece[at..].starts_with(said))
    })
}

/// Whether nothing was said in the recording a transcript of `words` words came from: Whisper
/// says so, or it holds too little sound for that many words (a click, a breath).
fn nothing_said(no_speech: Option<f32>, sound: Duration, words: usize) -> bool {
    no_speech.is_some_and(|p| p >= NO_SPEECH) || sound < PER_WORD * words as u32
}

/// Writes down what was said in `lang`, from samples at `audio::RATE`. Never a guess: given
/// Spanish speech and told it is English, Whisper translates it instead of writing it down, so
/// the menu's language decides.
pub fn transcribe(
    base_url: &str,
    samples: &[f32],
    vocabulary: &[String],
    lang: Language,
) -> Result<Heard> {
    let started = Instant::now();
    let wav = audio::wav(samples);
    let boundary = "wayfinder-7c1f0b2e9a";
    let mut body = Vec::with_capacity(wav.len() + 1024);
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    };
    field("response_format", "verbose_json");
    field("temperature", "0.0");
    field("language", lang.code());
    let prompt = prompt(lang, vocabulary);
    field("prompt", &prompt);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"request.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let agent: ureq::Agent = crate::servers::local_agent()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let mut response = agent
        .post(format!("{base_url}/inference"))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body[..])
        .context("asking whisper-server")?;
    let reply: VerboseJson = response.body_mut().read_json()?;
    let mut text = clean(&reply.text);
    let silent = nothing_said(
        reply.no_speech(),
        audio::voiced(samples),
        words(&text).len(),
    );
    if echoes(&text, &prompt, silent) {
        log::info!("Whisper wrote back its prompt: nothing was said");
        text.clear();
    }
    Ok(Heard {
        text,
        language: reply.language,
        silent,
        took: started.elapsed(),
    })
}

/// Whisper marks non-speech with tags such as `[BLANK_AUDIO]` or `(music)`; those are not
/// words the user said.
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What Whisper writes for silence or noise: its training data (subtitled videos) ends many
/// clips with these lines, so it "hears" them in a quiet room.
const NOISE: &[&str] = &[
    "gracias",
    "muchas gracias",
    "gracias por ver",
    "gracias por ver el video",
    "gracias por ver el vídeo",
    "gracias por ver este video",
    "gracias por ver este vídeo",
    "muchas gracias por ver el video",
    "muchas gracias por ver el vídeo",
    "subtítulos realizados por la comunidad de amara.org",
    "subtítulos por la comunidad de amara.org",
    "suscríbete",
    "suscríbete al canal",
    "suscríbete a mi canal",
    "no olvides suscribirte",
    "no olvides suscribirte al canal",
    "nos vemos en el próximo video",
    "nos vemos en el próximo vídeo",
    "hasta la próxima",
    "música",
    "bye",
    "bye bye",
    "thanks",
    "thank you",
    "thank you very much",
    "thank you so much",
    "thanks for watching",
    "thank you for watching",
    "thank you so much for watching",
    "thank you very much for watching",
    "subtitles by the amara.org community",
    "subscribe",
    "please subscribe",
    "subscribe to my channel",
    "please subscribe to my channel",
    "don't forget to subscribe",
    "see you next time",
    "see you in the next video",
    "you",
];

/// How the lines of `NOISE`, and others like them, begin. Someone may say these ("suscríbete a
/// este canal"), so they count only when nothing seems to have been said.
const NOISE_STARTS: &[&str] = &[
    "gracias por",
    "muchas gracias por",
    "subtítulos",
    "subtitulado por",
    "traducido por",
    "suscríbete",
    "no olvides suscribirte",
    "nos vemos en",
    "thanks for",
    "thank you",
    "subtitles by",
    "captions by",
    "transcribed by",
    "translated by",
    "subscribe",
    "please subscribe",
    "don't forget to",
    "see you",
];

/// Whether a transcript is not a request: empty, a lone sound, or lines Whisper makes up on
/// silence. `silent`: nothing seems to have been said (see `Heard::silent`), so a line that only
/// begins like those is one too.
pub fn is_noise(text: &str, silent: bool) -> bool {
    // By their words: "¡Suscríbete!" is "suscríbete".
    let is_line = |sentence: &str| {
        let said = words(sentence);
        said.is_empty()
            || NOISE.iter().any(|line| words(line) == said)
            || (silent && NOISE_STARTS.iter().any(|s| said.starts_with(&words(s))))
    };
    text.chars().filter(|c| c.is_alphanumeric()).count() < 2
        || is_line(text)
        // "¡Gracias por ver el video! ¡Suscríbete!"
        || text.split_inclusive(['.', '!', '?', '…']).all(is_line)
}

/// Whisper sometimes loops at the end of a request, saying a sentence or a few words again and
/// again ("…called Test. Now we're going to create a folder called Test. Now we're going to
/// create a folder c"). The text is cut where the loop starts repeating: one copy is kept.
pub fn without_repeats(text: &str) -> String {
    // A sentence said again (three words or more).
    let mut starts = vec![0];
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?' | '…')
            && chars.peek().is_some_and(|(_, next)| next.is_whitespace())
        {
            starts.push(i + c.len_utf8());
        }
    }
    starts.push(text.len());
    let sentences: Vec<Vec<String>> = starts
        .windows(2)
        .map(|w| words(&text[w[0]..w[1]]))
        .collect();
    for i in 1..sentences.len() {
        if sentences[i].len() >= 3 && sentences[..i].contains(&sentences[i]) {
            return text[..starts[i]].trim_end().to_string();
        }
    }
    // A few words said three times in a row, without a full stop.
    let all: Vec<&str> = text.split_whitespace().collect();
    let plain = words(text);
    if plain.len() == all.len() {
        for len in 2..=8 {
            for at in 0..plain.len().saturating_sub(3 * len - 1) {
                let first = &plain[at..at + len];
                if first == &plain[at + len..at + 2 * len]
                    && first == &plain[at + 2 * len..at + 3 * len]
                {
                    return all[..at + len].join(" ");
                }
            }
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_loops_are_cut() {
        assert_eq!(
            without_repeats(
                "Open the File Manager and create a new folder called Test. Now, we're going to \
                 create a new folder called Test. Now, we're going to create a new folder called \
                 Test. Now, we're going to create a new folder c"
            ),
            "Open the File Manager and create a new folder called Test. Now, we're going to \
             create a new folder called Test."
        );
        assert_eq!(
            without_repeats("go to settings go to settings go to settings go to"),
            "go to settings"
        );
        // Said once, or said twice on purpose, it stays.
        let once = "Abre el explorador. Luego crea una carpeta.";
        assert_eq!(without_repeats(once), once);
        let twice = "Close it. Close it.";
        assert_eq!(without_repeats(twice), twice);
        assert_eq!(without_repeats("very very good"), "very very good");
    }

    #[test]
    fn the_prompt_ends_with_a_request_that_opens() {
        for (lang, opens) in [(Language::Spanish, "Abre "), (Language::English, "Open ")] {
            let prompt = prompt(lang, &[]);
            let last = prompt
                .trim_end_matches('.')
                .rsplit(". ")
                .next()
                .unwrap_or_default();
            assert!(last.starts_with(opens), "{prompt}");
        }
        assert!(prompt(Language::Spanish, &["Obsidian".into()]).ends_with(" Obsidian."));
    }

    #[test]
    fn a_request_in_the_words_of_the_prompt_is_heard() {
        let vocabulary = ["Visual Studio Code".to_string(), "Obsidian".to_string()];
        let es = prompt(Language::Spanish, &vocabulary);
        let en = prompt(Language::English, &vocabulary);
        for (text, prompt) in [
            ("Abre la calculadora.", &es),
            ("Abre la configuración de Bluetooth", &es),
            ("Abre la calculadora y saca la raíz cuadrada de 144.", &es),
            ("Saca la raíz cuadrada de 144.", &es),
            ("Escribe una lista.", &es),
            ("El bloc de notas.", &es),
            ("Open the calculator.", &en),
            ("Open Bluetooth settings", &en),
            ("Write a list", &en),
            ("Visual Studio Code.", &es),
            ("Visual Studio Code.", &en),
        ] {
            assert!(!echoes(text, prompt, false), "{text}");
            // The same words with nothing said: Whisper wrote them back.
            assert!(echoes(text, prompt, true), "{text}");
        }
        assert!(!echoes("Abre el correo de hoy", &es, true));
    }

    #[test]
    fn the_prompt_written_back_is_dropped() {
        let vocabulary = ["Obsidian".to_string(), "Visual Studio Code".to_string()];
        for lang in [Language::Spanish, Language::English] {
            let prompt = prompt(lang, &vocabulary);
            assert!(echoes(&prompt, &prompt, false), "all of it");
            // Its end, from any of its sentences on: what Whisper mostly writes back.
            for (at, _) in prompt.match_indices(". ") {
                let end = &prompt[at + 2..];
                assert!(words(end).len() < 3 || echoes(end, &prompt, false), "{end}");
            }
        }
        let es = prompt(Language::Spanish, &[]);
        for part in [
            "la raíz cuadrada de 144. Escribe una lista.",
            "eskipea, pausa, volumen.",
            "Abre la configuración de Bluetooth, el bloc de notas y el explorador de archivos.",
            "configuración de Bluetooth, el bloc",
            "Escribe una lista. Spotify y YouTube Mus",
        ] {
            assert!(echoes(part, &es, false), "{part}");
        }
    }

    #[test]
    fn whisper_or_the_sound_say_that_nothing_was_said() {
        let second = Duration::from_secs(1);
        assert!(nothing_said(Some(0.9), second, 3));
        assert!(!nothing_said(Some(0.1), second, 3));
        // A server that does not send it: a click is too short for three words.
        assert!(!nothing_said(None, second, 3));
        assert!(nothing_said(None, Duration::from_millis(60), 3));

        let read = |json: &str| -> Option<f32> {
            serde_json::from_str::<VerboseJson>(json)
                .unwrap()
                .no_speech()
        };
        assert_eq!(read(r#"{"text": "hola"}"#), None);
        assert_eq!(read(r#"{"text": "hola", "segments": [{"id": 0}]}"#), None);
        let two =
            r#"{"text": "a b", "segments": [{"no_speech_prob": 0.9}, {"no_speech_prob": 0.2}]}"#;
        assert_eq!(read(two), Some(0.2));
    }

    #[test]
    fn silence_lines_are_not_requests() {
        for text in [
            "",
            " Gracias por ver el video. ",
            "Thank you.",
            "¡Gracias por ver el video!",
            "¡Suscríbete!",
            "¡Suscríbete al canal!",
            "¡Gracias por ver el video! ¡Suscríbete!",
            "Subtítulos realizados por la comunidad de Amara.org",
            "Subtitles by the Amara.org community",
            "Thank you so much for watching!",
            "Don't forget to subscribe.",
            "- Thank you.",
        ] {
            assert!(is_noise(text, false), "{text}");
        }
        for text in [
            "¿Dónde está el historial?",
            "gracias, ahora abre el menú",
            "Gracias. Ahora abre el menú.",
            "Sí",
            "Para",
        ] {
            assert!(!is_noise(text, false), "{text}");
            assert!(!is_noise(text, true), "{text}");
        }
    }

    /// Lines that only begin like those are dropped when nothing seems to have been said.
    #[test]
    fn whisper_saying_that_nothing_was_said_drops_more_lines() {
        for text in [
            "¡Suscríbete a este canal!",
            "Subtítulos por María José Bustamante",
            "Thank you for joining us today.",
            "Gracias por acompañarnos, nos vemos en la próxima clase.",
        ] {
            assert!(!is_noise(text, false), "{text}");
            assert!(is_noise(text, true), "{text}");
        }
    }

    #[test]
    fn non_speech_tags_are_removed() {
        assert_eq!(clean(" [BLANK_AUDIO] "), "");
        assert_eq!(
            clean(" ¿Dónde está el historial? (music)"),
            "¿Dónde está el historial?"
        );
    }
}

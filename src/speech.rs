//! Speech to text with `whisper-server`: one WAV in, the text and its language out.
//!
//! Whisper always listens for the language picked in the menu: it never guesses. A short prompt
//! in that language, with the words of everyday requests and the `vocabulary` setting (app names,
//! people, projects), nudges it towards those spellings.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::brain::Language;

#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub text: String,
    /// The language Whisper detected, as it names it: "spanish", "english"…
    pub language: String,
    pub took: Duration,
}

#[derive(Deserialize)]
struct VerboseJson {
    text: String,
    #[serde(default)]
    language: String,
}

/// Whisper's prompt for each language: requests of the kind Wayfinder hears, so their words (and
/// the language) come out right over a poor microphone. Whisper reads it as the text just before
/// what it hears, so its end weighs most on how a request begins: it ends with a request that
/// opens something, the most common start, and the stop word comes first. Ending with "Para."
/// made a request that began with "Abre…" come out as "Para…". The players and their slang ("eskipea")
/// are a list, not a request: a request found whole in the prompt is taken for an echo.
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

/// Whether Whisper only wrote back (part of) its prompt, which it does on silence.
fn echoes(text: &str, prompt: &str) -> bool {
    let plain = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect::<String>()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let text = plain(text);
    text.split_whitespace().count() >= 3 && plain(prompt).contains(&text)
}

/// Writes down what was said in `lang`. Never a guess: given Spanish speech and told it is
/// English, Whisper translates it instead of writing it down, so the menu's language decides.
pub fn transcribe(
    base_url: &str,
    wav: &[u8],
    vocabulary: &[String],
    lang: Language,
) -> Result<Heard> {
    let started = Instant::now();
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
    body.extend_from_slice(wav);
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
    if echoes(&text, &prompt) {
        log::info!("Whisper wrote back its prompt: nothing was said");
        text.clear();
    }
    Ok(Heard {
        text,
        language: reply.language,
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
    "gracias por ver",
    "gracias por ver el video",
    "muchas gracias",
    "subtítulos realizados por la comunidad de amara.org",
    "subtítulos por la comunidad de amara.org",
    "gracias por ver el vídeo",
    "suscríbete",
    "música",
    "bye",
    "thanks",
    "thank you",
    "thanks for watching",
    "thank you for watching",
    "you",
];

/// Whether a transcript is not a request: empty, a lone sound, or a known silence line.
pub fn is_noise(text: &str) -> bool {
    let t = text
        .trim()
        .trim_end_matches(['.', '!', '?', '…', ' '])
        .to_lowercase();
    t.chars().filter(|c| c.is_alphanumeric()).count() < 2 || NOISE.contains(&t.as_str())
}

/// Whisper sometimes loops at the end of a request, saying a sentence or a few words again and
/// again ("…called Test. Now we're going to create a folder called Test. Now we're going to
/// create a folder c"). The text is cut where the loop starts repeating: one copy is kept.
pub fn without_repeats(text: &str) -> String {
    let words = |s: &str| -> Vec<String> {
        s.split_whitespace()
            .map(|w| {
                w.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
                    .to_lowercase()
            })
            .filter(|w| !w.is_empty())
            .collect()
    };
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
    fn silence_lines_are_not_requests() {
        assert!(is_noise(""));
        assert!(is_noise(" Gracias por ver el video. "));
        assert!(is_noise("Thank you."));
        assert!(!is_noise("¿Dónde está el historial?"));
        assert!(!is_noise("gracias, ahora abre el menú"));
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

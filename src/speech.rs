//! Speech to text with `whisper-server`: one WAV in, the text and its language out.
//!
//! Whisper detects the language of each request, so Wayfinder answers in the language you
//! spoke, unless the menu's "Language you speak" fixes it. The `vocabulary` setting goes in as Whisper's prompt, which nudges it towards those
//! spellings (app names, people, projects).

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;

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

/// `language` is a code such as `es`, or `None` to let Whisper detect it. A wrong guess is worse
/// than a mistranscription: given Spanish speech and told it is English, Whisper translates it
/// into English instead of writing it down.
pub fn transcribe(
    base_url: &str,
    wav: &[u8],
    vocabulary: &[String],
    language: Option<&str>,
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
    field("language", language.unwrap_or("auto"));
    if !vocabulary.is_empty() {
        field("prompt", &format!("{}.", vocabulary.join(", ")));
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"request.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let agent: ureq::Agent = ureq::Agent::config_builder()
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
    Ok(Heard {
        text: clean(&reply.text),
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

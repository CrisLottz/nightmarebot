//! Asking the model where something is.
//!
//! Two ways, fastest first:
//!
//! 1. **Accessibility list (about 2 s).** The model reads the numbered list of the window's
//!    elements as text and answers with an element id. No image, so the prompt is short.
//! 2. **Screenshot (about 6–10 s).** When the window has no useful accessibility tree (a canvas, a
//!    game, a virtual machine) or nothing in the list fits, the model looks at a screenshot and
//!    answers with a point in thousandths of the image (0–1000 on each axis), which is the
//!    coordinate system it was trained on.
//!
//! Every answer is forced into a JSON schema by llama-server's grammar, so a small model cannot
//! ramble or produce something that does not parse. Its "thinking" is turned off: it costs seconds
//! and adds nothing to a one-step pointing question.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::uia::UiSnapshot;

const SYSTEM: &str = "You are {name}, a desktop assistant that shows the user where things \
are on their screen. You never click: you point. `reply` is one or two short sentences: what to use \
now and, if more steps follow, what comes after. `label` is at most four words, drawn next to what \
you point at.";

/// Said at the end of each request, where a small model weighs it most. Without it, a 4B model
/// answers "nothing fits" when the option lives behind a menu (measured on Windows Calculator:
/// 3 of 5 questions right without it, 5 of 5 with it). The wording matters: these exact words were
/// measured, and small rewordings ("not visible", "point at") lost both menu questions again.
const BEHIND_A_MENU_LIST: &str = "When what the user wants is not in the list, it is usually behind \
a menu: pick the menu button that most likely leads there (\u{2630}, \"Open Navigation\", \"More \
options\", \"Settings\", a menu bar item).";
const BEHIND_A_MENU_IMAGE: &str = "When what the user wants is not visible, it is usually behind a \
menu: point at the menu button that most likely leads there (\u{2630}, \"Open Navigation\", \"More \
options\", \"Settings\", a menu bar item).";

/// The language Wayfinder answers in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Spanish,
    English,
}

impl Language {
    pub fn name(self) -> &'static str {
        match self {
            Language::Spanish => "Spanish",
            Language::English => "English",
        }
    }

    /// From the language Whisper detected: a code (`es`) or a name (`spanish`). Anything that is
    /// neither Spanish nor English is `None`.
    pub fn from_whisper(language: &str) -> Option<Self> {
        match language.trim().to_lowercase().as_str() {
            "es" | "spanish" => Some(Language::Spanish),
            "en" | "english" => Some(Language::English),
            _ => None,
        }
    }
}

/// Guesses whether a typed request is Spanish or English: Spanish punctuation and letters, then
/// common short words of each language. Spoken requests use Whisper's detected language instead.
pub fn guess_language(text: &str) -> Language {
    if text.chars().any(|c| "¿¡ñÑáéíóúÁÉÍÓÚ".contains(c)) {
        return Language::Spanish;
    }
    const ES: &[&str] = &[
        "donde", "como", "que", "el", "la", "los", "las", "de", "del", "para", "por", "en", "un",
        "una", "mi", "esta", "abre", "abrir", "cambio", "cambiar", "veo", "quiero", "puedo", "es",
    ];
    const EN: &[&str] = &[
        "the", "where", "how", "what", "is", "do", "i", "to", "my", "open", "can", "change",
        "find", "show", "me", "a", "an", "of", "in", "on",
    ];
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    let es = words.iter().filter(|w| ES.contains(&w.as_str())).count();
    let en = words.iter().filter(|w| EN.contains(&w.as_str())).count();
    if es > en {
        Language::Spanish
    } else {
        Language::English
    }
}

/// Where the model points.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// An element of the accessibility list, by id.
    Element(usize),
    /// A point in thousandths of the screenshot (0–1000 on each axis).
    Point { x: u32, y: u32 },
    /// Nothing fits.
    Nothing,
}

#[derive(Debug, Clone)]
pub struct Answer {
    pub target: Target,
    pub reply: String,
    pub label: String,
    pub took: Duration,
}

pub struct Brain {
    base_url: String,
    agent: ureq::Agent,
    system: String,
}

#[derive(Deserialize)]
struct ElementReply {
    element: Option<i64>,
    reply: String,
    label: String,
}

#[derive(Deserialize)]
struct PointReply {
    point: Option<Vec<i64>>,
    reply: String,
    label: String,
}

impl Brain {
    /// `name` is what the assistant is called (the `name` setting), so it can introduce itself.
    pub fn new(base_url: String, name: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .into();
        Self {
            base_url,
            agent,
            system: SYSTEM.replace("{name}", name),
        }
    }

    /// Way 1: choose from the accessibility list.
    pub fn point_with_elements(
        &self,
        request: &str,
        lang: Language,
        snapshot: &UiSnapshot,
        notes: &[String],
    ) -> Result<Answer> {
        let started = Instant::now();
        let prompt = element_prompt(request, lang, snapshot, notes);
        log::debug!("prompt:\n{prompt}");
        let schema = json!({
            "type": "object",
            "properties": {
                "element": { "type": ["integer", "null"] },
                "reply": { "type": "string" },
                "label": { "type": "string" }
            },
            "required": ["element", "reply", "label"]
        });
        let content = self.chat(vec![json!({ "type": "text", "text": prompt })], schema)?;
        let parsed: ElementReply = serde_json::from_str(&content)
            .with_context(|| format!("the model answered {content:?}"))?;
        let target = match parsed.element {
            Some(id) if id > 0 && snapshot.element(id as usize).is_some() => {
                Target::Element(id as usize)
            }
            _ => Target::Nothing,
        };
        Ok(Answer {
            target,
            reply: parsed.reply,
            label: parsed.label,
            took: started.elapsed(),
        })
    }

    /// Way 2: look at a screenshot (PNG) of the window.
    pub fn point_with_screenshot(
        &self,
        request: &str,
        lang: Language,
        window_title: &str,
        png: &[u8],
        notes: &[String],
    ) -> Result<Answer> {
        let started = Instant::now();
        let image = base64::engine::general_purpose::STANDARD.encode(png);
        let notes = notes_block(notes);
        let prompt = format!(
            "This is a screenshot of the window \"{window_title}\".\n{notes}\
             User: {request}\n\
             Point at the one thing the user should use next. {BEHIND_A_MENU_IMAGE} `point` is [x, y] in \
             thousandths of the image (0-1000 on each axis), or null if nothing visible can help. \
             Write `reply` and `label` in {}.",
            lang.name()
        );
        let schema = json!({
            "type": "object",
            "properties": {
                "point": {
                    "type": ["array", "null"],
                    "items": { "type": "integer", "minimum": 0, "maximum": 1000 },
                    "minItems": 2,
                    "maxItems": 2
                },
                "reply": { "type": "string" },
                "label": { "type": "string" }
            },
            "required": ["point", "reply", "label"]
        });
        let content = self.chat(
            vec![
                json!({ "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{image}") } }),
                json!({ "type": "text", "text": prompt }),
            ],
            schema,
        )?;
        let parsed: PointReply = serde_json::from_str(&content)
            .with_context(|| format!("the model answered {content:?}"))?;
        let target = match parsed.point.as_deref() {
            Some([x, y]) => Target::Point {
                x: (*x).clamp(0, 1000) as u32,
                y: (*y).clamp(0, 1000) as u32,
            },
            _ => Target::Nothing,
        };
        Ok(Answer {
            target,
            reply: parsed.reply,
            label: parsed.label,
            took: started.elapsed(),
        })
    }

    fn chat(&self, user: Vec<Value>, schema: Value) -> Result<String> {
        let body = json!({
            "messages": [
                { "role": "system", "content": self.system },
                { "role": "user", "content": user }
            ],
            "temperature": 0,
            "max_tokens": 160,
            "chat_template_kwargs": { "enable_thinking": false },
            "response_format": { "type": "json_schema", "json_schema": { "name": "answer", "schema": schema } }
        });
        let mut response = self
            .agent
            .post(format!("{}/v1/chat/completions", self.base_url))
            .send_json(&body)
            .context("asking llama-server")?;
        let value: Value = response.body_mut().read_json()?;
        let Some(content) = value["choices"][0]["message"]["content"].as_str() else {
            bail!("llama-server returned no answer: {value}");
        };
        Ok(content.to_string())
    }
}

/// Notes for the model, one per line after a blank line; nothing without notes, so the prompt
/// stays exactly the measured one.
fn notes_block(notes: &[String]) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nNotes:\n");
    for n in notes {
        out.push_str(&format!("- {n}\n"));
    }
    out
}

/// The accessibility list, one short line per element: `12 button "Settings"`. Positions are
/// left out on purpose: they cost tokens, and Wayfinder already knows each element's rectangle.
/// `notes` (what was learned before, or the user's correction) go between the list and the
/// request.
pub fn element_prompt(
    request: &str,
    lang: Language,
    snapshot: &UiSnapshot,
    notes: &[String],
) -> String {
    let mut out = format!(
        "Window: \"{}\" ({})\nElements (id kind \"name\"):\n",
        snapshot.window.title, snapshot.window.process
    );
    for e in &snapshot.elements {
        if e.name.is_empty() {
            out.push_str(&format!("{} {}\n", e.id, e.kind));
        } else {
            out.push_str(&format!("{} {} \"{}\"\n", e.id, e.kind, e.name));
        }
    }
    out.push_str(&notes_block(notes));
    out.push_str(&format!(
        "\nUser: {request}\n\
         Pick the one element the user should use next. If it takes several steps, pick the first \
         and explain the rest in `reply`. {BEHIND_A_MENU_LIST} `element` is null only when nothing on \
         the list can help. Write `reply` and `label` in {}.",
        lang.name()
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uia::{ForegroundWindow, Rect, UiElement};

    #[test]
    fn the_element_prompt_is_compact_and_ends_with_the_request() {
        let snapshot = UiSnapshot {
            window: ForegroundWindow {
                hwnd: 0,
                title: "Notes".into(),
                process: "notes.exe".into(),
                app: "notes.exe".into(),
                rect: Rect {
                    left: 0,
                    top: 0,
                    right: 800,
                    bottom: 600,
                },
            },
            elements: vec![
                UiElement {
                    id: 1,
                    name: "Settings".into(),
                    kind: "button",
                    rect: Rect::default(),
                },
                UiElement {
                    id: 2,
                    name: String::new(),
                    kind: "edit",
                    rect: Rect::default(),
                },
            ],
            total: 2,
            took_ms: 0,
        };
        let prompt = element_prompt("¿dónde cambio el tema?", Language::Spanish, &snapshot, &[]);
        assert!(prompt.starts_with("Window: \"Notes\" (notes.exe)\n"));
        assert!(prompt.contains("\n1 button \"Settings\"\n2 edit\n"));
        assert!(prompt.contains("User: ¿dónde cambio el tema?"));
        assert!(prompt.ends_with("in Spanish."));
    }

    #[test]
    fn typed_requests_are_told_apart() {
        assert_eq!(guess_language("¿dónde cambio el tema?"), Language::Spanish);
        assert_eq!(
            guess_language("donde esta la configuracion"),
            Language::Spanish
        );
        assert_eq!(
            guess_language("how do I switch to the scientific calculator?"),
            Language::English
        );
        assert_eq!(guess_language("where is the history"), Language::English);
        assert_eq!(Language::from_whisper("spanish"), Some(Language::Spanish));
        assert_eq!(Language::from_whisper("es"), Some(Language::Spanish));
        assert_eq!(Language::from_whisper("french"), None);
    }
}

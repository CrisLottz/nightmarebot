//! Models behind an OpenAI-compatible endpoint: cloud models other than Claude (OpenAI, Gemini's
//! OpenAI endpoint, OpenRouter, Groq…) and local servers other than Wayfinder's own llama.cpp
//! (Ollama, LM Studio, vLLM, a llama-server started by hand).
//!
//! A `[[models]]` entry with `base_url` (up to `/v1`) and `api_model`. The key, when the endpoint
//! needs one, is kept in the Windows Credential Manager under the endpoint's host
//! (`wayfinder-cli cloud key <model name>`), or read from `WAYFINDER_API_KEY`.
//!
//! - **Every answer is JSON in a schema**, asked for with `response_format: json_schema`. Not
//!   every endpoint takes it, nor `temperature: 0` or `max_tokens` (OpenAI's reasoning models
//!   want `max_completion_tokens`): what an endpoint refuses once is not sent again, and the
//!   question is asked again without it. Without a schema, the reply is told the schema in words
//!   and the JSON is read out of whatever it writes.
//! - **Privacy:** an endpoint on another computer is never asked about a window in `private`,
//!   as with Claude; one on this PC (`localhost`) is.
//! - **Cost:** with `input_price` and `output_price`, its answers count toward `[claude]
//!   monthly_limit_usd`, the limit for every paid model.
//! - **Pictures:** with `vision = false`, answers in words are given from the text of the
//!   window's controls alone, and the screenshot path (a window with no controls to read) is
//!   refused with a clear message instead of being sent.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::info;
use serde_json::{Value, json};

use crate::claude::{self, Prices, Spend};
use crate::clock::Stamp;
use crate::config::ModelChoice;

/// What an endpoint refused once, so it is not sent again.
#[derive(Debug, Default, Clone, Copy)]
struct Refused {
    temperature: bool,
    max_tokens: bool,
    schema: bool,
}

/// A model behind an OpenAI-compatible endpoint, ready to answer.
pub struct Endpoint {
    /// Its name in the Model menu.
    name: String,
    base_url: String,
    model: String,
    vision: bool,
    /// Sent with every question besides what Wayfinder sends (see `ModelChoice::extra_body`).
    extra: serde_json::Map<String, Value>,
    prices: Option<Prices>,
    limit_usd: f64,
    agent: ureq::Agent,
    refused: Mutex<Refused>,
}

impl Endpoint {
    pub fn new(choice: &ModelChoice, limit_usd: f64) -> Result<Self> {
        let base_url = choice.base_url.trim().trim_end_matches('/').to_string();
        if choice.api_model.trim().is_empty() {
            bail!(
                "{}: set api_model, the endpoint's name for the model, in its [[models]] entry",
                choice.name
            );
        }
        if key(&base_url).is_none() && !is_loopback(&base_url) {
            bail!(
                "there is no API key for {}: run `wayfinder-cli cloud key \"{}\"` and paste it",
                host(&base_url),
                choice.name
            );
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self {
            name: choice.name.clone(),
            base_url,
            model: choice.api_model.trim().to_string(),
            vision: choice.vision,
            extra: choice.extra_body.clone(),
            prices: choice.prices(),
            limit_usd,
            agent,
            refused: Mutex::new(Refused::default()),
        })
    }

    pub fn reads_pictures(&self) -> bool {
        self.vision
    }

    /// One question: `system`, then `parts` (text, and PNG screenshots as `data:` URLs, in the
    /// OpenAI shape), answered as JSON that matches `schema`.
    pub fn ask(
        &self,
        system: &str,
        parts: &[Value],
        schema: &str,
        max_tokens: u32,
    ) -> Result<String> {
        if !self.vision && parts.iter().any(|p| p["type"] == "image_url") {
            bail!(
                "{} does not read pictures (vision = false in its [[models]] entry): this \
                 request needs a model that does",
                self.name
            );
        }
        let paid = self.prices.filter(|_| !is_loopback(&self.base_url));
        if paid.is_some() {
            let spent = Spend::load();
            if spent.usd >= self.limit_usd {
                bail!(
                    "the paid models have used this month's limit (US${:.2} of US${:.2}, \
                     [claude] monthly_limit_usd): choose a local model in the menu",
                    spent.usd,
                    self.limit_usd
                );
            }
        }
        let started = Instant::now();
        // An endpoint that refuses a parameter is asked again without it, once per parameter.
        for _ in 0..4 {
            let refused = *self.refused.lock().unwrap_or_else(|e| e.into_inner());
            let body = self.body(system, parts, schema, max_tokens, refused)?;
            let mut request = self
                .agent
                .post(format!("{}/chat/completions", self.base_url))
                .header("Content-Type", "application/json");
            // Read each time, so a key saved again with the app open is used at once.
            if let Some(key) = key(&self.base_url) {
                request = request.header("Authorization", format!("Bearer {key}"));
            }
            let mut response = request
                .send(body.as_bytes())
                .with_context(|| format!("asking {}", host(&self.base_url)))?;
            let status = response.status().as_u16();
            let value: Value = response
                .body_mut()
                .read_json()
                .unwrap_or_else(|_| Value::Null);
            if status == 401 || status == 403 {
                bail!(
                    "{} refused the API key: run `wayfinder-cli cloud key \"{}\"` and paste it \
                     again",
                    host(&self.base_url),
                    self.name
                );
            }
            if status == 400 || status == 422 {
                let error = error_text(&value);
                if self.refuse(&error) {
                    info!(
                        "{}: asking again without what it refused ({error})",
                        self.name
                    );
                    continue;
                }
                bail!("{} answered {status}: {error}", host(&self.base_url));
            }
            if status != 200 {
                bail!(
                    "{} answered {status}: {}",
                    host(&self.base_url),
                    error_text(&value)
                );
            }
            let choice = &value["choices"][0];
            let content = choice["message"]["content"].as_str().unwrap_or_default();
            if content.trim().is_empty() {
                // A reasoning model that thought until the end of its room, and said nothing.
                if choice["finish_reason"] == "length" {
                    bail!(
                        "{} spent all its room ({max_tokens} tokens) thinking and gave no answer: \
                         turn its thinking off with extra_body in its [[models]] entry (see the \
                         README)",
                        self.name
                    );
                }
                bail!("{} returned no answer: {value}", self.name);
            }
            let answer = json_in(content)
                .with_context(|| format!("{}'s answer is not JSON: {content}", self.name))?;
            let (input, output) = (
                value["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
                value["usage"]["completion_tokens"].as_u64().unwrap_or(0),
            );
            match paid {
                Some(prices) => {
                    let cost =
                        (input as f64 * prices.input + output as f64 * prices.output) / 1_000_000.0;
                    let total = claude::record_spend(cost, input, output);
                    info!(
                        "{}: {input} tokens in, {output} out, US${cost:.5} ({}/month: \
                         US${total:.5}), {} ms",
                        self.model,
                        Stamp::now().month(),
                        started.elapsed().as_millis()
                    );
                }
                None => info!(
                    "{}: {input} tokens in, {output} out, {} ms",
                    self.model,
                    started.elapsed().as_millis()
                ),
            }
            return Ok(answer.to_string());
        }
        bail!(
            "{} kept refusing the question's parameters",
            host(&self.base_url)
        )
    }

    fn body(
        &self,
        system: &str,
        parts: &[Value],
        schema: &str,
        max_tokens: u32,
        refused: Refused,
    ) -> Result<String> {
        let system = if refused.schema {
            format!(
                "{system}\n\nAnswer with only a JSON object, no other text, that matches this \
                 JSON schema:\n{schema}"
            )
        } else {
            system.to_string()
        };
        let mut body = json!({
            "model": self.model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": parts }
            ],
        });
        if !refused.temperature {
            body["temperature"] = json!(0);
        }
        let tokens = if refused.max_tokens {
            "max_completion_tokens"
        } else {
            "max_tokens"
        };
        body[tokens] = json!(max_tokens);
        for (key, value) in &self.extra {
            body[key] = value.clone();
        }
        // The schema goes in as text, so its property order is kept.
        const SLOT: &str = "\"__schema__\"";
        if !refused.schema {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": { "name": "answer", "schema": "__schema__" }
            });
        }
        Ok(serde_json::to_string(&body)?.replacen(SLOT, schema, 1))
    }

    /// Notes a parameter the endpoint refused (from its error message); false when the error is
    /// about something else, or it was already left out.
    fn refuse(&self, error: &str) -> bool {
        let error = error.to_lowercase();
        let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        if error.contains("max_tokens") && !refused.max_tokens {
            refused.max_tokens = true;
        } else if error.contains("temperature") && !refused.temperature {
            refused.temperature = true;
        } else if ["response_format", "json_schema", "structured", "schema"]
            .iter()
            .any(|w| error.contains(w))
            && !refused.schema
        {
            refused.schema = true;
        } else {
            return false;
        }
        true
    }
}

/// The error message in an endpoint's answer (`{"error": {"message": …}}` in most).
fn error_text(value: &Value) -> String {
    value["error"]["message"]
        .as_str()
        .or_else(|| value["error"].as_str())
        .or_else(|| value["message"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| value.to_string())
}

/// The JSON object in a reply: all of it, or the first `{…}` in it (some models wrap it in a
/// code block or a sentence).
fn json_in(text: &str) -> Option<Value> {
    if let Ok(value) = serde_json::from_str::<Value>(text.trim())
        && value.is_object()
    {
        return Some(value);
    }
    let start = text.find('{')?;
    let mut depth = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in text[start..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&text[start..=start + i]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

/// The host of an endpoint's address: what its key is kept under.
pub fn host(base_url: &str) -> &str {
    let rest = base_url
        .split_once("://")
        .map_or(base_url, |(_, rest)| rest);
    rest.split(['/', '?']).next().unwrap_or(rest)
}

/// Whether the endpoint runs on this PC (its answers stay here).
pub fn is_loopback(base_url: &str) -> bool {
    let host = host(base_url).to_lowercase();
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    name == "localhost" || name == "::1" || name.starts_with("127.")
}

/// The Credential Manager entry for an endpoint's key.
pub fn credential(base_url: &str) -> String {
    format!("Wayfinder/API key for {}", host(base_url))
}

pub fn stored_key(base_url: &str) -> Option<String> {
    claude::read_credential(&credential(base_url))
}

/// The endpoint's key: the saved one, else `WAYFINDER_API_KEY`.
fn key(base_url: &str) -> Option<String> {
    stored_key(base_url).or_else(|| std::env::var("WAYFINDER_API_KEY").ok())
}

pub fn store_key(base_url: &str, key: &str) -> Result<()> {
    let key = key.trim();
    if key.len() < 16 || key.chars().any(char::is_whitespace) {
        bail!("that does not look like an API key");
    }
    claude::write_credential(&credential(base_url), key)
}

pub fn forget_key(base_url: &str) -> bool {
    claude::delete_credential(&credential(base_url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_loopback() {
        assert_eq!(host("https://openrouter.ai/api/v1"), "openrouter.ai");
        assert_eq!(host("http://localhost:11434/v1"), "localhost:11434");
        assert!(is_loopback("http://localhost:11434/v1"));
        assert!(is_loopback("http://127.0.0.1:8080/v1"));
        assert!(is_loopback("http://[::1]:1234/v1"));
        assert!(!is_loopback("https://api.openai.com/v1"));
        assert!(!is_loopback("http://192.168.1.20:11434/v1"));
        assert_eq!(
            credential("https://api.openai.com/v1"),
            "Wayfinder/API key for api.openai.com"
        );
    }

    #[test]
    fn json_is_found_in_what_a_model_writes() {
        let v = |t: &str| json_in(t).map(|v| v["reply"].as_str().unwrap_or("").to_string());
        assert_eq!(v(r#"{"reply":"ok"}"#), Some("ok".into()));
        assert_eq!(
            v("Here it is:\n```json\n{\"reply\": \"a {brace} \\\"quoted\\\"\"}\n```"),
            Some("a {brace} \"quoted\"".into())
        );
        assert_eq!(v("no json here"), None);
    }

    #[test]
    fn refused_parameters_are_left_out_once() {
        let choice = ModelChoice {
            name: "Test".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            api_model: "m".into(),
            ..ModelChoice::default()
        };
        let e = Endpoint::new(&choice, 5.0).unwrap();
        let parts = [json!({"type": "text", "text": "hi"})];
        let body = |e: &Endpoint| {
            let r = *e.refused.lock().unwrap();
            serde_json::from_str::<Value>(
                &e.body("sys", &parts, r#"{"type":"object"}"#, 99, r)
                    .unwrap(),
            )
            .unwrap()
        };
        let b = body(&e);
        assert_eq!(b["max_tokens"], 99);
        assert_eq!(b["temperature"], 0);
        assert_eq!(
            b["response_format"]["json_schema"]["schema"]["type"],
            "object"
        );
        assert!(e.refuse("Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead."));
        assert!(e.refuse("Unsupported value: 'temperature' does not support 0 with this model."));
        assert!(e.refuse("response_format json_schema is not supported"));
        assert!(!e.refuse("temperature again"), "already left out");
        assert!(!e.refuse("rate limit"));
        let b = body(&e);
        assert_eq!(b["max_completion_tokens"], 99);
        assert!(b.get("max_tokens").is_none() && b.get("temperature").is_none());
        assert!(b.get("response_format").is_none());
        assert!(
            b["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("JSON schema")
        );
    }

    #[test]
    fn an_endpoint_entry_reads_from_the_settings() {
        let text = format!(
            "{}\n[[models]]\nname = \"Cloud\"\nbase_url = \"https://example.com/v1/\"\n\
             api_model = \"m\"\nvision = false\ninput_price = 1.5\noutput_price = 3\n\
             extra_body = {{ chat_template_kwargs = {{ enable_thinking = false }} }}\n",
            include_str!("../config.example.toml")
        );
        let config = crate::config::Config::parse(&text).unwrap();
        let m = &config.model_choices()[0];
        assert!(m.is_endpoint() && m.is_remote() && !m.runs_here() && !m.is_claude());
        assert!(!m.vision);
        assert_eq!(m.prices().map(|p| p.output), Some(3.0));
        // A private window falls back to a model that runs here: there is none in this list.
        assert!(config.local_model(m).is_none());
        let e = Endpoint::new(
            &ModelChoice {
                base_url: "http://localhost:8080/v1/".into(),
                ..m.clone()
            },
            5.0,
        )
        .unwrap();
        assert_eq!(e.base_url, "http://localhost:8080/v1");
        let body: Value =
            serde_json::from_str(&e.body("s", &[], "{}", 10, Refused::default()).unwrap()).unwrap();
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
    }

    #[test]
    fn a_text_only_model_refuses_pictures() {
        let choice = ModelChoice {
            name: "Text".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            api_model: "m".into(),
            vision: false,
            ..ModelChoice::default()
        };
        let e = Endpoint::new(&choice, 5.0).unwrap();
        let parts =
            [json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}})];
        let error = e.ask("sys", &parts, "{}", 10).unwrap_err().to_string();
        assert!(error.contains("does not read pictures"), "{error}");
    }
}

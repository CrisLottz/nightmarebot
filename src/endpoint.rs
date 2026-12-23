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
//!   monthly_limit_usd`, the limit for every paid model: each one as soon as it arrives, whether
//!   it can be used or not.
//! - **Pictures:** with `vision = false`, answers in words are given from the text of the
//!   window's controls alone, and the screenshot path (a window with no controls to read) is
//!   refused with a clear message instead of being sent.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use log::info;
use serde_json::{Value, json};

use crate::claude::{self, Aside, Ledger, Prices};
use crate::config::ModelChoice;
use crate::servers::local_agent;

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
    /// What its answers cost, when it is paid: with prices in the settings, and not on this PC.
    paid: Option<Prices>,
    limit_usd: f64,
    ledger: Ledger,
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
        let agent = if is_loopback(&base_url) {
            local_agent()
        } else {
            ureq::Agent::config_builder()
        };
        let agent = agent
            .timeout_connect(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self {
            name: choice.name.clone(),
            paid: choice.prices().filter(|_| !is_loopback(&base_url)),
            base_url,
            model: choice.api_model.trim().to_string(),
            vision: choice.vision,
            extra: choice.extra_body.clone(),
            limit_usd,
            ledger: Ledger::open(),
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
        let most = (
            claude::most_input_tokens(system, parts, schema),
            u64::from(max_tokens),
        );
        let aside = match self.paid {
            Some(prices) => Some(
                self.ledger
                    .set_aside(cost(prices, most.0, most.1), self.limit_usd)?,
            ),
            None => None,
        };
        let started = Instant::now();
        match self.exchange(system, parts, schema, max_tokens) {
            Ok(value) => {
                // It is billed whatever it says: counted before looking at whether it can be used.
                self.count(aside, &value, most, started);
                self.answer_in(&value, max_tokens)
            }
            Err(failed) => {
                match aside {
                    Some(aside) if !failed.may_be_billed => aside.give_back(),
                    Some(_) => info!(
                        "{} did not answer and may bill it: counted as the most it can cost",
                        self.name
                    ),
                    None => {}
                }
                Err(failed.error)
            }
        }
    }

    /// Sends a question until the endpoint takes its parameters; returns what it answered.
    fn exchange(
        &self,
        system: &str,
        parts: &[Value],
        schema: &str,
        max_tokens: u32,
    ) -> Result<Value, Failed> {
        // An endpoint that refuses a parameter is asked again without it, once per parameter.
        for _ in 0..4 {
            let refused = *self.refused.lock().unwrap_or_else(|e| e.into_inner());
            let body = self.body(system, parts, schema, max_tokens, refused)?;
            let mut request = self
                .agent
                .post(format!("{}/chat/completions", self.base_url))
                .config()
                .timeout_global(Some(time_for(max_tokens)))
                .build()
                .header("Content-Type", "application/json");
            // Read each time, so a key saved again with the app open is used at once.
            if let Some(key) = key(&self.base_url) {
                request = request.header("Authorization", format!("Bearer {key}"));
            }
            let mut response = request.send(body.as_bytes()).map_err(|e| Failed {
                may_be_billed: may_have_arrived(&e),
                error: anyhow::Error::from(e).context(format!("asking {}", host(&self.base_url))),
            })?;
            let status = response.status().as_u16();
            let value: Value = response
                .body_mut()
                .read_json()
                .unwrap_or_else(|_| Value::Null);
            if status == 401 || status == 403 {
                return Err(anyhow!(
                    "{} refused the API key: run `wayfinder-cli cloud key \"{}\"` and paste it \
                     again",
                    host(&self.base_url),
                    self.name
                )
                .into());
            }
            if status == 400 || status == 422 {
                let error = error_text(&value);
                if self.refuse(&error) {
                    info!(
                        "{}: asking again without what it refused ({})",
                        self.name,
                        crate::logged::unquoted(&error)
                    );
                    continue;
                }
                return Err(anyhow!("{} answered {status}: {error}", host(&self.base_url)).into());
            }
            if status != 200 {
                return Err(Failed {
                    may_be_billed: claude::gave_up_waiting(status),
                    error: anyhow!(
                        "{} answered {status}: {}",
                        host(&self.base_url),
                        error_text(&value)
                    ),
                });
            }
            // Some gateways send their model's failure as an answer: nothing was written.
            if value["choices"].is_null() && !value["error"].is_null() {
                return Err(
                    anyhow!("{} answered: {}", host(&self.base_url), error_text(&value)).into(),
                );
            }
            return Ok(value);
        }
        Err(anyhow!(
            "{} kept refusing the question's parameters",
            host(&self.base_url)
        )
        .into())
    }

    /// Counts what an answer cost in place of what was set aside for it, from the token counts
    /// that come with it; one without them (or cut before them) counts as `most`, what the
    /// question and the answer can have taken.
    fn count(&self, aside: Option<Aside>, value: &Value, most: (u64, u64), started: Instant) {
        let tokens = |name: &str| value["usage"][name].as_u64();
        let counts = (tokens("prompt_tokens"), tokens("completion_tokens"));
        let (Some(prices), Some(aside)) = (self.paid, aside) else {
            info!(
                "{}: {} tokens in, {} out, {} ms",
                self.model,
                counts.0.unwrap_or(0),
                counts.1.unwrap_or(0),
                started.elapsed().as_millis()
            );
            return;
        };
        let (input, output) = match counts {
            (Some(input), Some(output)) => (input, output),
            _ => {
                info!(
                    "{}: the answer does not say how many tokens it took: counted as the most it \
                     can be",
                    self.model
                );
                most
            }
        };
        let cost = cost(prices, input, output);
        aside.settle(&self.model, cost, input, output, started.elapsed());
    }

    /// The JSON in an answer that arrived; one cut off for lack of room, as far as it got.
    fn answer_in(&self, value: &Value, max_tokens: u32) -> Result<String> {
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
            bail!("{} returned no answer: {}", self.name, reason(value));
        }
        match (json_in(content), content.find('{')) {
            (Some(answer), _) => Ok(answer.to_string()),
            (None, Some(start)) if choice["finish_reason"] == "length" => {
                Ok(content[start..].to_string())
            }
            // The answer is not repeated: it can hold what is on the user's screen.
            _ => bail!(
                "{}'s answer is not JSON ({} characters)",
                self.name,
                content.chars().count()
            ),
        }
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

/// Why an answer holds nothing, without repeating what came with it (a model's thinking can hold
/// what is on the user's screen).
pub(crate) fn reason(value: &Value) -> String {
    if !value["error"].is_null() {
        return error_text(value);
    }
    match value["choices"][0]["finish_reason"].as_str() {
        Some(reason) => format!("it ended with \"{reason}\""),
        None => "it did not have the form expected".into(),
    }
}

/// How long an answer of up to `max_tokens` may take: what a slow model on this PC needs to write
/// them, and to read a long question before.
pub(crate) fn time_for(max_tokens: u32) -> Duration {
    Duration::from_secs(u64::from(60 + max_tokens / 30).max(120))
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

/// Why a question got no answer, and whether the provider can bill it all the same.
struct Failed {
    error: anyhow::Error,
    may_be_billed: bool,
}

/// An error that came back instead of an answer: nothing to bill.
impl From<anyhow::Error> for Failed {
    fn from(error: anyhow::Error) -> Self {
        Self {
            error,
            may_be_billed: false,
        }
    }
}

/// Whether the question can have reached the endpoint when sending it failed so.
fn may_have_arrived(error: &ureq::Error) -> bool {
    use ureq::{Error, Timeout};
    let refused = |e: &std::io::Error| e.kind() == std::io::ErrorKind::ConnectionRefused;
    !match error {
        Error::HostNotFound
        | Error::ConnectionFailed
        | Error::BadUri(_)
        | Error::Http(_)
        | Error::Tls(_)
        | Error::Rustls(_)
        | Error::Timeout(Timeout::Resolve | Timeout::Connect) => true,
        Error::Io(e) => refused(e),
        _ => false,
    }
}

/// What the tokens of one question cost, in US$.
fn cost(prices: Prices, input: u64, output: u64) -> f64 {
    (input as f64 * prices.input + output as f64 * prices.output) / 1_000_000.0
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

    /// A paid endpoint that gives `answers`, one after the other (a status and a body), with a
    /// count of its own.
    fn paid(name: &str, limit_usd: f64, answers: &'static [(u16, &'static str)]) -> Endpoint {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let url = crate::stub::serve(move |asked, out| {
            assert!(asked.head.starts_with("post /v1/chat/completions "));
            assert!(asked.body.contains(r#""model":"m""#), "{}", asked.body);
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (status, body) = answers[i.min(answers.len() - 1)];
            crate::stub::json(out, status, body);
        });
        let choice = ModelChoice {
            name: "Paid".into(),
            base_url: format!("{url}/v1"),
            api_model: "m".into(),
            input_price: Some(1.0),
            output_price: Some(10.0),
            ..ModelChoice::default()
        };
        let mut endpoint = Endpoint::new(&choice, limit_usd).unwrap();
        assert!(endpoint.paid.is_none(), "on this PC, it is free");
        endpoint.paid = choice.prices();
        endpoint.ledger = Ledger(crate::stub::folder(name).join("spend.json"));
        endpoint
    }

    #[test]
    fn every_paid_answer_is_counted_even_one_that_cannot_be_used() {
        let hi = [json!({ "type": "text", "text": "hi" })];
        let thought = r#"{"choices":[{"message":{"content":""},"finish_reason":"length"}],
            "usage":{"prompt_tokens":1000,"completion_tokens":100}}"#;
        let words = r#"{"choices":[{"message":{"content":"No JSON."},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":1000,"completion_tokens":100}}"#;
        let cut = r#"{"choices":[{"message":{"content":"{\"reply\":\"on"#;
        let good = r#"{"choices":[{"message":{"content":"{\"reply\":\"ok\"}"}}]}"#;
        static ANSWERS: std::sync::OnceLock<Vec<(u16, &'static str)>> = std::sync::OnceLock::new();
        let answers = ANSWERS.get_or_init(|| {
            vec![
                (200, thought),
                (200, words),
                (200, cut),
                (200, good),
                (500, r#"{"error":{"message":"down"}}"#),
                (200, r#"{"error":{"message":"the model is down"}}"#),
            ]
        });
        let e = paid("counted", 5.0, answers);
        let ask = || e.ask("system", &hi, "{}", 200);
        let near = |usd: f64| (e.ledger.load().unwrap().usd - usd).abs() < 1e-9;
        // 1,000 tokens in at US$1 and 100 out at US$10 per million: US$0.002 each time.
        assert!(ask().unwrap_err().to_string().contains("thinking"));
        assert!(near(0.002), "{:?}", e.ledger.load().unwrap());
        let error = ask().unwrap_err().to_string();
        assert!(error.contains("not JSON") && !error.contains("No JSON."));
        assert!(near(0.004), "{:?}", e.ledger.load().unwrap());
        // Without token counts, the most it can be: 200 tokens out, and the question's.
        let most = 0.002 + claude::most_input_tokens("system", &hi, "{}") as f64 / 1e6;
        assert!(ask().is_err());
        assert!(near(0.004 + most), "{:?}", e.ledger.load().unwrap());
        assert_eq!(ask().unwrap(), r#"{"reply":"ok"}"#);
        assert!(near(0.004 + 2.0 * most), "{:?}", e.ledger.load().unwrap());
        // An error is not an answer: nothing is billed.
        assert!(ask().is_err());
        assert!(ask().unwrap_err().to_string().contains("the model is down"));
        assert!(near(0.004 + 2.0 * most), "{:?}", e.ledger.load().unwrap());
        assert_eq!(e.ledger.load().unwrap().requests, 4);
    }

    #[test]
    fn an_answer_cut_off_comes_back_as_far_as_it_got() {
        let e = paid(
            "cut",
            5.0,
            &[
                (
                    200,
                    r#"{"choices":[{"message":{"content":"Here: {\"reply\":\"Dear S"},
                        "finish_reason":"length"}]}"#,
                ),
                (
                    200,
                    r#"{"choices":[{"message":{"content":null,"reasoning":"secret"},
                        "finish_reason":"stop"}]}"#,
                ),
            ],
        );
        assert_eq!(e.ask("s", &[], "{}", 100).unwrap(), r#"{"reply":"Dear S"#);
        let error = e.ask("s", &[], "{}", 100).unwrap_err().to_string();
        assert!(error.contains("stop") && !error.contains("secret"));
    }

    #[test]
    fn answers_that_cannot_be_used_reach_the_limit_too() {
        // Each one costs US$0.002, and can cost up to US$0.0015: 500 tokens in, 100 out.
        let e = paid(
            "limit",
            0.0036,
            &[(
                200,
                r#"{"choices":[{"message":{"content":""},"finish_reason":"length"}],
                   "usage":{"prompt_tokens":1000,"completion_tokens":100}}"#,
            )],
        );
        let ask = || e.ask("s", &[], "{}", 100).unwrap_err().to_string();
        assert!(ask().contains("thinking"));
        assert!(ask().contains("thinking"));
        let refused = ask();
        assert!(refused.contains("this month's limit"), "{refused}");
        assert_eq!(e.ledger.load().unwrap().requests, 2);
    }

    #[test]
    fn a_question_without_an_answer_is_counted_only_when_it_may_be_billed() {
        let hi = [json!({ "type": "text", "text": "hi" })];
        let mut e = paid("unanswered", 5.0, &[(504, "too slow"), (429, "{}")]);
        // A gateway that stopped waiting for the model: it may have answered, and been billed.
        assert!(e.ask("s", &hi, "{}", 100).is_err());
        let held = e.ledger.load().unwrap();
        assert!(held.usd > 0.001, "{held:?}");
        assert_eq!(held.requests, 0);
        assert!(e.ask("s", &hi, "{}", 100).is_err());
        assert!((e.ledger.load().unwrap().usd - held.usd).abs() < 1e-9);
        // Nothing listens there: it never left.
        e.base_url = "http://127.0.0.1:1/v1".into();
        assert!(e.ask("s", &hi, "{}", 100).is_err());
        assert!((e.ledger.load().unwrap().usd - held.usd).abs() < 1e-9);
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

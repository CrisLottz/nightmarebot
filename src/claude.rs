//! Claude through the Anthropic API: an optional model for the tray's Model menu, billed by use.
//!
//! What it sends: the request, the window's title and its list of controls (their names, kinds
//! and the text in them) and, when that list is not enough, a screenshot of the window. Windows
//! in the `private` list never reach it: they are answered by a local model (see `voice`).
//!
//! The API key is kept in the Windows Credential Manager (`wayfinder-cli cloud key`), never in
//! the settings file; `ANTHROPIC_API_KEY` works too. Wayfinder adds up what each answer cost in
//! `claude_spend.json` and stops asking Claude for the month at `[claude] monthly_limit_usd`.
//! That count is worked out from the token counts the API returns; the account's own prepaid
//! balance is the limit that cannot be passed.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use anthropic::types::messages::{
    Base64ImageSource, Base64ImageSourceMediaType, ContentBlockParam, EffortLevel, ImageBlockParam,
    JsonOutputFormat, MessageCreateParams, MessageParam, OutputConfig, StopReason,
    ThinkingConfigAdaptive, ThinkingConfigBetweenTools, ThinkingConfigDisabled,
    ThinkingConfigParam, Usage,
};
use anyhow::{Context, Result, anyhow, bail};
use log::info;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::{HSTRING, PWSTR};

use crate::clock::Stamp;
use crate::config::data_dir;

/// The entry in the Windows Credential Manager that holds the API key.
pub const CREDENTIAL: &str = "Wayfinder/Anthropic API key";

/// A Claude model, ready to answer.
pub struct Claude {
    client: anthropic::Client,
    /// The SDK is asynchronous; Wayfinder's requests run on plain threads and wait here.
    runtime: tokio::runtime::Runtime,
    model: String,
    prices: Prices,
    limit_usd: f64,
}

/// US$ per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prices {
    pub input: f64,
    pub output: f64,
}

impl Claude {
    /// `model` is the API's model name, such as `claude-haiku-5-5`; `prices` override the ones
    /// Wayfinder knows (it refuses a model whose price it does not know, so the limit holds).
    pub fn new(model: &str, prices: Option<Prices>, limit_usd: f64) -> Result<Self> {
        let prices = prices.or_else(|| known_prices(model)).with_context(|| {
            format!(
                "Wayfinder does not know what {model} costs: set input_price and output_price \
                     (US$ per million tokens) in its [[models]] entry"
            )
        })?;
        let client = match stored_key() {
            Some(key) => anthropic::Client::new(key)?,
            None => anthropic::Client::from_env().map_err(|_| {
                anyhow!(
                    "there is no Claude API key: run `wayfinder-cli cloud key` and paste it \
                     (or set ANTHROPIC_API_KEY)"
                )
            })?,
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("claude")
            .enable_all()
            .build()?;
        Ok(Self {
            client,
            runtime,
            model: model.to_string(),
            prices,
            limit_usd,
        })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// One question: `system`, then `parts` (text, and a PNG screenshot as a `data:` URL, in the
    /// shape the local model server takes), answered as JSON that matches `schema`.
    pub fn ask(&self, system: &str, parts: &[Value], schema: &str, think: bool) -> Result<String> {
        let spent = Spend::load();
        if spent.usd >= self.limit_usd {
            bail!(
                "Claude has used this month's limit (US${:.2} of US${:.2}, [claude] \
                 monthly_limit_usd): choose a local model in the menu",
                spent.usd,
                self.limit_usd
            );
        }
        let schema: Value = serde_json::from_str(schema).context("the answer's schema")?;
        let mut content: Vec<ContentBlockParam> = Vec::new();
        for part in parts {
            match part["type"].as_str() {
                Some("text") => content.push(part["text"].as_str().unwrap_or_default().into()),
                Some("image_url") => {
                    let url = part["image_url"]["url"].as_str().unwrap_or_default();
                    let data = url
                        .strip_prefix("data:image/png;base64,")
                        .context("only PNG screenshots are sent to Claude")?;
                    let source = Base64ImageSource::builder()
                        .data(data)
                        .media_type(Base64ImageSourceMediaType::Png)
                        .build();
                    content.push(ImageBlockParam::new(source).into());
                }
                other => bail!("a part of the question Claude does not take: {other:?}"),
            }
        }
        // Thinking off answers fastest; a task that asks for thinking gets the adaptive kind.
        let quick = Quick::for_model(&self.model);
        let (thinking, low_effort) = if think {
            (ThinkingConfigAdaptive::new().into(), false)
        } else {
            quick.thinking()
        };
        let room = if think || quick == Quick::ThinkLittle {
            4096
        } else {
            1024
        };
        let mut output = OutputConfig::new().format(JsonOutputFormat::new(for_claude(schema)));
        if low_effort {
            output = output.effort(EffortLevel::Low);
        }
        let params =
            MessageCreateParams::new(self.model.as_str(), [MessageParam::user(content)], room)
                .system(system)
                .output_config(output)
                .thinking(thinking);
        let started = Instant::now();
        let message = self
            .runtime
            .block_on(async { self.client.messages().create(&params).await })
            .map_err(|e| anyhow!("Claude: {e}"))?;
        let cost = self.cost(&message.usage);
        let total = self.record(cost, &message.usage);
        info!(
            "{}: {} tokens in, {} out, US${cost:.5} ({}/month: US${total:.5}), {} ms",
            self.model,
            message.usage.input_tokens,
            message.usage.output_tokens,
            Stamp::now().month(),
            started.elapsed().as_millis()
        );
        match message.stop_reason {
            Some(StopReason::EndTurn) => Ok(message.text()),
            Some(StopReason::Refusal) => bail!("Claude declined to answer"),
            Some(StopReason::MaxTokens) => bail!("Claude's answer was cut off"),
            other => bail!("Claude stopped early: {other:?}"),
        }
    }

    /// What one answer cost, from the token counts the API returned.
    fn cost(&self, usage: &Usage) -> f64 {
        let written = usage.cache_creation_input_tokens.unwrap_or(0);
        let read = usage.cache_read_input_tokens.unwrap_or(0);
        let mut prices = self.prices;
        // Claude Haiku 5.5 costs five times as much for a prompt over 100,000 tokens.
        if self.model.starts_with("claude-haiku-5-5")
            && usage.input_tokens + written + read > 100_000
        {
            prices = Prices {
                input: prices.input * 5.0,
                output: prices.output * 5.0,
            };
        }
        let input = usage.input_tokens as f64 + written as f64 * 1.25 + read as f64 * 0.1;
        (input * prices.input + usage.output_tokens as f64 * prices.output) / 1_000_000.0
    }

    /// Adds an answer to the month's count; returns the month's total.
    fn record(&self, cost: f64, usage: &Usage) -> f64 {
        Ledger::open().add(
            cost,
            usage.input_tokens.max(0) as u64,
            usage.output_tokens.max(0) as u64,
        )
    }
}

/// Where what the paid models cost is kept, `claude_spend.json`; another file in the tests.
#[derive(Debug, Clone)]
pub(crate) struct Ledger(pub(crate) PathBuf);

impl Ledger {
    pub(crate) fn open() -> Self {
        Self(data_dir().unwrap_or_default().join("claude_spend.json"))
    }

    /// The count of the month under way.
    pub(crate) fn load(&self) -> Spend {
        let month = Stamp::now().month();
        let saved: Option<Spend> = std::fs::read_to_string(&self.0)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        match saved {
            Some(spend) if spend.month == month => spend,
            _ => Spend {
                month,
                ..Spend::default()
            },
        }
    }

    /// Adds a paid answer (Claude's, or a paid endpoint's) to the month's count; returns the
    /// month's total. Requests from the tray and the terminal must not add to it at once.
    pub(crate) fn add(&self, cost: f64, input_tokens: u64, output_tokens: u64) -> f64 {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _one_at_a_time = ONE_AT_A_TIME.lock();
        let mut spend = self.load();
        spend.usd += cost;
        spend.requests += 1;
        spend.input_tokens += input_tokens;
        spend.output_tokens += output_tokens;
        if let Err(e) = self.save(&spend) {
            log::warn!("could not save what the paid models cost: {e:#}");
        }
        spend.usd
    }

    fn save(&self, spend: &Spend) -> Result<()> {
        if let Some(dir) = self.0.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.0, serde_json::to_string_pretty(spend)?)?;
        Ok(())
    }
}

/// The most tokens one picture takes, on the models that see it at full size.
const PICTURE_TOKENS: u64 = 4_784;

/// The most tokens a question can take, for when nothing says how many it took: one for every
/// two bytes of its text (they are three or four letters long in most), and a whole picture's
/// for each picture.
pub(crate) fn most_input_tokens(system: &str, parts: &[Value], schema: &str) -> u64 {
    let mut text = system.len() + schema.len();
    let mut pictures = 0;
    for part in parts {
        match part["text"].as_str() {
            Some(t) => text += t.len(),
            None => pictures += 1,
        }
    }
    text as u64 / 2 + pictures * PICTURE_TOKENS
}

/// How a model answers without thinking, which differs between models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quick {
    /// `thinking: disabled` (Claude Haiku 5.5, Claude Sonnet 5).
    Off,
    /// `thinking: between_tools`: Claude Sonnet 5.5 refuses `disabled` and takes this instead.
    BetweenTools,
    /// Claude Opus 5.5 and Claude Fable cannot turn thinking off: adaptive at low effort.
    ThinkLittle,
}

impl Quick {
    fn for_model(model: &str) -> Self {
        if model.starts_with("claude-sonnet-5-5") {
            Quick::BetweenTools
        } else if model.starts_with("claude-opus-5-5") || model.starts_with("claude-fable") {
            Quick::ThinkLittle
        } else {
            Quick::Off
        }
    }

    /// The thinking setting to send, and whether to ask for low effort.
    fn thinking(self) -> (ThinkingConfigParam, bool) {
        match self {
            // Low effort: terser answers, which is all a step needs.
            Quick::Off => (ThinkingConfigDisabled::new().into(), true),
            Quick::BetweenTools => (ThinkingConfigBetweenTools::new().into(), false),
            Quick::ThinkLittle => (ThinkingConfigAdaptive::new().into(), true),
        }
    }
}

/// The prices Wayfinder knows, in US$ per million tokens (prompts up to 100,000 tokens).
pub fn known_prices(model: &str) -> Option<Prices> {
    let (input, output) = if model.starts_with("claude-haiku-5-5") {
        (0.10, 0.50)
    } else if model.starts_with("claude-sonnet-5") {
        (2.0, 10.0)
    } else if model.starts_with("claude-opus-5-5") {
        (4.0, 20.0)
    } else {
        return None;
    };
    Some(Prices { input, output })
}

/// What Claude cost this month.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Spend {
    /// `2026-12`: a new month starts again from zero.
    pub month: String,
    pub usd: f64,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl Spend {
    pub fn load() -> Self {
        Ledger::open().load()
    }
}

/// The local model server's schema, made acceptable to the API (which answers 400 to what it
/// does not support): no numeric or array-length limits (Wayfinder checks those itself),
/// `additionalProperties: false` on every object, and a task step's element name as plain text
/// instead of the list of the window's names. That keeps the schema the same on every step, so
/// the API compiles it once and keeps it for a day instead of compiling a new one each step.
pub fn for_claude(schema: Value) -> Value {
    match schema {
        Value::Object(object) => {
            let names_or_null = object
                .get("anyOf")
                .and_then(Value::as_array)
                .is_some_and(|a| {
                    a.len() == 2
                        && a.iter().any(|b| b.get("enum").is_some())
                        && a.iter()
                            .any(|b| b.get("type") == Some(&Value::from("null")))
                });
            if names_or_null {
                return serde_json::json!({ "type": ["string", "null"] });
            }
            let mut out = Map::new();
            for (key, value) in object {
                match key.as_str() {
                    "minimum" | "maximum" | "maxItems" | "minLength" | "maxLength" => {}
                    "minItems" if value.as_u64().is_some_and(|n| n > 1) => {}
                    _ => {
                        out.insert(key, for_claude(value));
                    }
                }
            }
            if out.contains_key("properties") {
                out.insert("additionalProperties".into(), Value::Bool(false));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(for_claude).collect()),
        other => other,
    }
}

/// The key saved with `store_key`, if any.
pub fn stored_key() -> Option<String> {
    read_credential(CREDENTIAL)
}

/// A secret kept in the Windows Credential Manager under `target`, if there is one.
pub(crate) fn read_credential(target: &str) -> Option<String> {
    // The tests run on the user's own PC: they never look at the keys kept there.
    if cfg!(test) {
        return None;
    }
    let target = HSTRING::from(target);
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        CredReadW(&target, CRED_TYPE_GENERIC, None, &mut credential).ok()?;
        let c = &*credential;
        let bytes =
            std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
        CredFree(credential as *const _);
        String::from_utf8(bytes).ok()
    }
}

/// Whether the text, without the spaces around it, has the shape of an Anthropic API key.
pub fn looks_like_key(text: &str) -> bool {
    let key = text.trim();
    key.starts_with("sk-ant-") && !key.chars().any(char::is_whitespace) && key.len() >= 40
}

/// Saves the API key in the Windows Credential Manager, for this Windows user only.
pub fn store_key(key: &str) -> Result<()> {
    if !looks_like_key(key) {
        bail!("that does not look like an Anthropic API key (they start with sk-ant-)");
    }
    write_credential(CREDENTIAL, key.trim())
}

/// Keeps a secret in the Windows Credential Manager under `target`, for this Windows user only.
pub(crate) fn write_credential(target: &str, secret: &str) -> Result<()> {
    let target = HSTRING::from(target);
    let user = HSTRING::from("wayfinder");
    let mut blob = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr() as *mut _),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_ptr() as *mut _),
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }.context("saving the key in the Credential Manager")?;
    Ok(())
}

/// Deletes the saved key; false when there was none.
pub fn forget_key() -> bool {
    delete_credential(CREDENTIAL)
}

/// Deletes a secret from the Credential Manager; false when there was none.
pub(crate) fn delete_credential(target: &str) -> bool {
    let target = HSTRING::from(target);
    unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) }.is_ok()
}

/// The API key on the clipboard, if that is what it holds; the clipboard is then emptied so the
/// key does not linger. Anything else is left where it was.
pub fn take_key_from_clipboard() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let global = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
            let pointer = GlobalLock(global) as *const u16;
            if pointer.is_null() {
                return None;
            }
            let mut len = 0;
            while *pointer.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(pointer, len));
            let _ = GlobalUnlock(global);
            Some(text)
        })()
        .filter(|text| looks_like_key(text));
        if text.is_some() {
            let _ = EmptyClipboard();
        }
        let _ = CloseClipboard();
        text.map(|key| key.trim().to_string())
    }
}

/// One line typed or pasted in the console without showing it on screen, for the API key.
pub fn read_hidden_line() -> Result<String> {
    let mut line = String::new();
    unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE)?;
        let mut mode = CONSOLE_MODE::default();
        let console = GetConsoleMode(input, &mut mode).is_ok();
        if console {
            SetConsoleMode(input, CONSOLE_MODE(mode.0 & !ENABLE_ECHO_INPUT.0))?;
        }
        let read = std::io::stdin().read_line(&mut line);
        if console {
            let _ = SetConsoleMode(input, mode);
        }
        read.context("reading the key")?;
    }
    eprintln!();
    Ok(line.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_model_is_asked_not_to_think_in_the_way_it_takes() {
        assert_eq!(Quick::for_model("claude-haiku-5-5"), Quick::Off);
        assert_eq!(Quick::for_model("claude-sonnet-5"), Quick::Off);
        assert_eq!(Quick::for_model("claude-sonnet-5-5"), Quick::BetweenTools);
        assert_eq!(Quick::for_model("claude-opus-5-5"), Quick::ThinkLittle);
        assert_eq!(Quick::for_model("claude-fable-5-2"), Quick::ThinkLittle);
        assert!(
            Quick::ThinkLittle.thinking().1,
            "low effort when it cannot stop thinking"
        );
        assert!(!Quick::BetweenTools.thinking().1);
        assert!(Quick::Off.thinking().1, "low effort for terse steps");
    }
    use serde_json::json;

    #[test]
    fn schemas_lose_what_the_api_refuses() {
        let point = json!({
            "type": "object",
            "properties": {
                "point": {
                    "type": ["array", "null"],
                    "items": { "type": "integer", "minimum": 0, "maximum": 1000 },
                    "minItems": 2,
                    "maxItems": 2
                },
                "reply": { "type": "string" }
            },
            "required": ["point", "reply"]
        });
        assert_eq!(
            for_claude(point),
            json!({
                "type": "object",
                "properties": {
                    "point": { "type": ["array", "null"], "items": { "type": "integer" } },
                    "reply": { "type": "string" }
                },
                "required": ["point", "reply"],
                "additionalProperties": false
            })
        );
    }

    #[test]
    fn a_step_names_its_element_in_plain_text() {
        let step: Value = serde_json::from_str(
            r#"{"type":"object","properties":{"reply":{"type":"string"},"action":{"enum":["click","type","press","done","stop"]},"name":{"anyOf":[{"enum":["Seven","Plus"]},{"type":"null"}]},"text":{"type":"string"}},"required":["reply","action","name","text"]}"#,
        )
        .unwrap();
        let fixed = for_claude(step);
        assert_eq!(
            fixed["properties"]["name"],
            json!({ "type": ["string", "null"] })
        );
        assert_eq!(
            fixed["properties"]["action"]["enum"],
            json!(["click", "type", "press", "done", "stop"])
        );
        assert_eq!(fixed["additionalProperties"], json!(false));
        // The order of the properties is kept: what the step is comes before the action.
        let keys: Vec<&String> = fixed["properties"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["reply", "action", "name", "text"]);
    }

    #[test]
    fn prices_are_known_for_the_current_models() {
        assert_eq!(known_prices("claude-haiku-5-5").unwrap().input, 0.10);
        assert_eq!(known_prices("claude-sonnet-5-5").unwrap().output, 10.0);
        assert!(known_prices("claude-something-else").is_none());
    }

    #[test]
    fn keys_are_checked_before_saving() {
        assert!(store_key("not a key").is_err());
        assert!(store_key("sk-ant-short").is_err());
        let fake = format!("sk-ant-test-{}", "x".repeat(40));
        assert!(looks_like_key(&format!("  {fake}\r\n")));
        assert!(!looks_like_key(&format!("{fake} and more")));
        assert!(!looks_like_key("wayfinder-cli cloud key"));
    }
}

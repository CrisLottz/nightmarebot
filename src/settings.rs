//! What the settings window reads and writes, apart from the window itself (`settings_window`).
//!
//! Saving changes `config.toml` in place: only the values that changed are written, so its
//! comments, its order and the lines left alone stay as they were. The menu's choices go to
//! `state.json`, the preferences to `preferences.md`. A template is a named copy of the settings
//! and the menu's choices; loading one, or the defaults, only fills the window, and nothing is
//! written until Save.
//!
//! The Anthropic API key is never read or written here: the window only says whether one is
//! stored (`wayfinder-cli cloud key` stores it).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

use crate::brain::Language;
use crate::config::{CaptionStyle, Config, ModelChoice, State, config_dir, parse_hotkey};

/// The longest a template's name may be.
const NAME_CHARS: usize = 40;

/// Everything the window shows, as JSON.
pub fn snapshot(config_path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(config_path)
        .with_context(|| format!("reading {}", config_path.display()))?;
    let config = Config::parse(&text)?;
    let state = State::load();
    let lang = match state.language(&config.ui_language) {
        Language::Spanish => "es",
        Language::English => "en",
    };
    let voices: Vec<Value> = crate::tts::VOICES
        .iter()
        .map(|v| {
            json!({
                "id": v.id,
                "name": v.name,
                "lang": if v.lang == Language::Spanish { "es" } else { "en" },
                "online": v.online,
            })
        })
        .collect();
    Ok(json!({
        "config": config,
        "state": state,
        "defaults": defaults(&config, &state),
        "preferences": crate::preferences::load(),
        "templates": template_names(),
        "voices": voices,
        "microphones": crate::audio::microphones().unwrap_or_default(),
        "handsFree": crate::audio::is_hands_free(&config.microphone),
        "autostart": crate::autostart::is_enabled(),
        "apiKey": crate::claude::stored_key().is_some(),
        "lang": lang,
        "glass": state.caption_style == CaptionStyle::Glass,
        "path": config_path.display().to_string(),
    }))
}

/// What the window sends to save: the whole of each part, as it shows it.
#[derive(Debug, Deserialize)]
pub struct Changes {
    pub config: Value,
    pub state: Value,
    pub preferences: Option<Vec<String>>,
    pub autostart: Option<bool>,
}

/// What saving changed, for the running app.
#[derive(Debug, Default, PartialEq)]
pub struct Saved {
    /// Something only read when Wayfinder starts changed (the hotkeys, the names, the
    /// microphone, the VMs, the menu's language).
    pub restart: bool,
    /// The caption's look changed: the running app shows the new one.
    pub caption: bool,
}

/// Checks `changes` and writes what differs from the files. Nothing is written when a value is
/// wrong.
pub fn save(config_path: &Path, changes: Changes) -> Result<Saved> {
    let text = std::fs::read_to_string(config_path).unwrap_or_default();
    let old = Config::parse(&text)?;
    let new: Config = serde_json::from_value(changes.config)
        .context("a setting has a value of the wrong kind")?;
    check(&new)?;
    let new_text = merged(
        &text,
        &serde_json::to_value(&old)?,
        &serde_json::to_value(&new)?,
    )?;
    // What is written must read back as what was asked for.
    let reread = Config::parse(&new_text).context("the settings would not read back")?;
    if serde_json::to_value(&reread)? != serde_json::to_value(&new)? {
        bail!("the settings would not read back as they were set");
    }
    let old_state = State::load();
    let new_state: State =
        serde_json::from_value(changes.state).context("a menu choice has a wrong value")?;

    let saved = Saved {
        restart: old.hotkey != new.hotkey
            || old.do_hotkey != new.do_hotkey
            || old.wake != new.wake
            || old.microphone != new.microphone
            || old.vm != new.vm
            || old.name != new.name
            || old.ui_language != new.ui_language
            || old_state.wake_off != new_state.wake_off
            || old_state.speech_language != new_state.speech_language,
        caption: old_state.caption_style != new_state.caption_style
            || old_state.caption_size != new_state.caption_size,
    };
    if new_text != text {
        write_whole(config_path, &new_text)?;
    }
    if new_state != old_state {
        new_state.save()?;
    }
    if let Some(list) = changes.preferences {
        let list: Vec<String> = list
            .iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        if list != crate::preferences::load() {
            crate::preferences::save(&list)?;
        }
    }
    if let Some(on) = changes.autostart
        && on != crate::autostart::is_enabled()
    {
        crate::autostart::set(on)?;
    }
    Ok(saved)
}

/// Writes `new` over the settings file as `save` does: only the values that differ change, the
/// rest of the file (comments, order) stays, and nothing is written unless it reads back as `new`.
pub fn write_config(config_path: &Path, new: &Config) -> Result<()> {
    let text = std::fs::read_to_string(config_path).unwrap_or_default();
    let old = Config::parse(&text)?;
    let new_text = merged(
        &text,
        &serde_json::to_value(&old)?,
        &serde_json::to_value(new)?,
    )?;
    let reread = Config::parse(&new_text).context("the settings would not read back")?;
    if serde_json::to_value(&reread)? != serde_json::to_value(new)? {
        bail!("the settings would not read back as they were set");
    }
    if new_text != text {
        write_whole(config_path, &new_text)?;
    }
    Ok(())
}

/// The values a file cannot catch by its kinds alone.
fn check(config: &Config) -> Result<()> {
    parse_hotkey(&config.hotkey).with_context(|| format!("the hotkey \"{}\"", config.hotkey))?;
    if !config.do_hotkey.trim().is_empty() {
        parse_hotkey(&config.do_hotkey)
            .with_context(|| format!("the \"do it\" hotkey \"{}\"", config.do_hotkey))?;
    }
    let accent = config.accent.trim();
    if !accent.is_empty()
        && !(accent.len() == 7
            && accent.starts_with('#')
            && accent[1..].chars().all(|c| c.is_ascii_hexdigit()))
    {
        bail!("the color \"{accent}\" is not #RRGGBB");
    }
    if config.name.trim().is_empty() {
        bail!("the name is empty");
    }
    Ok(())
}

/// Writes through a file beside it, so a failure halfway leaves the old one.
fn write_whole(path: &Path, text: &str) -> Result<()> {
    let part = path.with_extension("toml.part");
    std::fs::write(&part, text).with_context(|| format!("writing {}", part.display()))?;
    std::fs::rename(&part, path).with_context(|| format!("replacing {}", path.display()))
}

/// `text` with the values that differ between `old` and `new` changed, and nothing else.
pub fn merged(text: &str, old: &Value, new: &Value) -> Result<String> {
    let mut doc: DocumentMut = text.parse().context("the config file is not valid TOML")?;
    apply(doc.as_table_mut(), old, new, &[])?;
    let out = doc.to_string();
    // The file's own line endings stay.
    Ok(if text.contains("\r\n") {
        out.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        out
    })
}

fn apply(table: &mut Table, old: &Value, new: &Value, at: &[&str]) -> Result<()> {
    let empty = Map::new();
    let old = old.as_object().unwrap_or(&empty);
    let Some(new) = new.as_object() else {
        bail!("{} is not a table", at.join("."));
    };
    for (key, n) in new {
        let o = old.get(key).unwrap_or(&Value::Null);
        if o == n {
            continue;
        }
        let mut path = at.to_vec();
        path.push(key);
        match n {
            Value::Null => {
                table.remove(key);
            }
            Value::Object(_) => {
                let item = table
                    .entry(key)
                    .or_insert_with(|| Item::Table(Table::new()));
                let sub = item
                    .as_table_mut()
                    .with_context(|| format!("[{}] is not written as a table", path.join(".")))?;
                apply(sub, o, n, &path)?;
            }
            Value::Array(items)
                if items.iter().any(Value::is_object) || (at.is_empty() && key == "models") =>
            {
                apply_tables(table, key, o, items, &path)?;
            }
            _ => {
                let mut value =
                    to_toml(n).with_context(|| format!("{} cannot be written", path.join(".")))?;
                match table.get_mut(key) {
                    // The comment after the value stays.
                    Some(Item::Value(was)) => {
                        *value.decor_mut() = was.decor().clone();
                        *was = value;
                    }
                    _ => {
                        table.insert(key, Item::Value(value));
                    }
                }
            }
        }
    }
    Ok(())
}

/// A list of tables (`[[models]]`): each entry is matched to the one with its name, so the
/// comments above an entry stay with it when another is added or removed.
fn apply_tables(
    table: &mut Table,
    key: &str,
    old: &Value,
    new: &[Value],
    at: &[&str],
) -> Result<()> {
    if new.is_empty() {
        table.remove(key);
        return Ok(());
    }
    let name = |v: &Value| {
        v.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let old_values: Vec<Value> = old.as_array().cloned().unwrap_or_default();
    let mut old_tables: Vec<Option<Table>> = match table.get(key) {
        Some(Item::ArrayOfTables(a)) => a.iter().cloned().map(Some).collect(),
        Some(_) => bail!("{} is not written as [[{key}]] tables", at.join(".")),
        None => Vec::new(),
    };
    let mut used = vec![false; old_values.len()];
    // Each new entry: the old one with its name, else the first old one left, else a new table.
    let mut picks: Vec<Option<usize>> = new
        .iter()
        .map(|n| {
            let i = old_values
                .iter()
                .enumerate()
                .position(|(i, o)| !used[i] && name(o) == name(n) && i < old_tables.len());
            if let Some(i) = i {
                used[i] = true;
            }
            i
        })
        .collect();
    for pick in picks.iter_mut().filter(|p| p.is_none()) {
        if let Some(i) = (0..old_values.len().min(old_tables.len())).find(|&i| !used[i]) {
            used[i] = true;
            *pick = Some(i);
        }
    }
    let fresh = serde_json::to_value(ModelChoice::default())?;
    let mut out = ArrayOfTables::new();
    for (n, pick) in new.iter().zip(picks) {
        let (mut t, o) = match pick {
            Some(i) => (
                old_tables[i].take().unwrap_or_default(),
                old_values[i].clone(),
            ),
            // Only what differs from an empty entry is written.
            None => (Table::new(), fresh.clone()),
        };
        apply(&mut t, &o, n, at)?;
        out.push(t);
    }
    table.insert(key, Item::ArrayOfTables(out));
    Ok(())
}

/// A JSON value as a TOML one. A number that came from an `f32` is written as its shortest
/// decimal (1.1, not 1.100000023841858).
fn to_toml(v: &Value) -> Result<toml_edit::Value> {
    Ok(match v {
        Value::Bool(b) => (*b).into(),
        Value::String(s) => s.as_str().into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.into()
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).context("a number too big")?.into()
            } else {
                let f = n.as_f64().context("not a number")?;
                let short = f as f32;
                if f64::from(short) == f {
                    format!("{short}").parse::<f64>()?.into()
                } else {
                    f.into()
                }
            }
        }
        Value::Array(items) => {
            let mut array = toml_edit::Array::new();
            for item in items {
                array.push(to_toml(item)?);
            }
            array.into()
        }
        Value::Null | Value::Object(_) => bail!("not a plain value"),
    })
}

/// The settings as they come, except what belongs to this PC or keeps windows private: the
/// programs and models and their paths, the names' models, the blocked and private windows and
/// where the session log goes. The chosen model stays too.
pub fn defaults(current: &Config, state: &State) -> Value {
    let mut config = Config::default();
    config.llama.server = current.llama.server.clone();
    config.llama.model = current.llama.model.clone();
    config.llama.mmproj = current.llama.mmproj.clone();
    config.whisper.server = current.whisper.server.clone();
    config.whisper.model = current.whisper.model.clone();
    config.voice.python = current.voice.python.clone();
    config.voice.kokoro_models = current.voice.kokoro_models.clone();
    config.models = current.models.clone();
    config.wake.words = current.wake.words.clone();
    config.blocked_windows = current.blocked_windows.clone();
    config.journal.private = current.journal.private.clone();
    config.journal.dir = current.journal.dir.clone();
    config.journal.file = current.journal.file.clone();
    config.journal.header = current.journal.header.clone();
    let state = State {
        model: state.model.clone(),
        ..State::default()
    };
    json!({ "config": config, "state": state })
}

/// `%APPDATA%\wayfinder\templates`.
fn templates_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("templates"))
}

/// The templates' names, sorted.
pub fn template_names() -> Vec<String> {
    let mut names: Vec<String> = templates_dir()
        .ok()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            (path.extension()? == "json")
                .then(|| path.file_stem()?.to_str().map(str::to_string))
                .flatten()
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// A template's file. Its name is letters, digits, spaces, `-` and `_`, so it cannot leave the
/// folder.
fn template_file(name: &str) -> Result<PathBuf> {
    let name = name.trim();
    let fits = !name.is_empty()
        && name.chars().count() <= NAME_CHARS
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_');
    if !fits {
        bail!("a template's name is 1 to {NAME_CHARS} letters, digits, spaces, - or _");
    }
    Ok(templates_dir()?.join(format!("{name}.json")))
}

/// Saves the settings and the menu's choices as shown, under `name` (replacing one with it).
pub fn save_template(name: &str, config: Value, state: Value) -> Result<()> {
    let config: Config =
        serde_json::from_value(config).context("a setting has a value of the wrong kind")?;
    check(&config)?;
    let state: State = serde_json::from_value(state).context("a menu choice has a wrong value")?;
    let path = template_file(name)?;
    std::fs::create_dir_all(templates_dir()?)?;
    let body = json!({ "config": config, "state": state });
    std::fs::write(&path, serde_json::to_string_pretty(&body)?)
        .with_context(|| format!("writing {}", path.display()))
}

/// A template's settings and menu choices. A setting added since it was saved has its default.
pub fn load_template(name: &str) -> Result<Value> {
    let path = template_file(name)?;
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let body: Value = serde_json::from_str(&text)?;
    let config: Config = serde_json::from_value(body["config"].clone())?;
    let state: State = serde_json::from_value(body["state"].clone())?;
    Ok(json!({ "config": config, "state": state }))
}

pub fn delete_template(name: &str) -> Result<()> {
    let path = template_file(name)?;
    std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
# My settings.
name = \"Helper\"   # what it is called
hotkey = \"Ctrl+Alt+Space\"

[llama]
server = 'C:\\tools\\llama-server.exe'
port = 8231

[[models]]
name = \"Local\"
model = 'D:\\m\\a.gguf'

# A paid one.
[[models]]
name = \"Cloud\"
claude = \"claude-haiku-5-5\"
";

    fn values(text: &str) -> Value {
        serde_json::to_value(Config::parse(text).unwrap()).unwrap()
    }

    #[test]
    fn only_what_changed_is_written_and_comments_stay() {
        let old = values(FILE);
        let mut new = old.clone();
        new["name"] = json!("Guide");
        new["llama"]["port"] = json!(9000);
        new["voice"]["speed"] = json!(f64::from(1.1f32));
        let text = merged(FILE, &old, &new).unwrap();
        assert!(text.contains("# My settings."));
        assert!(text.contains("name = \"Guide\"   # what it is called"));
        assert!(text.contains("port = 9000"));
        assert!(text.contains("server = 'C:\\tools\\llama-server.exe'"));
        assert!(text.contains("speed = 1.1\n"), "{text}");
        assert!(text.contains("# A paid one."));
        assert_eq!(values(&text), new);
    }

    #[test]
    fn nothing_changed_writes_the_same_text() {
        let old = values(FILE);
        assert_eq!(merged(FILE, &old, &old).unwrap(), FILE);
        // Windows line endings too.
        let crlf = FILE.replace('\n', "\r\n");
        assert_eq!(merged(&crlf, &old, &old).unwrap(), crlf);
        let mut new = old.clone();
        new["max_steps"] = json!(25);
        let text = merged(&crlf, &old, &new).unwrap();
        assert!(text.contains("max_steps = 25\r\n") && !text.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn a_model_removed_keeps_the_comment_of_the_one_after_it() {
        let old = values(FILE);
        let mut new = old.clone();
        new["models"].as_array_mut().unwrap().remove(0);
        let text = merged(FILE, &old, &new).unwrap();
        assert!(!text.contains("Local"));
        assert!(
            text.contains("# A paid one.\n[[models]]\nname = \"Cloud\""),
            "{text}"
        );
        assert_eq!(values(&text), new);
    }

    #[test]
    fn a_model_added_writes_only_what_it_sets() {
        let old = values(FILE);
        let mut new = old.clone();
        let mut added = serde_json::to_value(ModelChoice::default()).unwrap();
        added["name"] = json!("Other");
        added["model"] = json!("D:\\m\\b.gguf");
        new["models"].as_array_mut().unwrap().push(added);
        let text = merged(FILE, &old, &new).unwrap();
        let tail = &text[text.find("name = \"Other\"").unwrap()..];
        assert_eq!(tail.lines().count(), 2, "{tail}");
        assert_eq!(values(&text), new);
    }

    #[test]
    fn wrong_values_are_caught() {
        let mut config = Config::parse(FILE).unwrap();
        assert!(check(&config).is_ok());
        config.accent = "pink".into();
        assert!(check(&config).is_err());
        config.accent = "#ff3d7f".into();
        config.hotkey = "Ctrl+Nothing+".into();
        assert!(check(&config).is_err());
    }

    #[test]
    fn a_template_name_stays_in_its_folder() {
        assert!(template_file("Para la cama").is_ok());
        assert!(template_file("..\\config").is_err());
        assert!(template_file("a/b").is_err());
        assert!(template_file("").is_err());
        assert!(template_file(&"x".repeat(NAME_CHARS + 1)).is_err());
    }

    #[test]
    fn the_defaults_keep_what_belongs_to_this_pc() {
        let config = Config::parse(FILE).unwrap();
        let state = State {
            model: "Cloud".into(),
            pace: crate::config::Pace::Fast,
            ..State::default()
        };
        let d = defaults(&config, &state);
        assert_eq!(d["config"]["name"], json!("Wayfinder"));
        assert_eq!(
            d["config"]["llama"]["server"],
            json!("C:\\tools\\llama-server.exe")
        );
        assert_eq!(d["config"]["models"].as_array().unwrap().len(), 2);
        assert_eq!(d["state"]["model"], json!("Cloud"));
        assert_eq!(d["state"]["pace"], json!("balanced"));
    }
}

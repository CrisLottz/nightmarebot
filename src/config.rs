//! Settings, read from `%APPDATA%\wayfinder\config.toml`.
//!
//! The repository ships `config.example.toml`; the real file (with local paths) lives only on the
//! user's machine. Every field has a default, so a config only needs the lines that differ.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The model that reads the screen and decides (llama.cpp's `llama-server`).
    pub llama: LlamaConfig,
    /// Speech recognition (whisper.cpp's `whisper-server`).
    pub whisper: WhisperConfig,
    /// What the assistant is called. It introduces itself with this name.
    pub name: String,
    /// Minutes without a request before both model servers are stopped to free VRAM and RAM.
    /// 0 keeps them loaded.
    pub idle_unload_minutes: u64,
    /// Longest side, in pixels, of the screenshot sent to the model. Fewer pixels, faster answers.
    pub screenshot_max_side: u32,
    /// Seconds the ring stays around what Wayfinder points at.
    pub point_seconds: f32,
    /// Windows Wayfinder must never read or touch: case-insensitive substrings of the window
    /// title or of the process name (`notepad.exe`).
    pub blocked_windows: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LlamaConfig {
    pub server: PathBuf,
    pub model: PathBuf,
    pub mmproj: PathBuf,
    pub port: u16,
    pub context: u32,
    /// Extra command-line arguments, passed as they are.
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WhisperConfig {
    pub server: PathBuf,
    pub model: PathBuf,
    pub port: u16,
    /// Names and words Whisper should expect (apps, people, projects), as a hint.
    pub vocabulary: Vec<String>,
    pub extra_args: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            llama: LlamaConfig::default(),
            whisper: WhisperConfig::default(),
            name: "Wayfinder".into(),
            idle_unload_minutes: 30,
            screenshot_max_side: 1280,
            point_seconds: 10.0,
            blocked_windows: Vec::new(),
        }
    }
}

impl Default for LlamaConfig {
    fn default() -> Self {
        Self {
            server: PathBuf::new(),
            model: PathBuf::new(),
            mmproj: PathBuf::new(),
            port: 8231,
            context: 8192,
            extra_args: Vec::new(),
        }
    }
}

impl Default for WhisperConfig {
    fn default() -> Self {
        Self {
            server: PathBuf::new(),
            model: PathBuf::new(),
            port: 8232,
            vocabulary: Vec::new(),
            extra_args: Vec::new(),
        }
    }
}

/// `%APPDATA%\wayfinder`.
pub fn config_dir() -> Result<PathBuf> {
    let appdata = std::env::var_os("APPDATA").context("APPDATA is not set")?;
    Ok(PathBuf::from(appdata).join("wayfinder"))
}

/// `%LOCALAPPDATA%\wayfinder`: logs and other files that are not settings.
pub fn data_dir() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(local).join("wayfinder"))
}

pub fn default_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.toml"))
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).context("the config file is not valid TOML")
    }

    /// Loads the config. A missing file is created from the example so the user has something to
    /// fill in, and then reported as an error.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, include_str!("../config.example.toml"))?;
            bail!(
                "created {} from the example: fill in the paths to llama-server, whisper-server and the models, then run again",
                path.display()
            );
        }
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    /// Every path the model servers need, checked before starting them.
    pub fn check_paths(&self) -> Result<()> {
        let required = [
            ("llama.server", &self.llama.server),
            ("llama.model", &self.llama.model),
            ("llama.mmproj", &self.llama.mmproj),
            ("whisper.server", &self.whisper.server),
            ("whisper.model", &self.whisper.model),
        ];
        let missing: Vec<String> = required
            .iter()
            .filter(|(_, p)| p.as_os_str().is_empty() || !p.exists())
            .map(|(name, p)| format!("{name} = {:?}", p.display().to_string()))
            .collect();
        if !missing.is_empty() {
            bail!(
                "these paths are empty or do not exist:\n  {}",
                missing.join("\n  ")
            );
        }
        Ok(())
    }

    /// Whether a window must be left alone, by its title or its process file name.
    pub fn is_blocked(&self, title: &str, process: &str) -> bool {
        let title = title.to_lowercase();
        let process = process.to_lowercase();
        self.blocked_windows.iter().any(|pattern| {
            let pattern = pattern.to_lowercase();
            !pattern.is_empty() && (title.contains(&pattern) || process.contains(&pattern))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_parses_and_keeps_the_defaults() {
        let config = Config::parse(include_str!("../config.example.toml")).unwrap();
        assert_eq!(config.idle_unload_minutes, 30);
        assert_eq!(config.llama.port, 8231);
        assert_eq!(config.whisper.port, 8232);
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        let config = Config::parse("idle_unload_minutes = 5\n[llama]\nport = 9000\n").unwrap();
        assert_eq!(config.idle_unload_minutes, 5);
        assert_eq!(config.llama.port, 9000);
        assert_eq!(config.llama.context, 8192);
        assert_eq!(config.screenshot_max_side, 1280);
    }

    #[test]
    fn blocked_windows_match_title_or_process_ignoring_case() {
        let config = Config {
            blocked_windows: vec!["KeePass".into(), "bank".into(), String::new()],
            ..Config::default()
        };
        assert!(config.is_blocked("Database - KEEPASS", "explorer.exe"));
        assert!(config.is_blocked("Home", "MyBankApp.exe"));
        assert!(!config.is_blocked("Notes", "notepad.exe"));
    }

    #[test]
    fn check_paths_lists_what_is_missing() {
        let err = Config::default().check_paths().unwrap_err().to_string();
        assert!(err.contains("llama.server"));
        assert!(err.contains("whisper.model"));
    }
}

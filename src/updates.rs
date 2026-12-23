//! Whether there is a new version of Wayfinder: off unless `check_updates` is on, since it is a
//! request to the internet.
//!
//! - Once a day it asks GitHub for the latest release of this repository. Nothing about the user
//!   or the PC goes with the question.
//! - A newer version is offered in the menu, and told once. It is only downloaded and installed
//!   when the user picks it there.
//! - The zip has to match the size and the SHA-256 GitHub gives for it; then its own
//!   `wayfinder.exe --install` replaces this one, as `Install.cmd` does.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{self, Config};
use crate::setup::{self, Download, Part};

const LATEST: &str = "https://api.github.com/repos/CrisLottz/wayfinder/releases/latest";
const DOWNLOADS: &str = "https://github.com/CrisLottz/wayfinder/releases/download/";
const DAY: u64 = 24 * 60 * 60;
/// How often it looks whether it is time to ask: the setting can be turned on meanwhile.
const LOOK: Duration = Duration::from_secs(60);
/// After a question that failed (no network), how long until the next one.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// A version that can be installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    url: String,
    size: u64,
    sha256: String,
}

/// What is kept between runs, in `update.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Seconds since 1970.
    checked_at: u64,
    latest: Option<Release>,
    /// The version the user was told about.
    told: String,
}

impl Kept {
    fn path() -> Result<PathBuf> {
        Ok(config::data_dir()?.join("update.json"))
    }

    fn load() -> Self {
        Self::path()
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> Result<()> {
        config::replace_file(&Self::path()?, serde_json::to_string_pretty(self)?)
    }

    /// Whether a day went by since the last check, or the clock was set back.
    fn is_due(&self, now: u64) -> bool {
        now < self.checked_at || now - self.checked_at >= DAY
    }
}

/// The newer version there is, as of the last check.
pub fn newer() -> Option<Release> {
    Kept::load().latest.filter(|r| is_newer(&r.version))
}

fn is_newer(version: &str) -> bool {
    numbers(version) > numbers(env!("CARGO_PKG_VERSION"))
}

/// "0.8.0" as numbers; `None` for anything else.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version
        .split('.')
        .map(|p| {
            p.parse()
                .ok()
                .filter(|_| p.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// Asks once a day for as long as the setting is on; `tell` gets a version not told before.
pub fn watch(config_path: &std::path::Path, tell: &dyn Fn(&str)) {
    let mut failed: Option<Instant> = None;
    loop {
        std::thread::sleep(LOOK);
        let on = Config::load(config_path).is_ok_and(|c| c.check_updates);
        if !on || failed.is_some_and(|f| f.elapsed() < AGAIN) || !Kept::load().is_due(now()) {
            continue;
        }
        failed = match check(tell) {
            Ok(()) => None,
            Err(e) => {
                warn!("looking for a new version: {e:#}");
                Some(Instant::now())
            }
        };
    }
}

fn check(tell: &dyn Fn(&str)) -> Result<()> {
    let latest = latest()?;
    let mut kept = Kept::load();
    kept.checked_at = now();
    let version = latest
        .as_ref()
        .map(|r| r.version.clone())
        .filter(|v| is_newer(v) && *v != kept.told);
    kept.latest = latest;
    if let Some(version) = &version {
        info!("version {version} is out");
        kept.told = version.clone();
    }
    kept.save()?;
    if let Some(version) = &version {
        tell(version);
    }
    Ok(())
}

/// The latest release, or `None` when there is none yet.
fn latest() -> Result<Option<Release>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent("wayfinder")
        .build()
        .into();
    let mut response = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("asking GitHub for the latest release")?;
    match response.status().as_u16() {
        200 => read_release(&response.body_mut().read_json()?).map(Some),
        404 => Ok(None),
        status => bail!("GitHub answered {status}"),
    }
}

/// The version and the zip of a release, as GitHub's API tells them. What it says ends up in a
/// file's name and is run, so anything unexpected is refused.
fn read_release(release: &Value) -> Result<Release> {
    let tag = release["tag_name"].as_str().unwrap_or_default();
    let version = tag
        .strip_prefix('v')
        .filter(|v| numbers(v).is_some())
        .context("the latest release has no version for a tag")?;
    let name = file_name(version);
    let zip = release["assets"]
        .as_array()
        .and_then(|all| all.iter().find(|a| a["name"] == name.as_str()))
        .with_context(|| format!("the release has no {name}"))?;
    let url = format!("{DOWNLOADS}{tag}/{name}");
    if zip["browser_download_url"] != url.as_str() {
        bail!("{name} is not where Wayfinder's releases are");
    }
    let sha256 = zip["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .with_context(|| format!("{name} has no SHA-256"))?;
    Ok(Release {
        version: version.into(),
        url,
        size: zip["size"].as_u64().context("the zip has no size")?,
        sha256: sha256.to_lowercase(),
    })
}

fn file_name(version: &str) -> String {
    format!("wayfinder-{version}-windows-x64.zip")
}

/// Downloads and checks a version, and starts its installer, which closes this Wayfinder and
/// opens the new one. Asked again meanwhile, it does nothing.
pub fn install(release: &Release) -> Result<()> {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::Relaxed) {
        return Ok(());
    }
    let done = download(release).and_then(|exe| {
        info!("installing version {}", release.version);
        std::process::Command::new(&exe)
            .arg("--install")
            .spawn()
            .with_context(|| format!("starting {}", exe.display()))?;
        Ok(())
    });
    RUNNING.store(false, Ordering::Relaxed);
    done
}

fn download(release: &Release) -> Result<PathBuf> {
    // `Download` is made for the fixed list of the setup. This one lives as long as the program,
    // which the installer is about to close.
    let fixed = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let version = &release.version;
    let zip = Download {
        id: "wayfinder",
        part: Part::Update,
        label: "Wayfinder",
        file: fixed(file_name(version)),
        url: fixed(release.url.clone()),
        sha256: fixed(release.sha256.clone()),
        size: release.size,
        unzip: Some((fixed(format!("wayfinder-{version}")), "wayfinder.exe")),
    };
    // Those of the versions before are of no use any more.
    let dir = setup::folder(Part::Update)?;
    for old in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = old.path();
        if !old.file_name().to_string_lossy().contains(version.as_str()) {
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
    setup::fetch(&zip, &|_, _| {}, &AtomicBool::new(false))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn told(version: &str) -> Value {
        let name = file_name(version);
        json!({
            "tag_name": format!("v{version}"),
            "assets": [
                { "name": format!("{name}.sha256"), "size": 100 },
                {
                    "name": name,
                    "size": 15_000_000,
                    "digest": format!("sha256:{}", "Ab".repeat(32)),
                    "browser_download_url": format!("{DOWNLOADS}v{version}/{name}"),
                },
            ],
        })
    }

    #[test]
    fn a_release_is_read_from_what_github_tells() {
        let release = read_release(&told("9.10.2")).unwrap();
        assert_eq!(release.version, "9.10.2");
        assert_eq!(release.size, 15_000_000);
        assert_eq!(release.sha256, "ab".repeat(32));
    }

    #[test]
    fn a_release_that_is_not_as_expected_is_refused() {
        let change = |key: &str, value: Value| {
            let mut release = told("9.0.0");
            release["assets"][1][key] = value;
            read_release(&release).is_err()
        };
        assert!(change(
            "browser_download_url",
            json!("https://example.com/a.zip")
        ));
        assert!(change("digest", Value::Null));
        assert!(change("digest", json!("sha256:12")));
        assert!(change("name", json!("other.zip")));
        assert!(read_release(&told(r"9.0.0\..\..")).is_err());
        assert!(read_release(&told("nightly")).is_err());
    }

    #[test]
    fn versions_are_compared_by_their_numbers() {
        assert!(numbers("0.10.0") > numbers("0.9.12"));
        assert!(numbers("+1.0.0").is_none() && numbers("1.0").is_none());
        assert!(is_newer("999.0.0"));
        assert!(!is_newer(env!("CARGO_PKG_VERSION")) && !is_newer("latest"));
    }

    #[test]
    fn it_asks_once_a_day() {
        let kept = Kept {
            checked_at: 1_000_000,
            ..Kept::default()
        };
        assert!(!kept.is_due(1_000_000 + DAY - 1));
        assert!(kept.is_due(1_000_000 + DAY));
        assert!(kept.is_due(5), "the clock was set back");
        assert!(Kept::default().is_due(now()));
    }

    #[test]
    #[ignore = "asks GitHub: `cargo test -- --ignored github_is_asked`"]
    fn github_is_asked_for_the_latest_release() {
        latest().unwrap();
    }
}

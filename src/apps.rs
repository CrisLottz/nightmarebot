//! Opening an app by name, for "do it" when a task needs another app than the window in front.
//!
//! A few everyday names ("file explorer", "configuración", "calculadora"…) go straight to the
//! program. Any other name is looked up in the Start menu's list of apps (`Get-StartApps`, which
//! has desktop programs and Store apps alike, in the language of Windows) and started through
//! `shell:AppsFolder`, as a click in the Start menu would.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// Names people use for the apps every Windows has, and what starts them.
const EVERYDAY: &[(&[&str], &str)] = &[
    (
        &[
            "file explorer",
            "explorer",
            "windows explorer",
            "file manager",
            "files",
            "explorador de archivos",
            "explorador",
            "administrador de archivos",
            "archivos",
        ],
        "explorer.exe",
    ),
    (
        &[
            "settings",
            "windows settings",
            "configuracion",
            "configuracion de windows",
            "ajustes",
        ],
        "ms-settings:",
    ),
    (&["notepad", "bloc de notas"], "notepad.exe"),
    (&["calculator", "calculadora"], "calc.exe"),
    (&["paint"], "mspaint.exe"),
    (&["control panel", "panel de control"], "control.exe"),
];

/// The Start menu's list, kept a few minutes: asking PowerShell for it takes about a second.
static START_APPS: Mutex<Option<(Instant, Vec<StartApp>)>> = Mutex::new(None);
const START_APPS_KEPT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StartApp {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "AppID")]
    pub id: String,
}

/// An app to start: its name in Windows, and how to start it.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    program: String,
    arguments: Option<String>,
}

/// The app called `name`, or `None` when no app has that name.
pub fn find(name: &str) -> Result<Option<App>> {
    let wanted = plain(name);
    if wanted.is_empty() {
        return Ok(None);
    }
    if let Some((_, program)) = EVERYDAY
        .iter()
        .find(|(names, _)| names.iter().any(|n| *n == wanted))
    {
        return Ok(Some(App {
            name: name.trim().to_string(),
            program: program.to_string(),
            arguments: None,
        }));
    }
    let found = match best_match(&wanted, &start_apps(false)?) {
        Some(app) => Some(app.clone()),
        // Installed in the last minutes, perhaps: the list is read again once.
        None => best_match(&wanted, &start_apps(true)?).cloned(),
    };
    Ok(found.map(|app| App {
        name: app.name,
        program: "explorer.exe".into(),
        arguments: Some(format!("shell:AppsFolder\\{}", app.id)),
    }))
}

impl App {
    /// Starts it, as a click in the Start menu would.
    pub fn start(&self) -> Result<()> {
        launch(&self.program, self.arguments.as_deref())
    }
}

/// The app whose name fits `wanted` (already plain) best: the same name, then one that starts
/// with it, then one that has it, then one that has all its words; the shortest name wins a tie.
pub fn best_match<'a>(wanted: &str, apps: &'a [StartApp]) -> Option<&'a StartApp> {
    let words: Vec<&str> = wanted.split_whitespace().collect();
    apps.iter()
        .filter_map(|app| {
            let name = plain(&app.name);
            let score = if name == wanted {
                4
            } else if name.starts_with(wanted) {
                3
            } else if name.contains(wanted) {
                2
            } else if words
                .iter()
                .all(|w| name.split_whitespace().any(|n| n == *w))
            {
                1
            } else {
                return None;
            };
            Some((score, std::cmp::Reverse(name.len()), app))
        })
        .max_by_key(|(score, shorter, _)| (*score, *shorter))
        .map(|(_, _, app)| app)
}

/// Lower case, without accents, articles or the word "app": how names are compared.
pub fn plain(name: &str) -> String {
    let lower: String = name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    lower
        .split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "the" | "app" | "application" | "el" | "la" | "aplicacion"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn start_apps(fresh: bool) -> Result<Vec<StartApp>> {
    let mut kept = START_APPS.lock().unwrap_or_else(|e| e.into_inner());
    if !fresh
        && let Some((at, apps)) = kept.as_ref()
        && at.elapsed() < START_APPS_KEPT
    {
        return Ok(apps.clone());
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
             Get-StartApps | Select-Object Name, AppID | ConvertTo-Json -Compress",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("asking Windows for the Start menu's apps")?;
    let text = String::from_utf8_lossy(&output.stdout);
    let text = text.trim();
    // One app comes as an object, several as a list.
    let apps: Vec<StartApp> = if text.starts_with('{') {
        vec![serde_json::from_str(text)?]
    } else {
        serde_json::from_str(text).context("reading the Start menu's apps")?
    };
    *kept = Some((Instant::now(), apps.clone()));
    Ok(apps)
}

fn launch(program: &str, arguments: Option<&str>) -> Result<()> {
    unsafe {
        // The new window may come to the front although Wayfinder is not in front itself.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let arguments = arguments.map(HSTRING::from);
        let done = ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(program),
            arguments
                .as_ref()
                .map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        // ShellExecute's own convention: more than 32 means it started.
        if done.0 as usize <= 32 {
            bail!(
                "Windows could not start {program} (error {})",
                done.0 as usize
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> StartApp {
        StartApp {
            name: name.into(),
            id: format!("id of {name}"),
        }
    }

    #[test]
    fn names_are_compared_plainly() {
        assert_eq!(plain("  The Calculadora App "), "calculadora");
        assert_eq!(plain("Configuración"), "configuracion");
        assert_eq!(plain("YouTube Music"), "youtube music");
    }

    #[test]
    fn the_closest_app_is_chosen() {
        let apps = [
            app("Google Chrome"),
            app("YouTube Music"),
            app("Microsoft Edge"),
            app("Spotify"),
            app("Spotify Uninstall"),
        ];
        let pick = |w: &str| best_match(&plain(w), &apps).map(|a| a.name.as_str());
        assert_eq!(pick("Spotify"), Some("Spotify"));
        assert_eq!(pick("chrome"), Some("Google Chrome"));
        assert_eq!(pick("youtube music"), Some("YouTube Music"));
        assert_eq!(pick("music youtube"), Some("YouTube Music"));
        assert_eq!(pick("edge"), Some("Microsoft Edge"));
        assert_eq!(pick("Photoshop"), None);
    }

    #[test]
    fn everyday_names_need_no_list() {
        let program = |w: &str| {
            let w = plain(w);
            EVERYDAY
                .iter()
                .find(|(names, _)| names.contains(&w.as_str()))
                .map(|(_, p)| *p)
        };
        assert_eq!(program("File Explorer"), Some("explorer.exe"));
        assert_eq!(program("el explorador de archivos"), Some("explorer.exe"));
        assert_eq!(program("Configuración"), Some("ms-settings:"));
        assert_eq!(program("Spotify"), None);
    }
}

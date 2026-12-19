//! NightmareBot: a local voice agent for the Windows desktop.
//!
//! This first part is the pipeline behind "Teach me", driven from the command line:
//! foreground window → accessibility tree (or a screenshot) → the local model → where to point.
//! The overlay, the hotkey and the voice come next.

mod brain;
mod capture;
mod config;
mod servers;
mod uia;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::info;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

use crate::brain::{Brain, Target, guess_language};
use crate::config::Config;
use crate::servers::Servers;
use crate::uia::Rect;

/// Fewer elements, shorter prompt, faster answer; 80 covers a busy window.
const MAX_ELEMENTS: usize = 80;
/// Below this many elements the accessibility tree is not worth asking about.
const MIN_ELEMENTS: usize = 3;

const USAGE: &str = "\
NightmareBot — a local voice agent for the Windows desktop

Usage:
  nightmarebot ask \"<request>\" [--delay S]   point at what the request needs in the foreground window
  nightmarebot uia [--delay S]               list the foreground window's accessibility elements
  nightmarebot snap <file.png> [--delay S]   save a screenshot of the foreground window
  nightmarebot servers                       start the model servers, wait for Enter, stop them

Options:
  --delay S        seconds to wait first, so you can bring the window you want to the front (default 3)
  --window <text>  use the visible window whose title contains <text> instead of the foreground one
  --config <path>  config file (default %APPDATA%\\nightmarebot\\config.toml)
";

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_timestamp_millis()
        .init();
    // Physical pixels everywhere: UI Automation rectangles, screenshots and the overlay agree.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

struct Args {
    command: String,
    positional: Vec<String>,
    delay: Duration,
    window: Option<String>,
    config: Option<PathBuf>,
}

fn parse_args(raw: Vec<String>) -> Result<Args> {
    let mut args = Args {
        command: String::new(),
        positional: Vec::new(),
        delay: Duration::from_secs(3),
        window: None,
        config: None,
    };
    let mut iter = raw.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--delay" => {
                let s: f64 = iter.next().context("--delay needs seconds")?.parse()?;
                args.delay = Duration::from_secs_f64(s.max(0.0));
            }
            "--config" => args.config = Some(iter.next().context("--config needs a path")?.into()),
            "--window" => {
                args.window = Some(iter.next().context("--window needs part of a title")?)
            }
            "-h" | "--help" => args.command = "help".into(),
            _ if args.command.is_empty() => args.command = arg,
            _ => args.positional.push(arg),
        }
    }
    Ok(args)
}

fn run(raw: Vec<String>) -> Result<()> {
    let args = parse_args(raw)?;
    let load_config = || -> Result<Config> {
        let path = match &args.config {
            Some(p) => p.clone(),
            None => config::default_path()?,
        };
        Config::load(&path)
    };
    match args.command.as_str() {
        "uia" => cmd_uia(&target(&args)?),
        "snap" => {
            let file = args.positional.first().context("snap needs a file name")?;
            cmd_snap(file, &target(&args)?)
        }
        "ask" => {
            let request = args.positional.join(" ");
            if request.trim().is_empty() {
                bail!(
                    "ask needs a request, for example: nightmarebot ask \"where do I change the theme?\""
                );
            }
            cmd_ask(&load_config()?, &request, &args)
        }
        "servers" => cmd_servers(&load_config()?),
        "" | "help" => {
            print!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command {other:?}\n\n{USAGE}"),
    }
}

/// The window a command works on: `--window <text>`, or the foreground one after `--delay`.
fn target(args: &Args) -> Result<uia::ForegroundWindow> {
    match &args.window {
        Some(needle) => uia::find_window(needle),
        None => {
            wait(args.delay);
            uia::foreground_window()
        }
    }
}

fn wait(delay: Duration) {
    if !delay.is_zero() {
        info!(
            "waiting {:.1} s: bring the window you want to the front",
            delay.as_secs_f32()
        );
        std::thread::sleep(delay);
    }
}

fn cmd_uia(window: &uia::ForegroundWindow) -> Result<()> {
    let snapshot = uia::snapshot(window.clone(), MAX_ELEMENTS)?;
    println!(
        "{} ({}) — {} of {} elements, read in {} ms\n",
        snapshot.window.title,
        snapshot.window.process,
        snapshot.elements.len(),
        snapshot.total,
        snapshot.took_ms
    );
    print!("{}", snapshot.to_prompt());
    Ok(())
}

fn cmd_snap(file: &str, window: &uia::ForegroundWindow) -> Result<()> {
    let started = Instant::now();
    let image = capture::capture(window.rect)?;
    let png = image.to_png()?;
    std::fs::write(file, &png)?;
    println!(
        "{}×{} of \"{}\" saved to {file} in {} ms",
        image.width,
        image.height,
        window.title,
        started.elapsed().as_millis()
    );
    Ok(())
}

fn cmd_servers(config: &Config) -> Result<()> {
    config.check_paths()?;
    let mut servers = Servers::new(config);
    servers.llama.ensure_running()?;
    servers.whisper.ensure_running()?;
    println!("Both servers are ready. Press Enter to stop them.");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}

fn cmd_ask(config: &Config, request: &str, args: &Args) -> Result<()> {
    let mut servers = Servers::new(config);
    let llama_url = servers.llama.base_url();
    // A llama-server already running on the port (started by hand) is used as it is.
    if ureq::get(format!("{llama_url}/health")).call().is_err() {
        config.check_paths()?;
        servers.llama.ensure_running()?;
    }
    let brain = Brain::new(llama_url);

    let window = target(args)?;
    let started = Instant::now();
    if config.is_blocked(&window.title, &window.process) {
        bail!(
            "\"{}\" ({}) is in blocked_windows: NightmareBot leaves it alone",
            window.title,
            window.process
        );
    }
    let window_rect = window.rect;
    let title = window.title.clone();
    let lang = guess_language(request);

    let snapshot = uia::snapshot(window, MAX_ELEMENTS)?;
    info!(
        "{} elements read in {} ms",
        snapshot.elements.len(),
        snapshot.took_ms
    );

    let mut answer = None;
    if snapshot.elements.len() >= MIN_ELEMENTS {
        let a = brain.point_with_elements(request, lang, &snapshot)?;
        info!(
            "accessibility answer in {} ms: {:?}",
            a.took.as_millis(),
            a.target
        );
        if a.target != Target::Nothing {
            answer = Some(a);
        }
    }
    let answer = match answer {
        Some(a) => a,
        None => {
            let shot = capture::capture(window_rect)?.fit(config.screenshot_max_side);
            let a = brain.point_with_screenshot(request, lang, &title, &shot.to_png()?)?;
            info!(
                "screenshot answer in {} ms: {:?}",
                a.took.as_millis(),
                a.target
            );
            a
        }
    };

    let place = match answer.target {
        Target::Element(id) => {
            let e = snapshot.element(id).expect("checked by the brain");
            format!("element {id}, {} \"{}\" at {:?}", e.kind, e.name, e.rect)
        }
        Target::Point { x, y } => {
            let (px, py) = to_screen(&window_rect, x, y);
            format!("point ({px}, {py}) on screen")
        }
        Target::Nothing => "nothing on screen".into(),
    };
    println!(
        "\n{}\n  label: {}\n  where: {place}\n  total: {} ms",
        answer.reply,
        answer.label,
        started.elapsed().as_millis()
    );
    Ok(())
}

/// A point in thousandths of a window's screenshot, in screen pixels.
pub fn to_screen(window: &Rect, x: u32, y: u32) -> (i32, i32) {
    (
        window.left + (window.width() as i64 * x as i64 / 1000) as i32,
        window.top + (window.height() as i64 * y as i64 / 1000) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousandths_map_to_the_window_on_screen() {
        let window = Rect {
            left: 100,
            top: 50,
            right: 1700,
            bottom: 1050,
        };
        assert_eq!(to_screen(&window, 0, 0), (100, 50));
        assert_eq!(to_screen(&window, 1000, 1000), (1700, 1050));
        assert_eq!(to_screen(&window, 68, 26), (208, 76));
    }

    #[test]
    fn arguments_take_the_command_options_and_the_rest() {
        let args = parse_args(
            ["ask", "where", "is", "it", "--delay", "0.5"]
                .map(String::from)
                .to_vec(),
        )
        .unwrap();
        assert_eq!(args.command, "ask");
        assert_eq!(args.positional.join(" "), "where is it");
        assert_eq!(args.delay, Duration::from_millis(500));
    }
}

//! `wayfinder-cli.exe`: Wayfinder's pipeline driven from a terminal, to try it, debug it and
//! measure models. The resident app is `wayfinder.exe`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::info;
use serde::Deserialize;
use wayfinder::brain::{Brain, guess_language};
use wayfinder::config::{self, Config};
use wayfinder::lessons::Lessons;
use wayfinder::overlay::{self, Mark, Overlay};
use wayfinder::servers::Servers;
use wayfinder::teach::{self, Sight};
use wayfinder::uia::{self, Rect};
use wayfinder::voice::{self, Assistant, Flags, Mode, Outcome, Phase};
use wayfinder::{audio, capture};

const USAGE: &str = "\
wayfinder-cli — Wayfinder from a terminal (the resident app is wayfinder.exe)

Usage:
  wayfinder-cli ask \"<request>\"         point at what a typed request needs in the foreground window
  wayfinder-cli listen                  the same, spoken: records the microphone until you stop talking
  wayfinder-cli do \"<task>\"             carry a task out step by step (risky steps stop: only the
                                        tray app can wait for your own click)
  wayfinder-cli bench <questions.toml>  ask a list of questions and count the right answers
  wayfinder-cli uia                     list the foreground window's accessibility elements
  wayfinder-cli snap <file.png>         save a screenshot of the foreground window
  wayfinder-cli mics                    list the microphones (for `microphone` in the settings)
  wayfinder-cli lessons                 list what Wayfinder learned from your clicks and corrections
  wayfinder-cli forget                  delete everything it learned
  wayfinder-cli servers                 start the model servers, wait for Enter, stop them

Options:
  --delay S        seconds to wait first, so you can bring the window you want to the front (default 3)
  --window <text>  use the visible window whose title contains <text> instead of the foreground one
  --screenshot     let the model see only a screenshot, not the accessibility list
  --no-overlay     answer in the terminal only, without drawing on screen
  --visible-to-capture
                   let screenshots and screen recordings see the overlay (for recording demos)
  --times N        listen: take N requests in a row (a correction needs the request before it)
  --config <path>  settings file (default %APPDATA%\\wayfinder\\config.toml)

`listen` plays the WAV file in WAYFINDER_FAKE_MIC instead of the microphone when it is set
(several, separated by `;`, one per request).
";

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_timestamp_millis()
        .init();
    wayfinder::dpi_aware();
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
    overlay: bool,
    visible_to_capture: bool,
    sight: Sight,
    times: usize,
}

fn parse_args(raw: Vec<String>) -> Result<Args> {
    let mut args = Args {
        command: String::new(),
        positional: Vec::new(),
        delay: Duration::from_secs(3),
        window: None,
        config: None,
        overlay: true,
        visible_to_capture: false,
        sight: Sight::Auto,
        times: 1,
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
            "--screenshot" => args.sight = Sight::Screenshot,
            "--times" => args.times = iter.next().context("--times needs a number")?.parse()?,
            "--no-overlay" => args.overlay = false,
            "--visible-to-capture" => args.visible_to_capture = true,
            "-h" | "--help" => args.command = "help".into(),
            _ if args.command.is_empty() => args.command = arg,
            _ => args.positional.push(arg),
        }
    }
    Ok(args)
}

fn run(raw: Vec<String>) -> Result<()> {
    let args = parse_args(raw)?;
    let config_path = match &args.config {
        Some(p) => p.clone(),
        None => config::default_path()?,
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
                    "ask needs a request, for example: wayfinder-cli ask \"where do I change the theme?\""
                );
            }
            cmd_ask(config_path, &request, &args)
        }
        "listen" => cmd_listen(config_path, &args),
        "do" => {
            let task = args.positional.join(" ");
            if task.trim().is_empty() {
                bail!(
                    "do needs a task, for example: wayfinder-cli do \"switch to scientific mode\""
                );
            }
            let mut assistant = assistant(config_path, &args)?;
            let window = target(&args)?;
            let outcome = assistant.do_typed(&task, window, &Flags::default());
            report(outcome, assistant)
        }
        "bench" => {
            let file = args
                .positional
                .first()
                .context("bench needs a questions file")?;
            cmd_bench(&Config::load(&config_path)?, file, args.sight)
        }
        "mics" => {
            for (i, name) in audio::microphones()?.iter().enumerate() {
                println!("{name}{}", if i == 0 { "   (default)" } else { "" });
            }
            Ok(())
        }
        "servers" => cmd_servers(&Config::load(&config_path)?),
        "lessons" => {
            let lessons = Lessons::load();
            if lessons.items.is_empty() {
                println!("Nothing learned yet ({}).", Lessons::path()?.display());
            }
            for l in lessons.items.iter().filter(|l| !l.path.is_empty()) {
                println!(
                    "{:<22} «{}» → {}   done ×{}  (last {})",
                    l.app,
                    l.request,
                    l.path.join(" → "),
                    l.hits,
                    l.last
                );
            }
            for l in lessons.items.iter().filter(|l| l.path.is_empty()) {
                println!(
                    "{:<22} «{}» → {} \"{}\"   {:?} ×{}  (last {})",
                    l.app, l.request, l.kind, l.name, l.how, l.hits, l.last
                );
            }
            Ok(())
        }
        "forget" => {
            let path = Lessons::path()?;
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            println!("Forgot everything it learned ({}).", path.display());
            Ok(())
        }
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
            if !args.delay.is_zero() {
                info!(
                    "waiting {:.1} s: bring the window you want to the front",
                    args.delay.as_secs_f32()
                );
                std::thread::sleep(args.delay);
            }
            uia::foreground_window()
        }
    }
}

fn cmd_uia(window: &uia::ForegroundWindow) -> Result<()> {
    let snapshot = uia::snapshot(window.clone(), teach::MAX_ELEMENTS)?;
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
    let image = capture::capture_window(window)?;
    std::fs::write(file, image.to_png()?)?;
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
    let model = voice::chosen_model(config);
    config.check_paths(&model)?;
    let mut servers = Servers::new(config, &model);
    servers.llama.ensure_running()?;
    servers.whisper.ensure_running()?;
    println!(
        "Both servers are ready ({}). Press Enter to stop them.",
        model.name
    );
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}

fn assistant(config_path: PathBuf, args: &Args) -> Result<Assistant> {
    let config = Config::load(&config_path)?;
    let overlay = if args.overlay {
        Some(Overlay::start(overlay::Options {
            point_seconds: config.point_seconds,
            visible_to_capture: args.visible_to_capture,
        })?)
    } else {
        None
    };
    let mut assistant = Assistant::new(config_path, config, overlay);
    assistant.sight = args.sight;
    Ok(assistant)
}

fn cmd_ask(config_path: PathBuf, request: &str, args: &Args) -> Result<()> {
    let mut assistant = assistant(config_path, args)?;
    let window = target(args)?;
    let outcome = assistant.answer(request, window, &Flags::default());
    report(outcome, assistant)
}

fn cmd_listen(config_path: PathBuf, args: &Args) -> Result<()> {
    let mut assistant = assistant(config_path, args)?;
    let phase = |p: Phase| {
        if p != Phase::Idle {
            info!("{p:?}");
        }
    };
    for turn in 1..args.times.max(1) {
        let window = target(args)?;
        let outcome = assistant.ask(window, &Flags::default(), &phase, Mode::Teach);
        print_outcome(&outcome);
        info!("request {turn} done; next one in 2 s");
        std::thread::sleep(Duration::from_secs(2));
    }
    let window = target(args)?;
    let outcome = assistant.ask(window, &Flags::default(), &phase, Mode::Teach);
    report(outcome, assistant)
}

fn print_outcome(outcome: &Result<Outcome>) {
    match outcome {
        Ok(Outcome::Answered {
            request,
            reply,
            label,
            place,
            took,
            from_memory,
            correction,
            ..
        }) => println!(
            "\nrequest: {request}{}{}\n{reply}\n  label: {label}\n  where: {place}\n  total: {} ms",
            if *correction { "  (correction)" } else { "" },
            if *from_memory { "  (from memory)" } else { "" },
            took.as_millis()
        ),
        Ok(Outcome::Did {
            request,
            ending,
            steps,
            took,
            ..
        }) => {
            println!("\ntask: {request}");
            for (i, step) in steps.iter().enumerate() {
                println!("  {}. {}", i + 1, step.line);
            }
            println!("  {ending:?}\n  total: {:.1} s", took.as_secs_f32());
        }
        Ok(other) => println!("\n{other:?}"),
        Err(e) => eprintln!("error: {e:#}"),
    }
}

fn report(outcome: Result<Outcome>, mut assistant: Assistant) -> Result<()> {
    let overlay = assistant.take_overlay();
    let result = match outcome {
        Err(e) => Err(e),
        ok => {
            print_outcome(&ok);
            Ok(())
        }
    };
    if let Some(o) = overlay {
        o.finish();
    }
    result
}

#[derive(Deserialize)]
struct Questions {
    question: Vec<Question>,
}

#[derive(Deserialize)]
struct Question {
    /// Part of the window's title.
    window: String,
    ask: String,
    /// Names of the elements that count as right. A name also matches an element whose name
    /// ends with ". " and it, as Calculator's "There's no history yet. History".
    answer: Vec<String>,
}

fn matches(element: &str, wanted: &[String]) -> bool {
    let element = element.trim().to_lowercase();
    wanted.iter().any(|w| {
        let w = w.trim().to_lowercase();
        element == w || element.ends_with(&format!(". {w}"))
    })
}

/// Right when the mark's centre falls on an element with one of the wanted names. Screenshot
/// answers get a few pixels of slack, since small buttons are a handful of pixels wide.
fn is_right(mark: &Mark, wanted: &[Rect]) -> bool {
    let (x, y) = match mark {
        Mark::Area(r) => r.center(),
        Mark::Spot { x, y } => (*x, *y),
    };
    wanted
        .iter()
        .any(|r| x >= r.left - 4 && x <= r.right + 4 && y >= r.top - 4 && y <= r.bottom + 4)
}

fn cmd_bench(config: &Config, file: &str, sight: Sight) -> Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {file}"))?;
    let questions: Questions = toml::from_str(&text).with_context(|| format!("in {file}"))?;
    let model = voice::chosen_model(config);
    let mut servers = Servers::new(config, &model);
    servers.llama.ensure_running()?;
    let brain = Brain::new(servers.llama.base_url(), &config.name);
    println!("{} — {:?}\n", model.name, sight);

    let (mut right, mut total_ms) = (0, 0u128);
    for q in &questions.question {
        let window = uia::find_window(&q.window)?;
        // Every element, to know where the right ones are.
        let all = uia::snapshot(window.clone(), 2000)?;
        let wanted: Vec<Rect> = all
            .elements
            .iter()
            .filter(|e| matches(&e.name, &q.answer))
            .map(|e| e.rect)
            .collect();
        if wanted.is_empty() {
            bail!("no element in \"{}\" is named {:?}", window.title, q.answer);
        }
        let started = Instant::now();
        let mut question = teach::Question::new(&q.ask, guess_language(&q.ask));
        question.sight = sight;
        let found = teach::find(&brain, config, &question, window, &mut || Ok(true))?
            .context("cancelled")?;
        let ms = started.elapsed().as_millis();
        total_ms += ms;
        let ok = found.mark.as_ref().is_some_and(|m| is_right(m, &wanted));
        right += ok as usize;
        let place: String = found.place.chars().take(60).collect();
        println!(
            "{:<4}{:>6} ms  {:<48} {place}",
            if ok { "OK" } else { "BAD" },
            ms,
            q.ask
        );
    }
    let n = questions.question.len().max(1);
    println!("\nscore {right}/{n}   average {} ms", total_ms / n as u128);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_take_the_command_options_and_the_rest() {
        let args = parse_args(
            ["ask", "where", "is", "it", "--delay", "0.5", "--screenshot"]
                .map(String::from)
                .to_vec(),
        )
        .unwrap();
        assert_eq!(args.command, "ask");
        assert_eq!(args.positional.join(" "), "where is it");
        assert_eq!(args.delay, Duration::from_millis(500));
        assert_eq!(args.sight, Sight::Screenshot);
    }

    #[test]
    fn answers_match_whole_names() {
        let wanted = vec!["Fill".to_string(), "History".to_string()];
        assert!(matches("Fill", &wanted));
        assert!(!matches("Shape fill", &wanted));
        assert!(matches("There’s no history yet. History", &wanted));
    }

    #[test]
    fn a_point_on_the_element_is_right() {
        let button = Rect {
            left: 100,
            top: 100,
            right: 120,
            bottom: 120,
        };
        assert!(is_right(&Mark::Spot { x: 122, y: 110 }, &[button]));
        assert!(!is_right(&Mark::Spot { x: 130, y: 110 }, &[button]));
        assert!(is_right(&Mark::Area(button), &[button]));
    }
}

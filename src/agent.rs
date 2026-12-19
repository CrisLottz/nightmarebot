//! "Do it": Wayfinder carries out a task in a window, one step at a time.
//!
//! Each step reads the window's accessibility list again, asks the model for the next step
//! (click an element, type into a field, press a key, or say it is done), shows the ring on what it
//! is about to use for a moment, and does it through UI Automation (see `act`).
//!
//! The safety gate is not up to the model:
//!
//! - **The user can take over at any moment.** A physical key, click or mouse movement pauses the
//!   run; the hotkey resumes it and Esc stops it.
//! - **Risky steps are left to the user.** Sending, deleting, paying, closing, accepting… (by the
//!   control's name, in English and Spanish, and the Enter key) are never done by Wayfinder: it
//!   points at the control and waits for the user's own physical click, or key. Anything else the
//!   user does instead stops the run. Input sent by programs cannot confirm.
//! - Shortcuts that close, delete or send (Enter with any modifier, Delete, Alt+F4, Ctrl+W, Ctrl+Q,
//!   Ctrl+D) are risky steps too, and the Windows key is never pressed.
//! - It stays in the app it started in (dialogs of the same app are followed) unless the task opens
//!   another app, which it then follows; it never types into a password field, stops after
//!   `max_steps`, and stops when it repeats itself.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::Result;
use log::info;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_MENU, VK_RETURN,
};

use crate::act::{self, Shortcut};
use crate::apps;
use crate::brain::{Brain, Language, Step};
use crate::overlay::{Mark, Overlay, Status};
use crate::screen;
use crate::strings::Strings;
use crate::teach::{MAX_ELEMENTS, MIN_ELEMENTS};
use crate::uia::{ForegroundWindow, Rect, UiElement};
use crate::voice::Flags;

/// How long the ring shows what is about to be used before it is used.
const PREVIEW: Duration = Duration::from_millis(350);
/// Time for the window to react before it is read again.
const SETTLE: Duration = Duration::from_millis(600);
/// A pause longer than this ends the run.
const PAUSE_LIMIT: Duration = Duration::from_secs(180);
/// The same step this many times in a row means it is stuck.
const SAME_STEP_LIMIT: usize = 4;
/// How long an app that was opened has to come to the front.
const APP_START: Duration = Duration::from_secs(10);

/// The user's side of the safety gate. The resident app implements it with low-level input hooks;
/// the terminal has none, so there risky steps simply stop the run.
pub trait Gate: Send + Sync {
    /// Watch the user's physical input from now on (it pauses the run), or stop watching.
    fn watch(&self, on: bool);
    /// Waits for the user to do a risky step themselves: a physical click inside `rect`, or the
    /// physical `key`. Returns whether they did; anything else they do, Esc, or a minute of
    /// nothing, is a no.
    fn confirm(&self, flags: &Flags, rect: Option<Rect>, key: Option<u16>) -> bool;
}

/// The terminal's gate: nobody can confirm.
pub struct NoGate;

impl Gate for NoGate {
    fn watch(&self, _on: bool) {}
    fn confirm(&self, _flags: &Flags, _rect: Option<Rect>, _key: Option<u16>) -> bool {
        false
    }
}

pub struct Task<'a> {
    pub request: &'a str,
    pub lang: Language,
    pub window: ForegroundWindow,
    pub max_steps: usize,
    /// What worked before for a similar task.
    pub notes: Vec<String>,
    /// Let the model reason before each step: slower, and far better at keeping track.
    pub think: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ending {
    /// The model says the task is finished; its words.
    Done(String),
    /// It could not go on; why.
    Stopped(String),
    Cancelled,
}

/// A step that was carried out.
#[derive(Debug, Clone, PartialEq)]
pub struct DoneStep {
    /// As the model reads it back: `click button "Seven"`.
    pub line: String,
    pub action: String,
    pub kind: &'static str,
    pub name: String,
    /// The user did it (a risky step they confirmed by doing it).
    pub by_user: bool,
}

#[derive(Debug)]
pub struct Report {
    pub ending: Ending,
    pub steps: Vec<DoneStep>,
    pub took: Duration,
}

/// Runs a task to its end. `blocked` says why a window must not be touched, if it must not.
pub fn run(
    brain: &Brain,
    task: &Task,
    flags: &Flags,
    gate: &dyn Gate,
    overlay: Option<&Overlay>,
    say: &Strings,
    blocked: &dyn Fn(&ForegroundWindow) -> Option<String>,
) -> Result<Report> {
    let started = Instant::now();
    let mut steps = Vec::new();
    gate.watch(true);
    let ending = steps_until_the_end(brain, task, flags, gate, overlay, say, blocked, &mut steps);
    gate.watch(false);
    Ok(Report {
        ending: ending?,
        steps,
        took: started.elapsed(),
    })
}

#[allow(clippy::too_many_arguments)]
fn steps_until_the_end(
    brain: &Brain,
    task: &Task,
    flags: &Flags,
    gate: &dyn Gate,
    overlay: Option<&Overlay>,
    say: &Strings,
    blocked: &dyn Fn(&ForegroundWindow) -> Option<String>,
    steps: &mut Vec<DoneStep>,
) -> Result<Ending> {
    let show = |status: Status, text: &str, anchor: Option<Rect>| {
        if let Some(o) = overlay {
            o.status(status, text, anchor);
        }
    };
    let mut window = task.window.clone();
    let mut opened: Option<ForegroundWindow> = None;
    for n in 1..=task.max_steps.max(1) {
        if !wait_while_paused(flags, &show, say, window.rect) {
            return Ok(if flags.cancel.load(Ordering::Relaxed) {
                Ending::Cancelled
            } else {
                Ending::Stopped(say.pause_too_long.into())
            });
        }
        let snapshot = screen::snapshot(&window, MAX_ELEMENTS)?;
        if snapshot.elements.len() < MIN_ELEMENTS {
            return Ok(Ending::Stopped(say.no_controls.into()));
        }
        let done: Vec<String> = steps.iter().map(|s| s.line.clone()).collect();
        let step = brain.next_step(
            task.request,
            task.lang,
            &snapshot,
            &done,
            &task.notes,
            task.think,
        )?;
        info!("step {n}: {step:?}");
        if flags.cancel.load(Ordering::Relaxed) {
            return Ok(Ending::Cancelled);
        }
        if flags.paused.load(Ordering::Relaxed) {
            continue; // the user took over while the model thought: read the window again
        }
        let planned = match plan(&step, &snapshot.elements) {
            Ok(Planned::Finished(ending)) => return Ok(ending),
            Ok(p) => p,
            Err(why) => return Ok(Ending::Stopped(why)),
        };
        let line = planned.line();
        if steps.len() + 1 >= SAME_STEP_LIMIT
            && steps[steps.len() + 1 - SAME_STEP_LIMIT..]
                .iter()
                .all(|s| s.line == line)
        {
            return Ok(Ending::Stopped(say.stuck.into()));
        }

        let anchor = Some(window.rect);
        let progress = format!("{n}. {}", step.reply);
        if let Planned::Use { element, .. } = &planned
            && let Some(o) = overlay
        {
            o.point(Mark::Area(element.rect), &element.name);
        }
        let by_user = if let Some((rect, key)) = risky(&planned) {
            let what = match key {
                Some(_) => say.your_turn_key.replace("{key}", &step.text),
                None => say.your_turn.to_string(),
            };
            show(Status::Confirm, &format!("{progress} — {what}"), anchor);
            info!("risky step left to the user: {line}");
            if !gate.confirm(flags, rect, key) {
                return Ok(if flags.cancel.load(Ordering::Relaxed) {
                    Ending::Cancelled
                } else {
                    Ending::Stopped(say.not_confirmed.into())
                });
            }
            true
        } else {
            show(Status::Acting, &progress, anchor);
            std::thread::sleep(PREVIEW);
            if flags.cancel.load(Ordering::Relaxed) {
                return Ok(Ending::Cancelled);
            }
            if flags.paused.load(Ordering::Relaxed) {
                continue;
            }
            if let Planned::Open { app } = &planned {
                match open_app(app, &window, flags, blocked, say) {
                    Ok(front) => opened = Some(front),
                    Err(why) => return Ok(Ending::Stopped(why)),
                }
            } else if let Err(e) = carry_out(&planned, &window) {
                return Ok(Ending::Stopped(format!("{e:#}")));
            }
            false
        };
        steps.push(planned.into_done(by_user));
        std::thread::sleep(SETTLE);
        // An app the task opened: the next steps happen in its window.
        if let Some(front) = opened.take() {
            info!("going on in \"{}\" ({})", front.title, front.app);
            window = screen::current(&front).unwrap_or(front);
            continue;
        }

        // A dialog of the same app came up: go on in it. Another app is not followed.
        if let Some(front) = screen::front(&window)
            && front.hwnd != window.hwnd
            && front.app.eq_ignore_ascii_case(&window.app)
        {
            if let Some(why) = blocked(&front) {
                return Ok(Ending::Stopped(why));
            }
            info!("following the app's window \"{}\"", front.title);
            window = front;
        }
        match screen::current(&window) {
            Some(now) => window = now,
            None => return Ok(Ending::Stopped(say.window_closed.into())),
        }
    }
    Ok(Ending::Stopped(
        say.too_many_steps
            .replace("{n}", &task.max_steps.to_string()),
    ))
}

/// Waits while the user has taken over. Returns false when the run should end.
fn wait_while_paused(
    flags: &Flags,
    show: &dyn Fn(Status, &str, Option<Rect>),
    say: &Strings,
    rect: Rect,
) -> bool {
    if !flags.paused.load(Ordering::Relaxed) {
        return !flags.cancel.load(Ordering::Relaxed);
    }
    show(Status::Confirm, say.paused, Some(rect));
    let since = Instant::now();
    while flags.paused.load(Ordering::Relaxed) {
        if flags.cancel.load(Ordering::Relaxed) || since.elapsed() > PAUSE_LIMIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !flags.cancel.load(Ordering::Relaxed)
}

/// A step checked against the list, ready to be done.
#[derive(Debug, Clone, PartialEq)]
enum Planned {
    Use {
        action: String,
        element: UiElement,
        text: String,
    },
    Press {
        key: String,
        shortcut: Shortcut,
    },
    Open {
        app: String,
    },
    Finished(Ending),
}

impl Planned {
    fn line(&self) -> String {
        match self {
            Planned::Use {
                action,
                element,
                text,
            } if action == "type" => {
                format!("type \"{text}\" into {} \"{}\"", element.kind, element.name)
            }
            Planned::Use { element, .. } => format!("click {} \"{}\"", element.kind, element.name),
            Planned::Press { key, .. } => format!("press {key}"),
            Planned::Open { app } => format!("open app \"{app}\""),
            Planned::Finished(_) => String::new(),
        }
    }

    fn into_done(self, by_user: bool) -> DoneStep {
        let line = if by_user {
            format!("the user did it: {}", self.line())
        } else {
            self.line()
        };
        match self {
            Planned::Use {
                action, element, ..
            } => DoneStep {
                line,
                action,
                kind: element.kind,
                name: element.name,
                by_user,
            },
            Planned::Press { key, .. } => DoneStep {
                line,
                action: "press".into(),
                kind: "key",
                name: key,
                by_user,
            },
            Planned::Open { app } => DoneStep {
                line,
                action: "open".into(),
                kind: "app",
                name: app,
                by_user,
            },
            Planned::Finished(_) => unreachable!("a finished step is never done"),
        }
    }
}

/// Checks the model's step: the element must be on the list, the key must be one of the allowed.
fn plan(step: &Step, elements: &[UiElement]) -> Result<Planned, String> {
    match step.action.as_str() {
        "done" => Ok(Planned::Finished(Ending::Done(step.reply.clone()))),
        "stop" => Ok(Planned::Finished(Ending::Stopped(step.reply.clone()))),
        "click" | "type" => {
            // Several elements may share a name: the first interactive one, else the first.
            let named: Vec<&UiElement> = step
                .name
                .as_deref()
                .map(|name| {
                    elements
                        .iter()
                        .filter(|e| crate::brain::step_name(e) == name)
                        .collect()
                })
                .unwrap_or_default();
            let element = named
                .iter()
                .find(|e| e.kind != "text")
                .or(named.first())
                .copied()
                .ok_or_else(|| format!("the model chose an element that is not there: {step:?}"))?;
            if step.action == "type" && step.text.is_empty() {
                return Err("the model wanted to type nothing".into());
            }
            Ok(Planned::Use {
                action: step.action.clone(),
                element: element.clone(),
                text: step.text.clone(),
            })
        }
        "press" => {
            let shortcut = act::shortcut(&step.text)
                .ok_or_else(|| format!("\"{}\" is not a key Wayfinder presses", step.text))?;
            Ok(Planned::Press {
                key: step.text.trim().to_string(),
                shortcut,
            })
        }
        "open" => {
            if step.text.trim().is_empty() {
                return Err("the model wanted to open an app without naming it".into());
            }
            Ok(Planned::Open {
                app: step.text.trim().to_string(),
            })
        }
        other => Err(format!("unknown action \"{other}\"")),
    }
}

/// Whether a step is left to the user, and what confirms it: a click on the control, or the key.
#[allow(clippy::type_complexity)]
fn risky(planned: &Planned) -> Option<(Option<Rect>, Option<u16>)> {
    match planned {
        Planned::Use {
            action, element, ..
        } if action == "click" && is_risky_name(&element.name) => Some((Some(element.rect), None)),
        Planned::Press { shortcut, .. } if is_risky_shortcut(shortcut) => {
            Some((None, Some(shortcut.key.0)))
        }
        _ => None,
    }
}

/// Shortcuts that send, delete or close: Enter (alone it sends a form or a message, with Ctrl it
/// sends a mail), Delete, Alt+F4, and Ctrl+W, Ctrl+Q, Ctrl+D (close a tab, quit, delete a file in
/// File Explorer).
pub fn is_risky_shortcut(shortcut: &Shortcut) -> bool {
    let letter = |c: u8| shortcut.key == VIRTUAL_KEY(c as u16);
    shortcut.key == VK_RETURN
        || shortcut.key == VK_DELETE
        || (shortcut.has(VK_MENU) && shortcut.key == VIRTUAL_KEY(0x73))
        || (shortcut.has(VK_CONTROL) && (letter(b'W') || letter(b'Q') || letter(b'D')))
}

/// Starts the app the task asked for and returns its window once it is in front.
fn open_app(
    app: &str,
    from: &ForegroundWindow,
    flags: &Flags,
    blocked: &dyn Fn(&ForegroundWindow) -> Option<String>,
    say: &Strings,
) -> Result<ForegroundWindow, String> {
    if from.vm.is_some() {
        return Err(say.open_in_vm.into());
    }
    let found = apps::find(app)
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(|| say.app_not_found.replace("{app}", app))?;
    found.start().map_err(|e| format!("{e:#}"))?;
    info!("opened \"{}\"", found.name);
    let since = Instant::now();
    while since.elapsed() < APP_START {
        // Cancelled: the next step sees it and ends the run.
        if flags.cancel.load(Ordering::Relaxed) {
            return Ok(from.clone());
        }
        if let Ok(front) = crate::uia::foreground_window()
            && front.hwnd != from.hwnd
        {
            return match blocked(&front) {
                Some(why) => Err(why),
                None => Ok(front),
            };
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err(say.app_not_front.replace("{app}", &found.name))
}

/// Words on a control that mean it can do something hard to undo: send, delete, pay, close…
const RISKY_WORDS: &[&str] = &[
    "send",
    "delete",
    "remove",
    "erase",
    "discard",
    "pay",
    "buy",
    "purchase",
    "order",
    "checkout",
    "submit",
    "post",
    "publish",
    "uninstall",
    "format",
    "reset",
    "transfer",
    "confirm",
    "accept",
    "approve",
    "close",
    "empty",
    "overwrite",
    "replace",
    "restart",
    "logout",
    "signout",
    "enviar",
    "envia",
    "eliminar",
    "elimina",
    "borrar",
    "borra",
    "quitar",
    "descartar",
    "pagar",
    "paga",
    "comprar",
    "compra",
    "publicar",
    "cerrar",
    "desinstalar",
    "formatear",
    "restablecer",
    "transferir",
    "confirmar",
    "aceptar",
    "aprobar",
    "vaciar",
    "sobrescribir",
    "reemplazar",
    "apagar",
    "reiniciar",
    // The last click of a confirmation dialog ("Delete this file?" → "Yes").
    "ok",
    "yes",
    "si",
    "allow",
    "permitir",
    "firmar",
    "install",
    "instalar",
];
const RISKY_PHRASES: &[&str] = &[
    "don't save",
    "dont save",
    "do not save",
    "no guardar",
    "sign out",
    "log out",
    "shut down",
    "cerrar sesion",
];

pub fn is_risky_name(name: &str) -> bool {
    let plain: String = name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            '’' => '\'',
            c => c,
        })
        .collect();
    if RISKY_PHRASES.iter().any(|p| plain.contains(p)) {
        return true;
    }
    plain
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| RISKY_WORDS.contains(&word))
}

fn carry_out(planned: &Planned, window: &ForegroundWindow) -> Result<()> {
    match planned {
        Planned::Use {
            action,
            element,
            text,
        } => {
            let text = (action == "type").then_some(text.as_str());
            let used = screen::use_element(window, element, text)?;
            info!("{used} on {} \"{}\"", element.kind, element.name);
        }
        Planned::Press { key, shortcut } => screen::press(window, key, shortcut)?,
        Planned::Open { .. } | Planned::Finished(_) => {}
    }
    Ok(())
}

/// Words on a control that undo the step before it (a wrong menu, closed again).
const BACK_WORDS: &[&str] = &[
    "back", "close", "cancel", "atras", "atrás", "cerrar", "cancelar", "volver",
];

/// The steps worth remembering: a step that went back (Escape, Back, Close, Cancel) is dropped
/// together with the step it undid, so a wrong turn is not learned.
pub fn useful_path(steps: &[DoneStep]) -> Vec<String> {
    let mut path: Vec<&DoneStep> = Vec::new();
    for step in steps {
        let goes_back = (step.action == "press" && step.name.eq_ignore_ascii_case("escape"))
            || (step.action == "click"
                && step
                    .name
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| BACK_WORDS.contains(&w)));
        if goes_back {
            path.pop();
        } else {
            path.push(step);
        }
    }
    // Typed text is left out: next time the text is likely different.
    path.into_iter()
        .map(|s| match s.action.as_str() {
            "press" => format!("press {}", s.name),
            "open" => format!("open app \"{}\"", s.name),
            "type" => format!("type into {} \"{}\"", s.kind, s.name),
            _ => format!("click {} \"{}\"", s.kind, s.name),
        })
        .collect()
}

/// "Hazlo: cambia el tema", "do it: switch to dark mode": the task after the words that ask for
/// it to be done, or `None` when the request does not start with them. An empty task means "do
/// what you just showed me".
pub fn do_prefix(text: &str) -> Option<String> {
    let lower = text.trim().to_lowercase();
    let lower = lower.trim_start_matches(['¡', '¿', '"', '\'']);
    for prefix in [
        "hazlo tú",
        "hazlo tu",
        "házmelo",
        "hazmelo",
        "hazlo",
        "házlo",
        "do it for me",
        "do it",
        "do this",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            // A whole word: "doing" or "hazlos" are not the prefix.
            if rest.chars().next().is_some_and(|c| c.is_alphanumeric()) {
                continue;
            }
            let start = text.len() - rest.len();
            let task = text[start..]
                .trim_start_matches([',', ':', '.', '!', ';', ' ', '-', '—'])
                .trim()
                .to_string();
            return Some(task);
        }
    }
    None
}

/// Words a spoken request may start with that say nothing yet: "please", "okay", "oye"…
const FILLERS: &[&str] = &[
    "please",
    "okay",
    "ok",
    "so",
    "hey",
    "now",
    "and",
    "por favor",
    "oye",
    "bueno",
    "ahora",
    "y",
    "a ver",
    "porfa",
];
/// A request that starts like this asks to be shown or told, not to be done for the user.
const QUESTION_STARTS: &[&str] = &[
    "how",
    "where",
    "what",
    "which",
    "why",
    "when",
    "who",
    "is",
    "are",
    "does",
    "do i",
    "can i",
    "could i",
    "should",
    "show me",
    "teach me",
    "tell me",
    "explain",
    "help me find",
    "como",
    "donde",
    "que",
    "cual",
    "cuales",
    "por que",
    "cuando",
    "quien",
    "ensename",
    "muestrame",
    "dime",
    "explicame",
    "puedo",
    "se puede",
    "hay",
    "no",
];
/// Asking politely is still asking for it to be done: "can you open…", "¿puedes abrir…?".
const POLITE_STARTS: &[&str] = &[
    "can you",
    "could you",
    "would you",
    "will you",
    "i want you to",
    "i need you to",
    "puedes",
    "podrias",
    "me puedes",
    "me podrias",
    "quiero que",
    "necesito que",
];
/// Verbs that open a request to do something, in English and Spanish (imperative, and the
/// infinitive people often use when they speak to a computer).
const COMMAND_VERBS: &[&str] = &[
    "open",
    "close",
    "create",
    "make",
    "click",
    "press",
    "type",
    "write",
    "search",
    "find",
    "play",
    "pause",
    "resume",
    "switch",
    "turn",
    "change",
    "set",
    "select",
    "choose",
    "pick",
    "delete",
    "remove",
    "save",
    "rename",
    "move",
    "copy",
    "paste",
    "start",
    "launch",
    "run",
    "enable",
    "disable",
    "add",
    "go",
    "navigate",
    "minimize",
    "maximize",
    "scroll",
    "download",
    "send",
    "sort",
    "mute",
    "unmute",
    "refresh",
    "reload",
    "empty",
    "clear",
    "put",
    "show",
    "hide",
    "check",
    "uncheck",
    "toggle",
    "zoom",
    "undo",
    "redo",
    "abre",
    "abrir",
    "cierra",
    "cerrar",
    "crea",
    "crear",
    "haz",
    "hacer",
    "dale",
    "da",
    "pulsa",
    "presiona",
    "aprieta",
    "escribe",
    "escribir",
    "busca",
    "buscar",
    "pon",
    "ponme",
    "poner",
    "reproduce",
    "pausa",
    "deten",
    "para",
    "cambia",
    "cambiar",
    "activa",
    "activar",
    "desactiva",
    "desactivar",
    "selecciona",
    "elige",
    "borra",
    "borrar",
    "elimina",
    "eliminar",
    "guarda",
    "guardar",
    "renombra",
    "mueve",
    "mover",
    "copia",
    "copiar",
    "pega",
    "pegar",
    "inicia",
    "iniciar",
    "ejecuta",
    "agrega",
    "agregar",
    "anade",
    "quita",
    "quitar",
    "minimiza",
    "maximiza",
    "baja",
    "sube",
    "descarga",
    "descargar",
    "envia",
    "enviar",
    "manda",
    "ve",
    "entra",
    "ordena",
    "silencia",
    "actualiza",
    "recarga",
    "vacia",
    "limpia",
    "muestra",
    "oculta",
    "marca",
    "desmarca",
    "apaga",
    "enciende",
    "deshaz",
    "rehaz",
    "llevame",
];

/// Whether a request asks for something to be done ("open File Explorer", "abre el explorador y
/// crea una carpeta") rather than shown or explained ("where is…", "¿cómo cambio…?", "show me…").
/// When unsure, it is not: pointing never changes anything.
pub fn is_command(text: &str) -> bool {
    let mut plain = apps::plain(text);
    loop {
        let before = plain.len();
        for filler in FILLERS {
            if let Some(rest) = plain.strip_prefix(filler)
                && (rest.is_empty() || rest.starts_with(' '))
            {
                plain = rest.trim_start().to_string();
            }
        }
        if plain.len() == before {
            break;
        }
    }
    let starts = |phrase: &str| {
        plain
            .strip_prefix(phrase)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    if POLITE_STARTS.iter().any(|p| starts(p)) {
        return true;
    }
    if QUESTION_STARTS.iter().any(|q| starts(q)) || text.contains('?') {
        return false;
    }
    COMMAND_VERBS.iter().any(|v| starts(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: usize, kind: &'static str, name: &str) -> UiElement {
        UiElement {
            id,
            name: name.into(),
            kind,
            rect: Rect {
                left: 0,
                top: 0,
                right: 10,
                bottom: 10,
            },
        }
    }

    fn step(action: &str, element: Option<i64>, text: &str) -> Step {
        let names = ["", "Seven", "Search", "Send"];
        Step {
            action: action.into(),
            name: element.map(|id| {
                names
                    .get(id as usize)
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| format!("#{id}"))
            }),
            text: text.into(),
            reply: "r".into(),
        }
    }

    #[test]
    fn risky_controls_are_found_by_their_words() {
        for name in [
            "Send",
            "Delete file",
            "Eliminar",
            "Enviar ahora",
            "Don’t Save",
            "Pagar con tarjeta",
            "Cerrar sesión",
            "Close",
            "Accept all",
            "OK",
            "Yes",
            "Sí",
        ] {
            assert!(is_risky_name(name), "{name}");
        }
        for name in [
            "Seven",
            "Open Navigation",
            "Settings",
            "Closed captions",
            "Sender name",
            "Memory store",
            "Historial",
        ] {
            assert!(!is_risky_name(name), "{name}");
        }
    }

    #[test]
    fn steps_are_checked_against_the_list() {
        let list = vec![element(1, "button", "Seven"), element(2, "edit", "Search")];
        assert!(matches!(
            plan(&step("click", Some(1), ""), &list),
            Ok(Planned::Use { .. })
        ));
        assert!(plan(&step("click", Some(9), ""), &list).is_err());
        assert!(plan(&step("type", Some(2), ""), &list).is_err());
        assert!(plan(&step("press", None, "win+r"), &list).is_err());
        assert!(plan(&step("press", None, "q"), &list).is_err());
        assert!(matches!(
            plan(&step("press", None, "ctrl+t"), &list),
            Ok(Planned::Press { .. })
        ));
        assert!(matches!(
            plan(&step("open", None, "File Explorer"), &list),
            Ok(Planned::Open { .. })
        ));
        assert!(plan(&step("open", None, " "), &list).is_err());
        assert!(matches!(
            plan(&step("done", None, ""), &list),
            Ok(Planned::Finished(Ending::Done(_)))
        ));
    }

    #[test]
    fn enter_and_risky_clicks_are_left_to_the_user() {
        let list = vec![element(3, "button", "Send"), element(1, "button", "Seven")];
        assert!(risky(&plan(&step("click", Some(3), ""), &list).unwrap()).is_some());
        assert!(risky(&plan(&step("click", Some(1), ""), &list).unwrap()).is_none());
        assert!(risky(&plan(&step("press", None, "Enter"), &list).unwrap()).is_some());
        assert!(risky(&plan(&step("press", None, "Tab"), &list).unwrap()).is_none());
        for key in [
            "ctrl+enter",
            "Delete",
            "alt+F4",
            "ctrl+w",
            "ctrl+shift+w",
            "ctrl+q",
            "ctrl+d",
        ] {
            assert!(
                risky(&plan(&step("press", None, key), &list).unwrap()).is_some(),
                "{key}"
            );
        }
        for key in [
            "ctrl+t",
            "ctrl+n",
            "ctrl+shift+n",
            "F2",
            "alt+left",
            "ctrl+l",
        ] {
            assert!(
                risky(&plan(&step("press", None, key), &list).unwrap()).is_none(),
                "{key}"
            );
        }
        assert!(risky(&plan(&step("open", None, "Notepad"), &list).unwrap()).is_none());
        // Typing is not risky by itself: it can be undone; sending it is the risky step.
        assert!(risky(&plan(&step("type", Some(3), "hola"), &list).unwrap()).is_none());
    }

    #[test]
    fn a_wrong_turn_is_not_remembered() {
        let done = |action: &str, name: &str| DoneStep {
            line: format!("{action} button \"{name}\""),
            action: action.into(),
            kind: "button",
            name: name.into(),
            by_user: false,
        };
        let steps = vec![
            done("click", "View"),
            done("click", "Close"),
            done("click", "Open Navigation"),
            done("click", "Scientific"),
        ];
        assert_eq!(
            useful_path(&steps),
            vec![
                "click button \"Open Navigation\"",
                "click button \"Scientific\""
            ]
        );
        let escape = DoneStep {
            line: "press Escape".into(),
            action: "press".into(),
            kind: "key",
            name: "Escape".into(),
            by_user: false,
        };
        assert_eq!(
            useful_path(&[done("click", "File"), escape, done("click", "Edit")]),
            vec!["click button \"Edit\""]
        );
    }

    #[test]
    fn do_it_is_asked_for_in_words() {
        assert_eq!(
            do_prefix("Hazlo: cambia a modo científico").as_deref(),
            Some("cambia a modo científico")
        );
        assert_eq!(do_prefix("hazlo").as_deref(), Some(""));
        assert_eq!(do_prefix("¡Hazlo tú!").as_deref(), Some(""));
        assert_eq!(
            do_prefix("Do it, switch to dark mode.").as_deref(),
            Some("switch to dark mode.")
        );
        assert_eq!(do_prefix("doing the dishes"), None);
        assert_eq!(do_prefix("¿dónde veo el historial?"), None);
    }

    #[test]
    fn commands_are_told_from_questions() {
        for command in [
            "Open the File Manager and create a new folder called Test.",
            "Abre el explorador y crea una carpeta que se llame Test.",
            "Please close this tab.",
            "Por favor, cierra esta pestaña.",
            "Okay, switch to dark mode.",
            "Can you open Notepad?",
            "¿Puedes abrir el bloc de notas?",
            "Cambia el tema a oscuro.",
            "Pon la canción siguiente",
            "Show hidden files",
        ] {
            assert!(is_command(command), "{command}");
        }
        for question in [
            "Show me how to change the background on the Windows desktop.",
            "¿Dónde está la configuración?",
            "Where is the history",
            "How do I open settings?",
            "Enséñame a cambiar el fondo",
            "Muéstrame dónde se guarda",
            "No, it's in the View menu.",
            "Qué hace este botón",
            "The weather today",
            "",
        ] {
            assert!(!is_command(question), "{question}");
        }
    }
}

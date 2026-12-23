//! Named routines: "cuando diga modo trabajo, abre el correo, el chat y el navegador", and from
//! then on "modo trabajo" does it.
//!
//! They live in `routines.md` in the settings folder, one per line as `name: what to do`, written
//! by voice or by hand. A routine that only opens apps runs without the model (see `apps_of`);
//! any other is done as a task, behind the same safety gate as if it had been said.

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::config::{config_dir, replace_file};
use crate::{apps, intent};

/// The most words a name may have.
const NAME_WORDS: usize = 5;

const HEADER: &str = "# Wayfinder's routines, one per line as \"name: what to do\".\n\
# Say \"when I say work mode, open mail and the browser\" / \"cuando diga modo trabajo, abre…\"\n\
# to add one, or write it here, and \"forget the routine work mode\" to take it out.\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    pub name: String,
    pub does: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Add(Routine),
    Forget(String),
    List,
}

const ADD: &[&str] = &[
    "when i say",
    "whenever i say",
    "every time i say",
    "cuando diga",
    "cuando yo diga",
    "cuando te diga",
    "cada vez que diga",
    "cada que diga",
];
const FORGET: &[&str] = &[
    "forget routine",
    "delete routine",
    "remove routine",
    "olvida rutina",
    "borra rutina",
    "quita rutina",
    "elimina rutina",
];
const LIST: &[&str] = &[
    "my routines",
    "list my routines",
    "what routines do i have",
    "what are my routines",
    "mis rutinas",
    "que rutinas tengo",
    "cuales son mis rutinas",
    "dime mis rutinas",
];
/// Words a routine may be asked for with: "activa modo trabajo".
const RUN: &[&str] = &[
    "run", "start", "activate", "do", "activa", "inicia", "ejecuta", "pon", "haz", "corre",
    "routine", "rutina",
];

/// What `text` asks about the routines themselves.
pub fn command(text: &str) -> Option<Command> {
    let said = intent::said(text);
    if LIST.contains(&said.as_str()) {
        return Some(Command::List);
    }
    if let Some(name) = FORGET
        .iter()
        .find_map(|f| said.strip_prefix(f).and_then(|rest| rest.strip_prefix(' ')))
    {
        return Some(Command::Forget(name.to_string()));
    }
    add(text).map(Command::Add)
}

/// "When I say work mode, open mail and the browser": the name ends at the comma, or where what
/// to do begins.
fn add(text: &str) -> Option<Routine> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain: Vec<String> = words.iter().map(|w| apps::plain(w)).collect();
    let plain: Vec<&str> = plain.iter().map(String::as_str).collect();
    let from = intent::fillers_before(&plain);
    let start = ADD
        .iter()
        .map(|a| a.split(' ').collect::<Vec<_>>())
        .find(|a| plain[from..].starts_with(a))?;
    let rest = &words[from + start.len()..];
    let ends = |w: &str| w.ends_with([',', ':', ';', '.', '…']);
    let far = rest.len().min(NAME_WORDS + 1);
    let name = (0..far)
        .find(|i| ends(rest[*i]))
        .map(|i| i + 1)
        .or_else(|| (1..far).find(|i| intent::is_command(&rest[*i..].join(" "))))?;
    let mut does = &rest[name..];
    if does
        .first()
        .is_some_and(|w| matches!(apps::plain(w).as_str(), "then" | "entonces"))
    {
        does = &does[1..];
    }
    let trim = |words: &[&str]| {
        words
            .join(" ")
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string()
    };
    let routine = Routine {
        name: trim(&rest[..name]),
        does: trim(does),
    };
    (!intent::said(&routine.name).is_empty() && !routine.does.is_empty()).then_some(routine)
}

/// Whether a name can be told from an answer Wayfinder waits for: "sí" and "para" cannot.
pub fn is_free(name: &str) -> bool {
    intent::yes_or_no(name).is_none() && !intent::is_stop(name) && !intent::is_go_on(name)
}

/// The routine `text` calls, if that is all it says: its name, alone or after "activa", "run"…
pub fn called<'a>(text: &str, routines: &'a [Routine]) -> Option<&'a Routine> {
    let said = intent::said(text);
    let mut words: Vec<&str> = said.split_whitespace().collect();
    loop {
        let rest = words.join(" ");
        if let Some(found) = routines
            .iter()
            .find(|r| !rest.is_empty() && intent::said(&r.name) == rest)
        {
            return Some(found);
        }
        if words.first().is_none_or(|w| !RUN.contains(w)) {
            return None;
        }
        words.remove(0);
    }
}

/// The apps a routine opens, when opening them is all it does: "abre el correo, el chat y el
/// navegador". Whether each one is an app is for the caller to find out.
pub fn apps_of(does: &str) -> Option<Vec<String>> {
    let (verb, rest) = does.split_once(' ')?;
    if !matches!(
        apps::plain(verb).as_str(),
        "open" | "abre" | "abreme" | "abrir"
    ) {
        return None;
    }
    let mut names = Vec::new();
    for part in rest.split([',', ';']) {
        let mut name: Vec<&str> = Vec::new();
        for word in part.split_whitespace().chain(["y"]) {
            if matches!(word.to_lowercase().as_str(), "y" | "e" | "and") {
                if !name.is_empty() {
                    names.push(name.join(" "));
                }
                name.clear();
            } else {
                name.push(word);
            }
        }
    }
    (!names.is_empty()).then_some(names)
}

pub fn path() -> Result<PathBuf> {
    Ok(config_dir()?.join("routines.md"))
}

pub fn load() -> Vec<Routine> {
    path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| text.lines().filter_map(read_line).collect())
        .unwrap_or_default()
}

fn read_line(line: &str) -> Option<Routine> {
    let line = line.trim().trim_start_matches(['-', '*']).trim();
    if line.starts_with('#') {
        return None;
    }
    let (name, does) = line.split_once(':')?;
    let (name, does) = (name.trim(), does.trim());
    (!name.is_empty() && !does.is_empty()).then(|| Routine {
        name: name.into(),
        does: does.into(),
    })
}

/// Adds a routine, in place of one with the same name. The other lines stay as they are.
pub fn save(routine: &Routine) -> Result<()> {
    let text = without(&read()?, &routine.name).0;
    write(&format!("{text}- {}: {}\n", routine.name, routine.does))
}

/// Takes a routine out; whether it was there.
pub fn forget(name: &str) -> Result<bool> {
    let (text, found) = without(&read()?, name);
    if found {
        write(&text)?;
    }
    Ok(found)
}

/// The file's text without the routine called `name`, and whether it had it.
fn without(text: &str, name: &str) -> (String, bool) {
    let name = intent::said(name);
    let mut found = false;
    let mut kept = String::new();
    for line in text.lines() {
        if read_line(line).is_some_and(|r| intent::said(&r.name) == name) {
            found = true;
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    (kept, found)
}

fn read() -> Result<String> {
    let path = path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HEADER.into()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn write(text: &str) -> Result<()> {
    let path = path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    replace_file(&path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine(name: &str, does: &str) -> Routine {
        Routine {
            name: name.into(),
            does: does.into(),
        }
    }

    #[test]
    fn a_routine_is_told_by_voice() {
        for (text, name, does) in [
            (
                "Cuando diga modo trabajo, abre el correo, el chat y el navegador.",
                "modo trabajo",
                "abre el correo, el chat y el navegador",
            ),
            (
                "When I say \"work mode\", open mail and the browser",
                "work mode",
                "open mail and the browser",
            ),
            (
                "Oye, cuando diga buenas noches bloquea la compu",
                "buenas noches",
                "bloquea la compu",
            ),
        ] {
            assert_eq!(
                command(text),
                Some(Command::Add(routine(name, does))),
                "{text}"
            );
        }
        for text in [
            "cuando diga modo trabajo",
            "when I say hello, ",
            "¿cuándo es la reunión?",
            "cuando termine la descarga, abre la carpeta",
        ] {
            assert_eq!(command(text), None, "{text}");
        }
        assert_eq!(
            command("Olvida la rutina modo trabajo."),
            Some(Command::Forget("modo trabajo".into()))
        );
        assert_eq!(command("¿Qué rutinas tengo?"), Some(Command::List));
        assert!(is_free("modo trabajo") && !is_free("sí") && !is_free("para"));
    }

    #[test]
    fn a_routine_is_called_by_its_whole_name() {
        let all = [routine("Modo trabajo", "x"), routine("work mode", "y")];
        for text in [
            "modo trabajo",
            "Activa el modo trabajo, por favor",
            "pon modo trabajo",
        ] {
            assert_eq!(called(text, &all), Some(&all[0]), "{text}");
        }
        assert_eq!(called("Run the routine work mode", &all), Some(&all[1]));
        for text in [
            "trabajo",
            "¿qué es el modo trabajo?",
            "modo trabajo y abre Word",
            "",
            "pon",
        ] {
            assert_eq!(called(text, &all), None, "{text}");
        }
    }

    #[test]
    fn apps_are_told_from_other_work() {
        let names = |does| apps_of(does).unwrap_or_default();
        assert_eq!(
            names("abre el correo, el chat y el navegador"),
            ["el correo", "el chat", "el navegador"]
        );
        assert_eq!(
            names("open Word, Excel, and Paint"),
            ["Word", "Excel", "Paint"]
        );
        assert_eq!(names("bloquea la compu"), Vec::<String>::new());
    }

    #[test]
    fn the_rest_of_the_file_stays() {
        let text =
            format!("{HEADER}\nMy own note\n- Modo trabajo: abre Word\n- otra: abre Paint\n");
        let (kept, found) = without(&text, "modo trabajo");
        assert!(found && kept.contains("My own note") && kept.contains("- otra: abre Paint"));
        assert!(!kept.contains("abre Word"));
        assert_eq!(without(&kept, "modo trabajo"), (kept.clone(), false));
        let read: Vec<Routine> = kept.lines().filter_map(read_line).collect();
        assert_eq!(
            read,
            [routine("otra", "abre Paint")],
            "the header is no routine"
        );
    }
}

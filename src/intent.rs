//! What a request asks for: to be done, to be answered, or to be taught how.
//!
//! - **Do**: "open File Explorer and create a folder", "abre el bloc de notas", "can you…", and
//!   everything that is neither of the other two: "where is the history?", "¿cómo cambio el
//!   fondo?". What the user wants is nearly always the thing done, not a lesson.
//! - **Answer**: "what does this error mean?", "resume este correo", "¿cuánto suma esto?",
//!   "léeme el asunto", "is there a dark mode?": a reply in words about what the window shows.
//! - **Point**: only when asked to be taught: "explain to me how…", "break down how…", "show me
//!   how…", "dime dónde…", "enséñame…": the ring on the control to use, and the steps.

use crate::apps;

/// What the user wants from a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Do,
    Answer,
    Point,
}

/// What `text` asks for (see the module's notes).
pub fn of(text: &str) -> Intent {
    if is_command(text) {
        Intent::Do
    } else if wants_answer(text) {
        Intent::Answer
    } else if wants_teaching(text) {
        Intent::Point
    } else {
        Intent::Do
    }
}

/// Asks to be taught or shown how, rather than to have it done.
const TEACH_STARTS: &[&str] = &[
    "explain to me how",
    "explain me how",
    "explain how",
    "explain to me where",
    "explain where",
    "break down how",
    "break down for me how",
    "break it down how",
    "walk me through",
    "teach me",
    "show me how",
    "show me where",
    "tell me how",
    "tell me where",
    "guide me",
    "how would i",
    "explicame como",
    "explicame donde",
    "explicame paso a paso",
    "ensename",
    "enseñame",
    "muestrame como",
    "muestrame donde",
    "dime como",
    "dime donde",
    "guiame",
    "desglosame como",
];

/// Whether a request asks to be taught how ("explícame cómo…", "show me where…"): pointed at,
/// with the steps, instead of done.
pub fn wants_teaching(text: &str) -> bool {
    let plain = without_fillers(text);
    TEACH_STARTS.iter().any(|t| starts_with_words(&plain, t))
}

/// Whether a request is for a lesson and nothing else: "enséñame a exportar", "show me how…".
/// The same starts also ask what is there: "enséñame el error", "tell me how many there are",
/// "dime cómo se llama el documento".
pub fn wants_lesson(text: &str) -> bool {
    let plain = without_fillers(text);
    match plain.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["ensename" | "enseñame", next, ..] => matches!(*next, "a" | "como" | "donde" | "paso"),
        ["tell", "me", "how" | "where", next, ..] => {
            matches!(*next, "to" | "i" | "you" | "can" | "do")
        }
        ["dime", "como", "se", verb, ..] => !matches!(*verb, "llama" | "titula" | "ve" | "lee"),
        ["dime", "como" | "donde", next, ..] => !matches!(
            *next,
            "esta" | "estan" | "va" | "van" | "dice" | "sale" | "aparece" | "pone"
        ),
        _ => wants_teaching(text),
    }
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
    "enseñame",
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
    "share",
    "record",
    "capture",
    "lock",
    "dim",
    "extend",
    "duplicate",
    "rotate",
    "arrange",
    "print",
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
    "comparte",
    "compartir",
    "graba",
    "grabar",
    "bloquea",
    "bloquear",
    "proyecta",
    "extiende",
    "duplica",
    "gira",
    "organiza",
    "acomoda",
    "imprime",
];

/// Verbs of a command that only look at something: "busca el error en mi pantalla".
const LOOK_VERBS: &[&str] = &[
    "check", "show", "find", "search", "busca", "buscar", "muestra",
];

/// A command as it follows "quiero que…".
const ASKED_VERBS: &[&str] = &[
    "abras",
    "cierres",
    "guardes",
    "cambies",
    "compartas",
    "muevas",
    "pongas",
    "borres",
    "envies",
    "mandes",
    "copies",
    "minimices",
    "maximices",
    "grabes",
    "imprimas",
];

/// Whether a request asks for something to be done ("open File Explorer", "abre el explorador y
/// crea una carpeta") rather than shown or explained ("where is…", "¿cómo cambio…?", "show me…").
/// When unsure, it is not: pointing never changes anything.
pub fn is_command(text: &str) -> bool {
    let plain = without_fillers(text);
    let starts = |phrase: &str| starts_with_words(&plain, phrase);
    if POLITE_STARTS.iter().any(|p| starts(p)) {
        return true;
    }
    if QUESTION_STARTS.iter().any(|q| starts(q)) || text.contains('?') {
        return false;
    }
    COMMAND_VERBS.iter().any(|v| starts_with_verb(&plain, v))
}

/// Whether a request is a command that does something, not one that only looks: "guarda el
/// documento que tengo abierto" does, and "¿puedes ver mis dos pantallas?" does not. After "can
/// you" the verb has to be a known one, as those requests are as often a question.
fn is_order(text: &str) -> bool {
    let plain = without_fillers(text);
    let polite = POLITE_STARTS
        .iter()
        .find_map(|p| plain.strip_prefix(p).filter(|rest| rest.starts_with(' ')));
    let asked = match polite {
        Some(rest) => without_fillers(rest),
        None if is_command(text) => plain,
        None => return false,
    };
    let words: Vec<&str> = asked.split_whitespace().collect();
    match words.as_slice() {
        // "Ve mi pantalla" looks; "ve a la ventana que tengo abierta" goes.
        ["ve", next, ..] => matches!(*next, "a" | "al"),
        // "Haz un resumen de mi pantalla" is answered.
        ["haz" | "hacer" | "make", rest @ ..]
            if rest
                .iter()
                .any(|w| matches!(*w, "resumen" | "summary" | "lista" | "list")) =>
        {
            false
        }
        [verb, ..] => {
            !LOOK_VERBS.contains(verb)
                && (ASKED_VERBS.contains(verb)
                    || COMMAND_VERBS.iter().any(|v| starts_with_verb(&asked, v)))
        }
        [] => false,
    }
}

/// The request in plain words, without the fillers it may start with.
fn without_fillers(text: &str) -> String {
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
    plain
}

/// Words after a request that say nothing of it.
const POLITE_ENDS: &[&str] = &[
    "please", "porfa", "porfavor", "now", "ahora", "thanks", "gracias",
];

/// How many of `words` (plain ones) come before the request and say nothing of it.
pub fn fillers_before(words: &[&str]) -> usize {
    let mut at = 0;
    while let Some(n) = FILLERS
        .iter()
        .map(|f| f.split(' ').collect::<Vec<_>>())
        .find(|f| words[at..].starts_with(f))
        .map(|f| f.len())
    {
        at += n;
    }
    at
}

/// The same after it.
pub fn fillers_after(words: &[&str]) -> usize {
    let mut end = words.len();
    loop {
        if words[..end].ends_with(&["por", "favor"]) {
            end -= 2;
        } else if words[..end].last().is_some_and(|w| POLITE_ENDS.contains(w)) {
            end -= 1;
        } else {
            return words.len() - end;
        }
    }
}

/// A request in plain words (see `apps::plain`; without "ñ") and nothing else, to be compared
/// with whole phrases.
pub fn said(text: &str) -> String {
    let plain = apps::plain(text).replace('ñ', "n");
    let words: Vec<&str> = plain.split_whitespace().collect();
    let words = &words[fillers_before(&words)..];
    words[..words.len() - fillers_after(words)].join(" ")
}

/// "Dicta: nos vemos a las 5", "dictate": what to type, in the user's words. Empty when it is yet
/// to be said.
pub fn dictation(text: &str) -> Option<String> {
    /// Alone: what is said next is typed.
    const NEXT: &[&str] = &[
        "dictate",
        "dictation",
        "start dictation",
        "take dictation",
        "type what i say",
        "write what i say",
        "dicta",
        "dictado",
        "dictar",
        "quiero dictar",
        "toma dictado",
        "escribe lo que diga",
        "escribe lo que te diga",
        "escribe lo que digo",
    ];
    if NEXT.contains(&said(text).as_str()) {
        return Some(String::new());
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain: Vec<String> = words.iter().map(|w| apps::plain(w)).collect();
    let plain: Vec<&str> = plain.iter().map(String::as_str).collect();
    let at = fillers_before(&plain);
    if !matches!(plain.get(at), Some(&("dictate" | "dicta"))) {
        return None;
    }
    Some(words[at + 1..].join(" "))
}

/// How the window in front is to be kept from Wayfinder from now on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// Only a model on this PC sees it: "this window is private".
    Private,
    /// It is never read: "never read this window".
    Unread,
}

/// "Esta ventana es privada", "never read this window".
pub fn keeps_away(text: &str) -> Option<Keep> {
    // "This app" loses its last word in `said`.
    const THIS: &[&str] = &["this", "this window", "this page", "this chat", "this site"];
    const ESTA: &[&str] = &[
        "esto",
        "esta",
        "esta ventana",
        "esta pagina",
        "esta conversacion",
        "este chat",
        "este sitio",
    ];
    let said = said(text);
    let around = |before: &[&str], what: &[&str], after: &[&str]| {
        before.iter().any(|b| {
            after.iter().any(|a| {
                said.strip_prefix(b)
                    .and_then(|s| s.strip_suffix(a))
                    .is_some_and(|s| what.contains(&s))
            })
        })
    };
    if around(&[""], THIS, &[" is private"])
        || around(&["keep ", "make "], THIS, &[" private"])
        || around(&["mark "], THIS, &[" as private"])
        || around(&[""], ESTA, &[" es privada", " es privado"])
        || around(&["marca "], ESTA, &[" como privada", " como privado"])
    {
        return Some(Keep::Private);
    }
    let never = [
        "never read ",
        "never look at ",
        "don t read ",
        "do not read ",
        "don t look at ",
    ];
    let nunca = [
        "nunca leas ",
        "no leas ",
        "nunca mires ",
        "no mires ",
        "no vuelvas a leer ",
    ];
    (around(&never, THIS, &["", " again"]) || around(&nunca, ESTA, &["", " nunca", " nunca mas"]))
        .then_some(Keep::Unread)
}

/// How a request is about the text the user selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// It says so: "translate what I selected".
    Named,
    /// It may be: "translate this", when something is selected.
    Maybe,
}

/// Whether a question to answer in words is about the selected text.
pub fn about_selection(text: &str) -> Option<Selection> {
    const NAMES: &[&str] = &[
        "selected",
        "selection",
        "highlighted",
        "seleccione",
        "seleccionado",
        "seleccionada",
        "seleccion",
        "seleccionando",
        "resaltado",
        "resalte",
        "subrayado",
        "subraye",
    ];
    const VERBS: &[&str] = &[
        "translate",
        "summarize",
        "summarise",
        "explain",
        "traduce",
        "traduceme",
        "resume",
        "resumeme",
        "explica",
        "explicame",
    ];
    if !wants_answer(text) {
        return None;
    }
    let said = said(text);
    let words: Vec<&str> = said.split(' ').collect();
    if words.iter().any(|w| NAMES.contains(w)) {
        return Some(Selection::Named);
    }
    match words.as_slice() {
        // "Translate this", "traduce esto al inglés"; "explain this error" is of the window.
        [verb, "this" | "esto", rest @ ..]
            if VERBS.contains(verb)
                && matches!(rest, [] | ["to" | "into" | "in" | "al" | "a" | "en", ..]) =>
        {
            Some(Selection::Maybe)
        }
        _ => None,
    }
}

/// What is asked about the last answer or task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Say it again.
    Say,
    /// Put it on the clipboard. `sure` is false for "copy that", which may be about the window.
    Copy { sure: bool },
    /// Tell the steps of the last task.
    Steps,
}

/// "Repeat that", "copy your answer", "¿qué hiciste?".
pub fn about_the_last(text: &str) -> Option<Again> {
    const SAY: &[&str] = &[
        "repeat that",
        "repeat your answer",
        "repeat answer",
        "repeat what you said",
        "say that again",
        "say it again",
        "say again",
        "come again",
        "what did you say",
        "repite",
        "repite eso",
        "repiteme eso",
        "repite lo que dijiste",
        "repite tu respuesta",
        "repite respuesta",
        "que dijiste",
        "como dijiste",
        "dilo otra vez",
        "dimelo otra vez",
        "dilo de nuevo",
    ];
    const COPY: &[&str] = &[
        "copy your answer",
        "copy answer",
        "copy that answer",
        "copy what you said",
        "copia tu respuesta",
        "copia respuesta",
        "copia esa respuesta",
        "copiame respuesta",
        "copia lo que dijiste",
    ];
    const COPY_THAT: &[&str] = &[
        "copy that",
        "copy it",
        "copia eso",
        "copialo",
        "copiame eso",
    ];
    const STEPS: &[&str] = &[
        "what did you do",
        "what did you just do",
        "what have you done",
        "tell me what you did",
        "que hiciste",
        "que acabas de hacer",
        "que fue lo que hiciste",
        "dime que hiciste",
    ];
    let said = said(text);
    let is = |list: &[&str]| list.contains(&said.as_str());
    if is(SAY) {
        Some(Again::Say)
    } else if is(COPY) {
        Some(Again::Copy { sure: true })
    } else if is(COPY_THAT) {
        Some(Again::Copy { sure: false })
    } else if is(STEPS) {
        Some(Again::Steps)
    } else {
        None
    }
}

/// Whether a task is also to answer something: "select the text and tell me what it says".
pub fn asks_to_be_told(request: &str) -> bool {
    let plain = apps::plain(request);
    let words: Vec<&str> = plain.split_whitespace().collect();
    words
        .split(|w| matches!(*w, "and" | "then" | "y" | "luego"))
        .any(|part| wants_answer(&part.join(" ")))
}

/// Whether `plain` starts with the words of `phrase` (whole words: "lee" is not "leer").
fn starts_with_words(plain: &str, phrase: &str) -> bool {
    plain
        .strip_prefix(phrase)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// Pronouns a Spanish command joins to its verb: "ciérralo", "tradúcela", "ábrelos".
const CLITICS: &[&str] = &["lo", "la", "los", "las", "le", "les"];

/// `starts_with_words`, or the verb with a pronoun joined to it: "cierralo" starts with "cierra".
fn starts_with_verb(plain: &str, verb: &str) -> bool {
    if starts_with_words(plain, verb) {
        return true;
    }
    let first = plain.split(' ').next().unwrap_or_default();
    !verb.contains(' ')
        && first
            .strip_prefix(verb)
            .is_some_and(|rest| CLITICS.contains(&rest))
}

/// A request that starts like this wants a reply in words about what the window shows, not a
/// control pointed at. "How do I…", "where…", "which…" and "show me…" are pointed at instead.
const ANSWER_STARTS: &[&str] = &[
    "what is",
    "whats",
    "what s",
    "what does",
    "what do",
    "what are",
    "what was",
    "what did",
    "why",
    "who",
    "explain",
    "summarize",
    "summarise",
    "read",
    "translate",
    "how much",
    "how many",
    "how long",
    "tell me",
    "is this",
    "is it",
    "are there",
    "does this",
    "is there",
    "does it",
    "break down",
    "break it down",
    "give me a summary",
    "give me summary",
    "que es",
    "que significa",
    "hay",
    "se puede",
    "desglosa",
    "desglosame",
    "dame un resumen",
    "dame resumen",
    "que dice",
    "que hace",
    "que son",
    "que pasa",
    "que paso",
    "por que",
    "quien",
    "explicame",
    "explica",
    "resume",
    "resumeme",
    "leeme",
    "lee",
    "traduce",
    "traduceme",
    "cuanto",
    "cuantos",
    "cuantas",
    "cuanta",
    "dime",
    "de que trata",
];

/// Requests for a tour of the window: its main parts numbered on screen, and what it is for.
/// Written as `apps::plain` leaves them: without "the", "el" or "la".
const TOUR_STARTS: &[&str] = &[
    "explain this window",
    "explain this screen",
    "explain this app",
    "explain window",
    "show me around",
    "give me a tour",
    "what can i do here",
    "what is this window for",
    "what are all these buttons",
    "what does each button do",
    "explicame esta ventana",
    "explicame esta pantalla",
    "explicame esta app",
    "explicame ventana",
    "dame un tour",
    "dame un recorrido",
    "que puedo hacer aqui",
    "para que sirve esta ventana",
    "para que sirven estos botones",
    "que hace cada boton",
    "ensename esta ventana",
    "ensename ventana",
];

/// Whether a request asks for a tour of the window (checked before an answer in words: "explain
/// this window" is a tour, "explain this error" an answer).
pub fn wants_tour(text: &str) -> bool {
    let plain = without_fillers(text);
    TOUR_STARTS.iter().any(|t| starts_with_words(&plain, t))
}

/// Words that ask about the whole screen rather than the window in front, written as
/// `apps::plain` leaves them (without "the", "el" or "la").
const SCREEN_PHRASES: &[&str] = &[
    "my screen",
    "my screens",
    "both screens",
    "my monitors",
    "both monitors",
    "can you see",
    "do you see",
    "what do you see",
    "mis pantallas",
    "ambas pantallas",
    "dos pantallas",
    "mis monitores",
    "puedes ver",
    "que ves",
    "ves mi",
    "ves mis",
    "on screen",
    "whole screen",
    "entire screen",
    "all my windows",
    "my open windows",
    "windows i have open",
    "what do i have open",
    "what i have open",
    "whats open",
    "what is open",
    "mi pantalla",
    "en pantalla",
    "toda pantalla",
    "tengo abierto",
    "tengo abierta",
    "tengo abiertas",
    "tengo abiertos",
    "todas mis ventanas",
    "mis ventanas",
    "ventanas abiertas",
];

/// The answer to "shall I send it?": `Some(true)` only for a plain yes, `Some(false)` for a plain
/// no, `None` for anything else ("yes, but change the date", "send it to Pedro instead"), which is
/// more to the task. A message sent by mistake cannot be taken back, so each word has to be known:
/// one that is not makes the answer more than a yes or a no.
pub fn yes_or_no(text: &str) -> Option<bool> {
    const YES: &[&str] = &[
        "si",
        "sip",
        "yes",
        "yeah",
        "yep",
        "yup",
        "sure",
        "ok",
        "okay",
        "vale",
        "dale",
        "claro",
        "envialo",
        "enviala",
        "enviaselo",
        "envia",
        "enviar",
        "mandalo",
        "mandala",
        "mandaselo",
        "manda",
        "send",
        "hazlo",
        "do",
        "adelante",
        "correcto",
        "correct",
        "perfecto",
        "perfect",
        "exacto",
        "absolutely",
        "confirmo",
        "listo",
        "afirmativo",
        "go",
    ];
    // Words that change nothing in a plain yes: "sí, por favor, envía el mensaje ya".
    const WITH_YES: &[&str] = &[
        "it", "that", "this", "message", "email", "mail", "ahead", "now", "right", "away",
        "please", "thanks", "thank", "you", "and", "so", "hey", "well", "of", "course", "mensaje",
        "correo", "lo", "eso", "asi", "que", "esta", "bien", "muy", "ya", "ahora", "mismo", "por",
        "favor", "porfa", "supuesto", "gracias", "y", "bueno", "oye", "pues",
    ];
    // "Don't" is read as "don t": the apostrophe is not a letter.
    const NO: &[&str] = &[
        "no",
        "nope",
        "nah",
        "not",
        "don",
        "dont",
        "never",
        "nunca",
        "cancel",
        "cancela",
        "cancelalo",
        "para",
        "espera",
        "esperate",
        "wait",
        "hold",
        "detente",
        "stop",
        "dejalo",
        "olvidalo",
        "negativo",
    ];
    // Words that may go with a plain no: "no, no lo envíes todavía", "I'm not sure".
    const WITH_NO: &[&str] = &[
        "lo", "la", "envies", "mandes", "hagas", "nada", "todavia", "aun", "ya", "ahora", "mejor",
        "gracias", "claro", "que", "bueno", "pues", "oye", "y", "por", "favor", "porfa", "un",
        "momento", "segundo", "estoy", "seguro", "segura", "t", "it", "do", "that", "send", "yet",
        "now", "on", "a", "moment", "second", "minute", "i", "m", "am", "sure", "want", "to",
        "please", "thanks", "ok", "okay", "so", "and", "hey", "well",
    ];
    let plain = apps::plain(text);
    // "Cancela la tarea" is a no to the send too.
    if only_stops(&plain) {
        return Some(false);
    }
    let words: Vec<&str> = plain.split_whitespace().collect();
    let only = |a: &[&str], b: &[&str]| words.iter().all(|w| a.contains(w) || b.contains(w));
    if words.iter().any(|w| NO.contains(w)) {
        return only(NO, WITH_NO).then_some(false);
    }
    // Asked back ("send it?") it is a doubt, or Wayfinder's own question heard again.
    let yes = words.iter().any(|w| YES.contains(w)) && only(YES, WITH_YES) && !text.contains('?');
    yes.then_some(true)
}

/// "Close", as an order, an answer or what is not to be done.
const CLOSE: &[&str] = &[
    "close", "closes", "closing", "cerrar", "cierra", "cierre", "cierres", "cierralo", "cierrala",
    "cierrame", "cerrarlo", "cerrarla", "cierro",
];

/// Whether what the user said asks to close something.
pub fn asks_to_close(text: &str) -> bool {
    apps::plain(text)
        .split_whitespace()
        .any(|w| CLOSE.contains(&w))
}

/// Whether a request asks for more than one thing: "close the calculator and the notepad".
pub fn asks_for_more(text: &str) -> bool {
    apps::plain(text).split_whitespace().skip(1).any(|w| {
        matches!(
            w,
            "and" | "then" | "also" | "y" | "e" | "luego" | "despues" | "tambien"
        )
    })
}

/// The answer to "shall I close it?": as `yes_or_no`, where "close it" and "cierra la pestaña" are
/// a plain yes too. Naming another one ("close the second one") is more to the task.
pub fn yes_or_no_to_close(text: &str) -> Option<bool> {
    if text.contains('?') {
        return None;
    }
    let words: Vec<String> = apps::plain(text)
        .split_whitespace()
        .filter(|w| !matches!(*w, "tab" | "window" | "pestaña" | "ventana"))
        .map(|w| if CLOSE.contains(&w) { "do" } else { w }.to_string())
        .collect();
    yes_or_no(&words.join(" "))
}

/// Whether a question is about the whole screen: "what do I have open?", "resume mi pantalla".
/// A command or a lesson that only mentions it is not one ("cambia el fondo de mi pantalla",
/// "enséñame a compartir mi pantalla").
pub fn wants_screen(text: &str) -> bool {
    if is_order(text) || wants_lesson(text) {
        return false;
    }
    let plain = format!(" {} ", apps::plain(text));
    SCREEN_PHRASES
        .iter()
        .any(|p| plain.contains(&format!(" {p} ")))
}

/// Whether a request names a window by one of `labels` (its app or the end of its title), as
/// in "what does the error in Notepad say?" or "¿qué dice el correo en Outlook?".
pub fn names_window(text: &str, labels: &[String]) -> bool {
    let plain = format!(" {} ", apps::plain(text));
    labels.iter().any(|label| {
        let label = apps::plain(label);
        label.chars().count() >= 4
            && ["in", "en", "on", "from", "de", "del"]
                .iter()
                .any(|by| plain.contains(&format!(" {by} {label} ")))
    })
}

/// What stops a task when said after Shift: the whole of it, so "para el viernes" goes on.
const STOP_WORDS: &[&str] = &[
    "stop",
    "stop it",
    "cancel",
    "cancel it",
    "never mind",
    "nevermind",
    "forget it",
    "abort",
    "para",
    "paralo",
    "parale",
    "detente",
    "detenlo",
    "cancela",
    "cancelalo",
    "basta",
    "ya",
    "ya no",
    "olvidalo",
    "no lo hagas",
    "alto",
    "no sigas",
    "ya no sigas",
    "no mas",
    "ya no mas",
    "leave it",
    "drop it",
    "that s enough",
    "para lo que estas haciendo",
    "deja lo que estas haciendo",
    "stop what you re doing",
    "stop what you are doing",
];

/// Whether what the user said while a task runs asks to stop it ("stop", "para", "cancélalo",
/// "cancela la tarea").
pub fn is_stop(text: &str) -> bool {
    let plain = without_fillers(text);
    STOP_WORDS.contains(&plain.as_str()) || only_stops(&plain)
}

/// "Para, para", "para ya", "ya, detente por favor", "stop that": only words that mean stop,
/// what is stopped (the task, "that") and courtesy, with at least one that means stop. Anything
/// else is part of a request: "para la música", "cancela la cita", "stop at the second folder".
fn only_stops(plain: &str) -> bool {
    const STOPS: &[&str] = &[
        "stop",
        "cancel",
        "abort",
        "halt",
        "quit",
        "end",
        "enough",
        "para",
        "parate",
        "paralo",
        "parala",
        "parale",
        "detente",
        "deten",
        "detenlo",
        "detenla",
        "cancela",
        "cancelar",
        "cancelalo",
        "cancelala",
        "aborta",
        "frena",
        "deja",
        "dejalo",
        "dejala",
        "basta",
        "suficiente",
        "alto",
    ];
    const ALSO: &[&str] = &[
        "ya",
        "ahora",
        "now",
        "it",
        "please",
        "por",
        "favor",
        "todo",
        "eso",
        "esto",
        "no",
        "right",
        "wait",
        "espera",
        "that",
        "this",
        "everything",
        "all",
        "there",
        "here",
        "task",
        "job",
        "doing",
        "working",
        "tarea",
        "proceso",
        "esa",
        "esta",
        "ese",
        "de",
        "hacer",
        "hacerlo",
        "asi",
        "ahi",
        "aqui",
        "mismo",
    ];
    let words: Vec<&str> = plain.split_whitespace().collect();
    words.len() <= 6
        && words.iter().any(|w| STOPS.contains(w))
        && words.iter().all(|w| STOPS.contains(w) || ALSO.contains(w))
}

/// Whether what the user said during a pause asks the task to go on ("sigue", "continúa",
/// "go on"): only such words and courtesy.
pub fn is_go_on(text: &str) -> bool {
    const GO_ON: &[&str] = &[
        "sigue",
        "siguele",
        "seguir",
        "continua",
        "continuale",
        "continuar",
        "adelante",
        "dale",
        "go",
        "continue",
        "resume",
        "keep",
    ];
    const ALSO: &[&str] = &[
        "on", "going", "ahead", "nomas", "ya", "si", "yes", "con", "eso", "lo", "tuyo", "la",
        "tarea", "it", "please", "por", "favor", "ahora", "now",
    ];
    let plain = without_fillers(text);
    let words: Vec<&str> = plain.split_whitespace().collect();
    !words.is_empty()
        && words.len() <= 6
        && words.iter().any(|w| GO_ON.contains(w))
        && words.iter().all(|w| GO_ON.contains(w) || ALSO.contains(w))
}

/// Requests that take the drawings off the screen.
const CLEAR_STARTS: &[&str] = &[
    "clear marks",
    "clear screen",
    "clear drawings",
    "erase drawings",
    "remove drawings",
    "remove marks",
    "hide marks",
    "borra los dibujos",
    "borra las marcas",
    "quita los dibujos",
    "quita las marcas",
    "limpia pantalla",
    "limpia los dibujos",
    "limpia las marcas",
];

/// What may follow them and still be only that: "borra los dibujos de la pantalla, por favor",
/// "remove the marks you made".
const CLEAR_ENDS: &[&str] = &[
    "de",
    "from",
    "off",
    "on",
    "in",
    "en",
    "pantalla",
    "screen",
    "mi",
    "my",
    "ya",
    "ahora",
    "now",
    "por",
    "favor",
    "porfa",
    "please",
    "todo",
    "todos",
    "todas",
    "all",
    "que",
    "hiciste",
    "pusiste",
    "dibujaste",
    "you",
    "made",
    "drew",
    "put",
];

/// Whether a request asks to clear the drawings (checked before commands: "borra" is one). Only
/// the whole of it: "quita las marcas de agua" is about the document.
pub fn wants_clear(text: &str) -> bool {
    let plain = without_fillers(text);
    matches!(
        plain.as_str(),
        "clear" | "limpia" | "limpiar" | "borra todo"
    ) || CLEAR_STARTS
        .iter()
        .any(|c| starts_with_words(&plain, c) && only_ends_with(&plain[c.len()..], CLEAR_ENDS))
}

/// Whether what is left of a request after the words that matter is only `ends`.
pub fn only_ends_with(rest: &str, ends: &[&str]) -> bool {
    rest.split_whitespace().all(|w| ends.contains(&w))
}

/// Questions that start like an answer but ask what to use, so they are pointed at: "what do I
/// click to save?", "¿qué hago para…?".
const POINT_STARTS: &[&str] = &[
    "what do i",
    "what should i",
    "what can i",
    "what button",
    "what menu",
    "que hago",
    "que tengo que",
    "que debo",
    "que boton",
    "que menu",
    "dime donde",
    "dime como",
    "tell me where",
    "tell me how",
];

/// Whether a request (not a command) wants an answer in words rather than a control pointed at.
pub fn wants_answer(text: &str) -> bool {
    let plain = without_fillers(text);
    if POINT_STARTS
        .iter()
        .chain(TEACH_STARTS)
        .any(|p| starts_with_words(&plain, p))
    {
        return false;
    }
    ANSWER_STARTS.iter().any(|a| starts_with_verb(&plain, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_is_answered_yes_no_or_with_more() {
        assert_eq!(yes_or_no("Sí."), Some(true));
        assert_eq!(yes_or_no("Sí, envíalo"), Some(true));
        assert_eq!(yes_or_no("Dale"), Some(true));
        for yes in [
            "Sí",
            "Yes, close it.",
            "Ciérrala",
            "Sí, cierra la pestaña",
            "Close the tab",
        ] {
            assert_eq!(yes_or_no_to_close(yes), Some(true), "{yes}");
        }
        for no in [
            "No",
            "Don't close it",
            "No la cierres",
            "No, no lo cierres todavía",
            "Cancela",
        ] {
            assert_eq!(yes_or_no_to_close(no), Some(false), "{no}");
        }
        for more in [
            "Close the second one",
            "Sí, pero guarda antes",
            "Close it?",
            "La otra",
            "",
        ] {
            assert_eq!(yes_or_no_to_close(more), None, "{more}");
        }
        assert!(asks_to_close("I want you to close the tab yourself"));
        assert!(asks_to_close("Cierra la tercera pestaña"));
        assert!(!asks_to_close("Abre una pestaña"));
        assert_eq!(yes_or_no("Yes, send it."), Some(true));
        assert_eq!(yes_or_no("No."), Some(false));
        assert_eq!(yes_or_no("No, no lo envíes todavía"), Some(false));
        assert_eq!(yes_or_no("No, ponle un saludo primero"), None);
        assert_eq!(yes_or_no("Cámbialo a mañana"), None);
        assert_eq!(yes_or_no(""), None);
    }

    #[test]
    fn only_a_plain_yes_sends() {
        for yes in [
            "Ok",
            "Okay.",
            "Sí, dale",
            "Sí, sí, por favor, envíalo ya",
            "Claro que sí",
            "Bueno, envíalo",
            "Envía el mensaje",
            "Mándalo ahora",
            "Send it",
            "Send it now, please",
            "Yes, please.",
            "Yeah, go ahead",
            "Do it",
            "Sure",
            "¡Hazlo!",
        ] {
            assert_eq!(yes_or_no(yes), Some(true), "{yes}");
        }
        for no in [
            "Don't send it",
            "Don’t send it",
            "Do not send it",
            "Wait, don't send it",
            "Not sure",
            "I'm not sure",
            "Not yet",
            "Never",
            "Wait",
            "Ok, no",
            "Mejor no",
            "No estoy seguro",
            "Espera un momento",
            "No lo mandes",
        ] {
            assert_eq!(yes_or_no(no), Some(false), "{no}");
        }
        // More to the task: it is planned again, and asked again before anything goes.
        for more in [
            "Go back",
            "Yes, but change the date",
            "Sí, pero ponle un saludo",
            "Dale, pero quita lo último",
            "Envíalo mañana a las 8",
            "Send it to Pedro instead",
            "Send it tomorrow",
            "Envía otro mensaje",
            "A ver si está bien",
            "¿Lo envío?",
            "Send it?",
            "Ya",
        ] {
            assert_eq!(yes_or_no(more), None, "{more}");
        }
    }

    #[test]
    fn a_request_may_ask_for_more_than_one_thing() {
        for more in [
            "Cierra la calculadora y el bloc de notas.",
            "Close this tab and open Word",
            "cierra esto, luego abre el correo",
        ] {
            assert!(asks_for_more(more), "{more}");
        }
        for one in ["Cierra la calculadora, por favor", "close it", "¿Y esto?"] {
            assert!(!asks_for_more(one), "{one}");
        }
    }

    #[test]
    fn questions_about_both_screens_are_about_the_screen() {
        assert!(wants_screen("Can you see both of my screens?"));
        assert!(wants_screen("¿Puedes ver mis dos pantallas?"));
        assert!(wants_screen("¿Qué ves?"));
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

    #[test]
    fn questions_about_the_window_are_answered() {
        for question in [
            "What does this error mean?",
            "Summarize this email.",
            "Read me the subject",
            "How many files are selected?",
            "¿Qué significa este error?",
            "Resume este correo",
            "Por favor, léeme el asunto",
            "¿Cuánto suma esta columna?",
            "Explícame esta gráfica",
            "Dime de qué trata la página",
            "Qué hace este botón",
        ] {
            assert_eq!(of(question), Intent::Answer, "{question}");
        }
        // Done for the user unless they ask to be taught.
        for question in [
            "Where is the history?",
            "How do I change the background?",
            "¿Dónde está la configuración?",
            "¿Cómo cambio el fondo?",
            "Which button prints?",
            "What do I click to save?",
            "¿Qué hago para exportar?",
            "Show me the history",
        ] {
            assert_eq!(of(question), Intent::Do, "{question}");
        }
        for question in [
            "Explain to me how to change the background",
            "Break down for me how to export this",
            "Show me how to add a column",
            "Enséñame a guardar como PDF",
            "Dime dónde está el historial",
            "Explícame cómo exportar a PDF",
            "Tell me where the history is",
            "Walk me through adding a column",
        ] {
            assert_eq!(of(question), Intent::Point, "{question}");
            assert!(wants_teaching(question), "{question}");
        }
        for question in [
            "Break down this report",
            "Is there a dark mode?",
            "¿Se puede exportar a PDF?",
            "¿Hay errores en la lista?",
        ] {
            assert_eq!(of(question), Intent::Answer, "{question}");
        }
        assert_eq!(of("Abre el explorador de archivos"), Intent::Do);
        assert!(wants_tour("Explícame esta ventana"));
        assert!(wants_tour("Show me around"));
        assert!(wants_tour("¿Qué puedo hacer aquí?"));
        assert!(!wants_tour("Explícame este error"));
        assert!(wants_screen("What do I have open?"));
        assert!(wants_screen("Resume todo lo que tengo abierto"));
        assert!(wants_screen("¿Qué hay en la pantalla?"));
        assert!(wants_screen("Summarize my screen"));
        assert!(
            !wants_screen("Open the screen settings"),
            "no phrase about the screen"
        );
        for asks in [
            "¿Puedes ver mis dos pantallas?",
            "Can you see both screens?",
            "¿Puedes decirme qué tengo abierto?",
            "Quiero que me digas qué tengo abierto",
            "Busca el error en mi pantalla",
            "Check my screen",
            "Take a look at my screen",
            "Ve mi pantalla y dime qué falla",
            "Enséñame lo que tengo abierto",
            "Haz un resumen de mi pantalla",
            "Can you make a summary of my screen?",
            "¿Puedes darme un resumen de lo que tengo abierto?",
            "Tell me how many windows I have open",
            "Dime cómo se llama el documento que tengo abierto",
        ] {
            assert!(wants_screen(asks), "{asks}");
        }
        for does in [
            "Guarda el documento que tengo abierto",
            "¿Puedes guardar el documento que tengo abierto?",
            "Quiero que guardes el documento que tengo abierto",
            "Could you please close all my windows?",
            "Cambia el fondo de mi pantalla",
            "Share my screen in Teams",
            "Comparte mi pantalla",
            "Close all my windows",
            "Ve a la ventana que tengo abierta",
        ] {
            assert!(!wants_screen(does), "{does}");
            assert!(is_command(does), "{does}");
        }
        for lesson in [
            "Enséñame a compartir mi pantalla",
            "Show me how to share my screen",
            "Enséñame a exportar a PDF en Word",
            "Dime cómo comparto mi pantalla",
            "Dime cómo se exporta a PDF en Word",
        ] {
            assert!(wants_lesson(lesson) && !wants_screen(lesson), "{lesson}");
        }
        for shown in [
            "Enséñame el error en Word",
            "Dime dónde dice el total en Word",
            "Tell me how much the invoice in Word adds up to",
        ] {
            assert!(!wants_lesson(shown), "{shown}");
        }
        let notepad = ["Notepad".to_string(), "Bloc de notas".to_string()];
        assert!(names_window(
            "What does the error in Notepad say?",
            &notepad
        ));
        assert!(names_window(
            "¿Qué dice el error en el bloc de notas?",
            &notepad
        ));
        assert!(!names_window("Take notes", &notepad));
        assert!(
            !names_window("What is in it?", &["it".to_string()]),
            "too short a label"
        );
        assert!(is_stop("Stop!"));
        assert!(is_stop("Para."));
        assert!(is_stop("Okay, cancélalo"));
        assert!(!is_stop("Para el viernes"), "only the whole of it");
        assert!(!is_stop("Stop at the second folder"));
        assert!(is_stop("Para, para."));
        assert!(is_stop("¡Para ya!"));
        assert!(is_stop("Ya, detente por favor"));
        assert!(is_stop("Stop, stop, stop"));
        assert!(!is_stop("No, usa la carpeta Descargas"));
        for stop in [
            "Cancela la tarea",
            "Detén la tarea",
            "Stop that",
            "Cancel the task",
            "Párate",
            "Stop doing that",
            "Deja de hacer eso, por favor",
            "Para ahí",
            "Déjalo así",
            "Cancela esa tarea ya",
            "Stop what you're doing",
            "Okay, that's enough",
            "No sigas",
        ] {
            assert!(is_stop(stop), "{stop}");
            // As the answer to "shall I send it?", never a yes.
            assert_ne!(yes_or_no(stop), Some(true), "{stop}");
        }
        assert_eq!(yes_or_no("Cancela la tarea"), Some(false));
        assert_eq!(yes_or_no("Stop that"), Some(false));
        assert_eq!(yes_or_no("Ya"), None);
        for more in [
            "Cancela la cita del lunes",
            "Cancel that order",
            "Detén la música",
            "Deja abierto el correo",
            "Don't stop",
            "¿Para qué?",
            "Termina la tarea",
            "Finish the task",
            "Go to the end",
        ] {
            assert!(!is_stop(more), "{more}");
        }
        assert!(is_go_on("Sigue."));
        assert!(is_go_on("Sí, continúa"));
        assert!(is_go_on("Okay, go on"));
        assert!(is_go_on("Dale, sigue con lo tuyo"));
        assert!(!is_go_on("Abre el correo y escribe hola"));
        assert!(
            !is_go_on("Sigue las instrucciones del correo"),
            "a request, not go on"
        );
        assert!(!is_go_on("Go to settings"));
        assert!(!is_stop("Para la música"));
        // "Abre…" heard as "Para…": a request, not a stop, and more to a send, not a no.
        assert!(!is_stop("Para la configuración de Bluetooth"));
        assert!(!is_stop(
            "Para el explorador de archivos y crea una carpeta"
        ));
        assert_eq!(yes_or_no("Para la configuración de Bluetooth"), None);
        assert_eq!(of("Para la configuración de Bluetooth"), Intent::Do);
        assert!(wants_clear("Borra los dibujos"));
        assert!(wants_clear("Clear."));
        assert!(wants_clear("Ok, limpia la pantalla"));
        assert!(!wants_clear("Borra el archivo"));
        assert!(wants_clear("Borra los dibujos de la pantalla, por favor"));
        assert!(wants_clear("Remove the marks you made"));
        for other in [
            "Quita las marcas de agua",
            "Clear the screen recordings",
            "Borra los dibujos del documento",
            "Limpia la pantalla del juego",
        ] {
            assert!(!wants_clear(other), "{other}");
            assert_eq!(of(other), Intent::Do, "{other}");
        }
        assert_eq!(of("Y ahora ciérralo"), Intent::Do);
        assert_eq!(of("Ábrelo"), Intent::Do);
        assert_eq!(of("Tradúcelo al inglés"), Intent::Answer);
        assert_eq!(of("Resúmelo"), Intent::Answer);
        assert_eq!(of("Lee el asunto"), Intent::Answer);
        assert_eq!(
            of("Dame un resumen"),
            Intent::Answer,
            "«dame» is not «da» + a pronoun"
        );
        assert!(!is_command("Dame un resumen"));
    }

    #[test]
    fn the_last_answer_is_asked_for_again() {
        for (text, again) in [
            ("Repeat that, please.", Again::Say),
            ("¿Qué dijiste?", Again::Say),
            ("Repite", Again::Say),
            ("copia tu respuesta", Again::Copy { sure: true }),
            ("Copy that", Again::Copy { sure: false }),
            ("What did you just do?", Again::Steps),
            ("oye, ¿qué hiciste?", Again::Steps),
        ] {
            assert_eq!(about_the_last(text), Some(again), "{text}");
        }
        for other in [
            "repeat this song",
            "repite la canción",
            "repítela",
            "copy the first row",
            "copia el correo",
            "what did you do with the file?",
            "¿qué hiciste ayer?",
        ] {
            assert_eq!(about_the_last(other), None, "{other}");
        }
    }

    #[test]
    fn a_task_may_end_in_an_answer() {
        for told in [
            "Selecciona el texto en el editor y dime lo que dice en inglés.",
            "Open the report and tell me what it says",
            "abre el informe y resúmelo",
        ] {
            assert!(asks_to_be_told(told), "{told}");
        }
        for done in ["Abre el editor y escribe hola", "Select all and copy it"] {
            assert!(!asks_to_be_told(done), "{done}");
        }
    }

    #[test]
    fn a_question_may_be_about_the_selected_text() {
        for text in [
            "Translate what I selected",
            "resume lo que seleccioné",
            "explain the highlighted text",
            "¿qué significa el texto seleccionado?",
            "traduce la selección al inglés",
        ] {
            assert_eq!(about_selection(text), Some(Selection::Named), "{text}");
            assert!(!is_command(text) && !wants_tour(text), "{text}");
            assert!(crate::media::parse(text).is_none(), "{text}");
        }
        for text in [
            "traduce esto",
            "Summarize this, please",
            "translate this to English",
        ] {
            assert_eq!(about_selection(text), Some(Selection::Maybe), "{text}");
        }
        for text in [
            "explain this error",
            "explain this window",
            "resume este correo",
            "delete what I selected",
            "¿qué dice el correo?",
        ] {
            assert_eq!(about_selection(text), None, "{text}");
        }
    }

    #[test]
    fn a_window_is_kept_away_by_voice() {
        for text in [
            "This window is private.",
            "this app is private",
            "Esta ventana es privada",
            "esta app es privada, por favor",
            "marca esta ventana como privada",
        ] {
            assert_eq!(keeps_away(text), Some(Keep::Private), "{text}");
        }
        for text in [
            "Never read this window",
            "don't read this page again",
            "nunca leas esta ventana",
            "no leas esta página nunca más",
        ] {
            assert_eq!(keeps_away(text), Some(Keep::Unread), "{text}");
        }
        for text in [
            "is this window private?",
            "open a private window",
            "abre una ventana privada",
            "no leas",
            "read this window",
            "esta ventana es privada y ciérrala",
        ] {
            assert_eq!(keeps_away(text), None, "{text}");
        }
    }

    #[test]
    fn what_is_dictated_is_kept_as_said() {
        for (text, typed) in [
            ("Dicta.", ""),
            ("escribe lo que diga", ""),
            ("Dictate, please", ""),
            ("Dicta: Nos vemos a las 5, ¿ok?", "Nos vemos a las 5, ¿ok?"),
            (
                "Oye, dicta el informe está listo.",
                "el informe está listo.",
            ),
            ("dictate See you tomorrow", "See you tomorrow"),
        ] {
            assert_eq!(dictation(text).as_deref(), Some(typed), "{text}");
        }
        for text in [
            "dictado médico",
            "abre el dictado",
            "escribe hola",
            "dictaminar",
        ] {
            assert_eq!(dictation(text), None, "{text}");
        }
    }
}

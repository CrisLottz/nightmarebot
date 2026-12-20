//! The words Wayfinder shows, in English and Spanish.
//!
//! The menu and the "Listening…" pill follow `ui_language` (or Windows' display language).
//! Everything after the request follows the language it was spoken in.

use crate::brain::Language;
use crate::clock::Stamp;

pub struct Strings {
    pub listening: &'static str,
    pub loading: &'static str,
    pub thinking: &'static str,
    pub not_heard: &'static str,
    pub blocked: &'static str,
    pub doing: &'static str,
    pub what_to_do: &'static str,
    pub paused: &'static str,
    /// Shift during a task.
    pub listening_more: &'static str,
    /// What the user added during a task; `{what}` is it.
    pub added: &'static str,
    pub heard_nothing: &'static str,
    pub stopped_by_voice: &'static str,
    pub pause_too_long: &'static str,
    pub your_turn: &'static str,
    pub your_turn_key: &'static str,
    pub not_confirmed: &'static str,
    /// A risky step waited a minute and the user did nothing.
    pub not_confirmed_in_time: &'static str,
    pub no_controls: &'static str,
    /// A drag that could delete or send; `{name}` is the control.
    pub drag_risky: &'static str,
    pub stuck: &'static str,
    pub window_closed: &'static str,
    pub too_many_steps: &'static str,
    pub terminal_cannot_confirm: &'static str,
    pub done_in: &'static str,
    pub stopped: &'static str,
    pub model: &'static str,
    pub unload: &'static str,
    pub open_config: &'static str,
    pub open_logs: &'static str,
    pub autostart: &'static str,
    pub quit: &'static str,
    pub already_running: &'static str,
    pub hotkey_taken: &'static str,
    pub config_problem: &'static str,
    pub open_lessons: &'static str,
    pub open_preferences: &'static str,
    pub forget_preferences: &'static str,
    pub clear_drawings: &'static str,
    /// A preference was kept; `{what}` is it.
    pub remembered: &'static str,
    pub forgot: &'static str,
    /// The menu item that turns the wake word on and off: "Listen for “Wayfinder”".
    pub listen_for: &'static str,
    pub wake_failed: &'static str,
    pub no_guest: &'static str,
    pub speak_answers: &'static str,
    pub private_needs_local: &'static str,
    pub speech_language: &'static str,
    /// The voice submenu, and how each voice is described: female, male, and an online one.
    pub voice: &'static str,
    pub female: &'static str,
    pub male: &'static str,
    pub online: &'static str,
    pub action_speed: &'static str,
    /// Deliberate, balanced, fast.
    pub paces: [&'static str; 3],
    /// The caption's submenu, its styles and sizes, and the sample shown when one is picked.
    pub caption: &'static str,
    pub caption_styles: [&'static str; 2],
    pub caption_sizes: [&'static str; 4],
    pub caption_sample: &'static str,
    pub obey: &'static str,
    pub think_steps: &'static str,
    pub about_to: &'static str,
    pub esc_cancels: &'static str,
    pub open_in_vm: &'static str,
    pub app_not_found: &'static str,
    pub app_not_front: &'static str,
    /// A window a task switched to did not come to the front; `{window}` is its app.
    pub window_not_front: &'static str,
    pub private_on_cloud: &'static str,
    // The journal's digest.
    pub requests: &'static str,
    pub request_one: &'static str,
    pub answered: &'static str,
    pub answered_one: &'static str,
    pub from_memory: &'static str,
    pub from_memory_one: &'static str,
    pub not_heard_short: &'static str,
    pub cancelled_short: &'static str,
    pub failed_short: &'static str,
    pub cancelled_one: &'static str,
    pub failed_one: &'static str,
    pub average: &'static str,
    pub work_omitted: &'static str,
    pub correction: &'static str,
    pub learned: &'static str,
    pub how_clicked: &'static str,
    pub how_corrected: &'static str,
    pub how_observed: &'static str,
    pub date: fn(&Stamp) -> String,
    pub seconds: fn(f64) -> String,
}

pub static EN: Strings = Strings {
    listening: "Listening… (Esc cancels)",
    loading: "Loading the model",
    thinking: "Thinking",
    not_heard: "I did not hear a request. Press the hotkey and try again.",
    blocked: "This window is in blocked_windows: Wayfinder leaves it alone.",
    doing: "Doing",
    what_to_do: "What should I do? Say the task after \"do it\".",
    paused: "Paused: you took over. The hotkey goes on, Esc stops.",
    listening_more: "Listening: add to the task, or say “stop”.",
    added: "Got it, going on with: {what}",
    heard_nothing: "I heard nothing; going on.",
    stopped_by_voice: "Stopped, as you said.",
    pause_too_long: "Stopped: paused for too long.",
    your_turn: "Your turn: click it yourself to go on, within a minute. Shift: talk to me. Esc: stop.",
    your_turn_key: "Your turn: press {key} yourself to go on, within a minute. Shift: talk to me. Esc: stop.",
    not_confirmed: "Stopped: you did something else.",
    not_confirmed_in_time: "Stopped: I waited a minute for you to confirm.",
    no_controls: "This window does not expose its controls; here I can only point.",
    drag_risky: "A drag with \"{name}\" could delete or send something: do that one yourself.",
    stuck: "Stopped: I was repeating the same step.",
    window_closed: "The window closed.",
    too_many_steps: "Stopped after {n} steps.",
    terminal_cannot_confirm: "That step needs your own click; only the tray app can wait for it.",
    done_in: "done in {n} steps",
    stopped: "stopped",
    model: "Model",
    unload: "Free the memory now",
    open_config: "Open settings",
    open_logs: "Open logs",
    autostart: "Start with Windows",
    quit: "Quit",
    already_running: "Wayfinder is already running: its icon is in the taskbar, under the hidden icons.",
    hotkey_taken: "Another program already uses this hotkey. Choose another one in the settings (hotkey) and restart Wayfinder:",
    config_problem: "There is a problem in the settings",
    open_lessons: "Open what it learned",
    open_preferences: "Open my preferences",
    forget_preferences: "Forget my preferences",
    clear_drawings: "Clear the drawings",
    remembered: "I'll keep it in mind: {what}",
    forgot: "Done: I forgot what you asked me to keep in mind.",
    listen_for: "Listen for",
    wake_failed: "The wake word is off",
    no_guest: "This VM has no Wayfinder agent: run wayfinder-guest.exe inside it",
    speak_answers: "Say the answers out loud",
    private_needs_local: "This window is private and Claude never sees private windows: add a local model to the settings to ask about it.",
    speech_language: "Language (menu, listening, replies)",
    voice: "Voice",
    female: "female",
    male: "male",
    online: "online: the reply text goes to Microsoft",
    action_speed: "Speed of the steps",
    paces: ["Deliberate", "Balanced", "Fast"],
    caption: "Caption",
    caption_styles: ["Classic", "Glass"],
    caption_sizes: ["Small", "Medium", "Large", "Extra large"],
    caption_sample: "Captions will look like this. Ask me anything about this window.",
    obey: "Do what I ask (instead of showing me how)",
    think_steps: "Think before each step (slower, surer)",
    about_to: "I'll do it",
    esc_cancels: "Esc cancels",
    open_in_vm: "I cannot open apps inside a VM yet.",
    app_not_found: "There is no app called “{app}” in the Start menu.",
    app_not_front: "{app} opened but did not come to the front.",
    window_not_front: "The {window} window did not come to the front.",
    private_on_cloud: "This window is private and Claude never sees it, so I stopped here.",
    requests: "requests",
    request_one: "request",
    answered: "answered",
    answered_one: "answered",
    from_memory: "from memory",
    from_memory_one: "from memory",
    not_heard_short: "not heard",
    cancelled_short: "cancelled",
    failed_short: "failed",
    cancelled_one: "cancelled",
    failed_one: "failed",
    average: "average",
    work_omitted: "work (details omitted)",
    correction: "correction",
    learned: "Learned",
    how_clicked: "you clicked it",
    how_corrected: "after your correction",
    how_observed: "you clicked it twice",
    date: |d| d.date(),
    seconds: |s| format!("{s:.1} s"),
};

pub static ES: Strings = Strings {
    listening: "Te escucho… (Esc cancela)",
    loading: "Cargando el modelo",
    thinking: "Pensando",
    not_heard: "No escuché ninguna petición. Pulsa el atajo y vuelve a intentarlo.",
    blocked: "Esta ventana está en blocked_windows: Wayfinder no la toca.",
    doing: "Haciendo",
    what_to_do: "¿Qué hago? Di la tarea después de «hazlo».",
    paused: "Pausado: tomaste el control. El atajo sigue, Esc para.",
    listening_more: "Te escucho: añade algo a la tarea o di «para».",
    added: "Entendido, sigo con: {what}",
    heard_nothing: "No oí nada; sigo.",
    stopped_by_voice: "Detenido, como dijiste.",
    pause_too_long: "Paré: estuvo pausado demasiado tiempo.",
    your_turn: "Te toca: haz clic tú para seguir; tienes un minuto. Shift: háblame. Esc: parar.",
    your_turn_key: "Te toca: pulsa {key} tú para seguir; tienes un minuto. Shift: háblame. Esc: parar.",
    not_confirmed: "Paré: hiciste otra cosa.",
    not_confirmed_in_time: "Paré: esperé un minuto a que confirmaras.",
    no_controls: "Esta ventana no expone sus controles; aquí solo puedo señalar.",
    drag_risky: "Arrastrar con «{name}» podría borrar o enviar algo: ese hazlo tú.",
    stuck: "Paré: repetía el mismo paso.",
    window_closed: "La ventana se cerró.",
    too_many_steps: "Paré tras {n} pasos.",
    terminal_cannot_confirm: "Ese paso necesita tu propio clic; solo la app de la bandeja puede esperarlo.",
    done_in: "hecho en {n} pasos",
    stopped: "detenido",
    model: "Modelo",
    unload: "Liberar la memoria ahora",
    open_config: "Abrir la configuración",
    open_logs: "Abrir los registros",
    autostart: "Iniciar con Windows",
    quit: "Salir",
    already_running: "Wayfinder ya está abierto: su icono está en la barra de tareas, entre los iconos ocultos.",
    hotkey_taken: "Otro programa ya usa este atajo. Elige otro en la configuración (hotkey) y reinicia Wayfinder:",
    config_problem: "Hay un problema en la configuración",
    open_lessons: "Abrir lo aprendido",
    open_preferences: "Abrir mis preferencias",
    forget_preferences: "Olvidar mis preferencias",
    clear_drawings: "Borrar los dibujos",
    remembered: "Lo tendré en cuenta: {what}",
    forgot: "Listo: olvidé lo que me pediste tener en cuenta.",
    listen_for: "Escuchar",
    wake_failed: "La palabra de activación está apagada",
    no_guest: "Esta VM no tiene el agente de Wayfinder: abre wayfinder-guest.exe dentro de ella",
    speak_answers: "Decir las respuestas en voz alta",
    private_needs_local: "Esta ventana es privada y Claude nunca ve ventanas privadas: agrega un modelo local en la configuración para preguntar por ella.",
    speech_language: "Idioma (menú, escucha, respuestas)",
    voice: "Voz",
    female: "femenina",
    male: "masculina",
    online: "en línea: el texto de la respuesta va a Microsoft",
    action_speed: "Velocidad de los pasos",
    paces: ["Pausada", "Equilibrada", "Rápida"],
    caption: "Texto en pantalla",
    caption_styles: ["Clásico", "Vidrio"],
    caption_sizes: ["Pequeño", "Mediano", "Grande", "Muy grande"],
    caption_sample: "Así se verá el texto en pantalla. Pregúntame lo que quieras de esta ventana.",
    obey: "Hacer lo que pido (en vez de enseñarme cómo)",
    think_steps: "Pensar antes de cada paso (más lento, más seguro)",
    about_to: "Lo hago",
    esc_cancels: "Esc cancela",
    open_in_vm: "Todavía no puedo abrir apps dentro de una VM.",
    app_not_found: "No hay ninguna app llamada «{app}» en el menú Inicio.",
    app_not_front: "{app} se abrió pero no pasó al frente.",
    window_not_front: "La ventana de {window} no pasó al frente.",
    private_on_cloud: "Esta ventana es privada y Claude nunca la ve, así que me detuve aquí.",
    requests: "peticiones",
    request_one: "petición",
    answered: "respondidas",
    answered_one: "respondida",
    from_memory: "de memoria",
    from_memory_one: "de memoria",
    not_heard_short: "sin oír",
    cancelled_short: "canceladas",
    failed_short: "con error",
    cancelled_one: "cancelada",
    failed_one: "error",
    average: "media",
    work_omitted: "trabajo (detalle omitido)",
    correction: "corrección",
    learned: "Aprendido",
    how_clicked: "le diste clic",
    how_corrected: "tras tu corrección",
    how_observed: "le diste clic dos veces",
    date: |d| format!("{:02}/{:02}/{:04}", d.day, d.month, d.year),
    seconds: |s| format!("{s:.1} s").replace('.', ","),
};

pub fn for_language(lang: Language) -> &'static Strings {
    match lang {
        Language::Spanish => &ES,
        Language::English => &EN,
    }
}

/// The interface language: `setting` ("es", "en") or, when empty, Windows' display language.
/// The menu's and captions' words: the language picked in the menu, else `setting` (the
/// settings' `ui_language`) or Windows'.
pub fn interface(setting: &str) -> &'static Strings {
    for_language(crate::config::State::load().language(setting))
}

pub fn interface_language(setting: &str) -> Language {
    match setting.trim().to_lowercase().as_str() {
        "es" | "spanish" | "español" => Language::Spanish,
        "en" | "english" | "inglés" => Language::English,
        _ => {
            // The primary language is the low 10 bits of the LANGID; 0x0A is Spanish.
            let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
            if id & 0x3FF == 0x0A {
                Language::Spanish
            } else {
                Language::English
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_wins_over_windows() {
        assert_eq!(interface_language("es"), Language::Spanish);
        assert_eq!(interface_language(" EN "), Language::English);
    }
}

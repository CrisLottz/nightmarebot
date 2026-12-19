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
pub fn interface(setting: &str) -> &'static Strings {
    for_language(interface_language(setting))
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

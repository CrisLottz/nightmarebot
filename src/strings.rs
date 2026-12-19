//! The words Wayfinder shows, in English and Spanish.
//!
//! The menu and the "Listening…" pill follow `ui_language` (or Windows' display language).
//! Everything after the request follows the language it was spoken in.

use crate::brain::Language;

pub struct Strings {
    pub listening: &'static str,
    pub loading: &'static str,
    pub thinking: &'static str,
    pub not_heard: &'static str,
    pub blocked: &'static str,
    pub cancelled: &'static str,
    pub model: &'static str,
    pub unload: &'static str,
    pub open_config: &'static str,
    pub open_logs: &'static str,
    pub autostart: &'static str,
    pub quit: &'static str,
    pub already_running: &'static str,
    pub hotkey_taken: &'static str,
    pub config_problem: &'static str,
}

pub static EN: Strings = Strings {
    listening: "Listening… (Esc cancels)",
    loading: "Loading the model",
    thinking: "Thinking",
    not_heard: "I did not hear a request. Press the hotkey and try again.",
    blocked: "This window is in blocked_windows: Wayfinder leaves it alone.",
    cancelled: "Cancelled",
    model: "Model",
    unload: "Free the memory now",
    open_config: "Open settings",
    open_logs: "Open logs",
    autostart: "Start with Windows",
    quit: "Quit",
    already_running: "Wayfinder is already running: its icon is in the taskbar, under the hidden icons.",
    hotkey_taken: "Another program already uses this hotkey. Choose another one in the settings (hotkey) and restart Wayfinder:",
    config_problem: "There is a problem in the settings",
};

pub static ES: Strings = Strings {
    listening: "Te escucho… (Esc cancela)",
    loading: "Cargando el modelo",
    thinking: "Pensando",
    not_heard: "No escuché ninguna petición. Pulsa el atajo y vuelve a intentarlo.",
    blocked: "Esta ventana está en blocked_windows: Wayfinder no la toca.",
    cancelled: "Cancelado",
    model: "Modelo",
    unload: "Liberar la memoria ahora",
    open_config: "Abrir la configuración",
    open_logs: "Abrir los registros",
    autostart: "Iniciar con Windows",
    quit: "Salir",
    already_running: "Wayfinder ya está abierto: su icono está en la barra de tareas, entre los iconos ocultos.",
    hotkey_taken: "Otro programa ya usa este atajo. Elige otro en la configuración (hotkey) y reinicia Wayfinder:",
    config_problem: "Hay un problema en la configuración",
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

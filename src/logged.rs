//! What the log may hold.
//!
//! The log says what Wayfinder did, to find out later why something went wrong: the action, the
//! kind of control, how long it took, how it ended. It never holds the words: not what the user
//! said, typed or asked to keep in mind, not what a window shows, and not the name of a control,
//! which in a chat is a person's. What was there is told by its length.
//!
//! Only `RUST_LOG=debug`, set by hand to look into a problem, writes the questions to the model
//! and its answers whole.

/// The most of an error that is logged: a server may answer with the whole question it was asked.
const LONGEST: usize = 300;

/// How long a text is, in place of it: `24 characters`.
pub fn length(text: &str) -> String {
    match text.chars().count() {
        1 => "1 character".into(),
        n => format!("{n} characters"),
    }
}

/// An error or a reason without what it quotes, which may be the user's words, a name or the
/// model's answer: `there is no app called "…" (7 characters)`. Everything from the first quote
/// to the last goes, since what is quoted may have quotes of its own.
pub fn unquoted(text: &str) -> String {
    let short = |text: &str| match text.char_indices().nth(LONGEST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    };
    let Some(from) = text.find(['"', '“', '«']) else {
        return short(text);
    };
    let inside = text[from..].chars().next().map_or(0, char::len_utf8) + from;
    // Without a closing quote, the rest of the text is what is quoted.
    let (quoted, rest) = match text[inside..].rfind(['"', '”', '»']) {
        Some(at) => {
            let end = inside + at;
            let after = end + text[end..].chars().next().map_or(0, char::len_utf8);
            (&text[inside..end], &text[after..])
        }
        None => (&text[inside..], ""),
    };
    short(&format!(
        "{}\"…\" ({}){rest}",
        &text[..from],
        length(quoted)
    ))
}

/// A panic for the log: where, and why, without the text it was cutting or reading when it failed.
pub fn panic(info: &std::panic::PanicHookInfo) -> String {
    without_the_text(&info.to_string())
}

/// `byte index 3 is not a char boundary; it is inside 'ñ' (bytes 2..4) of `…``: the standard
/// library's message for a text cut in the wrong place ends with the text itself.
fn without_the_text(message: &str) -> String {
    let end = ["; it is inside ", " of `", " slicing `"]
        .iter()
        .filter_map(|mark| message.find(mark))
        .min()
        .unwrap_or(message.len());
    unquoted(&message[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_told_by_its_length() {
        assert_eq!(length("llego a las 8"), "13 characters");
        assert_eq!(length("ñ"), "1 character");
        assert_eq!(length(""), "0 characters");
    }

    #[test]
    fn what_an_error_quotes_is_left_out() {
        assert_eq!(
            unquoted("button \"Chat with Robin\" is no longer there"),
            "button \"…\" (15 characters) is no longer there"
        );
        assert_eq!(
            unquoted("No hay ninguna app llamada «banco» en el menú Inicio."),
            "No hay ninguna app llamada \"…\" (5 characters) en el menú Inicio."
        );
        assert_eq!(unquoted("the window is gone"), "the window is gone");
        // Quotes inside what is quoted, and an answer cut before its end.
        let answer = format!(
            "the model answered {:?}: EOF",
            r#"{"text":"see you at 8 "sharp""}"#
        );
        assert!(!unquoted(&answer).contains("see you"), "{answer}");
        assert!(unquoted(&answer).ends_with(": EOF"));
        assert_eq!(
            unquoted("it wrote \"see you"),
            "it wrote \"…\" (7 characters)"
        );
    }

    #[test]
    fn a_question_sent_back_by_a_server_is_cut() {
        let echo = format!("invalid input: {}", "tell Robin I am late ".repeat(100));
        assert!(unquoted(&echo).chars().count() <= LONGEST + 1);
    }

    #[test]
    fn a_panic_is_logged_without_the_text_it_was_reading() {
        assert_eq!(
            without_the_text(
                "panicked at src/text.rs:10:5:\nbyte index 3 is not a char boundary; it is inside \
                 'ñ' (bytes 2..4) of `mañana voy`"
            ),
            "panicked at src/text.rs:10:5:\nbyte index 3 is not a char boundary"
        );
        assert_eq!(
            without_the_text("begin <= end (4 <= 2) when slicing `hola`"),
            "begin <= end (4 <= 2) when"
        );
    }
}

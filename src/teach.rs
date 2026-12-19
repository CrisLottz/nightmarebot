//! "Teach me": find what a request needs in a window and say where it is.
//!
//! The accessibility list comes first: it is fast, and every element in it has an exact
//! rectangle. A screenshot goes to the model only when the list is too short or nothing in it
//! fits (canvas apps, games, some Electron apps).

use anyhow::Result;
use log::info;

use crate::brain::{self, Brain, Language, Target};
use crate::capture;
use crate::config::Config;
use crate::overlay::Mark;
use crate::uia::{self, Rect};

/// Fewer elements, shorter prompt, faster answer; 80 covers a busy window.
pub const MAX_ELEMENTS: usize = 80;
/// Below this many elements the accessibility tree is not worth asking about.
pub const MIN_ELEMENTS: usize = 3;

pub struct Found {
    pub answer: brain::Answer,
    pub mark: Option<Mark>,
    /// Where, in words, for the terminal.
    pub place: String,
}

/// Which way the model reads the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sight {
    /// The accessibility list first; a screenshot when the list is too short or nothing in it
    /// fits.
    #[default]
    Auto,
    /// Only the screenshot: for measuring how well a model points at pixels.
    Screenshot,
}

pub fn find(
    brain: &Brain,
    config: &Config,
    request: &str,
    lang: Language,
    window: uia::ForegroundWindow,
    sight: Sight,
) -> Result<Found> {
    let window_rect = window.rect;
    let title = window.title.clone();
    let snapshot = uia::snapshot(window.clone(), MAX_ELEMENTS)?;
    info!(
        "{} elements read in {} ms",
        snapshot.elements.len(),
        snapshot.took_ms
    );

    let mut answer = None;
    if sight == Sight::Auto && snapshot.elements.len() >= MIN_ELEMENTS {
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
            let shot = capture::capture_window(&window)?.fit(config.screenshot_max_side);
            let a = brain.point_with_screenshot(request, lang, &title, &shot.to_png()?)?;
            info!(
                "screenshot answer in {} ms: {:?}",
                a.took.as_millis(),
                a.target
            );
            a
        }
    };

    let (mark, place) = match answer.target {
        Target::Element(id) => {
            let e = snapshot.element(id).expect("checked by the brain");
            (
                Some(Mark::Area(e.rect)),
                format!("element {id}, {} \"{}\" at {:?}", e.kind, e.name, e.rect),
            )
        }
        Target::Point { x, y } => {
            let (px, py) = to_screen(&window_rect, x, y);
            (
                Some(Mark::Spot { x: px, y: py }),
                format!("point ({px}, {py}) on screen"),
            )
        }
        Target::Nothing => (None, "nothing on screen".into()),
    };
    Ok(Found {
        answer,
        mark,
        place,
    })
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
}

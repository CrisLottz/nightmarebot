//! Letting go of an answer that cannot be stopped.
//!
//! A model's answer, or Whisper's, comes from a call that waits for as long as the other end
//! takes, up to minutes. When the user drops the request (Esc, or the name or the hotkey for a
//! new one) nothing is left waiting: the call goes on alone and what it brings is thrown away.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, bail};

/// How often the wait looks at whether the request was dropped.
const CHECK: Duration = Duration::from_millis(30);

/// Runs `work` on a thread of its own and waits for its result, or until `cancel` is set: then it
/// is an error at once, and a late result is dropped. Who asked tells the two apart by the flag.
pub fn unless_cancelled<T: Send + 'static>(
    cancel: &AtomicBool,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (done, result) = mpsc::channel();
    std::thread::Builder::new()
        .name("answer".into())
        .spawn(move || {
            let _ = done.send(work());
        })
        .context("starting a thread for the answer")?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("the request was cancelled");
        }
        match result.recv_timeout(CHECK) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("the answer broke off"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;

    #[test]
    fn an_answer_in_time_is_the_answer() {
        let cancel = AtomicBool::new(false);
        assert_eq!(unless_cancelled(&cancel, || Ok(84)).unwrap(), 84);
        let failed = unless_cancelled::<()>(&cancel, || bail!("no model")).unwrap_err();
        assert_eq!(failed.to_string(), "no model");
    }

    #[test]
    fn a_dropped_request_does_not_wait_for_its_answer() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (answer, slow) = mpsc::channel::<()>();
        let user = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            user.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        // An answer that would only come once this test is over.
        let result = unless_cancelled(&cancel, move || {
            let _ = slow.recv_timeout(Duration::from_secs(60));
            Ok("late")
        });
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
        drop(answer);
    }

    #[test]
    fn an_answer_that_breaks_off_is_an_error() {
        let cancel = AtomicBool::new(false);
        assert!(
            unless_cancelled::<()>(&cancel, || std::panic::resume_unwind(Box::new(()))).is_err()
        );
    }
}

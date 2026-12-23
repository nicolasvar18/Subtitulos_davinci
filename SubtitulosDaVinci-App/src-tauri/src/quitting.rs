//! Quitting waits for the interface, which writes an edit to disk a moment
//! after it is made.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tauri::{command, AppHandle, Emitter, Manager, Runtime, State};
use tokio::sync::oneshot;

/// The menu item and the event are named the same in `menu-bar.ts` and
/// `closing.ts`.
pub const MENU_ITEM: &str = "quit";
const EVENT: &str = "app-closing";

/// A page that hangs must not keep the app open.
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Default)]
enum Stage {
    #[default]
    Open,
    /// The interface has been asked. It answers whether everything is saved.
    Asking(Option<oneshot::Sender<bool>>),
    /// The last edits could not be saved, and the app says so on screen.
    Unsaved,
    Leaving,
}

#[derive(Default)]
pub struct Quitting(Mutex<Stage>);

/// What to do when somebody wants to quit.
enum Wish {
    Leave,
    /// It is being dealt with.
    Wait,
    Ask { answer: oneshot::Receiver<bool>, was_told: bool },
}

impl Quitting {
    fn wish(&self) -> Wish {
        let mut stage = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let was_told = match *stage {
            Stage::Leaving => return Wish::Leave,
            Stage::Asking(_) => return Wish::Wait,
            Stage::Open => false,
            Stage::Unsaved => true,
        };
        let (sender, answer) = oneshot::channel();
        *stage = Stage::Asking(Some(sender));
        Wish::Ask { answer, was_told }
    }

    fn answer(&self, saved: bool) {
        let mut stage = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Stage::Asking(sender) = &mut *stage {
            if let Some(sender) = sender.take() {
                let _ = sender.send(saved);
            }
        }
    }

    /// Whether the app leaves now. Someone who was told that the last edits are
    /// not saved, and quits again, means it.
    fn decide(&self, saved: bool, was_told: bool) -> bool {
        let leaves = saved || was_told;
        let mut stage = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *stage = if leaves { Stage::Leaving } else { Stage::Unsaved };
        leaves
    }
}

/// Somebody wants to quit. True when the app can go at once; otherwise it goes
/// by itself as soon as the last edits are saved.
pub fn may_leave<R: Runtime>(app: &AppHandle<R>) -> bool {
    let (answer, was_told) = match app.state::<Quitting>().wish() {
        Wish::Leave => return true,
        Wish::Wait => return false,
        Wish::Ask { answer, was_told } => (answer, was_told),
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let saved = match app.emit(EVENT, ()) {
            Ok(()) => tokio::time::timeout(PATIENCE, answer).await.ok().and_then(Result::ok).unwrap_or_else(|| {
                tracing::warn!("the interface did not answer; quitting without it");
                true
            }),
            Err(e) => {
                tracing::warn!("the interface could not be told that the app closes: {e}");
                true
            }
        };
        if app.state::<Quitting>().decide(saved, was_told) {
            leave(&app);
        }
    });
    false
}

fn leave<R: Runtime>(app: &AppHandle<R>) {
    // Stop what is running, for example a transcription.
    if let Ok(mut should_cancel) = crate::transcription_api::SHOULD_CANCEL.lock() {
        *should_cancel = true;
    }
    // The script stays in Resolve, so the app connects again when it is opened
    // the next time.
    app.exit(0);
    #[cfg(target_os = "windows")]
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(1200));
        std::process::exit(0);
    });
}

/// The interface's answer to `app-closing`.
#[command]
pub fn ready_to_close(quitting: State<'_, Quitting>, saved: bool) {
    quitting.answer(saved);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(quitting: &Quitting) -> (oneshot::Receiver<bool>, bool) {
        match quitting.wish() {
            Wish::Ask { answer, was_told } => (answer, was_told),
            _ => panic!("the interface should be asked"),
        }
    }

    #[test]
    fn it_leaves_once_the_edits_are_saved() {
        let quitting = Quitting::default();
        let (mut answer, was_told) = ask(&quitting);
        assert!(matches!(quitting.wish(), Wish::Wait), "one question is enough");
        quitting.answer(true);
        quitting.answer(false); // only the first one counts
        assert_eq!(answer.try_recv(), Ok(true));
        assert!(quitting.decide(true, was_told));
        assert!(matches!(quitting.wish(), Wish::Leave));
    }

    #[test]
    fn it_stays_once_when_the_edits_cannot_be_saved() {
        let quitting = Quitting::default();
        let (_, was_told) = ask(&quitting);
        assert!(!quitting.decide(false, was_told));
        let (_, was_told) = ask(&quitting);
        assert!(quitting.decide(false, was_told));
        assert!(matches!(quitting.wish(), Wish::Leave));
    }

    #[test]
    fn an_answer_nobody_asked_for_changes_nothing() {
        let quitting = Quitting::default();
        quitting.answer(false);
        assert!(matches!(quitting.wish(), Wish::Ask { was_told: false, .. }));
    }
}

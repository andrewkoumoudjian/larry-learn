//! When a reader needs a frame, and the two ways one is asked for from outside it: a worker that
//! finished (a page's pixels, an opened document) and a timer of the reader's own.
//!
//! The window draws the reader (`gpu`), so "needs a frame" is what the window's compositor answers
//! when it decides whether to go idle.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rune::Waker;
use rune::time::Instant;

/// Where a reader is between frames, as the window's compositor sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pace {
    /// Not on screen: nothing it does can ask for a frame.
    #[default]
    Away,
    /// On screen and still: it draws again when something reaches it.
    Still,
    /// Its last frame left something moving.
    Moving,
}

/// What rings for one reader, from any thread.
pub(crate) struct Bell {
    window: Waker,
    /// Something reached the reader since its last frame.
    asked: AtomicBool,
    /// The thread that sleeps until the reader's next timer, once it has had one.
    alarm: Mutex<Option<Sender<Instant>>>,
}

/// Every window's reader. Darkline keeps some of its wakers for the whole process, so what one of
/// them says reaches all.
static BELLS: Mutex<Vec<Weak<Bell>>> = Mutex::new(Vec::new());

impl Bell {
    pub fn new(window: Waker) -> Arc<Self> {
        let bell = Arc::new(Self { window, asked: AtomicBool::new(false), alarm: Mutex::new(None) });
        if let Ok(mut bells) = BELLS.lock() {
            bells.retain(|bell| bell.strong_count() > 0);
            bells.push(Arc::downgrade(&bell));
        }
        bell
    }

    /// The reader needs a frame: the window is drawing one, or is about to be woken for it.
    pub fn ask(&self) {
        self.asked.store(true, Ordering::Release);
    }

    pub fn asked(&self) -> bool {
        self.asked.load(Ordering::Acquire)
    }

    /// The frame about to run answers what was asked so far.
    pub fn answered(&self) {
        self.asked.store(false, Ordering::Release);
    }

    /// Wakes the window, for its poll.
    pub fn wake(&self) {
        (self.window)();
    }

    fn ring(&self) {
        self.ask();
        self.wake();
    }

    /// Rings `after` this long, in place of the time set before.
    pub fn ring_after(self: &Arc<Self>, after: Duration) {
        let at = rune::time::now() + after;
        let Ok(mut alarm) = self.alarm.lock() else { return };
        if alarm.as_ref().is_some_and(|sender| sender.send(at).is_ok()) {
            return;
        }
        let (sender, times) = channel::<Instant>();
        let bell = Arc::downgrade(self);
        let sleeper = move || {
            let mut next: Option<Instant> = None;
            loop {
                let heard = match next {
                    Some(at) => times.recv_timeout(at.saturating_duration_since(rune::time::now())),
                    None => times.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match heard {
                    Ok(at) => next = Some(at),
                    Err(RecvTimeoutError::Timeout) => {
                        next = None;
                        let Some(bell) = bell.upgrade() else { return };
                        bell.ring();
                    }
                    // The reader is gone.
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        };
        if std::thread::Builder::new().name("reader-alarm".into()).spawn(sleeper).is_ok() {
            sender.send(at).ok();
            *alarm = Some(sender);
        }
    }
}

/// Rings for every reader.
pub(crate) fn ring_all() {
    let bells: Vec<Arc<Bell>> = BELLS.lock().map(|bells| bells.iter().filter_map(Weak::upgrade).collect()).unwrap_or_default();
    for bell in bells {
        bell.ring();
    }
}

/// The waker Darkline's own threads get.
pub(crate) fn waker() -> Waker {
    Arc::new(ring_all)
}

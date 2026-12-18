//! Teleporting: a place in a book asked for, and the book that has to be on screen first.
//!
//! A document opens on a worker, so a jump asked for with the book still closed waits here until
//! its pages are laid out. One enum, one [`Jump::step`]; landing is the caller's to do.

use std::path::{Path, PathBuf};

/// The passage to select on a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Passage {
    /// None: the page is the place.
    #[default]
    Whole,
    /// Boxes in fractions of the page: `[x0, y0, x1, y1]` from the top left.
    Fractions(Vec<[f32; 4]>),
    /// Boxes in PDF points, the same way round.
    Points(Vec<[f32; 4]>),
    /// The words themselves, to be found on the page.
    Words(String),
}

/// A place in a document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    /// The 1-based page; `None` leaves the reader where they were in the book.
    pub page: Option<u32>,
    pub passage: Passage,
}

/// How far the book on screen has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Book {
    /// Still opening, or not laid out for a viewport yet.
    Opening,
    /// Its pages are laid out: a jump can land.
    LaidOut,
    /// It would not open.
    Failed,
}

#[derive(Debug, Default)]
pub(crate) enum Jump {
    /// Nowhere to go.
    #[default]
    Idle,
    /// Going to `place` as soon as `path` is laid out.
    Waiting { path: PathBuf, place: Place },
}

pub(crate) enum Event {
    /// Go to `place` in the document at `path`. A newer jump replaces one still waiting.
    Asked { path: PathBuf, place: Place },
    /// The document at the path the jump waits for, as it is now.
    Looked(Book),
}

impl Jump {
    /// The document the jump waits for.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Jump::Idle => None,
            Jump::Waiting { path, .. } => Some(path),
        }
    }

    /// The place to land on now, when there is one.
    pub fn step(&mut self, event: Event) -> Option<Place> {
        match event {
            Event::Asked { path, place } => {
                *self = Jump::Waiting { path, place };
                None
            }
            Event::Looked(Book::Opening) => None,
            Event::Looked(Book::LaidOut) => match std::mem::take(self) {
                Jump::Waiting { place, .. } => Some(place),
                Jump::Idle => None,
            },
            Event::Looked(Book::Failed) => {
                *self = Jump::Idle;
                None
            }
        }
    }
}

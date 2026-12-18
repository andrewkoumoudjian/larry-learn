//! What Larry Learn adds around an open source (`docs/larry/LIBRARY_FORMAT.md` §13,
//! `larry_library::SourceTarget`): the bar over a passage the learner selected, the note field, the
//! list of what is marked in the book, and where in a book a citation points.
//!
//! The pages themselves are Darkline's: its whole PDF reader runs in the side panel
//! (`crates/larry-reader`), and the app hosts it (`apps/desktop/src/surfaces/larry/viewer.rs`). A
//! Markdown, text, HTML or EPUB source opens in the files viewer at its heading.
//!
//! * [`annotate`] is the selection, the note and the list, with an explicit machine
//!   ([`annotate::SelectionState`]) behind them.
//! * [`outline`] finds the page a citation's `#section` names in the book's own outline.
//!
//! Built on `opencode-ui` and rune, in light and dark; no cross-feature dependency.

#![forbid(unsafe_code)]

pub mod annotate;
pub mod outline;

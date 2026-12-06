//! Larry Learn's **source viewer**: the subject's textbook page beside the session, so a citation
//! is one press from the paragraph it came from (`docs/larry/LIBRARY_FORMAT.md` §13,
//! `larry_library::SourceTarget`).
//!
//! It is a panel provider of its own, one tab per open source, and it is built the way the file
//! viewer is (`docs/larry/DESIGN.md` §1): the toolbar is `features/files`'s toolbar row, the page
//! column is the app's own scroller, and the outline is a column of tree rows
//! (`opencode_ui::panel_chrome::tree_row`). One accent, one ink.
//!
//! # Shape
//!
//! * [`state::ViewerState`] is the viewer's explicit state machine: `Closed`, `Loading`, `Ready`,
//!   `Failed`, one `step(&mut ViewerState, ViewerEvent) -> Effects`, and no flags. The completion
//!   of a load and of a page render arrive as events, because both run off the frame thread.
//! * [`host::SourcesHost`] is the object-safe boundary. The host owns the knowledge base (PDFium,
//!   the page bitmaps, the chunk rects) and the shell (the pane, the files viewer); the crate owns
//!   what is drawn and where the reader is in it. [`host::dispatch`] steps the machine and runs the
//!   effects, so a press is one call.
//! * [`host::Overlay`] and [`host::Selection`] are the seams other surfaces draw through: worker AN
//!   answers `overlays` with annotations on a page and `select` with what a selection becomes.
//!
//! # What it never does
//!
//! It does not read a PDF: `larry-kb`'s [`render`] module does, on a worker thread. It does not open
//! a Markdown, text, HTML or EPUB source either — those open in the files viewer at their heading,
//! through the host (`ViewerEvent::Open` of a [`host::SourceKind::Text`] ends in
//! `host::dispatch`'s `open_in_files`).
//!
//! Built on `opencode-ui` and rune, in light and dark; no cross-feature dependency.
//!
//! [`render`]: https://docs.rs/larry-kb

#![forbid(unsafe_code)]

pub mod annotate;
pub mod host;
pub mod state;
pub mod view;

pub use host::{
    OutlineRow, Overlay, OverlayKind, Selection, SourceDoc, SourceKind, SourcesHost, dispatch,
};
pub use state::{Effects, Outline, ViewerEvent, ViewerState, ZOOMS, step};
pub use view::panel;

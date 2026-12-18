//! Darkline's whole PDF reader, inside a Larry Learn panel.
//!
//! [Darkline](https://github.com/anomalyco/darkline) is an app built on Rune, as Larry is, so it
//! needs neither a window nor a web page of its own to run here: its state and its view run in a
//! second Rune runtime ([`Reader`]), which draws into a texture on the window's own GPU device
//! ([`ReaderGpu`]), shown in one element of Larry's ([`surface`]) that hands it the pointer and the
//! keys. Everything in it is Darkline's: the continuous scroll, the page sidebar, search, zoom,
//! markup, its tabs.
//!
//! What Larry adds is a way in and a way out. [`Reader::open`] takes the reader to a passage
//! in a book, opening it or turning to its tab; [`Reader::picked`] is the passage the learner
//! selected, for a note or a question.
//!
//! # Frames
//!
//! The host's compositor steps the reader as it draws ([`ReaderGpu::prepare`]), so both run on one
//! clock. A still reader costs a textured quad: it is stepped and drawn again only when something
//! reaches it (`pace`). The host forwards its encoded frames ([`on_frame_encoded`]), and calls
//! [`Reader::news`] and [`Reader::deliver`] from its poll, for what it draws around the reader and
//! for what only a window can do: links, file dialogs, the clipboard.

#![forbid(unsafe_code)]

mod gpu;
mod jump;
mod keys;
mod pace;
mod pick;
mod reader;
mod surface;

pub use gpu::{ReaderGpu, is_mark};
pub use jump::{Passage, Place};
pub use pick::Picked;
pub use reader::{Access, Cell, Reader, on_encoded as on_frame_encoded};
pub use surface::surface;

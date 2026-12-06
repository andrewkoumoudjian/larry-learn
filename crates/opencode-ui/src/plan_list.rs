//! The agent plan's row and its marks: the 20 pt line, the 16 pt ring, the states it can be in.
//!
//! The todo list in `features/timeline-extras/src/todos.rs` draws the agent's plan over the
//! composer; the lesson panel's plan tab draws Larry's plan beside the timeline. Both are the same
//! thing to a reader, so the mark and the row's rhythm live here and both call them
//! (`todo-pill.tsx` and `todos.ts` are where the timeline's rendering comes from).

use rune::{Color, El, Icon, TextStyle, Transition, el, icon};
use rune_theme_opencode::icons as ic;

use crate::palette::Pal;

/// A plan step's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Not started: a hollow ring in the faint ink.
    Todo,
    /// The step in hand: the half-filled ring, in the accent (the one thing to do now).
    Current,
    /// Finished: a checked ring in the muted ink, its words weak.
    Done,
}

/// A row's line: the todo list's `ROW` (13 on 20), so a mark of any state sits on the same
/// baseline in both lists.
pub const LINE_H: f32 = 20.0;

/// A plan row's text: the todo list's own `ROW` (`todos.rs`), spread from `widgets::BODY`.
pub const LABEL: TextStyle = crate::widgets::BODY;

/// A step to come.
pub static PENDING: Icon = Icon {
    name: "plan-pending",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6.5" stroke="currentColor"/>"#,
};

/// The step in hand: the ring, its left half filled (the todo list's `in_progress`).
pub static CURRENT: Icon = Icon {
    name: "plan-current",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6.5" stroke="currentColor"/><path d="M8 4a4 4 0 0 0 0 8V4Z" fill="currentColor"/>"#,
};

/// A step's mark, in its own ink: hollow to come, half-filled in the accent now, checked when
/// done.
pub fn mark(p: &Pal, step: Step) -> El {
    let (glyph, ink) = match step {
        Step::Todo => (&PENDING, p.icon_faint),
        Step::Current => (&CURRENT, p.accent),
        Step::Done => (&ic::CIRCLE_CHECK, p.icon_muted),
    };
    el().key("mark")
        .h(LINE_H)
        .center()
        .shrink_by(0.0)
        .transition(Transition::none())
        .child(icon(glyph, 16.0).color(ink).transition(Transition::none()))
}

/// A plan row: the mark in its line, then the words. `4` above and below the line (the todo
/// list's `py-1`), so one line is 28 pt and a second line makes it 44.
pub fn row(key: impl Into<String>, mark: El, words: El) -> El {
    rune::row()
        .key(key)
        .w_full()
        .px(6.0)
        .py(4.0)
        .gap(8.0)
        .items_start()
        .child(mark)
        .child(words)
}

/// A step's words in its state's ink: strong in hand, base to come, weak once done.
pub fn ink(p: &Pal, step: Step) -> Color {
    match step {
        Step::Todo => p.muted,
        Step::Current => p.text,
        Step::Done => p.faint,
    }
}

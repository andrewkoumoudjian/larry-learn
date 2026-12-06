//! Larry's seven modes as the composer's agents.
//!
//! The mode picker offers Larry's own modes and nothing else: a provider's `build`/`plan`/`write`
//! is the agent's own business, is never shown to the learner, and never goes out as a pick
//! (`docs/larry/BACKEND_SEAM.md` §7, `docs/larry/PLAN.md` §1). The rows come from
//! `larry_pedagogy::Mode` — ids, labels and the one line under each — so they are the same seven
//! the preamble is composed from, and a session with no pick of its own runs as Learn.
//!
//! The ids are the picker's keys and the agent a prompt names: `servers::acp::framed` reads the
//! mode back out of it and puts its preamble in front of a new session's first prompt.

#[cfg(feature = "larry")]
use larry_pedagogy::Mode;

use crate::pickers::Agents;

/// Larry's modes as the agent picker's rows, Learn first; `None` in a build without them, which
/// takes the world's own `/api/agent` list.
#[cfg(feature = "larry")]
pub(super) fn agents() -> Option<Agents> {
    let rows = Mode::ALL
        .iter()
        .map(|mode| {
            let mut item = crate::pickers::Item::new(mode.id(), mode.label());
            item.note = mode.description().to_owned();
            item
        })
        .collect();
    Some(Agents { rows, default: Mode::Learn.id().to_owned() })
}

#[cfg(not(feature = "larry"))]
pub(super) fn agents() -> Option<Agents> {
    None
}

/// What a mode's own label is for `id`, where `id` is one of Larry's modes: "Learn", "Design
/// curriculum", never the id's own "Design_curriculum". A provider's agent (`build`, a fixture's)
/// names no mode, so its label stays the world's.
#[cfg(feature = "larry")]
pub(super) fn label(id: &str) -> Option<&'static str> {
    Mode::from_id(id).map(Mode::label)
}

#[cfg(not(feature = "larry"))]
pub(super) fn label(_id: &str) -> Option<&'static str> {
    None
}

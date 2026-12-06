//! Larry's three surfaces, and the one kernel feature that registers them
//! (`docs/larry/PRUNE.md` §4 "The new Larry surfaces and where each registers").
//!
//! | Surface | Crate | Here |
//! |---|---|---|
//! | Library home and a subject's dashboard | `features/larry-library` | [`library`] |
//! | The lesson panel (skill map, plan, due reviews) | `features/larry-lesson` | [`lesson`] |
//! | The question dock, and the command bar on it | `features/larry-ask` | [`ask`] |
//!
//! The crates are views with an object-safe host trait, not kernel features: each module here
//! implements its crate's host on [`App`] and keeps the crate's state in an
//! `opencode_kernel::Slot`, so `struct App` gains no field and every read of it is tracked.
//! [`LarryFeature`] registers those slots, the one poll that drives all three machines, and the
//! window setup that opens the library — through `Feature::register`, as `AGENTS.md` requires.
//!
//! The registration is gated at its call site (`kernel::build`) with `if cfg!(feature = "larry")`,
//! never with `#[cfg]`, so a build with the switch off still compiles every type and the call's
//! text, exactly as the prune does in reverse (`PRUNE.md` §0.3). What a build without it draws is
//! the opencode path, untouched.

pub mod ask;
pub mod lesson;
pub mod library;
pub mod materials;
pub mod annotate;
pub mod sources;
pub mod viewer;

pub(crate) use sources::open_source;

use opencode_kernel::{Feature, KernelBuilder};

use crate::App;

/// The ACP seam (`workspace/servers/acp`), as these surfaces read it. A browser build, and a
/// build with the switch off, run no agent: the library never opens, so Home keeps the opencode
/// page, and nothing is ever waiting on `learn_ask`.
#[cfg(all(feature = "larry", not(target_arch = "wasm32")))]
mod seam {
    pub use crate::servers::acp::{library_root, listed, mcp, own};
}

#[cfg(any(not(feature = "larry"), target_arch = "wasm32"))]
mod seam {
    use std::path::PathBuf;

    pub fn library_root() -> Option<PathBuf> {
        None
    }

    /// The question registry: a native build with the switch off runs no agent, so nothing is ever
    /// pending. A browser build does not compile the server at all (`ask::pending` is the empty
    /// half there), so this is not even named.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn mcp() -> Option<std::sync::Arc<larry_mcp::LarryMcp>> {
        None
    }

    pub fn own() -> Option<opencode_kit::client::Server> {
        None
    }

    pub fn listed() -> Vec<(opencode_kit::servers::ServerKey, opencode_servers::ServerConn, String, opencode_kit::client::Server)> {
        Vec::new()
    }
}

/// The subject a shot or a demo runs against: `--larry-subject <slug>`, the lever that puts the
/// dashboard and the lesson panel on screen without a press. Nothing in a normal run sets it.
pub(crate) fn shown_subject() -> Option<String> {
    crate::arg("--larry-subject").filter(|slug| !slug.is_empty())
}

/// Whether the dock's sample question is asked: `--larry-dock`, the lever that draws the dock's
/// face with no agent behind it.
pub(crate) fn docks_anyway() -> bool {
    crate::flag("--larry-dock")
}

/// Larry's surfaces: their slots, their poll and the library's first read.
pub struct LarryFeature;

impl Feature<App> for LarryFeature {
    fn id(&self) -> &'static str {
        "feature.larry"
    }

    fn register(&self, builder: &mut KernelBuilder<App>) {
        // Never `#[cfg]`: the slots are registered by the feature, and every read of them is a
        // call site this crate owns, so a build with `larry` off never reaches them either.
        builder.register_slot(&library::SURFACE);
        builder.register_slot(&lesson::SURFACE);
        builder.register_slot(&materials::SURFACE);
        builder.register_slot(&ask::SURFACE);
        builder.register_slot(&viewer::SURFACE);
        builder.register_slot(&annotate::SURFACE);
        builder.add_setup("larry.library", |s: &mut App, _waker| library::setup(s));
        builder.add_setup("larry.viewer", |_s: &mut App, waker| viewer::setup(waker));
        builder
            .schedule(crate::tick::stage::REACT_PANELS, "larry.poll", |s: &mut App, _now, tx| {
                library::poll(s);
                lesson::poll(s, tx);
                sources::drain(s, tx);
                viewer::poll(s);
                annotate::poll(s);
                ask::poll(s, tx)
            })
            .after("panels.poll");
    }
}

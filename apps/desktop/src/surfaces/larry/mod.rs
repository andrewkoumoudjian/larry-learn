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
pub mod indexing;
pub mod lesson;
pub mod library;
pub mod materials;
pub mod annotate;
pub mod sources;
#[cfg(not(target_arch = "wasm32"))]
pub mod viewer;
#[cfg(target_arch = "wasm32")]
#[path = "viewer_web.rs"]
pub mod viewer;

pub(crate) use sources::open_source;

use opencode_kernel::{Feature, KernelBuilder};

use crate::App;

/// The ACP seam (`workspace/servers/acp`), as these surfaces read it. A browser build, and a
/// build with the switch off, run no agent: the library never opens, so Home keeps the opencode
/// page, and nothing is ever waiting on `learn_ask`.
#[cfg(all(feature = "larry", not(target_arch = "wasm32")))]
mod seam {
    pub use crate::servers::acp::{agent_of, agents, library_root, mcp, refresh, server_of, set_agent, set_materials, warm};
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

    /// One agent row; a build without the backend has none.
    pub struct Agent {
        pub id: String,
        pub name: String,
        pub installed: bool,
        pub install: String,
    }

    pub fn agents() -> Vec<Agent> {
        Vec::new()
    }

    pub fn agent_of(_slug: &str) -> Option<Agent> {
        None
    }

    pub fn set_materials(_dir: &std::path::Path, _folder: &std::path::Path) -> Result<(), String> {
        Ok(())
    }

    pub fn set_agent(_dir: &std::path::Path, _agent: &str) -> Result<(), String> {
        Err("this build runs no agent".to_owned())
    }

    pub fn refresh() {}

    pub fn warm(_slug: &str) {}

    pub fn server_of(_slug: &str) -> Option<opencode_kit::servers::ServerKey> {
        None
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
        builder.register_slot(&indexing::SURFACE);
        builder.register_slot(&ask::SURFACE);
        builder.register_slot(&viewer::SURFACE);
        builder.register_slot(&annotate::SURFACE);
        builder.add_setup("larry.library", |s: &mut App, _waker| {
            #[cfg(all(feature = "larry", not(target_arch = "wasm32")))]
            larry_acp::shell_path::warm_user_path();
            library::setup(s);
        });
        builder.add_setup("larry.viewer", |s: &mut App, waker| viewer::setup(s, waker));
        builder.register_escape_layer(opencode_kernel::EscapeLayer::<App>::new(
            "escape.larry_dialog",
            crate::overlays::escape_band::PAGE_POPOVER,
            library::dialog_open,
            |s, _, _| library::close_dialog(s),
        ));
        builder.register_escape_layer(opencode_kernel::EscapeLayer::<App>::new(
            "escape.larry_annotate",
            crate::overlays::escape_band::CHROME,
            annotate::bar_open,
            |s, _, _| annotate::dismiss(s),
        ));
        builder
            .schedule(crate::tick::stage::REACT_PANELS, "larry.poll", |s: &mut App, _now, tx| {
                library::poll(s);
                library::poll_imports(s, tx);
                lesson::poll(s, tx);
                sources::drain(s, tx);
                let read = viewer::poll(s, tx);
                annotate::poll(s);
                ask::poll(s, tx) || read
            })
            .after("panels.poll");
    }
}

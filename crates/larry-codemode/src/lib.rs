//! larry-codemode — code mode for Larry's MCP server.
//!
//! Instead of a dozen `learn_*` tools the agent gets a typed TypeScript API (`larry.d.ts`) and one
//! tool that runs a script against it in a sandbox, returning only what the script returns. See
//! `docs/larry/research/CODEMODE.md` §6 and §11.
//!
//! ```no_run
//! use std::path::Path;
//!
//! let code = larry_codemode::CodeMode::new();
//! let report = code.run(
//!     Path::new("/home/drewclaw/larry-learn/target/subjects/rust"),
//!     "const map = larry.skillmap.get(); return map.subskills.filter((s) => s.level < map.targetLevel);",
//!     larry_codemode::Budget::default(),
//! );
//! println!("{}", report.to_json());
//! ```
//!
//! Everything here is headless: [`psychoscript`] evaluates the script with no window, no GPU and no
//! Rune UI, and the only capabilities it has are the bindings in [`binding::Registry`], each of which
//! calls [`larry_library`]. There is exactly one gate — the library's — and no binding here accepts a
//! verdict: a script reads what the tutor recorded, and writes artifacts the host can validate alone.
//!
//! The split (CODEMODE.md §11.2) is what stays a direct tool because the learner sees it: `learn_ask`,
//! `learn_grade`, `learn_explain`, `learn_phase`, `learn_skillmap_update`, `learn_objective_create`,
//! `learn_skillmap_init`, `learn_conclude`, `learn_lesson_save`, `learn_state_export` and
//! `learn_state_import`.

#![forbid(unsafe_code)]

pub mod api;
pub mod binding;
pub mod decls;
pub mod host;
pub mod kb;
pub mod refusal;
pub mod runtime;
pub mod strip;
pub mod types;

pub use binding::{Binding, Endpoint, Field, Interface, Registry, Ty};
pub use host::LarryHost;
pub use kb::{KbAnchor, KbHit, KbProvider, NoKb, NO_KB_NOTE};
pub use refusal::Refused;
pub use runtime::{API_GLOBAL, Budget, CodeMode, RunError, RunReport, TOOL_NAME};
pub use strip::StripError;

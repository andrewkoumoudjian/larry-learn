//! larry-codemode — code mode for Larry's MCP server.
//!
//! Instead of ~15 `learn_*` tools, the agent gets a typed TypeScript API (`larry.d.ts`) and one
//! tool that runs a script against it in a sandbox, returning only what the script returns. See
//! `docs/larry/research/CODEMODE.md` for the findings this spike supports.
//!
//! ```no_run
//! let code = larry_codemode::CodeMode::new();
//! let report = code.run("const hits = larry.kb.search(\"move semantics\"); return hits.slice(0, 2);");
//! println!("{}", report.to_json());
//! ```
//!
//! Everything here is headless: [`psychoscript`] evaluates the script with no window, no GPU and
//! no Rune UI (the VM's `with_ui(false)` equivalent), and the only capabilities it has are the
//! host functions in [`binding::Registry`].

#![forbid(unsafe_code)]

pub mod binding;
pub mod host;
pub mod runtime;
pub mod strip;

pub use binding::{Binding, Field, Interface, Registry, Ty};
pub use host::LarryHost;
pub use runtime::{API_GLOBAL, Budget, CodeMode, RunError, RunReport, TOOL_NAME};
pub use strip::StripError;

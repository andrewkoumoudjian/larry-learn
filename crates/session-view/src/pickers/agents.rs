//! The agent picker's rows and the agent a session runs with, for a build that names its agents
//! itself (`PickerHost::picker_agents`) rather than taking the world's `/api/agent` list.
//!
//! An OpenCode server names its agents; an ACP agent often names none. Where a build does name
//! them — Larry's seven pedagogical modes — those are the only rows and the only agent a session
//! without a pick runs as, whatever the catalog last said (`docs/larry/BACKEND_SEAM.md` §3.3, §7).

use super::{Item, PickerHost};

/// `Kind::Agent`'s rows: the build's own, else the catalog's.
pub(super) fn items<S: PickerHost>(s: &S) -> Vec<Item> {
    s.picker_agents().map_or_else(|| s.pickers().catalog.agent_items(), |agents| agents.rows)
}

/// The agent a session without a pick of its own runs with: `running` when the server named one,
/// else the build's default — Learn, where the build names its agents.
pub(super) fn durable<S: PickerHost>(s: &S, running: Option<&str>) -> String {
    match s.picker_agents() {
        Some(agents) => running.filter(|agent| !agent.is_empty()).map_or(agents.default, str::to_owned),
        None => s.pickers().effective_agent(running.unwrap_or(""), s.picker_show_agent()).to_owned(),
    }
}

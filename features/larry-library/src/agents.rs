//! The tutor agent picker: the agents this machine has, as the objectives' selected rows, the
//! current one on `pressed`. Shared by the new-subject dialog and the dashboard.
//!
//! An agent that is not installed is not offered as a row (pressing it could only fail); when no
//! agent is installed, one line says what to install.

use opencode_ui::focus::FocusExt;
use opencode_ui::palette::Pal;
use opencode_ui::style::{INSTANT, UI};
use rune::{Color, El, Tx, col, row, text};

use crate::host::{AgentRow, LibraryHost};
use crate::machine::Event;
use crate::tokens::{ROW_RADIUS, UI_MED, UI_SMALL};

/// The installed agents as one row of choices, `current` selected, a press posting `pick(id)`.
pub(crate) fn picker<H: LibraryHost + 'static>(
    key: &str,
    p: &Pal,
    agents: &[AgentRow],
    current: Option<&str>,
    pick: fn(String) -> Event,
) -> El {
    let installed: Vec<&AgentRow> = agents.iter().filter(|agent| agent.installed).collect();
    let mut strip = row().key(key.to_owned()).w_full().flex_wrap().gap(2.0).center_y().role("radiogroup").label_static("Tutor agent");
    if installed.is_empty() {
        let hint = agents
            .iter()
            .filter(|agent| matches!(agent.id.as_str(), "claude" | "codex" | "opencode"))
            .map(|agent| format!("{} (`{}`)", agent.name, agent.install))
            .collect::<Vec<_>>()
            .join(", ");
        let message = if hint.is_empty() {
            "No tutor agent found on this computer. Install Claude Code, Codex, OpenCode, or Gemini CLI, then reopen Larry.".to_owned()
        } else {
            format!("No tutor agent found on this computer. Install one, then reopen Larry: {hint}.")
        };
        return col().key(key.to_owned()).w_full().child(
            text(message)
                .font(UI_SMALL)
                .color(p.danger)
                .wrap(),
        );
    }
    for agent in installed {
        let on = current == Some(agent.id.as_str());
        let id = agent.id.clone();
        strip = strip.child(
            row()
                .key(format!("{key}-{}", agent.id))
                .h(24.0)
                .px(8.0)
                .radius(ROW_RADIUS)
                .center_y()
                .fill(if on { p.pressed } else { Color::TRANSPARENT })
                .hover(if on { p.pressed } else { p.hover })
                .hover_motion(INSTANT, INSTANT)
                .focus_inset(p)
                .focusable(true)
                .role("radio")
                .checked(on)
                .label(agent.name.clone())
                .child(text(agent.name.clone()).font(if on { UI_MED } else { UI }).color(if on { p.text } else { p.muted }))
                .on_press_tx(move |s: &mut H, _: &mut Tx| s.post(pick(id.clone()))),
        );
    }
    strip
}

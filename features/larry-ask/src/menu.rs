//! The dock's `…` menu: the commands that do not earn a place in the footer tray.
//!
//! The tray holds the two things a learner does at the dock most — *Just tell me* and *Submit* — and
//! the rest hang off one `…`, as the file viewer's and the project row's do. Rune draws the menu;
//! the host opens it ([`AskHost::open_menu`](crate::AskHost::open_menu)) and hands the picked id
//! back through [`DockEvent::Command`](crate::DockEvent::Command), which [`command`] reads.

use opencode_ui::popup::{Align, Item, Menu};

use crate::keys;
use crate::machine::Command;

/// The commands the menu offers, in its order.
pub const COMMANDS: [Command; 4] = [Command::Harder, Command::Easier, Command::ShowProgress, Command::SaveState];

/// The id a command's row carries.
pub fn id(command: Command) -> &'static str {
    match command {
        Command::Harder => "harder",
        Command::Easier => "easier",
        Command::ShowProgress => "show-progress",
        Command::SaveState => "save-state",
    }
}

/// The command an opened menu's picked id names, if it names one.
pub fn command(picked: &str) -> Option<Command> {
    COMMANDS.into_iter().find(|command| id(*command) == picked)
}

/// The menu behind the `…`: *Harder*, *Easier*, *Show progress*, *Save state*, each with the keys
/// that do the same at its end, as rune's menus show them. It lists no line about the answer.
pub fn menu() -> Menu {
    Menu::new("More").min_width(180.0).align(Align::End).gap(6.0).items(COMMANDS.map(|command| Item::new(id(command), command.label()).keycaps(keys::command_caps(command))))
}

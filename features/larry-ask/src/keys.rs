//! The dock's keys, and the keycaps that name them.
//!
//! One handler, [`key`], for the whole dock, and [`field`] for a text field that has focus (Rune
//! skips an ancestor's `on_key` while a field is focused, so the field routes its own chords).
//!
//! | Key | Does |
//! | --- | --- |
//! | ⌘/Ctrl+↵ | Answer |
//! | Esc | Dismiss the question |
//! | 1–9 | Pick that option (choice only, and not while typing) |
//! | ⌘/Ctrl+. | *Just tell me* |
//! | ⌘/Ctrl+Z | Take that back, inside its 2 s |
//! | ⌥/Alt+↑ · ⌥/Alt+↓ | *Harder* · *Easier* |
//! | ⌘/Ctrl+⇧P | *Show progress* |
//! | ⌘/Ctrl+S | *Save state* |

use rune::{Key, KeyEvent, Tx};

use crate::machine::{Command, DockEvent, Picks, Select};
use crate::{AskHost, dispatch};

/// ⌘ on a Mac, Ctrl elsewhere: what the caps show and what the keys accept.
pub const MAC: bool = cfg!(target_os = "macos");

/// The primary modifier's keycap, as the command bar draws it.
pub fn primary() -> &'static str {
    if MAC { "⌘" } else { "Ctrl" }
}

/// Option/Alt's keycap.
pub fn alt() -> &'static str {
    if MAC { "⌥" } else { "Alt" }
}

/// The keycaps for a chord written as `["mod", "⇧", "P"]`, `["alt", "↑"]`: the command bar's
/// labels and the tooltips' hints read the same on every platform.
pub fn caps(keys: &[&str]) -> Vec<String> {
    keys.iter()
        .map(|k| match *k {
            "mod" => primary().to_owned(),
            "alt" => alt().to_owned(),
            other => other.to_owned(),
        })
        .collect()
}

/// A command bar button's keycaps.
pub fn command_caps(command: Command) -> Vec<String> {
    match command {
        Command::Harder => caps(&["alt", "↑"]),
        Command::Easier => caps(&["alt", "↓"]),
        Command::ShowProgress => caps(&["mod", "⇧", "P"]),
        Command::SaveState => caps(&["mod", "S"]),
    }
}

/// ⌘/Ctrl+↵: send the answer, or *Just tell me*'s reveal.
pub fn answer(ev: &KeyEvent) -> bool {
    ev.key == Key::Enter && (ev.mods.cmd || ev.mods.ctrl) && !ev.mods.alt
}

/// A key while the dock has the keyboard. True when it was the dock's.
pub fn key<H: AskHost>(host: &mut H, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let m = ev.mods;
    if answer(ev) {
        dispatch(host, DockEvent::Submit);
        return true;
    }
    if ev.key == Key::Escape {
        dispatch(host, DockEvent::Cancelled);
        return true;
    }
    if ev.is_command('z') {
        dispatch(host, DockEvent::UndoReveal);
        return true;
    }
    if ev.is_command('.') {
        dispatch(host, DockEvent::JustTellMe);
        return true;
    }
    if ev.is_command('p') && m.shift {
        dispatch(host, DockEvent::Command(Command::ShowProgress));
        return true;
    }
    if ev.is_command('s') && !m.shift {
        dispatch(host, DockEvent::Command(Command::SaveState));
        return true;
    }
    if m.alt && !m.cmd && !m.ctrl {
        match ev.key {
            Key::Up => {
                dispatch(host, DockEvent::Command(Command::Harder));
                return true;
            }
            Key::Down => {
                dispatch(host, DockEvent::Command(Command::Easier));
                return true;
            }
            _ => {}
        }
    }
    // Digits pick options, but only with no modifier: ⌘1 and ⌥2 belong to the window's menus.
    if m.cmd || m.ctrl || m.alt {
        return false;
    }
    match digit(ev) {
        // The digit names a position on screen; the answer carries the option's id.
        Some(i) => match option(host, i) {
            Some((id, Select::Toggle(_))) => {
                dispatch(host, DockEvent::Select(Select::Toggle(id)));
                true
            }
            Some((id, _)) => {
                dispatch(host, DockEvent::Select(Select::One(id)));
                true
            }
            None => false,
        },
        None => false,
    }
}

/// The id of the `i`-th option on the dock now, and how it takes a pick.
fn option<H: AskHost>(host: &H, i: usize) -> Option<(String, Select)> {
    let dock = host.ask();
    let view = dock.state.view()?;
    let id = view.options.get(i)?.id.clone();
    let picking = if dock.picks() == Picks::Many { Select::Toggle(id.clone()) } else { Select::One(id.clone()) };
    Some((id, picking))
}

/// A key while a text field of the dock is focused: the chords that must reach past the field's
/// own editing. Everything else types.
pub fn field<H: AskHost>(host: &mut H, ev: &KeyEvent) -> bool {
    let m = ev.mods;
    if answer(ev) {
        dispatch(host, DockEvent::Submit);
        return true;
    }
    if ev.is_command('z') {
        dispatch(host, DockEvent::UndoReveal);
        return true;
    }
    if ev.is_command('.') {
        dispatch(host, DockEvent::JustTellMe);
        return true;
    }
    if ev.is_command('p') && m.shift {
        dispatch(host, DockEvent::Command(Command::ShowProgress));
        return true;
    }
    if ev.is_command('s') && !m.shift {
        dispatch(host, DockEvent::Command(Command::SaveState));
        return true;
    }
    if m.alt && !m.cmd && !m.ctrl {
        match ev.key {
            Key::Up => {
                dispatch(host, DockEvent::Command(Command::Harder));
                return true;
            }
            Key::Down => {
                dispatch(host, DockEvent::Command(Command::Easier));
                return true;
            }
            _ => {}
        }
    }
    // Plain Escape leaves the field, as the composer's does: the dock keeps its question.
    false
}

/// 1–9 as an option index.
pub fn digit(ev: &KeyEvent) -> Option<usize> {
    match &ev.key {
        Key::Text(t) if t.chars().count() == 1 => t.chars().next().and_then(|c| c.to_digit(10)).filter(|d| *d >= 1).map(|d| d as usize - 1),
        _ => None,
    }
}

//! Which keys stay with Larry while the reader has the keyboard: the window's own tabs and panes,
//! as a browser pane leaves them (`crates/browser-pane/src/keys.rs`). Everything else is the
//! reader's, whose keymap decides first.

use std::sync::LazyLock;

use rune::{Key, KeyEvent, Keybind};

/// Larry's tab keys: Alt+↑/↓ (with Shift, unread ones) and Ctrl+Tab.
static TAB_KEYS: LazyLock<Keybind> =
    LazyLock::new(|| Keybind::new("alt+up, alt+down, shift+alt+up, shift+alt+down, ctrl+tab, ctrl+shift+tab"));

/// Whether Larry's window takes `ev` rather than the reader.
pub(crate) fn is_larrys(ev: &KeyEvent) -> bool {
    TAB_KEYS.matches(ev)
        || matches!(&ev.key, Key::Command(c) if matches!(c.to_ascii_lowercase(), 'k' | 'l' | 't' | 'n' | 'w' | 'b' | ',' | '1'..='9'))
}

/// Whether `ev` is the paste the platform makes of a key.
pub(crate) fn is_paste(ev: &KeyEvent) -> bool {
    matches!(&ev.key, Key::Command(c) if c.eq_ignore_ascii_case(&'v'))
}

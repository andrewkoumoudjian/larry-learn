//! Shared tab-strip pointer gestures matching official OpenCode Desktop (`tab-nav.tsx:457-465`,
//! `tabs.tsx:107-115`):
//!
//! - **Closable tabs (`closable_tab`):** a middle click closes the tab on release over the tab
//!   or its close button (whose press walks up to the tab), without switching tabs, starting a
//!   drag, changing focus, or starting middle-click autoscroll on button-down.
//! - **Non-closable session tabs (`non_closable_tab`):** consumes middle-button down as a no-op
//!   so middle-clicking a pinned or Recent session row inside a scrollable sidebar never starts
//!   middle-click autoscroll (`tab-nav.tsx:457-461`).

use rune::{Color, El, Tx, row, text};

use crate::palette::Pal;
use crate::style::{INSTANT, UI};

/// Shared tab gesture helpers on [`El`], alongside [`crate::focus::FocusExt`].
pub trait TabExt {
    /// Closes the tab on a middle click (release over the tab or its close button) and suppresses
    /// middle-down autoscroll.
    fn closable_tab<S: 'static>(self, on_close: impl Fn(&mut S, &mut Tx) + 'static) -> Self;

    /// Consumes middle clicks as a no-op so non-closable session tabs inside scrollable sidebars
    /// never start middle-click autoscroll.
    fn non_closable_tab<S: 'static>(self) -> Self;
}

impl TabExt for El {
    fn closable_tab<S: 'static>(self, on_close: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.on_middle_press(on_close)
    }

    fn non_closable_tab<S: 'static>(self) -> Self {
        self.on_middle_press(|_: &mut S, tx: &mut Tx| tx.live_only())
    }
}

/// A strip tab's face, for a pane's two or three views (Desktop's `tabs-trigger` as the panels
/// draw it, `features/panels/src/view/strip.rs:471-480`): 28 tall, 10 pt of padding a side, 6 pt
/// corners, the picked tab on `layer-02` in the strong ink and the rest muted until hovered.
///
/// The gestures stay in [`TabExt`]; this is the look they sit on.
pub fn item<S: 'static>(
    p: &Pal,
    key: impl Into<String>,
    label: &str,
    picked: bool,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let ink = if picked { p.text } else { p.muted };
    row()
        .key(key)
        .role("tab")
        .label(label.to_owned())
        .focusable(true)
        .focus_selected(picked)
        .w_fit()
        .shrink_by(0.0)
        .h(28.0)
        .px(10.0)
        .center_y()
        .radius(6.0)
        .hover_group()
        .fill(if picked { p.layer2 } else { Color::TRANSPARENT })
        .hover(if picked { p.layer2 } else { p.hover })
        .hover_motion(INSTANT, INSTANT)
        .on_press_tx(press)
        .child(
            text(label.to_owned())
                .font(UI)
                .color(ink)
                .group_color(p.text)
                .truncate(),
        )
}

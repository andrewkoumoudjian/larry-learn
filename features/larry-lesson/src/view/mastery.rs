//! The mastery moment: every subskill at target, and the one thing left to do.
//!
//! It is an empty state, not a card (docs/larry/DESIGN.md §6): one centred sentence in the base
//! ink and the action the sentence asks for. No praise, no streak, no confetti (SOCRATIC.md §3.4).

use opencode_ui::palette::{Pal, kit};
use opencode_ui::style::UI;
use opencode_ui::widgets;
use rune::{Align, El, col, text};
use rune_kit::ButtonVariant;

use crate::host::{LessonHost, dispatch};
use crate::state::LessonEvent;

/// The completion state for a mastered map.
pub fn state<H: LessonHost + 'static>(host: &H, p: &Pal) -> El {
    let target = host
        .lesson()
        .data()
        .map_or(0, |data| data.view.target_level);
    col()
        .key("lesson-mastery")
        .w_full()
        .pt(20.0)
        .pb(22.0)
        .px(4.0)
        .gap(12.0)
        .items_center()
        .child(
            text(format!("Every subskill is at level {target}, so the final assessment is next: one question per subskill and one integrative problem."))
                .key("lesson-mastery-line")
                .font(UI)
                .color(p.muted)
                .align(Align::Center)
                .wrap()
                .max_w(300.0),
        )
        .child(
            widgets::button("Start final assessment", ButtonVariant::Submit)
                .on_press_tx(|s: &mut H, _: &mut rune::Tx| {
                    dispatch(s, LessonEvent::StartFinalAssessment);
                })
                .build(kit(p))
                .key("lesson-mastery-start"),
        )
}

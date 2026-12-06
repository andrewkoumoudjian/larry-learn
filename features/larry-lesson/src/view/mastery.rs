//! The mastery state: every subskill at target, and the one thing left.
//!
//! Marked with restraint (SOCRATIC.md §3.4): no confetti, no streak, no praise. A success dot, the
//! fact, what the final assessment asks for, and the action. Its only motion is a short fade in.

use opencode_ui::palette::Pal;
use opencode_ui::style::{UI_MED, UI_SMALL};
use rune::{Color, El, TextStyle, Transition, col, el, row, text};

use crate::host::{LessonHost, dispatch};
use crate::state::{LessonEvent, Ready};
use crate::view::TINY;

/// How long the card takes to arrive, in seconds.
const ENTER_SECS: f64 = 0.35;

/// The action's words: 12.5 on 15 at 530, Desktop's button label.
const LABEL: TextStyle = TextStyle::new(12.5, 530.0).lh(15.0).tracking(-0.03);

/// The completion card for a mastered map.
pub fn card<H: LessonHost + 'static>(host: &H, p: &Pal, ready: &Ready) -> El {
    let target = ready.data.view.target_level;
    let progress = ready.mastered_at.map_or(1.0, |at| {
        ((ready.now - at) / ENTER_SECS).clamp(0.0, 1.0) as f32
    });
    let _ = host;
    col()
        .key("lesson-mastery")
        .w_full()
        .mb(8.0)
        .padding(10.0)
        .gap(7.0)
        .radius(8.0)
        .fill(p.layer1)
        .box_shadow(Pal::ring_in(p.border))
        .opacity(progress)
        .offset(0.0, (1.0 - progress) * 4.0)
        .transition(Transition::none())
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(el().key("dot").size(6.0, 6.0).radius(3.0).fill(p.success))
                .child(
                    text(format!("Every subskill at level {target}"))
                        .key("lesson-mastery-title")
                        .font(UI_MED)
                        .color(p.text)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(
            text("The final assessment is one question per subskill and one integrative problem.")
                .key("lesson-mastery-body")
                .font(UI_SMALL)
                .color(p.muted)
                .wrap()
                .w_full(),
        )
        .child(action(p, "Start final assessment").on_press(|s: &mut H| {
            dispatch(s, LessonEvent::StartFinalAssessment);
        }))
        .child(
            text("No feedback until the end.")
                .key("lesson-mastery-note")
                .font(TINY)
                .color(p.faint),
        )
}

/// A quiet primary action: the contrast fill the composer's own submit uses.
pub fn action(p: &Pal, label: &str) -> El {
    text(label.to_owned())
        .key("action")
        .role("button")
        .label(label.to_owned())
        .font(LABEL)
        .color(p.bg_base)
        .h(26.0)
        .px(9.0)
        .center()
        .radius(5.0)
        .fill(p.contrast)
        .hover(p.contrast.brightness(1.08))
        .press(Color::mix(p.contrast, p.text, 0.12))
        .press_scale(0.98)
        .w_fit()
}

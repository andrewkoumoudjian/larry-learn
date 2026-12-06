# Larry design rules (binding)

Larry is opencode-rune with a tutor inside. Every Larry surface must look like it shipped in the official
OpenCode app on the same day. Aim for something pared back: calm, exact, nothing on screen that doesn't earn its place.
The inspiration comes from restraint, typography and one honest visual per screen. Decoration doesn't inspire.

## 1. Borrow, don't draw

- **Start from an existing rune surface and change as little as possible.** Every Larry screen has one:

  | Larry surface | Build it on | Not |
  |---|---|---|
  | Question dock (`features/larry-ask`) | `session-view/src/dock/question/{classic,composer,mod}.rs`: the same raised body, answer cards, number keys and footer tray. Larry's additions (confidence, think out loud) go inside that idiom | a parallel dock |
  | Lesson panel (`features/larry-lesson`) | `opencode_ui::panel_chrome` (`sidebar_header`, `tree_row` rhythm), `opencode_ui::tab` for tabs, and the review/file panels' chrome | a custom header, a big segmented control |
  | Plan | the agent todo list (`features/timeline-extras/src/todos.rs`) and its marks, rows and done styling | a box-and-arrow graph |
  | Library home | the new-session page (`apps/desktop/src/shell/view/draft.rs`), Home (`features/projects`) and the sidebar session rows | a dashboard of cards |
  | Dialogs | `widgets::sized_modal` + `DialogSize` | anything sized by hand |

- **If the piece you need isn't public**, make it `pub` in `session-view` / `opencode-ui` (add a parameter if you have to) and call it.
  Don't copy it.
- **No `TextStyle::new(..)` in `features/larry-*`.** Use `opencode_ui::style::{UI, UI_MED, UI_SMALL, H1, H2, H3, MD, CODE}`,
  `opencode_ui::widgets::{BODY, BODY_MED, LABEL}` and `keycap::{LABEL_MD, LABEL_SM}`. Two sizes do almost everything: 13 and 12.
- **No literal radii, alphas or colours.** Take them from the component you borrowed, or from `Pal` tokens
  (`text_strong`/`text_base`/`text_weak`, borders, surfaces). `grep -nE 'TextStyle::new|radius\([0-9]|alpha\(0\.' features/larry-*`
  should print nothing you can't justify in a one-line comment that cites the rune file it matches.

## 2. One ink, one accent

- **Monochrome by default.** Hierarchy comes from strong/base/weak text. Hue never carries it.
- **The accent marks the one thing to do now**: the current step, the focused subskill, the primary button. At most one
  accent element is visible per surface.
- **No semantic rainbow.** Mastered vs learning is not green vs blue. Due is not a yellow chip. A full meter already says mastered.
  `success`, `warning` and `danger` appear only where the learner must act or something failed.

## 3. One encoding per fact

- **Level:** a slim 5-segment meter in ink. Drop the "4/5" next to it; the meter's tooltip gives the doctrine word
  ("3 · can apply with help").
- **Due:** weak text, "Review in 2 days" or "Review due". No dot, no chip, no count glyph like `•1`.
- **Misconceptions:** inside the subskill's popover, never as a bare number in the row.
- **Progress:** one place per screen. Don't show a percentage and a bar and a target number together.

## 4. Quiet until hovered

- **Row actions** (Focus here, Ask me, Open evidence) use `style::hover_reveal` and stay invisible at rest.
- **Keyboard shortcuts** go in tooltips (`tooltip`, `keycap::chord` inside it). Don't draw keycaps beside every lever.
  Keep at most one visible hint: the submit chord next to the primary button, as rune's dock does.
- **Secondary levers** ("Harder", "Easier", "Show progress", "Save state") go in the footer tray as ghost buttons, or behind one `…`.
  "Just tell me" stays visible, because SOCRATIC says the learner may always ask.

## 5. Rhythm

- **Edges:** one left edge per panel. Nothing centred except empty states.
- **Spacing:** the 4/8 grid, row height 28 (`tree_row`), 16 between sections, panel padding from `panel_chrome`.
- **Typography:** UI_MED for the title; everything else UI / UI_SMALL in base or weak ink. ALL-CAPS labels are not used.
- **Truncation:** columns must leave the name room. When the pane is narrow, the meter shrinks before the name truncates.

## 6. Copy

- Sentence case, plain words, no internal vocabulary on screen: no "target 4", "phase", "learn mode" chips, or "now".
- "Explain it back" is a quiet weak label above the question. It isn't a badge.
- Empty states are one sentence and one action.
- No praise, streaks, confetti or exclamation marks (SOCRATIC §3.4).

## 7. Motion

- **Curves:** use rune's (`style::HOVER_FADE`, the dock's `face_transition`, the springs `session-view` already tunes).
- **Level change:** only the changed meter segment fills or empties with a short tween. Nothing else moves.

## 8. Proof

Every shot example renders Larry's surface **next to the rune surface it borrows from**, at the same size in both themes,
e.g. the question dock beside `dock/question/classic` and the plan beside the todo list. If the two don't look like siblings,
the work isn't done. Shots go to `target/larry-shots/`.

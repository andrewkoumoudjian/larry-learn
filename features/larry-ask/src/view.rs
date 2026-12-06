//! The dock's face: Larry's question, drawn by OpenCode's own question dock.
//!
//! Every surface here is Classic's (`session-view`'s `dock::question`): the raised body on `bg-base`
//! (`body`), the answer cards with their mark and number key (`option_row`), the "Type your own
//! answer" field and its box (`typed_input`, `field_frame`), the footer tray tucked up under the
//! body (`tray`), and Submit (`advance_button`). Larry's dock and OpenCode's are one component, so a
//! learner who has answered an OpenCode question already knows how to answer this one
//! (`docs/larry/DESIGN.md` §1).
//!
//! What Larry adds stays inside that idiom, and there are four things:
//!
//! - a **task label** above the question, in weak `UI_SMALL` and sentence case — no badge, no caps;
//! - **Think out loud**, a disclosure of the timeline's own kind (`arrow`, `nested_collapsible`)
//!   over the same field the free answer uses;
//! - **confidence**, one quiet row of five stops, the picked one wearing the dock's selected card;
//! - the tray's two ends: *Just tell me* at its start, and at its end the `…` that holds
//!   *Harder*, *Easier*, *Show progress* and *Save state*.
//!
//! **Nothing here may cue the answer** (`SOCRATIC.md` §1.4, §3.4). The dock draws the prompt, the
//! control its kind asks for, and those extras; it draws no subskill name, no "review" tag, no
//! difficulty or correctness mark, and never the tutor's reference answer or rubric — `learn_ask`
//! commits those before the question shows and the learner is handed only the projection. Even the
//! task label is a fact about the *task*, not about the answer, and only a move that cannot be done
//! without naming it has one (`QuestionView::label`). A hint buys recognition where the question
//! wanted derivation, and what isn't derived isn't owned (§1.1); the illusion of understanding is
//! the enemy this dock exists to break, so a cue would trade the lesson for a nicer-looking answer.

use opencode_ui::focus::FocusExt;
use opencode_ui::palette::Pal;
use opencode_ui::style::{NESTED_GAP, UI_SMALL, arrow, markdown_style, nested_collapsible, readable};
use opencode_ui::widgets::LABEL;
use rune::{El, KeyEvent, Transition, Tx, col, el, icon, row, text};
use rune_kit::Markdown;
use rune_theme_opencode::icons as ic;
use serde_json::Value;
use session_view::dock::question::{HEAD, QUESTION, advance_button, body, card, field_frame, option_row, tray, typed_input};
use session_view::dock::{BUTTON, Variant, button as dock_button};

use crate::keys;
use crate::machine::{AssessProgress, DockEvent, DockState, Draft, Edit, Field, Picks, Select, Undo};
use crate::{AskHost, AskKind, QuestionView, dispatch};

/// The dock's width: the composer lane's own column, so the dock and the composer it replaces have
/// the same edges (`opencode_ui::style::DOCK_W`, Desktop's `content + 2 × 12`).
pub const DOCK_W: f32 = opencode_ui::style::DOCK_W;
/// The body's own inset: `padding: 8px 12px 12px` (`question-prompt.css:44`).
const BODY_X: f32 = 24.0;

/// *Think out loud*.
const THINKING: &str = "Think out loud";
/// An answer's placeholder: the official dock's own words for the same field
/// (`ui.question.custom.answerPlaceholder`).
const ANSWER_PLACEHOLDER: &str = "Type your own answer";
/// What the learner is going on, asked the way the tutor asks it.
const THINKING_PLACEHOLDER: &str = "What you are going on, and what you are unsure of";
/// The confidence row's one line. It says nothing about the answer.
const SURE: &str = "How sure are you?";
/// The tray's primary.
const SUBMIT: &str = "Submit";
/// *Just tell me*'s aftermath, while the tutor takes it up.
const TOLD: &str = "Told. The tutor explains it, then asks again from a new angle.";
/// While the answer is with the blocked `learn_ask`.
const SENDING: &str = "Sending your answer";

/// The confidence stops, as `Answer::with_confidence` takes them.
const STOPS: [u8; 5] = [1, 2, 3, 4, 5];
/// One stop's width: `button-v2`'s 11 in from each side (`button.css:112-344`) around a digit.
const STOP_W: f32 = 30.0;
/// The timeline's disclosure row: 28 pt, as `nested_collapsible`'s `NESTED_GAP` is measured from.
const ROW_H: f32 = 28.0;

/// Where the dock is between a question and its answer.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Asking,
    Sending,
    Revealed { undo: Undo },
}

/// The dock, if one is up. `None` while idle or dismissed: the composer takes the lane back.
pub fn dock<H: AskHost>(host: &H) -> Option<El> {
    let p = host.palette();
    let ask = host.ask();
    // A sent answer carries everything the draft it came from did, so one shape draws every phase.
    let (view, draft, stage) = match &ask.state {
        DockState::Asking { view, draft } => (view.as_ref(), draft.clone(), Stage::Asking),
        DockState::Submitting { view, answer } => (view.as_ref(), Draft::of(answer), Stage::Sending),
        DockState::Revealed { view, answer, undo } => (view.as_ref(), Draft::of(answer), Stage::Revealed { undo: *undo }),
        DockState::Idle | DockState::Cancelled { .. } => return None,
    };
    let live = stage == Stage::Asking;
    let mut content = vec![heading::<H>(&p, view, ask.assess, live)];
    content.push(control::<H>(host, &p, view, &draft, live));
    content.extend(extras::<H>(host, &p, view, &draft, live));
    content.extend(note(&p, stage));
    let mut root = col().key("larry-dock").w_full().gap(0.0).on_key(|h: &mut H, ev: &KeyEvent, tx: &mut Tx| keys::key(h, ev, tx)).child(body(&p, Transition::none(), content));
    root = root.children(footer::<H>(host, &p, view, &draft, stage));
    Some(root)
}

/// The question's own part of the body: the task label and how far an assessment has got, then the
/// prompt — the same 4 pt the official header keeps between its lines (`q-header`).
fn heading<H: AskHost>(p: &Pal, view: &QuestionView, assess: Option<AssessProgress>, live: bool) -> El {
    let label = view.label.clone().map(|label| text(label).key("ask-label").font(UI_SMALL).color(p.muted));
    // An assessment says how far it has got where Classic shows its own counter: a weak line at the
    // head of the body, in Classic's `HEAD`.
    let counter = assess.map(|progress| text(format!("{} of {}", progress.index + 1, progress.total)).key("ask-progress").font(HEAD).color(p.muted));
    let head = (label.is_some() || counter.is_some()).then(|| row().key("ask-head").w_full().gap(12.0).center_y().children(counter).children(label));
    col()
        .key("q-header")
        .w_full()
        .gap(4.0)
        .children(head)
        .child(prompt::<H>(p, &view.prompt, DOCK_W - BODY_X))
        .children(sketch::<H>(p, view))
        .children(references::<H>(p, view, live))
}

/// The prompt: the Markdown and math the timeline draws, at the dock's column width. A link in it
/// goes where a citation sends the learner — the source viewer, through the host — so a question
/// that names a section can open it.
fn prompt<H: AskHost>(p: &Pal, src: &str, width: f32) -> El {
    // Markdown and math, in the question's own type: Classic draws a question at 13 on 16 in 530,
    // so a prompt that wraps or carries `**` or `$…$` still reads as the dock's question. Its
    // paragraphs stand apart by one of those lines, which is exactly what Classic's blank line in
    // a description does.
    let style = markdown_style(p, p.text, width).body_font(QUESTION).math_scale(opencode_ui::scroller::device_scale()).paragraph_margin(0.0, 16.0);
    readable(p, Markdown::new(src).style(style).wrap_anywhere(true).build(opencode_ui::palette::kit(p)))
        .on_link(|h: &mut H, url: &str, tx: &mut Tx| h.open_source_link(url, tx))
}

/// A question's optional widget, when it is something this dock can draw as written: a string, or
/// `{"code", "lang"}`. Anything richer is the timeline's (a diagram, an outline), and is skipped
/// rather than drawn wrong.
fn sketch<H: AskHost>(p: &Pal, view: &QuestionView) -> Option<El> {
    let widget = view.widget.as_ref()?;
    let (code, lang) = match widget {
        Value::String(code) => (code.as_str(), ""),
        Value::Object(_) => (widget.get("code")?.as_str()?, widget.get("lang").and_then(Value::as_str).unwrap_or("")),
        _ => return None,
    };
    if code.trim().is_empty() {
        return None;
    }
    Some(prompt::<H>(p, &format!("```{lang}\n{code}\n```"), DOCK_W - BODY_X).key("ask-widget"))
}

/// Where in the subject's sources the question is about, as quiet chips under the prompt: the
/// book's section and page on the timeline's own source-chip surface (`session-view`'s
/// `sources_chip`: 20 tall, round, the hover overlay at rest) in weak ink, the pressed one under the
/// pointer. A click opens that place in the source viewer through [`AskHost::open_source_link`].
///
/// This is the one thing the dock may point at. A reference says *where to read*, which SOCRATIC
/// §1 allows in any mode; it never says what the page answers, so it is not a cue — a learner who
/// is stuck reads the book instead of waiting to be told.
fn references<H: AskHost>(p: &Pal, view: &QuestionView, live: bool) -> Option<El> {
    if view.refs.is_empty() {
        return None;
    }
    let mut chips = row().key("q-refs").w_full().gap(6.0).center_y();
    for (i, reference) in view.refs.iter().enumerate() {
        let chip = row()
            .key(format!("q-ref-{i}"))
            .role("button")
            .label(reference.label.clone())
            .help(reference.label.clone())
            .h(20.0)
            .px(8.0)
            .center_y()
            .radius(10.0)
            .fill(p.hover)
            .hover(p.pressed)
            .child(text(reference.label.clone()).font(UI_SMALL).color(p.muted).single_line());
        let link = reference.link.clone();
        chips = chips.child(if live {
            chip.on_press_tx(move |h: &mut H, tx: &mut Tx| h.open_source_link(&link, tx))
        } else {
            chip.disabled(true).focusable(false)
        });
    }
    Some(chips)
}

/// The control the question's kind asks for.
fn control<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, live: bool) -> El {
    match view.kind {
        AskKind::Choice => choice::<H>(host, p, view, draft, live),
        AskKind::Free => free::<H>(host, p, view, live),
        AskKind::Confidence => sure::<H>(p, draft.confidence, live),
    }
}

/// One answer card per option, with its mark and its number key — Classic's answer list. Several
/// may hold for a question whose correct answer is more than one; the dock says which control that
/// is and never which options are right.
fn choice<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, live: bool) -> El {
    let multi = host.ask().picks() == Picks::Many;
    let mut list = col()
        .key("q-options")
        .w_full()
        .gap(6.0)
        .role(if multi { "group" } else { "radiogroup" })
        .label(view.prompt.clone())
        // Answer cards are pressable, so unmodified Enter would activate one before the window's
        // key handler sees it; handling the keys on the group lets Submit go first, as Classic does.
        .on_key(|h: &mut H, ev: &KeyEvent, tx: &mut Tx| keys::key(h, ev, tx));
    for (i, option) in view.options.iter().enumerate() {
        let picked = draft.selected.contains(&option.id);
        let select = if multi { Select::Toggle(option.id.clone()) } else { Select::One(option.id.clone()) };
        let answer = option_row(p, &option.text, "", picked, false, false, multi, (i < 9).then_some(i + 1))
            .key(format!("q-opt-{i}"))
            .role(if multi { "checkbox" } else { "radio" })
            .label(option.text.clone())
            .checked(picked);
        list = list.child(if live { answer.on_press_tx(move |h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Select(select.clone()))) } else { answer.disabled(true).focusable(false) });
    }
    list
}

/// A free answer: Classic's "Type your own answer" field, open from the start — one 18 pt line at
/// rest, taller as the answer wraps.
fn free<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, live: bool) -> El {
    let id = view.question_id.clone();
    let edit = host.ask().fields.get(&id, Field::Answer).cloned().unwrap_or_default();
    let mut input = typed_input(p, &edit, "ask-input", ANSWER_PLACEHOLDER, live && host.spellcheck(), p.faint);
    if live {
        input = input
            .on_edit({
                let id = id.clone();
                move |h: &mut H| h.ask_mut().fields.edit_mut(&id, Field::Answer)
            })
            .on_input_change({
                let id = id.clone();
                move |h: &mut H, _tx: &mut Tx| {
                    let text = h.ask().fields.text(&id, Field::Answer);
                    dispatch(h, DockEvent::Edit(Edit::Answer(text)));
                }
            })
            .on_input_key(|h: &mut H, ev: &KeyEvent, _tx: &mut Tx| keys::field(h, ev))
            .on_submit(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Submit));
    } else {
        input = input.disabled(true).focusable(false);
    }
    field_card(p, "q-free", "q-field", input, live)
}

/// A field in an answer's card, as Classic draws "Type your own answer" (`question-option[data-custom]`,
/// `question-prompt.css:361-420`): the option's own surface and hairline, the field's box inside it.
/// The free answer and *Think out loud* wear the same one, so the dock has one field, not two.
fn field_card(p: &Pal, key: &str, well: &str, input: El, live: bool) -> El {
    card(p, false, false, false).key(key).min_h(40.0).px(10.0).pt(6.0).pb(6.0).items_start().child(field(p, well, input, live))
}

/// The open field's box, ringed while the field has the keyboard (`field_frame`, then Rune's own
/// focus ring in the `--border-focus` colour Classic uses).
fn field(p: &Pal, key: &str, input: El, live: bool) -> El {
    let frame = field_frame(p, key, input);
    if live { frame.focus_inset(p) } else { frame }
}

/// *Think out loud*, folded at rest, and under it the same field the free answer uses. It hangs off
/// a disclosure of the timeline's own kind (`arrow`, `nested_collapsible`), in weak ink.
fn extras<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, live: bool) -> Option<El> {
    if !live {
        return None;
    }
    let open = draft.extras_open;
    let disclosure = disclosure::<H>(p, open, live);
    let mut inner = col().key("q-extras").w_full().gap(8.0);
    inner = inner.child(thinking::<H>(host, p, view, live));
    // A question that asks for confidence has it as its control; the other kinds offer it here, so a
    // learner who is sure can say so without a second row on the dock.
    if view.kind != AskKind::Confidence {
        inner = inner.child(sure::<H>(p, draft.confidence, live));
    }
    let hang = open.then(|| nested_collapsible::<H>(p, NESTED_GAP, inner, |h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::ToggleThinking)));
    Some(col().key("q-extra").w_full().gap(0.0).child(disclosure).children(hang))
}

/// The disclosure row: the arrow, then what it opens. The arrow is the timeline's own — `style::arrow`
/// (Desktop's `fill-triangle-down`, which every fold in the timeline draws) in the 16 × 24 box a
/// fold puts it in (`turns/view.rs`: `el().key("arrow").w(16).h(24).ml(2).center()`), so a learner
/// reads it as the disclosure it is.
fn disclosure<H: AskHost>(p: &Pal, open: bool, live: bool) -> El {
    let arrow = el().key("arrow").w(16.0).h(24.0).ml(2.0).center().child(arrow(p, open));
    let r = row().key("q-disclose").role("button").label(THINKING).expanded(open).h(ROW_H).gap(6.0).center_y().child(arrow).child(text(THINKING).font(UI_SMALL).color(p.muted));
    if live { r.hover(p.hover).on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::ToggleThinking)) } else { r }
}

/// The learner's own words, in the free answer's field.
fn thinking<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, live: bool) -> El {
    let id = view.question_id.clone();
    let edit = host.ask().fields.get(&id, Field::Thinking).cloned().unwrap_or_default();
    let mut input = typed_input(p, &edit, "ask-thinking", THINKING_PLACEHOLDER, live && host.spellcheck(), p.faint);
    if live {
        input = input
            .on_edit({
                let id = id.clone();
                move |h: &mut H| h.ask_mut().fields.edit_mut(&id, Field::Thinking)
            })
            .on_input_change({
                let id = id.clone();
                move |h: &mut H, _tx: &mut Tx| {
                    let text = h.ask().fields.text(&id, Field::Thinking);
                    dispatch(h, DockEvent::Edit(Edit::Thinking(text)));
                }
            })
            .on_input_key(|h: &mut H, ev: &KeyEvent, _tx: &mut Tx| keys::field(h, ev));
    } else {
        input = input.disabled(true).focusable(false);
    }
    field_card(p, "q-think", "q-think-field", input, live)
}

/// Confidence: one quiet row, its five stops beside it. The question it is the answer to draws the
/// same row as its control, with nothing said about which stop is right.
fn sure<H: AskHost>(p: &Pal, picked: Option<u8>, live: bool) -> El {
    let mut stops = row().key("q-stops").gap(4.0).role("radiogroup").label(SURE);
    for value in STOPS {
        stops = stops.child(stop::<H>(p, value, picked == Some(value), live));
    }
    row().key("q-sure").w_full().gap(10.0).center_y().child(text(SURE).font(UI_SMALL).color(p.muted)).child(stops)
}

/// One stop: `button-v2` at small size — 6 pt corners and the hover and pressed overlays
/// (`session-view/src/dock/mod.rs`, `button()`) — and, picked, the dock's own selected answer card
/// (`classic::card`: its raised elevation over the `layer-02` wash) rather than a fill of its own.
fn stop<H: AskHost>(p: &Pal, value: u8, on: bool, live: bool) -> El {
    let base = if on { card(p, true, false, false).w(STOP_W) } else { row().w(STOP_W).radius(6.0).hover(p.hover).press(p.pressed) };
    let stop = base.key(format!("q-stop-{value}")).role("radio").label(format!("{value} of 5")).checked(on).h(24.0).center().child(text(value.to_string()).font(LABEL).color(if on {
        p.text
    } else {
        p.muted
    }));
    if live { stop.focus_inset(p).on_press_tx(move |h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Edit(Edit::Confidence(value)))) } else { stop.disabled(true).focusable(false) }
}

/// What the dock says under the control: that the answer is on its way, or that the tutor has been
/// told and why it asks again.
fn note(p: &Pal, stage: Stage) -> Option<El> {
    let words = match stage {
        Stage::Asking => return None,
        Stage::Sending => SENDING,
        Stage::Revealed { .. } => TOLD,
    };
    Some(row().key("ask-note").w_full().child(text(words).font(UI_SMALL).color(p.muted).wrap().grow(1.0)))
}

/// The footer tray: *Just tell me* at its start, Submit at its end, and the `…` beside Submit. An
/// assessment is the quiet surface `SOCRATIC.md` §3.4 asks for — Save state, and nothing that
/// reveals, eases or reports.
fn footer<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, stage: Stage) -> Option<El> {
    let live = stage == Stage::Asking;
    // The way back is live for exactly as long as its window is: `live` is the asking stage, so it
    // would hold the Undo button disabled for the whole two seconds it exists to be pressed in.
    let undo_open = matches!(stage, Stage::Revealed { undo: Undo::Open });
    let assess = host.ask().assess.is_some();
    // Told: the one thing left is the way back, and only while its window is open.
    if let Stage::Revealed { undo: window } = stage {
        return (window == Undo::Open).then(|| tray(p, Transition::none(), None, Some(undo::<H>(p, undo_open))));
    }
    let start = if assess { save_state::<H>(p, live) } else { tell_me::<H>(p, live) };
    let end = row().key("q-actions").gap(8.0).children((!assess).then(|| more::<H>(p, live))).child(submit::<H>(p, view, draft, live));
    Some(tray(p, Transition::none(), Some(start), Some(end)))
}

/// *Just tell me*: the one lever that skips the question, with no confirmation and undoable for two
/// seconds. A ghost button in the learner's colour, not an accent one: an escape hatch is findable,
/// not inviting.
fn tell_me<H: AskHost>(p: &Pal, live: bool) -> El {
    let b = dock_button(p, "q-tell", "Just tell me", Variant::GhostMuted, None, live).help("Just tell me").help_keys(keys::caps(&["mod", "."])).help_above();
    if live { b.on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::JustTellMe)) } else { b }
}

/// The `…` (`icon-button-v2` at large, as Classic's fold chevron is): 28 pt, 6 pt corners, the 16 pt
/// mark in `icon-muted`. It opens [`menu`](crate::menu::menu) through the host's popup layer.
fn more<H: AskHost>(p: &Pal, live: bool) -> El {
    let b = el().key("q-more").role("button").label("More").size(28.0, 28.0).radius(6.0).center().child(icon(&ic::OUTLINE_DOTS, 16.0).color(p.icon_muted));
    if !live {
        return b.opacity(0.5).disabled(true).focusable(false);
    }
    b.focus_default(p).help("More").help_above().hover(p.hover).press(p.pressed).on_press_tx(|h: &mut H, tx: &mut Tx| h.open_menu(crate::menu::menu(), "q-more", tx))
}

/// *Save state* alone, where an ordinary dock starts its tray: an assessment's only command.
fn save_state<H: AskHost>(p: &Pal, live: bool) -> El {
    let b = dock_button(p, "q-save", "Save state", Variant::GhostMuted, None, live).help("Save state").help_keys(keys::caps(&["mod", "S"])).help_above();
    if live { b.on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Command(crate::machine::Command::SaveState))) } else { b }
}

/// The way back from *Just tell me*, inside its two seconds.
fn undo<H: AskHost>(p: &Pal, live: bool) -> El {
    let b = dock_button(p, "q-undo", "Undo", Variant::Ghost, None, live).help("Undo").help_keys(keys::caps(&["mod", "Z"])).help_above();
    if live { b.on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::UndoReveal)) } else { b }
}

/// The dock's own Submit: `button-v2` at `Contrast` (`question-answer-composer.css`), lit once there
/// is something to send, with the one chord that sends it in its tooltip.
fn submit<H: AskHost>(p: &Pal, view: &QuestionView, draft: &Draft, live: bool) -> El {
    let ready = live && draft.ready(view);
    let b = advance_button(p, SUBMIT, true, keys::caps(&["mod", "↵"]), advance_w(), ready);
    if ready { b.on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Submit)) } else { b }
}

/// Classic's `advance_w`: the label's own width plus its 15 pt sides (`button-v2`, `button.css`), so
/// the button is exactly as wide as OpenCode's Submit.
fn advance_w() -> f32 {
    rune::text::measure(SUBMIT, &[], BUTTON, None).0 + 30.0
}

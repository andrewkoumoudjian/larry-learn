//! The dock's face: one question, its control, and the levers.
//!
//! It is built from opencode-rune's question dock's parts (`session-view`'s `dock::question`): the
//! raised body on `bg-base`, answer cards with their mark and number key, a borderless field, the
//! footer tray tucked up under the body. What it does not copy is the progress chrome and the hint
//! line: a Larry question is one question, and the dock says nothing about the answer.

use std::f32::consts::FRAC_PI_2;

use opencode_ui::focus::FocusExt;
use opencode_ui::keycap::{self, Size, Tone};
use opencode_ui::palette::{Elevate as _, Pal, kit};
use opencode_ui::style::{HOVER_FADE, markdown_style, readable};
use rune::{Color, El, KeyEvent, Shadow, Spring, TextStyle, Tx, col, el, icon, row, spacer, text};
use rune_kit::Markdown;
use rune_theme_opencode::icons as ic;
use serde_json::Value;

use crate::keys;
use crate::machine::{AssessProgress, Command, DockEvent, DockState, Draft, Edit, Field, Picks, Select, Undo};
use crate::{AskHost, AskKind, QuestionView, dispatch};

/// The dock's width: the composer lane's own column, so the dock and the composer it replaces
/// have the same edges (`opencode_ui::style::DOCK_W`, Desktop's `content + 2 × 12`).
pub const DOCK_W: f32 = opencode_ui::style::DOCK_W;

/// `question-header-title`'s scale: the moment's name, when there is one.
const EYEBROW: TextStyle = TextStyle::new(11.0, 530.0).lh(14.0).tracking(0.06);
/// An option's label (`question-option-text`).
const OPTION: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0).tracking(-0.04);
/// A field's text (`question-custom-input`).
const FIELD: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0);
const FREE: TextStyle = TextStyle::new(13.0, 440.0).lh(21.0);
/// A button's label (`button-v2` at 13/530, tabular figures).
const BUTTON: TextStyle = TextStyle::new(13.0, 530.0).lh(20.0).tracking(-0.04);
const STEP: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0).tracking(-0.02);
const STEP_ON: TextStyle = TextStyle::new(12.0, 530.0).lh(16.0).tracking(-0.02);
/// A quiet line: what a thing is for.
const HINT: TextStyle = TextStyle::new(12.0, 440.0).lh(18.0);
const HINT_MED: TextStyle = TextStyle::new(12.0, 530.0).lh(18.0).tracking(-0.02);

/// What *Think out loud* is called.
const THINKING: &str = "Think out loud";
/// A free answer's placeholder: an invitation to reason, not a hint at the answer.
const FREE_PLACEHOLDER: &str = "Say it in your own words";
const THINKING_PLACEHOLDER: &str = "What are you going on? What are you unsure of?";
/// The confidence scale's one instruction: the range, and the honest reading of it. It says
/// nothing about the answer.
const CONFIDENCE_HINT: &str = "1 is a guess, 5 is certain — how sure you are, not how right you are.";

/// The confidence stops, as `Answer::with_confidence` takes them.
const STOPS: [u8; 5] = [1, 2, 3, 4, 5];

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
    let body = body(host, &p, view, &draft, stage, ask.assess);
    let mut root = col().key("larry-dock").w_full().gap(0.0).on_key(|h: &mut H, ev: &KeyEvent, tx: &mut Tx| keys::key(h, ev, tx)).child(body);
    if let Some(tray) = tray(host, &p, view, &draft, stage) {
        root = root.child(tray);
    }
    Some(root)
}

/// The question's card: the moment, the prompt, the control, the thinking field and confidence.
fn body<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, stage: Stage, assess: Option<AssessProgress>) -> El {
    let live = stage == Stage::Asking;
    let head = head(p, view, assess);
    let control = match (stage, view.kind) {
        (Stage::Revealed { undo }, _) => revealed::<H>(p, live, undo),
        (_, AskKind::Choice) => choice::<H>(host, p, view, draft, live),
        (_, AskKind::Free) => free(host, p, view, live),
        (_, AskKind::Confidence) => confidence_answer::<H>(p, draft, live),
    };
    // Confidence has a control of its own; the other kinds offer the same stops optionally.
    let optional = live && !matches!(stage, Stage::Revealed { .. }) && view.kind != AskKind::Confidence;
    col()
        .key("ask-body")
        .w_full()
        .pt(if head.is_some() { 10.0 } else { 14.0 })
        .px(12.0)
        .pb(12.0)
        .gap(14.0)
        .radius(10.0)
        .fill(p.bg_base)
        .elevate(p.raised)
        .children(head)
        .child(prompt(p, &view.prompt, DOCK_W - 24.0).key("ask-prompt"))
        .children(view.widget.as_ref().and_then(|widget| sketch(p, widget)))
        .child(control)
        .children(optional.then(|| thinking(host, p, view, draft, live)))
        .children(optional.then(|| confidence_row::<H>(p, draft, live)))
}

/// What the moment is called, when anything is: the task's label, or the phase an assessment is
/// in, and how far the sitting has got. Nothing at all in an ordinary question with no task to
/// name — which is most of them.
fn head(p: &Pal, view: &QuestionView, assess: Option<AssessProgress>) -> Option<El> {
    let chip = view.label.as_deref().map(|label| chip(p, "ask-label", label)).or_else(|| assess.map(|progress| chip(p, "ask-phase", progress.badge())));
    if chip.is_none() && assess.is_none() {
        return None;
    }
    let mut row = row().key("ask-head").w_full().h(20.0).gap(8.0).center_y().children(chip).child(spacer());
    if let Some(progress) = assess {
        row = row.child(text(progress.label()).font(HINT_MED).color(p.faint));
    }
    Some(row)
}

/// A quiet tag: `Predict`, `Find the flaw`, `Explain it back`, `Apply it`, `Assessing`.
fn chip(p: &Pal, key: &str, label: &str) -> El {
    row()
        .key(key)
        .h(20.0)
        .px(7.0)
        .radius(4.0)
        .center_y()
        .fill(p.layer2)
        .box_shadow(Shadow { spread: 0.5, color: p.border, inset: true, ..Shadow::default() })
        .child(text(label.to_uppercase()).font(EYEBROW).color(p.muted))
}

/// The prompt: the same Markdown and math the timeline draws, at the dock's column width.
fn prompt(p: &Pal, src: &str, width: f32) -> El {
    let style = markdown_style(p, p.text, width).math_scale(opencode_ui::scroller::device_scale()).paragraph_margin(0.0, 8.0);
    let md = Markdown::new(src).style(style).selectable(true).wrap_anywhere(true).build(kit(p));
    readable(p, md)
}

/// A question's optional widget, when it is something this dock can draw as written: a string, or
/// `{"code", "lang"}`. Anything richer is the timeline's (a diagram, an outline), and is skipped
/// rather than drawn wrong.
fn sketch(p: &Pal, widget: &Value) -> Option<El> {
    let (code, lang) = match widget {
        Value::String(code) => (code.as_str(), ""),
        Value::Object(_) => (widget.get("code")?.as_str()?, widget.get("lang").and_then(Value::as_str).unwrap_or("")),
        _ => return None,
    };
    if code.trim().is_empty() {
        return None;
    }
    Some(prompt(p, &format!("```{lang}\n{code}\n```"), DOCK_W - 24.0).key("ask-widget"))
}

/// One answer card per option, with its mark and its number key.
fn choice<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, live: bool) -> El {
    let multi = host.ask().picks() == Picks::Many;
    let mut list = col().key("ask-options").w_full().gap(6.0).role(if multi { "group" } else { "radiogroup" }).label(view.prompt.clone());
    for (i, option) in view.options.iter().enumerate() {
        let picked = draft.selected.contains(&option.id);
        let select = if multi { Select::Toggle(option.id.clone()) } else { Select::One(option.id.clone()) };
        let mut card_el = card(p, picked, live)
            .key(format!("ask-opt-{i}"))
            .role(if multi { "checkbox" } else { "radio" })
            .label(option.text.clone())
            .checked(picked)
            .child(mark(p, multi, picked))
            .child(col().key("main").grow(1.0).shrink().child(text(option.text.clone()).key("label").dir(rune::Direction::Auto).font(OPTION).color(p.text).wrap_anywhere()))
            .children((i < 9).then(|| number(p, i + 1, picked)));
        if live {
            card_el = card_el.on_press_tx(move |h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Select(select.clone())));
        } else {
            card_el = card_el.disabled(true).focusable(false).hit().cursor(rune::Cursor::NotAllowed);
        }
        list = list.child(card_el);
    }
    // "Several may hold" names the control, not the answer: without it a learner assumes one pick.
    let hint = multi.then(|| text("Several may hold.").key("ask-multi-hint").font(HINT).color(p.faint));
    col().key("ask-choice").w_full().gap(8.0).child(list).children(hint)
}

/// An answer's card (`question-option`): `bg-base` under a hairline; picked, the raised card on a
/// `layer-02` wash; under the pointer, `layer-01`.
fn card(p: &Pal, picked: bool, live: bool) -> El {
    let c = row().w_full().gap(8.0).radius(6.0).items_start().padding(10.0).fill(p.bg_base).motion(Spring::NONE);
    let c = if picked {
        // `--v2-elevation-raised`; CSS paints its first shadow on top, so the last goes first.
        let [far, near, edge_ring, edge] = p.raised;
        c.box_shadow(edge).box_shadow(edge_ring).box_shadow(near).box_shadow(far)
    } else {
        c.hover(p.layer1).box_shadow(Shadow { spread: 0.5, color: p.border, inset: true, ..Shadow::default() })
    };
    let c = if live { c.no_focus_ring().focus_inset(p).cursor(rune::Cursor::Pointer) } else { c.opacity(0.55) };
    c.child(el().key("wash").absolute(0.0, 0.0).w_full().h_full().radius(6.0).fill(p.layer2).opacity(if picked { 1.0 } else { 0.0 }).opacity_motion(HOVER_FADE))
}

/// An answer's mark: a circle for one answer, a square for several, accent once picked.
fn mark(p: &Pal, multi: bool, picked: bool) -> El {
    let b = el().key("box").size(16.0, 16.0).center().radius(if multi { 4.0 } else { 8.0 }).motion(Spring::NONE);
    let b = if picked { b.fill(p.bg_accent).gradient(Color::WHITE.alpha(0.2), Color::WHITE.alpha(0.0)) } else { b.fill(p.bg_base).gradient(Color::WHITE.alpha(0.06), Color::WHITE.alpha(0.0)) };
    // A picked circle drops its hairline; a picked square keeps it.
    let b = if picked && !multi { b } else { b.box_shadow(Shadow { spread: 0.5, color: p.q.border_strong, inset: true, ..Shadow::default() }) };
    let inner = if multi {
        icon(&ic::CHECK, 16.0).key("check").color(p.icon_contrast)
    } else {
        el().key("dot").size(6.0, 6.0).radius(3.0).fill(p.q.dot).box_shadow(Shadow { y: 0.5, blur: 0.5, color: Color::BLACK.alpha(0.4), ..Shadow::default() })
    };
    el().key("mark").size(16.0, 20.0).center().child(b.child(inner.opacity(if picked { 1.0 } else { 0.0 }).opacity_motion(HOVER_FADE)))
}

/// An answer's number key (`keybind-v2`): filled, or lit once picked.
fn number(p: &Pal, n: usize, picked: bool) -> El {
    let tone = if picked { Tone::Selected } else { Tone::Row };
    row().key("ask-num").h(20.0).self_center().center_y().child(keycap::cap(p, &n.to_string(), Size::Sm, tone))
}

/// A free answer: a field that grows with what is written in it.
fn free<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, live: bool) -> El {
    let id = view.question_id.clone();
    let edit = host.ask().fields.get(&id, Field::Answer).cloned().unwrap_or_default();
    let mut input = opencode_ui::style::field(&edit, FREE)
        .key("ask-free")
        .w_full()
        .min_h(64.0)
        .color(p.text)
        .placeholder(FREE_PLACEHOLDER, p.faint)
        .caret(p.text, p.selection)
        .selection_style(p.field_selection)
        .spellcheck(live && host.spellcheck())
        .on_edit({
            let id = id.clone();
            move |h: &mut H| h.ask_mut().fields.edit_mut(&id, Field::Answer)
        });
    if live {
        input = input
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
    boxed(p, live, input)
}

/// A field's box: `bg-base` under a hairline, 10 in, as the composer's typed answer sits.
fn boxed(p: &Pal, live: bool, input: El) -> El {
    let b = col().key("ask-field-box").w_full().radius(8.0).px(10.0).py(8.0).fill(p.bg_base).box_shadow(Shadow { spread: 0.5, color: p.q.border_strong, inset: true, ..Shadow::default() });
    let b = if live { b.focus_inset(p) } else { b };
    b.child(input)
}

/// *Think out loud*: folded at rest, and the learner's own words once opened.
fn thinking<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, live: bool) -> El {
    let open = draft.thinking_open;
    let mut toggle = row()
        .key("ask-think-toggle")
        .role("button")
        .label(THINKING)
        .expanded(open)
        .h(26.0)
        .gap(6.0)
        .px(2.0)
        .radius(4.0)
        .center_y()
        .child(icon(&ic::CHEVRON_RIGHT, 12.0).color(p.faint).rotate(if open { FRAC_PI_2 } else { 0.0 }).rotate_motion(Spring::new(0.26, 0.72)))
        .child(text(THINKING).font(HINT_MED).color(if open { p.text } else { p.muted }))
        .child(text("optional").font(HINT).color(p.faint));
    if live {
        toggle = toggle.cursor(rune::Cursor::Pointer).hover(p.hover).on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::ToggleThinking));
    }
    let field = open.then(|| {
        let id = view.question_id.clone();
        let edit = host.ask().fields.get(&id, Field::Thinking).cloned().unwrap_or_default();
        let mut input = opencode_ui::style::field(&edit, FIELD)
            .key("ask-thinking")
            .w_full()
            .min_h(52.0)
            .color(p.text)
            .placeholder(THINKING_PLACEHOLDER, p.faint)
            .caret(p.text, p.selection)
            .selection_style(p.field_selection)
            .spellcheck(live && host.spellcheck())
            .on_edit({
                let id = id.clone();
                move |h: &mut H| h.ask_mut().fields.edit_mut(&id, Field::Thinking)
            });
        if live {
            input = input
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
        boxed(p, live, input)
    });
    col().key("ask-think").w_full().gap(6.0).child(toggle).children(field)
}

/// A confidence question's answer: the five stops, and what they mean.
fn confidence_answer<H: AskHost>(p: &Pal, draft: &Draft, live: bool) -> El {
    col().key("ask-confidence").w_full().gap(8.0).child(stops::<H>(p, draft.confidence, true, live)).child(text(CONFIDENCE_HINT).key("ask-confidence-hint").font(HINT).color(p.faint))
}

/// Confidence in a choice or a free answer: the same stops, small, beside their name.
fn confidence_row<H: AskHost>(p: &Pal, draft: &Draft, live: bool) -> El {
    row().key("ask-confidence-row").w_full().gap(10.0).center_y().child(text("Confidence").font(HINT_MED).color(p.faint)).child(stops::<H>(p, draft.confidence, false, live))
}

/// The five stops. A pick is a radio: one of them, never none once chosen.
fn stops<H: AskHost>(p: &Pal, picked: Option<u8>, tall: bool, live: bool) -> El {
    let mut row = row().key("ask-stops").gap(4.0).role("radiogroup").label("Confidence");
    for value in STOPS {
        let on = picked == Some(value);
        let mut stop = stop(p, on, tall)
            .key(format!("ask-stop-{value}"))
            .role("radio")
            .label(format!("{value} of 5"))
            .checked(on)
            .child(text(value.to_string()).font(if on { STEP_ON } else { STEP }).color(if on { p.on_fill } else { p.muted }));
        if live {
            stop = stop.on_press_tx(move |h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Edit(Edit::Confidence(value))));
        } else {
            stop = stop.disabled(true).focusable(false);
        }
        row = row.child(stop);
    }
    row
}

/// One stop of the scale: `layer-02` until picked, then accent.
fn stop(p: &Pal, on: bool, tall: bool) -> El {
    let (w, h) = if tall { (52.0, 32.0) } else { (34.0, 24.0) };
    let b = el().size(w, h).radius(6.0).center().motion(Spring::NONE).fill(if on { p.bg_accent } else { p.layer2 });
    let b = if on { b.gradient(Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.0)) } else { b.hover(p.hover).press(p.pressed) };
    b.no_focus_ring().focus_inset(p).cursor(rune::Cursor::Pointer)
}

/// *Just tell me*'s aftermath: what happens next, and — for two seconds — a way back.
fn revealed<H: AskHost>(p: &Pal, live: bool, undo: Undo) -> El {
    let mut line = row()
        .key("ask-revealed")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(icon(&ic::SPEECH_BUBBLE, 16.0).color(p.faint))
        .child(text("Told. The tutor explains it, then asks again from a new angle.").key("ask-note").font(HINT).color(p.muted).wrap().grow(1.0));
    if undo == Undo::Open {
        let mut back = row()
            .key("ask-undo")
            .role("button")
            .label("Undo")
            .h(26.0)
            .px(8.0)
            .gap(6.0)
            .radius(6.0)
            .center_y()
            .hover(p.hover)
            .press(p.pressed)
            .child(text("Undo").font(BUTTON).color(p.text))
            .child(keycap::chord(p, keys::caps(&["mod", "Z"]), Size::Sm, Tone::Quiet));
        if live {
            back = back.cursor(rune::Cursor::Pointer).on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::UndoReveal));
        }
        line = line.child(back);
    }
    line
}

/// The footer tray. On the learning dock the five levers take a row of their own with the answer
/// beneath them; the quiet surface an assessment shows says its one thing on one row, and so does
/// a question whose answer is already on its way.
fn tray<H: AskHost>(host: &H, p: &Pal, view: &QuestionView, draft: &Draft, stage: Stage) -> Option<El> {
    if matches!(stage, Stage::Revealed { .. }) {
        return None;
    }
    let assess = host.ask().assess.is_some();
    let live = stage == Stage::Asking;
    let ready = live && draft.ready(view);
    let sending = stage == Stage::Sending;
    let answer = (!sending).then(|| row().key("ask-chord").gap(8.0).center_y().child(keycap::chord(p, keys::caps(&["mod", "↵"]), Size::Sm, Tone::Quiet)).child(answer_button::<H>(p, ready, live)));
    let content = if assess || sending {
        let mut row = row().key("ask-bar").w_full().gap(2.0).center_y();
        if live && assess {
            row = row.child(item::<H>(p, Command::SaveState));
        }
        if sending {
            row = row.child(text("Sending your answer").key("ask-sending").font(HINT).color(p.faint));
        }
        col().key("ask-content").w_full().child(row.child(spacer()).children(answer))
    } else {
        let mut levers = row().key("ask-bar").gap(2.0).center_y().child(tell_me::<H>(p));
        for command in [Command::Harder, Command::Easier, Command::ShowProgress, Command::SaveState] {
            levers = levers.child(item::<H>(p, command));
        }
        let actions = row().key("ask-actions").w_full().center_y().child(spacer()).children(answer);
        col().key("ask-content").w_full().gap(6.0).child(levers).child(actions)
    };
    Some(
        col()
            .key("ask-tray")
            .w_full()
            .mt(-9.0)
            .pt(14.0)
            .pb(8.0)
            .px(8.0)
            // The tray (`question-footer`): `layer-01` under a hairline, tucked up under the body's
            // bottom edge (`paint_order(-1)`), so the body's shadow falls on it.
            .corners([0.0, 0.0, 10.0, 10.0])
            .fill(p.layer1)
            .border_sides([0.5, 0.5, 0.5, 0.5], p.border)
            .border_layout()
            .paint_order(-1)
            .child(content),
    )
}

/// *Just tell me*: the one lever that skips the question, without a confirmation and undoable for
/// two seconds. It is a ghost button in the learner's color, not an accent one: an escape hatch
/// should be findable, not inviting.
fn tell_me<H: AskHost>(p: &Pal) -> El {
    row()
        .key("ask-tell")
        .role("button")
        .label("Just tell me")
        .help("Just tell me")
        .help_keys(keys::caps(&["mod", "."]))
        .help_above()
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .hover(p.hover)
        .press(p.pressed)
        .cursor(rune::Cursor::Pointer)
        .child(text("Just tell me").font(BUTTON).color(p.muted))
        .child(keycap::chord(p, keys::caps(&["mod", "."]), Size::Sm, Tone::Quiet))
        .on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::JustTellMe))
}

/// A command bar button, with its keycap.
fn item<H: AskHost>(p: &Pal, command: Command) -> El {
    let label = command.label();
    row()
        .key(format!("ask-command-{}", slug(command)))
        .role("button")
        .label(label)
        .help(label)
        .help_keys(keys::command_caps(command))
        .help_above()
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .hover(p.hover)
        .press(p.pressed)
        .cursor(rune::Cursor::Pointer)
        .child(text(label).font(BUTTON).color(p.muted))
        .child(keycap::chord(p, keys::command_caps(command), Size::Sm, Tone::Quiet))
        .on_press_tx(move |h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Command(command)))
}

fn slug(command: Command) -> &'static str {
    match command {
        Command::Harder => "harder",
        Command::Easier => "easier",
        Command::ShowProgress => "progress",
        Command::SaveState => "save",
    }
}

/// The Answer button (`button-v2`'s contrast fill): lit when there is something to send.
fn answer_button<H: AskHost>(p: &Pal, ready: bool, live: bool) -> El {
    let b = row()
        .key("ask-answer")
        .role("button")
        .label("Answer")
        .h(30.0)
        .px(14.0)
        .radius(6.0)
        .center()
        .fill(p.q.submit)
        .gradient(Color::WHITE.alpha(if p.dark { 0.08 } else { 0.04 }), Color::WHITE.alpha(0.0))
        .box_shadow(Pal::ring_out(p.q.submit_ring))
        .child(text("Answer").font(BUTTON).color(p.q.submit_text));
    if ready && live {
        b.focus_default(p)
            .help("Answer")
            .help_keys(keys::caps(&["mod", "↵"]))
            .help_above()
            .hover(Color::WHITE.alpha(0.06))
            .press(p.v2.contrast_pressed)
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(|h: &mut H, _tx: &mut Tx| dispatch(h, DockEvent::Submit))
    } else {
        // Dimmed as `button-v2` dims a disabled contrast button.
        b.opacity(0.4).disabled(true).focusable(false).hit().cursor(rune::Cursor::NotAllowed)
    }
}

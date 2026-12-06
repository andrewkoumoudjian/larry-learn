//! Larry's question dock, rendered headless to PNGs: every state worth looking at, in both themes,
//! and one frame with OpenCode's own Classic dock beside Larry's choice question (`docs/larry/DESIGN.md`
//! §8: proof sits next to the borrowed surface).
//!
//! `CARGO_TARGET_DIR=target/larry-ui nice -n 19 cargo run -p
//! opencode-feature-larry-ask --example ask_shots --profile dev-fast -j 2`
//!
//! Each shot builds its dock through the real machine — `arrive`, then `Select`/`Edit`/`JustTellMe`
//! events — so the pictures are of what the dock actually resolves to, not of a state written by
//! hand, and every effect the machine returns is printed. The compare frame renders the official
//! dock (`session_view::dock::face`) from a `story::Host` waiting on the same question, through a
//! second `Runtime`, and stitches the two frames side by side.

use std::time::Duration;

use opencode_feature_larry_ask::{Answer, AskHost, AskKind, AssessProgress, ChoiceOption, DOCK_W, Dock, DockEvent, DockIntent, Edit, Field, Move, Picks, Question, QuestionView, Select, dock};
use opencode_kit::model::{Field as FormField, FieldKind, FieldOption, Pending};
use opencode_ui::palette::{Pal, pal};
use opencode_ui::style::UI_SMALL;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime, col, text};
use session_view::story;

const OUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/larry-shots");
const SCALE: f32 = 2.0;
/// One screen's own frame, in points: wide enough for the dock's column and a margin either side.
const SIZE: (f32, f32) = (768.0, 470.0);
/// Frames drawn before the still: the first commits the view, the rest settle layout.
const FRAMES: usize = 40;
/// The compare frame: the dock's own column plus its margin, tall enough for a footer.
const COMPARE: (f32, f32) = (DOCK_W + 48.0, 470.0);

// -------------------------------------------------------------------------------------------------
// The host

struct Host {
    pal: Pal,
    dock: Dock,
    /// What the shot is labelled with, in the compare frame.
    caption: Option<&'static str>,
    log: Vec<String>,
}

impl Host {
    fn new(dark: bool) -> Host {
        Host { pal: *pal(dark), dock: Dock::default(), caption: None, log: Vec::new() }
    }

    /// Puts `view` on the dock, stages it, then applies `events` through the machine.
    fn ask(mut self, view: QuestionView, stage: impl FnOnce(&mut Dock), events: impl FnOnce(&mut Self)) -> Host {
        self.dock.arrive(view, None);
        stage(&mut self.dock);
        events(&mut self);
        self
    }
}

impl AskHost for Host {
    fn ask(&self) -> &Dock {
        &self.dock
    }
    fn ask_mut(&mut self) -> &mut Dock {
        &mut self.dock
    }
    fn palette(&self) -> Pal {
        self.pal
    }
    fn submit(&mut self, answer: Answer) {
        self.log.push(format!("submit({}) revealed={} text={:?} selected={:?}", short(&answer.question_id), answer.revealed, answer.text, answer.selected));
    }
    fn intent(&mut self, intent: DockIntent) {
        self.log.push(format!("intent({intent:?})"));
    }
    fn cancel(&mut self, question: &str) {
        self.log.push(format!("cancel({})", short(question)));
    }
    fn retract(&mut self, question: &str) {
        self.log.push(format!("retract({})", short(question)));
    }
    fn undo_window(&mut self, question: &str, secs: f32) {
        self.log.push(format!("undo_window({}, {secs})", short(question)));
    }
    fn open_menu(&mut self, menu: opencode_ui::popup::Menu, anchor: &str, _tx: &mut rune::Tx) {
        self.log.push(format!("open_menu({anchor}, {})", menu.label()));
    }
}

/// The last six characters of a question id, so the log stays readable.
fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(6)..]
}

fn view(h: &Host, _: &mut Cx<Host>) -> El {
    let p = h.pal;
    let dock = dock(h).unwrap_or_else(|| text("idle").color(p.text));
    col()
        .w_full()
        .h_full()
        .items_center()
        .fill(p.bg_base)
        .pt(24.0)
        .px(24.0)
        .gap(10.0)
        .children(h.caption.map(|caption| text(caption).key("caption").font(UI_SMALL).color(p.faint).w(DOCK_W)))
        .child(dock.max_w(DOCK_W))
}

/// OpenCode's own Classic dock, at the same width, waiting on the same question: the proof frame's
/// left half.
fn official_view(s: &story::Host, cx: &mut Cx<story::Host>) -> El {
    session_view::scroller::set_device_scale(cx.env().scale);
    session_view::themes::set_active("");
    let p: &Pal = pal(cx.system_dark());
    let face = session_view::dock::face(s, p).unwrap_or_default();
    col()
        .w_full()
        .h_full()
        .fill(p.bg_base)
        .pt(24.0)
        .px(24.0)
        .gap(10.0)
        .child(text("OpenCode").key("caption").font(UI_SMALL).color(p.faint).w(DOCK_W))
        .child(col().key("official-face").w(DOCK_W).gap(0.0).children(face))
}

/// The official dock's host: a story waiting on one form, its field the compare question.
fn official(dark: bool) -> story::Host {
    let mut host = story::Host {
        pending: vec![Pending::Form {
            id: "form-compare".to_owned(),
            session: session_view::fixture::SESSION_ID.to_owned(),
            directory: None,
            title: "Question".to_owned(),
            fields: vec![FormField {
                key: "answer".to_owned(),
                title: String::new(),
                description: PLAIN_PROMPT.to_owned(),
                kind: FieldKind::Text,
                options: CHOICES.iter().map(|(id, words)| FieldOption { value: (*id).to_owned(), label: (*words).to_owned(), description: String::new() }).collect(),
                custom: true,
                required: true,
                min_items: None,
                max_items: None,
            }],
        }],
        theme: if dark { "dark" } else { "light" }.to_owned(),
        ..story::Host::default()
    };
    // The same answer picked as Larry's side, so both cards wear the selected treatment.
    host.dock.picks.insert("form-compare/answer".to_owned(), vec!["a".to_owned()]);
    host
}

// -------------------------------------------------------------------------------------------------
// The questions

fn option(id: &str, text: &str) -> ChoiceOption {
    ChoiceOption::new(id, text)
}

/// The compare question's words, plain: Classic draws a question as text, so the two docks are given
/// the same words and Larry's Markdown has nothing to mark up.
const PLAIN_PROMPT: &str = "A cart's speed rises from 0 to 12 m/s in 3 s, steadily.\n\nWhat is its acceleration over those 3 s?";
const CHOICES: [(&str, &str); 4] = [("a", "4 m/s\u{00b2}"), ("b", "12 m/s\u{00b2}"), ("c", "36 m/s\u{00b2}"), ("d", "0.25 m/s\u{00b2}")];

fn choice_question() -> Question {
    Question::new("q-01HZZ4K8V0", 12, "kinematics.acceleration", Move::ExplainWhy, AskKind::Choice, PLAIN_PROMPT)
        .with_options(CHOICES.iter().map(|(id, words)| option(id, words)).collect())
        .with_correct(vec!["a".into()])
        .with_reference_answer("4 m/s²: 12 m/s of change over 3 s is 4 m/s per second.")
        .with_rubric("Divides the change in speed by the time; keeps the units.")
}

fn multi_question() -> Question {
    Question::new("q-01HZZ4K9B2", 13, "kinematics.acceleration", Move::FindFlaw, AskKind::Choice, "A learner writes:\n\n> a = Δv · Δt = 12 × 3 = 36 m/s²\n\n**Which of these are flaws in that?**")
        .with_options(vec![
            option("op", "Acceleration divides the change in speed by the time, it does not multiply"),
            option("unit", "The units do not come out: 36 is a speed change multiplied by a duration"),
            option("time", "The 3 s is a duration, and a duration is not a speed"),
            option("none", "Nothing is wrong with it"),
        ])
        .with_correct(vec!["op".into(), "unit".into(), "time".into()])
        .with_reference_answer("The rate divides by the time; multiplying gives m/s·s.")
        .with_rubric("Sees the operation and the units.")
}

fn free_question() -> Question {
    Question::new(
        "q-01HZZ4KA7C",
        14,
        "kinematics.acceleration",
        Move::Teachback,
        AskKind::Free,
        "Without using a formula: **why** does spreading the same change in speed over twice the time halve the acceleration?",
    )
    .with_reference_answer("Because acceleration is the change per second, so twice the seconds carries half the change each second.")
    .with_rubric("Says per-second, not total.")
}

fn predict_question() -> Question {
    Question::new(
        "q-01HZZ4KB1D",
        15,
        "kinematics.acceleration",
        Move::Predict,
        AskKind::Choice,
        "The same cart now goes from 0 to 12 m/s in 1.5 s instead of 3 s.\n\n**What do you expect its acceleration to be?**",
    )
    .with_options(vec![
        option("twice", "Twice as large, 8 m/s\u{00b2}"),
        option("half", "Half as large, 2 m/s\u{00b2}"),
        option("same", "The same, 4 m/s\u{00b2}"),
        option("no", "The question does not say enough"),
    ])
    .with_correct(vec!["twice".into()])
    .with_reference_answer("8 m/s².")
    .with_rubric("Halving the time doubles the rate.")
}

fn confidence_question() -> Question {
    Question::new(
        "q-01HZZ4KC5E",
        16,
        "kinematics.acceleration",
        Move::Recall,
        AskKind::Confidence,
        "You derived a = Δv / Δt from what acceleration means.\n\n**How sure are you that you could derive it again tomorrow, with nothing in front of you?**",
    )
}

fn assess_question() -> Question {
    Question::new(
        "q-01HZZ4KD9F",
        21,
        "kinematics.acceleration",
        Move::Assessment,
        AskKind::Free,
        "A train decelerates steadily from 30 m/s to rest in 15 s.\n\n**Give its acceleration, with its sign and units.**",
    )
    .with_reference_answer("-2 m/s²: 30 m/s lost over 15 s.")
    .with_rubric("Divides, keeps the negative sign and the units.")
}

fn typed(dock: &mut Dock, id: &str, field: Field, text: &str) {
    dock.fields.edit_mut(id, field).replace_text(text);
}

/// Marks the option whose text contains `needle`, the way a learner's click would.
fn pick(host: &mut Host, question_id: &str, needle: &str) {
    let id = host.dock.state.view().filter(|view| view.question_id == question_id).and_then(|view| view.options.iter().find(|option| option.text.contains(needle)).map(|option| option.id.clone()));
    if let Some(id) = id {
        let event = if host.dock.picks() == Picks::Many { Select::Toggle(id) } else { Select::One(id) };
        opencode_feature_larry_ask::dispatch(host, DockEvent::Select(event));
    }
}

// -------------------------------------------------------------------------------------------------
// The shots

/// One screen: its file name stem, and the dock in the theme asked for.
fn shot(name: &'static str, dark: bool) -> Host {
    let choice = choice_question().view();
    let multi = multi_question().view();
    let free = free_question().view();
    let predict = predict_question().view();
    let confidence = confidence_question().view();
    let assess = assess_question().view();
    let mut host = match name {
        "choice" => Host::new(dark).ask(choice, |_| {}, |_| {}),
        "multi" => {
            let id = multi.question_id.clone();
            let mut host = Host::new(dark).ask(multi, |dock: &mut Dock| dock.multi = true, |_| {});
            pick(&mut host, &id, "Acceleration divides");
            pick(&mut host, &id, "The units do not");
            host
        }
        "free" => {
            let id = free.question_id.clone();
            Host::new(dark).ask(
                free,
                {
                    let id = id.clone();
                    move |dock: &mut Dock| {
                        typed(dock, &id, Field::Answer, "Because each second carries less of the change: 12 m/s over 6 s is 2 m/s each second.");
                        typed(dock, &id, Field::Thinking, "12 spread over 3 seconds is 4 each second. In 6 s the same 12 is spread thinner, so 2 each second.");
                        dock.dispatch(DockEvent::ToggleThinking);
                        dock.dispatch(DockEvent::Edit(Edit::Answer(dock.fields.text(&id, Field::Answer))));
                        dock.dispatch(DockEvent::Edit(Edit::Thinking(dock.fields.text(&id, Field::Thinking))));
                        dock.dispatch(DockEvent::Edit(Edit::Confidence(4)));
                    }
                },
                |_| {},
            )
        }
        "predict" => Host::new(dark).ask(predict, |_| {}, |_| {}),
        "confidence" => Host::new(dark).ask(
            confidence,
            |_| {},
            |h: &mut Host| {
                h.dock.dispatch(DockEvent::Edit(Edit::Confidence(3)));
            },
        ),
        "revealed" => {
            let id = choice.question_id.clone();
            let mut host = Host::new(dark).ask(choice, |_| {}, |_| {});
            pick(&mut host, &id, "0.25");
            opencode_feature_larry_ask::dispatch(&mut host, DockEvent::JustTellMe);
            host
        }
        "assess" => {
            let id = assess.question_id.clone();
            Host::new(dark).ask(
                assess,
                {
                    let id = id.clone();
                    move |dock: &mut Dock| {
                        typed(dock, &id, Field::Answer, "−2 m/s², because 30 m/s of speed is lost over 15 s.");
                        dock.assess = Some(AssessProgress::new(1, 7));
                        dock.dispatch(DockEvent::Edit(Edit::Answer(dock.fields.text(&id, Field::Answer))));
                    }
                },
                |_| {},
            )
        }
        "extras" => {
            let id = choice.question_id.clone();
            let mut host = Host::new(dark).ask(choice, |_| {}, |_| {});
            pick(&mut host, &id, "4 m/s\u{00b2}");
            typed(&mut host.dock, &id, Field::Thinking, "12 in 3 s is 4 each second, so the rate is 4.");
            host.dock.dispatch(DockEvent::Edit(Edit::Thinking(host.dock.fields.text(&id, Field::Thinking))));
            host.dock.dispatch(DockEvent::Edit(Edit::Confidence(2)));
            host
        }
        other => panic!("no shot {other}"),
    };
    host.caption = None;
    host
}

/// The screens, in the order they are rendered.
const SHOTS: [&str; 8] = ["choice", "multi", "free", "predict", "confidence", "revealed", "assess", "extras"];

// -------------------------------------------------------------------------------------------------
// Rendering

struct Frame {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

fn still<H: 'static>(host: H, view: fn(&H, &mut Cx<H>) -> El, dark: bool, size: (f32, f32), gpu: &Gpu, renderer: &mut Renderer) -> Frame {
    let math = rune_kit::math::Client::default();
    let mut rt = Runtime::new(host, view, size, Env::new(dark, SCALE));
    for _ in 0..FRAMES {
        let _ = math.changed();
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(20));
    }
    let (w, h) = ((size.0 * SCALE) as u32, (size.1 * SCALE) as u32);
    let target = Offscreen::new(&gpu.device, w, h);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
    Frame { w, h, rgba: target.read(&gpu.device) }
}

/// Two frames side by side over the first's own background, `gap` device pixels apart.
fn beside(left: &Frame, right: &Frame, gap: u32) -> Frame {
    let bg = [left.rgba[0], left.rgba[1], left.rgba[2], left.rgba[3]];
    let (w, h) = (left.w + gap + right.w, left.h.max(right.h));
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for at in rgba.as_chunks_mut::<4>().0 {
        *at = bg;
    }
    for (frame, x0) in [(left, 0), (right, left.w + gap)] {
        for y in 0..frame.h {
            let from = (y * frame.w * 4) as usize;
            let to = ((y * w + x0) * 4) as usize;
            rgba[to..to + (frame.w * 4) as usize].copy_from_slice(&frame.rgba[from..from + (frame.w * 4) as usize]);
        }
    }
    Frame { w, h, rgba }
}

fn save(name: &str, frame: &Frame) -> String {
    let path = std::path::Path::new(OUT).join(format!("{name}.png"));
    match write_png(&path, frame.w, frame.h, &frame.rgba) {
        Ok(()) => path.display().to_string(),
        Err(error) => format!("{name}: failed: {error}"),
    }
}

fn main() {
    for font in rune_theme_opencode::FONTS {
        rune::text::add_font(*font);
    }
    if let Err(error) = std::fs::create_dir_all(OUT) {
        eprintln!("ask_shots: {OUT}: {error}");
        return;
    }
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    for name in SHOTS {
        for (theme, dark) in [("light", false), ("dark", true)] {
            let host = shot(name, dark);
            let log = host.log.clone();
            let frame = still(host, view, dark, SIZE, &gpu, &mut renderer);
            println!("{} — {theme}, effects: [{}]", save(&format!("ask-{name}-{theme}"), &frame), log.join(", "));
        }
        println!();
    }
    // The proof frame: OpenCode's Classic dock beside Larry's choice question, at the dock's own
    // width, in both themes.
    for (theme, dark) in [("light", false), ("dark", true)] {
        let mut larry = shot("choice", dark);
        larry.caption = Some("Larry");
        pick(&mut larry, "q-01HZZ4K8V0", "4 m/s");
        let left = still(official(dark), official_view, dark, COMPARE, &gpu, &mut renderer);
        let right = still(larry, view, dark, COMPARE, &gpu, &mut renderer);
        println!("{} — {theme}, OpenCode's dock beside Larry's", save(&format!("ask-compare-{theme}"), &beside(&left, &right, (16.0 * SCALE) as u32)));
    }
}

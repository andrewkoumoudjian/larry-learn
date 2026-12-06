//! Larry's question dock, rendered headless to PNGs: one per state worth looking at.
//!
//! `CARGO_TARGET_DIR=/home/drewclaw/larry-learn/target/larry-ui cargo run -p opencode-feature-larry-ask
//! --example ask_shots --profile dev-fast`
//!
//! Each shot builds its dock through the real machine — `arrive`, then `Select`/`Edit`/`JustTellMe`
//! events — so the pictures are of what the dock actually resolves to, not of a state written by
//! hand, and every effect the machine returns is printed.

use std::time::Duration;

use opencode_feature_larry_ask::{Answer, AskHost, AskKind, AssessProgress, ChoiceOption, DOCK_W, Dock, DockEvent, DockIntent, Edit, Field, Move, Picks, Question, QuestionView, Select, dock};
use opencode_ui::palette::{Pal, pal};
use rune::render::{Gpu, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime, col, text};

const OUT: &str = "/home/drewclaw/larry-learn/target/larry-shots";
const SIZE: (u32, u32) = (768, 640);
const SCALE: f32 = 2.0;

struct Host {
    pal: Pal,
    dock: Dock,
    log: Vec<String>,
}

impl Host {
    fn new(dark: bool) -> Host {
        Host { pal: *pal(dark), dock: Dock::default(), log: Vec::new() }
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
}

/// The last six characters of a question id, so the log stays readable.
fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(6)..]
}

fn view(h: &Host, _: &mut Cx<Host>) -> El {
    let p = h.pal;
    let body = match dock(h) {
        Some(surface) => surface.max_w(DOCK_W),
        None => text("idle").color(p.text),
    };
    col().w_full().h_full().items_center().fill(p.bg_base).pt(22.0).px(24.0).child(body)
}

// -------------------------------------------------------------------------------------------------
// The questions

fn option(id: &str, text: &str) -> ChoiceOption {
    ChoiceOption::new(id, text)
}

fn choice_question() -> Question {
    Question::new(
        "q-01HZZ4K8V0",
        12,
        "kinematics.acceleration",
        Move::ExplainWhy,
        AskKind::Choice,
        "A cart's speed rises from 0 to 12 m/s in 3 s, steadily.\n\n**What is its acceleration over those 3 s?**",
    )
    .with_options(vec![option("a", "4 m/s\u{00b2}"), option("b", "12 m/s\u{00b2}"), option("c", "36 m/s\u{00b2}"), option("d", "0.25 m/s\u{00b2}")])
    .with_correct(vec!["a".into()])
    .with_reference_answer("4 m/s²: 12 m/s of change over 3 s is 4 m/s per second.")
    .with_rubric("Divides the change in speed by the time; keeps the units.")
}

fn multi_question() -> Question {
    Question::new(
        "q-01HZZ4K9B2",
        13,
        "kinematics.acceleration",
        Move::FindFlaw,
        AskKind::Choice,
        "A learner writes:\n\n> a = \u{394}v \u{00b7} \u{394}t = 12 \u{00d7} 3 = 36 m/s\u{00b2}\n\n**Which of these are flaws in that?**",
    )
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
        "You derived a = \u{394}v / \u{394}t from what acceleration means.\n\n**How sure are you that you could derive it again tomorrow, with nothing in front of you?**",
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

fn shots() -> Vec<(&'static str, Host)> {
    let choice = choice_question().view();
    let multi = multi_question().view();
    let free = free_question().view();
    let predict = predict_question().view();
    let confidence = confidence_question().view();
    let assess = assess_question().view();
    let mut out = Vec::new();

    for (name, dark) in [("ask-choice-light", false), ("ask-choice-dark", true)] {
        let id = choice.question_id.clone();
        let mut host = Host::new(dark).ask(choice.clone(), |_| {}, |_| {});
        pick(&mut host, &id, "4 m/s\u{00b2}");
        out.push((name, host));
    }

    let id = multi.question_id.clone();
    let mut host = Host::new(false).ask(multi.clone(), |dock| dock.multi = true, |_| {});
    pick(&mut host, &id, "Acceleration divides");
    pick(&mut host, &id, "The units do not");
    out.push(("ask-multi", host));

    let id = free.question_id.clone();
    out.push((
        "ask-free-thinking",
        Host::new(true).ask(
            free.clone(),
            {
                let id = id.clone();
                move |dock: &mut Dock| {
                    typed(dock, &id, Field::Answer, "Because each second carries less of the change: 12 m/s over 6 s is 2 m/s each second, so the rate is smaller.");
                    typed(dock, &id, Field::Thinking, "Speed changes by 12. Dividing by 3 gives 4 per second. In 6 s the same 12 is spread thinner, so 2 per second.");
                    dock.dispatch(DockEvent::ToggleThinking);
                    dock.dispatch(DockEvent::Edit(Edit::Answer(dock.fields.text(&id, Field::Answer))));
                    dock.dispatch(DockEvent::Edit(Edit::Thinking(dock.fields.text(&id, Field::Thinking))));
                }
            },
            |_| {},
        ),
    ));

    out.push(("ask-predict", Host::new(true).ask(predict.clone(), |_| {}, |_| {})));

    out.push((
        "ask-confidence",
        Host::new(false).ask(
            confidence.clone(),
            |_| {},
            |h: &mut Host| {
                h.dock.dispatch(DockEvent::Edit(Edit::Confidence(3)));
            },
        ),
    ));

    let id = choice.question_id.clone();
    out.push(("ask-revealed", {
        let mut host = Host::new(true).ask(choice.clone(), |_| {}, |_| {});
        pick(&mut host, &id, "0.25");
        opencode_feature_larry_ask::dispatch(&mut host, DockEvent::JustTellMe);
        host
    }));

    let id = assess.question_id.clone();
    out.push((
        "ask-assess",
        Host::new(false).ask(
            assess.clone(),
            {
                let id = id.clone();
                move |dock: &mut Dock| {
                    typed(dock, &id, Field::Answer, "−2 m/s², because 30 m/s of speed is lost over 15 s.");
                    dock.assess = Some(AssessProgress::new(1, 7));
                    dock.dispatch(DockEvent::Edit(Edit::Answer(dock.fields.text(&id, Field::Answer))));
                }
            },
            |_| {},
        ),
    ));

    out
}

fn main() {
    for font in rune_theme_opencode::FONTS {
        rune::text::add_font(*font);
    }
    // Markdown's math is rendered on a background worker whose results arrive through this
    // client; a host that never makes one only ever sees the source (`rune_kit::math`).
    let math = rune_kit::math::Client::default();
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
    let target = Offscreen::new(&gpu.device, SIZE.0 * SCALE as u32, SIZE.1 * SCALE as u32);
    for (name, host) in shots() {
        let dark = host.pal.dark;
        let log = host.log.clone();
        let mut rt = Runtime::new(host, view, (w, h), Env::new(dark, SCALE));
        // Markdown's math is laid out on a background wasm worker, fonts and all: give it frames
        // to arrive in before the frame that is kept.
        for _ in 0..200 {
            let _ = math.changed();
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(40));
        }
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let path = std::path::Path::new(OUT).join(format!("{name}.png"));
        match write_png(&path, target.width, target.height, &rgba) {
            Ok(()) => println!("{} — {}, effects: [{}]", path.display(), if dark { "dark" } else { "light" }, log.join(", ")),
            Err(e) => println!("{name}: failed: {e}"),
        }
    }
}

//!
//! Run with:
//! `CARGO_TARGET_DIR=…/target/larry-ui cargo run -p opencode-feature-larry-lesson --example lesson_shots --profile dev-fast`
//!
//! Every file it writes stays under `target/`: the library sandbox at
//! `target/larry-lesson-sandbox` and the shots at `target/larry-shots/lesson-*.png`. Two of them
//! put Larry's surface beside the rune surface it borrows from, at the same size
//! (docs/larry/DESIGN.md §8).

use std::error::Error;
use std::path::{Path, PathBuf};

use larry_library::{
    Evidence, EvidenceKind, EvidenceResult, ExplainReason, Library, NodeState, Phase, Plan,
    PlanNode, SkillMap,
};
use opencode_feature_larry_lesson::{
    LessonData, LessonEvent, LessonHost, LessonIntent, LessonPanelState, ObjectiveView, Tab,
    dispatch, panel, step,
};
use opencode_ui::palette::{Pal, pal};
use opencode_ui::panel_chrome;
use opencode_ui::plan_list::{self, Step};
use opencode_ui::style::UI_SMALL;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime, col, el, row, text};

/// The day due reviews are measured against: a fixed date, so the shots are the same every run.
const TODAY: &str = "2026-12-08";
/// The objective and sitting the panel sits beside.
const TITLE: &str = "Read and write ownership-correct Rust";
const MODE: &str = "Learn";
/// Twice-size pixels: the panel is laid out in points, as in the app.
const SCALE: f32 = 2.0;
/// A frame at 60 Hz for the one tween.
const DT: f64 = 1.0 / 60.0;

/// A shot that proves the panel is a sibling of a rune surface: its neighbour on the right.
#[derive(Clone, Copy)]
enum Proof {
    /// The map beside `panel_chrome`'s file tree.
    MapTree,
    /// The plan beside the agent todo list (`opencode_ui::plan_list`).
    PlanTodos,
}

/// The panel and its host, as the example drives it.
struct Shot {
    state: LessonPanelState,
    objective: ObjectiveView,
    width: f32,
    dark: bool,
    intents: Vec<LessonIntent>,
    proof: Option<Proof>,
}

impl Shot {
    fn new(width: f32, dark: bool) -> Self {
        Self {
            state: LessonPanelState::Empty,
            objective: ObjectiveView {
                title: TITLE.to_owned(),
                mode: MODE.to_owned(),
            },
            width,
            dark,
            intents: Vec::new(),
            proof: None,
        }
    }

    fn with(mut self, data: LessonData) -> Self {
        self.state = LessonPanelState::ready(data, 0.0);
        self
    }

    fn on(self, tab: Tab) -> Self {
        let mut shot = self;
        dispatch(&mut shot, LessonEvent::SelectTab(tab));
        shot
    }

    fn with_popover(mut self, subskill: &str) -> Self {
        dispatch(
            &mut self,
            LessonEvent::PressSubskill {
                subskill: subskill.to_owned(),
            },
        );
        self
    }

    fn proving(mut self, proof: Proof) -> Self {
        self.proof = Some(proof);
        self
    }

    fn tick(&mut self, now: f64) {
        step(&mut self.state, LessonEvent::AnimationTick { now });
    }
}

impl LessonHost for Shot {
    fn lesson(&self) -> &LessonPanelState {
        &self.state
    }

    fn lesson_mut(&mut self) -> &mut LessonPanelState {
        &mut self.state
    }

    fn objective(&self) -> ObjectiveView {
        self.objective.clone()
    }

    fn panel_width(&self) -> f32 {
        self.width
    }

    fn request(&mut self, intent: LessonIntent) {
        self.intents.push(intent);
    }
}

fn view(s: &Shot, _: &mut Cx<Shot>) -> El {
    let p = pal(s.dark);
    match s.proof {
        None => panel(s, p),
        Some(proof) => {
            let (caption_left, caption_right) = match proof {
                Proof::MapTree => ("Lesson panel", "File tree"),
                Proof::PlanTodos => ("Lesson plan", "Agent todos"),
            };
            let beside = match proof {
                Proof::MapTree => file_tree(p),
                Proof::PlanTodos => todos(p),
            };
            row()
                .key("proof")
                .w_full()
                .h_full()
                .fill(p.bg_base)
                .child(
                    col()
                        .w(392.0)
                        .h_full()
                        .min_h(0.0)
                        .child(caption(p, caption_left))
                        .child(panel(s, p)),
                )
                .child(rule_v(p))
                .child(
                    col()
                        .w(392.0)
                        .h_full()
                        .min_h(0.0)
                        .child(caption(p, caption_right))
                        .child(beside),
                )
        }
    }
}

/// The borrowed surface's name, for the comparison: a shot's own label, not app chrome.
fn caption(p: &Pal, label: &str) -> El {
    text(label.to_owned())
        .key("proof-caption")
        .font(UI_SMALL)
        .color(p.faint)
        .w_full()
        .h(28.0)
        .px(12.0)
        .pt(14.0)
}

fn rule_v(p: &Pal) -> El {
    el().key("proof-rule").w(0.5).h_full().fill(p.border_muted)
}

/// The file panel's tree, drawn by `panel_chrome::tree_row` itself.
fn file_tree(p: &Pal) -> El {
    let mut tree = col().key("proof-tree").w_full().px(8.0).pt(12.0);
    for (name, depth, open) in [
        ("Memory model", 0, Some(true)),
        ("Move semantics", 1, None),
        ("Drop order", 1, None),
        ("Borrowing", 1, None),
        ("Borrow checker", 0, Some(true)),
        ("Lifetime elision", 1, None),
        ("Non-lexical lifetimes", 1, None),
    ] {
        tree = tree.child(panel_chrome::tree_row(p, name, depth, open, None, false));
    }
    tree
}

/// The agent's todo list, drawn by the same `plan_list` rows the timeline uses.
fn todos(p: &Pal) -> El {
    let mut list = col().key("proof-todos").w_full().px(8.0).pt(12.0);
    for (label, step) in [
        ("Place the last two subskills", Step::Done),
        ("Write the drop-order drill", Step::Current),
        ("Trace elision on the sample", Step::Todo),
        ("Ask for unprompted recall", Step::Todo),
    ] {
        list = list.child(plan_list::row(
            format!("proof-todo-{label}"),
            plan_list::mark(p, step),
            text(label.to_owned())
                .font(plan_list::LABEL)
                .color(plan_list::ink(p, step))
                .w_full(),
        ));
    }
    list
}

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("no repository root")?
        .join("target/larry-shots");
    std::fs::create_dir_all(&out)?;
    // A re-run replaces its own shots; an older run's are not proof of this one.
    for entry in std::fs::read_dir(&out)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("lesson-") && name.ends_with(".png") {
            std::fs::remove_file(entry.path())?;
        }
    }
    let (map, plan) = sample_library()?;
    let gpu = Gpu::headless();

    // The map: the focus rail, a due line, a review in two days, and a group's children.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark).with(data(&map, &plan, Phase::Learning, false));
        snap(
            &gpu,
            shot,
            (392.0, 330.0),
            3,
            out.join(shot_name("skillmap", dark)),
        )?;
    }

    // The evidence popover on a row with a fail, a `told` entry and two misconceptions.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .with(data(&map, &plan, Phase::Learning, false))
            .with_popover("drops");
        snap(
            &gpu,
            shot,
            (392.0, 700.0),
            3,
            out.join(shot_name("evidence", dark)),
        )?;
    }

    // The plan as the todo list draws it: dependency order, two `after` lines.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .with(data(&map, &plan, Phase::Learning, false))
            .on(Tab::Plan);
        snap(
            &gpu,
            shot,
            (392.0, 430.0),
            3,
            out.join(shot_name("plan", dark)),
        )?;
    }

    // The narrowest pane the panel system allows (`SIDE_PANE_MIN_W`): the meter takes its
    // narrower segments before a name truncates.
    for dark in [false, true] {
        let shot = Shot::new(320.0, dark).with(data(&map, &plan, Phase::Learning, false));
        snap(
            &gpu,
            shot,
            (320.0, 420.0),
            3,
            out.join(shot_name("narrow", dark)),
        )?;
    }

    // No map yet: placement has not run.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark);
        snap(
            &gpu,
            shot,
            (392.0, 300.0),
            3,
            out.join(shot_name("empty", dark)),
        )?;
    }

    // Every subskill at target: the mastery state.
    let mastered: SkillMap = at_target(&map);
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark).with(data(&mastered, &plan, Phase::Mastered, false));
        snap(
            &gpu,
            shot,
            (392.0, 450.0),
            3,
            out.join(shot_name("mastery", dark)),
        )?;
    }

    // Two frames of a raise: `drops` earning level 4, a third through its tween and nearly done.
    raise_frames(&gpu, &map, &plan, &out)?;

    // A question is on screen: no focus rail, no strong name (SOCRATIC.md §3.4).
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark).with(data(&map, &plan, Phase::Learning, true));
        snap(
            &gpu,
            shot,
            (392.0, 330.0),
            3,
            out.join(shot_name("question-open", dark)),
        )?;
    }

    // The proof: the map beside the file tree, the plan beside the todo list.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .with(data(&map, &plan, Phase::Learning, false))
            .proving(Proof::MapTree);
        snap(
            &gpu,
            shot,
            (800.0, 470.0),
            3,
            out.join(shot_name("beside-tree", dark)),
        )?;
    }
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .with(data(&map, &plan, Phase::Learning, false))
            .on(Tab::Plan)
            .proving(Proof::PlanTodos);
        snap(
            &gpu,
            shot,
            (800.0, 470.0),
            3,
            out.join(shot_name("beside-todos", dark)),
        )?;
    }

    // The intent path: *Focus here* comes back to the host, not into the panel.
    let mut focused = Shot::new(392.0, false).with(data(&map, &plan, Phase::Learning, false));
    dispatch(
        &mut focused,
        LessonEvent::FocusSubskill {
            subskill: "lifetimes".to_owned(),
        },
    );
    println!("intents from Focus here: {:?}", focused.intents);

    println!("shots in {}", out.display());
    Ok(())
}

fn shot_name(kind: &str, dark: bool) -> String {
    format!("lesson-{kind}-{}.png", if dark { "dark" } else { "light" })
}

fn data(map: &SkillMap, plan: &Plan, phase: Phase, question_open: bool) -> LessonData {
    LessonData::new(map.clone(), Some(plan.clone()), phase, TODAY).with_question_open(question_open)
}

/// The raise: one data change with `drops` at 4, snapped 0.09 s in and 0.30 s in.
fn raise_frames(gpu: &Gpu, map: &SkillMap, plan: &Plan, out: &Path) -> Result<(), Box<dyn Error>> {
    let mut raised = map.clone();
    if let Some(drops) = raised.subskill_mut("drops") {
        drops.level = 4;
        drops.next_review = Some("2026-12-22".to_owned());
    }
    for dark in [false, true] {
        let mut rt = boot(
            Shot::new(392.0, dark).with(data(map, plan, Phase::Learning, false)),
            (392.0, 330.0),
        );
        dispatch(
            &mut rt.state,
            LessonEvent::DataChanged {
                data: Some(data(&raised, plan, Phase::Learning, false)),
                now: 0.0,
            },
        );
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, px(392.0), px(330.0));
        let mut left = 0usize;
        for (index, name) in [
            format!("lesson-raise-a-{}.png", theme(dark)),
            format!("lesson-raise-b-{}.png", theme(dark)),
        ]
        .iter()
        .enumerate()
        {
            let frames = if index == 0 { 7 } else { 18 };
            for _ in 0..frames {
                left += 1;
                rt.state.tick(left as f64 * DT);
                // The panel's own clock moved, and Rune cannot know: an outside mutation
                // schedules the frame a host's poll would have scheduled by returning `true`.
                rt.invalidate();
                rt.frame(DT);
            }
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
            write_png(
                &out.join(name),
                px(392.0),
                px(330.0),
                &target.read(&gpu.device),
            )?;
            println!("{}", out.join(name).display());
        }
    }
    Ok(())
}

fn theme(dark: bool) -> &'static str {
    if dark { "dark" } else { "light" }
}

fn px(points: f32) -> u32 {
    (points * SCALE).round() as u32
}

fn boot(shot: Shot, size: (f32, f32)) -> Runtime<Shot> {
    let dark = shot.dark;
    let mut rt = Runtime::new(shot, view, size, Env::new(dark, SCALE));
    for name in [
        "InterVariable.ttf",
        "OpenMono-Regular.ttf",
        "OpenMono-Bold.ttf",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/desktop/assets/fonts")
            .join(name);
        if let Ok(bytes) = std::fs::read(path) {
            rt.add_font(bytes);
        }
    }
    rt.set_font_families("Inter", "OpenMono");
    rt
}

/// Boot a panel, let its springs settle, and write one PNG.
fn snap(
    gpu: &Gpu,
    shot: Shot,
    size: (f32, f32),
    frames: usize,
    path: PathBuf,
) -> Result<(), Box<dyn Error>> {
    let mut rt = boot(shot, size);
    for _ in 0..frames {
        rt.frame(DT);
    }
    for _ in 0..4 {
        rt.frame(DT / 4.0);
    }
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (w, h) = (px(size.0), px(size.1));
    let target = Offscreen::new(&gpu.device, w, h);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
    write_png(&path, w, h, &target.read(&gpu.device))?;
    println!("{}", path.display());
    Ok(())
}

/// Write the sample objective through the library's own writers, then read it back: the shots
/// are of what `larry-library` actually stores, not of a model built beside it.
fn sample_library() -> Result<(SkillMap, Plan), Box<dyn Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("no repository root")?
        .join("target/larry-lesson-sandbox");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    let mut library = Library::open(&root)?;
    let mut subject = library.create_subject("Rust Ownership")?;
    let objective = subject.create_objective(
        "Read and write ownership-correct Rust",
        "Predict, explain and fix ownership and borrow errors without the compiler.",
        4,
    )?;
    let map = sample_map();
    objective.save_skill_map(&map)?;
    let plan = sample_plan();
    objective.save_plan(&plan)?;
    let reloaded = subject.objective(objective.slug())?;
    Ok((reloaded.skill_map()?, reloaded.plan()?))
}

fn sample_map() -> SkillMap {
    let mut map = SkillMap::new("Rust ownership", 4);
    skill(&mut map, "mem", "Memory model", None, 4, &[], None);
    skill(
        &mut map,
        "moves",
        "Move semantics",
        Some("mem"),
        4,
        &[
            graded(
                "2026-11-20T10:05:00Z",
                EvidenceKind::Diagnostic,
                EvidenceResult::Pass,
                true,
                "named the three ownership rules",
            ),
            graded(
                "2026-11-26T09:40:00Z",
                EvidenceKind::Check,
                EvidenceResult::Pass,
                true,
                "moved a String into a function and said who owns it",
            ),
            graded(
                "2026-12-01T18:12:00Z",
                EvidenceKind::Recall,
                EvidenceResult::Pass,
                false,
                "predicted the moved-from state unprompted",
            ),
            graded(
                "2026-12-04T11:20:00Z",
                EvidenceKind::Practice,
                EvidenceResult::Partial,
                false,
                "fixed the code, but only after the compiler said so",
            ),
        ],
        None,
    );
    skill(
        &mut map,
        "drops",
        "Drop order",
        Some("mem"),
        3,
        &[
            graded(
                "2026-11-22T09:10:00Z",
                EvidenceKind::Check,
                EvidenceResult::Pass,
                true,
                "traced a block's drops in declaration order",
            ),
            graded(
                "2026-11-28T17:45:00Z",
                EvidenceKind::Recall,
                EvidenceResult::Fail,
                false,
                "said a moved-from value still runs Drop",
            ),
            told(
                "2026-11-28T17:52:00Z",
                ExplainReason::AfterAttempts,
                "the moved-from binding is dead, so its destructor never runs",
            ),
            graded(
                "2026-12-02T10:30:00Z",
                EvidenceKind::Review,
                EvidenceResult::Partial,
                false,
                "got the struct field order right, not the temporaries",
            ),
        ],
        Some("2026-12-06"),
    );
    skill(
        &mut map,
        "borrows",
        "Borrowing",
        Some("mem"),
        4,
        &[
            graded(
                "2026-11-24T14:00:00Z",
                EvidenceKind::Check,
                EvidenceResult::Pass,
                true,
                "one mutable borrow at a time",
            ),
            graded(
                "2026-11-30T16:05:00Z",
                EvidenceKind::Teachback,
                EvidenceResult::Pass,
                false,
                "taught shared vs mutable borrows back",
            ),
        ],
        Some("2026-12-10"),
    );
    skill(&mut map, "life", "Borrow checker", None, 3, &[], None);
    skill(
        &mut map,
        "lifetimes",
        "Lifetime elision",
        Some("life"),
        2,
        &[
            graded(
                "2026-11-25T11:15:00Z",
                EvidenceKind::Diagnostic,
                EvidenceResult::Fail,
                true,
                "could not say what 'a on a struct ties together",
            ),
            graded(
                "2026-12-03T15:40:00Z",
                EvidenceKind::Check,
                EvidenceResult::Partial,
                true,
                "elided the output lifetime after the input was named",
            ),
            told(
                "2026-12-03T15:48:00Z",
                ExplainReason::LearnerRequested,
                "showed the elision rules, then asked for the same signature cold",
            ),
        ],
        Some("2026-12-08"),
    );
    skill(
        &mut map,
        "nll",
        "Non-lexical lifetimes",
        Some("life"),
        3,
        &[
            graded(
                "2026-11-27T13:20:00Z",
                EvidenceKind::Check,
                EvidenceResult::Pass,
                true,
                "read a borrow as ending at its last use",
            ),
            graded(
                "2026-12-05T09:15:00Z",
                EvidenceKind::Recall,
                EvidenceResult::Fail,
                false,
                "still thought the borrow lasts the block",
            ),
        ],
        None,
    );
    map.updated = "2026-12-08T09:12:00Z".to_owned();
    map
}

fn sample_plan() -> Plan {
    let nodes = vec![
        node("diag", "What you already know", NodeState::Done, &[]),
        node(
            "moves",
            "Moves and the moved-from state",
            NodeState::Done,
            &["diag"],
        ),
        node(
            "drop",
            "Drop order by scope",
            NodeState::Current,
            &["moves"],
        ),
        node(
            "borrow",
            "Borrowing without copies",
            NodeState::Todo,
            &["moves"],
        ),
        node(
            "nll",
            "Non-lexical lifetimes",
            NodeState::Todo,
            &["drop", "borrow"],
        ),
        node("life", "Lifetime elision", NodeState::Todo, &["nll"]),
        node(
            "generics",
            "Ownership in generic code",
            NodeState::Todo,
            &["borrow", "nll"],
        ),
        node(
            "interior",
            "Interior mutability and its cost",
            NodeState::Todo,
            &["life", "generics"],
        ),
    ];
    Plan::new(nodes)
}

fn node(id: &str, label: &str, state: NodeState, deps: &[&str]) -> PlanNode {
    PlanNode {
        id: id.to_owned(),
        label: label.to_owned(),
        subskill: None,
        deps: deps.iter().map(|dep| (*dep).to_owned()).collect(),
        state,
    }
}

fn skill(
    map: &mut SkillMap,
    id: &str,
    name: &str,
    parent: Option<&str>,
    level: u8,
    evidence: &[Evidence],
    next_review: Option<&str>,
) {
    let mut subskill = larry_library::Subskill::new(id, name);
    subskill.parent = parent.map(|parent| parent.to_owned());
    subskill.level = level;
    subskill.evidence = evidence.to_vec();
    subskill.next_review = next_review.map(|day| day.to_owned());
    subskill.last_reviewed = evidence.last().map(|entry| entry.at[..10].to_owned());
    subskill.misconceptions = match id {
        "drops" => vec![
            midway(
                "A moved-from value still runs its destructor.",
                "2026-11-28T17:45:00Z",
                None,
            ),
            midway(
                "Drop order follows declaration order even for temporaries.",
                "2026-11-22T09:10:00Z",
                Some("2026-12-02T10:30:00Z"),
            ),
        ],
        "lifetimes" => vec![midway(
            "'static means the value lives forever.",
            "2026-12-03T15:40:00Z",
            None,
        )],
        _ => Vec::new(),
    };
    map.subskills.push(subskill);
}

fn midway(text: &str, at: &str, resolved: Option<&str>) -> larry_library::skillmap::Misconception {
    let mut item = larry_library::skillmap::Misconception::new(text, None);
    item.at = at.to_owned();
    item.resolved_at = resolved.map(|at| at.to_owned());
    item
}

fn graded(
    at: &str,
    kind: EvidenceKind,
    result: EvidenceResult,
    prompted: bool,
    note: &str,
) -> Evidence {
    let mut entry = Evidence::new(kind, result, prompted).with_note(note);
    entry.at = at.to_owned();
    entry
}

fn told(at: &str, reason: ExplainReason, summary: &str) -> Evidence {
    let mut entry = Evidence::told(reason, summary);
    entry.at = at.to_owned();
    entry
}

/// The map with every subskill at the target level: the mastery state's input.
fn at_target(map: &SkillMap) -> SkillMap {
    let mut mastered = map.clone();
    for subskill in &mut mastered.subskills {
        subskill.level = subskill.level.max(4);
        subskill.next_review = None;
    }
    mastered
}

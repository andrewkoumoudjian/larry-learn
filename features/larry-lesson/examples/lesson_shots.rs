//! Headless PNG shots of the lesson panel, over a real `larry-library` sandbox.
//!
//! Run with:
//! `CARGO_TARGET_DIR=…/target/larry-ui cargo run -p opencode-feature-larry-lesson --example lesson_shots --profile dev-fast`
//!
//! Every file it writes stays under `target/`: the library sandbox at
//! `target/larry-lesson-sandbox` and the shots at `target/larry-shots/lesson-*.png`.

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
use opencode_ui::palette::pal;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime};

/// The day due reviews are measured against: a fixed date, so the shots are the same every run.
const TODAY: &str = "2026-12-08";
/// The objective and sitting the panel sits beside.
const TITLE: &str = "Read and write ownership-correct Rust";
const MODE: &str = "Learn";
/// Twice-size pixels: the panel is laid out in points, as in the app.
const SCALE: f32 = 2.0;
/// A frame at 60 Hz for the springs.
const DT: f64 = 1.0 / 60.0;

/// The panel and its host, as the example drives it.
struct Shot {
    state: LessonPanelState,
    objective: ObjectiveView,
    width: f32,
    dark: bool,
    intents: Vec<LessonIntent>,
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
    panel(s, pal(s.dark))
}

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("no repository root")?
        .join("target/larry-shots");
    std::fs::create_dir_all(&out)?;
    let (map, plan) = sample_library()?;
    let gpu = Gpu::headless();

    // The map tab, both themes, with a focus row, a due badge and open misconceptions.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark).with(data(&map, &plan, Phase::Learning, false));
        snap(
            &gpu,
            shot,
            (392.0, 386.0),
            3,
            out.join(shot_name("skillmap", dark)),
        )?;
    }

    // The evidence card, pinned to a row with a fail, a `told` entry and two misconceptions.
    let shot = Shot::new(392.0, false)
        .with(data(&map, &plan, Phase::Learning, false))
        .with_popover("drops");
    snap(
        &gpu,
        shot,
        (392.0, 560.0),
        3,
        out.join("lesson-evidence-light.png"),
    )?;

    // The plan's DAG, both themes.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .with(data(&map, &plan, Phase::Learning, false))
            .on(Tab::Plan);
        snap(
            &gpu,
            shot,
            (392.0, 700.0),
            3,
            out.join(shot_name("plan", dark)),
        )?;
    }

    // Reviews due.
    let shot = Shot::new(392.0, false)
        .with(data(&map, &plan, Phase::Reviewing, false))
        .on(Tab::Reviews);
    snap(
        &gpu,
        shot,
        (392.0, 372.0),
        3,
        out.join("lesson-reviews-light.png"),
    )?;

    // A narrow pane: the plan lists instead of drawing, and the map drops its words column.
    let shot = Shot::new(236.0, false)
        .with(data(&map, &plan, Phase::Learning, false))
        .on(Tab::Plan);
    snap(&gpu, shot, (236.0, 560.0), 3, out.join("lesson-narrow.png"))?;

    // No map yet: placement has not run.
    let shot = Shot::new(392.0, false);
    snap(&gpu, shot, (392.0, 400.0), 3, out.join("lesson-empty.png"))?;

    // Every subskill at target: the restrained mastery state.
    let mastered: SkillMap = at_target(&map);
    let mut shot = Shot::new(392.0, false).with(data(&mastered, &plan, Phase::Mastered, false));
    shot.tick(1.0);
    snap(
        &gpu,
        shot,
        (392.0, 512.0),
        3,
        out.join("lesson-mastery.png"),
    )?;

    // Two frames of a raise: `drops` earning level 4, mid-spring and settling.
    raise_frames(&gpu, &map, &plan, &out)?;

    // The intent path: *Focus here* comes back to the host, not into the panel.
    let mut focused = Shot::new(392.0, false).with(data(&map, &plan, Phase::Learning, false));
    dispatch(
        &mut focused,
        LessonEvent::FocusSubskill {
            subskill: "lifetimes".to_owned(),
        },
    );
    println!("intents from Focus here: {:?}", focused.intents);

    // A question is on screen: no focus marker, no row emphasis, no Focus here.
    let shot = Shot::new(392.0, false).with(data(&map, &plan, Phase::Learning, true));
    snap(
        &gpu,
        shot,
        (392.0, 386.0),
        3,
        out.join("lesson-question-open.png"),
    )?;

    println!("shots in {}", out.display());
    Ok(())
}

fn shot_name(kind: &str, dark: bool) -> String {
    format!("lesson-{kind}-{}.png", if dark { "dark" } else { "light" })
}

fn data(map: &SkillMap, plan: &Plan, phase: Phase, question_open: bool) -> LessonData {
    LessonData::new(map.clone(), Some(plan.clone()), phase, TODAY).with_question_open(question_open)
}

/// The raise: one data change with `drops` at 4, snapped 0.12 s in and 0.55 s in.
fn raise_frames(gpu: &Gpu, map: &SkillMap, plan: &Plan, out: &Path) -> Result<(), Box<dyn Error>> {
    let mut raised = map.clone();
    if let Some(drops) = raised.subskill_mut("drops") {
        drops.level = 4;
        drops.next_review = Some("2026-12-22".to_owned());
    }
    let mut rt = boot(
        Shot::new(392.0, false).with(data(map, plan, Phase::Learning, false)),
        (392.0, 386.0),
    );
    dispatch(
        &mut rt.state,
        LessonEvent::DataChanged {
            data: Some(data(&raised, plan, Phase::Learning, false)),
            now: 0.0,
        },
    );
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, px(392.0), px(386.0));
    // Frame A catches the wash and the newest segment at its tallest; frame B is nearly settled.
    let mut left = 0usize;
    for (index, name) in ["lesson-raise-a.png", "lesson-raise-b.png"]
        .iter()
        .enumerate()
    {
        let frames = if index == 0 { 7 } else { 38 };
        for _ in 0..frames {
            left += 1;
            rt.state.tick(left as f64 * DT);
            // The panel's own clock moved, and Rune cannot know: an outside mutation schedules
            // the frame a host's poll would have scheduled by returning `true`.
            rt.invalidate();
            rt.frame(DT);
        }
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        write_png(
            &out.join(name),
            px(392.0),
            px(386.0),
            &target.read(&gpu.device),
        )?;
        println!("{}", out.join(name).display());
    }
    Ok(())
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
                "explained that the moved-from binding is dead, so its destructor never runs",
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
        None,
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
    }
    mastered
}

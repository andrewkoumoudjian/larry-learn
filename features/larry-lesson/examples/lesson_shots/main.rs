//!
//! Run with:
//! `CARGO_TARGET_DIR=…/target/larry-ui cargo run -p opencode-feature-larry-lesson --example lesson_shots --profile dev-fast`
//!
//! Every file it writes stays under `target/`: the library sandbox at
//! `target/larry-lesson-sandbox` and the shots at `target/larry-shots/lesson-*.png`. Two of them
//! put Larry's surface beside the rune surface it borrows from, at the same size
//! (docs/larry/DESIGN.md §8).

mod sample;

use std::error::Error;
use std::path::{Path, PathBuf};

use larry_library::{Phase, Plan, SkillMap};

use opencode_feature_larry_lesson::{
    CurriculumState, LessonData, LessonEvent, LessonHost, LessonIntent, LessonPanelState,
    ObjectiveView, SourcesState, dispatch, panel, step,
};
use opencode_ui::palette::{Pal, pal};
use opencode_ui::panel_chrome;
use opencode_ui::plan_list::{self, Step};
use opencode_ui::style::UI_SMALL;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime, col, el, row, text};
use sample::{at_target, sample_library};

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
    curriculum: CurriculumState,
    sources: SourcesState,
    material: opencode_feature_larry_lesson::MaterialState,
    objective: ObjectiveView,
    width: f32,
    dark: bool,
    intents: Vec<LessonIntent>,
    proof: Option<Proof>,
    height: f32,
}

impl Shot {
    fn new(width: f32, dark: bool) -> Self {
        Self {
            state: LessonPanelState::Empty,
            curriculum: CurriculumState::default(),
            sources: SourcesState::default(),
            material: opencode_feature_larry_lesson::MaterialState::default(),
            objective: ObjectiveView {
                title: TITLE.to_owned(),
                mode: MODE.to_owned(),
            },
            width,
            dark,
            intents: Vec::new(),
            proof: None,
            height: 600.0,
        }
    }

    fn with(mut self, data: LessonData) -> Self {
        self.state = LessonPanelState::ready(data, 0.0);
        self
    }

    fn in_height(mut self, height: f32) -> Self {
        self.height = height;
        self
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

    fn panel_height(&self) -> f32 {
        self.height
    }

    fn request(&mut self, intent: LessonIntent) {
        self.intents.push(intent);
    }

    fn curriculum(&self) -> &CurriculumState {
        &self.curriculum
    }

    fn curriculum_mut(&mut self) -> &mut CurriculumState {
        &mut self.curriculum
    }

    fn sources_tab(&self) -> &SourcesState {
        &self.sources
    }

    fn sources_tab_mut(&mut self) -> &mut SourcesState {
        &mut self.sources
    }

    fn material_mut(&mut self) -> &mut opencode_feature_larry_lesson::MaterialState {
        &mut self.material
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

    // The panel: one flow, Skills then Plan. The focus rail, a due line, a review in two days,
    // and the plan's `after` lines are all in one screen.
    for dark in [false, true] {
        let shot =
            Shot::new(392.0, dark)
                .in_height(700.0)
                .with(data(&map, &plan, Phase::Learning, false));
        snap(
            &gpu,
            shot,
            (392.0, 700.0),
            3,
            out.join(shot_name("panel", dark)),
        )?;
    }

    // The evidence popover: the trail's entries, a `told` entry's words, a fail, and the open
    // misconception under them.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .in_height(820.0)
            .with(data(&map, &plan, Phase::Learning, false))
            .with_popover("lifetimes");
        snap(
            &gpu,
            shot,
            (392.0, 820.0),
            3,
            out.join(shot_name("evidence", dark)),
        )?;
    }

    // Eight entries in a short pane: the head stays put and the list scrolls under it.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .in_height(400.0)
            .with(data(&map, &plan, Phase::Learning, false))
            .with_popover("drops");
        snap(
            &gpu,
            shot,
            (392.0, 400.0),
            3,
            out.join(shot_name("evidence-short", dark)),
        )?;
    }

    // The narrowest pane the panel system allows (`SIDE_PANE_MIN_W`): the meter takes its
    // narrower segments before a name truncates.
    for dark in [false, true] {
        let shot =
            Shot::new(320.0, dark)
                .in_height(700.0)
                .with(data(&map, &plan, Phase::Learning, false));
        snap(
            &gpu,
            shot,
            (320.0, 700.0),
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

    // Every subskill at target: the mastery state, then the plan it leads to.
    let mastered: SkillMap = at_target(&map);
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark).in_height(700.0).with(data(
            &mastered,
            &plan,
            Phase::Mastered,
            false,
        ));
        snap(
            &gpu,
            shot,
            (392.0, 700.0),
            3,
            out.join(shot_name("mastery", dark)),
        )?;
    }

    // Two frames of a raise: `drops` earning level 4, a third through its tween and nearly done.
    raise_frames(&gpu, &map, &plan, &out)?;

    // A question is on screen: no focus rail, no strong name (SOCRATIC.md §3.4).
    for dark in [false, true] {
        let shot =
            Shot::new(392.0, dark)
                .in_height(460.0)
                .with(data(&map, &plan, Phase::Learning, true));
        snap(
            &gpu,
            shot,
            (392.0, 460.0),
            3,
            out.join(shot_name("question-open", dark)),
        )?;
    }

    // The proof: the panel beside the file tree, and beside the todo list.
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .in_height(640.0)
            .with(data(&map, &plan, Phase::Learning, false))
            .proving(Proof::MapTree);
        snap(
            &gpu,
            shot,
            (800.0, 640.0),
            3,
            out.join(shot_name("beside-tree", dark)),
        )?;
    }
    for dark in [false, true] {
        let shot = Shot::new(392.0, dark)
            .in_height(640.0)
            .with(data(&map, &plan, Phase::Learning, false))
            .proving(Proof::PlanTodos);
        snap(
            &gpu,
            shot,
            (800.0, 640.0),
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
            let frames = if index == 0 { 10 } else { 18 };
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

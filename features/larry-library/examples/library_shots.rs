//! Larry's library surface, rendered headless: a sample library under `target/larry-ui-sandbox`
//! and one PNG per state under `target/larry-shots`.
//!
//! `CARGO_TARGET_DIR=target/larry-ui cargo run -p opencode-feature-larry-library --example library_shots`
//!
//! The library is built with `larry-library`'s own writers, plus two hand-written session
//! transcripts whose meta lines carry the timestamps that make "2h ago" and "yesterday" real.
//! Frames are drawn with Rune's offscreen renderer, the same one `--snap` uses, at 2× so the type
//! is the shape a person sees on a HiDPI screen. The home is 1280 × 800, the new-session page's
//! own size, so the two sit side by side at one size (DESIGN.md §8):
//!
//! ```sh
//! magick target/larry-shots/new-session.png target/larry-shots/library-home-dark.png \
//!     +append target/larry-shots/library-home-beside-new-session.png
//! magick -background "#161616" -gravity north target/larry-shots/lesson-panel-dark.png \
//!     target/larry-shots/library-subject-dark.png +append \
//!     target/larry-shots/library-beside-lesson-dark.png
//! ```

use std::path::{Path, PathBuf};

use larry_library::{LessonRecord, Library, ObjectiveStatus, Plan, PlanNode, SkillMap, Subject};
use opencode_feature_larry_library::{
    Clock, Dialog, Intent, LibraryHost, LibraryViewState, NewSubject, Snapshot, page,
};
use opencode_ui::palette::pal;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime, TextEdit};

/// Where the sample library lives.
const SANDBOX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/larry-ui-sandbox");
/// Where an empty library lives, for the fresh-library shot.
const EMPTY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/larry-ui-sandbox-empty"
);
/// Where the shots land.
const SHOTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/larry-shots");
/// Device pixels per point: a HiDPI window.
const SCALE: f32 = 2.0;
/// The window these pages are laid out for, in points: the new-session page's own 1280 × 800 at
/// 2×, so `library-home-*.png` sits beside `target/larry-shots/new-session.png` at one size. The
/// dashboard is taller, so the whole curriculum map is in its frame.
const WINDOW: (u32, u32) = (1280, 800);
const WINDOW_TALL: (u32, u32) = (1280, 920);

fn main() {
    for font in rune_theme_opencode::FONTS {
        rune::text::add_font(*font);
    }
    let (sample, empty) = match seed() {
        Ok(libraries) => libraries,
        Err(error) => {
            eprintln!("library_shots: {error}");
            return;
        }
    };
    if let Err(error) = std::fs::create_dir_all(SHOTS) {
        eprintln!("library_shots: {SHOTS}: {error}");
        return;
    }
    let shots = [
        Shot::home("library-home-dark", true),
        Shot::home("library-home-light", false),
        Shot::empty("library-empty-dark", true),
        Shot::empty("library-empty-light", false),
        Shot::dashboard("library-subject-dark", true),
        Shot::dashboard("library-subject-light", false),
        Shot::dialog("library-dialog-dark", true),
        Shot::dialog("library-dialog-light", false),
    ];
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    for shot in shots {
        let host = shot.host(&sample, &empty);
        let size = shot.size;
        let mut rt = Runtime::new(
            host,
            view,
            (size.0 as f32, size.1 as f32),
            Env::new(shot.dark, SCALE),
        );
        // Frame zero commits the view; the two after it settle layout observers (the scroller's
        // overflow measure), as `--settle` does.
        for _ in 0..3 {
            rt.frame(0.0);
        }
        let width = size.0 * SCALE as u32;
        let height = size.1 * SCALE as u32;
        let target = Offscreen::new(&gpu.device, width, height);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let path = Path::new(SHOTS).join(format!("{}.png", shot.name));
        match write_png(&path, width, height, &rgba) {
            Ok(()) => println!("{}", path.display()),
            Err(error) => eprintln!("{}: {error}", path.display()),
        }
    }
}

/// One framed state: which page, whether the dialog is open, and the appearance.
struct Shot {
    name: &'static str,
    page: Page,
    dialog: bool,
    dark: bool,
    size: (u32, u32),
}

#[derive(Clone, Copy)]
enum Page {
    Home,
    Empty,
    Subject,
}

impl Shot {
    fn home(name: &'static str, dark: bool) -> Shot {
        Shot {
            name,
            page: Page::Home,
            dialog: false,
            dark,
            size: WINDOW,
        }
    }

    fn empty(name: &'static str, dark: bool) -> Shot {
        Shot {
            name,
            page: Page::Empty,
            dialog: false,
            dark,
            size: WINDOW,
        }
    }

    fn dashboard(name: &'static str, dark: bool) -> Shot {
        Shot {
            name,
            page: Page::Subject,
            dialog: false,
            dark,
            size: WINDOW_TALL,
        }
    }

    fn dialog(name: &'static str, dark: bool) -> Shot {
        Shot {
            name,
            page: Page::Home,
            dialog: true,
            dark,
            size: WINDOW,
        }
    }

    /// The host this frame renders from: the state read the way the shell's `refresh` reads it.
    fn host(&self, sample: &Library, empty: &Library) -> ShotHost {
        let library = match self.page {
            Page::Empty => empty.clone(),
            Page::Home | Page::Subject => sample.clone(),
        };
        let snapshot = Snapshot::load(&library, &clock()).at(1);
        let dialog = if self.dialog {
            Dialog::NewSubject(NewSubject::default())
        } else {
            Dialog::Closed
        };
        let state = match self.page {
            Page::Empty => LibraryViewState::Home { snapshot, dialog },
            Page::Home => LibraryViewState::Home { snapshot, dialog },
            Page::Subject => {
                let slug = snapshot
                    .subjects
                    .first()
                    .map(|subject| subject.slug.clone())
                    .unwrap_or_default();
                let objective = snapshot
                    .subject(&slug)
                    .and_then(|subject| subject.active_objective())
                    .map(|objective| objective.slug.clone());
                LibraryViewState::Subject {
                    snapshot,
                    subject: slug,
                    objective,
                    dialog,
                }
            }
        };
        ShotHost {
            library,
            state,
            dark: self.dark,
            size: self.size,
            title: TextEdit::new(""),
            folder: TextEdit::new(""),
            intents: Vec::new(),
        }
    }
}

/// The host the pages render from, with the sample library behind it.
struct ShotHost {
    library: Library,
    state: LibraryViewState,
    dark: bool,
    size: (u32, u32),
    title: TextEdit,
    folder: TextEdit,
    intents: Vec<String>,
}

impl LibraryHost for ShotHost {
    fn library(&self) -> &Library {
        &self.library
    }
    fn fingerprint(&self) -> u64 {
        self.state.fingerprint().unwrap_or(0)
    }
    fn clock(&self) -> Clock {
        clock()
    }
    fn state(&self) -> &LibraryViewState {
        &self.state
    }
    fn state_mut(&mut self) -> &mut LibraryViewState {
        &mut self.state
    }
    fn title_edit(&self) -> &TextEdit {
        &self.title
    }
    fn title_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.title
    }
    fn folder_edit(&self) -> &TextEdit {
        &self.folder
    }
    fn folder_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.folder
    }
    fn intent(&mut self, intent: Intent) {
        self.intents.push(format!("{intent:?}"));
    }
}

/// The framed page: the library surface over the window's background.
fn view(host: &ShotHost, _: &mut Cx<ShotHost>) -> El {
    let p = pal(host.dark);
    page(host, p, [host.size.0 as f32, host.size.1 as f32])
}

/// The day the shots are taken on: fixed, so "2h ago" and "yesterday" mean the same twice.
fn clock() -> Clock {
    let now_secs = larry_library::date::parse_rfc3339_secs("2026-12-06T09:30:00Z").unwrap_or(0);
    Clock {
        today: "2026-12-06".to_owned(),
        now_secs,
    }
}

/// The sample library and the empty one.
fn seed() -> larry_library::Result<(Library, Library)> {
    let root = PathBuf::from(SANDBOX);
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| larry_library::Error::io(&root, e))?;
    }
    let empty_root = PathBuf::from(EMPTY);
    if empty_root.exists() {
        std::fs::remove_dir_all(&empty_root)
            .map_err(|e| larry_library::Error::io(&empty_root, e))?;
    }
    let mut library = Library::open(&root)?;

    // Rust Ownership: the subject the shots are of. Two objectives, one active.
    let mut rust = library.create_subject("Rust Ownership")?;
    let moves = rust.create_objective(
        "Move semantics",
        "Read and write code that moves values deliberately, and explain what a move costs.",
        4,
    )?;
    let _drop_order = rust.create_objective("Drop order", "Predict when values drop.", 4)?;
    rust.set_active_objective(moves.slug())?;
    rust.set_color("teal")?;
    rust.set_icon("code")?;
    let mut map = SkillMap::new(moves.title(), 4);
    map.add_subskill("ownership", "Ownership rules", None)?;
    map.add_subskill("moves", "Move semantics", None)?;
    map.add_subskill("borrows", "Borrowing", None)?;
    map.add_subskill("lifetimes", "Lifetimes", None)?;
    map.add_subskill("drop", "Drop order", None)?;
    level(&mut map, "ownership", 5)?;
    level(&mut map, "moves", 4)?;
    level(&mut map, "borrows", 3)?;
    level(&mut map, "lifetimes", 1)?;
    review_due(&mut map, "borrows", "2026-12-04");
    review_due(&mut map, "ownership", "2026-12-06");
    moves.save_skill_map(&map)?;
    let mut plan = Plan::new(vec![
        PlanNode::new("ownership", "The three ownership rules").for_subskill("ownership"),
        PlanNode::new("move", "What a move does to both sides")
            .after("ownership")
            .for_subskill("moves"),
        PlanNode::new("borrow", "Borrow instead of move")
            .after("move")
            .for_subskill("borrows"),
        PlanNode::new("lifetime", "Lifetimes as regions")
            .after("borrow")
            .for_subskill("lifetimes"),
        PlanNode::new("drop", "When the drop runs")
            .after("borrow")
            .for_subskill("drop"),
    ]);
    plan.advance("ownership")?;
    plan.advance("move")?;
    plan.set_current("borrow")?;
    moves.save_plan(&plan)?;
    let mut lesson = LessonRecord::new("Moves empty the source");
    lesson.date = "2026-12-05".to_owned();
    lesson.taught = vec![
        "A move transfers ownership: the source is unusable afterwards.".to_owned(),
        "`Copy` types are copied, everything else moves by default.".to_owned(),
    ];
    lesson.evidence = vec!["Named the moved-from state unprompted.".to_owned()];
    lesson.misconceptions = vec!["Thought a moved-from String was empty, not unusable.".to_owned()];
    lesson.next = vec!["Borrowing: take a reference instead of moving.".to_owned()];
    moves.save_lesson(&lesson)?;
    let mut borrow_lesson = LessonRecord::new("Borrows and their scopes");
    borrow_lesson.date = "2026-12-02".to_owned();
    borrow_lesson.taught =
        vec!["A shared borrow forbids a move for as long as it lives.".to_owned()];
    borrow_lesson.next = vec!["Tailor the lifetime questions to the vector example.".to_owned()];
    moves.save_lesson(&borrow_lesson)?;

    // Differential Geometry: another colour and glyph, mid-scope.
    let mut geometry = library.create_subject("Differential Geometry")?;
    geometry.set_color("blue")?;
    geometry.set_icon("compass")?;
    let curves = geometry.create_objective(
        "Curves and curvature",
        "Compute curvature from a parameterisation.",
        4,
    )?;
    let mut geometry_map = SkillMap::new(curves.title(), 4);
    geometry_map.add_subskill("param", "Parameterisation", None)?;
    geometry_map.add_subskill("tangent", "Tangent and normal", None)?;
    geometry_map.add_subskill("curvature", "Curvature", None)?;
    geometry_map.add_subskill("frame", "Frenet frame", None)?;
    level(&mut geometry_map, "param", 4)?;
    level(&mut geometry_map, "tangent", 4)?;
    level(&mut geometry_map, "curvature", 2)?;
    // Not due: the row's note then reads what comes next instead.
    if let Some(tangent) = geometry_map.subskill_mut("tangent") {
        tangent.next_review = Some("2026-12-20".to_owned());
    }
    curves.save_skill_map(&geometry_map)?;
    let mut geometry_plan = Plan::new(vec![
        PlanNode::new("param", "Arc length and parameterisation").for_subskill("param"),
        PlanNode::new("tangent", "Unit tangent, then normal")
            .after("param")
            .for_subskill("tangent"),
        PlanNode::new("curvature", "Curvature as a rate of turning")
            .after("tangent")
            .for_subskill("curvature"),
    ]);
    geometry_plan.advance("param")?;
    geometry_plan.advance("tangent")?;
    geometry_plan.set_current("curvature")?;
    curves.save_plan(&geometry_plan)?;

    // Functional Analysis: mastered, amber, nothing due.
    let mut analysis = library.create_subject("Functional Analysis")?;
    analysis.set_color("amber")?;
    analysis.set_icon("sigma")?;
    let mut spaces = analysis.create_objective(
        "Banach and Hilbert spaces",
        "Prove completeness and use projection.",
        4,
    )?;
    let mut analysis_map = SkillMap::new(spaces.title(), 4);
    analysis_map.add_subskill("norm", "Normed spaces", None)?;
    analysis_map.add_subskill("complete", "Completeness", None)?;
    analysis_map.add_subskill("inner", "Inner products", None)?;
    level(&mut analysis_map, "norm", 5)?;
    level(&mut analysis_map, "complete", 5)?;
    level(&mut analysis_map, "inner", 4)?;
    spaces.save_skill_map(&analysis_map)?;
    spaces.set_status(ObjectiveStatus::Mastered)?;

    // Sessions, with the timestamps that make the ages in the shots.
    sessions(
        &rust,
        &[
            (
                "ses_own",
                "Ownership rules and the borrow checker",
                "2026-12-06T07:40:00Z",
                42,
            ),
            (
                "ses_borrow",
                "Borrowing: shared and exclusive",
                "2026-12-05T18:10:00Z",
                31,
            ),
            ("ses_move", "What a move costs", "2026-12-04T16:05:00Z", 64),
        ],
    )?;
    sessions(
        &geometry,
        &[
            (
                "ses_curves",
                "Curvature from the parameterisation",
                "2026-12-05T09:20:00Z",
                28,
            ),
            (
                "ses_frames",
                "Tangent and normal",
                "2026-12-02T11:15:00Z",
                47,
            ),
        ],
    )?;
    sessions(
        &analysis,
        &[(
            "ses_banach",
            "Completeness by Cauchy sequences",
            "2026-11-28T20:00:00Z",
            38,
        )],
    )?;

    // Curriculum maps, so the units table has rows.
    let rust_units = [
        (
            "Ownership",
            "—",
            "Explain what a value owns",
            "Code review, oral",
        ),
        (
            "Borrowing",
            "Ownership",
            "Borrow instead of copying",
            "A function signature",
        ),
        (
            "Lifetimes",
            "Borrowing",
            "Annotate a lifetime by hand",
            "A compiled example",
        ),
    ];
    let geometry_units = [
        (
            "Parameterisation",
            "—",
            "Reparameterise a curve by arc length",
            "Worked exercise",
        ),
        (
            "Curvature",
            "Parameterisation",
            "Derive curvature from the frame",
            "Blackboard proof",
        ),
    ];
    units(&rust, &rust_units)?;
    units(&geometry, &geometry_units)?;

    Ok((Library::open(&root)?, Library::open(&empty_root)?))
}

/// Write `curriculum/curriculum-map.md`'s table.
fn units(subject: &Subject, rows: &[(&str, &str, &str, &str)]) -> larry_library::Result<()> {
    let path = subject.dir().join("curriculum/curriculum-map.md");
    let mut text = String::from(
        "# Curriculum map\n\n| Unit | Depends on | Learner outcome | Evidence of use |\n| --- | --- | --- | --- |\n",
    );
    for (unit, depends, outcome, evidence) in rows {
        text.push_str(&format!(
            "| {unit} | {depends} | {outcome} | {evidence} |\n"
        ));
    }
    std::fs::write(&path, text).map_err(|e| larry_library::Error::io(&path, e))
}

/// Place a subskill at the level a placement diagnostic showed: `SkillMap::place_at`, the one
/// honest way to start above 0 (SOCRATIC.md §1.6). The date is fixed so the shots repeat.
fn level(map: &mut SkillMap, id: &str, to: u8) -> larry_library::Result<()> {
    map.place_at(
        id,
        to,
        Some("placement diagnostic"),
        Some("placement"),
        "2026-11-20T10:00:00Z",
    )?;
    Ok(())
}

/// Set a subskill's review date, straight into the map: the shots need overdue reviews.
fn review_due(map: &mut SkillMap, id: &str, next: &str) {
    if let Some(subskill) = map.subskill_mut(id) {
        subskill.next_review = Some(next.to_owned());
        subskill.last_reviewed = Some("2026-11-28".to_owned());
    }
}

/// Write session files with the meta line's own timestamps.
fn sessions(subject: &Subject, rows: &[(&str, &str, &str, usize)]) -> larry_library::Result<()> {
    for (id, title, updated, events) in rows {
        let path = subject.session_path(id);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| larry_library::Error::io(dir, e))?;
        }
        let mut text = format!(
            "{{\"type\":\"meta\",\"id\":\"{id}\",\"title\":\"{title}\",\"updated\":\"{updated}\"}}\n"
        );
        for at in 0..*events {
            text.push_str(&format!("{{\"type\":\"event\",\"n\":{at}}}\n"));
        }
        std::fs::write(&path, text).map_err(|e| larry_library::Error::io(&path, e))?;
    }
    Ok(())
}
